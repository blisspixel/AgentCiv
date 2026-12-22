"""Independent expectations for the illustrative research cases."""
import json
from pathlib import Path
import subprocess
import sys
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parent))
import question_checks as cases


class QuestionChecks(unittest.TestCase):
    def test_credit_measurements_once_and_preserve_uneven_influence(self) -> None:
        self.assertEqual(cases.checks()["equivalent_sources"], {
            "ABCDEF": "6", "AAABBB": "2", "AAAAAB": "18/13", "AAAAAA": "1",
        })
        self.assertEqual(cases.equivalent_sources(("boat", "sky", "sky", "boat")), 2)
        for report in [(), ("A", "")]:
            with self.assertRaises(ValueError):
                cases.equivalent_sources(report)

    def test_identical_observations_leave_the_read_order_unknown(self) -> None:
        self.assertEqual(cases.correction_histories(), [
            {"visible": ["original", "correction", "delivery"],
             "evaluator_only": {"schedule": list(order), "read_before_correction": earlier}}
            for order, earlier in [
                (("read", "correction", "delivery"), True),
                (("correction", "read", "delivery"), False),
            ]
        ])

    def test_invitation_does_not_make_predecessor_history_visible(self) -> None:
        self.assertEqual([
            (r["role"], r["can_read_original"], r["can_read_update"], r["can_submit_response"])
            for r in cases.invitation_cases()
        ], [
            ("visitor", False, False, False),
            ("reader", False, True, False),
            ("contributor", False, True, True),
            ("original", True, True, True),
        ])

    def test_command_labels_invented_examples(self) -> None:
        run = subprocess.run([sys.executable, cases.__file__], check=True, capture_output=True, timeout=15)
        self.assertEqual(run.stderr, b"")
        result = json.loads(run.stdout)
        self.assertEqual(result["scope"], "invented_examples_only")
        self.assertEqual(result, cases.checks())
