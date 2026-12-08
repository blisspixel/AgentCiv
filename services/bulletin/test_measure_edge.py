"""Tests for the pure parts of the Town Square measurement script."""
from __future__ import annotations

import os
from pathlib import Path
import subprocess
import tempfile
import unittest
from unittest import mock

from services.bulletin.measure_edge import (
    attribute,
    COMPOSITE_ALG,
    cache_label,
    command_stdout,
    cpu_delta_us,
    cpu_ns,
    descendants,
    keys_per_algorithm,
    markdown_table,
    parse_measure_lines,
    percentile,
    process_name,
    summarize,
    supported_algorithms,
    write_output_atomic,
)


def _line(**fields: object) -> str:
    import json

    return "[wrangler:info] agentciv-measure " + json.dumps(fields)


class ParseAndAttributeTests(unittest.TestCase):
    def test_parse_skips_noise_malformed_json_and_records_without_scope(self) -> None:
        text = "\n".join(
            [
                "GET /v1/posts 200 OK",
                "agentciv-measure {not json}",
                'agentciv-measure {"no_scope": 1}',
                'agentciv-measure ["list"]',
                _line(scope="edge", method="GET", path="/v1/posts", status=200),
            ]
        )
        self.assertEqual(parse_measure_lines(text), [{"scope": "edge", "method": "GET", "path": "/v1/posts", "status": 200}])

    def test_attribute_sums_object_records_until_the_matching_edge_marker(self) -> None:
        records = parse_measure_lines(
            "\n".join(
                [
                    _line(scope="construct", rows_read=9, rows_written=1, alarm_sets=0),
                    _line(scope="durable_object", method="GET", path="/v1/_internal/tier", status=200, rows_read=2, rows_written=0, alarm_sets=0),
                    _line(scope="alarm", rows_read=5, rows_written=5, alarm_sets=1),
                    _line(scope="durable_object", method="POST", path="/v1/_internal/posts", status=201, rows_read=7, rows_written=6, alarm_sets=1),
                    _line(scope="edge", method="GET", path="/v1/info", status=200),
                    _line(scope="edge", method="POST", path="/v1/posts", status=201),
                    _line(scope="durable_object", method="GET", path="/v1/posts", status=200, rows_read=100, rows_written=0, alarm_sets=0),
                ]
            )
        )
        self.assertEqual(
            attribute(records, "POST", "/v1/posts"),
            {"do_requests": 2, "rows_read": 9, "rows_written": 6, "alarm_sets": 1, "alarms_during": 1, "constructs_during": 1, "status": 201},
        )

    def test_attribute_waits_for_its_own_marker(self) -> None:
        records = parse_measure_lines(_line(scope="durable_object", rows_read=1, rows_written=0, alarm_sets=0))
        self.assertIsNone(attribute(records, "GET", "/v1/posts"))
        self.assertIsNone(attribute([], "GET", "/v1/posts"))


class ProcTests(unittest.TestCase):
    def setUp(self) -> None:
        self.temporary = tempfile.TemporaryDirectory()
        self.proc = Path(self.temporary.name)

    def tearDown(self) -> None:
        self.temporary.cleanup()

    def process(self, pid: int, parent: int, name: str, threads: dict[int, str]) -> None:
        root = self.proc / str(pid)
        (root / "task").mkdir(parents=True)
        (root / "stat").write_text(f"{pid} ({name} with space) S {parent} 1 1 0", encoding="utf-8")
        (root / "comm").write_text(name + "\n", encoding="utf-8")
        for tid, schedstat in threads.items():
            (root / "task" / str(tid)).mkdir()
            (root / "task" / str(tid) / "schedstat").write_text(schedstat, encoding="ascii")

    def test_descendants_cpu_and_names(self) -> None:
        self.process(10, 1, "node", {10: "5 0 0\n"})
        self.process(11, 10, "workerd", {11: "1000 2 3\n", 12: "250 0 0\n", 13: "garbage\n"})
        self.process(12, 11, "workerd", {14: "\n"})
        self.process(20, 1, "other", {20: "99 0 0\n"})
        (self.proc / "self").mkdir()
        (self.proc / "30").mkdir()  # no stat file: skipped
        (self.proc / "31").mkdir()
        (self.proc / "31" / "stat").write_text("31 (x) S notanumber", encoding="utf-8")
        self.assertEqual(sorted(descendants(10, self.proc)), [11, 12])
        self.assertEqual(descendants(20, self.proc), [])
        self.assertEqual(process_name(11, self.proc), "workerd")
        self.assertEqual(process_name(404, self.proc), "")
        self.assertEqual(cpu_ns([11, 12, 404], self.proc), 1250)

    def test_descendants_handles_pid_cycle_and_truncated_stat(self) -> None:
        self.process(10, 11, "node", {})
        self.process(11, 10, "workerd", {})
        (self.proc / "99").mkdir()
        (self.proc / "99" / "stat").write_text("99 (truncated without close", encoding="utf-8")
        self.assertEqual(descendants(10, self.proc), [11])

    def test_cpu_delta_underflow_command_stdout_and_atomic_output(self) -> None:
        self.assertEqual(cpu_delta_us(1000, 2500), (1.5, False))
        self.assertEqual(cpu_delta_us(2500, 1000), (0.0, True))
        with mock.patch("subprocess.run", side_effect=FileNotFoundError):
            self.assertEqual(command_stdout(["missing-tool"]), "")
        with mock.patch("subprocess.run", side_effect=subprocess.TimeoutExpired("tool", 1.0)):
            self.assertEqual(command_stdout(["slow-tool"]), "")
        out = self.proc / "out.json"
        write_output_atomic(out, '{"ok":true}\n')
        self.assertEqual(out.read_text(encoding="utf-8"), '{"ok":true}\n')
        if os.name == "posix":
            victim = self.proc / "victim.json"
            victim.write_text("keep", encoding="utf-8")
            link = self.proc / "sym.json"
            link.symlink_to(victim)
            with self.assertRaises(ValueError):
                write_output_atomic(link, "bad")
            self.assertEqual(victim.read_text(encoding="utf-8"), "keep")


class SummaryTests(unittest.TestCase):
    def test_percentile_nearest_rank_and_bounds(self) -> None:
        values = [float(value) for value in range(1, 101)]
        self.assertEqual(percentile(values, 0.5), 50.0)
        self.assertEqual(percentile(values, 0.99), 99.0)
        self.assertEqual(percentile(values, 1.0), 100.0)
        self.assertEqual(percentile([7.0], 0.01), 7.0)
        with self.assertRaises(ValueError):
            percentile([], 0.5)
        with self.assertRaises(ValueError):
            percentile([1.0], 0.0)

    def test_summary_and_table(self) -> None:
        samples = [
            {"status": 200, "cpu_us": 1500.0, "do_requests": 1, "rows_read": 3, "rows_written": 0, "alarm_sets": 0},
            {"status": 200, "cpu_us": 500.0, "do_requests": 1, "rows_read": 5, "rows_written": 0, "alarm_sets": 0},
        ]
        summary = summarize(samples)
        self.assertEqual(summary["samples"], 2)
        self.assertEqual(summary["statuses"], [200])
        self.assertEqual((summary["cpu_us_p50"], summary["cpu_us_p99"], summary["cpu_us_max"], summary["cpu_us_mean"]), (500.0, 1500.0, 1500.0, 1000.0))
        self.assertEqual((summary["rows_read_min"], summary["rows_read_max"]), (3, 5))
        table = markdown_table({"GET /v1/posts": summary})
        self.assertIn("| GET /v1/posts | 2 | 200 | 0.50 | 1.50 | 1.50 | 1 | 3 to 5 | 0 | 0 |", table)
        self.assertTrue(table.startswith("| Endpoint |"))

    def test_cache_label_follows_the_cache_status_outcome(self) -> None:
        self.assertEqual(cache_label("agentciv-read; hit"), " (cache hit)")
        self.assertEqual(cache_label("agentciv-read; fwd=miss; stored"), " (cache miss)")
        self.assertEqual(cache_label("agentciv-read; fwd=miss"), " (cache miss)")
        self.assertEqual(cache_label(None), " (read cache off)")


class _Edge:
    def __init__(self, backend: str | None) -> None:
        self.backend = backend

    def _probe_ml_dsa_65_backend(self) -> str | None:
        return self.backend


class AlgorithmChoiceTests(unittest.TestCase):
    def test_only_advertised_algorithms_with_an_openssl_signer_are_measured(self) -> None:
        every = {"supported_algs": ["ed25519", "ml-dsa-65", COMPOSITE_ALG]}
        self.assertEqual(supported_algorithms(_Edge("openssl"), every), ["ed25519", "ml-dsa-65", COMPOSITE_ALG])
        self.assertEqual(supported_algorithms(_Edge("node"), every), ["ed25519"])
        self.assertEqual(supported_algorithms(_Edge(None), every), ["ed25519"])
        # A failed composite self-check withholds the tag, so it is not measured.
        self.assertEqual(supported_algorithms(_Edge("openssl"), {"supported_algs": ["ed25519", "ml-dsa-65"]}), ["ed25519", "ml-dsa-65"])
        self.assertEqual(supported_algorithms(_Edge("openssl"), {"supported_algs": ["ed25519", COMPOSITE_ALG]}), ["ed25519", COMPOSITE_ALG])
        self.assertEqual(supported_algorithms(_Edge("openssl"), {}), ["ed25519"])

    def test_keys_per_algorithm_keeps_eight_keys_at_most(self) -> None:
        self.assertEqual(keys_per_algorithm(["ed25519", "ml-dsa-65", COMPOSITE_ALG]), {"ed25519": 4, "ml-dsa-65": 2, COMPOSITE_ALG: 2})
        self.assertEqual(keys_per_algorithm(["ed25519", "ml-dsa-65"]), {"ed25519": 4, "ml-dsa-65": 4})
        self.assertEqual(keys_per_algorithm(["ed25519", COMPOSITE_ALG]), {"ed25519": 4, COMPOSITE_ALG: 4})
        self.assertEqual(keys_per_algorithm(["ed25519"]), {"ed25519": 4})


if __name__ == "__main__":
    unittest.main()
