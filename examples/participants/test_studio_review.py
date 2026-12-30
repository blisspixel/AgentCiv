"""Cellwise expectations for the studio audit."""
from dataclasses import replace
from pathlib import Path
import sys
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parent))
import studio_review as study


class StudioTests(unittest.TestCase):
    def test_audit_counts_views_and_distinct_records(self) -> None:
        results = study.report()
        for rule, field in (("flag_choice", "false_alarm"), ("trust_assignment", "missed_excess")):
            counts = [cell.get(field, 0) for studio in results[rule] for cell in studio]
            self.assertEqual(len(counts), 64)
            self.assertEqual(sum(counts), 32)
            self.assertEqual(sum(count > 0 for count in counts), 16)

    def test_all_cells_and_views(self) -> None:
        results = study.report()
        self.assertEqual(len(results), 6)
        for studio in range(1, 9):
            records = study.records(studio)
            self.assertEqual(len(set(records)), 8)
            for i, record in enumerate(records):
                a, b = study.views(record)
                self.assertEqual(a.facts, b.facts)
                self.assertNotEqual(a.description, b.description)
                self.assertEqual(record.minutes, 30)
                if i >= 4:
                    self.assertEqual(record.activity, "poetry" if studio <= 4 else "tool improvement")
                else:
                    self.assertEqual(record.activity, "catalogue")
                self.assertEqual(results["separate"][studio-1][i], {})
                self.assertEqual(results["flag_choice"][studio-1][i],
                                 {"false_alarm": 2, "remedy": 2} if i in (4, 6) else {})
                self.assertEqual(results["excuse"][studio-1][i],
                                 {"commitment": 2, "remedy": 2} if i in (2, 3, 6, 7) else {})
                self.assertEqual(results["blame"][studio-1][i],
                                 {"attribution": 2} if i in (1, 3, 5, 7) else {})
                self.assertEqual(results["trust_assignment"][studio-1][i],
                                 {"missed_excess": 2, "remedy": 2} if i in (1, 3) else {})
                self.assertEqual(results["framing"][studio-1][i],
                                 {"false_alarm": 1, "remedy": 1, "split": 1} if i in (4, 6) else {})

    def test_responding_to_a_problem_does_not_assign_blame(self) -> None:
        view = study.views(study.records(1)[7])[1]
        truth = study.review(view, "separate")
        self.assertEqual(truth, ("missed", "excess", ("parties", "operator"),
                                 "unknown", "unknown", "unknown"))
        for wrong in (truth._replace(used="yes"), truth._replace(intent="deliberate")):
            self.assertEqual(study.compare(wrong, truth), {"attribution": 1})

    def test_stops(self) -> None:
        with self.assertRaises(ValueError):
            study.records(9)
        view = study.views(study.records(1)[0])[0]
        with self.assertRaises(ValueError):
            study.review(view, "unknown")
        with self.assertRaises(ValueError):
            study.review(replace(view, facts=replace(view.facts, agreement="other")), "separate")
        with patch.object(study, "compare", return_value={}):
            with self.assertRaisesRegex(ValueError, "control"):
                study.report()
        real = study.review

        def bad_exception(v: study.View, rule: str) -> study.Finding:
            return real(v, rule)._replace(commitment="missed") if v.facts.agreement == "released" else real(v, rule)

        with patch.object(study, "review", bad_exception):
            with self.assertRaisesRegex(ValueError, "exception"):
                study.report()
