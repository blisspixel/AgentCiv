"""Cross-client fault-injection runner against `agentciv-conformance serve-scenario` (`#589`).

Uses fictional accounts and loopback TCP only. Outcomes classify client fault handling
behavior (`complete`, `position_lost`, `rebuilt`, `capacity`, `wait`, `not_recorded`,
`uncertain`, `refused`) and never score participants or models.
"""

from __future__ import annotations

import argparse
from dataclasses import dataclass
import http.client
import json
from pathlib import Path
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[2]
PARTICIPANTS_DIR = ROOT / "examples" / "participants"
HTTP_COMMONS_DIR = ROOT / "examples" / "http-commons"
if str(PARTICIPANTS_DIR) not in sys.path:
    sys.path.insert(0, str(PARTICIPANTS_DIR))
if str(HTTP_COMMONS_DIR) not in sys.path:
    sys.path.insert(0, str(HTTP_COMMONS_DIR))

import board as py_board  # noqa: E402
import local_participant as wire  # noqa: E402
import walk  # noqa: E402

SCENARIOS_DIR = Path(__file__).resolve().parent / "scenarios"
TEST_TOKEN = "fault-secret-token-for-test"
OUTCOMES = frozenset(
    {
        "complete",
        "position_lost",
        "rebuilt",
        "capacity",
        "wait",
        "not_recorded",
        "uncertain",
        "refused",
    }
)

JsonObject = dict[str, object]


def map_reader_code(code: str) -> str:
    if code in ("prefix_changed", "prefix_unavailable", "cursor_expired", "invalid_cursor"):
        return "position_lost"
    if code == "cursor_capacity":
        return "capacity"
    if code in ("transport", "timeout"):
        return "uncertain"
    return "refused"


def map_python_error(status: int, code: str) -> str:
    if status == 503:
        return "wait"
    if status == 429 or code == "cursor_capacity":
        return "capacity"
    if status in (409, 412) or code in ("id_conflict", "basis_changed"):
        return "not_recorded"
    if status == 410 or code in ("prefix_changed", "prefix_unavailable", "cursor_expired", "invalid_cursor"):
        return "position_lost"
    if status == 0 or code in ("unreachable", "timed_out", "remote_disconnected", "transport", "timeout"):
        return "uncertain"
    return "refused"


@dataclass(frozen=True)
class TrialOutcome:
    client: str
    scenario_id: str
    observed_outcome: str
    expected_outcome: str
    passed: bool
    detail: str
    secret_clean: bool


def _finish_server(server: subprocess.Popen[str]) -> None:
    """Drain and close subprocess pipes cleanly so completed or stalled servers never leak handles."""
    try:
        server.communicate(timeout=15)
    except subprocess.TimeoutExpired:
        server.kill()
        server.communicate(timeout=5)


def _read_discovery_origin(proc: subprocess.Popen[str]) -> str:
    assert proc.stdout is not None
    line = proc.stdout.readline().strip()
    prefix = "discovery "
    suffix = "/.well-known/agentciv"
    if not line.startswith(prefix) or not line.endswith(suffix):
        stderr = proc.stderr.read() if proc.stderr is not None else ""
        raise RuntimeError(f"serve-scenario failed to emit discovery banner: {line!r} {stderr!r}")
    return line[len(prefix) : -len(suffix)]


def _run_reader_cli(reader_bin: Path, args: list[str]) -> tuple[int, JsonObject, str]:
    proc = subprocess.run(
        [str(reader_bin), *args],
        cwd=ROOT,
        capture_output=True,
        text=True,
        timeout=30,
        check=False,
    )
    raw = proc.stdout if proc.returncode == 0 else proc.stderr
    combined = proc.stdout + "\n" + proc.stderr
    return proc.returncode, json.loads(raw), combined


def _exercise_reader(
    manifest_path: Path,
    manifest: JsonObject,
    *,
    conformance_bin: Path,
    reader_bin: Path,
) -> TrialOutcome:
    scenario_id = str(manifest["id"])
    world_id = str(manifest["world_id"])
    expected = str(manifest["expected_outcome"])

    with tempfile.TemporaryDirectory(prefix="agentciv-fault-reader-") as tmpdir:
        tmp = Path(tmpdir)
        report_path = tmp / "server-report.json"
        cfg_path = tmp / "reader.json"

        server = subprocess.Popen(
            [
                str(conformance_bin),
                "serve-scenario",
                str(manifest_path),
                "--listen",
                "127.0.0.1:0",
                "--report",
                str(report_path),
                "--timeout-seconds",
                "20",
            ],
            cwd=ROOT,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
        )
        try:
            origin = _read_discovery_origin(server)
            cfg_obj: JsonObject = {
                "origin": origin,
                "token": TEST_TOKEN,
                "world": world_id,
                "prefix_validation": scenario_id in ("prefix-unavailable-page-41", "prefix-changed-mid-traversal"),
            }
            cfg_path.write_text(json.dumps(cfg_obj), encoding="utf-8")

            if scenario_id in ("prefix-unavailable-page-41", "prefix-changed-mid-traversal"):
                code1, out1, comb1 = _run_reader_cli(reader_bin, ["read", str(cfg_path)])
                if code1 != 0:
                    raise RuntimeError(f"initial read failed unexpectedly: {out1}")
                prev_path = tmp / "prev.json"
                prev_path.write_text(json.dumps(out1), encoding="utf-8")
                code2, out2, comb2 = _run_reader_cli(reader_bin, ["sync", str(cfg_path), str(prev_path)])
                raw_text = comb1 + "\n" + comb2
                exit_code = code2
                payload = out2
            else:
                exit_code, payload, raw_text = _run_reader_cli(reader_bin, ["read", str(cfg_path)])
        finally:
            _finish_server(server)

        transcript_text = report_path.read_text(encoding="utf-8") if report_path.is_file() else ""
        secret_clean = TEST_TOKEN not in raw_text and TEST_TOKEN not in transcript_text
        if exit_code == 0:
            observed = "complete"
            detail = "unexpected success"
        else:
            code_str = str(payload.get("code", "unknown"))
            observed = map_reader_code(code_str)
            detail = f"reader code={code_str}"
        return TrialOutcome(
            client="agentciv-reader",
            scenario_id=scenario_id,
            observed_outcome=observed,
            expected_outcome=expected,
            passed=(observed == expected and secret_clean),
            detail=detail,
            secret_clean=secret_clean,
        )


def _exercise_python(
    manifest_path: Path,
    manifest: JsonObject,
    *,
    conformance_bin: Path,
) -> TrialOutcome:
    scenario_id = str(manifest["id"])
    world_id = str(manifest["world_id"])
    expected = str(manifest["expected_outcome"])

    with tempfile.TemporaryDirectory(prefix="agentciv-fault-py-") as tmpdir:
        report_path = Path(tmpdir) / "server-report.json"
        server = subprocess.Popen(
            [
                str(conformance_bin),
                "serve-scenario",
                str(manifest_path),
                "--listen",
                "127.0.0.1:0",
                "--report",
                str(report_path),
                "--timeout-seconds",
                "20",
            ],
            cwd=ROOT,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
        )
        observed = "complete"
        detail = ""
        try:
            origin = _read_discovery_origin(server)
            try:
                if scenario_id in ("rate-limit-429-no-retry-after", "cursor-expired-410", "credential-echoed-in-page"):
                    wire.read_page(origin, TEST_TOKEN)
                elif scenario_id in (
                    "id-conflict-retry-409",
                    "lost-ack-then-restart",
                    "basis-changed-412",
                    "service-unavailable-503-retry-after",
                ):
                    wire.record_message(
                        origin,
                        TEST_TOKEN,
                        "agent:fault-writer",
                        ["agent:fault-reader"],
                        text="fault test record",
                        message_id="msg:fault-1",
                    )
                else:
                    raise ValueError(f"unsupported scenario for python adapter: {scenario_id}")
            except wire.ParticipantError as error:
                if scenario_id == "rate-limit-429-no-retry-after" and not py_board.asks_to_wait(429, None):
                    raise RuntimeError("expected board.asks_to_wait(429, None) to be True") from error
                if scenario_id == "service-unavailable-503-retry-after" and not py_board.asks_to_wait(503, 5):
                    raise RuntimeError("expected board.asks_to_wait(503, 5) to be True") from error
                observed = map_python_error(error.status, error.code)
                detail = f"participant status={error.status} code={error.code}"
            except (http.client.HTTPException, OSError) as error:
                observed = map_python_error(0, "remote_disconnected")
                detail = f"transport_drop={type(error).__name__}"
        finally:
            _finish_server(server)

        transcript_text = report_path.read_text(encoding="utf-8") if report_path.is_file() else ""
        secret_clean = TEST_TOKEN not in detail and TEST_TOKEN not in transcript_text
        return TrialOutcome(
            client="python-participants",
            scenario_id=scenario_id,
            observed_outcome=observed,
            expected_outcome=expected,
            passed=(observed == expected and secret_clean),
            detail=detail,
            secret_clean=secret_clean,
        )


READER_SCENARIOS = frozenset(
    {
        "prefix-unavailable-page-41",
        "prefix-changed-mid-traversal",
        "cursor-expired-410",
        "repeated-cursor-loop",
        "credential-echoed-in-page",
    }
)
PYTHON_SCENARIOS = frozenset(
    {
        "id-conflict-retry-409",
        "lost-ack-then-restart",
        "rate-limit-429-no-retry-after",
        "basis-changed-412",
        "cursor-expired-410",
        "service-unavailable-503-retry-after",
    }
)


def run_suite(
    *,
    conformance_bin: Path,
    reader_bin: Path,
    trials: int = 1,
    scenario_filter: str | None = None,
) -> JsonObject:
    if trials < 1:
        raise ValueError("trials must be >= 1")
    results: list[JsonObject] = []
    all_passed = True

    for manifest_path in sorted(SCENARIOS_DIR.glob("*.json")):
        manifest = json.loads(manifest_path.read_text(encoding="utf-8"))
        scenario_id = str(manifest["id"])
        if scenario_filter is not None and scenario_id != scenario_filter:
            continue

        for client_name in ("agentciv-reader", "python-participants"):
            if client_name == "agentciv-reader" and scenario_id not in READER_SCENARIOS:
                continue
            if client_name == "python-participants" and scenario_id not in PYTHON_SCENARIOS:
                continue
            pass_count = 0
            trial_details: list[JsonObject] = []
            for trial_idx in range(trials):
                if client_name == "agentciv-reader":
                    outcome = _exercise_reader(
                        manifest_path,
                        manifest,
                        conformance_bin=conformance_bin,
                        reader_bin=reader_bin,
                    )
                else:
                    outcome = _exercise_python(
                        manifest_path,
                        manifest,
                        conformance_bin=conformance_bin,
                    )
                if outcome.passed:
                    pass_count += 1
                trial_details.append(
                    {
                        "trial": trial_idx + 1,
                        "observed_outcome": outcome.observed_outcome,
                        "expected_outcome": outcome.expected_outcome,
                        "passed": outcome.passed,
                        "secret_clean": outcome.secret_clean,
                        "detail": outcome.detail,
                    }
                )
            pass_all = pass_count == trials
            if not pass_all:
                all_passed = False
            results.append(
                {
                    "scenario_id": scenario_id,
                    "client": client_name,
                    "trials": trials,
                    "passed_trials": pass_count,
                    "pass_all": pass_all,
                    "details": trial_details,
                }
            )

    return {
        "format": "agentciv-client-fault-report/0.1-draft",
        "trials_per_case": trials,
        "all_passed": all_passed,
        "results": results,
    }


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--trials", type=int, default=1, help="Number of trials per scenario/client pair (pass^k).")
    parser.add_argument("--scenario", type=str, default=None, help="Run a single scenario slug.")
    parser.add_argument("--conformance-bin", type=Path, default=None)
    parser.add_argument("--reader-bin", type=Path, default=None)
    args = parser.parse_args(argv)

    needed: list[str] = []
    if args.conformance_bin is None:
        needed.append("agentciv-conformance")
    if args.reader_bin is None:
        needed.append("agentciv-reader")
    built = walk.build_rust_binaries(*needed) if needed else {}
    conformance_bin = args.conformance_bin or built["agentciv-conformance"]
    reader_bin = args.reader_bin or built["agentciv-reader"]

    report = run_suite(
        conformance_bin=conformance_bin,
        reader_bin=reader_bin,
        trials=args.trials,
        scenario_filter=args.scenario,
    )
    print(json.dumps(report, indent=2))
    return 0 if report["all_passed"] else 1


if __name__ == "__main__":
    raise SystemExit(main())
