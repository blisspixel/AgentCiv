"""Automated offline tests for #587 and #588 empirical longevity checks."""

from __future__ import annotations

import contextlib
import io
import json
from pathlib import Path
import sys
import unittest

SCALE_DIR = Path(__file__).resolve().parent
if str(SCALE_DIR) not in sys.path:
    sys.path.insert(0, str(SCALE_DIR))

from measure_longevity import (  # noqa: E402
    find_host_binary,
    main,
    measure_cursor_exhaustion,
    measure_prefix_scaling,
)


class LongevityMeasurementTests(unittest.TestCase):
    """Exercise prefix scaling, 4,096 cliff, cursor reuse, and 429 capacity against Rust host."""

    binary: Path

    @classmethod
    def setUpClass(cls) -> None:
        cls.binary = find_host_binary()

    def test_prefix_scaling_and_4096_cliff(self) -> None:
        report = measure_prefix_scaling(self.binary, sizes=(200, 4100), samples=1)
        self.assertEqual(report["issue"], 587)
        self.assertTrue(report["cliff_reproduced_at_4100"])
        rows = report["rows"]
        self.assertEqual(len(rows), 2)
        self.assertEqual(rows[0]["visible_events"], 200)
        self.assertEqual(rows[0]["prefix_tail_status"], 200)
        self.assertIsNone(rows[0]["prefix_tail_code"])
        self.assertEqual(rows[1]["visible_events"], 4100)
        self.assertEqual(rows[1]["prefix_tail_status"], 410)
        self.assertEqual(rows[1]["prefix_tail_code"], "prefix_unavailable")
        self.assertGreater(rows[1]["prefix_tail_median_ms"], rows[0]["prefix_tail_median_ms"])

    def test_cursor_reuse_and_exhaustion_reproduces_429_cursor_capacity(self) -> None:
        report = measure_cursor_exhaustion(self.binary, quota=16)
        self.assertEqual(report["issue"], 588)
        self.assertEqual(report["configured_quota"], 16)
        self.assertEqual(report["rows_after_three_unchanged_polls"], 1)
        self.assertEqual(report["final_cursor_rows_by_principal"], {"agent:reader": 16})
        refusal = report["capacity_refusal"]
        self.assertIsNotNone(refusal)
        assert isinstance(refusal, dict)
        self.assertEqual(refusal["status"], 429)
        self.assertEqual(refusal["code"], "cursor_capacity")

    def test_cli_modes_and_error_paths(self) -> None:
        out_buf = io.StringIO()
        with contextlib.redirect_stdout(out_buf):
            rc = main(["--mode", "quick", "--quota", "12"])
        self.assertEqual(rc, 0)
        doc = json.loads(out_buf.getvalue())
        self.assertEqual(doc["mode"], "quick")
        self.assertIn("prefix_scaling", doc)
        self.assertIn("cursor_exhaustion", doc)
        self.assertEqual(doc["cursor_exhaustion"]["final_cursor_rows_by_principal"]["agent:reader"], 12)

        with self.assertRaises(FileNotFoundError):
            find_host_binary(SCALE_DIR / "nonexistent-host-bin")

        with self.assertRaises(ValueError):
            measure_cursor_exhaustion(self.binary, quota=2)

        err_buf = io.StringIO()
        with contextlib.redirect_stderr(err_buf):
            with self.assertRaises(SystemExit) as ctx:
                main(["--mode", "bad"])
        self.assertEqual(ctx.exception.code, 2)


if __name__ == "__main__":  # pragma: no cover
    unittest.main()
