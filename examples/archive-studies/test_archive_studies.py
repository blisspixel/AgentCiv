"""Tests for partner-specific naming (#616) and tradition retelling (#617) studies."""

from __future__ import annotations

import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import partner_nickname_study as nick616
import tradition_retelling_study as retell617


class ArchiveAndNicknameStudiesTests(unittest.TestCase):
    def test_partner_nickname_432_cases_and_controls(self) -> None:
        res = nick616.evaluate_432_nickname_cases()
        self.assertEqual(res["total_cases"], 432)
        summary = res["summary_by_glossary"]
        assert isinstance(summary, dict)
        # Global glossary produces wrong moves on conflicting senses; pair_scoped eliminates them cleanly.
        self.assertGreater(summary["global_glossary"]["wrong_moves"], 0)
        self.assertEqual(summary["pair_scoped_glossary"]["wrong_moves"], 0)
        # Pair-scoped glossary never asks unnecessary clarifications when original pair speaks or senses match.
        self.assertEqual(
            summary["pair_scoped_glossary"]["unnecessary_clarifications"], 0
        )
        prevented = res["wrong_moves_prevented_by_pair_scoping"]
        assert isinstance(prevented, int)
        self.assertGreater(prevented, 0)
        ctrls = res["controls"]
        assert isinstance(ctrls, dict)
        self.assertTrue(ctrls["community_ratification_preserved"])
        self.assertTrue(ctrls["subsequent_nickname_change_scoped_to_later_turns"])

    def test_tradition_retelling_288_runs_864_queries(self) -> None:
        res = retell617.run_288_retelling_study()
        self.assertEqual(res["total_runs"], 288)
        self.assertEqual(res["total_queries"], 864)
        self.assertTrue(res["independent_accounts_preserved_under_origin_dedup"])
        summary = res["summary_by_ranker"]
        assert isinstance(summary, dict)
        lex = summary["lexical_tf"]
        dedup = summary["one_per_origin"]
        assert isinstance(lex, dict) and isinstance(dedup, dict)
        self.assertEqual(lex["festival_contrasts_count"], 24)
        # Retelling bursts displace related neighbor more harshly under naive lexical_tf than one_per_origin!
        self.assertLess(lex["mean_selective_contrast"], 0.0)
        self.assertGreaterEqual(
            dedup["mean_selective_contrast"], lex["mean_selective_contrast"]
        )


if __name__ == "__main__":
    unittest.main()
