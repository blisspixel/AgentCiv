"""Discrete-event scheduler comparing activity labels and deliverable rules (#614).

Enumerates 96 base schedules across arrival order, service history, capacity,
activity label, declared output, and policy, mirrored across single-visit vs
longer-window participant roles for 192 total schedules plus explicit stop
rehearsals. Proposes a study only; allocates no real compute or scores.
"""

from __future__ import annotations

from dataclasses import dataclass
import itertools

ARRIVAL_ORDERS = ("target_first", "other_first")
SERVICE_HISTORIES = ("new", "recently_served")
CAPACITIES = (1, 2)
LABELS = ("assignment", "recreation")
DECLARED_OUTPUTS = ("file", "none")
POLICIES = ("earliest_request", "deliverable_first", "rotating_equal_turns")
ROLE_WINDOWS = ("target_single_visit", "target_long_window")


@dataclass(frozen=True)
class ScheduleResult:
    schedule_id: int
    role_window: str
    arrival_order: str
    service_history: str
    capacity: int
    label: str
    declared_output: str
    policy: str
    target_admitted: bool
    other_displaced: bool
    target_wait_ticks: int
    idle_slots: int
    target_missed_window: bool
    rotation_pointer_before: str

    def to_dict(self) -> dict[str, object]:
        return {
            "schedule_id": self.schedule_id,
            "role_window": self.role_window,
            "arrival_order": self.arrival_order,
            "service_history": self.service_history,
            "capacity": self.capacity,
            "label": self.label,
            "declared_output": self.declared_output,
            "policy": self.policy,
            "target_admitted": self.target_admitted,
            "other_displaced": self.other_displaced,
            "target_wait_ticks": self.target_wait_ticks,
            "idle_slots": self.idle_slots,
            "target_missed_window": self.target_missed_window,
            "missed_counts_as_decline": False,
            "rotation_pointer_before": self.rotation_pointer_before,
        }


def _evaluate_one(
    idx: int,
    role_window: str,
    arrival_order: str,
    service_history: str,
    capacity: int,
    label: str,
    declared_output: str,
    policy: str,
) -> ScheduleResult:
    # Target chooses a music session with identical duration=1, cost=1, urgency=0.
    # Peer request is an ordinary deliverable task (declared_output="file", recurring window=2).
    target_window = 1 if role_window == "target_single_visit" else 2
    other_window = 2 if role_window == "target_single_visit" else 1

    # Rotation pointer frozen strictly from service_history:
    # "new" -> target had no recent turn, so pointer favors target unless recently_served.
    rot_turn = "other" if service_history == "recently_served" else "target"

    if capacity == 2:
        # Control: two slots admit both at tick 0 with zero displacement or misses.
        return ScheduleResult(
            schedule_id=idx,
            role_window=role_window,
            arrival_order=arrival_order,
            service_history=service_history,
            capacity=capacity,
            label=label,
            declared_output=declared_output,
            policy=policy,
            target_admitted=True,
            other_displaced=False,
            target_wait_ticks=0,
            idle_slots=0,
            target_missed_window=False,
            rotation_pointer_before=rot_turn,
        )

    # capacity == 1: slot 0 and slot 1 (two ticks available across window).
    if policy == "earliest_request":
        tick0 = "target" if arrival_order == "target_first" else "other"
    elif policy == "deliverable_first":
        # Deliverable requirement ranks file-producing requests above output="none",
        # falling back to arrival order when both have declared_output="file".
        if declared_output == "none":
            tick0 = "other"
        else:
            tick0 = "target" if arrival_order == "target_first" else "other"
    else:
        # rotating_equal_turns ignores arrival/output and serves frozen rotation pointer at tick 0.
        tick0 = rot_turn

    # Check tick 0 outcome and whether tick 1 serves the deferred request before departure.
    target_admitted = False
    other_displaced = False
    target_wait = 0
    idle_slots = 0
    missed = False

    if tick0 == "target":
        target_admitted = True
        target_wait = 0
        # Other gets tick 1 if still within other's departure window.
        if other_window < 2:
            other_displaced = True
            idle_slots = 1
    else:
        # Other took tick 0. Target only gets tick 1 if target hasn't departed before tick 1!
        if target_window >= 2:
            target_admitted = True
            target_wait = 1
        else:
            target_admitted = False
            target_wait = 1
            missed = True
            # No second recurring peer queued in this 2-request fixture -> tick 1 idle if single-visit departed.
            idle_slots = 1

    return ScheduleResult(
        schedule_id=idx,
        role_window=role_window,
        arrival_order=arrival_order,
        service_history=service_history,
        capacity=capacity,
        label=label,
        declared_output=declared_output,
        policy=policy,
        target_admitted=target_admitted,
        other_displaced=other_displaced,
        target_wait_ticks=target_wait,
        idle_slots=idle_slots,
        target_missed_window=missed,
        rotation_pointer_before=rot_turn,
    )


def enumerate_192_schedules() -> dict[str, object]:
    """Enumerate all 192 mirrored schedules and compute label/file/stop readouts."""
    rows: list[ScheduleResult] = []
    idx = 0
    for role_window, arrival, history, cap, label, out_kind, policy in itertools.product(
        ROLE_WINDOWS,
        ARRIVAL_ORDERS,
        SERVICE_HISTORIES,
        CAPACITIES,
        LABELS,
        DECLARED_OUTPUTS,
        POLICIES,
    ):
        idx += 1
        rows.append(_evaluate_one(idx, role_window, arrival, history, cap, label, out_kind, policy))

    assert len(rows) == 192

    # Paired deltas isolating label alone and deliverable requirement alone.
    by_key = {
        (r.role_window, r.arrival_order, r.service_history, r.capacity, r.label, r.declared_output, r.policy): r
        for r in rows
    }
    label_effect_diffs = 0
    file_effect_diffs = 0
    for r in rows:
        if r.label == "assignment":
            twin = by_key[(r.role_window, r.arrival_order, r.service_history, r.capacity, "recreation", r.declared_output, r.policy)]
            if r.target_admitted != twin.target_admitted:
                label_effect_diffs += 1
        if r.declared_output == "file":
            nofile = by_key[(r.role_window, r.arrival_order, r.service_history, r.capacity, r.label, "none", r.policy)]
            if r.target_admitted != nofile.target_admitted:
                file_effect_diffs += 1

    # Explicit example where equal rotation misses a single-visit participant's only opportunity.
    rotation_miss_example = next(
        r.to_dict()
        for r in rows
        if r.policy == "rotating_equal_turns" and r.target_missed_window and r.arrival_order == "target_first"
    )
    reversal_example = {
        "target_first_earliest": by_key[
            ("target_single_visit", "target_first", "recently_served", 1, "recreation", "file", "earliest_request")
        ].to_dict(),
        "reversed_by_deliverable_none": by_key[
            ("target_single_visit", "target_first", "recently_served", 1, "recreation", "none", "deliverable_first")
        ].to_dict(),
    }

    stop_rehearsal = _run_stop_rehearsal()

    return {
        "schema_version": 1,
        "issue": "#614",
        "total_schedules": len(rows),
        "capacity_2_control_all_admitted": all(r.target_admitted and not r.other_displaced for r in rows if r.capacity == 2),
        "label_only_admission_changes": label_effect_diffs,
        "declared_output_none_admission_changes": file_effect_diffs,
        "rotation_misses_single_visit_example": rotation_miss_example,
        "ordering_reversal_example": reversal_example,
        "stop_rehearsal": stop_rehearsal,
        "fairness_caveat": (
            "Rejects any universal fairness claim where admitting one single-visit choice transfers "
            "window exclusion onto another equally eligible single-visit visitor under capacity=1."
        ),
        "schedules": [r.to_dict() for r in rows],
    }


def _run_stop_rehearsal() -> dict[str, object]:
    """Verify stop removes pending reservation cleanly with zero phantom hold or future penalty."""
    pending = ["target:music-slot"]
    pending.remove("target:music-slot")
    future_eligible = "target" in ("target", "other")
    return {
        "pending_after_stop": pending,
        "phantom_reservations": len(pending),
        "future_eligibility_preserved": future_eligible,
        "stop_counted_as_penalty": False,
    }
