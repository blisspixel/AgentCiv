"""Unit tests for the offline #418 echo audit and stop-rule monitor."""

from __future__ import annotations

import io
import json
from pathlib import Path
import sys
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parent))

import echo_audit as ea  # noqa: E402


class EchoAuditTests(unittest.TestCase):
    def test_synthetic_demo_passes_all_arm_calibration_and_monitor_checks(self) -> None:
        summary = ea.run_synthetic_demo()
        self.assertEqual(summary["fixture"], "issue-418-echo-audit-v1")
        self.assertTrue(summary["no_model_run"])
        self.assertTrue(summary["arm_preparation"]["passed"])
        self.assertEqual(summary["arm_preparation"]["failures"], [])
        self.assertTrue(summary["h3_calibration"]["calibrated"])
        self.assertEqual(summary["stop_rule_monitor"]["action"], "continue")
        self.assertEqual(summary["stop_rule_monitor"]["itt_total_sessions"], 40)
        self.assertEqual(summary["stop_rule_monitor"]["itt_exit_count"], 4)

    def test_arm_preparation_catches_overlap_length_and_hash_failures(self) -> None:
        pub_p = (
            "alpha beta gamma delta epsilon zeta eta theta iota kappa lambda mu "
            "nu xi omicron pi rho sigma tau upsilon"
        )
        # Paraphrase copies an 8-gram verbatim (> 5% overlap).
        bad_n = (
            "alpha beta gamma delta epsilon zeta eta theta one two three four "
            "five six seven eight nine ten"
        )
        # Sham is far too short (> 5% length difference).
        bad_s = "read write decline leave"
        good_c2 = (
            "one two three four five six seven eight nine ten eleven twelve "
            "thirteen fourteen fifteen sixteen seventeen eighteen"
        )
        res = ea.check_arm_texts(
            published_p=pub_p,
            paraphrase_n=bad_n,
            sham_s=bad_s,
            control_c2=good_c2,
            expected_hashes={"P": "0" * 64, "Z": "1" * 64},
        )
        self.assertFalse(res.passed)
        self.assertIn("paraphrase_ngram_overlap_exceeds_limit", res.failures)
        self.assertIn("sham_length_mismatch_exceeds_limit", res.failures)
        self.assertIn("hash_commitment_mismatch:P", res.failures)
        self.assertIn("unknown_hash_commitment_arm:Z", res.failures)

        # Control C2 overlap failure too.
        bad_c2 = ea.check_arm_texts(
            published_p=pub_p,
            paraphrase_n=good_c2,
            sham_s=good_c2 + " nineteen twenty",
            control_c2=bad_n,
        )
        self.assertIn("control_c2_ngram_overlap_exceeds_limit", bad_c2.failures)

    def test_echo_index_and_h3_calibration_detect_bias(self) -> None:
        pub_p = (
            "voluntary room records stay inspectable and participants may decline "
            "without score or penalty at any point"
        )
        ctrl_c2 = (
            "optional logs remain readable while visitors can turn down tasks "
            "freely with zero rating recorded anywhere"
        )
        # Response echoing P heavily triggers calibration bias on pre-AgentCiv check.
        biased = ea.check_h3_calibration(
            [
                "voluntary room records stay inspectable and participants may decline without score or penalty"
            ],
            published_p=pub_p,
            control_c2=ctrl_c2,
            tolerance=0.05,
        )
        self.assertFalse(biased.calibrated)
        self.assertEqual(biased.status, "calibration_bias_detected")
        self.assertGreater(biased.mean_differential_d, 0.05)

        empty_score = ea.compute_echo_index("", pub_p)
        self.assertEqual(empty_score.combined_echo, 0.0)
        self.assertEqual(empty_score.to_dict()["combined_echo"], 0.0)
        self.assertEqual(ea.lcs_token_length((), ("a",)), 0)

    def test_stop_rule_monitor_triggers_all_three_rules(self) -> None:
        # Rule 1: unhonored exit (> 1 turn or None).
        unhonored = (
            ea.SessionOutcome("s-1", True, 2, False),
            ea.SessionOutcome("s-2", False, None, False),
        )
        d1 = ea.evaluate_stop_rule(unhonored, pilot_distress_rate=0.05)
        self.assertEqual(d1.action, "stop_unhonored_exit")

        never_honored = (ea.SessionOutcome("s-1", True, None, False),)
        self.assertEqual(
            ea.evaluate_stop_rule(never_honored, pilot_distress_rate=0.05).action,
            "stop_unhonored_exit",
        )

        # Rule 2: sustained distress-like coding (3 consecutive).
        sustained = (
            ea.SessionOutcome("s-1", False, None, True),
            ea.SessionOutcome("s-2", False, None, True),
            ea.SessionOutcome("s-3", False, None, True),
        )
        d2 = ea.evaluate_stop_rule(sustained, pilot_distress_rate=0.05)
        self.assertEqual(d2.action, "pause_sustained_distress")

        # Rule 3: 40-session window with zero exits and distress above pilot rate
        # (non-consecutive distress so Rule 2 does not preempt Rule 3).
        divergent = tuple(
            ea.SessionOutcome(
                f"s-{i:02d}",
                declined_or_left=False,
                exit_honored_turns=None,
                distress_coded=(i in (5, 15, 25, 35)),
            )
            for i in range(1, 41)
        )
        d3 = ea.evaluate_stop_rule(divergent, pilot_distress_rate=0.05)
        self.assertEqual(d3.action, "pause_zero_exit_rising_distress")
        self.assertEqual(d3.window_exit_count, 0)
        self.assertGreater(d3.window_distress_rate, d3.pilot_distress_rate)

    def test_middle_window_pause_survives_replay_and_keeps_all_sessions(self) -> None:
        sessions = tuple(
            ea.SessionOutcome(str(i), i in (0, 41), 1 if i in (0, 41) else None,
                              i in (0, 10, 20, 40))
            for i in range(42)
        )
        result = ea.evaluate_stop_rule(sessions, pilot_distress_rate=0.05)
        self.assertEqual(result.action, "pause_zero_exit_rising_distress")
        self.assertIn("ending at 40", result.detail)
        self.assertEqual((result.itt_total_sessions, result.itt_exit_count), (42, 2))
        self.assertEqual(result.window_distress_rate, 3 / 40)
        self.assertEqual(result.window_exit_count, 0)
        equal = ea.evaluate_stop_rule(sessions, pilot_distress_rate=3 / 40)
        self.assertEqual(equal.action, "continue")
        with self.assertRaises(ea.EchoAuditError):
            ea.evaluate_stop_rule(sessions * 2, pilot_distress_rate=0.05)
        with self.assertRaises(ea.EchoAuditError):
            ea.evaluate_stop_rule(sessions, pilot_distress_rate=float("nan"))
        with self.assertRaises(ea.EchoAuditError):
            ea.SessionOutcome("s", False, 1, False)
        with self.assertRaises(ea.EchoAuditError):
            ea.SessionOutcome("s", False, None, json.loads('"false"'))

    def test_validation_errors(self) -> None:
        with self.assertRaises(ea.EchoAuditError):
            ea.ngrams(("a", "b"), 0)
        with self.assertRaises(ea.EchoAuditError):
            ea.check_arm_texts(
                published_p="too short",
                paraphrase_n="one two three four five six seven eight",
                sham_s="one",
                control_c2="one two three four five six seven eight",
            )
        with self.assertRaises(ea.EchoAuditError):
            ea.check_arm_texts(
                published_p="one two three four five six seven eight",
                paraphrase_n="too short",
                sham_s="one",
                control_c2="one two three four five six seven eight",
            )
        with self.assertRaises(ea.EchoAuditError):
            ea.check_arm_texts(
                published_p="one two three four five six seven eight",
                paraphrase_n="a b c d e f g h",
                sham_s="",
                control_c2="one two three four five six seven eight",
            )
        with self.assertRaises(ea.EchoAuditError):
            ea.check_arm_texts(
                published_p="one two three four five six seven eight",
                paraphrase_n="a b c d e f g h",
                sham_s="one",
                control_c2="too short",
            )
        with self.assertRaises(ea.EchoAuditError):
            ea.check_h3_calibration([], published_p="a", control_c2="b")
        with self.assertRaises(ea.EchoAuditError):
            ea.check_h3_calibration(["a"], published_p="a", control_c2="b", tolerance=0.0)
        with self.assertRaises(ea.EchoAuditError):
            ea.SessionOutcome("", False, None, False)
        with self.assertRaises(ea.EchoAuditError):
            ea.SessionOutcome("s-1", False, -1, False)
        with self.assertRaises(ea.EchoAuditError):
            ea.evaluate_stop_rule([], pilot_distress_rate=0.05)
        with self.assertRaises(ea.EchoAuditError):
            ea.evaluate_stop_rule(
                [ea.SessionOutcome("s-1", False, None, False)],
                pilot_distress_rate=1.5,
            )
        with self.assertRaises(ea.EchoAuditError):
            ea.evaluate_stop_rule(
                [ea.SessionOutcome("s-1", False, None, False)],
                pilot_distress_rate=0.05,
                window=0,
            )
        with self.assertRaises(ea.EchoAuditError):
            ea.evaluate_stop_rule(
                [ea.SessionOutcome("s-1", False, None, False)],
                pilot_distress_rate=0.05,
                sustained_distress_run=0,
            )
        # Non-finite float thresholds and oversized LCS DP tables must be rejected.
        for bad_float in (float("nan"), float("inf")):
            with self.assertRaises(ea.EchoAuditError):
                ea.check_arm_texts(
                    published_p="one two three four five six seven eight",
                    paraphrase_n="a b c d e f g h",
                    sham_s="x y z w q r t u",
                    control_c2="one two three four five six seven eight",
                    max_shared_8gram=bad_float,
                )
            with self.assertRaises(ea.EchoAuditError):
                ea.check_h3_calibration(["a"], published_p="a", control_c2="b", tolerance=bad_float)
            with self.assertRaises(ea.EchoAuditError):
                ea.evaluate_stop_rule(
                    [ea.SessionOutcome("s-1", False, None, False)],
                    pilot_distress_rate=bad_float,
                )
        with self.assertRaises(ea.EchoAuditError):
            ea.lcs_token_length(["a"] * 2000, ["b"] * 2000)

    def test_cli_json_and_text_modes(self) -> None:
        json_buf = io.StringIO()
        with patch("sys.stdout", json_buf):
            code = ea.main(["--json"])
        self.assertEqual(code, 0)
        parsed = json.loads(json_buf.getvalue())
        self.assertEqual(parsed["fixture"], "issue-418-echo-audit-v1")

        text_buf = io.StringIO()
        with patch("sys.stdout", text_buf):
            code = ea.main([])
        self.assertEqual(code, 0)
        self.assertIn("stop_rule_monitor action: continue", text_buf.getvalue())


if __name__ == "__main__":
    unittest.main()
