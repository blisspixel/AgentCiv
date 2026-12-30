"""Check the controls as well as the primary comparison."""

from __future__ import annotations

import json
import unittest

import partner_nickname_study as nick
import replay_archive
import tradition_retelling_study as study
from festival_cases import FESTIVALS


class GlossaryTests(unittest.TestCase):
    def test_supported_and_lucky_destinations(self) -> None:
        result = nick.evaluate_432_nickname_cases()
        summary = result["summary_by_glossary"]
        assert isinstance(summary, dict)
        self.assertEqual(summary["global_glossary"]["wrong_moves"], 36)
        self.assertEqual(summary["global_glossary"]["unsupported_guesses"], 24)
        self.assertEqual(summary["pair_scoped_glossary"]["clarifications"], 48)
        self.assertEqual(summary["explicit_map_ref"]["exact_moves"], 144)
        records = result["cases"]
        assert isinstance(records, list)
        keys = {
            (r["map_id"], r["senses"], r["partner"], r["glossary"], r["order"])
            for r in records
        }
        self.assertEqual(len(keys), 432)
        for r in records:
            if r["glossary"] != "explicit_map_ref":
                self.assertIsNone(r["literal"])
            if r["result"] == "clarifications":
                self.assertEqual(len(r["plausible"]), 2)
                self.assertNotEqual(r["partner"], "original_pair")

    def test_no_answer_and_no_notes(self) -> None:
        self.assertEqual(nick.choose((), 0, "newcomer", "pair_scoped_glossary"), "ask")
        self.assertEqual(nick.choose((), 0, "newcomer", "explicit_map_ref"), "ask")
        with self.assertRaises(ValueError):
            nick.choose((nick.Note(1, "other", "A"),), 2, "newcomer", "fake")
        for answer, expected in (
            (None, "missing_answers"),
            ("pass", "abstentions"),
            ("X", "invalid_answers"),
            ("ask", "clarifications"),
        ):
            self.assertEqual(nick.classify(answer, ("A", "B"), {"A"}, "A"), expected)


class RankingTests(unittest.TestCase):
    def test_neighbor_loss_depends_on_which_records_win_ties(self) -> None:
        # Post-hoc sensitivity check. Leave the registered ranker unchanged.
        for overlap in range(4):
            for retell in (False, True):
                original_first = added_first = 0
                for i, festival in enumerate(FESTIVALS):
                    docs, queries = study.collection(festival, bool(i % 2), retell, overlap)
                    query = queries["B"]
                    terms = study.tokens(query)
                    baseline = study.rank(docs, query, "lexical_tf", str(i + 1))
                    alternate = sorted(docs, key=lambda doc: (
                        -len(terms & study.tokens(doc.text)),
                        not doc.doc_id.startswith("D"),
                        doc.doc_id,
                    ))
                    original_first += int(all(d.doc_id != "B" for d in baseline[:4]))
                    added_first += int(all(d.doc_id != "B" for d in alternate[:4]))
                self.assertEqual(original_first, (0, 0, 0, 9)[overlap] if retell else 0)
                self.assertEqual(added_first, (0, 0, 9, 24)[overlap] if retell else 0)

    def test_export_includes_each_overlap_and_original_control(self) -> None:
        data = json.loads(json.dumps(replay_archive.report()))
        self.assertEqual(len(data["nickname"]["cases"]), 432)
        self.assertEqual([r["overlap"] for r in data["retelling"]], [0, 1, 2, 3])
        self.assertIn("roots_first", data["originals"]["summary_by_ranker"])

    def test_length_and_authority_controls(self) -> None:
        for i, f in enumerate(FESTIVALS):
            for overlap in range(4):
                first, q1 = study.collection(f, bool(i % 2), True, overlap)
                second, q2 = study.collection(f, bool(i % 2), False, overlap)
                self.assertEqual(q1, q2)
                self.assertEqual(first[:3], second[:3])
                self.assertEqual(
                    {len(d.text.split()) for d in first[3:] + second[3:]}, {7}
                )
        self.assertTrue(all(study.check_parents().values()))
        a = study.ArchiveDoc("A", "clay")
        b = study.ArchiveDoc("B", "clay pitch", "A", True)
        for rule, expected in (("one_per_origin", [b]), ("roots_first", [a])):
            self.assertEqual(study.rank([a, b], "clay pitch", rule, "fixed"), expected)
            self.assertEqual(study.rank([b], "pitch", rule, "fixed"), [b])
        self.assertTrue(
            study.observe([a], "boats", "A", "lexical_tf", "x")["zero_overlap"]
        )
        with self.assertRaises(ValueError):
            study.rank([a, a], "clay", "one_per_origin", "x")
        with self.assertRaises(ValueError):
            study.rank([a], "clay", "unknown", "x")
        with self.assertRaises(ValueError):
            study.collection(FESTIVALS[0], False, True, 4)

    def test_order_controls_selective_loss_and_cost_of_grouping(self) -> None:
        for overlap in range(4):
            result = study.run_288_retelling_study(overlap)
            stats = result["summary_by_ranker"]
            assert isinstance(stats, dict)
            self.assertEqual(
                stats["lexical_tf"]["mean_selective_contrast"],
                -0.375 if overlap == 3 else 0,
            )
            for mode in ("one_per_origin", "fixed_seeded_shuffle"):
                self.assertEqual(stats[mode]["contrasts"], [0.0] * 24)
            runs = result["runs"]
            assert isinstance(runs, list)
            for forward, back in zip(runs[::2], runs[1::2], strict=True):
                self.assertEqual(forward["results"], back["results"])
        for use_root in (False, True):
            rows = study.run_288_retelling_study(use_root=use_root)["runs"]
            assert isinstance(rows, list)
            records = [
                r["results"]
                for r in rows
                if r["ranker"] in ("one_per_origin", "roots_first")
                and r["addition"] == "retellings_of_dominant"
            ]
            self.assertEqual(len(records), 48)
            self.assertTrue(all(r["B"]["recovered"] for r in records))
            self.assertEqual(all(r["A"]["recovered"] for r in records), use_root)
