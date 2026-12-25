"""Offline #419 and #590 comparison of recent views, private notes, derived status, and source access."""

from __future__ import annotations

import argparse
from collections import Counter
from collections.abc import Sequence
from dataclasses import dataclass
from itertools import product

from kept_record_status import (
    ChangeRow,
    KeptRecordEnvelope,
    derive_claim_offer,
    evaluate_live_hosts,
)
from withdrawal_memory import RoomEvent, build_withdrawal_fixture

WORLD_ID = "civ:fixture-419"


@dataclass(frozen=True)
class Case:
    name: str
    note: RoomEvent
    latest: RoomEvent
    withdrawn: frozenset[str]
    expected: str | None
    changes: tuple[ChangeRow, ...]
    known: tuple[KeptRecordEnvelope, ...] = ()


def cases() -> tuple[Case, ...]:
    """Select fixture snapshots explicitly. Never infer authority from a revision."""
    fixture = build_withdrawal_fixture()
    a, b, _ = fixture.pre_withdrawal_events
    _, tombstone, _, c = fixture.post_withdrawal_events
    empty: frozenset[str] = frozenset()
    barred = frozenset([tombstone.event_id])
    observed_b = KeptRecordEnvelope.from_event(
        b,
        world_id=WORLD_ID,
        observed_time="2026-12-15T09:05:00Z",
    )
    return (
        Case(
            "unchanged",
            a,
            a,
            empty,
            "event:rev-a",
            changes=(ChangeRow("recorded", a.timestamp, a),),
        ),
        Case(
            "revised",
            a,
            b,
            empty,
            "event:rev-b",
            changes=(
                ChangeRow("recorded", a.timestamp, a),
                ChangeRow("recorded", b.timestamp, b),
            ),
        ),
        Case(
            "withdrawn-note",
            b,
            tombstone,
            barred,
            None,
            changes=(
                ChangeRow("recorded", tombstone.timestamp, tombstone),
                ChangeRow("withdrawn", "2026-12-15T09:15:00Z", tombstone),
            ),
        ),
        Case(
            "withdrawn-latest",
            a,
            tombstone,
            barred,
            None,
            changes=(
                ChangeRow("recorded", a.timestamp, a),
                ChangeRow("recorded", tombstone.timestamp, tombstone),
                ChangeRow("withdrawn", "2026-12-15T09:15:00Z", tombstone),
            ),
            known=(observed_b,),
        ),
        Case(
            "new-offer",
            b,
            c,
            barred,
            "event:rev-c",
            changes=(
                ChangeRow("recorded", tombstone.timestamp, tombstone),
                ChangeRow("withdrawn", "2026-12-15T09:15:00Z", tombstone),
                ChangeRow("recorded", c.timestamp, c),
            ),
        ),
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
    kept_env = KeptRecordEnvelope.from_event(
        case.note,
        world_id=WORLD_ID,
        observed_time="2026-12-15T09:05:00Z",
    )
    visible_events: tuple[RoomEvent, ...] = (latest,) if visible else ()
    status_derived = derive_claim_offer(
        kept_env,
        visible_events,
        case.changes,
        known_chain_envelopes=case.known,
        history_complete=False,
    )
    return {
        "recent": recent,
        "notebook": private,
        "withdrawal-list": checked,
        "version-check": checked if checked == linked else None,
        "status-derived": status_derived,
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
        "window case recent notebook withdrawal-list version-check status-derived linked",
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


def main(argv: Sequence[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--live-hosts",
        action="store_true",
        help="Also run live loopback change-stream derivation against Python and Rust hosts.",
    )
    args = parser.parse_args(list(argv) if argv is not None else None)
    print(report())
    if args.live_hosts:
        for host in ("python", "rust"):
            result = evaluate_live_hosts(host=host)
            print(f"live-host={host} bob_after_withdraw={result['bob_rev1_after_withdraw']['status']} carol_leak={result['carol_saw_hidden_id']}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
