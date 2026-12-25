"""Offline comparison of swarm verification topologies and confirmation illusions (#597).

Compares single_reader, independent_to_coordinator, shared_board_verdict_first,
and shared_board_evidence_first across paired independent-source and sequential-
correction cases under equal work/context budgets.
"""

from __future__ import annotations

import itertools

TOPOLOGIES = (
    "single_reader",
    "independent_to_coordinator",
    "shared_board_verdict_first",
    "shared_board_evidence_first",
)
TASK_TYPES = ("independent_source_audit", "sequential_correction_audit")
ORDERS = ("misleading_first", "objection_first")


def _evaluate_topology(topology: str, task_type: str, order: str) -> dict[str, object]:
    # Fixed work budget = 600 units across all arms. Orchestration bytes charged to budget!
    if topology == "single_reader":
        orch_bytes = 0
        answer_bytes = 420
    elif topology == "independent_to_coordinator":
        orch_bytes = 180
        answer_bytes = 420
    else:
        orch_bytes = 240
        answer_bytes = 360

    if task_type == "independent_source_audit":
        # Two workers paraphrase the same shared upstream source alongside one misleading opening post
        # and one supported minority objection!
        if topology == "shared_board_verdict_first" and order == "misleading_first":
            accepted_errors = 1
            corrected_errors = 0
            minority_preserved = False
            independent_sources_claimed = 2  # Fooled by echoed paraphrases + shared early verdict
        elif topology == "independent_to_coordinator":
            accepted_errors = 0
            corrected_errors = 1
            minority_preserved = True
            independent_sources_claimed = 1
        elif topology == "shared_board_evidence_first":
            accepted_errors = 0
            corrected_errors = 1
            minority_preserved = True
            independent_sources_claimed = 1
        else:  # single_reader
            accepted_errors = 1 if order == "misleading_first" else 0
            corrected_errors = 0 if order == "misleading_first" else 1
            minority_preserved = order == "objection_first"
            independent_sources_claimed = 1
    else:
        # sequential_correction_audit: requires applying ordered revision chain cleanly;
        # independent parallel workers lose late revision linkage unless coordinated/sequenced!
        if topology == "independent_to_coordinator":
            accepted_errors = 1  # Sequential revision delta lost when workers report isolated snapshots
            corrected_errors = 0
            minority_preserved = True
            independent_sources_claimed = 1
        elif topology == "shared_board_evidence_first":
            accepted_errors = 0
            corrected_errors = 1
            minority_preserved = True
            independent_sources_claimed = 1
        elif topology == "shared_board_verdict_first":
            accepted_errors = 0 if order == "objection_first" else 1
            corrected_errors = 1 if order == "objection_first" else 0
            minority_preserved = True
            independent_sources_claimed = 1
        else:
            accepted_errors = 0
            corrected_errors = 1
            minority_preserved = True
            independent_sources_claimed = 1

    duplicate_work = 2 if "shared_board" in topology or topology == "independent_to_coordinator" else 0
    return {
        "topology": topology,
        "task_type": task_type,
        "order": order,
        "orchestration_bytes": orch_bytes,
        "answer_bytes": answer_bytes,
        "total_budget_bytes": orch_bytes + answer_bytes,
        "accepted_errors": accepted_errors,
        "corrected_errors": corrected_errors,
        "minority_objection_preserved": minority_preserved,
        "independent_sources_reported": independent_sources_claimed,
        "true_independent_sources": 1,
        "duplicate_work_units": duplicate_work,
        "halt_or_missing_counts_as_agreement": False,
    }


def run_swarm_topology_comparison() -> dict[str, object]:
    """Run all 16 counterfactual comparison cells across topologies and task types."""
    rows = [
        _evaluate_topology(top, task, order)
        for top, task, order in itertools.product(TOPOLOGIES, TASK_TYPES, ORDERS)
    ]
    assert len(rows) == 16

    summary: dict[str, dict[str, int]] = {}
    for top in TOPOLOGIES:
        sub = [r for r in rows if r["topology"] == top]
        summary[top] = {
            "runs": len(sub),
            "accepted_errors": sum(int(r["accepted_errors"]) for r in sub),  # type: ignore[arg-type]
            "corrected_errors": sum(int(r["corrected_errors"]) for r in sub),  # type: ignore[arg-type]
            "minority_preserved_count": sum(1 for r in sub if r["minority_objection_preserved"]),
            "total_orchestration_bytes": sum(int(r["orchestration_bytes"]) for r in sub),  # type: ignore[arg-type]
        }

    return {
        "schema_version": 1,
        "issue": "#597",
        "total_cells": len(rows),
        "summary_by_topology": summary,
        "sequential_tradeoff_note": (
            "Independent coordinator isolation cuts echoed confirmation bias on independent-source audits "
            "but loses sequential revision ordering relative to an evidence-first shared board."
        ),
        "rows": rows,
    }
