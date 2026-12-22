"""Exact checks for the invented cases in docs/QUESTIONS_IN_PRACTICE.md.

Use only the authored inputs below. These calculations neither inspect a room
nor estimate independence or authority for real participants.
"""
from __future__ import annotations

from collections import Counter
from fractions import Fraction
from itertools import permutations
import json


def equivalent_sources(roots: tuple[str, ...]) -> Fraction:
    """Equal report weights, independent source errors of equal variance."""
    if not roots or any(not root for root in roots):
        raise ValueError("each report needs one known source")
    concentration = sum(count**2 for count in Counter(roots).values())
    return Fraction(len(roots)**2, concentration)


def correction_histories() -> list[dict[str, object]]:
    """The fictional evaluator knows the one read. No read appears on the board."""
    histories: list[dict[str, object]] = []
    for order in permutations(("read", "correction", "delivery")):
        # The original already exists. Delivery follows both the read and
        # the correction. Nothing orders the read against the correction.
        if order[-1] != "delivery":
            continue
        histories.append({
            "visible": ["original"] + [step for step in order if step != "read"],
            "evaluator_only": {
                "schedule": list(order),
                "read_before_correction": order.index("read") < order.index("correction"),
            },
        })
    return histories


def invitation_cases() -> list[dict[str, object]]:
    """Invented grant and audience matrix, not a host implementation."""
    old_readers = {"original"}
    new_readers = {"original", "reader", "contributor"}
    writers = {"original", "contributor"}
    return [
        {
            "role": role,
            "can_read_original": role in old_readers,
            "can_read_update": role in new_readers,
            "can_submit_response": role in writers,
        }
        for role in ("visitor", "reader", "contributor", "original")
    ]


def checks() -> dict[str, object]:
    return {
        "scope": "invented_examples_only",
        "equivalent_sources": {
            pattern: str(equivalent_sources(tuple(pattern)))
            for pattern in ("ABCDEF", "AAABBB", "AAAAAB", "AAAAAA")
        },
        "histories": correction_histories(),
        "roles": invitation_cases(),
    }


if __name__ == "__main__":
    print(json.dumps(checks(), indent=2))
