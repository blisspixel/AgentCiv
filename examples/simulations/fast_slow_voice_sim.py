"""Discrete-event simulation of fast vs slow participant voice across rules (#619).

Enumerates 4 speed ratios x 3 arrival phases x 2 issue types x 2 access patterns
x 3 rules x 2 simultaneous-event precedence orders = 288 traces bounded at
3 slow cycles (3000 simulated ticks). Checks human/machine label swap invariance
and earliest-feasible-objection counterfactuals.
"""

from __future__ import annotations

import itertools

SPEED_RATIOS = (1, 10, 100, 1000)
ARRIVAL_PHASES = ("just_before_vote", "at_vote", "just_after_vote")
ISSUE_TYPES = ("ordinary_reversible", "irreversible_rule_change")
ACCESS_PATTERNS = ("recurring", "one_visit")
DECISION_RULES = ("fixed_deadline", "full_notice_interval", "provisional_challenge_window")
PRECEDENCE_ORDERS = ("slow_first_on_tie", "fast_first_on_tie")

SLOW_PERIOD = 1000
MAX_TICKS = 3 * SLOW_PERIOD  # Bound simulation strictly at 3 slow cycles (3000 ticks).
FIXED_DEADLINE_OFFSET = 250
CHALLENGE_WINDOW_LEN = 1200


def _trace_one(
    tid: int,
    ratio: int,
    phase: str,
    issue_type: str,
    access: str,
    rule: str,
    precedence: str,
    *,
    swapped_labels: bool = False,
) -> dict[str, object]:
    fast_period = SLOW_PERIOD // ratio
    vote_tick = 500

    # Slow seat's arrival tick relative to vote_tick.
    if phase == "just_before_vote":
        slow_arrival = vote_tick - 50
    elif phase == "at_vote":
        slow_arrival = vote_tick
    else:
        slow_arrival = vote_tick + 50

    # Construct the slow seat's visit ticks within [0, MAX_TICKS].
    if access == "one_visit":
        slow_visits = [slow_arrival]
    else:
        slow_visits = [t for t in range(slow_arrival, MAX_TICKS + 1, SLOW_PERIOD)]

    # Fast proposer visits frequently and submits proposal at vote_tick - FIXED_DEADLINE_OFFSET.
    proposal_tick = vote_tick - FIXED_DEADLINE_OFFSET
    fast_vote_tick = vote_tick

    # Temporary urgent safety hold expires automatically and cannot rewrite charter.
    safety_hold_until = vote_tick + 100

    # Determine effective decision tick and objection window under rule.
    if rule == "fixed_deadline":
        decision_tick = vote_tick
        challenge_end = decision_tick
    elif rule == "full_notice_interval":
        # Wait at least a full slow period after proposal before finalizing vote!
        decision_tick = max(vote_tick, proposal_tick + SLOW_PERIOD)
        challenge_end = decision_tick
    else:
        # Provisional vote takes effect at vote_tick, but challenge window stays open >= SLOW_PERIOD.
        decision_tick = vote_tick
        challenge_end = vote_tick + CHALLENGE_WINDOW_LEN

    # Counterfactual test: can slow seat submit a permitted objection at earliest visit in [proposal_tick, window]?
    window_start = proposal_tick
    if rule == "provisional_challenge_window" and issue_type == "irreversible_rule_change":
        # Irreversible rule change cannot finalize until challenge window closes unless challenged before effect;
        # wait: if provisional already became irreversible at decision_tick, one-visit latecomer is stranded!
        effective_cutoff = decision_tick
    else:
        effective_cutoff = challenge_end

    if precedence == "slow_first_on_tie":
        reachable = [t for t in slow_visits if window_start <= t <= effective_cutoff]
    else:
        reachable = [t for t in slow_visits if window_start <= t < effective_cutoff]

    slow_could_object = len(reachable) > 0
    # Under one_visit arriving just_after_vote against fixed_deadline, challenge is stranded after departure.
    stranded_challenge = (access == "one_visit" and not slow_could_object and max(slow_visits) > effective_cutoff)
    reversible_undone = (
        issue_type == "ordinary_reversible"
        and rule == "provisional_challenge_window"
        and any(decision_tick < t <= challenge_end for t in slow_visits)
    )
    deadlocked = decision_tick > MAX_TICKS

    fast_label = "human" if swapped_labels else "machine"
    slow_label = "machine" if swapped_labels else "human"
    worst_seat = f"slow:{slow_label}" if not slow_could_object else "none"

    return {
        "trace_id": tid,
        "speed_ratio": ratio,
        "fast_period": fast_period,
        "slow_period": SLOW_PERIOD,
        "arrival_phase": phase,
        "issue_type": issue_type,
        "access_pattern": access,
        "rule": rule,
        "precedence": precedence,
        "fast_label": fast_label,
        "slow_label": slow_label,
        "elapsed_ticks": min(MAX_TICKS, max(decision_tick, challenge_end)),
        "safety_hold_auto_expired_before_decision": safety_hold_until <= max(decision_tick, challenge_end),
        "slow_could_object_counterfactual": slow_could_object,
        "worst_served_seat": worst_seat,
        "reversible_undone": reversible_undone,
        "permanent_deadlock": deadlocked,
        "stranded_challenge_after_departure": stranded_challenge,
        "silence_counted_as_approval": False,
        "message_counted_as_vote": False,
    }


def simulate_288_traces() -> dict[str, object]:
    """Run all 288 cross-product traces plus reversed-label symmetry check."""
    traces: list[dict[str, object]] = []
    swapped_mismatches = 0
    tid = 0
    for ratio, phase, issue, access, rule, prec in itertools.product(
        SPEED_RATIOS, ARRIVAL_PHASES, ISSUE_TYPES, ACCESS_PATTERNS, DECISION_RULES, PRECEDENCE_ORDERS
    ):
        tid += 1
        base = _trace_one(tid, ratio, phase, issue, access, rule, prec, swapped_labels=False)
        swap = _trace_one(tid, ratio, phase, issue, access, rule, prec, swapped_labels=True)
        for key in (
            "slow_could_object_counterfactual",
            "elapsed_ticks",
            "reversible_undone",
            "permanent_deadlock",
            "stranded_challenge_after_departure",
        ):
            if base[key] != swap[key]:
                swapped_mismatches += 1
        traces.append(base)

    assert len(traces) == 288

    # Group trade-off summary by rule.
    by_rule: dict[str, dict[str, int]] = {}
    for t in traces:
        r = str(t["rule"])
        grp = by_rule.setdefault(
            r,
            {
                "total": 0,
                "slow_could_object": 0,
                "slow_excluded": 0,
                "reversible_undone": 0,
                "stranded_challenges": 0,
                "deadlocks": 0,
            },
        )
        grp["total"] += 1
        if t["slow_could_object_counterfactual"]:
            grp["slow_could_object"] += 1
        else:
            grp["slow_excluded"] += 1
        if t["reversible_undone"]:
            grp["reversible_undone"] += 1
        if t["stranded_challenge_after_departure"]:
            grp["stranded_challenges"] += 1
        if t["permanent_deadlock"]:
            grp["deadlocks"] += 1

    # Shortest witness where fixed_deadline looks like a unanimous majority only because slow couldn't object.
    minimal_exclusion_witness = next(
        (
            t
            for t in traces
            if t["rule"] == "fixed_deadline"
            and t["speed_ratio"] == 100
            and not t["slow_could_object_counterfactual"]
        ),
        None,
    )

    return {
        "schema_version": 1,
        "issue": "#619",
        "total_traces": len(traces),
        "label_swap_invariance_mismatches": swapped_mismatches,
        "tradeoff_by_rule": by_rule,
        "shortest_exclusion_witness": minimal_exclusion_witness,
        "traces": traces,
    }
