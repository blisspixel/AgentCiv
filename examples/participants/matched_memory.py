"""Offline #419 comparison of recent views, private notes and source access."""

from __future__ import annotations

from collections import Counter
from dataclasses import dataclass
from itertools import product

from withdrawal_memory import RoomEvent, build_withdrawal_fixture


@dataclass(frozen=True)
class Case:
    name: str
    note: RoomEvent
    latest: RoomEvent
    withdrawn: frozenset[str]
    expected: str | None


def cases() -> tuple[Case, ...]:
    """Select fixture snapshots explicitly. Never infer authority from a revision."""
    fixture = build_withdrawal_fixture()
    a, b, _ = fixture.pre_withdrawal_events
    _, tombstone, _, c = fixture.post_withdrawal_events
    empty: frozenset[str] = frozenset()
    barred = frozenset([tombstone.event_id])
    return (
        Case("unchanged", a, a, empty, "event:rev-a"),
        Case("revised", a, b, empty, "event:rev-b"),
        Case("withdrawn-note", b, tombstone, barred, None),
        Case("withdrawn-latest", a, tombstone, barred, None),
        Case("new-offer", b, c, barred, "event:rev-c"),
    )


def compare(case: Case, gap: int, window: int) -> dict[str, str | None]:
    """Return event IDs for a current claim. A missing answer stays missing."""
    if window < 1 or gap < 0:
        raise ValueError("expected a positive window and nonnegative gap")
    latest = case.latest
    # The linked reader reserves one slot for this target, even outside
    # the recent window. An exact key and complete index are assumptions.
    linked = None if latest.kind == "artifact.withdrawn" else latest.event_id
    visible = gap < window
    recent = linked if visible else None
    # A visible tombstone must suppress fallback, unlike an absent row.
    private = recent if visible else case.note.event_id
    checked = None if private in case.withdrawn else private
    return {
        "recent": recent,
        "notebook": private,
        "withdrawal-list": checked,
        "version-check": checked if checked == linked else None,
        "linked": linked,
    }


def gaps(changed: bool) -> Counter[int]:
    """Compress equal trailing row counts without losing schedule multiplicity."""
    return Counter(
        sum(rows[1:] if changed else rows) for rows in product(range(10), repeat=4)
    )


def report() -> str:
    lines = [
        "Synthetic current claims per 10000 schedules: correct/stale/withheld",
        "window case recent notebook withdrawal-list version-check linked",
    ]
    schedules = {changed: gaps(changed) for changed in (False, True)}
    fixtures = cases()
    for window in (4, 12, 24):
        for case in fixtures:
            counts: dict[str, Counter[str]] = {}
            for gap, weight in schedules[
                case.latest.event_id != case.note.event_id
            ].items():
                for method, answer in compare(case, gap, window).items():
                    if answer is None:
                        outcome = "withheld"
                    elif answer == case.expected:
                        outcome = "correct"
                    else:
                        outcome = "stale"
                    counts.setdefault(method, Counter())[outcome] += weight
            cells = [
                f"{c['correct']}/{c['stale']}/{c['withheld']}" for c in counts.values()
            ]
            lines.append(" ".join([str(window), case.name, *cells]))
    return "\n".join(lines)


if __name__ == "__main__":
    print(report())
