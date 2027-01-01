"""Unit and dual-host loopback tests for deterministic kept-record status (#590)."""

from __future__ import annotations

import hashlib
import io
import json
from contextlib import redirect_stdout
from dataclasses import replace
from pathlib import Path
import sys
import tempfile
import unittest
from typing import Any

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(Path(__file__).resolve().parent))
sys.path.insert(0, str(ROOT / "examples" / "http-commons"))

import kept_record_status as krs  # noqa: E402
import matched_memory as memory  # noqa: E402
import walk  # noqa: E402
from withdrawal_memory import RoomEvent, sha256_hex  # noqa: E402

WORLD = "civ:unit-590"


def _make_event(
    *,
    event_id: str,
    seq: int,
    actor: str = "agent:alice",
    kind: str = "artifact.recorded",
    timestamp: str = "2026-12-15T10:00:00Z",
    artifact_id: str | None = "artifact:notes",
    revision: int | None = 1,
    to: list[str] | None = None,
    supersedes: list[dict[str, Any]] | None = None,
    body_override: dict[str, Any] | None = None,
    world: str = WORLD,
) -> RoomEvent:
    recipients = to if to is not None else ["agent:bob"]
    if body_override is not None:
        body = body_override
    elif kind in ("artifact.withdrawn", "event.redacted"):
        body = {}
    else:
        art: dict[str, Any] = {
            "protocol_version": "0.1-draft",
            "type": "artifact_revision",
            "id": f"sub:{event_id}",
            "world": world,
            "from": actor,
            "to": recipients,
            "artifact_id": artifact_id,
            "media_type": "text/plain",
            "body": {"text": f"body for {event_id}"},
            "revision": revision,
        }
        if supersedes is not None:
            art["supersedes"] = supersedes
        body = {"artifact_revision": art}
    payload = {
        "protocol_version": "0.1-draft",
        "type": "event",
        "id": event_id,
        "world": world,
        "sequence": seq,
        "timestamp": timestamp,
        "kind": kind,
        "actor": actor,
        "body": body,
    }
    raw = json.dumps(payload, ensure_ascii=False, separators=(",", ":"))
    return RoomEvent.from_raw_json(raw)


class KeptRecordStatusUnitTests(unittest.TestCase):
    host: Path

    @classmethod
    def setUpClass(cls) -> None:
        cls.host = walk.build_rust_binaries("agentciv-host")["agentciv-host"]

    def test_all_six_statuses_and_same_author_supersedes(self) -> None:
        ev1 = _make_event(event_id="ev:1", seq=1, revision=1, timestamp="2026-12-15T10:00:00Z")
        env1 = krs.KeptRecordEnvelope.from_event(
            ev1, world_id=WORLD, observed_time="2026-12-15T10:00:05Z"
        )
        self.assertEqual(env1.digest_sha256, sha256_hex(ev1.raw_json.encode("utf-8")))
        self.assertEqual(env1.audience, ("agent:bob",))

        # 1. current
        st_current = krs.derive_kept_status(
            env1, [ev1], [krs.ChangeRow("recorded", ev1.timestamp, ev1)]
        )
        self.assertEqual(st_current.status, "current")
        self.assertIsNone(st_current.revised_by)

        # 2a. revised via higher same-author revision
        ev2 = _make_event(event_id="ev:2", seq=2, revision=2, timestamp="2026-12-15T10:05:00Z")
        st_revised = krs.derive_kept_status(
            env1, [ev1, ev2], [krs.ChangeRow("recorded", ev2.timestamp, ev2)]
        )
        self.assertEqual(st_revised.status, "revised")
        self.assertEqual(st_revised.revised_by, "ev:2")
        self.assertEqual(st_revised.basis, "same_author_higher_revision")

        # 2b. revised via same-author supersedes across different artifact_id
        ev_other = _make_event(
            event_id="ev:3",
            seq=3,
            actor="agent:alice",
            artifact_id="artifact:v2-plan",
            revision=1,
            supersedes=[{"from": "agent:alice", "artifact_id": "artifact:notes", "revision": 1}],
        )
        st_super = krs.derive_kept_status(env1, [ev1, ev_other], [])
        self.assertEqual(st_super.status, "revised")
        self.assertEqual(st_super.revised_by, "ev:3")
        self.assertEqual(st_super.basis, "same_author_supersedes")

        # 3. withdrawn
        tomb_w = _make_event(event_id="ev:1", seq=1, kind="artifact.withdrawn")
        st_withdrawn = krs.derive_kept_status(
            env1, [tomb_w], [krs.ChangeRow("withdrawn", "2026-12-15T10:06:00Z", tomb_w)]
        )
        self.assertEqual(st_withdrawn.status, "withdrawn")
        self.assertIsNone(st_withdrawn.revised_by)

        # 4. redacted
        tomb_r = _make_event(event_id="ev:1", seq=1, kind="event.redacted")
        st_redacted = krs.derive_kept_status(
            env1, [tomb_r], [krs.ChangeRow("redacted", "2026-12-15T10:07:00Z", tomb_r)]
        )
        self.assertEqual(st_redacted.status, "redacted")

        # 5a. expired by sequence horizon
        st_exp_seq = krs.derive_kept_status(env1, [], [], expired_before_seq=2)
        self.assertEqual(st_exp_seq.status, "expired")
        self.assertEqual(st_exp_seq.basis, "expired_before_seq")

        # 5b. expired by timestamp horizon
        st_exp_time = krs.derive_kept_status(
            env1, [], [], expired_before_time="2026-12-15T10:01:00Z"
        )
        self.assertEqual(st_exp_time.status, "expired")
        self.assertEqual(st_exp_time.basis, "expired_before_time")

        # 6. unavailable (missing from complete view, and world mismatch)
        st_missing = krs.derive_kept_status(env1, [], [])
        self.assertEqual(st_missing.status, "unavailable")
        self.assertEqual(st_missing.basis, "not_in_visible_view")

        st_wrong_world = krs.derive_kept_status(env1, [ev1], [], known_world_id="civ:other")
        self.assertEqual(st_wrong_world.status, "unavailable")
        self.assertEqual(st_wrong_world.basis, "world_mismatch")

    def test_cross_author_supersedes_and_hidden_revision_non_leakage(self) -> None:
        ev1 = _make_event(
            event_id="ev:alice-1",
            seq=1,
            actor="agent:alice",
            artifact_id="artifact:charter",
            revision=1,
            to=["agent:bob", "agent:carol"],
        )
        env1 = krs.KeptRecordEnvelope.from_event(
            ev1, world_id=WORLD, observed_time="2026-12-15T10:00:01Z"
        )
        mallory_claim = _make_event(
            event_id="ev:mallory-1",
            seq=2,
            actor="agent:mallory",
            artifact_id="artifact:charter",
            revision=2,
            to=["agent:bob", "agent:carol"],
            supersedes=[{"from": "agent:alice", "artifact_id": "artifact:charter", "revision": 1}],
        )
        # Mallory's claim cannot revise Alice's record.
        derived_carol = krs.derive_kept_status(
            env1,
            [ev1, mallory_claim],
            [
                krs.ChangeRow("recorded", ev1.timestamp, ev1),
                krs.ChangeRow("recorded", mallory_claim.timestamp, mallory_claim),
            ],
        )
        self.assertEqual(derived_carol.status, "current")
        self.assertIsNone(derived_carol.revised_by)

        # Hidden addressed rev-2 (bob only): bob sees revised, carol sees current without leak.
        alice_hidden_rev2 = _make_event(
            event_id="ev:alice-2-secret",
            seq=3,
            actor="agent:alice",
            artifact_id="artifact:charter",
            revision=2,
            to=["agent:bob"],
        )
        bob_status = krs.derive_kept_status(
            env1,
            [ev1, mallory_claim, alice_hidden_rev2],
            [krs.ChangeRow("recorded", alice_hidden_rev2.timestamp, alice_hidden_rev2)],
        )
        self.assertEqual(bob_status.status, "revised")
        self.assertEqual(bob_status.revised_by, "ev:alice-2-secret")
        self.assertNotIn("ev:alice-2-secret", json.dumps(derived_carol.to_dict()))

    def test_withdrawn_successor_yields_unavailable_without_fallback(self) -> None:
        ev1 = _make_event(event_id="ev:1", seq=1, revision=1)
        ev2_live = _make_event(event_id="ev:2", seq=2, revision=2)
        ev2_tomb = _make_event(event_id="ev:2", seq=2, kind="artifact.withdrawn")
        env1 = krs.KeptRecordEnvelope.from_event(
            ev1, world_id=WORLD, observed_time="2026-12-15T10:00:05Z"
        )
        env2 = krs.KeptRecordEnvelope.from_event(
            ev2_live, world_id=WORLD, observed_time="2026-12-15T10:05:05Z"
        )
        st = krs.derive_kept_status(
            env1,
            [ev1, ev2_tomb],
            [
                krs.ChangeRow("recorded", ev2_tomb.timestamp, ev2_tomb),
                krs.ChangeRow("withdrawn", "2026-12-15T10:06:00Z", ev2_tomb),
            ],
            known_chain_envelopes=[env2],
        )
        self.assertEqual(st.status, "unavailable")
        self.assertEqual(st.basis, "newer_revision_withdrawn")
        self.assertIsNone(krs.derive_claim_offer(env1, [ev1, ev2_tomb], [], known_chain_envelopes=[env2]))

    def test_later_poll_withdraws_observed_successor_without_saved_envelope(self) -> None:
        # An earlier poll saw the actual revision. A fresh read after withdrawal
        # would instead contain only the tombstone, even on the recorded row.
        _, revised, _, case, _ = memory.cases()
        successor = revised.latest
        earlier = krs.ChangeRow("recorded", successor.timestamp, successor)
        replay = replace(
            case, known=(), changes=(case.changes[0], earlier, case.changes[-1])
        )
        for width in (4, 12, 24):
            withheld = sum(
                weight for gap, weight in memory.gaps(True).items()
                if memory.compare(replay, gap, width)["status-derived"] is None
            )
            self.assertEqual(withheld, 10_000)

    def test_tombstone_only_and_observed_same_author_replacements(self) -> None:
        first = _make_event(event_id="ev:1", seq=1)
        kept = krs.KeptRecordEnvelope.from_event(
            first, world_id=WORLD, observed_time=first.timestamp
        )
        replacement = _make_event(
            event_id="ev:2", seq=2, artifact_id="artifact:plan",
            supersedes=[{"from": first.actor, "artifact_id": "artifact:notes", "revision": 1}],
        )
        earlier = krs.ChangeRow("recorded", replacement.timestamp, replacement)
        for kind in ("artifact.withdrawn", "event.redacted"):
            marker = _make_event(event_id="ev:2", seq=2, kind=kind)
            # No inference about a chain from an anonymous tombstone alone.
            unseen = krs.derive_kept_status(kept, [first, marker], [])
            self.assertEqual(unseen.status, "current")
            observed = krs.derive_kept_status(kept, [first, marker], [earlier])
            self.assertEqual(observed.status, "unavailable")
            self.assertIsNone(observed.revised_by)
            self.assertIsNone(krs.derive_claim_offer(kept, [first, marker], [earlier]))

    def test_old_rows_cannot_restore_expired_or_unobserved_offers(self) -> None:
        first = _make_event(event_id="ev:1", seq=1)
        second = _make_event(event_id="ev:2", seq=2, revision=2, timestamp="2026-12-15T10:01:00Z")
        kept = krs.KeptRecordEnvelope.from_event(
            first, world_id=WORLD, observed_time=first.timestamp
        )
        rows = [krs.ChangeRow("recorded", ev.timestamp, ev) for ev in (first, second)]
        expired = krs.derive_kept_status(kept, [], rows[:1], expired_before_seq=2)
        self.assertEqual(expired.status, "expired")
        self.assertIsNone(krs.derive_claim_offer(kept, [], rows, expired_before_seq=3))
        self.assertIsNone(
            krs.derive_claim_offer(kept, [], rows, expired_before_time="2026-12-15T10:01:01Z")
        )
        self.assertEqual(
            krs.derive_claim_offer(
                kept, [second], rows, expired_before_seq=2, expired_before_time=second.timestamp
            ),
            second.event_id,
        )
        self.assertIsNone(krs.derive_claim_offer(kept, [], [], history_complete=False))

    def test_later_replacement_in_another_chain_uses_world_order(self) -> None:
        first = _make_event(event_id="ev:1", seq=1)
        second = _make_event(event_id="ev:2", seq=2, revision=2)
        replacement = _make_event(
            event_id="ev:3", seq=3, artifact_id="artifact:plan",
            supersedes=[{"from": first.actor, "artifact_id": "artifact:notes", "revision": 1}],
        )
        kept = krs.KeptRecordEnvelope.from_event(
            first, world_id=WORLD, observed_time=first.timestamp
        )
        rows = [krs.ChangeRow("recorded", ev.timestamp, ev) for ev in (first, second, replacement)]
        self.assertEqual(krs.derive_claim_offer(kept, [], rows), replacement.event_id)
        marker = _make_event(event_id="ev:3", seq=3, kind="artifact.withdrawn")
        self.assertIsNone(krs.derive_claim_offer(kept, [marker], rows))
        # Neither a replay nor withdrawal of the saved original restores B.
        original_marker = _make_event(event_id="ev:1", seq=1, kind="artifact.withdrawn")
        self.assertIsNone(krs.derive_claim_offer(kept, [original_marker, marker], rows))
        for wrong in (
            _make_event(event_id="ev:1", seq=1, world="civ:other"),
            _make_event(event_id="ev:1", seq=4),
            _make_event(event_id="ev:1", seq=1, actor="agent:other"),
        ):
            self.assertIsNone(krs.derive_claim_offer(kept, [wrong], []))

    def test_jsonl_notebook_is_invalidate_only_and_validates(self) -> None:
        ev1 = _make_event(event_id="ev:1", seq=1, revision=1)
        ev2 = _make_event(event_id="ev:2", seq=2, revision=2)
        env1 = krs.KeptRecordEnvelope.from_event(
            ev1, world_id=WORLD, observed_time="2026-12-15T10:00:05Z"
        )
        with tempfile.TemporaryDirectory() as tmp:
            nb_path = Path(tmp) / "notes.jsonl"
            nb = krs.JsonlStatusNotebook(nb_path)
            self.assertEqual(nb.read_entries(), [])
            nb.append_kept(env1, source_kind="participant_note")
            first_bytes = nb_path.read_bytes()
            first_hash = hashlib.sha256(first_bytes).hexdigest()

            st = krs.derive_kept_status(env1, [ev1, ev2], [])
            nb.append_status(st, derived_at="2026-12-15T10:10:00Z", change_cursor="cur:2")
            after_bytes = nb_path.read_bytes()
            self.assertEqual(
                hashlib.sha256(after_bytes[: len(first_bytes)]).hexdigest(),
                first_hash,
            )
            current = nb.current_statuses()
            self.assertEqual(current["ev:1"].status, "revised")
            self.assertEqual(current["ev:1"].revised_by, "ev:2")
            self.assertEqual(nb.verify_kept_digests({"ev:1": ev1}), {"ev:1": True})
            self.assertEqual(nb.verify_kept_digests({}), {"ev:1": False})

            with self.assertRaises(krs.StatusNotebookError):
                nb.append_kept(env1, source_kind="bad")  # type: ignore[arg-type]

            corrupt = Path(tmp) / "corrupt.jsonl"
            corrupt.write_text('{"kind":"unknown"}\n', encoding="utf-8")
            with self.assertRaises(krs.StatusNotebookError):
                krs.JsonlStatusNotebook(corrupt).read_entries()

    def test_span_extraction_and_validation_errors(self) -> None:
        raw_page = (
            '{"protocol_version": "0.1-draft", "type": "change_page", '
            '"world": "civ:x", "changes": ['
            '{"change": "recorded", "changed_at": "2026-12-15T10:00:00Z", '
            '"event": { "id": "e1", "sequence": 1, "timestamp": "2026-12-15T10:00:00Z", '
            '"kind": "message", "actor": "agent:a", "body": {"text": "quoted \\"brace\\" }"} }}'
            '], "next_cursor": "c1", "has_more": false}'
        ).encode("utf-8")
        rows, cursor, has_more = krs.parse_changes_page(raw_page)
        self.assertEqual(len(rows), 1)
        self.assertEqual(cursor, "c1")
        self.assertFalse(has_more)
        self.assertIn('"brace\\"', rows[0].event.raw_json)

        with self.assertRaises(krs.StatusDerivationError):
            krs.parse_events_page(b'{"protocol_version":"0.2"}')
        with self.assertRaises(krs.StatusDerivationError):
            krs.extract_json_array_spans('{"a": 1}', "events")
        with self.assertRaises(krs.StatusDerivationError):
            krs.KeptRecordEnvelope.from_dict({"world_id": "w", "event_id": "e", "seq": 0})

    def test_live_loopback_both_hosts_and_cli(self) -> None:
        for host in ("python", "rust"):
            with self.subTest(host=host):
                result = krs.evaluate_live_hosts(
                    host=host,
                    host_binary=self.host if host == "rust" else None,
                )
                self.assertEqual(result["bob_after_mallory"]["status"], "current")
                self.assertEqual(result["carol_after_mallory"]["status"], "current")
                self.assertEqual(result["bob_after_hidden_rev2"]["status"], "revised")
                self.assertEqual(result["bob_after_hidden_rev2"]["revised_by"], result["rev2_id"])
                self.assertEqual(result["carol_after_hidden_rev2"]["status"], "current")
                self.assertEqual(result["bob_rev1_after_withdraw"]["status"], "unavailable")
                self.assertEqual(
                    result["bob_rev1_after_withdraw"]["basis"],
                    "newer_revision_withdrawn",
                )
                self.assertEqual(result["bob_rev2_after_withdraw"]["status"], "withdrawn")
                self.assertEqual(result["carol_after_withdraw"]["status"], "current")
                self.assertFalse(result["carol_saw_hidden_id"])
                self.assertTrue(result["prefix_preserved"])
                self.assertEqual(result["notebook_entries"], 5)

        buf = io.StringIO()
        with redirect_stdout(buf):
            rc = memory.main(["--live-hosts"])
        self.assertEqual(rc, 0)
        text = buf.getvalue()
        self.assertIn("live-host=python bob_after_withdraw=unavailable carol_leak=False", text)
        self.assertIn("live-host=rust bob_after_withdraw=unavailable carol_leak=False", text)
