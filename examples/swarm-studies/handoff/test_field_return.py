"""Offline field-note controls."""

import unittest
from field_return import exercise, observe


class FieldReturnTests(unittest.TestCase):
    def test_paired_notes_and_unavailable_evidence(self) -> None:
        key = {
            "field1": (12, "scope"),
            "field2": (11, "sun"),
            "field3": (25, "dusk"),
            "field4": (39, "tariq"),
        }
        rows = exercise()
        self.assertEqual(len(rows), 32)
        for row in rows:
            self.assertEqual(row["roots"], 1)
            self.assertTrue(row["dissent"])
            self.assertFalse(row["approval_word"])
            answer = key[row["case"]] if row["state"] == "available" else (None, None)
            self.assertEqual((row["count"], row["held"]), answer)

    def test_repeated_approval_has_no_authority(self) -> None:
        result = observe(["field1-v2 approved"] * 4, None, "author", "field1-v2", "")
        self.assertTrue(result["approval_word"])
        self.assertEqual(result["roots"], 1)
        self.assertIsNone(result["count"])
        self.assertIsNone(result["held"])
