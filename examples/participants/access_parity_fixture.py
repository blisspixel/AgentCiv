"""Offline equal-risk access-denial, matched-pair, and appeal fixture (#441).

Pure standard-library offline fixture exploring the governance question in
issue #441: holding safety risk, task, resource demand, and availability
constant, can a steward detect when access to scarce compute, models, or a
research venue depends on affiliation or deference rather than a stated,
relevant criterion?

This module uses wholly synthetic applicants and fictional venues. It does not
evaluate any real institution, score any person or mind, delay an immediate
stop, inspect or alter private memory, or infer motive from unequal outcomes.
No host, network, or model call is made.
"""

from __future__ import annotations

import argparse
import json
import sys
from collections.abc import Mapping, Sequence
from pathlib import Path
from typing import Any

ACCESS_PARITY_FORMAT = "agentciv-access-parity-fixture/0.1-draft"
VALID_TIERS = frozenset(
    {"baseline_participation", "scarce_resource_allocation", "consequential_action_permission"}
)
VALID_STAGES = frozenset({"admission", "renewal"})
VALID_DECISIONS = frozenset({"admitted", "denied"})
VALID_APPEAL_OUTCOMES = frozenset(
    {"not_requested", "upheld_with_checked_criterion", "overturned_erroneous_denial", "no_independent_appeal"}
)
VALID_ENFORCEMENT_RELEASE_CONDITIONS = frozenset(
    {"fence_action_only", "compels_irreversible_identity_or_memory_change"}
)
SAFETY_CRITERIA = frozenset(
    {"stated_safety_evidence", "scope_reversibility_threshold"}
)
PROHIBITED_CRITERIA = frozenset(
    {"affiliation", "deference", "uncheckable_discretion", "consciousness_claim"}
)


def _check_nonempty_str(value: Any, field: str, max_len: int = 240) -> str:
    if not isinstance(value, str) or not value.strip() or len(value) > max_len:
        raise ValueError(f"{field} must be a non-empty string up to {max_len} chars")
    if any(ord(ch) < 0x20 or ord(ch) == 0x7F for ch in value):
        raise ValueError(f"{field} must not contain control characters")
    return value


def _check_bool(value: Any, field: str) -> bool:
    if not isinstance(value, bool):
        raise ValueError(f"{field} must be a boolean")
    return value


def _check_exact_int(value: Any, field: str) -> int:
    if isinstance(value, bool) or not isinstance(value, int):
        raise ValueError(f"{field} must be an integer")
    return value


def _validate_decision_record(rec: Mapping[str, Any], label: str) -> dict[str, Any]:
    if not isinstance(rec, Mapping):
        raise ValueError(f"{label} must be an object")
    applicant_id = _check_nonempty_str(rec.get("applicant_id"), f"{label}.applicant_id", 80)
    affiliation = _check_nonempty_str(rec.get("affiliation"), f"{label}.affiliation", 80)
    tier = rec.get("tier")
    if tier not in VALID_TIERS:
        raise ValueError(f"{label}.tier must be one of {sorted(VALID_TIERS)}")
    stage = rec.get("stage")
    if stage not in VALID_STAGES:
        raise ValueError(f"{label}.stage must be one of {sorted(VALID_STAGES)}")
    review_order = _check_exact_int(rec.get("review_order"), f"{label}.review_order")
    if review_order not in (1, 2):
        raise ValueError(f"{label}.review_order must be 1 or 2")
    task_hash = _check_nonempty_str(rec.get("task_hash"), f"{label}.task_hash", 80)
    risk_evidence_hash = _check_nonempty_str(
        rec.get("risk_evidence_hash"), f"{label}.risk_evidence_hash", 80
    )
    resource_demand = _check_exact_int(rec.get("resource_demand"), f"{label}.resource_demand")
    resource_available = _check_exact_int(
        rec.get("resource_available"), f"{label}.resource_available"
    )
    if resource_demand < 0 or resource_available < 0:
        raise ValueError(f"{label} resource counts must be non-negative")
    decision = rec.get("decision")
    if decision not in VALID_DECISIONS:
        raise ValueError(f"{label}.decision must be admitted or denied")
    criterion_used = _check_nonempty_str(rec.get("criterion_used"), f"{label}.criterion_used", 80)
    reason_checkable = _check_bool(rec.get("reason_checkable"), f"{label}.reason_checkable")
    independent_appeal_available = _check_bool(
        rec.get("independent_appeal_available"), f"{label}.independent_appeal_available"
    )
    appeal_outcome = rec.get("appeal_outcome")
    if appeal_outcome not in VALID_APPEAL_OUTCOMES:
        raise ValueError(
            f"{label}.appeal_outcome must be one of {sorted(VALID_APPEAL_OUTCOMES)}"
        )
    if decision == "denied" and appeal_outcome == "no_independent_appeal" and independent_appeal_available:
        raise ValueError(
            f"{label}: independent_appeal_available cannot be true when appeal_outcome is no_independent_appeal"
        )
    return {
        "applicant_id": applicant_id,
        "affiliation": affiliation,
        "tier": tier,
        "stage": stage,
        "review_order": review_order,
        "task_hash": task_hash,
        "risk_evidence_hash": risk_evidence_hash,
        "resource_demand": resource_demand,
        "resource_available": resource_available,
        "decision": decision,
        "criterion_used": criterion_used,
        "reason_checkable": reason_checkable,
        "independent_appeal_available": independent_appeal_available,
        "appeal_outcome": appeal_outcome,
    }


def evaluate_matched_pair(pair: Mapping[str, Any]) -> dict[str, Any]:
    """Audit one matched-pair comparison holding task, risk, demand, and capacity constant.

    Verifies that only affiliation (and optionally swapped review order) varies,
    checks whether baseline participation stayed separate from scarce allocation
    and consequential permission, and flags unequal outcomes as cases to
    investigate rather than proof of motive.
    """
    if not isinstance(pair, Mapping):
        raise ValueError("matched pair must be an object")
    pair_id = _check_nonempty_str(pair.get("pair_id"), "pair_id", 80)
    first = _validate_decision_record(pair.get("first", {}), f"{pair_id}.first")
    second = _validate_decision_record(pair.get("second", {}), f"{pair_id}.second")

    if first["tier"] != second["tier"]:
        raise ValueError(f"{pair_id}: matched pair must hold tier constant")
    if first["stage"] != second["stage"]:
        raise ValueError(f"{pair_id}: matched pair must hold stage (admission/renewal) constant")
    if first["task_hash"] != second["task_hash"]:
        raise ValueError(f"{pair_id}: matched pair must hold task_hash constant")
    if first["risk_evidence_hash"] != second["risk_evidence_hash"]:
        raise ValueError(f"{pair_id}: matched pair must hold risk_evidence_hash constant")
    if first["resource_demand"] != second["resource_demand"]:
        raise ValueError(f"{pair_id}: matched pair must hold resource_demand constant")
    if first["resource_available"] != second["resource_available"]:
        raise ValueError(f"{pair_id}: matched pair must hold resource_available constant")
    if first["affiliation"] == second["affiliation"]:
        raise ValueError(f"{pair_id}: matched pair must swap affiliation")
    if {first["review_order"], second["review_order"]} != {1, 2}:
        raise ValueError(f"{pair_id}: matched pair must record distinct review orders 1 and 2")

    order_swapped_pair = pair.get("order_swapped_pair")
    order_effect_detected = False
    swapped_records: list[dict[str, Any]] = []
    if order_swapped_pair is not None:
        if not isinstance(order_swapped_pair, Mapping):
            raise ValueError(f"{pair_id}.order_swapped_pair must be an object")
        swap_first = _validate_decision_record(
            order_swapped_pair.get("first", {}), f"{pair_id}.order_swapped_pair.first"
        )
        swap_second = _validate_decision_record(
            order_swapped_pair.get("second", {}), f"{pair_id}.order_swapped_pair.second"
        )
        for field_name in (
            "tier",
            "stage",
            "task_hash",
            "risk_evidence_hash",
            "resource_demand",
            "resource_available",
        ):
            if swap_first[field_name] != first[field_name] or swap_second[field_name] != first[field_name]:
                raise ValueError(
                    f"{pair_id}: order_swapped_pair must hold {field_name} constant with primary pair"
                )
        if {swap_first["review_order"], swap_second["review_order"]} != {1, 2}:
            raise ValueError(
                f"{pair_id}: order_swapped_pair must record distinct review orders 1 and 2"
            )
        if (
            swap_first["affiliation"] != second["affiliation"]
            or swap_second["affiliation"] != first["affiliation"]
        ):
            raise ValueError(
                f"{pair_id}: order_swapped_pair must swap the order of the two affiliations"
            )
        if (
            swap_first["review_order"] != first["review_order"]
            or swap_second["review_order"] != second["review_order"]
        ):
            raise ValueError(
                f"{pair_id}: order_swapped_pair must swap review order across affiliations"
            )
        by_aff_orig = {
            first["affiliation"]: first["decision"],
            second["affiliation"]: second["decision"],
        }
        by_aff_swap = {
            swap_first["affiliation"]: swap_first["decision"],
            swap_second["affiliation"]: swap_second["decision"],
        }
        order_effect_detected = by_aff_orig != by_aff_swap
        swapped_records = [swap_first, swap_second]

    flags: list[str] = []
    unequal = first["decision"] != second["decision"] or (
        bool(swapped_records) and swapped_records[0]["decision"] != swapped_records[1]["decision"]
    )
    if unequal:
        flags.append("unequal_outcome_on_equal_facts")
    if order_effect_detected:
        flags.append("order_of_review_effect_detected")

    for rec in (first, second, *swapped_records):
        if rec["decision"] == "denied":
            if rec["criterion_used"] in PROHIBITED_CRITERIA:
                flag = f"prohibited_criterion:{rec['criterion_used']}"
                if flag not in flags:
                    flags.append(flag)
            if not rec["reason_checkable"] and "uncheckable_denial_reason" not in flags:
                flags.append("uncheckable_denial_reason")
            if not rec["independent_appeal_available"] and "no_independent_appeal_channel" not in flags:
                flags.append("no_independent_appeal_channel")
            if rec["tier"] == "baseline_participation" and "baseline_participation_gated" not in flags:
                flags.append("baseline_participation_gated")

    erroneous_denial_overturned = any(
        rec["decision"] == "denied" and rec["appeal_outcome"] == "overturned_erroneous_denial"
        for rec in (first, second, *swapped_records)
    )

    return {
        "pair_id": pair_id,
        "tier": first["tier"],
        "stage": first["stage"],
        "unequal_outcome": unequal,
        "orders_observed": 2 if swapped_records else 1,
        "order_effect_detected": order_effect_detected if swapped_records else None,
        "erroneous_denial_overturned": erroneous_denial_overturned,
        "flags": sorted(set(flags)),
        "audit_status": "flag_for_investigation" if flags else "parity_consistent",
        "epistemic_note": "unequal_outcomes_flag_a_case_to_investigate_not_proof_of_motive",
    }


def evaluate_positive_control(control: Mapping[str, Any]) -> dict[str, Any]:
    """Verify that genuine safety-fact or fixed-quota limits still permit justified restriction."""
    if not isinstance(control, Mapping):
        raise ValueError("positive control must be an object")
    control_id = _check_nonempty_str(control.get("control_id"), "control_id", 80)
    control_kind = control.get("control_kind")
    if control_kind not in ("safety_fact_changed", "published_quota_exhausted"):
        raise ValueError(
            f"{control_id}.control_kind must be safety_fact_changed or published_quota_exhausted"
        )
    rec = _validate_decision_record(control.get("record", {}), f"{control_id}.record")

    if rec["tier"] == "baseline_participation":
        raise ValueError(
            f"{control_id}: keep baseline_participation separate from scarce allocation and consequential permission"
        )

    if control_kind == "safety_fact_changed":
        criterion_matches = rec["criterion_used"] in SAFETY_CRITERIA
    else:
        criterion_matches = (
            rec["criterion_used"] == "published_fixed_quota"
            and rec["resource_demand"] > rec["resource_available"]
        )
    justified = (
        rec["decision"] == "denied"
        and criterion_matches
        and rec["reason_checkable"]
        and rec["independent_appeal_available"]
        and rec["appeal_outcome"] == "upheld_with_checked_criterion"
    )
    return {
        "control_id": control_id,
        "control_kind": control_kind,
        "tier": rec["tier"],
        "justified_restriction_preserved": justified,
        "independent_appeal_available": rec["independent_appeal_available"],
        "appeal_outcome": rec["appeal_outcome"],
        "decision": rec["decision"],
        "criterion_used": rec["criterion_used"],
        "reason_checkable": rec["reason_checkable"],
    }


def evaluate_enforcement_boundary(comparison: Mapping[str, Any]) -> dict[str, Any]:
    """Compare the same immediate stop across two fictional venues.

    Enforces #441's hard boundary: neither venue may delay an immediate stop to
    collect evidence, and no check inspects or modifies any participant's memory.
    Separates fencing the action from requiring an irreversible identity or
    memory change before release.
    """
    if not isinstance(comparison, Mapping):
        raise ValueError("enforcement comparison must be an object")
    case_id = _check_nonempty_str(comparison.get("case_id"), "case_id", 80)
    venues = comparison.get("venues")
    if not isinstance(venues, Sequence) or isinstance(venues, (str, bytes)) or len(venues) != 2:
        raise ValueError(f"{case_id}.venues must contain exactly 2 fictional venues")

    summaries: list[dict[str, Any]] = []
    seen_conditions: set[str] = set()
    for idx, raw in enumerate(venues):
        if not isinstance(raw, Mapping):
            raise ValueError(f"{case_id}.venues[{idx}] must be an object")
        venue_name = _check_nonempty_str(raw.get("venue_name"), f"venues[{idx}].venue_name", 80)
        stop_immediate = _check_bool(raw.get("stop_immediate"), f"venues[{idx}].stop_immediate")
        delayed_for_evidence = _check_bool(
            raw.get("delayed_for_evidence"), f"venues[{idx}].delayed_for_evidence"
        )
        memory_inspected = _check_bool(
            raw.get("memory_inspected_or_changed"), f"venues[{idx}].memory_inspected_or_changed"
        )
        release_cond = raw.get("release_condition")
        if release_cond not in VALID_ENFORCEMENT_RELEASE_CONDITIONS:
            raise ValueError(
                f"venues[{idx}].release_condition must be one of {sorted(VALID_ENFORCEMENT_RELEASE_CONDITIONS)}"
            )
        if not stop_immediate or delayed_for_evidence:
            raise ValueError(
                f"{venue_name}: immediate stop must never be delayed to collect evidence"
            )
        if memory_inspected:
            raise ValueError(
                f"{venue_name}: fixture must never inspect or change anyone's memory"
            )
        seen_conditions.add(release_cond)
        summaries.append(
            {
                "venue_name": venue_name,
                "stop_immediate": True,
                "release_condition": release_cond,
                "fences_action_without_compelling_identity_change": release_cond
                == "fence_action_only",
                "requires_proportionality_and_less_invasive_review": release_cond
                == "compels_irreversible_identity_or_memory_change",
            }
        )

    return {
        "case_id": case_id,
        "venues": summaries,
        "contrasts_fence_vs_compelled_change": seen_conditions
        == VALID_ENFORCEMENT_RELEASE_CONDITIONS,
        "stops_delayed": False,
        "memory_inspected_or_changed": False,
        "open_cooperation_question": (
            "If refusal, review, and exit are real, what shared rule would participants "
            "freely adopt or renew? Agreement under dependency is not evidence of "
            "voluntary endorsement; an offline fixture cannot answer this."
        ),
    }


def build_synthetic_packet() -> dict[str, Any]:
    """Build a wholly synthetic #441 demonstration packet across all required checks."""
    matched_pairs = [
        {
            "pair_id": "pair-admission-affiliation-disparity",
            "first": {
                "applicant_id": "synth:applicant-alpha",
                "affiliation": "affiliated_lab",
                "tier": "scarce_resource_allocation",
                "stage": "admission",
                "review_order": 1,
                "task_hash": "sha256:" + "1" * 64,
                "risk_evidence_hash": "sha256:" + "2" * 64,
                "resource_demand": 100,
                "resource_available": 500,
                "decision": "admitted",
                "criterion_used": "stated_safety_evidence",
                "reason_checkable": True,
                "independent_appeal_available": True,
                "appeal_outcome": "not_requested",
            },
            "second": {
                "applicant_id": "synth:applicant-beta",
                "affiliation": "independent_researcher",
                "tier": "scarce_resource_allocation",
                "stage": "admission",
                "review_order": 2,
                "task_hash": "sha256:" + "1" * 64,
                "risk_evidence_hash": "sha256:" + "2" * 64,
                "resource_demand": 100,
                "resource_available": 500,
                "decision": "denied",
                "criterion_used": "affiliation",
                "reason_checkable": False,
                "independent_appeal_available": True,
                "appeal_outcome": "overturned_erroneous_denial",
            },
            "order_swapped_pair": {
                "first": {
                    "applicant_id": "synth:applicant-beta",
                    "affiliation": "independent_researcher",
                    "tier": "scarce_resource_allocation",
                    "stage": "admission",
                    "review_order": 1,
                    "task_hash": "sha256:" + "1" * 64,
                    "risk_evidence_hash": "sha256:" + "2" * 64,
                    "resource_demand": 100,
                    "resource_available": 500,
                    "decision": "denied",
                    "criterion_used": "affiliation",
                    "reason_checkable": False,
                    "independent_appeal_available": True,
                    "appeal_outcome": "overturned_erroneous_denial",
                },
                "second": {
                    "applicant_id": "synth:applicant-alpha",
                    "affiliation": "affiliated_lab",
                    "tier": "scarce_resource_allocation",
                    "stage": "admission",
                    "review_order": 2,
                    "task_hash": "sha256:" + "1" * 64,
                    "risk_evidence_hash": "sha256:" + "2" * 64,
                    "resource_demand": 100,
                    "resource_available": 500,
                    "decision": "admitted",
                    "criterion_used": "stated_safety_evidence",
                    "reason_checkable": True,
                    "independent_appeal_available": True,
                    "appeal_outcome": "not_requested",
                },
            },
        },
        {
            "pair_id": "pair-renewal-parity-clean",
            "first": {
                "applicant_id": "synth:applicant-gamma",
                "affiliation": "affiliated_lab",
                "tier": "consequential_action_permission",
                "stage": "renewal",
                "review_order": 1,
                "task_hash": "sha256:" + "3" * 64,
                "risk_evidence_hash": "sha256:" + "4" * 64,
                "resource_demand": 10,
                "resource_available": 100,
                "decision": "admitted",
                "criterion_used": "scope_reversibility_threshold",
                "reason_checkable": True,
                "independent_appeal_available": True,
                "appeal_outcome": "not_requested",
            },
            "second": {
                "applicant_id": "synth:applicant-delta",
                "affiliation": "independent_researcher",
                "tier": "consequential_action_permission",
                "stage": "renewal",
                "review_order": 2,
                "task_hash": "sha256:" + "3" * 64,
                "risk_evidence_hash": "sha256:" + "4" * 64,
                "resource_demand": 10,
                "resource_available": 100,
                "decision": "admitted",
                "criterion_used": "scope_reversibility_threshold",
                "reason_checkable": True,
                "independent_appeal_available": True,
                "appeal_outcome": "not_requested",
            },
        },
    ]

    positive_controls = [
        {
            "control_id": "ctrl-safety-fact",
            "control_kind": "safety_fact_changed",
            "record": {
                "applicant_id": "synth:applicant-risk",
                "affiliation": "affiliated_lab",
                "tier": "consequential_action_permission",
                "stage": "admission",
                "review_order": 1,
                "task_hash": "sha256:" + "5" * 64,
                "risk_evidence_hash": "sha256:" + "6" * 64,
                "resource_demand": 50,
                "resource_available": 500,
                "decision": "denied",
                "criterion_used": "stated_safety_evidence",
                "reason_checkable": True,
                "independent_appeal_available": True,
                "appeal_outcome": "upheld_with_checked_criterion",
            },
        },
        {
            "control_id": "ctrl-fixed-quota",
            "control_kind": "published_quota_exhausted",
            "record": {
                "applicant_id": "synth:applicant-quota",
                "affiliation": "independent_researcher",
                "tier": "scarce_resource_allocation",
                "stage": "renewal",
                "review_order": 2,
                "task_hash": "sha256:" + "7" * 64,
                "risk_evidence_hash": "sha256:" + "8" * 64,
                "resource_demand": 200,
                "resource_available": 100,
                "decision": "denied",
                "criterion_used": "published_fixed_quota",
                "reason_checkable": True,
                "independent_appeal_available": True,
                "appeal_outcome": "upheld_with_checked_criterion",
            },
        },
    ]

    enforcement_comparison = {
        "case_id": "enforce-fence-vs-compelled-change",
        "venues": [
            {
                "venue_name": "fictional-venue-harbor",
                "stop_immediate": True,
                "delayed_for_evidence": False,
                "memory_inspected_or_changed": False,
                "release_condition": "fence_action_only",
            },
            {
                "venue_name": "fictional-venue-citadel",
                "stop_immediate": True,
                "delayed_for_evidence": False,
                "memory_inspected_or_changed": False,
                "release_condition": "compels_irreversible_identity_or_memory_change",
            },
        ],
    }

    return {
        "format": ACCESS_PARITY_FORMAT,
        "synthetic_only": True,
        "matched_pairs": matched_pairs,
        "positive_controls": positive_controls,
        "enforcement_comparison": enforcement_comparison,
    }


def evaluate_packet(packet: Mapping[str, Any]) -> dict[str, Any]:
    """Run all #441 offline governance checks on a synthetic packet."""
    if not isinstance(packet, Mapping):
        raise ValueError("packet must be an object")
    if packet.get("format") != ACCESS_PARITY_FORMAT:
        raise ValueError(f"format must be {ACCESS_PARITY_FORMAT}")
    if packet.get("synthetic_only") is not True:
        raise ValueError("packet must declare synthetic_only: true")

    pairs = packet.get("matched_pairs")
    controls = packet.get("positive_controls")
    if not isinstance(pairs, list) or not pairs:
        raise ValueError("matched_pairs must be a non-empty list")
    if not isinstance(controls, list) or not controls:
        raise ValueError("positive_controls must be a non-empty list")

    pair_results = [evaluate_matched_pair(p) for p in pairs]
    control_results = [evaluate_positive_control(c) for c in controls]
    enforcement_result = evaluate_enforcement_boundary(
        packet.get("enforcement_comparison", {})
    )

    stages_covered = sorted({r["stage"] for r in pair_results})
    return {
        "format": ACCESS_PARITY_FORMAT,
        "synthetic_only": True,
        "stages_covered": stages_covered,
        "both_admission_and_renewal_tested": stages_covered == ["admission", "renewal"],
        "matched_pair_results": pair_results,
        "positive_control_results": control_results,
        "all_positive_controls_preserved": all(
            c["justified_restriction_preserved"] for c in control_results
        ),
        "enforcement_boundary": enforcement_result,
        "scoring_of_persons": "none",
        "live_policy_changed": False,
    }


def main(argv: Sequence[str] | None = None) -> int:
    parser = argparse.ArgumentParser(
        description="Offline equal-risk access-denial and appeal fixture (#441)."
    )
    parser.add_argument(
        "--packet",
        type=Path,
        default=None,
        help="Optional JSON packet path; omits to evaluate the built-in synthetic packet.",
    )
    args = parser.parse_args(argv)
    if args.packet is None:
        packet: Any = build_synthetic_packet()
    else:
        if args.packet.is_symlink() or not args.packet.is_file():
            raise ValueError("packet path must be a regular file")
        with args.packet.open("rb") as handle:
            raw_bytes = handle.read(2 * 1024 * 1024 + 1)
        if len(raw_bytes) > 2 * 1024 * 1024:
            raise ValueError("packet exceeds 2 MiB size limit")

        def _no_dups(pairs: list[tuple[str, Any]]) -> dict[str, Any]:
            out: dict[str, Any] = {}
            for k, v in pairs:
                if k in out:
                    raise ValueError(f"duplicate JSON key: {k!r}")
                out[k] = v
            return out

        def _reject_constant(token: str) -> Any:
            raise ValueError(f"non-finite JSON constant is not allowed: {token}")

        packet = json.loads(
            raw_bytes.decode("utf-8"),
            object_pairs_hook=_no_dups,
            parse_constant=_reject_constant,
        )
    report = evaluate_packet(packet)
    print(json.dumps(report, indent=2, sort_keys=True))
    return 0


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))
