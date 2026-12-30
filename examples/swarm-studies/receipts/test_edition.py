"""Verify the full paired table and the sequential counterexamples."""

import contextlib
import io
import json
import sys
import unittest
from unittest.mock import patch

import replay


class EditionTests(unittest.TestCase):
    def test_all_receipts(self) -> None:
        buffer = io.StringIO()
        with (
            patch.object(sys, "argv", ["replay.py"]),
            contextlib.redirect_stdout(buffer),
        ):
            replay.main()
        result = json.loads(buffer.getvalue())
        self.assertEqual(result["failures"], 0)
        self.assertEqual(len(result["runs"]), 672)
        self.assertEqual(len(result["contrasts"]), 336)
        self.assertFalse(any(c["comparable"] for c in result["contrasts"]))
        for arm, successes, sent in (
            ("best", 20, 137724),
            ("combined", 65, 166189),
            ("coordinator", 64, 257220),
            ("pool", 80, 137724),
            ("single", 64, 110226),
            ("staged", 72, 251463),
        ):
            group = [row for row in result["runs"] if row["arm"] == arm]
            self.assertEqual(len(group), 112)
            self.assertEqual(sum(r["score"]["success"] for r in group), successes)
            self.assertEqual(sum(r["cost"]["bytes"] for r in group), sent)
            self.assertFalse(any(r["score"]["false_accepted"] for r in group))
        losses = [
            c
            for c in result["contrasts"]
            if c["arm"] == "staged" and c["baseline"] == "combined" and c["success"] < 0
        ]
        self.assertEqual(len(losses), 7)
        self.assertEqual(
            {c["case"] for c in losses if c["case"].startswith("ordered")},
            {"ordered1", "ordered2"},
        )
        self.assertTrue(
            all(c["fault"] == "uneven" and not c["reverse"] for c in losses)
        )
