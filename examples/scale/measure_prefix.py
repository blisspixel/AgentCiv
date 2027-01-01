"""Reproducible prefix-validation cost measurements for #587.

Runs only on loopback or in process, in temporary directories, with fictional
principals and synthetic events. Available measurements:

* ``python``: drives the Python reference host store in process. For each history
  size it times a validated page of new events through the saved resumable state
  and compares it with a full recompute of the same prefix (the work every
  validated request did before the incremental state), and counts SQLite virtual
  machine steps for both.
* ``python-cost``: times transaction acquisition and the read separately before
  and after appending a hidden suffix to the same visible tail.
* ``rust``: drives the compiled ``agentciv-host`` binary over loopback, reusing the
  seeding and request helpers from ``measure_longevity.py``.

Every number printed is observed on the machine running the script.
"""

from __future__ import annotations

import argparse
import importlib.util
from contextlib import closing
import json
from pathlib import Path
import sqlite3
import statistics
import sys
import tempfile
import time
from typing import Any

REPOSITORY = Path(__file__).resolve().parents[2]
SCALE_DIR = Path(__file__).resolve().parent
for _path in (SCALE_DIR, REPOSITORY / "implementations" / "http-commons-python"):
    if str(_path) not in sys.path:
        sys.path.insert(0, str(_path))

import measure_longevity  # noqa: E402


def _load_host() -> Any:
    path = REPOSITORY / "implementations" / "http-commons-python" / "host.py"
    spec = importlib.util.spec_from_file_location("agentciv_python_host_for_prefix_measurement", path)
    if spec is None or spec.loader is None:
        raise RuntimeError("python host could not be loaded")
    module = importlib.util.module_from_spec(spec)
    sys.modules[spec.name] = module
    spec.loader.exec_module(module)
    return module


host: Any = _load_host()

READER = "agent:abc123"
HIDDEN = "agent:two"
DEFAULT_SIZES = (500, 1000, 4000, 5000, 10000)
QUICK_SIZES = (200, 1000, 4500)
RUST_SIZES = (1000, 5000, 20000, 100000)
TAIL = 20


def _store_config(directory: Path) -> Any:
    return host.HostConfig(
        world_id="civ:local",
        title="Prefix measurement",
        database_path=directory / "world.sqlite",
        listen=("127.0.0.1", 0),
        visibility="addressed",
        retention_seconds=3600,
        max_payload_bytes=16384,
        credentials=(
            host.Credential(READER, "reader-token-value", True, True),
            host.Credential(HIDDEN, "hidden-token-value", True, True),
        ),
    )


def seed_python_events(store: Any, visible: int) -> int:
    """Insert ``visible`` events for the reader interleaved with as many hidden ones.

    Returns the highest sequence. Rows go in through SQL so seeding stays fast.
    """
    visible_message = {
        "protocol_version": "0.1-draft", "type": "message", "id": "message:template",
        "world": "civ:local", "from": READER, "to": [READER], "body": {"text": "visible"},
    }
    hidden_message = dict(visible_message, **{"from": HIDDEN, "to": [HIDDEN]})
    total = visible * 2
    with closing(store._connect()) as conn, conn:
        conn.execute(
            """
            WITH RECURSIVE n(x) AS (SELECT 1 UNION ALL SELECT x + 1 FROM n WHERE x < ?)
            INSERT INTO events (sequence, event_id, actor, event_json, message_json, created_unix)
            SELECT x, 'event:' || printf('%032x', x),
                   CASE WHEN x % 2 = 0 THEN ? ELSE ? END,
                   json_object('protocol_version', '0.1-draft', 'type', 'event',
                               'id', 'event:' || printf('%032x', x), 'world', 'civ:local',
                               'sequence', x, 'timestamp', '2026-01-01T00:00:00Z',
                               'kind', 'message.recorded',
                               'actor', CASE WHEN x % 2 = 0 THEN ? ELSE ? END,
                               'body', json_object('message', CASE WHEN x % 2 = 0 THEN json(?) ELSE json(?) END)),
                   CASE WHEN x % 2 = 0 THEN ? ELSE ? END, 1000
            FROM n
            """,
            (
                total, HIDDEN, READER, HIDDEN, READER,
                json.dumps(hidden_message), json.dumps(visible_message),
                json.dumps(hidden_message), json.dumps(visible_message),
            ),
        )
    return total


def _count_steps(conn: sqlite3.Connection, work: Any) -> tuple[Any, int]:
    steps = 0

    def tick() -> int:
        nonlocal steps
        steps += 1
        return 0

    conn.set_progress_handler(tick, 100)
    try:
        result = work()
    finally:
        conn.set_progress_handler(None, 0)
    return result, steps


def _walk_to_tail(store: Any, *, prefix: bool = True) -> tuple[str, int, int]:
    """Read every page to head. Returns (cursor, events, pages)."""
    cursor: str | None = None
    events = 0
    pages = 0
    while True:
        page = store.read_page(READER, cursor, True, prefix)
        pages += 1
        events += len(page["events"]) if isinstance(page["events"], list) else 0
        cursor = str(page["next_cursor"])
        if not page["has_more"]:
            return cursor, events, pages


def measure_python_size(visible: int, samples: int = 3, tail: int = TAIL) -> dict[str, Any]:
    """Measure one history size on the Python host."""
    with tempfile.TemporaryDirectory(prefix=f"prefix-py-{visible}-") as tmp:
        store = host.Store(_store_config(Path(tmp)))
        total = seed_python_events(store, visible)
        base_cursor, _, _ = _walk_to_tail(store, prefix=False)
        started = time.perf_counter()
        cursor, seen, pages = _walk_to_tail(store, prefix=True)
        walk_seconds = time.perf_counter() - started
        for index in range(tail):
            store.submit(READER, json.dumps(_tail_message(f"message:tail-{index}", READER)).encode())
            store.submit(HIDDEN, json.dumps(_tail_message(f"message:hidden-tail-{index}", HIDDEN)).encode())
        boundary = total + tail * 2

        base_ms: list[float] = []
        steps_base = 0
        for _ in range(samples):
            with closing(store._connect()) as conn:
                conn.execute("BEGIN IMMEDIATE")
                began = time.perf_counter()
                _, steps_base = _count_steps(
                    conn, lambda: store._read_page(conn, READER, base_cursor, False)
                )
                base_ms.append((time.perf_counter() - began) * 1000.0)
                conn.execute("ROLLBACK")

        incremental_ms: list[float] = []
        steps_incremental = 0
        returned = 0
        status = "ok"
        for _ in range(samples):
            with closing(store._connect()) as conn:
                conn.execute("BEGIN IMMEDIATE")
                began = time.perf_counter()
                try:
                    page, steps_incremental = _count_steps(
                        conn, lambda: store._read_page(conn, READER, cursor, True)
                    )
                    returned = len(page["events"]) if isinstance(page["events"], list) else 0
                except (host.PrefixChanged, host.PrefixUnavailable) as error:
                    status = type(error).__name__
                incremental_ms.append((time.perf_counter() - began) * 1000.0)
                conn.execute("ROLLBACK")

        full_ms: list[float] = []
        steps_full = 0
        for _ in range(samples):
            with closing(store._connect()) as conn:
                began = time.perf_counter()
                _, steps_full = _count_steps(
                    conn, lambda: store._prefix_digest(conn, READER, "addressed", boundary)
                )
                full_ms.append((time.perf_counter() - began) * 1000.0)

        base = round(statistics.median(base_ms), 3)
        inc = round(statistics.median(incremental_ms), 3)
        full = round(statistics.median(full_ms), 3)
        return {
            "visible_events": visible,
            "stored_rows": total,
            "pages_walked": pages,
            "events_walked": seen,
            "initial_walk_seconds": round(walk_seconds, 3),
            "tail_events_returned": returned,
            "base_tail_median_ms": base,
            "base_tail_sqlite_steps": steps_base,
            "incremental_status": status,
            "incremental_median_ms": inc,
            "incremental_sqlite_steps": steps_incremental,
            "incremental_to_base_ratio": round(inc / max(base, 0.001), 2),
            "full_recompute_median_ms": full,
            "full_recompute_sqlite_steps": steps_full,
            "full_to_incremental_time_ratio": round(full / max(inc, 0.001), 2),
        }


def _tail_message(message_id: str, sender: str) -> dict[str, Any]:
    return {
        "protocol_version": "0.1-draft", "type": "message", "id": message_id,
        "world": "civ:local", "from": sender, "to": [sender], "body": {"text": "tail"},
    }


def measure_python_cost(visible: int, samples: int) -> dict[str, Any]:
    """Isolate lock acquisition, read time and the effect of a hidden suffix."""
    with tempfile.TemporaryDirectory(prefix=f"prefix-cost-{visible}-") as tmp:
        store = host.Store(_store_config(Path(tmp)))
        total = seed_python_events(store, visible)
        cursors: dict[bool, str] = {}
        for prefix in (False, True):
            cursors[prefix], count, _ = _walk_to_tail(store, prefix=prefix)
            if count != visible:
                raise RuntimeError("unexpected history length")
        before = store.read_page(READER, cursors[True], True, True)["prefix_sha256"]
        receipts: list[str] = []
        expected: list[dict[str, Any]] | None = None
        digest: str | None = None
        rows = []
        for sender in (READER, HIDDEN):
            # Hold the visible page constant. The second batch is a hidden suffix.
            label = "tail" if sender == READER else "hidden"
            for index in range(TAIL):
                message = _tail_message(f"message:{label}-{index}", sender)
                receipt = store.submit(sender, json.dumps(message).encode())
                if sender == READER:
                    receipts.append(receipt["event_id"])
            times: dict[str, list[int]] = {}
            for trial in range(samples):
                for prefix in ((False, True) if trial % 2 == 0 else (True, False)):
                    with closing(store._connect()) as conn:
                        start = time.perf_counter_ns()
                        conn.execute("BEGIN IMMEDIATE")
                        acquired = time.perf_counter_ns()
                        cpu = time.thread_time_ns()
                        page = store._read_page(conn, READER, cursors[prefix], prefix)
                        elapsed_cpu = time.thread_time_ns() - cpu
                        elapsed = time.perf_counter_ns() - acquired
                        conn.execute("ROLLBACK")
                    events = page["events"]
                    if expected is None:
                        expected = events
                    if (
                        page["has_more"] or not isinstance(events, list) or events != expected
                        or [event["id"] for event in events] != receipts
                        or [event["sequence"] for event in events] != list(range(total + 1, total + TAIL + 1))
                        or any(event["actor"] != READER for event in events)
                    ):
                        raise RuntimeError("unexpected tail page")
                    if prefix:
                        if digest is None:
                            digest = page["prefix_sha256"]
                        if (
                            page["validated_prefix_sha256"] != before
                            or not isinstance(digest, str) or len(digest) != 64
                            or digest == before or digest != page["prefix_sha256"]
                        ):
                            raise RuntimeError("unexpected tail digest")
                    mode = "prefix" if prefix else "base"
                    times.setdefault(f"{mode}_begin_ms", []).append(acquired - start)
                    times.setdefault(f"{mode}_read_ms", []).append(elapsed)
                    times.setdefault(f"{mode}_cpu_ms", []).append(elapsed_cpu)
            medians = {key: statistics.median(values) / 1_000_000 for key, values in times.items()}
            rows.append({
                "hidden_suffix": TAIL if sender == HIDDEN else 0,
                "medians": medians,
                "read_ratio": medians["prefix_read_ms"] / medians["base_read_ms"],
            })
        return {"visible_events": visible, "samples": samples, "visible_tail": TAIL, "rows": rows}


def measure_python(sizes: tuple[int, ...], samples: int = 3) -> dict[str, Any]:
    """Measure the Python host across history sizes."""
    return {
        "issue": 587,
        "host": "python",
        "tail_events": TAIL,
        "rows": [measure_python_size(size, samples) for size in sizes],
    }


def measure_rust(binary: Path, sizes: tuple[int, ...], samples: int = 3) -> dict[str, Any]:
    """Measure the Rust host over loopback with the shared longevity helpers."""
    return dict(measure_longevity.measure_prefix_scaling(binary, sizes, samples=samples), host="rust")


def main(argv: list[str] | None = None) -> int:
    """CLI entrypoint; prints one JSON document."""
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--mode", choices=("python", "python-cost", "rust", "all", "quick"), default="quick")
    parser.add_argument("--binary", type=Path, default=None, help="Path to agentciv-host executable.")
    parser.add_argument("--sizes", type=int, nargs="+", default=None, help="Visible event counts.")
    parser.add_argument("--samples", type=int, default=3)
    args = parser.parse_args(argv)
    if args.samples < 1:
        parser.error("--samples must be at least 1")
    if args.sizes is not None and any(size < 1 for size in args.sizes):
        parser.error("--sizes must be positive")

    if args.mode in ("rust", "all") and args.sizes and min(args.sizes) <= measure_longevity.TAIL_BATCH:
        parser.error(f"Rust sizes must exceed the {measure_longevity.TAIL_BATCH}-event tail")

    payload: dict[str, Any] = {"mode": args.mode}
    if args.mode == "python-cost":
        sizes = tuple(args.sizes) if args.sizes else QUICK_SIZES
        payload["python_cost"] = [measure_python_cost(size, args.samples) for size in sizes]
    if args.mode in ("python", "all", "quick"):
        sizes = tuple(args.sizes) if args.sizes else (QUICK_SIZES if args.mode == "quick" else DEFAULT_SIZES)
        payload["python"] = measure_python(sizes, args.samples)
    if args.mode in ("rust", "all"):
        binary = measure_longevity.find_host_binary(args.binary)
        payload["binary"] = str(binary)
        sizes = tuple(args.sizes) if args.sizes else RUST_SIZES
        payload["rust"] = measure_rust(binary, sizes, args.samples)
    print(json.dumps(payload, indent=2, sort_keys=True))
    return 0


if __name__ == "__main__":  # pragma: no cover
    sys.exit(main())
