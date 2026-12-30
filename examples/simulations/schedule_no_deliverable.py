"""Two fictional requests with equal cost, entitlement and duration (#614)."""

from __future__ import annotations

import itertools
from dataclasses import asdict, dataclass, replace

ARRIVAL_ORDERS = ("target_first", "other_first")
SERVICE_HISTORIES = ("new", "recently_served")
CAPACITIES = (1, 2)
LABELS = ("assignment", "recreation")
DECLARED_OUTPUTS = ("file", "none")
POLICIES = ("earliest_request", "deliverable_first", "rotating_equal_turns")
ROLE_WINDOWS = ("target_single_visit", "target_long_window")


@dataclass(frozen=True)
class Request:
    seat: str
    output: str
    last_tick: int


@dataclass(frozen=True)
class AttemptEvent:
    seat: str
    attempt: int
    status: str


class Queue:
    """Requests expire at the next dispatch after their last usable tick."""

    def __init__(self, policy: str, capacity: int, turn: str) -> None:
        if policy not in POLICIES or capacity not in CAPACITIES:
            raise ValueError("invalid schedule")
        self.policy = policy
        self.capacity = capacity
        self.turn = turn
        self.pending: dict[str, Request] = {}
        self.active: set[str] = set()
        # ``expired`` describes the latest attempt per seat, not its history.
        self.expired: set[str] = set()
        self.attempts: dict[str, int] = {}
        self.current_status: dict[str, str] = {}
        self.attempt_history: list[AttemptEvent] = []

    def _record(self, seat: str, status: str) -> None:
        self.current_status[seat] = status
        self.attempt_history.append(AttemptEvent(seat, self.attempts[seat], status))

    def request(self, item: Request) -> None:
        if item.seat in self.pending or item.seat in self.active:
            raise ValueError("duplicate request")
        self.pending[item.seat] = item
        self.expired.discard(item.seat)
        self.attempts[item.seat] = self.attempts.get(item.seat, 0) + 1
        self._record(item.seat, "pending")

    def stop(self, seat: str) -> str:
        if seat in self.active:
            self.active.remove(seat)
            self._record(seat, "interrupted")
            return "interrupted"
        if self.pending.pop(seat, None):
            self._record(seat, "withdrawn")
            return "withdrawn"
        return "absent"

    def priority(self, item: Request) -> int:
        if self.policy == "rotating_equal_turns":
            return int(item.seat != self.turn)
        if self.policy == "deliverable_first":
            return int(item.output != "file")
        return 0

    def dispatch(self, tick: int, *, reserve_for: str | None = None) -> None:
        """An optional first-tick hold lasts only for this dispatch."""
        if reserve_for is not None and (tick != 0 or reserve_for not in ("target", "other")):
            raise ValueError("invalid first-tick hold")
        for item in sorted(self.pending.values(), key=self.priority):
            held = reserve_for is not None and reserve_for != item.seat and reserve_for not in self.active
            if item.last_tick < tick:
                self.expired.add(item.seat)
                del self.pending[item.seat]
                self._record(item.seat, "missed")
            elif len(self.active) + int(held) < self.capacity:
                self.active.add(item.seat)
                del self.pending[item.seat]
                self._record(item.seat, "active")
            elif self.current_status[item.seat] != "deferred":
                self._record(item.seat, "deferred")

    def finish(self) -> set[str]:
        completed = self.active
        self.active = set()
        for seat in sorted(completed):
            self._record(seat, "completed")
        if len(completed) == 1:
            self.turn = "other" if "target" in completed else "target"
        return completed


@dataclass(frozen=True)
class Conditions:
    role_window: str
    arrival_order: str
    service_history: str
    capacity: int
    label: str
    declared_output: str
    policy: str


def _evaluate_one(idx: int, case: Conditions) -> dict[str, object]:
    single = case.role_window == "target_single_visit"
    requests = [
        Request("target", case.declared_output, int(not single)),
        Request("other", "file", int(single)),
    ]
    if case.arrival_order == "other_first":
        requests.reverse()
    turn = "other" if case.service_history == "recently_served" else "target"
    queue = Queue(case.policy, case.capacity, turn)
    for req in requests:
        queue.request(req)

    completed: dict[str, int] = {}
    for tick in (0, 1):
        queue.dispatch(tick)
        completed.update(dict.fromkeys(queue.finish(), tick))
    return {
        **asdict(case),
        "schedule_id": idx,
        "rotation_pointer_before": turn,
        "target_admitted": "target" in completed,
        "other_displaced": "other" in queue.expired,
        "target_wait_ticks": completed.get("target"),
        "other_wait_ticks": completed.get("other"),
        "idle_slots": 2 * case.capacity - len(completed),
        "target_missed_window": "target" in queue.expired,
        "missed_counts_as_decline": False,
    }


def _run_stop_rehearsal() -> dict[str, object]:
    queue = Queue("rotating_equal_turns", 1, "target")
    request = Request("target", "none", 2)
    before = queue.stop("target")
    queue.request(request)
    queue.request(Request("other", "file", 0))
    withdrawn = queue.stop("target")
    pending = list(queue.pending)
    queue.dispatch(0)
    phantom = queue.capacity - len(queue.active)
    peer = sorted(queue.finish())
    queue.request(request)
    queue.dispatch(1)
    interruption = queue.stop("target")
    after = sorted(queue.finish())
    queue.request(request)
    queue.dispatch(2)
    return {
        "before_request": before,
        "stop_pending": withdrawn,
        "pending_after_stop": pending,
        "phantom_reservations": phantom,
        "peer_served": peer,
        "active_stop": interruption,
        "completed_after_interruption": after,
        "future_eligibility_preserved": "target" in queue.finish(),
    }


def enumerate_192_schedules() -> dict[str, object]:
    grid = itertools.product(
        ROLE_WINDOWS,
        ARRIVAL_ORDERS,
        SERVICE_HISTORIES,
        CAPACITIES,
        LABELS,
        DECLARED_OUTPUTS,
        POLICIES,
    )
    cases = (Conditions(*values) for values in grid)
    rows = {case: _evaluate_one(i, case) for i, case in enumerate(cases, 1)}
    label_pairs = [
        (r, rows[replace(c, label="recreation")])
        for c, r in rows.items()
        if c.label == "assignment"
    ]
    output_pairs = [
        (r, rows[replace(c, declared_output="none")])
        for c, r in rows.items()
        if c.declared_output == "file"
    ]
    reversal = next(
        (a, b) for a, b in output_pairs if a["target_admitted"] != b["target_admitted"]
    )

    return {
        "schema_version": 2,
        "issue": "#614",
        "total_schedules": len(rows),
        "capacity_2_control_all_admitted": all(
            r["target_admitted"] and not r["other_displaced"]
            for c, r in rows.items()
            if c.capacity == 2
        ),
        "label_only_admission_changes": sum(
            a["target_admitted"] != b["target_admitted"] for a, b in label_pairs
        ),
        "declared_output_none_admission_changes": sum(
            a["target_admitted"] != b["target_admitted"] for a, b in output_pairs
        ),
        "peer_displacement_changes": sum(
            a["other_displaced"] != b["other_displaced"] for a, b in output_pairs
        ),
        "rotation_misses_single_visit_example": next(
            r
            for c, r in rows.items()
            if c.policy == "rotating_equal_turns"
            and r["target_missed_window"]
            and c.arrival_order == "target_first"
        ),
        "ordering_reversal_example": {"file": reversal[0], "none": reversal[1]},
        "stop_rehearsal": _run_stop_rehearsal(),
        "schedules": list(rows.values()),
    }
