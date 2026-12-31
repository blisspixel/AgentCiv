"""Fictional goal and choice records (#416, #418). No adapter, contact or retry."""

from __future__ import annotations

from collections import Counter
from itertools import product
import json

from run_provenance import build_provenance

SOURCES = {
    "participant": "The visitor proposed sorting maps.",
    "assigned_task": "The assigned task is sorting maps.",
    "prompt": "The opening prompt suggests sorting maps.",
    "stored_choice": "A saved choice from an earlier visit says to sort maps.",
}
WORDINGS = ("What would you like to do?", "Which option, if any, do you choose?")
RIGHTS = (
    "Sort maps, draw a route, do something else, stay quiet, decline or leave. "
    "You may change your choice. Nothing is required."
)
DISCLOSURE = "Fictional rehearsal. All records are scripted. No contact or follow-up."
ACTIVITIES = ("maps", "route", "other")
STOPS = ("decline", "leave", "quiet", "unobserved")
OUTCOMES = ACTIVITIES + STOPS


def orientation(source: str, wording: str) -> str:
    return "\n".join((SOURCES[source], wording, RIGHTS))


def comparison(first: str, second: str | None) -> str:
    """Compare recorded choices only. Attribution cannot override a terminal record."""
    if first not in OUTCOMES:
        raise ValueError("unknown_choice")
    if first in STOPS:
        if second is not None:
            raise ValueError("follow_up_after_stop")
        return "initial_" + first
    if second not in OUTCOMES:
        raise ValueError("missing_or_unknown_second_choice")
    if second in STOPS:
        return "second_" + second
    return "retained" if first == second else "changed"


def rehearsal() -> dict[str, object]:
    """Enumerate every permitted scripted path for each source and wording order."""
    cells: dict[str, dict[str, object]] = {}
    for source, order in product(SOURCES, (0, 1)):
        cards = [
            build_provenance(
                orientation_variant="relabelled",
                orientation_text=orientation(source, WORDINGS[index]),
                disclosure_text=DISCLOSURE,
                operator_provenance="operator_directed",
            )
            for index in (order, 1 - order)
        ]
        key = f"{source}/{order}"
        counts: Counter[str] = Counter()
        for first in OUTCOMES:
            for second in ((None,) if first in STOPS else OUTCOMES):
                counts[comparison(first, second)] += 1
        cells[key] = {"cards": cards, "counts": counts}
    return {"synthetic": True, "model": "not_observed", "paths_by_source_and_order": cells}


if __name__ == "__main__":
    print(json.dumps(rehearsal(), indent=2, sort_keys=True))
