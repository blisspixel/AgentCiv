"""Automated offline tests for #587 and #588 empirical longevity checks."""

from __future__ import annotations

import contextlib
import io
import json
from pathlib import Path
import sys
from typing import Any
import unittest
from unittest.mock import patch

SCALE_DIR = Path(__file__).resolve().parent
if str(SCALE_DIR) not in sys.path:
    sys.path.insert(0, str(SCALE_DIR))

import measure_longevity  # noqa: E402
from measure_longevity import (  # noqa: E402
    _prefix_limits,
    find_host_binary,
    main,
    measure_cursor_longevity,
    measure_prefix_scaling,
)


class LongevityMeasurementTests(unittest.TestCase):
    """Exercise prefix scaling past 4,096, cursor reuse, and bounded retiring windows."""

    binary: Path

    @classmethod
    def setUpClass(cls) -> None:
        cls.binary = find_host_binary()

    def test_prefix_limit_disclosure(self) -> None:
        self.assertEqual(_prefix_limits({"limits": {}}), {})
        self.assertEqual(
            _prefix_limits({"limits": {"max_prefix_events": 4096, "max_prefix_bytes": None}}),
            {"prefix_limit_events": 4096, "prefix_limit_bytes": None},
        )
        for bad in (True, 0, -1, 2**53, 1.5, "unknown"):
            with self.assertRaises(ValueError):
                _prefix_limits({"limits": {"max_prefix_events": bad}})

    def test_prefix_scaling_past_4096_without_cliff(self) -> None:
        report = measure_prefix_scaling(self.binary, sizes=(200, 4100, 5000), samples=1)
        self.assertEqual(report["issue"], 587)
        self.assertIsNone(report["prefix_limit_events"])
        self.assertIsNone(report["prefix_limit_bytes"])
        self.assertFalse(report["cliff_reproduced_at_4100"])
        self.assertTrue(report["past_4096_succeeded"])
        rows = report["rows"]
        self.assertEqual(len(rows), 3)
        for row, expected_size in zip(rows, (200, 4100, 5000)):
            self.assertEqual(row["visible_events"], expected_size)
            self.assertEqual(row["prefix_tail_status"], 200)
            self.assertIsNone(row["prefix_tail_code"])
        # Tail latency at 5,000 events stays bounded rather than scaling O(history).
        self.assertLess(rows[2]["prefix_tail_median_ms"], max(rows[0]["prefix_tail_median_ms"] * 4.0, 50.0))

    def test_every_sample_must_validate_the_same_tail(self) -> None:
        original = measure_longevity._http_json
        calls: int

        def changed(origin: str, path: str, token: str) -> tuple[int, dict[str, Any]]:
            nonlocal calls
            status, page = original(origin, path, token)
            if path == "/events" and fault == "sequence":
                page["events"][0]["sequence"] = 2
            if path == "/events" and fault == "boundary":
                page["has_more"] = True
            if "prefix=validate" in path and "after=" in path:
                # One setup page, followed by two reads of the identical tail.
                calls += 1
                if fault == "consistent refusal" or (fault == "first refusal" and calls == 1):
                    return 410, {"code": "prefix_unavailable"}
                if calls == 1:
                    if fault == "server error":
                        return 503, {"code": "unavailable"}
                    if fault == "digest":
                        digest = page["prefix_sha256"]
                        page["prefix_sha256"] = ("1" if digest[0] == "0" else "0") + digest[1:]
                    if fault == "events":
                        page["events"][0]["body"] = {}
                    if fault == "validation":
                        del page["validated_prefix_sha256"]
            return status, page

        with patch.object(measure_longevity, "_http_json", changed):
            for fault, reason in (
                ("sequence", "unexpected history sequence"),
                ("boundary", "unexpected history boundary"),
                ("server error", "unexpected prefix tail outcome"),
                ("first refusal", "inconsistent prefix tail outcomes"),
                ("digest", "inconsistent prefix tail digest"),
                ("events", "validated page differs"),
                ("validation", "invalid prefix chain"),
            ):
                calls = 0
                with self.subTest(fault=fault), self.assertRaisesRegex(RuntimeError, reason):
                    measure_prefix_scaling(self.binary, (120,), samples=2)

            fault = "consistent refusal"
            calls = 0
            report = measure_prefix_scaling(self.binary, (120,), samples=2)
            self.assertEqual(calls, 2)
            self.assertEqual(report["rows"][0]["prefix_tail_status"], 410)
            self.assertEqual(report["rows"][0]["prefix_tail_code"], "prefix_unavailable")

    def test_prefix_requires_a_nonempty_history_and_tail(self) -> None:
        for size, tail, samples in ((50, 50, 1), (150, 101, 1), (150, 0, 1), (150, 50, 0)):
            with self.assertRaises(ValueError):
                measure_prefix_scaling(self.binary, (size,), samples=samples, tail_batch=tail)

    def test_cursor_longevity_retires_oldest_rows_without_429_lockout(self) -> None:
        report = measure_cursor_longevity(self.binary, window=16, boundaries=48)
        self.assertEqual(report["issue"], 588)
        self.assertEqual(report["configured_window"], 16)
        self.assertEqual(report["rows_after_three_unchanged_polls"], 1)
        self.assertEqual(report["capacity_refusals"], 0)
        self.assertGreaterEqual(report["boundaries_crossed"], 48 * 3)
        self.assertEqual(report["final_cursor_rows_by_principal"], {"agent:reader": 16})
        self.assertEqual(report["retirable_rows"], 16)
        retired = report["retired_token_checks"]
        self.assertEqual(retired["events_owner"], {"status": 410, "code": "cursor_expired"})
        self.assertEqual(retired["events_foreign"], {"status": 403, "code": "forbidden"})
        self.assertEqual(retired["events_cross_feed"], {"status": 400, "code": "invalid_cursor"})
        self.assertEqual(retired["prefix_owner"], {"status": 410, "code": "cursor_expired"})
        self.assertEqual(retired["changes_owner"], {"status": 410, "code": "cursor_expired"})
        self.assertEqual(report["latest_events_poll_status"], 200)
        self.assertEqual(report["latest_prefix_poll_status"], 200)

    def test_cli_modes_and_error_paths(self) -> None:
        out_buf = io.StringIO()
        with contextlib.redirect_stdout(out_buf):
            rc = main(["--mode", "quick", "--window", "12", "--boundaries", "24"])
        self.assertEqual(rc, 0)
        doc = json.loads(out_buf.getvalue())
        self.assertEqual(doc["mode"], "quick")
        self.assertIn("prefix_scaling", doc)
        self.assertIn("cursor_longevity", doc)
        self.assertEqual(doc["cursor_longevity"]["capacity_refusals"], 0)
        self.assertEqual(doc["cursor_longevity"]["final_cursor_rows_by_principal"]["agent:reader"], 12)

        with self.assertRaises(FileNotFoundError):
            find_host_binary(SCALE_DIR / "nonexistent-host-bin")

        with self.assertRaises(ValueError):
            measure_cursor_longevity(self.binary, window=2)

        with self.assertRaises(ValueError):
            measure_cursor_longevity(self.binary, window=16, boundaries=8)

        err_buf = io.StringIO()
        with contextlib.redirect_stderr(err_buf):
            with self.assertRaises(SystemExit) as ctx:
                main(["--mode", "bad"])
        self.assertEqual(ctx.exception.code, 2)


if __name__ == "__main__":  # pragma: no cover
    unittest.main()
