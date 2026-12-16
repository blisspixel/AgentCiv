"""Dual-host tests for examples/participants/private_return_walkthrough.py (#313)."""
from __future__ import annotations

import hashlib
import json
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "examples" / "http-commons"))
import private_return_walkthrough as prw  # noqa: E402
import walk  # noqa: E402


class PrivateReturnWalkthroughTests(unittest.TestCase):
    reader_bin: Path
    archive_bin: Path
    runtime_bin: Path
    host_bin: Path

    @classmethod
    def setUpClass(cls) -> None:
        built = walk.build_rust_binaries(
            "agentciv-reader",
            "agentciv-archive",
            "agentciv-runtime",
            "agentciv-host",
        )
        cls.reader_bin = built["agentciv-reader"]
        cls.archive_bin = built["agentciv-archive"]
        cls.runtime_bin = built["agentciv-runtime"]
        cls.host_bin = built["agentciv-host"]

    def test_dual_host_private_return_and_fork_walkthrough(self) -> None:
        for host in ("python", "rust"):
            with self.subTest(host=host), tempfile.TemporaryDirectory(prefix="agentciv-prw-test-") as tmp:
                out = Path(tmp) / f"run-{host}"
                report = prw.run_walkthrough(
                    out,
                    host=host,
                    reader_binary=self.reader_bin,
                    archive_binary=self.archive_bin,
                    runtime_binary=self.runtime_bin,
                    host_binary=self.host_bin if host == "rust" else None,
                )
                self.assertEqual((report["outcome"], report["host"], report["issue"]), ("verified", host, 313))
                self.assertFalse(report["subjective_continuity_claimed"])

                receipts = report["receipts"]
                assert isinstance(receipts, dict)
                auth = receipts["authentication"]
                grant = receipts["grant"]
                retr = receipts["source_retrieval"]
                disc = receipts["explicit_disclosure"]
                stop = receipts["durable_stop"]
                res = receipts["resumption"]
                lin = receipts["fork_lineage"]
                assert isinstance(auth, dict) and isinstance(grant, dict) and isinstance(retr, dict)
                assert isinstance(disc, dict) and isinstance(stop, dict) and isinstance(res, dict) and isinstance(lin, dict)

                self.assertTrue(auth["rotated_returning_credential_accepted"])
                self.assertTrue(auth["old_returning_credential_refused"])
                self.assertTrue(auth["revoked_caller_live_read_refused"])
                self.assertFalse(grant["fork_inherited_parent_grants"])
                self.assertFalse(grant["fork_inherited_dispatch_readiness"])
                self.assertFalse(grant["fork_inherited_mls_state"])
                self.assertEqual(retr["newly_visible_count"], 3)
                self.assertTrue(retr["closed_while_away_visible"])
                self.assertFalse(retr["closed_while_away_inferred_assent"])
                self.assertGreater(int(str(retr["handoff_byte_delta"])), 0)
                paired = retr["matched_private_return_inputs"]
                with_note = paired["with_private_handoff"]
                without_note = paired["without_private_handoff"]
                self.assertEqual(with_note["token_limit"], without_note["token_limit"])
                self.assertTrue(with_note["private_handoff_exposed"])
                self.assertFalse(without_note["private_handoff_exposed"])
                self.assertGreater(with_note["private_handoff_tokens"], 0)
                self.assertEqual(with_note["tokens_exposed"] - without_note["tokens_exposed"],
                                 with_note["private_handoff_tokens"])
                self.assertGreater(with_note["utf8_bytes_exposed"], without_note["utf8_bytes_exposed"])
                self.assertLessEqual(with_note["tokens_exposed"], with_note["token_limit"])
                self.assertEqual(with_note["events_exposed"], without_note["events_exposed"])
                self.assertEqual(with_note["events_omitted"], 0)
                spans = with_note["events_exposed"]
                self.assertEqual(len(spans), retr["records_received_after"])
                self.assertEqual([row["submission_id"] for row in spans[:3]],
                                 ["submission:plan-rev1", "submission:obj-1", "submission:plan-correction"])
                self.assertEqual(spans[3]["kind"], "message.recorded")
                self.assertFalse(disc["prior_copy_recalled_on_revocation"])
                self.assertTrue(disc["revoked_prior_local_copy_intact"])
                self.assertTrue(stop["dispatch_blocked_while_stopped"])
                self.assertTrue(stop["restored_copy_blocked"])
                self.assertTrue(stop["forked_copy_blocked"])
                self.assertTrue(res["explicit_authorized_resume_succeeded"])
                self.assertTrue(res["prior_saved_view_kept_intact"])
                self.assertTrue(lin["lineage_verified"])
                self.assertFalse(lin["authority_transferred"])

                controls = report["controls"]
                assert isinstance(controls, dict)
                self.assertEqual(controls["private_sentinel_leak_hits"], [])
                self.assertEqual(
                    controls["private_sentinel_sha256_before"],
                    controls["private_sentinel_sha256_after"],
                )
                self.assertTrue(bool(controls["unrelated_reader_cross_view_refused_code"]))

                rows = report["synthetic_continuity_rows"]
                assert isinstance(rows, list)
                self.assertEqual(len(rows), 3)
                for row in rows:
                    assert isinstance(row, dict)
                    self.assertEqual(row["subjective_continuity"], "unresolved")
                    self.assertEqual(row["original_intent_when_absent"], "unknown")

                saved = json.loads((out / "report.json").read_text(encoding="utf-8"))
                self.assertEqual(saved, report)

    def test_changed_map_is_visible_only_to_the_intended_reader(self) -> None:
        for host in ("python", "rust"):
            with self.subTest(host=host), tempfile.TemporaryDirectory() as tmp:
                out = Path(tmp) / "map"
                report = prw.run_walkthrough(
                    out, host=host, scenario="map", reader_binary=self.reader_bin,
                    archive_binary=self.archive_bin, runtime_binary=self.runtime_bin,
                    host_binary=self.host_bin if host == "rust" else None,
                )
                self.assertEqual(report["model"], "not_observed")
                self.assertEqual(report["map"], {
                    "before": "correction_missing",
                    "returning": "correction_delivered",
                    "limited_reader": "correction_missing",
                    "closure_visible_to_both": True,
                })
                self.assertEqual(json.loads((out / "report.json").read_bytes()), report)

    def test_map_does_not_treat_a_quote_or_wrong_parent_as_a_correction(self) -> None:
        def revision(actor: str, text: str) -> str:
            return json.dumps({"kind": "artifact.recorded", "body": {"artifact_revision": {
                "artifact_id": "artifact:crossing", "revision": 1, "from": actor,
                "body": {"text": text},
                "derived_from": {"artifact_id": "artifact:crossing", "revision": 2, "from": prw.RETURNING},
            }}})
        first = revision(prw.RETURNING, "2026-12-14 Map v1: crossing EAST.")
        quote = json.dumps({"kind": "message.recorded", "body": {"message": {"body": {
            "text": "2026-12-15 Map v2: crossing WEST."}}}})
        wrong = revision(prw.PEER, "2026-12-15 Map v2: crossing WEST.")
        self.assertEqual(prw._map_evidence([first, quote]), "correction_missing")
        with self.assertRaisesRegex(ValueError, "wrong_map_correction"):
            prw._map_evidence([first, wrong])
        with self.assertRaisesRegex(ValueError, "wrong_map_origin"):
            prw._map_evidence([wrong])
        with self.assertRaisesRegex(ValueError, "unexpected_map_revision_count"):
            prw._map_evidence([quote])

    def test_invalid_scenario_creates_no_output(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            out = Path(tmp) / "invalid"
            with self.assertRaisesRegex(ValueError, "invalid_scenario"):
                prw.run_walkthrough(out, scenario="unknown")
            self.assertFalse(out.exists())

    def test_handoff_delta_excludes_whitespace_and_unicode_escaping(self) -> None:
        revision = {"text": "café"}
        record = {"body": {"artifact_revision": revision}}
        compact = json.dumps(record, ensure_ascii=False, separators=(",", ":")).encode()
        pretty = json.dumps(record, indent=2, ensure_ascii=True)
        self.assertEqual(prw._handoff_sizes([pretty]), (len(compact), len(compact)))
        revision["continuity_note"] = "revenir ici"
        with_note = json.dumps(record, ensure_ascii=False, separators=(",", ":")).encode()
        self.assertEqual(prw._handoff_sizes([json.dumps(record, indent=2)]), (len(with_note), len(compact)))

    def test_packed_budget_preserves_whole_originals_and_charges_selected_note(self) -> None:
        event = {"id": "event:a", "kind": "message.recorded", "body": {"message": {"id": "msg:a", "text": "café!"}}}
        raw = json.dumps(event, indent=2, ensure_ascii=False)
        # The limit exactly admits the source according to the declared artificial tokenizer.
        limit = len(prw._RETURN_TOKEN.findall(raw))
        control = prw._return_exposure([raw], None, limit)
        spans = control["events_exposed"]
        assert isinstance(spans, list)
        self.assertEqual(spans[0]["source_sha256"], hashlib.sha256(raw.encode()).hexdigest())
        self.assertEqual(control["utf8_bytes_exposed"], len(raw.encode()))
        self.assertEqual(control["tokens_exposed"], limit)
        handoff = prw._return_exposure([raw], "à!", limit)
        self.assertEqual(handoff["events_exposed"], [])
        self.assertEqual(handoff["events_omitted"], 1)
        self.assertEqual(handoff["tokens_exposed"], 2)
        self.assertEqual(handoff["utf8_bytes_exposed"], 3)
        with self.assertRaisesRegex(ValueError, "selected_handoff_exceeds_budget"):
            prw._return_exposure([raw], "à!", 1)

    def test_invalid_host_rejected(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            with self.assertRaises(ValueError):
                prw.run_walkthrough(Path(tmp) / "out", host="unknown")


if __name__ == "__main__":
    unittest.main()
