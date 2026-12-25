"""Measure CPU time and SQLite rows per Town Square `/v1` endpoint under local workerd.

This is the reproducible measurement for spec rollout gate 2 (packet row G20).
It starts the same disposable local runtime as `test_edge.py`, with writes
open and the opt-in `AGENTCIV_STORAGE_METRICS=true` variable, then drives
every `/v1` endpoint one request at a time.

For each request it records:

- CPU time: the change in on-CPU nanoseconds summed over every thread of the
  local `workerd` processes (`/proc/PID/task/TID/schedstat`, Linux only). The
  edge Worker and the Durable Object run in the same local process, so this is
  their combined CPU plus local runtime overhead: an upper bound on the edge
  invocation's own CPU time, not the provider's meter.
- Durable Object requests, rows read, rows written, and `setAlarm` calls: from
  the Worker's own SQLite cursor counters (`rowsRead`, `rowsWritten`), logged
  only when the opt-in variable is set.

Run from the repository root after building the Worker and site:

    python -m services.bulletin.measure_edge --rounds 3 --samples 30 --output FILE

Each round uses a fresh runtime and fresh storage. Machine load average is
recorded before and after each round. No request leaves the loopback address.
"""
from __future__ import annotations

import argparse
import json
import math
import os
from pathlib import Path
import re
import shutil
import statistics
import subprocess
import sys
import tempfile
import time
from typing import Any, Callable
import uuid

LOG_PATTERN = re.compile(r"agentciv-measure (\{.*\})")
ADMIN_SECRET = "operator-fixture-secret-0123456789abcdef0123456789"
CHALLENGE_SECRET = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"


def parse_measure_lines(text: str) -> list[dict[str, Any]]:
    """Return the measurement records found in runtime log text, in order."""
    records: list[dict[str, Any]] = []
    for line in text.splitlines():
        match = LOG_PATTERN.search(line)
        if match is None:
            continue
        try:
            record = json.loads(match.group(1))
        except json.JSONDecodeError:
            continue
        if isinstance(record, dict) and isinstance(record.get("scope"), str):
            records.append(record)
    return records


def attribute(records: list[dict[str, Any]], method: str, path: str) -> dict[str, Any] | None:
    """Sum Durable Object records up to the first edge marker for this request.

    Returns None until the matching edge marker has been logged. Alarm and
    constructor records are reported separately, never added to the request.
    """
    totals = {"do_requests": 0, "rows_read": 0, "rows_written": 0, "alarm_sets": 0, "alarms_during": 0, "constructs_during": 0}
    for record in records:
        scope = record["scope"]
        if scope == "durable_object":
            totals["do_requests"] += 1
            for name in ("rows_read", "rows_written", "alarm_sets"):
                totals[name] += int(record.get(name, 0))
        elif scope == "alarm":
            totals["alarms_during"] += 1
        elif scope == "construct":
            totals["constructs_during"] += 1
        elif scope == "edge":
            if record.get("method") == method and record.get("path") == path:
                result: dict[str, Any] = dict(totals)
                result["status"] = int(record.get("status", 0))
                return result
    return None


def descendants(root_pid: int, proc: Path = Path("/proc")) -> list[int]:
    """Return every descendant process ID of root_pid."""
    parents: dict[int, int] = {}
    for entry in proc.iterdir():
        if not entry.name.isdigit():
            continue
        try:
            stat = (entry / "stat").read_text(encoding="utf-8", errors="replace")
        except OSError:
            continue
        # The command name is parenthesized and can contain spaces.
        close = stat.rfind(")")
        if close < 0:
            continue
        fields = stat[close + 2 :].split()
        if len(fields) > 1 and fields[1].isdigit():
            parents[int(entry.name)] = int(fields[1])
    found: list[int] = []
    visited = {root_pid}
    frontier = [root_pid]
    while frontier:
        current = frontier.pop()
        children = sorted(
            pid for pid, parent in parents.items() if parent == current and pid not in visited
        )
        visited.update(children)
        found.extend(children)
        frontier.extend(children)
    return found


def process_name(pid: int, proc: Path = Path("/proc")) -> str:
    try:
        return (proc / str(pid) / "comm").read_text(encoding="utf-8").strip()
    except OSError:
        return ""


def cpu_ns(pids: list[int], proc: Path = Path("/proc")) -> int:
    """Sum on-CPU nanoseconds over every thread of the given processes."""
    total = 0
    for pid in pids:
        task_dir = proc / str(pid) / "task"
        try:
            tasks = list(task_dir.iterdir())
        except OSError:
            continue
        for task in tasks:
            try:
                total += int((task / "schedstat").read_text(encoding="ascii").split()[0])
            except (OSError, ValueError, IndexError):
                continue
    return total


def percentile(values: list[float], fraction: float) -> float:
    """Nearest-rank percentile; fraction in (0, 1]."""
    if not values:
        raise ValueError("no values")
    if not 0 < fraction <= 1:
        raise ValueError("fraction must be in (0, 1]")
    ordered = sorted(values)
    rank = max(1, math.ceil(fraction * len(ordered)))
    return ordered[rank - 1]


def summarize(samples: list[dict[str, Any]]) -> dict[str, Any]:
    """Summarize samples of one endpoint label across every round."""
    cpu = [float(sample["cpu_us"]) for sample in samples]
    summary: dict[str, Any] = {
        "samples": len(samples),
        "statuses": sorted({int(sample["status"]) for sample in samples}),
        "cpu_us_p50": round(percentile(cpu, 0.5), 1),
        "cpu_us_p99": round(percentile(cpu, 0.99), 1),
        "cpu_us_max": round(max(cpu), 1),
        "cpu_us_mean": round(statistics.fmean(cpu), 1),
    }
    for name in ("do_requests", "rows_read", "rows_written", "alarm_sets"):
        values = [int(sample[name]) for sample in samples]
        summary[f"{name}_min"] = min(values)
        summary[f"{name}_max"] = max(values)
    return summary


def markdown_table(summaries: dict[str, dict[str, Any]]) -> str:
    """Render endpoint summaries as a Markdown table."""
    lines = [
        "| Endpoint | n | Status | CPU p50 (ms) | CPU p99 (ms) | CPU max (ms) | DO requests | Rows read | Rows written | setAlarm |",
        "| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |",
    ]

    def span(summary: dict[str, Any], name: str) -> str:
        low, high = summary[f"{name}_min"], summary[f"{name}_max"]
        return str(low) if low == high else f"{low} to {high}"

    for label, summary in summaries.items():
        statuses = ", ".join(str(status) for status in summary["statuses"])
        lines.append(
            f"| {label} | {summary['samples']} | {statuses} | {summary['cpu_us_p50'] / 1000:.2f} | {summary['cpu_us_p99'] / 1000:.2f} | {summary['cpu_us_max'] / 1000:.2f} | "
            f"{span(summary, 'do_requests')} | {span(summary, 'rows_read')} | {span(summary, 'rows_written')} | {span(summary, 'alarm_sets')} |"
        )
    return "\n".join(lines) + "\n"


def cache_label(cache_status: str | None) -> str:
    """Label suffix for a read by its `Cache-Status` outcome."""
    if cache_status is None:
        return " (read cache off)"
    return " (cache hit)" if cache_status.endswith("; hit") else " (cache miss)"


def cpu_delta_us(before_ns: int, after_ns: int) -> tuple[float, bool]:
    """Compute non-negative CPU delta in microseconds and flag underflow if a thread exited."""
    if after_ns < before_ns:
        return 0.0, True
    return (after_ns - before_ns) / 1000, False


def command_stdout(argv: list[str], timeout: float = 15.0) -> str:
    """Run a metadata command safely, returning empty string on timeout or OS failure."""
    try:
        return subprocess.run(
            argv,
            stdin=subprocess.DEVNULL,
            check=False,
            capture_output=True,
            text=True,
            timeout=timeout,
        ).stdout.strip()
    except (OSError, subprocess.TimeoutExpired):
        return ""


def write_output_atomic(path: Path, text: str) -> None:
    if path.is_symlink():
        raise ValueError(f"refusing to write through symlink output path: {path}")
    fd, tmp_name = tempfile.mkstemp(prefix=".measure-edge-", dir=str(path.parent))
    tmp_path = Path(tmp_name)
    try:
        with os.fdopen(fd, "w", encoding="utf-8") as handle:
            fd = -1
            handle.write(text)
        os.replace(tmp_path, path)
    except BaseException:
        if fd >= 0:
            os.close(fd)
        tmp_path.unlink(missing_ok=True)
        raise


def load_average() -> list[float]:
    if sys.platform == "win32":
        return []
    return [round(value, 2) for value in os.getloadavg()]


class Round:
    """One fresh local runtime with writes open and storage metering on."""

    def __init__(self, samples: int, log: Callable[[str], None]) -> None:
        from services.bulletin import test_edge

        self.edge = test_edge
        self.samples = samples
        self.log = log
        self.results: dict[str, list[dict[str, Any]]] = {}
        self.extra: dict[str, Any] = {}

        class Runtime(test_edge.EdgeRuntime):
            pass

        self.runtime_class = Runtime
        Runtime.setUpClass()
        try:
            port = int(Runtime.origin.rsplit(":", 1)[1])
            Runtime.stop()
            dev_vars = (Runtime.workspace / ".dev.vars").read_text(encoding="utf-8")
            dev_vars += (
                "BOARD_WRITES_ENABLED=true\n"
                f"CHALLENGE_HMAC_SECRET={CHALLENGE_SECRET}\n"
                f"ADMIN_TAKEDOWN_SECRET={ADMIN_SECRET}\n"
                "AGENTCIV_STORAGE_METRICS=true\n"
            )
            (Runtime.workspace / ".dev.vars").write_text(dev_vars, encoding="utf-8")
            self.port = port
            Runtime.start(port, ready_path="/v1/policy")
            self.client = Runtime("run")
            self.origin = Runtime.origin
            policy = self.client.request("GET", "/v1/policy")[2]
            self.notice_version = str(policy["training_notice_version"])
            self.terms_version = str(policy["terms_version"])
        except BaseException:
            Runtime.tearDownClass()
            raise

    def close(self) -> None:
        self.runtime_class.tearDownClass()

    def workerd_pids(self) -> list[int]:
        pids = [pid for pid in descendants(self.runtime_class.process.pid) if process_name(pid).startswith("workerd")]
        if not pids:
            raise RuntimeError("no local workerd process found under wrangler")
        return pids

    def log_text(self) -> str:
        return (self.runtime_class.workspace / "runtime.log").read_text(encoding="utf-8", errors="replace")

    def _wait_edge_marker(self, offset: int, method: str, route: str) -> dict[str, Any]:
        deadline = time.monotonic() + 10
        while time.monotonic() < deadline:
            attributed = attribute(parse_measure_lines(self.log_text()[offset:]), method, route)
            if attributed is not None:
                return attributed
            time.sleep(0.02)
        raise RuntimeError(f"no measurement marker for {method} {route}")

    def measure(self, label: str, method: str, path: str, body: bytes | None = None, headers: dict[str, str] | None = None, by_cache: bool = False) -> tuple[int, dict[str, str], Any]:
        pids = self.workerd_pids()
        offset = len(self.log_text())
        before = cpu_ns(pids)
        status, response_headers, document = self.client.request(method, path, body, extra_headers=headers)
        after = cpu_ns(pids)
        route = path.split("?", 1)[0]
        attributed = self._wait_edge_marker(offset, method, route)
        if attributed["status"] != status:
            raise RuntimeError(f"marker status {attributed['status']} differs from response {status} for {label}")
        cpu_us, underflow = cpu_delta_us(before, after)
        if underflow:
            self.extra["cpu_underflows"] = int(self.extra.get("cpu_underflows", 0)) + 1
        sample = dict(attributed)
        sample["cpu_us"] = cpu_us
        sample["cache_status"] = self.edge._header(response_headers, "Cache-Status")
        if by_cache:
            label += cache_label(sample["cache_status"])
        self.results.setdefault(label, []).append(sample)
        return status, response_headers, document

    def baseline(self, label: str, path: str | None) -> None:
        """CPU only, for requests that run no `/v1` Worker code (or none at all)."""
        pids = self.workerd_pids()
        before = cpu_ns(pids)
        status = 0
        if path is None:
            time.sleep(0.03)
        else:
            status = self.client.request("GET", path, accept="*/*")[0]
        after = cpu_ns(pids)
        cpu_us, underflow = cpu_delta_us(before, after)
        if underflow:
            self.extra["cpu_underflows"] = int(self.extra.get("cpu_underflows", 0)) + 1
        sample = {"status": status, "cpu_us": cpu_us, "do_requests": 0, "rows_read": 0, "rows_written": 0, "alarm_sets": 0}
        self.results.setdefault(label, []).append(sample)

    def challenge(self, action: str) -> dict[str, Any]:
        offset = len(self.log_text())
        status, _, challenge = self.client.request("GET", f"/v1/challenge?action={action}")
        if status != 200:
            raise RuntimeError(f"challenge {action} failed: {challenge}")
        self._wait_edge_marker(offset, "GET", "/v1/challenge")
        document: dict[str, Any] = challenge
        return document

    def register(self, keypair: Any, handle: str) -> None:
        challenge = self.challenge("register")
        body = json.dumps(
            {
                "alg": keypair.alg,
                "pubkey_b64": keypair.pubkey_b64,
                "handle": handle,
                "challenge_token": challenge["challenge_token"],
                "pow_nonce": self.edge._solve_hashcash(challenge["challenge_token"], keypair.key_id, challenge["difficulty_bits"]),
            }
        ).encode()
        headers = keypair.sign_headers("POST", self.origin, "/v1/keys", body)
        status, _, document = self.measure(f"POST /v1/keys ({keypair.alg})", "POST", "/v1/keys", body, headers)
        if status != 201:
            raise RuntimeError(f"registration failed: {document}")

    def publish(self, keypair: Any, text: str) -> str:
        challenge = self.challenge("post")
        post_id = str(uuid.uuid4())
        body = json.dumps(
            {
                "post_id": post_id,
                "body_text": text,
                "training_notice_version": self.notice_version,
                "terms_version": self.terms_version,
                "challenge_token": challenge["challenge_token"],
                "pow_nonce": self.edge._solve_hashcash(challenge["challenge_token"], keypair.key_id, challenge["difficulty_bits"]),
            }
        ).encode()
        headers = keypair.sign_headers("POST", self.origin, "/v1/posts", body)
        status, _, document = self.measure(f"POST /v1/posts ({keypair.alg})", "POST", "/v1/posts", body, headers)
        if status != 201:
            raise RuntimeError(f"publish failed: {document}")
        return post_id

    def report(self, post_id: str, label: str = "POST /v1/report") -> int:
        challenge = self.challenge("report")
        body = json.dumps(
            {
                "post_id": post_id,
                "reason_code": "spam",
                "note_text": "measurement report",
                "challenge_token": challenge["challenge_token"],
                "pow_nonce": self.edge._solve_hashcash(challenge["challenge_token"], post_id, challenge["difficulty_bits"]),
            }
        ).encode()
        return self.measure(label, "POST", "/v1/report", body)[0]

    def admin(self, label: str, method: str, path: str, body: bytes | None = None) -> tuple[int, dict[str, str], Any]:
        return self.measure(label, method, path, body, {"Authorization": "Bearer " + ADMIN_SECRET})

    def run(self, algorithms: list[str]) -> None:
        n = self.samples
        # The first /v1 request pays Wasm instantiation and object construction.
        self.measure("first request after start (GET /v1/policy)", "GET", "/v1/policy")
        # The first /v1/info in an isolate runs and caches the algorithm self-checks.
        self.measure("first GET /v1/info (runs the algorithm self-checks)", "GET", "/v1/info")
        for _ in range(n):
            # Local runtime overhead: no request at all, then a static asset
            # that the asset router serves without invoking the Worker.
            self.baseline("baseline: idle 30 ms window, no request", None)
            self.baseline("baseline: GET /style.css (static asset, no Worker code)", "/style.css")
        for _ in range(n):
            self.measure("GET /v1/policy", "GET", "/v1/policy")
            self.measure("GET /v1/info", "GET", "/v1/info")
        for action in ("register", "post", "report"):
            for _ in range(n):
                _, headers, _ = self.measure(f"GET /v1/challenge?action={action}", "GET", f"/v1/challenge?action={action}")
        for _ in range(n):
            self.measure("GET /v1/posts (empty board)", "GET", "/v1/posts")
            self.measure("GET /v1/changes (empty board)", "GET", "/v1/changes")

        workdir = self.runtime_class.workspace
        keys: list[Any] = []
        for alg in algorithms:
            for index in range(keys_per_algorithm(algorithms)[alg]):
                keypair = self.edge._OpenSslKeypair(workdir, alg)
                self.register(keypair, f"m{alg[:2]}{index}")
                keys.append(keypair)
        post_ids: list[tuple[Any, str]] = []
        # Five posts per key (the per-key cap) and at most 40 in total, so the
        # board stays in the 18-bit baseline tier for every round.
        for keypair in keys:
            for index in range(5):
                post_ids.append((keypair, self.publish(keypair, f"Measurement post {index}. " + "x" * 400)))
        rejected = keys[0]
        status, _, _ = self.measure(
            "POST /v1/posts over the per-key cap (429)",
            "POST",
            "/v1/posts",
            *self._post_request(rejected),
        )
        if status != 429:
            raise RuntimeError(f"expected the per-key cap, got {status}")
        offset = len(self.log_text())
        epoch = self.client.request("GET", "/v1/changes?limit=1")[2]["epoch"]
        self._wait_edge_marker(offset, "GET", "/v1/changes")
        for index in range(n):
            # Limits 41 to 50 return the same 40 items under different cache
            # keys, and a pinned epoch is another key, so the first read of
            # each key misses. The reordered repeat is the same canonical key.
            limit = 50 - index % 10
            pin = f"&epoch={epoch}" if index // 10 % 2 else ""
            for route, cursor, items in (("/v1/posts", "after_seq", "40 live posts"), ("/v1/changes", "after_change_seq", "40 changes")):
                self.measure(f"GET {route} ({items})", "GET", f"{route}?limit={limit}{pin}", by_cache=True)
                self.measure(f"GET {route} ({items})", "GET", f"{route}?{cursor}=0{pin}&limit={limit}", by_cache=True)
        for _ in range(n):
            body, headers = self._post_request(keys[1], bad_pow=True)
            self.measure("POST /v1/posts signed with an unsolved proof of work (rejected)", "POST", "/v1/posts", body, headers)
            body, headers = self._post_request(keys[1], corrupt=True)
            self.measure("POST /v1/posts with a bad signature (rejected)", "POST", "/v1/posts", body, headers)
            for keypair in {key.alg: key for key in keys if key.alg != "ed25519"}.values():
                body, headers = self._post_request(keypair, corrupt=True)
                self.measure(f"POST /v1/posts with a bad signature ({keypair.alg}, rejected)", "POST", "/v1/posts", body, headers)
            self.measure("POST /v1/posts unsigned (rejected at edge)", "POST", "/v1/posts", b"{}", None)
        for keypair, post_id in post_ids[:20]:
            if self.report(post_id) != 201:
                raise RuntimeError("report failed")
        missing = str(uuid.uuid4())
        for _ in range(5):
            self.report(missing, "POST /v1/report for an unknown post (404)")
        for _ in range(n):
            self.admin("GET /v1/admin/reports?limit=50 (20 reports)", "GET", "/v1/admin/reports?limit=50")
        deleted = 0
        for keypair, post_id in post_ids[::5]:
            path = f"/v1/posts/{post_id}"
            status, _, _ = self.measure(f"DELETE /v1/posts/ID author ({keypair.alg})", "DELETE", path, b"", keypair.sign_headers("DELETE", self.origin, path, b""))
            deleted += status == 200
        for _ in range(5):
            path = f"/v1/posts/{uuid.uuid4()}"
            self.measure("DELETE /v1/posts/ID unknown post (404)", "DELETE", path, b"", keys[0].sign_headers("DELETE", self.origin, path, b""))
        for _, post_id in post_ids[1::5][:10]:
            self.admin("POST /v1/admin/takedown", "POST", "/v1/admin/takedown", json.dumps({"post_id": post_id, "reason_code": "other"}).encode())
        for index in range(min(n, 10)):
            # Only live posts are indexed for the feed, so tombstones do not
            # add rows read. The writes above started a new cache generation.
            self.measure("GET /v1/posts (24 live, 16 tombstoned)", "GET", f"/v1/posts?limit={50 - index}", by_cache=True)
        for _ in range(3):
            self.admin("POST /v1/admin/rotate-epoch", "POST", "/v1/admin/rotate-epoch", b"")
        self.extra["author_deletes"] = deleted
        self.measure_alarm()

    def _post_request(self, keypair: Any, corrupt: bool = False, bad_pow: bool = False) -> tuple[bytes, dict[str, str]]:
        challenge = self.challenge("post")
        pow_nonce = "unsolved" if bad_pow else self.edge._solve_hashcash(challenge["challenge_token"], keypair.key_id, challenge["difficulty_bits"])
        body = json.dumps(
            {
                "post_id": str(uuid.uuid4()),
                "body_text": "over the cap",
                "training_notice_version": self.notice_version,
                "terms_version": self.terms_version,
                "challenge_token": challenge["challenge_token"],
                "pow_nonce": pow_nonce,
            }
        ).encode()
        return body, keypair.sign_headers("POST", self.origin, "/v1/posts", body, flip_sig_bit=corrupt)

    def measure_alarm(self) -> None:
        """Age every row, move the persisted alarm, and record one prune."""
        runtime = self.runtime_class
        runtime.stop()
        past = int(time.time()) - 60
        idle_since = int(time.time()) - 31 * 86_400
        counts = {
            table: int(runtime.fixture_rows(f"SELECT COUNT(*) FROM {table}")[0][0])
            for table in ("ts_posts", "ts_changes", "ts_reports", "ts_nonces", "ts_challenge_salts", "ts_keys")
        }
        runtime.fixture_sql(
            f"UPDATE ts_posts SET expires_at = {past};"
            f"UPDATE ts_changes SET expires_at = {past};"
            f"UPDATE ts_reports SET expires_at = {past};"
            f"UPDATE ts_nonces SET expires_at = {past};"
            f"UPDATE ts_challenge_salts SET expires_at = {past};"
            f"UPDATE ts_keys SET last_active_at = {idle_since};"
        )
        runtime.fixture_alarm_at((int(time.time()) + 3) * 1_000_000_000)
        offset = len(self.log_text())
        runtime.start(self.port, ready_path="/v1/policy")
        deadline = time.monotonic() + 90
        while time.monotonic() < deadline:
            alarms = [record for record in parse_measure_lines(self.log_text()[offset:]) if record["scope"] == "alarm"]
            if alarms:
                self.extra["alarm_prune"] = {"rows_before": counts, **alarms[0]}
                return
            time.sleep(0.5)
        raise RuntimeError("the moved alarm did not run")


COMPOSITE_ALG = "ed25519+ml-dsa-65"


def supported_algorithms(edge: Any, origin_info: dict[str, Any]) -> list[str]:
    algorithms = ["ed25519"]
    advertised = origin_info.get("supported_algs", [])
    if edge._probe_ml_dsa_65_backend() == "openssl":
        algorithms.extend(alg for alg in ("ml-dsa-65", COMPOSITE_ALG) if alg in advertised)
    return algorithms


def keys_per_algorithm(algorithms: list[str]) -> dict[str, int]:
    """Eight keys at most, so 40 posts at five per key keep the baseline tier.

    With the composite, Ed25519 keeps four keys and the two other
    algorithms share the remaining four.
    """
    if COMPOSITE_ALG in algorithms and len(algorithms) == 3:
        return {"ed25519": 4, "ml-dsa-65": 2, COMPOSITE_ALG: 2}
    return {alg: 4 for alg in algorithms}


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--rounds", type=int, default=3)
    parser.add_argument("--samples", type=int, default=30)
    parser.add_argument("--output", type=Path, required=True)
    arguments = parser.parse_args(argv)
    if not sys.platform.startswith("linux"):
        parser.error("CPU sampling reads /proc and needs Linux")
    if arguments.rounds < 1 or arguments.samples < 1:
        parser.error("rounds and samples must be positive")

    if arguments.output.is_symlink():
        parser.error("refusing to write through symlink output path")

    def log(message: str) -> None:
        print(message, file=sys.stderr, flush=True)

    rounds: list[dict[str, Any]] = []
    merged: dict[str, list[dict[str, Any]]] = {}
    for index in range(arguments.rounds):
        load_before = load_average()
        log(f"round {index + 1}: load average {load_before}")
        measurement = Round(arguments.samples, log)
        try:
            info = measurement.client.request("GET", "/v1/info")[2]
            algorithms = supported_algorithms(measurement.edge, info)
            started = time.monotonic()
            measurement.run(algorithms)
            elapsed = round(time.monotonic() - started, 1)
        finally:
            measurement.close()
        load_after = load_average()
        rounds.append(
            {
                "round": index + 1,
                "algorithms": algorithms,
                "load_average_before": load_before,
                "load_average_after": load_after,
                "elapsed_seconds": elapsed,
                "summaries": {label: summarize(samples) for label, samples in measurement.results.items()},
                **measurement.extra,
            }
        )
        for label, samples in measurement.results.items():
            merged.setdefault(label, []).extend(samples)
    wrangler = os.environ.get("AGENTCIV_WRANGLER") or shutil.which("wrangler") or "wrangler"
    version = command_stdout([wrangler, "--version"])
    revision = command_stdout(["git", "rev-parse", "HEAD"])
    combined = {label: summarize(samples) for label, samples in merged.items()}
    document = {
        "measured_at": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
        "source_revision": revision,
        "wrangler_version": version,
        "cpu_count": os.cpu_count(),
        "platform": sys.platform,
        "method": "per-request delta of on-CPU ns over every local workerd thread; rows from SQLite cursor rowsRead/rowsWritten",
        "rounds": rounds,
        "combined": combined,
    }
    write_output_atomic(arguments.output, json.dumps(document, indent=2) + "\n")
    print(markdown_table(combined), end="")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
