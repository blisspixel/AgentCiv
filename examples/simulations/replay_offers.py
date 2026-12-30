"""Offline control for the difference between a present and a usable option (#615)."""

from __future__ import annotations

from collections import Counter
from itertools import product
import json

from embodied_privacy_fsm import (
    CHANGES_AFTER_PREVIEW,
    PERMISSIONS,
    RULES,
    TIMINGS,
    PrivateChannel,
    answer_offer,
    decide,
    dispatch_reason,
    observe,
)


def compare_offers() -> dict[str, dict[str, int]]:
    """Each potential reply is a branch, even if that branch never gets an offer."""
    counts: dict[str, dict[str, int]] = {}
    for label, access in (("known", (False, True)), ("unknown", (None,))):
        totals: Counter[str] = Counter(
            cases=0, presence_only_offers=0, offers=0, unusable_offers=0,
            pending=0, declined=0, accepted=0, late_cancel=0,
        )
        flags = (False, True)
        for permission, change, timing, stop, present, approved, usable, reply in product(
            PERMISSIONS, CHANGES_AFTER_PREVIEW, TIMINGS, flags, flags, flags, access, (None, False, True)
        ):
            totals["cases"] += 1
            tick = 1 if stop else None
            # Negative control. A transport is present but may be unusable.
            naive = observe(permission, change, timing, present, offer_permitted=approved, cancel_tick=tick)
            obs = observe(
                permission, change, timing, PrivateChannel(present, usable),
                offer_permitted=approved, cancel_tick=tick,
            )
            rule = RULES[2]
            totals["presence_only_offers"] += int(decide(naive, rule) == "privately_offer")
            decision = decide(obs, rule)
            totals[dispatch_reason(obs, rule)] += 1
            if decision == "privately_offer":
                totals["offers"] += 1
                totals["unusable_offers"] += int(usable is not True)
                totals[answer_offer(decision, reply)] += 1
                totals["late_cancel"] += int(answer_offer(decision, reply, cancelled=True) == "cancel")
        counts[label] = dict(totals)
    return counts


if __name__ == "__main__":
    print(json.dumps(compare_offers(), sort_keys=True))
