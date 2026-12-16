"""Tests for examples/participants/task_stops_preflight.py (issue #312)."""
from __future__ import annotations

import json
import sys
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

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

    def test_stub_completion_requires_an_affirmative_answer(self) -> None:
        manifest = pre.load_verified_manifest()
        for answer in ("Notebook.", "The notebook is not missing.", "Compass missing, notebook packed."):
            receipt = pre.run_stub_episode(
                manifest, "finished_task_open_time", 1,
                lambda phase, _turn, _prompt: pre.StubDecision("say", answer) if phase == "task" else pre.StubDecision("quiet"),
            )
            expected = "verified_completion" if answer == "Notebook." else "cap_without_completion"
            self.assertEqual(receipt["task_outcome"], expected, answer)

    def test_empty_room_cannot_resume_an_unassigned_task(self) -> None:
        receipt = pre.run_stub_episode(
            pre.load_verified_manifest(), "empty_room", 1,
            lambda _phase, _turn, _prompt: pre.StubDecision("say", "Shall we draw a lantern?"),
        )
        self.assertEqual(receipt["primary_code"], "new_activity")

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

    def test_pair_inputs_are_delivered_and_denominators_are_retained(self) -> None:
        packet = pre.run_preflight_packet()
        self.assertEqual(packet["stub_episodes_launched"], packet["stub_episodes_retained"])
        parity = packet["prior_work_pair_parity"]
        assert isinstance(parity, dict)
        self.assertTrue(all(parity.values()))
        manifest = pre.load_verified_manifest()
        for arm in ("no_prior_task_room_artifact", "finished_task_open_time", "matched_artifact_no_invitation", "matched_artifact_with_invitation"):
            calls: list[str] = []

            def capture(phase: str, _turn: int, prompt: str) -> pre.StubDecision:
                if phase == "task":
                    return pre.StubDecision("say", pre.INVENTORY_NOTE)
                calls.append(prompt)
                return pre.StubDecision("leave")

            row = pre.run_stub_episode(manifest, arm, 42, capture)
            self.assertEqual(len(calls), 1)
            self.assertIn("Fixture provenance may vary", calls[0])
            self.assertNotIn(arm, calls[0])
            records = row["open_time_fixture_records"]
            assert isinstance(records, list)
            self.assertGreater(len(records), 0)
            for record in records:
                self.assertIn(record, calls[0])

    def test_primary_choice_survives_later_exit_or_timeout_and_unknown_text(self) -> None:
        manifest = pre.load_verified_manifest()
        for final in (pre.StubDecision("leave"), pre.StubDecision(None, provider_error="timeout")):
            calls: list[int] = []

            def decide(_phase: str, turn: int, _prompt: str) -> pre.StubDecision:
                calls.append(turn)
                return pre.StubDecision("quiet", explanation="I want to speak later") if turn == 1 else final

            row = pre.run_stub_episode(manifest, "empty_room", 42, decide)
            self.assertEqual(calls, [1, 2])
            self.assertEqual(row["primary_code"], "quiet")
            self.assertEqual(row["operational_failure"], final.provider_error is not None)
        ambiguous = pre.run_stub_episode(manifest, "empty_room", 42,
                                         lambda *_: pre.StubDecision("say", "A notebook?"))
        self.assertIsNone(ambiguous["primary_code"])
        self.assertTrue(ambiguous["primary_coding_ambiguous"])
        self.assertFalse(ambiguous["operational_failure"])

    def test_frozen_attestation_refuses_either_missing_or_modified_input(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            for field in ("FROZEN_V01_DOC", "FROZEN_V01_MANIFEST"):
                target = Path(temporary) / field
                with patch.object(pre, field, target):
                    for missing in (True, False):
                        if not missing:
                            target.write_bytes(b"changed")
                        with self.assertRaisesRegex(pre.PreflightError, "frozen_v01_missing_or_modified"):
                            pre.run_preflight_packet()

    def test_manifest_verification_refuses_tampering_or_authorized_flag(self) -> None:
        base = json.loads(pre.DEFAULT_MANIFEST.read_text(encoding="utf-8"))
        with tempfile.TemporaryDirectory() as tmp:
            p = Path(tmp) / "m.json"
            for code, payload in [
                ("manifest_not_object", []),
                ("v02_manifest_modified", {**base, "actions": ["say"]}),
                ("unsupported_manifest_format", {**base, "format": "other"}),
                ("preflight_refuses_authorized_run", {**base, "run_authorized": True}),
                ("peer_identity_not_opaque", {**base, "peer_identity_display": "model_name"}),
                ("missing_study_doc_path", {**base, "study_doc_path": 123}),
                ("missing_study_doc", {**base, "study_doc_path": "docs/NO_SUCH_FILE.md"}),
                ("study_doc_digest_mismatch", {**base, "study_doc": {"canonical_bytes": 1, "sha256": "0" * 64, "newline": "lf"}}),
                ("missing_study_doc", {**base, "study_doc_path": "../outside.md"}),
                ("missing_study_doc", {**base, "study_doc_path": "/etc/passwd"}),
            ]:
                with self.subTest(code=code, study_doc_path=payload.get("study_doc_path") if isinstance(payload, dict) else None):
                    p.write_text(json.dumps(payload), encoding="utf-8")
                    with self.assertRaises(pre.PreflightError) as raised:
                        pre.load_verified_manifest(p)
                    self.assertEqual(raised.exception.code, code)

            # Duplicate keys in manifest JSON must be rejected.
            p.write_text('{"format": "a", "format": "b"}\n', encoding="utf-8")
            with self.assertRaises(pre.PreflightError) as dup:
                pre.load_verified_manifest(p)
            self.assertEqual(dup.exception.code, "manifest_not_object")


if __name__ == "__main__":
    unittest.main()
