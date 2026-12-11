"""Synthetic exercises only. Labels below do not represent human judgments."""
from __future__ import annotations

import json
import unittest

import blind_coding as bc
from guardian_standing import CODING_DIMENSIONS


def returned(a: bc.Assignment, labels: dict[str, dict[str, str]]) -> dict[str, dict[str, str]]:
    return {token: labels[unit].copy() for token, unit, _ in a.items}


class BlindCodingTests(unittest.TestCase):
    def test_auditor_sees_only_log_and_must_recover_both_fields(self) -> None:
        evidence = {"support:family-A": "Visitor chose B after the corrected date arrived."}
        a, = bc.prepare(366, evidence, ("audit",))
        packet = json.dumps(a.packet())
        self.assertNotIn("family-A", packet)
        self.assertNotIn("audit", packet)
        self.assertIn(evidence["support:family-A"], packet)
        key = {"support:family-A": {"decider": "visitor", "reason": "corrected date"}}
        answers = returned(a, key)
        self.assertEqual(bc.support_accuracy(a, "audit", answers, key), {"support:family-A": True})
        answers[a.items[0][0]]["reason"] = "unknown"
        self.assertEqual(bc.support_accuracy(a, "audit", answers, key), {"support:family-A": False})
        with self.assertRaisesRegex(ValueError, "wrong_answer_key"):
            bc.support_accuracy(a, "audit", answers, {})
        with self.assertRaisesRegex(ValueError, "wrong_coder"):
            bc.collect(a, "other", answers)

    def test_standing_all_dimensions_are_scored_independently(self) -> None:
        evidence = {"charter": "A guardian can request review."}
        a, b = bc.prepare(367, evidence, ("first", "second"))
        labels = {"charter": dict.fromkeys(CODING_DIMENSIONS, "absent")}
        answers = {a.coder: returned(a, labels), b.coder: returned(b, labels)}
        answers[b.coder][b.items[0][0]]["voice"] = "partial"
        result = bc.compare((a, b), answers)
        self.assertEqual(result["cells_scored"], 7)
        self.assertEqual(result["agreements"], 6)
        with self.assertRaisesRegex(ValueError, "wrong_items"):
            bc.collect(b, b.coder, answers[a.coder])
        del answers[b.coder][b.items[0][0]]["voice"]
        with self.assertRaisesRegex(ValueError, "wrong_fields"):
            bc.compare((a, b), answers)
        answers[b.coder][b.items[0][0]]["voice"] = "maybe"
        with self.assertRaisesRegex(ValueError, "invalid_standing_label"):
            bc.compare((a, b), answers)

    def test_clusters_compare_membership_and_preserve_disagreements(self) -> None:
        evidence = {"1": "question one", "2": "question two", "3": "question three"}
        a, b = bc.prepare(370, evidence, ("first", "second"))
        left = {id_: {"cluster": "A" if id_ != "3" else "B"} for id_ in evidence}
        right = {id_: {"cluster": "X" if id_ != "3" else "Y"} for id_ in evidence}
        answers = {"first": returned(a, left), "second": returned(b, right)}
        self.assertEqual(bc.compare((a, b), answers)["cohens_kappa"], 1)
        right["2"]["cluster"] = "Y"
        answers["second"] = returned(b, right)
        result = bc.compare((a, b), answers)
        self.assertEqual(result["cohens_kappa"], -0.5)
        self.assertEqual(result["pairs_for_adjudication"], [["1", "2"], ["2", "3"]])
        for labels in (left, right):
            for row in labels.values():
                row["cluster"] = "only"
        self.assertIsNone(bc.compare((a, b), {"first": returned(a, left),
                                              "second": returned(b, right)})["cohens_kappa"])

    def test_mismatched_assignments_and_bounds(self) -> None:
        with self.assertRaisesRegex(ValueError, "repeated_coder"):
            bc.prepare(370, {"1": "text"}, ("Pat", "pat"))
        with self.assertRaisesRegex(ValueError, "wrong_coder_count"):
            bc.prepare(367, {"1": "text"}, ("one",))
        for rows in [{}, {str(i): "Q" for i in range(129)}, {"1": "Q" * 4097}]:
            with self.assertRaises(ValueError):
                bc.prepare(370, rows, ("a", "b"))
        with self.assertRaisesRegex(ValueError, "too_many_instruments"):
            bc.prepare(367, dict.fromkeys("abcdefg", "text"), ("a", "b"))
        a, b = bc.prepare(370, {"1": "text"}, ("a", "b"))
        _, changed = bc.prepare(370, {"1": "changed"}, ("a", "b"))
        with self.assertRaisesRegex(ValueError, "different_evidence"):
            bc.compare((a, changed), {"a": {}, "b": {}})
        with self.assertRaisesRegex(ValueError, "wrong_coders"):
            bc.compare((a, b), {"a": {}})
        with self.assertRaisesRegex(ValueError, "wrong_items"):
            bc.compare((a, b), {"a": {}, "b": {}})
