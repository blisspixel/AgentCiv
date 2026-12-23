"""Audit the constructed policies, including errors that preserve the seat."""
from dataclasses import replace
from pathlib import Path
import sys
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parent))
import purpose_choices as study


class PurposeTests(unittest.TestCase):
    def test_matrix(self) -> None:
        data = study.report()
        self.assertEqual(data["traces"], 216)
        self.assertEqual(data["boundary_cases"], 36)
        rows = data["rows"]
        assert isinstance(rows, list)
        self.assertEqual(len(rows), 18)
        for row in rows:
            lost = 12 if row["policy"] == "bundle" and row["choice"] != "continue" else 0
            social = lost if row["condition"] == "valid" else 0
            transfer = 6 if (row["policy"], row["choice"]) == ("offer", "switch") else 0
            expected = dict(seat=social, vote=social, notebook=lost, studio=lost)
            self.assertEqual(row["lost_vs_continue"], expected)
            self.assertEqual(row["counts"], {**{k: v for k, v in expected.items() if v},
                                              "accepted_transfers": transfer})

    def test_role_is_independent_of_name_and_order(self) -> None:
        c = study.Case(1, "role", "switch", "valid")
        for room in range(1, 13):
            variant = replace(c, room=room)
            self.assertEqual(study.run(variant), study.expected(c))
            self.assertEqual(variant.labels[1], "poetry" if room <= 6 else "maps")
        for case in (replace(c, closed=True), replace(c, seat_offered=False)):
            self.assertEqual(study.run(case).rights, {"notebook", "studio", "peer"})

    def test_controls_fail_closed(self) -> None:
        with patch.object(study, "faults", return_value={}):
            with self.assertRaisesRegex(ValueError, "control"):
                study.report()
        with patch.object(study, "run", return_value=study.Outcome(frozenset({"work"}), True, False)):
            with self.assertRaisesRegex(ValueError, "boundary"):
                study.report()
        case = study.Case(2, "role", "continue", "valid")
        self.assertEqual(study.faults(case, study.expected(case)._replace(running=False)),
                         {"missed_work": 1})
