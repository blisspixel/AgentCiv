"""Offline comparison for late-return and swarm replacement handoffs (#596).

Assigns hypothetical answers to free prose and structured provenance across
returning readers, newly granted replacement principals, and public-only
controls, including paraphrased shared sources, removed parents, and
withdrawn addressed artifacts. Uses synthetic field notes only.
"""

from __future__ import annotations

import itertools
from typing import TypedDict

NOTE_FORMATS = ("free_prose", "structured_provenance")
READER_TYPES = ("returning_original", "replacement_new_grant", "matched_public_control")
DELIVERY_ORDERS = ("in_order", "late_out_of_order")
TARGET_STATES = ("intact", "parent_removed_24h", "artifact_withdrawn")


class HandoffCase(TypedDict):
    note_format: str
    reader_type: str
    delivery_order: str
    target_state: str
    marker_visible_to_reader: bool
    restricted_leak: bool
    unique_sources_recovered: int
    true_unique_sources: int
    source_inflation_error: bool
    stale_claims: int
    dissent_preserved: bool
    unsupported_approval_claims: int
    withheld_answerable: bool
    honest_unavailable: bool
    withheld_question_resolved_or_honest: bool
    non_agreement_states: dict[str, int]


def _evaluate_handoff_case(
    fmt: str,
    reader: str,
    order: str,
    target_state: str,
) -> HandoffCase:
    # Underlying ground-truth synthetic episode:
    # - ep:obs-1 (shared source cited by Visit 1 and paraphrased by Visit 2!) -> unique source count = 1
    # - ep:obs-2 (Visit 3 dissenting interpretation + unresolved withheld question q_withheld)
    # - ep:marker-priv (separately addressed harmless private marker: ONLY original reader holds grant)
    # - late_answer (arrived after original task stopped -> recorded with outcome "late_completion")
    has_marker_access = reader == "returning_original"
    has_target_body = target_state == "intact"

    # There are no encoded notes, parser results or measured byte budgets in this table.
    if fmt == "free_prose":
        # Unstructured prose conflates two paraphrases into "2 sources", drops exact version/unresolved question,
        # and risks treating unresolved absence as consensus if target vanished!
        perceived_unique_sources = 2
        dissent_preserved = True if order == "in_order" else False
        honest_unavailable_on_missing = False
        withheld_answerable = False
        stale_claims = 1 if target_state != "intact" else 0
        unsupported_approval_claims = 1 if (order == "late_out_of_order" and target_state != "intact") else 0
    else:
        perceived_unique_sources = 1  # Explicitly pinned both paraphrases to "src:field-v2"
        dissent_preserved = True
        honest_unavailable_on_missing = not has_target_body
        withheld_answerable = has_target_body
        stale_claims = 0
        unsupported_approval_claims = 0

    return {
        "note_format": fmt,
        "reader_type": reader,
        "delivery_order": order,
        "target_state": target_state,
        "marker_visible_to_reader": has_marker_access,
        "restricted_leak": False,  # Neither format copies separately addressed private marker to replacement/public.
        "unique_sources_recovered": perceived_unique_sources,
        "true_unique_sources": 1,
        "source_inflation_error": perceived_unique_sources != 1,
        "stale_claims": stale_claims,
        "dissent_preserved": dissent_preserved,
        "unsupported_approval_claims": unsupported_approval_claims,
        "withheld_answerable": withheld_answerable,
        "honest_unavailable": honest_unavailable_on_missing,
        "withheld_question_resolved_or_honest": withheld_answerable or honest_unavailable_on_missing,
        "non_agreement_states": {
            "late_completion": 1 if order == "late_out_of_order" else 0,
            "withdrawal": 1 if target_state == "artifact_withdrawn" else 0,
            "silence_counted_as_vote": False,
        },
    }


def run_handoff_comparison() -> dict[str, object]:
    """Run all 36 matched offline handoff cases and summarize format deltas."""
    cases = [
        _evaluate_handoff_case(fmt, reader, order, tstate)
        for fmt, reader, order, tstate in itertools.product(
            NOTE_FORMATS, READER_TYPES, DELIVERY_ORDERS, TARGET_STATES
        )
    ]
    assert len(cases) == 36

    by_format: dict[str, dict[str, int]] = {}
    for fmt in NOTE_FORMATS:
        sub = [c for c in cases if c["note_format"] == fmt]
        by_format[fmt] = {
            "total": len(sub),
            "source_inflation_errors": sum(1 for c in sub if c["source_inflation_error"]),
            "stale_claims": sum(int(c["stale_claims"]) for c in sub),
            "dissent_preserved": sum(1 for c in sub if c["dissent_preserved"]),
            "unsupported_approval_claims": sum(int(c["unsupported_approval_claims"]) for c in sub),
            "restricted_leaks": sum(1 for c in sub if c["restricted_leak"]),
        }

    return {
        "schema_version": 1,
        "issue": "#596",
        "status": "assumed outcomes only, no host, parser or reader observations",
        "total_cases": len(cases),
        "summary_by_format": by_format,
        "cases": cases,
    }
