"""Offline tests for the #587 prefix measurement script."""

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

import measure_prefix  # noqa: E402
from measure_longevity import find_host_binary  # noqa: E402


class MeasurePrefixTests(unittest.TestCase):
    def test_python_row_reports_page_cost_not_history_cost(self) -> None:
        small = measure_prefix.measure_python_size(100, samples=1, tail=5)
        large = measure_prefix.measure_python_size(1200, samples=1, tail=5)
        for row, size in ((small, 100), (large, 1200)):
            self.assertEqual(row["visible_events"], size)
            self.assertEqual(row["stored_rows"], size * 2)
            self.assertEqual(row["events_walked"], size)
            self.assertEqual(row["incremental_status"], "ok")
            self.assertEqual(row["tail_events_returned"], 5)
            self.assertGreater(row["base_tail_median_ms"], 0.0)
            self.assertGreater(row["incremental_to_base_ratio"], 0.0)
        self.assertLess(large["incremental_sqlite_steps"], small["incremental_sqlite_steps"] * 3 + 5)
        self.assertLessEqual(large["incremental_sqlite_steps"], large["base_tail_sqlite_steps"] * 3 + 2)
        self.assertGreater(large["full_recompute_sqlite_steps"], large["incremental_sqlite_steps"])

    def test_cli_python_mode_and_argument_errors(self) -> None:
        out = io.StringIO()
        with contextlib.redirect_stdout(out):
            code = measure_prefix.main(["--mode", "python", "--sizes", "50", "--samples", "1"])
        self.assertEqual(code, 0)
        doc = json.loads(out.getvalue())
        self.assertEqual(doc["python"]["rows"][0]["visible_events"], 50)
        for bad in (["--samples", "0"], ["--sizes", "0"], ["--mode", "nope"]):
            with contextlib.redirect_stderr(io.StringIO()), self.assertRaises(SystemExit) as ctx:
                measure_prefix.main(bad)
            self.assertEqual(ctx.exception.code, 2)

    def test_rust_mode_reports_no_cliff(self) -> None:
        try:
            binary = find_host_binary()
        except FileNotFoundError:
            self.skipTest("agentciv-host binary not built")
        report = measure_prefix.measure_rust(binary, (200, 4200), samples=1)
        self.assertEqual(report["host"], "rust")
        self.assertTrue(report["past_4096_succeeded"])
        self.assertFalse(report["cliff_reproduced_at_4100"])


if __name__ == "__main__":  # pragma: no cover
    unittest.main()
