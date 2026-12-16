"""Exercise the timed unittest runner: duration lines, outcomes, fixture gaps, and the watchdog."""

from __future__ import annotations

import contextlib
import io
from pathlib import Path
import subprocess
import sys
import tempfile
import textwrap
import time
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parent))

import timed_unittest as timed  # noqa: E402

SCRIPT = Path(__file__).resolve().parent / "timed_unittest.py"

MIXED = '''
import subprocess
import sys
import time
import unittest


class Mixed(unittest.TestCase):
    def test_a_passes(self) -> None:
        pass

    def test_b_fails(self) -> None:
        self.assertEqual(1, 2)

    def test_c_errors(self) -> None:
        raise RuntimeError("boom")

    @unittest.skip("not here")
    def test_d_skipped(self) -> None:
        pass

    def test_e_sleeps(self) -> None:
        time.sleep(0.2)

    def test_f_starts_two_processes(self) -> None:
        for _ in range(2):
            subprocess.run([sys.executable, "-c", "pass"], check=True)


class SlowFixture(unittest.TestCase):
    @classmethod
    def setUpClass(cls) -> None:
        time.sleep(1.1)

    def test_after_fixture(self) -> None:
        pass
'''

PASSING = '''
import unittest


class Passing(unittest.TestCase):
    def test_one(self) -> None:
        pass

    def test_two(self) -> None:
        pass
'''

STALLED = '''
import threading
import unittest


class Stalled(unittest.TestCase):
    def test_fast(self) -> None:
        pass

    def test_waits_forever(self) -> None:
        threading.Event().wait()
'''

STALLED_FIXTURE = '''
import threading
import unittest


class First(unittest.TestCase):
    def test_fast(self) -> None:
        pass


class StalledFixture(unittest.TestCase):
    @classmethod
    def setUpClass(cls) -> None:
        threading.Event().wait()

    def test_never_runs(self) -> None:
        pass
'''


def write_suite(directory: Path, source: str) -> None:
    (directory / "test_fixture_suite.py").write_text(textwrap.dedent(source), encoding="utf-8")


def run_script(directory: Path, *arguments: str, timeout: float = 60) -> subprocess.CompletedProcess[str]:
    return subprocess.run(
        [sys.executable, str(SCRIPT), *arguments, "discover", "-s", str(directory), "-p", "test_*.py"],
        capture_output=True, text=True, timeout=timeout, check=False, cwd=directory)


class ArgumentTests(unittest.TestCase):
    def test_defaults_match_unittest_discover(self) -> None:
        args = timed.parse(["discover"])
        self.assertEqual((args.start_directory, args.pattern, args.top_level_directory), (".", "test*.py", None))
        self.assertEqual(args.test_timeout, timed.DEFAULT_TEST_TIMEOUT_SECONDS)
        self.assertEqual(args.slowest, 25)

    def test_invalid_bounds_and_missing_command_are_refused(self) -> None:
        for argv in (["--test-timeout", "0", "discover"], ["--test-timeout", "-1", "discover"],
                     ["--test-timeout", "nan", "discover"], ["--test-timeout", "86401", "discover"],
                     ["--slowest", "-1", "discover"], []):
            with self.subTest(argv=argv), contextlib.redirect_stderr(io.StringIO()), \
                    self.assertRaises(SystemExit) as raised:
                timed.parse(argv)
            self.assertEqual(raised.exception.code, 2)

    def test_slowest_orders_by_duration_then_name(self) -> None:
        timings = [(0.5, "b"), (2.0, "c"), (0.5, "a"), (1.0, "d")]
        self.assertEqual([line.split()[-1] for line in timed.slowest(timings, 3)], ["c", "d", "a"])
        self.assertEqual(timed.slowest(timings, 0), [])


class RunTests(unittest.TestCase):
    def test_each_test_reports_duration_outcome_and_fixture_gap(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            directory = Path(temporary)
            write_suite(directory, MIXED)
            completed = run_script(directory, "--slowest", "2")
        self.assertEqual(completed.returncode, 1, completed.stderr)
        lines = completed.stderr.split("\nRan ", 1)[0].splitlines()
        prefix = "test_fixture_suite."

        def line_for(name: str) -> list[str]:
            return [line for line in lines
                    if line.endswith(" " + prefix + name) or f" {prefix}{name} (processes started: " in line]

        expected = {"Mixed.test_a_passes": "ok", "Mixed.test_b_fails": "FAIL", "Mixed.test_c_errors": "ERROR",
                    "Mixed.test_d_skipped": "skipped", "Mixed.test_e_sleeps": "ok",
                    "Mixed.test_f_starts_two_processes": "ok",
                    "SlowFixture.test_after_fixture": "ok"}
        for name, outcome in expected.items():
            matched = [line for line in line_for(name) if "fixtures before" not in line]
            self.assertEqual(len(matched), 1, (name, lines))
            seconds, label = matched[0].split()[0], matched[0].split()[1]
            self.assertTrue(seconds.endswith("s") and float(seconds[:-1]) >= 0, matched[0])
            self.assertEqual(label.rstrip(","), outcome, matched[0])
        spawner = next(line for line in line_for("Mixed.test_f_starts_two_processes"))
        self.assertTrue(spawner.endswith("(processes started: 2)"), spawner)
        self.assertTrue(line_for("Mixed.test_a_passes")[0].endswith("(processes started: 0)"), lines)
        sleeper = next(line for line in line_for("Mixed.test_e_sleeps"))
        self.assertGreaterEqual(float(sleeper.split()[0][:-1]), 0.15)
        gap = [line for line in line_for("SlowFixture.test_after_fixture") if "fixtures before" in line]
        self.assertEqual(len(gap), 1, lines)
        self.assertGreaterEqual(float(gap[0].split()[0][:-1]), 1.0)
        self.assertIn("Slowest 2 of 7 tests", completed.stderr)
        summary = completed.stderr.split("Slowest 2 of 7 tests", 1)[1].splitlines()[1:3]
        self.assertEqual(len(summary), 2, summary)
        durations = [float(line.split()[0][:-1]) for line in summary]
        self.assertEqual(durations, sorted(durations, reverse=True), summary)
        self.assertGreaterEqual(durations[0], 0.15, summary)
        self.assertIn("FAILED (failures=1, errors=1, skipped=1)", completed.stderr)
        self.assertNotIn("Fatal Python error", completed.stderr)

    def test_passing_suite_exits_zero_without_a_summary_when_disabled(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            directory = Path(temporary)
            write_suite(directory, PASSING)
            completed = run_script(directory, "--slowest", "0")
        self.assertEqual(completed.returncode, 0, completed.stderr)
        self.assertNotIn("Slowest", completed.stderr)
        self.assertIn("Ran 2 tests", completed.stderr)
        self.assertEqual(sum(1 for line in completed.stderr.splitlines()
                                 if line.endswith("Passing.test_one (processes started: 0)")), 1)

    def test_in_process_run_returns_status_and_cancels_the_watchdog(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            directory = Path(temporary)
            write_suite(directory, PASSING)
            stream = io.StringIO()
            args = timed.parse(["--test-timeout", "30", "discover", "-s", str(directory), "-p", "test_*.py"])
            try:
                status = timed.run(args, stream)
            finally:
                sys.modules.pop("test_fixture_suite", None)
                if str(directory) in sys.path:
                    sys.path.remove(str(directory))
        self.assertEqual(status, 0, stream.getvalue())
        self.assertIn("Slowest 2 of 2 tests", stream.getvalue())


class WatchdogTests(unittest.TestCase):
    def assert_watchdog_fired(self, source: str, frame: str) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            directory = Path(temporary)
            write_suite(directory, source)
            started = time.monotonic()
            completed = run_script(directory, "--test-timeout", "2", timeout=120)
            elapsed = time.monotonic() - started
        self.assertNotEqual(completed.returncode, 0, completed.stderr)
        self.assertLess(elapsed, 60)
        self.assertIn("Timeout", completed.stderr)
        self.assertIn(frame, completed.stderr)
        self.assertIn("test_fixture_suite.py", completed.stderr)
        self.assertNotIn("Ran ", completed.stderr)

    def test_stalled_test_dumps_stacks_and_fails(self) -> None:
        self.assert_watchdog_fired(STALLED, "test_waits_forever")

    def test_stalled_class_fixture_dumps_stacks_and_fails(self) -> None:
        self.assert_watchdog_fired(STALLED_FIXTURE, "setUpClass")

    def test_stalled_import_during_discovery_dumps_stacks_and_fails(self) -> None:
        stalled_import = (
            "import time\n"
            "def stall_at_import():\n"
            "    time.sleep(30)\n"
            "stall_at_import()\n"
        )
        self.assert_watchdog_fired(stalled_import, "stall_at_import")


if __name__ == "__main__":
    unittest.main()
