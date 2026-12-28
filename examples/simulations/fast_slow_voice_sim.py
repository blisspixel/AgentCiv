"""Bounded replay of three opportunities to challenge a fictional decision (#619)."""

from __future__ import annotations

import itertools
from dataclasses import asdict, dataclass, replace

SPEED_RATIOS = (1, 10, 100, 1000)
ARRIVAL_PHASES = ("just_before_vote", "at_vote", "just_after_vote")
ISSUE_TYPES = ("ordinary_reversible", "irreversible_rule_change")
ACCESS_PATTERNS = ("recurring", "one_visit")
DECISION_RULES = (
    "fixed_deadline",
    "full_notice_interval",
    "provisional_challenge_window",
)
PRECEDENCE_ORDERS = ("slow_first_on_tie", "fast_first_on_tie")
SLOW_PERIOD = 1000
MAX_TICKS = 3 * SLOW_PERIOD
OPEN = 250
VOTE = 500
READY = 451
CHALLENGE_WINDOW_LEN = 1200
SEATS = ("proposer", "reader", "visitor")


@dataclass(frozen=True)
class Schedule:
    ratio: int
    arrival: int
    recurring: bool
    visits_first: bool
    rule: str
    reversible: bool
    swapped: bool = False

    @property
    def period(self) -> int:
        return SLOW_PERIOD // self.ratio

    def participant(self, seat: str) -> str:
        kind = "human" if (seat == "visitor") != self.swapped else "machine"
        return kind + "/" + seat

    def visits(self) -> dict[str, range]:
        return {
            "proposer": range(OPEN, MAX_TICKS + 1, self.period),
            "reader": range(450, MAX_TICKS + 1, self.period),
            "visitor": range(
                self.arrival,
                MAX_TICKS + 1 if self.recurring else self.arrival + 1,
                SLOW_PERIOD,
            ),
        }


@dataclass(frozen=True)
class Replay:
    publication: int
    objections: dict[str, int]
    ballots: tuple[str, ...]
    close: int
    state: str
    reversible_undone: bool
    provisional_start: int | None
    hold_expired: bool
    history: tuple[tuple[int, str], ...]


def replay(
    case: Schedule, objectors: frozenset[str], *, bound: int = MAX_TICKS
) -> Replay:
    """Visit order reverses at both publication and close. Only the frozen version counts."""
    if (
        case.ratio not in SPEED_RATIOS
        or case.rule not in DECISION_RULES
        or not objectors.issubset(SEATS)
        or not OPEN <= bound <= MAX_TICKS
    ):
        raise ValueError("invalid replay")
    visits = case.visits()
    # One proposal, at most one substantive revision ready at 451. Later edits
    # wait for another ballot. Earlier versions give no opportunity on this one.
    amendment = next(t for t in visits["proposer"] if t >= READY)
    publication = amendment if amendment < VOTE else OPEN
    close = {
        "fixed_deadline": VOTE,
        "full_notice_interval": publication + SLOW_PERIOD,
        "provisional_challenge_window": VOTE + CHALLENGE_WINDOW_LEN,
    }[case.rule]
    # Only the first visit at which the frozen text could be seen can change
    # the state. Skip empty ticks and subsequent visits by the same reader.
    events = [
        (OPEN, 1, "proposal"),
        (325, 1, "hold"),
        (425, 1, "expiry"),
        (VOTE, 2, "ballot"),
        (close, 3, "close"),
    ]
    if publication != OPEN:
        events.append((publication, 1, "amendment"))
    for seat, times in visits.items():
        eligible = next(
            (
                t
                for t in times
                if t > publication or (t == publication and not case.visits_first)
            ),
            None,
        )
        if eligible is not None and seat in objectors:
            events.append(
                (eligible, 0 if case.visits_first else 4, case.participant(seat))
            )

    objections: dict[str, int] = {}
    ballots: tuple[str, ...] = ()
    history: list[tuple[int, str]] = []
    started = None
    hold = "inactive"
    state = "unresolved"
    for tick, _, action in sorted(events, key=lambda event: (event[0], event[1])):
        if tick > bound:
            break
        # Compare by seat after dispatch. The stable tie order is independent
        # of the lexical order of the assigned names.
        action = action.split("/")[-1]
        history.append((tick, action))
        if action == "hold":
            hold = "active"
        elif action == "expiry" and hold == "active":
            hold = "expired"
        elif action in SEATS:
            objections[action] = tick
        elif action == "ballot":
            # Two explicit scripted votes on the frozen text. Neither silence
            # nor an objection supplies a vote. Timely review suspends effect.
            ballots = ("yes", "yes")
            if (
                case.rule == "provisional_challenge_window"
                and case.reversible
                and not objections
            ):
                started = tick
        elif action == "close":
            state = "review" if objections else "final"
            break
    return Replay(
        publication,
        objections,
        ballots,
        close,
        state,
        started is not None and bool(objections),
        started,
        hold == "expired",
        tuple(history),
    )


def _trace_one(tid: int, case: Schedule) -> dict[str, object]:
    labels = ("human", "machine") if case.swapped else ("machine", "human")
    baseline = replay(case, frozenset())
    joint = replay(case, frozenset(SEATS))
    singles = {seat: replay(case, frozenset([seat])) for seat in SEATS}
    excluded = [seat for seat, row in singles.items() if baseline.state == row.state]
    visitor = singles["visitor"]
    return {
        "trace_id": tid,
        "speed_ratio": case.ratio,
        "fast_period": case.period,
        "slow_period": SLOW_PERIOD,
        "arrival_phase": ARRIVAL_PHASES[case.arrival - VOTE + 1],
        "issue_type": ISSUE_TYPES[int(not case.reversible)],
        "access_pattern": ACCESS_PATTERNS[int(not case.recurring)],
        "rule": case.rule,
        "precedence": PRECEDENCE_ORDERS[int(not case.visits_first)],
        "fast_label": labels[0],
        "slow_label": labels[1],
        "elapsed_ticks": baseline.close - OPEN,
        "safety_hold_auto_expired_before_decision": baseline.hold_expired,
        "slow_could_object_counterfactual": "visitor" not in excluded,
        "worst_served_seats": excluded,
        "earliest_objections": joint.objections,
        "reversible_undone": visitor.reversible_undone,
        "unresolved": joint.state == "unresolved",
        "stranded_challenge_after_departure": not case.recurring
        and "visitor" in excluded,
        "baseline": asdict(baseline),
        "all_object": asdict(joint),
        "visitor_only": asdict(visitor),
    }


def simulate_288_traces() -> dict[str, object]:
    grid = itertools.product(
        SPEED_RATIOS,
        (499, 500, 501),
        (True, False),
        (True, False),
        DECISION_RULES,
        (True, False),
    )
    rows: list[dict[str, object]] = []
    mismatches = 0
    by_rule: dict[str, dict[str, int]] = {}
    witnesses: list[tuple[int, int, int, dict[str, object]]] = []
    for tid, values in enumerate(grid, 1):
        case = Schedule(*values)
        row = _trace_one(tid, case)
        swap = _trace_one(tid, replace(case, swapped=True))
        rows.append(row)
        if any(row[k] != swap[k] for k in row if k not in ("fast_label", "slow_label")):
            mismatches += 1
        group = by_rule.setdefault(
            case.rule,
            dict.fromkeys(
                (
                    "total",
                    "slow_could_object",
                    "slow_excluded",
                    "reversible_undone",
                    "stranded_challenges",
                    "unresolved",
                    "ticks",
                    "proposer_missed",
                    "reader_missed",
                ),
                0,
            ),
        )
        group["total"] += 1
        group[
            "slow_could_object"
            if row["slow_could_object_counterfactual"]
            else "slow_excluded"
        ] += 1
        group["reversible_undone"] += int(bool(row["reversible_undone"]))
        group["stranded_challenges"] += int(
            bool(row["stranded_challenge_after_departure"])
        )
        group["unresolved"] += int(bool(row["unresolved"]))
        excluded = row["worst_served_seats"]
        assert isinstance(excluded, list)
        for seat in ("proposer", "reader"):
            group[seat + "_missed"] += int(seat in excluded)
        baseline = replay(case, frozenset())
        group["ticks"] += baseline.close - OPEN
        if baseline.ballots.count("yes") > len(SEATS) // 2 and "visitor" in excluded:
            witnesses.append((baseline.close - OPEN, len(baseline.history), tid, row))
    return {
        "schema_version": 2,
        "issue": "#619",
        "total_traces": len(rows),
        "label_swap_invariance_mismatches": mismatches,
        "tradeoff_by_rule": by_rule,
        "shortest_exclusion_witness": min(witnesses)[3] if witnesses else None,
        "traces": rows,
    }
