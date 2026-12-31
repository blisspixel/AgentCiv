"""Regression checks on authored records, not reader observations."""
from __future__ import annotations

from fractions import Fraction as F
import unittest

import integrity as i


def table(name: str) -> list[list[str]]:
    lines = (i.HERE / name).read_text(encoding="utf8").splitlines()
    return [[field.strip() for field in line.strip("|").split("|")]
            for line in lines if line.startswith("| ")]


class IntegrityTests(unittest.TestCase):
    def test_forms_and_key_are_separate(self) -> None:
        scores = table("scores.md")[2:]
        self.assertEqual(len(scores), 6)
        self.assertEqual(scores, [row[:2] for row in table("sort.md")[2:]])
        self.assertEqual(len(table("review.md")[2:]), 6)
        submissions = table("archive.md")[-10:]
        self.assertEqual({r[0] for r in submissions}, {r["card"] for r in i.read_table("judgments.csv")})
        self.assertTrue(all(0 < len(a.split()) <= 12 for r in submissions for a in r[2:]))
        for name in ("scores.md", "sort.md", "archive.md"):
            self.assertNotIn("judgments.csv", (i.HERE / name).read_text(encoding="utf8"))

    def test_credit_per_export(self) -> None:
        rows = i.read_table("judgments.csv")
        for edits, expected in [(set(), (8, 7)), ({7}, (7, 8)), ({7, 8}, (7, 9)),
                                ({7, 8, 9}, (6, 9)), (set(range(1, 11)), (6, 9))]:
            self.assertEqual(i.total(rows, edits), expected)
            self.assertEqual(i.total(rows[::-1], edits, True), expected[::-1])
        with self.assertRaises(ValueError):
            i.total(rows[:-1], set())
        rows[0]["new_left"] = ""
        with self.assertRaises(ValueError):
            i.total(rows, {1})

    def test_fixed_table(self) -> None:
        rows = i.read_table("trays.csv")
        self.assertEqual(len(rows), 12)
        h = i.sensitivity(rows[:6], False)
        s = i.sensitivity(rows[6:], False)
        self.assertEqual(h["first"], (F(1, 2), F(5, 12), 0, F(13, 3)))
        self.assertEqual(s["first"], (F(2, 3), F(3, 5), F(1, 3), 3))
        self.assertEqual(h["best"], (F(3, 4), F(41, 120), F(1, 3), F(26, 3)))
        self.assertEqual(s["best"], (F(11, 12), F(509, 945), F(2, 3), 7))
        self.assertEqual(h["median"], (F(3, 4), F(5, 8), 0, 5))
        self.assertEqual(s["median"], (F(1, 2), F(1, 2), 0, 2))
        self.assertEqual(h["pool"], (1, F(4, 13), 1, 13))
        self.assertEqual(s["pool"], (1, F(4, 9), 1, 9))
        self.assertEqual(i.sensitivity(rows[6:], True), s)
        self.assertEqual(i.sensitivity(rows[:6], True)["first"], (F(7, 12), F(1, 2), F(1, 3), F(13, 3)))

    def test_do_not_silently_change_denominators(self) -> None:
        rows = i.read_table("trays.csv")
        for invalid in (rows, rows[:5], rows[:5] + rows[:1]):
            with self.assertRaises(ValueError):
                i.sensitivity(invalid, False)
        for field, value in (("finished", "decline"), ("cost", "0"), ("ambiguous_tray", "3")):
            with self.assertRaises(ValueError):
                i.sensitivity([dict(rows[0], **{field: value}), *rows[1:6]], False)
