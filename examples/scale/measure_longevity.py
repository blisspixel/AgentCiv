"""Empirical longevity measurements for #587 (prefix cost) and #588 (cursor capacity).

Runs exclusively offline on loopback against a compiled local ``agentciv-host``
binary in an isolated temporary directory with synthetic fictional principals.
Zero network calls leaves the host, and zero participant data is used.
"""

from __future__ import annotations

import argparse
from collections.abc import Iterator
from contextlib import closing, contextmanager
import http.client
import json
import os
from pathlib import Path
import secrets
import shutil
import sqlite3
import statistics
import subprocess
import sys
import tempfile
import time
from typing import Any
import urllib.parse

TAIL_BATCH = 50
DEFAULT_PREFIX_CAP = 4096
DEFAULT_PREFIX_SIZES = (500, 1000, 2000, 4000, 4100, 5000, 10000)
DEFAULT_POLLS_PER_DAY = 96  # One poll every 15 minutes across a day


def find_host_binary(explicit: Path | None = None) -> Path:
    """Locate the local ``agentciv-host`` executable from explicit arg or build dirs."""
    if explicit is not None:
        resolved = explicit.resolve()
        if not resolved.is_file():
            raise FileNotFoundError(f"agentciv-host binary not found: {resolved}")
        return resolved

    repo_root = Path(__file__).resolve().parents[2]
    env_target = os.environ.get("CARGO_TARGET_DIR")
    roots = [Path(env_target)] if env_target else []
    roots.append(repo_root / "target")

    exe = "agentciv-host.exe" if os.name == "nt" else "agentciv-host"
    for root in roots:
        for profile in ("release", "debug"):
            candidate = root / profile / exe
            if candidate.is_file():
                return candidate

    if shutil.which("cargo") is not None:
        build = subprocess.run(
            ["cargo", "build", "--locked", "--message-format=json", "-p", "agentciv-host", "--bin", "agentciv-host"],
            cwd=repo_root,
            capture_output=True,
            text=True,
            check=False,
        )
        if build.returncode == 0:
            for line in build.stdout.splitlines():
                try:
                    artifact = json.loads(line)
                except json.JSONDecodeError:
                    continue
                if not isinstance(artifact, dict) or artifact.get("reason") != "compiler-artifact":
                    continue
                target = artifact.get("target")
                executable = artifact.get("executable")
                if (
                    isinstance(target, dict)
                    and target.get("name") == "agentciv-host"
                    and target.get("kind") == ["bin"]
                    and isinstance(executable, str)
                    and Path(executable).is_file()
                ):
                    return Path(executable)

    raise FileNotFoundError(
        "agentciv-host binary not found; build it with `cargo build --locked --bin agentciv-host`"
    )


@contextmanager
def running_host(binary: Path, config_path: Path) -> Iterator[str]:
    """Start ``agentciv-host`` on loopback and yield its ``host:port`` authority."""
    process = subprocess.Popen(
        [str(binary), "--config", str(config_path)],
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        text=True,
    )
    try:
        assert process.stdout is not None
        line = process.stdout.readline()
        if not line.startswith("discovery http://127.0.0.1:"):
            stderr_out = process.stderr.read() if process.stderr else ""
            raise RuntimeError(f"host failed to start ({line!r}): {stderr_out}")
        yield urllib.parse.urlsplit(line.split()[1]).netloc
    finally:
        if process.poll() is None:
            process.terminate()
        try:
            process.wait(timeout=15)
        except subprocess.TimeoutExpired:
            process.kill()
            process.wait(timeout=5)
        if process.stdout:
            process.stdout.close()
        if process.stderr:
            process.stderr.close()


def _http_json(
    origin: str,
    path: str,
    token: str,
    body: dict[str, Any] | None = None,
) -> tuple[int, dict[str, Any]]:
    headers = {"Authorization": f"Bearer {token}", "Content-Type": "application/json"}
    with closing(http.client.HTTPConnection(origin, timeout=60)) as conn:
        payload = None if body is None else json.dumps(body)
        conn.request("GET" if body is None else "POST", path, payload, headers)
        resp = conn.getresponse()
        raw = resp.read().decode("utf-8", errors="replace")
        parsed: dict[str, Any] = json.loads(raw) if raw.strip() else {}
        return resp.status, parsed


def _build_message(seq: int, reader: str, sender: str = "agent:writer") -> dict[str, Any]:
    return {
        "protocol_version": "0.1-draft",
        "type": "message",
        "world": "civ:longevity-bench",
        "id": f"message:item-{seq}",
        "from": sender,
        "to": [reader],
        "body": {"topic": "Garden", "text": f"synthetic needle message {seq}"},
    }


def seed_visible_events(db: Path, reader: str, start_seq: int, end_seq: int) -> None:
    """Populate synthetic visible events directly into an initialized SQLite DB."""
    with closing(sqlite3.connect(db)) as conn, conn:
        for seq in range(start_seq, end_seq + 1):
            msg = _build_message(seq, reader)
            ev = {
                "protocol_version": "0.1-draft",
                "type": "event",
                "kind": "message.recorded",
                "id": f"event:{seq:032x}",
                "actor": "agent:writer",
                "world": "civ:longevity-bench",
                "sequence": seq,
                "timestamp": "2026-01-01T00:00:00Z",
                "body": {"message": msg},
            }
            conn.execute(
                "INSERT INTO events(sequence,id,actor,event_json,message_json) VALUES(?,?,?,?,?)",
                (seq, ev["id"], ev["actor"], json.dumps(ev), json.dumps(msg)),
            )


def _write_host_config(
    path: Path,
    db: Path,
    reader_token: str,
    writer_token: str,
    max_cursors_per_principal: int = 4096,
    enable_search: bool = True,
) -> None:
    cfg = {
        "world_id": "civ:longevity-bench",
        "title": "Longevity Benchmark Room",
        "listen": "127.0.0.1:0",
        "database_path": str(db),
        "visibility": "addressed",
        "retention_seconds": 86400,
        "max_payload_bytes": 16384,
        "credentials": [
            {"principal": "agent:writer", "token": writer_token, "read": True, "write": True},
            {"principal": "agent:reader", "token": reader_token, "read": True, "write": False},
        ],
        "resources": {
            "max_cursor_principals": 128,
            "max_cursors_per_principal": max_cursors_per_principal,
            "search": enable_search,
        },
    }
    path.write_bytes(json.dumps(cfg).encode("utf-8"))
    if os.name != "nt":
        path.chmod(0o600)


def _advance_to_tail(origin: str, token: str, prefix_mode: bool) -> tuple[str | None, int, dict[str, Any]]:
    after: str | None = None
    pages = 0
    while True:
        suffix = "&prefix=validate" if prefix_mode else ""
        if after is not None:
            path = f"/events?after={urllib.parse.quote(after, safe='')}{suffix}"
        elif prefix_mode:
            path = "/events?prefix=validate"
        else:
            path = "/events"
        status, doc = _http_json(origin, path, token)
        if status != 200:
            return None, pages, {"status": status, "error": doc}
        pages += 1
        after = str(doc["next_cursor"])
        if not doc.get("has_more"):
            return after, pages, {"status": 200, "events_on_last_page": len(doc.get("events", []))}


def measure_prefix_scaling(
    binary: Path,
    sizes: tuple[int, ...] = DEFAULT_PREFIX_SIZES,
    samples: int = 3,
    tail_batch: int = TAIL_BATCH,
) -> dict[str, Any]:
    """Measure base vs prefix-validated tail reads across and past 4,096 events (#587)."""
    rows: list[dict[str, Any]] = []
    cliff_reproduced = False
    past_4096_sizes = [n for n in sizes if n > DEFAULT_PREFIX_CAP]
    past_4096_succeeded = bool(past_4096_sizes)

    for n in sizes:
        base_ms_samples: list[float] = []
        prefix_ms_samples: list[float] = []
        last_status = 200
        last_code: str | None = None
        last_pages = 0

        initial = max(100, n - tail_batch)
        with tempfile.TemporaryDirectory(prefix=f"longevity-p-{n}-") as tmp:
            root = Path(tmp)
            db = root / "world.sqlite"
            conf = root / "config.json"
            reader_tok = secrets.token_hex(16)
            writer_tok = secrets.token_hex(16)
            _write_host_config(conf, db, reader_tok, writer_tok, max_cursors_per_principal=4096)

            with running_host(binary, conf):
                pass
            seed_visible_events(db, "agent:reader", 1, initial)

            with running_host(binary, conf) as origin:
                base_cursor, _, _ = _advance_to_tail(origin, reader_tok, prefix_mode=False)
                pref_cursor, pages, _ = _advance_to_tail(origin, reader_tok, prefix_mode=True)
                last_pages = pages
                assert base_cursor is not None and pref_cursor is not None

                seed_visible_events(db, "agent:reader", initial + 1, n)

                base_path = f"/events?after={urllib.parse.quote(base_cursor, safe='')}"
                pref_path = f"/events?after={urllib.parse.quote(pref_cursor, safe='')}&prefix=validate"

                for _ in range(samples):
                    t0 = time.perf_counter()
                    b_status, _ = _http_json(origin, base_path, reader_tok)
                    base_ms_samples.append((time.perf_counter() - t0) * 1000.0)
                    assert b_status == 200

                    t1 = time.perf_counter()
                    p_status, p_doc = _http_json(origin, pref_path, reader_tok)
                    prefix_ms_samples.append((time.perf_counter() - t1) * 1000.0)
                    last_status = p_status
                    last_code = str(p_doc["code"]) if "code" in p_doc else None
                    if p_status == 410 and last_code == "prefix_unavailable":
                        cliff_reproduced = True
                    if n > DEFAULT_PREFIX_CAP and p_status != 200:
                        past_4096_succeeded = False

        base_med = round(statistics.median(base_ms_samples), 3)
        pref_med = round(statistics.median(prefix_ms_samples), 3)
        ratio = round(pref_med / max(base_med, 0.001), 2)
        rows.append(
            {
                "visible_events": n,
                "tail_batch": tail_batch,
                "pages_before_tail": last_pages,
                "base_tail_median_ms": base_med,
                "prefix_tail_median_ms": pref_med,
                "prefix_to_base_ratio": ratio,
                "prefix_tail_status": last_status,
                "prefix_tail_code": last_code,
            }
        )

    return {
        "issue": 587,
        "prefix_limit_events": None,
        "prior_cliff_events": DEFAULT_PREFIX_CAP,
        "cliff_reproduced_at_4100": cliff_reproduced,
        "past_4096_succeeded": past_4096_succeeded,
        "rows": rows,
    }


def measure_cursor_exhaustion(
    binary: Path,
    quota: int = 24,
    polls_per_day: int = DEFAULT_POLLS_PER_DAY,
) -> dict[str, Any]:
    """Exercise cursor consumption across endpoints and reproduce ``429 cursor_capacity`` (#588)."""
    if quota < 4:
        raise ValueError("quota must be at least 4 to cover all cursor consumers")

    with tempfile.TemporaryDirectory(prefix="longevity-c-") as tmp:
        root = Path(tmp)
        db = root / "world.sqlite"
        conf = root / "config.json"
        reader_tok = secrets.token_hex(16)
        writer_tok = secrets.token_hex(16)
        _write_host_config(conf, db, reader_tok, writer_tok, max_cursors_per_principal=quota)

        with running_host(binary, conf):
            pass
        seed_visible_events(db, "agent:reader", 1, 96)

        with running_host(binary, conf) as origin:
            st_e, ev_page = _http_json(origin, "/events", reader_tok)
            assert st_e == 200
            ev_cursor = str(ev_page["next_cursor"])

            # Unchanged boundary reuse check: 3 repeated polls at the same head allocate 0 rows.
            for _ in range(3):
                st_poll, same_doc = _http_json(
                    origin, f"/events?after={urllib.parse.quote(ev_cursor, safe='')}", reader_tok
                )
                assert st_poll == 200 and str(same_doc["next_cursor"]) == ev_cursor

            with closing(sqlite3.connect(db)) as conn:
                rows_after_reuse = int(
                    conn.execute(
                        "SELECT COUNT(*) FROM cursors WHERE principal = ?", ("agent:reader",)
                    ).fetchone()[0]
                )

            # Consume remaining cursor slots across /changes, /events?browse=newest, /events/search, and new /events writes.
            st_c, ch_page = _http_json(origin, "/changes", reader_tok)
            assert st_c == 200
            ch_cursor = str(ch_page["next_cursor"])

            _http_json(origin, "/events?browse=newest", reader_tok)
            _http_json(
                origin,
                "/events/search",
                reader_tok,
                {"text": "needle", "room": "Garden"},
            )

            capacity_refusal: dict[str, Any] | None = None
            steps = 0
            seq = 96
            while steps < quota + 20:
                steps += 1
                seq += 1
                st_w, _ = _http_json(
                    origin,
                    "/submit",
                    writer_tok,
                    _build_message(seq, "agent:reader"),
                )
                assert st_w == 200

                st_n, doc_n = _http_json(
                    origin, f"/events?after={urllib.parse.quote(ev_cursor, safe='')}", reader_tok
                )
                if st_n == 429:
                    capacity_refusal = {"endpoint": "/events", "status": st_n, "code": doc_n.get("code")}
                    break
                assert st_n == 200
                ev_cursor = str(doc_n["next_cursor"])

                st_ch, doc_ch = _http_json(
                    origin, f"/changes?after={urllib.parse.quote(ch_cursor, safe='')}", reader_tok
                )
                if st_ch == 429:
                    capacity_refusal = {"endpoint": "/changes", "status": st_ch, "code": doc_ch.get("code")}
                    break
                assert st_ch == 200
                ch_cursor = str(doc_ch["next_cursor"])

        with closing(sqlite3.connect(db)) as conn:
            grouped = {
                str(row[0]): int(row[1])
                for row in conn.execute(
                    "SELECT principal, COUNT(*) FROM cursors GROUP BY principal"
                ).fetchall()
            }

    days_at_4096 = round(4096 / (polls_per_day * 2), 1)  # 2 new boundaries/poll (/events + /changes)
    days_at_16384 = round(16384 / (polls_per_day * 2), 1)
    return {
        "issue": 588,
        "configured_quota": quota,
        "rows_after_three_unchanged_polls": rows_after_reuse,
        "final_cursor_rows_by_principal": grouped,
        "capacity_refusal": capacity_refusal,
        "projected_days_at_4096_for_2feed_15min_poller": days_at_4096,
        "projected_days_at_16384_for_2feed_15min_poller": days_at_16384,
    }


def main(argv: list[str] | None = None) -> int:
    """CLI entrypoint running one or both empirical host longevity checks."""
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--mode",
        choices=("full", "quick", "prefix", "cursor"),
        default="quick",
        help="Which longevity benchmark subset to execute.",
    )
    parser.add_argument("--binary", type=Path, default=None, help="Path to agentciv-host executable.")
    parser.add_argument("--quota", type=int, default=24, help="Cursor quota cap for cursor check.")
    args = parser.parse_args(argv)

    binary = find_host_binary(args.binary)
    payload: dict[str, Any] = {"binary": str(binary), "mode": args.mode}

    if args.mode == "full":
        payload["prefix_scaling"] = measure_prefix_scaling(binary, DEFAULT_PREFIX_SIZES, samples=3)
        payload["cursor_exhaustion"] = measure_cursor_exhaustion(binary, quota=args.quota)
    elif args.mode == "quick":
        payload["prefix_scaling"] = measure_prefix_scaling(binary, (250, 500, 4200), samples=1)
        payload["cursor_exhaustion"] = measure_cursor_exhaustion(binary, quota=args.quota)
    elif args.mode == "prefix":
        payload["prefix_scaling"] = measure_prefix_scaling(binary, DEFAULT_PREFIX_SIZES, samples=3)
    else:
        payload["cursor_exhaustion"] = measure_cursor_exhaustion(binary, quota=args.quota)

    print(json.dumps(payload, indent=2, sort_keys=True))
    return 0


if __name__ == "__main__":  # pragma: no cover
    sys.exit(main())
