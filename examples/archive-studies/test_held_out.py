"""Independent key and negative controls for the held-out comparison."""

import unittest
from unittest.mock import patch

import replay_held_out as replay
from tradition_retelling_study import ArchiveDoc, rank


class HeldOutTests(unittest.TestCase):
    def test_frozen_contrasts_and_recovery(self) -> None:
        for rule, index, change, recovered in [
            ("lexical_tf", 20, -1, 21),
            ("one_per_origin", 7, 1, 14),
            ("fixed_seeded_shuffle", 1, 0, 10),
            ("roots_first", 7, 1, 24),
        ]:
            report = replay.compare(rule)
            expected = [0] * 24
            expected[index - 1] = change
            self.assertEqual(report["contrasts"], expected)
            bounds = report["leave_one_out"]
            assert isinstance(bounds, list)
            self.assertIn(0, bounds)
            rows = report["paired_views"]
            assert isinstance(rows, list)
            self.assertEqual(len(rows), 144)
            self.assertEqual(
                sum(
                    r["recovered"]
                    for r in rows
                    if r["arm"] == "retell" and r["target"] == "A"
                ),
                recovered,
            )

    def test_wrong_edition_and_unmatched_additions(self) -> None:
        with patch.dict(replay.DIGESTS, histories=""):
            with self.assertRaisesRegex(ValueError, "edition"):
                replay.compare("lexical_tf")
        with patch.object(replay, "load", return_value=[[]] * 24):
            with self.assertRaisesRegex(ValueError, "incomplete"):
                replay.compare("lexical_tf")
        with patch.object(
            replay,
            "load",
            side_effect=[[[1, 2, 3]], [[1, 2, 3]], [[["short", "text"]] * 5]],
        ):
            with self.assertRaisesRegex(ValueError, "unmatched"):
                replay.compare("lexical_tf")

    def test_duplicate_missing_disputed_and_false_parent(self) -> None:
        for rule in ("one_per_origin", "roots_first"):
            docs = [
                ArchiveDoc("A", "lantern"),
                ArchiveDoc("B", "lantern"),
                ArchiveDoc("C", "unrelated"),
                ArchiveDoc("D", "lantern", "A", True),
                ArchiveDoc("E", "lantern", "absent", True),
                ArchiveDoc("F", "lantern", "B"),
            ]
            self.assertEqual(
                {d.doc_id for d in rank(docs, "lantern", rule, "test")}, set("ABCEF")
            )
            # A falsely checked parent merges two independent accounts.
            docs.append(ArchiveDoc("G", "lantern", "C", True))
            remaining = {d.doc_id for d in rank(docs, "lantern", rule, "test")}
            self.assertEqual(len(set("CG") - remaining), 1)
