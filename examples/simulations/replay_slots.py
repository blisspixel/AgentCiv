"""Compare first-tick holds with open scheduling. All inputs are invented."""

from __future__ import annotations

import json
from dataclasses import asdict
from itertools import product

from schedule_no_deliverable import Queue, Request
from slot_answers import STOPS, Case, Outcome, answer, cases


def run(c: Case) -> Outcome:
    q = Queue(c.policy, c.capacity, c.turn)
    order = ("target", "other") if c.first == "target" else ("other", "target")
    for seat in order:
        if seat == c.invited and c.response in ("absent", "declined"):
            continue
        if seat == "target":
            q.request(Request(seat, c.output, c.target_last))
        else:
            q.request(Request(seat, "file", c.other_last))
    if c.response == "withdrawn":
        q.stop(c.invited)
    hold = c.rule != "open" and c.response in ("absent", "request")
    q.dispatch(0, reserve_for=c.invited if hold else None)
    empty_hold = hold and c.invited not in q.active
    if empty_hold and c.rule == "release":
        q.dispatch(0)
    unused = int(empty_hold and len(q.active) < c.capacity)
    started = dict.fromkeys(q.finish(), 0)
    q.dispatch(1)
    started.update(dict.fromkeys(q.finish(), 1))
    deferred = {event.seat for event in q.attempt_history if event.status == "deferred"}

    def status(seat: str) -> str:
        if seat == c.invited and c.response in ("absent", "declined"):
            if seat in q.current_status:
                raise ValueError("unexpected attempt")
            return c.response
        return q.current_status[seat]

    return Outcome(
        status("target"), status("other"), started.get("target"), started.get("other"),
        "target" in deferred, "other" in deferred, 2 * c.capacity - len(started), unused,
    )


def stop_case(kind: str, seat: str, reenter: bool) -> dict[str, object]:
    """One fictional shared deadline. Only an explicit new request starts another attempt."""
    peer = "other" if seat == "target" else "target"
    q = Queue("earliest_request", 1, "target")
    before = q.stop(seat)
    second = kind in ("stop_deferred", "missed")
    if second:
        q.request(Request(peer, "file", 0))
    if kind not in ("absent", "declined"):
        q.request(Request(seat, "none", 0))
    if not second:
        q.request(Request(peer, "file", 0))
    if kind == "withdrawn":
        q.stop(seat)
    q.dispatch(0)
    if kind in ("interrupted", "stop_deferred"):
        q.stop(seat)
        q.dispatch(0)
    served = q.finish()
    q.dispatch(1)
    late = q.finish()
    after = q.stop(seat)
    first = tuple(e.status for e in q.attempt_history if e.seat == seat)
    observed = (first, q.current_status[peer], 2 - len(served) - len(late))
    if observed != STOPS[kind] or before != "absent" or after != "absent" or late:
        raise ValueError("stop mismatch")
    if reenter:
        q.request(Request(seat, "none", 2))
    q.dispatch(2)
    returned = q.finish()
    history = [(e.attempt, e.status) for e in q.attempt_history if e.seat == seat]
    expected = [(1, status) for status in first]
    if reenter:
        attempt = 2 if first else 1
        expected.extend((attempt, status) for status in ("pending", "active", "completed"))
    if history != expected or returned != ({seat} if reenter else set()):
        raise ValueError("return mismatch")
    return {
        "scenario": kind, "seat": seat, "history": history, "peer": observed[1],
        "first_window_idle": observed[2], "peer_wait": 0 if peer in served else None,
        "seat_wait": 0 if seat in served else None, "requested_again": reenter,
        "tick_two_completed": sorted(returned),
    }


def verify(case: Case, actual: Outcome) -> None:
    if actual != answer(case):
        raise ValueError(f"allocation mismatch: {case}")


def report() -> dict[str, object]:
    schedules = []
    for index, case in enumerate(cases(), 1):
        result = run(case)
        verify(case, result)
        schedules.append({"id": index, **asdict(case), **asdict(result)})
    stops = [
        stop_case(kind, seat, again)
        for kind, seat, again in product(STOPS, ("target", "other"), (False, True))
    ]
    return {"issue": "#614", "fictional": True, "schedules": schedules, "stops": stops}


if __name__ == "__main__":
    print(json.dumps(report(), sort_keys=True))
