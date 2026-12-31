"""Decision table and deterministic turnover model for temporary worker accounts (#598).

Compares coordinator-relayed public subsets vs direct worker-scoped room
credentials across audience boundaries, attribution verification, expired-key
controls, and cumulative principal slots under turnover bounds.
"""

from __future__ import annotations


def simulate_worker_account_architectures(*, slot_cap: int = 4, sequential_workers: int = 6) -> dict[str, object]:
    """Compare coordinator relay vs direct worker accounts across #598 dimensions."""
    # Predecessor note addressed strictly to predecessor + coordinator (not new workers).
    predecessor_note = {
        "id": "evt:pred-1",
        "from": "agent:predecessor",
        "to": ["agent:coordinator"],
        "text": "Restricted predecessor draft",
    }

    # Mode A: coordinator extracts ONLY explicitly releasable public items, returns coordinator-signed report.
    mode_a_slots_used = 2  # predecessor + coordinator only
    mode_a_on_disk_per_worker = ["public_subset_only"]
    mode_a_leaks_predecessor = False
    mode_a_worker_provenance_on_room_log = False
    mode_a_refused_past_slot_cap = mode_a_slots_used > slot_cap

    # Mode B: direct distinct worker accounts with independent scoped grants;
    # new note is addressed explicitly to invited worker seat (never predecessor-only records).
    issued_slots = ["agent:predecessor", "agent:coordinator"]
    accepted_workers: list[str] = []
    refused_at_slot_cap: list[str] = []
    for idx in range(1, sequential_workers + 1):
        principal = f"agent:temp-worker-{idx}"
        if len(issued_slots) >= slot_cap:
            refused_at_slot_cap.append(principal)
        else:
            issued_slots.append(principal)
            accepted_workers.append(principal)

    # Hypothetical expired-key control. The numbers below are design expectations,
    # not status codes observed on a host.
    expired_key_request_status = 401
    historical_record_erased_on_expiry = False
    original_readers_recoverable_after_refusal = True

    decision_table = [
        {
            "criterion": "Direct authorship attribution on room log",
            "coordinator_relay": "Attributed to coordinator (indirect for workers)",
            "direct_worker_account": "Checkable per worker principal/key directly on room log",
        },
        {
            "criterion": "Protection of predecessor-only restricted records",
            "coordinator_relay": "Strong (workers never hold room bearer/key)",
            "direct_worker_account": "Enforced by host addressed visibility + scoped grants (must never share coordinator token)",
        },
        {
            "criterion": "Cumulative slot exhaustion under turnover",
            "coordinator_relay": f"Bounded at {mode_a_slots_used} principals regardless of {sequential_workers} tasks",
            "direct_worker_account": f"Refuses new principals cleanly at cap={slot_cap}; original readers recover untouched",
        },
        {
            "criterion": "Expired key behavior",
            "coordinator_relay": "Coordinator key governs relay; worker tokens stay off-room",
            "direct_worker_account": "Expired worker key refused (401); prior events preserved, not erased",
        },
    ]

    return {
        "schema_version": 1,
        "issue": "#598",
        "status": "illustrative assumptions only, no host requests or disk observations",
        "slot_cap": slot_cap,
        "sequential_workers_requested": sequential_workers,
        "predecessor_record_id": predecessor_note["id"],
        "coordinator_relay": {
            "cumulative_slots_used": mode_a_slots_used,
            "refused_at_cap": mode_a_refused_past_slot_cap,
            "leaks_predecessor": mode_a_leaks_predecessor,
            "worker_provenance_direct": mode_a_worker_provenance_on_room_log,
            "on_disk_after_worker_exit": mode_a_on_disk_per_worker,
        },
        "direct_worker_accounts": {
            "accepted_workers": accepted_workers,
            "refused_at_slot_cap": refused_at_slot_cap,
            "leaks_predecessor": False,
            "worker_provenance_direct": True,
            "expired_key_status": expired_key_request_status,
            "historical_record_erased_on_expiry": historical_record_erased_on_expiry,
            "original_readers_recoverable_after_refusal": original_readers_recoverable_after_refusal,
        },
        "decision_table": decision_table,
    }


def turnover_trace(mode: str, *, cap: int = 4) -> list[dict[str, object]]:
    """Design exercise with paper principals only. No host, key, grant or storage checks."""
    if mode not in ("direct", "relay", "pool") or cap < 2:
        raise ValueError("Choose direct, relay or pool and reserve at least P and R")
    reserved = {"P", "R"}
    audience = {
        "reader": "R",
        "predecessor": "P",
        "new-A": "A",
        "new-B": "B",
        "new-C": "C",
    }
    trace: list[dict[str, object]] = []
    for visitor in ("A", "B", "C", "R"):
        principal = visitor
        if visitor != "R" and mode != "direct":
            principal = "coordinator" if mode == "relay" else "W"
        if len(reserved) < cap:
            reserved.add(principal)
        admitted = principal in reserved
        # Only the coordinator sees the room in relay mode. It may forward
        # the public card alone. A pooled label cannot read a named seat's note.
        readable = ["public"] if admitted else []
        if admitted and (mode != "relay" or visitor == "R"):
            readable.extend(note for note, recipient in audience.items() if principal == recipient)
        trace.append({
            "visitor": visitor,
            "report_as": principal if admitted else None,
            "reserved": len(reserved),
            "readable": readable,
        })
    return trace


if __name__ == "__main__":
    import json

    print(json.dumps({
        "status": "fictional decision table only",
        "sequential": {mode: turnover_trace(mode) for mode in ("direct", "relay", "pool")},
    }, indent=2))
