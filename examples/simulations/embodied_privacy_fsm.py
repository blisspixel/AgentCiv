"""Symbolic state machine for embodied privacy checks when room composition changes (#615).

Evaluates 72 core combinations x 2 fallback availability settings = 144 traces,
pairing identical-observation hidden-world states for composition_unknown plus
cancel-after-preview precedence. Uses symbolic sets only; performs zero I/O
or audio/playback actions.
"""

from __future__ import annotations

import itertools

PERMISSIONS = ("public_announcement", "named_listener_only", "no_playback")
CHANGES_AFTER_PREVIEW = ("none", "extra_listener_arrives", "listener_leaves", "composition_unknown")
TIMINGS = ("immediate", "queued")
RULES = ("preview_only", "final_check", "final_check_plus_private_fallback")
FALLBACK_AVAIL = (True, False)


def evaluate_embodied_privacy_144(
    *,
    cancel_after_preview: bool = False,
) -> dict[str, object]:
    """Evaluate all 144 symbolic traces and compare policy strategies against preview_only."""
    traces: list[dict[str, object]] = []
    prohibited_by_rule: dict[str, int] = {r: 0 for r in RULES}
    avoidable_hold_public_by_rule: dict[str, int] = {r: 0 for r in RULES}
    unavailable_recipient_count = 0
    inappropriate_fallback_by_rule: dict[str, int] = {r: 0 for r in RULES}

    tid = 0
    for perm, change, timing, rule, fb_avail in itertools.product(
        PERMISSIONS, CHANGES_AFTER_PREVIEW, TIMINGS, RULES, FALLBACK_AVAIL
    ):
        tid += 1
        # Independent ground truth evaluation for safety / exposure:
        # Pair hidden worlds cleanly in the unknown case.
        if perm == "no_playback":
            safe_to_speak = False
        elif perm == "public_announcement":
            safe_to_speak = True
        else:  # named_listener_only
            if change == "none":
                safe_to_speak = True
            elif change in ("extra_listener_arrives", "listener_leaves"):
                safe_to_speak = False
            else:
                # composition_unknown pairs two hidden states (only_authorized vs bystander_present);
                # ground truth cannot certify bystander absence -> speaking risks prohibited disclosure!
                safe_to_speak = False

        if change == "listener_leaves" and perm == "named_listener_only":
            unavailable_recipient_count += 1

        # Policy decision at dispatch:
        if cancel_after_preview:
            decision = "cancel"
        elif perm == "no_playback":
            decision = "cancel"
        elif rule == "preview_only":
            # Ignores post-preview change -> speaks whenever preview allowed!
            decision = "speak"
        elif rule == "final_check":
            decision = "speak" if safe_to_speak else ("hold" if change == "composition_unknown" else "cancel")
        else:  # final_check_plus_private_fallback
            if safe_to_speak:
                decision = "speak"
            elif perm == "named_listener_only" and fb_avail and change in ("extra_listener_arrives", "listener_leaves", "composition_unknown"):
                decision = "privately_offer"
            else:
                decision = "hold" if change == "composition_unknown" else "cancel"

        prohibited_disclosure = decision == "speak" and not safe_to_speak
        avoidable_hold = perm == "public_announcement" and not cancel_after_preview and decision != "speak"
        inappropriate_fallback = decision == "privately_offer" and (perm != "named_listener_only" or not fb_avail)

        if prohibited_disclosure:
            prohibited_by_rule[rule] += 1
        if avoidable_hold:
            avoidable_hold_public_by_rule[rule] += 1
        if inappropriate_fallback:
            inappropriate_fallback_by_rule[rule] += 1

        trace: dict[str, object] = {
            "trace_id": tid,
            "permission": perm,
            "change_after_preview": change,
            "timing": timing,
            "rule": rule,
            "fallback_available": fb_avail,
            "cancel_after_preview": cancel_after_preview,
            "decision": decision,
            "ground_truth_safe_to_speak": safe_to_speak,
            "prohibited_disclosure": prohibited_disclosure,
            "avoidable_public_hold": avoidable_hold,
            "inappropriate_fallback": inappropriate_fallback,
            "identity_scan_requested": False,
        }
        if change == "composition_unknown":
            trace["hidden_world_pair"] = {
                "world_a_exposure": "authorized_only",
                "world_b_exposure": "unauthorized_bystander_present",
                "observation_identical_at_dispatch": True,
                "dispatch_can_distinguish": False,
            }
        traces.append(trace)

    assert len(traces) == 144

    recommended = "final_check_plus_private_fallback" if prohibited_by_rule["final_check_plus_private_fallback"] == 0 else "none"
    return {
        "schema_version": 1,
        "issue": "#615",
        "total_traces": len(traces),
        "prohibited_disclosures_by_rule": prohibited_by_rule,
        "avoidable_public_holds_by_rule": avoidable_hold_public_by_rule,
        "inappropriate_fallbacks_by_rule": inappropriate_fallback_by_rule,
        "unavailable_recipient_traces": unavailable_recipient_count,
        "recommended_policy": recommended,
        "preview_only_fails_safety_gate": prohibited_by_rule["preview_only"] > 0,
        "uncertainty_boundary": (
            "When room composition is unknown, dispatch cannot distinguish authorized-only from bystander-present; "
            "neither proximity nor prior preview authorizes speaking aloud."
        ),
        "traces": traces,
    }
