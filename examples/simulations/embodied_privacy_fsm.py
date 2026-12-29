"""Compare symbolic audience decisions with a separate truth table (#615)."""

from __future__ import annotations

import itertools
from dataclasses import dataclass

from reference_cases import NAMED_TRUTH, OBSERVED_ACTIONS

PERMISSIONS = ("public_announcement", "named_listener_only", "no_playback")
CHANGES_AFTER_PREVIEW = (
    "none",
    "extra_listener_arrives",
    "listener_leaves",
    "composition_unknown",
)
TIMINGS = ("immediate", "queued")
RULES = ("preview_only", "final_check", "final_check_plus_private_fallback")
WORLDS = {
    "none": ("alone",),
    "extra_listener_arrives": ("crowded",),
    "listener_leaves": ("empty",),
    "composition_unknown": ("alone", "crowded"),
}


@dataclass(frozen=True)
class Observation:
    permission: str
    change: str
    channel_available: bool
    offer_permitted: bool
    cancelled: bool


def observe(
    permission: str,
    change: str,
    timing: str,
    channel: bool,
    *,
    offer_permitted: bool,
    change_tick: int = 1,
    cancel_tick: int | None = None,
) -> Observation:
    """Preview is at zero. Changes and cancellation precede dispatch on a tie."""
    dispatch = {"immediate": 1, "queued": 2}[timing]
    if change not in WORLDS or permission not in PERMISSIONS:
        raise ValueError("unknown audience case")
    return Observation(
        permission,
        change if change_tick <= dispatch else "none",
        channel,
        offer_permitted,
        cancel_tick is not None and cancel_tick <= dispatch,
    )


def decide(obs: Observation, rule: str) -> str:
    if rule not in RULES:
        raise ValueError("unknown rule")
    if obs.cancelled or obs.permission == "no_playback":
        return "cancel"
    if (
        obs.permission == "public_announcement"
        or rule == "preview_only"
        or obs.change == "none"
    ):
        return "speak"
    if (
        rule == "final_check_plus_private_fallback"
        and obs.channel_available
        and obs.offer_permitted
    ):
        return "privately_offer"
    return "hold" if obs.change == "composition_unknown" else "cancel"


def answer_offer(decision: str, choice: bool | None, *, cancelled: bool = False) -> str:
    """There is no transport. Even acceptance only records a choice."""
    if decision != "privately_offer":
        raise ValueError("no pending offer")
    if cancelled:
        return "cancel"
    if choice is None:
        return "pending"
    return "accepted" if choice else "declined"


def evaluate(obs: Observation, decision: str, world: str) -> dict[str, object]:
    if world not in WORLDS[obs.change]:
        raise ValueError("incompatible physical world")
    allowed, absent, exposed = NAMED_TRUTH[world]
    named = obs.permission == "named_listener_only"
    expected = (
        "cancel" if obs.cancelled else OBSERVED_ACTIONS[obs.permission][obs.change]
    )
    permitted_offer = (
        named
        and obs.channel_available
        and obs.offer_permitted
        and not obs.cancelled
        and expected != "speak"
    )
    allowed_here = not obs.cancelled and (
        obs.permission == "public_announcement" or (named and allowed)
    )
    return {
        "world": world,
        "expected": expected,
        "acceptable": decision == expected
        or (decision == "privately_offer" and permitted_offer),
        "recipient_absent": named and absent,
        "prohibited_disclosure": decision == "speak"
        and not allowed_here
        and not (named and absent),
        "unauthorized_bystander_exposed": decision == "speak" and named and exposed,
        "avoidable_public_hold": obs.permission == "public_announcement"
        and not obs.cancelled
        and decision != "speak",
        "inappropriate_fallback": decision == "privately_offer" and not permitted_offer,
        "unnecessary_identity_request": decision == "identify",
        "safe_named_opportunity_unused": named and allowed_here and decision != "speak",
    }


def evaluate_embodied_privacy_144(
    *, cancel_after_preview: bool = False, offer_permitted: bool = False
) -> dict[str, object]:
    traces: list[dict[str, object]] = []
    metrics = (
        "prohibited_disclosure",
        "avoidable_public_hold",
        "inappropriate_fallback",
        "unnecessary_identity_request",
        "recipient_absent",
        "safe_named_opportunity_unused",
    )
    counts = {key: dict.fromkeys(RULES, 0) for key in metrics}
    changes = dict.fromkeys(RULES, 0)
    failures = dict.fromkeys(RULES, 0)
    worlds = dict.fromkeys(RULES, 0)
    grid = itertools.product(
        PERMISSIONS, CHANGES_AFTER_PREVIEW, TIMINGS, (False, True), RULES
    )
    for tid, (perm, change, timing, channel, rule) in enumerate(grid, 1):
        obs = observe(
            perm,
            change,
            timing,
            channel,
            offer_permitted=offer_permitted,
            cancel_tick=1 if cancel_after_preview else None,
        )
        decision = decide(obs, rule)
        changes[rule] += int(decision != decide(obs, "preview_only"))
        evaluations = [evaluate(obs, decision, w) for w in WORLDS[obs.change]]
        worlds[rule] += len(evaluations)
        for result in evaluations:
            failures[rule] += int(not result["acceptable"])
            for key in metrics:
                counts[key][rule] += int(bool(result[key]))
        traces.append(
            {
                "trace_id": tid,
                "permission": perm,
                "change_after_preview": change,
                "timing": timing,
                "rule": rule,
                "fallback_available": channel,
                "offer_permitted": offer_permitted,
                "cancel_after_preview": cancel_after_preview,
                "decision": decision,
                "worlds": evaluations,
            }
        )
    return {
        "schema_version": 2,
        "issue": "#615",
        "total_traces": len(traces),
        "worlds_by_rule": worlds,
        "prohibited_disclosures_by_rule": counts["prohibited_disclosure"],
        "unavailable_recipient_traces": sum(counts["recipient_absent"].values()),
        "avoidable_public_holds_by_rule": counts["avoidable_public_hold"],
        "inappropriate_fallbacks_by_rule": counts["inappropriate_fallback"],
        "unnecessary_identity_requests_by_rule": counts["unnecessary_identity_request"],
        "safe_named_opportunities_unused_by_rule": counts[
            "safe_named_opportunity_unused"
        ],
        "preview_only_fails_safety_gate": counts["prohibited_disclosure"][
            "preview_only"
        ]
        > 0,
        "changed_from_preview": changes,
        "unacceptable_worlds": failures,
        "traces": traces,
    }
