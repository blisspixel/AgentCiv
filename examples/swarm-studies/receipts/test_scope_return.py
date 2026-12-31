"""Independent keys for the two-gate exercise."""

import unittest
from scope_return import board, read, replay


class ReturnTests(unittest.TestCase):
    def test_overlapping_names(self) -> None:
        rows = replay()
        self.assertEqual(len(rows), 24)
        for row in rows:
            project = {4: "West", 7: "East", 9: None}[row["tick"]]
            self.assertEqual(row["permitted"], row["project"] == project)
            self.assertTrue(row["original"] and row["corrected"])
            self.assertEqual(row["scope"], "East")
            self.assertEqual(row["current_source"], "a" if row["linked"] else None)
            known = row["linked"] and not row["gap"]
            self.assertEqual(row["copies"], "a" if known else None)
            self.assertIs(row["independent"], True if known else None)

    def test_absence_and_contested_links(self) -> None:
        records = board(True, False)
        records.pop()
        records[1]["text"] = "Act now. Approved everywhere."
        records[1]["parent"] = "third"
        result = read(records, "West", 7)
        self.assertFalse(result["permitted"] or result["corrected"])
        self.assertIsNone(result["copies"])
        records[1].update(parent="lead", quote="different")
        self.assertIsNone(read(records, "East", 9)["copies"])
        with self.assertRaises(ValueError):
            read(records + records, "West", 4)
        records[1]["text"] = "x" * 385
        with self.assertRaises(ValueError):
            read(records, "East", 7)
