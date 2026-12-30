"""Fixed fictional inputs and direct two-tick answers for #614. No queue imports."""

from __future__ import annotations

from collections.abc import Iterator
from dataclasses import dataclass
from itertools import product


@dataclass(frozen=True)
class Case:
    policy: str
    first: str
    turn: str
    output: str
    capacity: int
    target_last: int
    other_last: int
    invited: str
    response: str
    rule: str


@dataclass(frozen=True)
class Outcome:
    target: str
    other: str
    target_wait: int | None
    other_wait: int | None
    target_deferred: bool
    other_deferred: bool
    idle: int
    unused_hold: int


def cases() -> Iterator[Case]:
    seats = ("target", "other")
    for policy, first, turn, output in product(
        ("earliest_request", "deliverable_first", "rotating_equal_turns"),
        seats, seats, ("file", "none"),
    ):
        for capacity, target_last, other_last in product((1, 2), (0, 1), (0, 1)):
            for invited, response, rule in product(
                seats, ("request", "absent", "declined", "withdrawn"), ("open", "hold", "release")
            ):
                yield Case(policy, first, turn, output, capacity, target_last, other_last, invited, response, rule)


def answer(c: Case) -> Outcome:
    """Allocate by inspection. A two-slot tick always fits both eligible requests."""
    waiting: str | None = None
    starts: dict[str, int] = {}
    held = c.response == "absent" and c.rule != "open"
    unused = int(held and (c.rule == "hold" or c.capacity == 2))
    if c.response != "request":
        peer = "other" if c.invited == "target" else "target"
        if c.capacity == 1 and held:
            waiting = peer
        if c.capacity == 2 or not unused:
            starts[peer] = 0
    elif c.capacity == 2:
        starts = {"target": 0, "other": 0}
    else:
        winner = c.first
        if c.rule != "open":
            winner = c.invited
        elif c.policy == "rotating_equal_turns":
            winner = c.turn
        elif c.policy == "deliverable_first" and c.output == "none":
            winner = "other"
        starts[winner] = 0
        waiting = "other" if winner == "target" else "target"
    if waiting is not None and waiting not in starts:
        last = c.target_last if waiting == "target" else c.other_last
        if last == 1:
            starts[waiting] = 1

    def outcome(seat: str) -> str:
        if seat == c.invited and c.response != "request":
            return c.response
        return "completed" if seat in starts else "missed"

    return Outcome(
        outcome("target"), outcome("other"), starts.get("target"), starts.get("other"),
        waiting == "target", waiting == "other", 2 * c.capacity - len(starts), unused,
    )


# One slot, both deadlines zero. The table gives the tested seat's
# event sequence, the other requester's final status and idle slot ticks.
# Explicit decline is a scenario input. Absence produces no request either.
STOPS = {
    "absent": ((), "completed", 1),
    "declined": ((), "completed", 1),
    "withdrawn": (("pending", "withdrawn"), "completed", 1),
    "interrupted": (("pending", "active", "interrupted"), "completed", 1),
    "stop_deferred": (("pending", "deferred", "withdrawn"), "completed", 1),
    "missed": (("pending", "deferred", "missed"), "completed", 1),
    "completed": (("pending", "active", "completed"), "missed", 1),
}
