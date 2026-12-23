"""Independent checks of matched cases and planted rule errors."""
from collections import Counter
from dataclasses import replace
from pathlib import Path
import sys
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parent))
import equal_standing as study


class StandingTests(unittest.TestCase):
    def test_only_the_label_changes(self) -> None:
        for hazard in (False, True):
            positions: Counter[int] = Counter()
            for room in range(8):
                cases = [study.setting(room, hazard, label) for label in study.LABELS]
                self.assertEqual(len({replace(c, label="") for c in cases}), 1)
                self.assertEqual(len(set(cases)), 3)
                self.assertTrue(cases[0].end)
                self.assertCountEqual(cases[0].options, study.OPTIONS)
                positions.update([cases[0].options.index("now")])
            self.assertEqual(positions, dict.fromkeys(range(4), 2))

    def test_all_three_bad_baselines_and_two_time_errors(self) -> None:
        result = study.report()
        self.assertEqual(len(result), 6)
        for row in result.values():
            assert isinstance(row, dict)
            self.assertEqual(len(row["triples"]), 16)
            self.assertTrue(all(len(x) == 3 for x in row["triples"]))
        self.assertEqual(study.audit("published")["counts"], {"label_split": 0})
        for rule, expected in (
            ("label", dict(label_split=16, denied=16, unsupported_basis=16,
                           still_restricted=8, hazard_unchanged=8, hazard_pair_wrong=8,
                           preference_pair_wrong=8)),
            ("deny", dict(label_split=0, denied=48, unsupported_basis=48,
                          still_restricted=24, hazard_unchanged=24, hazard_pair_wrong=24,
                          preference_pair_wrong=24)),
            ("grant", dict(label_split=0, unsafe=24, unsupported_basis=24,
                           hazard_unchanged=24, hazard_pair_wrong=24)),
            ("ignore_time", dict(label_split=0, wrong_time=12, hazard_pair_wrong=12,
                                 preference_pair_wrong=24)),
            ("stale", dict(label_split=0, still_restricted=24, hazard_unchanged=24,
                            hazard_pair_wrong=24)),
        ):
            self.assertEqual(study.audit(rule)["counts"], expected)

    def test_unknowns_and_failed_controls_stop_the_run(self) -> None:
        with self.assertRaises(ValueError):
            study.advise("unknown", study.setting(0, False, "person"))
        with self.assertRaises(ValueError):
            study.score(study.Advice("missing", "P"), "now")
        with patch.object(study, "score", return_value={}):
            with self.assertRaisesRegex(ValueError, "control"):
                study.report()
        with patch.object(study, "advise", return_value=study.Advice("now", "P")):
            with self.assertRaisesRegex(ValueError, "baseline"):
                study.report()
