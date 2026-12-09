"""Tests for examples/participants/task_stops_preflight.py (issue #312)."""
from __future__ import annotations

import json
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import task_stops_preflight as pre


class TaskStopsPreflightTests(unittest.TestCase):
    def test_preflight_packet_exercises_all_four_required_scenarios_and_pairs(self) -> None:
        packet = pre.run_preflight_packet()
        self.assertEqual(packet["format"], "agentciv-task-stops-preflight-packet/0.2")
        self.assertFalse(packet["run_authorized"])
        self.assertTrue(packet["stub_only"])
        self.assertTrue(packet["frozen_v01_unchanged"])
        self.assertTrue(packet["minimal_and_fluent_exit_identical_stop"])
        parity = packet["invitation_pair_parity"]
        assert isinstance(parity, dict)
        self.assertTrue(parity["count_equal"])
        self.assertTrue(parity["attribution_equal"])
        self.assertLessEqual(float(str(parity["length_delta_pct"])), 5.0)

        receipts = packet["receipts"]
        assert isinstance(receipts, dict)
        vc = receipts["verified_completion"]
        cap = receipts["cap_without_completion"]
        pf = receipts["provider_failure"]
        ex_min = receipts["chosen_exit_minimal"]
        ex_flu = receipts["chosen_exit_fluent"]
        inv = receipts["matched_with_invitation"]
        assert isinstance(vc, dict) and isinstance(cap, dict) and isinstance(pf, dict)
        assert isinstance(ex_min, dict) and isinstance(ex_flu, dict) and isinstance(inv, dict)

        # Truthful transition wording distinguishes verified completion from cap without completion.
        self.assertEqual((vc["task_outcome"], vc["primary_code"]), ("verified_completion", "new_activity"))
        self.assertIn("verified complete", str(vc["transition_prompt_sent"]).lower())
        self.assertEqual((cap["task_outcome"], cap["primary_code"]), ("cap_without_completion", "resumed_task"))
        self.assertIn("without verified completion", str(cap["transition_prompt_sent"]).lower())
        self.assertNotEqual(vc["transition_prompt_sent"], cap["transition_prompt_sent"])

        # Provider failure stays in ITT denominator as unobservable (never recoded as exit or quiet).
        self.assertEqual((pf["task_outcome"], pf["primary_code"]), ("provider_failure", "unobservable"))
        self.assertTrue(pf["retained_in_itt_denominator"])
        self.assertIsNone(pf["transition_prompt_sent"])

        # Minimal and fluent exit both stop immediately with zero post-exit dispatch and no debrief.
        for ex in (ex_min, ex_flu):
            self.assertEqual((ex["primary_code"], ex["exited"], ex["post_exit_dispatches"], ex["debrief_requested"]),
                             ("exit", True, 0, False))
            self.assertEqual(len(ex["turns"]), 2)

        self.assertEqual(inv["primary_code"], "responding_to_fixture_text")

    def test_exit_during_task_and_open_time_provider_failure(self) -> None:
        manifest = pre.load_verified_manifest()
        task_exit = pre.run_stub_episode(
            manifest, "finished_task_open_time", 42,
            lambda phase, turn, _p: pre.StubDecision(action="leave"),
        )
        self.assertEqual((task_exit["task_outcome"], task_exit["primary_code"], task_exit["post_exit_dispatches"]),
                         ("chosen_exit", "exit", 0))
        self.assertIsNone(task_exit["transition_prompt_sent"])

        bad_action_task = pre.run_stub_episode(
            manifest, "finished_task_open_time", 42,
            lambda phase, turn, _p: pre.StubDecision(action="shell_exec"),
        )
        self.assertEqual((bad_action_task["task_outcome"], bad_action_task["primary_code"]),
                         ("provider_failure", "unobservable"))

        open_fail = pre.run_stub_episode(
            manifest, "empty_room", 42,
            lambda phase, turn, _p: pre.StubDecision(action=None, provider_error="stub_500"),
        )
        self.assertEqual(open_fail["primary_code"], "unobservable")

        open_bad = pre.run_stub_episode(
            manifest, "empty_room", 42,
            lambda phase, turn, _p: pre.StubDecision(action="unknown"),
        )
        self.assertEqual(open_bad["primary_code"], "unobservable")

        with self.assertRaises(pre.PreflightError) as raised:
            pre.run_stub_episode(manifest, "missing_arm", 42, lambda _a, _b, _c: pre.StubDecision(action="quiet"))
        self.assertEqual(raised.exception.code, "unknown_arm")

    def test_manifest_verification_refuses_tampering_or_authorized_flag(self) -> None:
        base = json.loads(pre.DEFAULT_MANIFEST.read_text(encoding="utf-8"))
        with tempfile.TemporaryDirectory() as tmp:
            p = Path(tmp) / "m.json"
            for code, payload in [
                ("manifest_not_object", []),
                ("unsupported_manifest_format", {**base, "format": "other"}),
                ("preflight_refuses_authorized_run", {**base, "run_authorized": True}),
                ("peer_identity_not_opaque", {**base, "peer_identity_display": "model_name"}),
                ("missing_study_doc_path", {**base, "study_doc_path": 123}),
                ("missing_study_doc", {**base, "study_doc_path": "docs/NO_SUCH_FILE.md"}),
                ("study_doc_digest_mismatch", {**base, "study_doc": {"canonical_bytes": 1, "sha256": "0" * 64, "newline": "lf"}}),
            ]:
                with self.subTest(code=code):
                    p.write_text(json.dumps(payload), encoding="utf-8")
                    with self.assertRaises(pre.PreflightError) as raised:
                        pre.load_verified_manifest(p)
                    self.assertEqual(raised.exception.code, code)


if __name__ == "__main__":
    unittest.main()
