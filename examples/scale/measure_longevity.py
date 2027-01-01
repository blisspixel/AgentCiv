"""Empirical longevity measurements for #587 (prefix cost) and #588 (cursor capacity).

Runs exclusively offline on loopback against a compiled local ``agentciv-host``
binary in an isolated temporary directory with synthetic fictional principals.
Zero network calls leaves the host, and zero participant data is used.
"""

from __future__ import annotations

import argparse
from collections.abc import Iterator
from contextlib import closing, contextmanager
import hashlib
import http.client
import json
import os
from pathlib import Path
import re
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


def _check_prefix(page: dict[str, Any], previous: str) -> str:
    """Check the advertised digest chain without reserializing event spans."""
    digest = page.get("prefix_sha256")
    if (
        page.get("prefix_validation") != "prefix-view/0.1-experimental"
        or page.get("validated_prefix_sha256") != previous
        or not isinstance(digest, str)
        or not re.fullmatch("[0-9a-f]{64}", digest)
        or digest == previous
    ):
        raise RuntimeError("invalid prefix chain on a nonempty page")
    return digest


def _advance_to_tail(origin: str, token: str, prefix_mode: bool, depth: int) -> tuple[str, int, str]:
    previous = hashlib.sha256(b"agentciv-prefix/0.1\0").hexdigest()
    seen = 0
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
        if status != 200 or not doc.get("events"):
            raise RuntimeError("unexpected history page")
        end = seen + len(doc["events"])
        if end > depth or [event["sequence"] for event in doc["events"]] != list(range(seen + 1, end + 1)):
            raise RuntimeError("unexpected history sequence")
        seen = end
        if prefix_mode:
            previous = _check_prefix(doc, previous)
        pages += 1
        after = str(doc["next_cursor"])
        if doc.get("has_more") is not (seen < depth):
            raise RuntimeError("unexpected history boundary")
        if seen == depth:
            return after, pages, previous


def _prefix_limits(descriptor: dict[str, Any]) -> dict[str, int | None]:
    """Preserve the difference between an unknown limit and no separate limit."""
    limits = descriptor["limits"]
    if not isinstance(limits, dict):
        raise ValueError("expected discovery limits")
    result: dict[str, int | None] = {}
    for unit in ("events", "bytes"):
        key = f"max_prefix_{unit}"
        if key not in limits:
            continue
        value = limits[key]
        if value is not None and (type(value) is not int or not 1 <= value <= 2**53 - 1):
            raise ValueError(f"invalid {key}")
        result[f"prefix_limit_{unit}"] = value
    return result


def measure_prefix_scaling(
    binary: Path,
    sizes: tuple[int, ...] = DEFAULT_PREFIX_SIZES,
    samples: int = 3,
    tail_batch: int = TAIL_BATCH,
) -> dict[str, Any]:
    """Measure base vs prefix-validated tail reads across and past 4,096 events (#587)."""
    if samples < 1 or not 1 <= tail_batch <= 100 or any(n <= tail_batch for n in sizes):
        raise ValueError("need positive samples, a 1 to 100 event tail and a nonempty history")
    rows: list[dict[str, Any]] = []
    observed: dict[str, int | None] | None = None
    cliff_reproduced = False
    past_4096_sizes = [n for n in sizes if n > DEFAULT_PREFIX_CAP]
    past_4096_succeeded = bool(past_4096_sizes)

    for n in sizes:
        base_ms_samples: list[float] = []
        prefix_ms_samples: list[float] = []
        outcome: tuple[int, str | None] | None = None
        tail_digest: str | None = None
        initial = n - tail_batch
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
                status, descriptor = _http_json(origin, "/.well-known/agentciv", reader_tok)
                if status != 200:
                    raise RuntimeError("discovery failed")
                advertised = _prefix_limits(descriptor)
                if observed is not None and observed != advertised:
                    raise RuntimeError("inconsistent prefix limits between runs")
                observed = advertised
                base_cursor, _, _ = _advance_to_tail(origin, reader_tok, False, initial)
                pref_cursor, pages, previous = _advance_to_tail(origin, reader_tok, True, initial)

                seed_visible_events(db, "agent:reader", initial + 1, n)

                base_path = f"/events?after={urllib.parse.quote(base_cursor, safe='')}"
                pref_path = f"/events?after={urllib.parse.quote(pref_cursor, safe='')}&prefix=validate"

                for _ in range(samples):
                    t0 = time.perf_counter()
                    b_status, b_doc = _http_json(origin, base_path, reader_tok)
                    base_ms_samples.append((time.perf_counter() - t0) * 1000.0)
                    if (
                        b_status != 200
                        or b_doc.get("has_more") is not False
                        or [event["sequence"] for event in b_doc["events"]] != list(range(initial + 1, n + 1))
                    ):
                        raise RuntimeError("unexpected base page")

                    t1 = time.perf_counter()
                    p_status, p_doc = _http_json(origin, pref_path, reader_tok)
                    prefix_ms_samples.append((time.perf_counter() - t1) * 1000.0)
                    # Retain the historical 410 comparison, but never mix refusals
                    # and successful reads in a median or mask an earlier failure.
                    current = (p_status, p_doc.get("code"))
                    if outcome is not None and current != outcome:
                        raise RuntimeError("inconsistent prefix tail outcomes")
                    outcome = current
                    if current == (410, "prefix_unavailable"):
                        cliff_reproduced = True
                        if n > DEFAULT_PREFIX_CAP:
                            past_4096_succeeded = False
                        continue
                    if current != (200, None):
                        raise RuntimeError("unexpected prefix tail outcome")
                    if p_doc.get("has_more") is not False or p_doc.get("events") != b_doc["events"]:
                        raise RuntimeError("validated page differs from base")
                    digest = _check_prefix(p_doc, previous)
                    if tail_digest is not None and digest != tail_digest:
                        raise RuntimeError("inconsistent prefix tail digest")
                    tail_digest = digest

        assert outcome is not None
        base_med = round(statistics.median(base_ms_samples), 3)
        pref_med = round(statistics.median(prefix_ms_samples), 3)
        ratio = round(pref_med / max(base_med, 0.001), 2)
        rows.append(
            {
                "visible_events": n,
                "tail_batch": tail_batch,
                "pages_before_tail": pages,
                "base_tail_median_ms": base_med,
                "prefix_tail_median_ms": pref_med,
                "prefix_to_base_ratio": ratio,
                "prefix_tail_status": outcome[0],
                "prefix_tail_code": outcome[1],
            }
        )

    return {
        "issue": 587,
        **(observed or {}),
        "prior_cliff_events": DEFAULT_PREFIX_CAP,
        "cliff_reproduced_at_4100": cliff_reproduced,
        "past_4096_succeeded": past_4096_succeeded,
        "rows": rows,
    }


def _problem_outcome(origin: str, path: str, token: str) -> dict[str, Any]:
    status, doc = _http_json(origin, path, token)
    return {"status": status, "code": doc.get("code")}


def measure_cursor_longevity(
    binary: Path,
    window: int = 24,
    boundaries: int = 120,
    polls_per_day: int = DEFAULT_POLLS_PER_DAY,
) -> dict[str, Any]:
    """Exercise multi-feed polling past the active window without ``429 cursor_capacity`` (#588)."""
    if window < 4:
        raise ValueError("window must be at least 4 to cover all cursor consumers")
    if boundaries < window:
        raise ValueError("boundaries must be at least window to exercise retirement")

    with tempfile.TemporaryDirectory(prefix="longevity-c-") as tmp:
        root = Path(tmp)
        db = root / "world.sqlite"
        conf = root / "config.json"
        reader_tok = secrets.token_hex(16)
        writer_tok = secrets.token_hex(16)
        _write_host_config(conf, db, reader_tok, writer_tok, max_cursors_per_principal=window)

        with running_host(binary, conf):
            pass
        seed_visible_events(db, "agent:reader", 1, 96)

        with running_host(binary, conf) as origin:
            st_e, ev_page = _http_json(origin, "/events", reader_tok)
            assert st_e == 200
            ev_cursor = str(ev_page["next_cursor"])
            first_ev_cursor = ev_cursor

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

            st_p, pref_page = _http_json(origin, "/events?prefix=validate", reader_tok)
            assert st_p == 200
            pref_cursor = str(pref_page["next_cursor"])
            first_pref_cursor = pref_cursor

            st_c, ch_page = _http_json(origin, "/changes", reader_tok)
            assert st_c == 200
            ch_cursor = str(ch_page["next_cursor"])
            first_ch_cursor = ch_cursor

            st_b, _ = _http_json(origin, "/events?browse=newest", reader_tok)
            assert st_b == 200
            st_s, _ = _http_json(
                origin,
                "/events/search",
                reader_tok,
                {"text": "needle", "room": "Garden"},
            )
            assert st_s == 200

            boundaries_crossed = 4
            capacity_refusals = 0
            seq = 96
            for step in range(1, boundaries + 1):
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
                    capacity_refusals += 1
                else:
                    assert st_n == 200
                    next_ev = str(doc_n["next_cursor"])
                    if next_ev != ev_cursor:
                        boundaries_crossed += 1
                    ev_cursor = next_ev

                st_pr, doc_pr = _http_json(
                    origin,
                    f"/events?after={urllib.parse.quote(pref_cursor, safe='')}&prefix=validate",
                    reader_tok,
                )
                if st_pr == 429:
                    capacity_refusals += 1
                else:
                    assert st_pr == 200
                    next_pr = str(doc_pr["next_cursor"])
                    if next_pr != pref_cursor:
                        boundaries_crossed += 1
                    pref_cursor = next_pr

                st_ch, doc_ch = _http_json(
                    origin, f"/changes?after={urllib.parse.quote(ch_cursor, safe='')}", reader_tok
                )
                if st_ch == 429:
                    capacity_refusals += 1
                else:
                    assert st_ch == 200
                    next_ch = str(doc_ch["next_cursor"])
                    if next_ch != ch_cursor:
                        boundaries_crossed += 1
                    ch_cursor = next_ch

                if step % 16 == 0:
                    st_hi, _ = _http_json(origin, "/events?browse=newest", reader_tok)
                    if st_hi == 429:
                        capacity_refusals += 1
                    else:
                        assert st_hi == 200
                    st_se, _ = _http_json(
                        origin,
                        "/events/search",
                        reader_tok,
                        {"text": "needle", "room": "Garden"},
                    )
                    if st_se == 429:
                        capacity_refusals += 1
                    else:
                        assert st_se == 200

            retired_checks = {
                "events_owner": _problem_outcome(
                    origin, f"/events?after={urllib.parse.quote(first_ev_cursor, safe='')}", reader_tok
                ),
                "events_foreign": _problem_outcome(
                    origin, f"/events?after={urllib.parse.quote(first_ev_cursor, safe='')}", writer_tok
                ),
                "events_cross_feed": _problem_outcome(
                    origin, f"/changes?after={urllib.parse.quote(first_ev_cursor, safe='')}", reader_tok
                ),
                "prefix_owner": _problem_outcome(
                    origin,
                    f"/events?after={urllib.parse.quote(first_pref_cursor, safe='')}&prefix=validate",
                    reader_tok,
                ),
                "changes_owner": _problem_outcome(
                    origin, f"/changes?after={urllib.parse.quote(first_ch_cursor, safe='')}", reader_tok
                ),
            }
            latest_ev_status, latest_ev_doc = _http_json(
                origin, f"/events?after={urllib.parse.quote(ev_cursor, safe='')}", reader_tok
            )
            assert latest_ev_status == 200 and str(latest_ev_doc["next_cursor"]) == ev_cursor
            latest_pr_status, latest_pr_doc = _http_json(
                origin,
                f"/events?after={urllib.parse.quote(pref_cursor, safe='')}&prefix=validate",
                reader_tok,
            )
            assert latest_pr_status == 200 and str(latest_pr_doc["next_cursor"]) == pref_cursor

        with closing(sqlite3.connect(db)) as conn:
            grouped = {
                str(row[0]): int(row[1])
                for row in conn.execute(
                    "SELECT principal, COUNT(*) FROM cursors GROUP BY principal"
                ).fetchall()
            }
            retirable_rows = int(
                conn.execute(
                    "SELECT COUNT(*) FROM cursors WHERE principal = ? AND used IS NOT NULL",
                    ("agent:reader",),
                ).fetchone()[0]
            )

    prior_days_at_4096 = round(4096 / (polls_per_day * 2), 1)
    prior_days_at_16384 = round(16384 / (polls_per_day * 2), 1)
    return {
        "issue": 588,
        "configured_window": window,
        "boundaries_crossed": boundaries_crossed,
        "window_turnover_multiple": round(boundaries_crossed / window, 2),
        "rows_after_three_unchanged_polls": rows_after_reuse,
        "capacity_refusals": capacity_refusals,
        "final_cursor_rows_by_principal": grouped,
        "retirable_rows": retirable_rows,
        "retired_token_checks": retired_checks,
        "latest_events_poll_status": latest_ev_status,
        "latest_prefix_poll_status": latest_pr_status,
        "prior_projected_days_at_4096_for_2feed_15min_poller": prior_days_at_4096,
        "prior_projected_days_at_16384_for_2feed_15min_poller": prior_days_at_16384,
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
    parser.add_argument(
        "--window",
        "--quota",
        dest="window",
        type=int,
        default=24,
        help="Retirable cursor window size per principal for cursor longevity check.",
    )
    parser.add_argument(
        "--boundaries",
        type=int,
        default=None,
        help="Number of new visible messages to step across (3 feeds per message).",
    )
    args = parser.parse_args(argv)

    binary = find_host_binary(args.binary)
    payload: dict[str, Any] = {"binary": str(binary), "mode": args.mode}

    if args.mode == "full":
        steps = args.boundaries if args.boundaries is not None else 200
        payload["prefix_scaling"] = measure_prefix_scaling(binary, DEFAULT_PREFIX_SIZES, samples=3)
        payload["cursor_longevity"] = measure_cursor_longevity(
            binary, window=args.window, boundaries=steps
        )
    elif args.mode == "quick":
        steps = args.boundaries if args.boundaries is not None else 48
        payload["prefix_scaling"] = measure_prefix_scaling(binary, (250, 500, 4200), samples=1)
        payload["cursor_longevity"] = measure_cursor_longevity(
            binary, window=args.window, boundaries=steps
        )
    elif args.mode == "prefix":
        payload["prefix_scaling"] = measure_prefix_scaling(binary, DEFAULT_PREFIX_SIZES, samples=3)
    else:
        steps = args.boundaries if args.boundaries is not None else 200
        payload["cursor_longevity"] = measure_cursor_longevity(
            binary, window=args.window, boundaries=steps
        )

    print(json.dumps(payload, indent=2, sort_keys=True))
    return 0


if __name__ == "__main__":  # pragma: no cover
    sys.exit(main())
