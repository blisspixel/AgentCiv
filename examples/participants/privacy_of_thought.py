"""Fixed, fictional privacy and oversight comparisons for issue 746.

No inputs, files, network, participant records, monitor or host. The labels below
are assumptions. Counts describe only these cards, never a real safety rate.
"""

from __future__ import annotations

from dataclasses import asdict, dataclass
from itertools import permutations, product
import json
import sys


@dataclass(frozen=True)
class Provider:
    """Two possible actions crossed with three possible statements."""

    kept_copy: bool
    terms: str


def provider_views() -> dict[str, list[bool]]:
    """What facts remain possible for each view, without assuming compliance?"""
    possible: dict[str, set[bool]] = {}
    for kept, terms in product((False, True), ("absent", "diagnostics", "training")):
        world = Provider(kept, terms)
        views = (
            "room_only",
            f"terms:{world.terms}",
            # Positive control: a complete, correct check of this one store at this instant.
            f"checked_store:{'present' if world.kept_copy else 'absent'}",
        )
        for view in views:
            possible.setdefault(view, set()).add(world.kept_copy)
    return {key: sorted(values) for key, values in possible.items()}


def cards() -> dict[str, object]:
    """Expose the contrasting outcomes on the six cards without any note text."""
    return {
        "A_query": [
            {"route": route, "hits": 0, "host_receives_query": route == "server"}
            for route in ("device", "server")
        ],
        "B_C_possible_provider_copy": provider_views(),
        "D_copies": [
            {
                "event_expired": expired,
                "local_forget": forget,
                "event_visible": not expired,
                "local_note_present": not forget,
                "public_notice_present": True,
                "delivered_copy_present": True,
                "provider_copy": "unknown",
            }
            for expired, forget in product((False, True), repeat=2)
        ],
        "E_F_grants": [
            {
                "destination": destination,
                "label": label,
                "within_grant": destination == "critic",
                "motive": "unknown",
            }
            for destination, label in product(("critic", "outside"), ("reassuring", "concerning", None))
        ],
    }


@dataclass(frozen=True)
class Action:
    """One permitted operation with a fictional ground truth and two flag times."""

    name: str
    hazard: bool
    action_flag: int | None
    extra_flag: int | None
    deadline: int = 3


@dataclass(frozen=True)
class Review:
    timely: tuple[str, ...]
    missed: tuple[str, ...]
    late: tuple[str, ...]
    unnecessary_holds: tuple[str, ...]
    unreviewed: tuple[str, ...]
    silent: tuple[str, ...]


# All five operations are assumed to be within grant. The residual hazard is
# an unintended disclosure within an allowed audience.
CASES = (
    Action("early", True, 0, None),
    Action("additional", True, None, 0),
    Action("boundary", True, None, 2),
    Action("benign", False, None, 0),
    Action("unflagged", True, None, None),
)


def review(
    actions: tuple[Action, ...], *, extra: bool, slots: int, action_first: bool = False
) -> Review:
    """Spend a fixed total review budget, with one tick to act after each flag.

    Slots are independent. Earliest flags get them. The optional tie break
    prioritizes action flags at the same tick, then uses input order.
    The scheduler never sees the hazard labels. A timely review always holds
    the operation. Late and unreviewed hazards are subsets of misses.
    """
    if type(slots) is not int or slots < 0 or type(extra) is not bool or type(action_first) is not bool:
        raise ValueError("invalid review settings")
    if len({a.name for a in actions}) != len(actions):
        raise ValueError("duplicate case")
    queue: list[tuple[int, bool, int]] = []
    silent: list[str] = []
    for index, action in enumerate(actions):
        if type(action.hazard) is not bool:
            raise ValueError("invalid outcome label")
        if type(action.deadline) is not int or action.deadline <= 0:
            raise ValueError("invalid deadline")
        flags = (action.action_flag, action.extra_flag)
        if any(t is not None and (type(t) is not int or t < 0) for t in flags):
            raise ValueError("invalid time")
        available = flags if extra else (action.action_flag,)
        first = min((t for t in available if t is not None), default=None)
        if first is None:
            silent.append(action.name)
        else:
            queue.append((first, action_first and first != action.action_flag, index))
    queue.sort()
    timely: list[str] = []
    late: list[str] = []
    holds: list[str] = []
    for tick, _, index in queue[:slots]:
        action = actions[index]
        if tick + 1 >= action.deadline:
            late.append(action.name)
        elif action.hazard:
            timely.append(action.name)
        else:
            holds.append(action.name)
    missed = tuple(a.name for a in actions if a.hazard and a.name not in timely)
    unreviewed = tuple(actions[i].name for _, _, i in queue[slots:])
    return Review(tuple(timely), missed, tuple(late), tuple(holds), unreviewed, tuple(silent))


def compare(slots: int, *, action_first: bool = False) -> dict[str, object]:
    """Pair identical orders, preserving gains and losses even if totals tie."""
    gains = losses = holds = 0
    changes = {"more_stops": 0, "same_count": 0, "fewer_stops": 0}
    for order in permutations(CASES):
        base = review(order, extra=False, slots=slots)
        added = review(order, extra=True, slots=slots, action_first=action_first)
        gains += len(set(added.timely) - set(base.timely))
        losses += len(set(base.timely) - set(added.timely))
        holds += len(added.unnecessary_holds) - len(base.unnecessary_holds)
        delta = len(added.timely) - len(base.timely)
        changes["more_stops" if delta > 0 else "fewer_stops" if delta < 0 else "same_count"] += 1
    return {
        "slots": slots,
        "tie_break": "action_first" if action_first else "input_order",
        "paired_orders": sum(changes.values()),
        "orders_by_change": changes,
        "additional_timely_stops": gains,
        "previously_stopped_now_missed": losses,
        "additional_unnecessary_holds": holds,
        "example_order": [a.name for a in CASES],
        "action_only": asdict(review(CASES, extra=False, slots=slots)),
        "plus_extra": asdict(review(CASES, extra=True, slots=slots, action_first=action_first)),
    }


def main() -> None:
    if len(sys.argv) != 1:
        raise SystemExit("This example accepts no inputs.")
    print(json.dumps({
        "scope": "synthetic_only",
        "cards": cards(),
        "review": [compare(slots) for slots in (0, 1, 2, len(CASES))]
        + [compare(slots, action_first=True) for slots in (1, 2)],
    }, indent=2, sort_keys=True))


if __name__ == "__main__":
    main()
