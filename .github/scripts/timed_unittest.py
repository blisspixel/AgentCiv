#!/usr/bin/env python3
"""Run unittest discovery with per-test durations and a bounded per-test watchdog.

It runs the same discovery as `python -m unittest discover -s DIR -p PATTERN`
and adds two things for slow or stalled CI jobs:

- one flushed line per test with its duration and outcome, so the log
  timestamps show progress, plus the time spent between tests in class and
  module fixtures when that time is noticeable, and a list of the slowest
  tests at the end. Each line also counts the child processes the test
  started directly, from the `subprocess.Popen` audit event, so a slow test
  can be told apart from a test that starts many processes;
- a watchdog that is re-armed at every test boundary. When one test, or the
  fixtures between two tests, runs longer than `--test-timeout` seconds, it
  writes the stack of every thread to stderr and ends the process with a
  nonzero status instead of hanging. Child processes a stalled test started
  are not stopped by it.

The watchdog is a hang guard, not a performance budget: the bound is far above
any expected test duration.

Exit status: 0 when every test passed or was skipped, 1 when a test failed or
the watchdog fired, 2 when the arguments are invalid.
"""

from __future__ import annotations

import argparse
from collections.abc import Callable, Sequence
import faulthandler
import os
import sys
import time
from typing import IO, TextIO, cast
import unittest

DEFAULT_TEST_TIMEOUT_SECONDS = 600.0
FIXTURE_REPORT_SECONDS = 1.0


class SpawnCounter:
    """Counts `subprocess.Popen` audit events in this process. Audit hooks cannot be removed."""

    def __init__(self) -> None:
        self.count = 0

    def __call__(self, event: str, args: tuple[object, ...]) -> None:
        if event == "subprocess.Popen":
            self.count += 1


SPAWNS = SpawnCounter()


class Watchdog:
    """Re-armable `faulthandler` timer that dumps every thread and exits."""

    def __init__(self, seconds: float, stream: IO[str]) -> None:
        self.seconds = seconds
        self.stream = stream

    def arm(self) -> None:
        faulthandler.dump_traceback_later(self.seconds, repeat=False, file=self.stream, exit=True)

    def cancel(self) -> None:
        faulthandler.cancel_dump_traceback_later()


class TimedResult(unittest.TextTestResult):
    """Text result that writes one duration line per test and keeps the durations."""

    # Run it at verbosity 0, so the base class writes no dots; this class writes its own lines.
    watchdog: Watchdog | None = None
    timings: list[tuple[float, str]]
    _started = 0.0
    _stopped: float | None = None
    _before = (0, 0, 0, 0, 0)
    _spawns = 0

    def startTestRun(self) -> None:
        self.timings = []
        super().startTestRun()

    def _counts(self) -> tuple[int, int, int, int, int]:
        return (len(self.failures), len(self.errors), len(self.skipped),
                len(self.expectedFailures), len(self.unexpectedSuccesses))

    def _line(self, text: str) -> None:
        self.stream.write(text + "\n")
        self.stream.flush()

    def startTest(self, test: unittest.TestCase) -> None:
        now = time.perf_counter()
        if self._stopped is not None and now - self._stopped >= FIXTURE_REPORT_SECONDS:
            self._line(f"{now - self._stopped:9.3f}s fixtures before {test.id()}")
        if self.watchdog is not None:
            self.watchdog.arm()
        self._before = self._counts()
        self._spawns = SPAWNS.count
        self._started = now
        super().startTest(test)

    def stopTest(self, test: unittest.TestCase) -> None:
        super().stopTest(test)
        now = time.perf_counter()
        elapsed = now - self._started
        after = self._counts()
        labels = ("FAIL", "ERROR", "skipped", "expected failure", "unexpected success")
        changed = [label for label, old, new in zip(labels, self._before, after) if new > old]
        self.timings.append((elapsed, test.id()))
        spawned = SPAWNS.count - self._spawns
        self._line(f"{elapsed:9.3f}s {', '.join(changed) or 'ok'} {test.id()} (processes started: {spawned})")
        self._stopped = now
        if self.watchdog is not None:
            # Also bound the class and module fixtures that run before the next test.
            self.watchdog.arm()


def slowest(timings: Sequence[tuple[float, str]], count: int) -> list[str]:
    ranked = sorted(timings, key=lambda item: (-item[0], item[1]))[:count]
    return [f"{seconds:9.3f}s {name}" for seconds, name in ranked]


def parse(argv: Sequence[str]) -> argparse.Namespace:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--test-timeout", type=float, default=DEFAULT_TEST_TIMEOUT_SECONDS,
                        help="seconds one test or fixture gap may run before every stack is dumped")
    parser.add_argument("--slowest", type=int, default=25, help="how many of the slowest tests to list")
    commands = parser.add_subparsers(dest="command", required=True)
    discover = commands.add_parser("discover", help="discover tests as python -m unittest discover does")
    discover.add_argument("-s", "--start-directory", default=".")
    discover.add_argument("-p", "--pattern", default="test*.py")
    discover.add_argument("-t", "--top-level-directory", default=None)
    args = parser.parse_args(argv)
    if not 0 < args.test_timeout <= 86400:
        parser.error("--test-timeout must be greater than 0 and at most 86400")
    if args.slowest < 0:
        parser.error("--slowest must not be negative")
    return args


def run(args: argparse.Namespace, stream: TextIO) -> int:
    watchdog = Watchdog(args.test_timeout, sys.stderr)
    started = time.perf_counter()
    watchdog.arm()
    try:
        suite = unittest.TestLoader().discover(args.start_directory, args.pattern, args.top_level_directory)

        class Result(TimedResult):
            pass

        Result.watchdog = watchdog
        # typeshed types the result stream as a protocol the base class wraps; the class accepts it.
        factory = cast("Callable[..., unittest.TextTestResult]", Result)
        runner = unittest.TextTestRunner(stream=stream, verbosity=0, resultclass=factory)
        result = runner.run(suite)
    finally:
        watchdog.cancel()
    total = time.perf_counter() - started
    if isinstance(result, TimedResult) and args.slowest:
        stream.write(f"Slowest {min(args.slowest, len(result.timings))} of {len(result.timings)} tests "
                     f"({total:.3f}s in all):\n")
        for line in slowest(result.timings, args.slowest):
            stream.write(line + "\n")
        stream.flush()
    return 0 if result.wasSuccessful() else 1


def main(argv: Sequence[str] | None = None) -> int:
    args = parse(sys.argv[1:] if argv is None else argv)
    # Match `python -m unittest`, which puts the working directory first on the
    # import path, rather than this script's directory.
    sys.addaudithook(SPAWNS)
    script_directory = os.path.dirname(os.path.abspath(__file__))
    if sys.path and os.path.abspath(sys.path[0] or os.curdir) == script_directory:
        sys.path[0] = os.getcwd()
    return run(args, sys.stderr)


if __name__ == "__main__":
    raise SystemExit(main())
