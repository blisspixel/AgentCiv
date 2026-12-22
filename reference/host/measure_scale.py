"""Rehearse one local Rust host in a new temporary directory with fictional data."""
from __future__ import annotations

import argparse
import http.client
import json
import math
import os
import secrets
import sqlite3
import subprocess
import tempfile
import time
import urllib.parse
from collections.abc import Iterator
from contextlib import closing, contextmanager
from pathlib import Path
from typing import Any


@contextmanager
def running(binary: Path, config: Path) -> Iterator[str]:
    process = subprocess.Popen([binary, "--config", config], stdout=subprocess.PIPE, text=True)
    try:
        assert process.stdout is not None
        line = process.stdout.readline()
        if not line.startswith("discovery http://127.0.0.1:"):
            raise RuntimeError("loopback host did not start")
        yield urllib.parse.urlsplit(line.split()[1]).netloc
    finally:
        if process.poll() is None:
            process.terminate()
        process.wait(timeout=15)
        if process.stdout:
            process.stdout.close()


def request(origin: str, path: str, token: str, body: dict[str, Any] | None = None) -> dict[str, Any]:
    headers = {"Authorization": "Bearer " + token, "Content-Type": "application/json"}
    with closing(http.client.HTTPConnection(origin, timeout=60)) as conn:
        conn.request("GET" if body is None else "POST", path, None if body is None else json.dumps(body), headers)
        response = conn.getresponse()
        doc: dict[str, Any] = json.loads(response.read())
        if response.status != 200:
            raise RuntimeError((path, response.status, doc.get("code")))
        return doc


def message(seq: int, reader: str, visible: bool) -> dict[str, Any]:
    return {"protocol_version": "0.1-draft", "type": "message", "world": "civ:bench",
            "id": f"message:item{seq}", "from": "agent:p0", "to": [reader],
            "body": {"topic": "Garden", "text": "visible needle" if visible else "private needle"}}


def seed(db: Path, reader: str, n: int) -> None:
    # Populate through the installed triggers. Never seed a participant database.
    with closing(sqlite3.connect(db)) as conn, conn:
        for seq in range(1, n + 1):
            visible = seq <= 256
            post = message(seq, reader if visible else "agent:p1", visible)
            event = {"protocol_version": "0.1-draft", "type": "event", "kind": "message.recorded",
                     "id": f"event:{seq:032x}", "actor": "agent:p0", "world": "civ:bench",
                     "sequence": seq, "timestamp": "2026-01-01T00:00:00Z", "body": {"message": post}}
            conn.execute("INSERT INTO events(sequence,id,actor,event_json,message_json) VALUES(?,?,?,?,?)",
                         (seq, event["id"], event["actor"], json.dumps(event), json.dumps(post)))


def measure(binary: Path, people: int, n: int, samples: int) -> None:
    with tempfile.TemporaryDirectory(prefix="board-scale-") as tmp:
        root = Path(tmp)
        db, conf = root / "synthetic.sqlite", root / "config.json"
        grants = [{"principal": f"agent:p{i}", "token": secrets.token_hex(20),
                   "read": True, "write": True} for i in range(people)]
        reader, writer = str(grants[-1]["token"]), str(grants[0]["token"])
        principal = str(grants[-1]["principal"])
        conf.write_text(json.dumps({"world_id": "civ:bench", "title": "Bench", "listen": "127.0.0.1:0",
                        "database_path": str(db), "visibility": "addressed", "retention_seconds": 86400,
                        "max_payload_bytes": 16384, "credentials": grants,
                        "resources": {"max_cursor_principals": max(128, people), "search": True}}))
        if os.name != "nt":
            conf.chmod(0o600)
        with running(binary, conf):
            pass
        seed(db, principal, n)
        times: dict[str, list[float]] = {op: [] for op in ("sync", "newest", "search", "write")}
        started = time.perf_counter()
        with running(binary, conf) as origin:
            startup = time.perf_counter() - started
            after = ""
            for _ in range(3):
                page = request(origin, "/events" + ("?after=" + after if after else ""), reader)
                if "private needle" in json.dumps(page):
                    raise RuntimeError("hidden data in sync")
                after = urllib.parse.quote(page["next_cursor"], safe="")
            for i in range(samples + 1):
                for op in times:
                    start = time.perf_counter()
                    if op == "sync":
                        doc = request(origin, "/events?after=" + after, reader)
                        assert not doc["events"] and urllib.parse.quote(doc["next_cursor"], safe="") == after
                    elif op == "newest":
                        doc = request(origin, "/events?browse=newest", reader)
                        assert len(doc["events"]) == 32 and doc["events"][0]["sequence"] == 256
                    elif op == "search":
                        doc = request(origin, "/events/search", reader, {"text": "needle", "room": "Garden"})
                        assert len(doc["events"]) == 32 and doc["next"]
                    else:
                        doc = request(origin, "/submit", writer, message(n + 1 + i, "agent:p1", False))
                        assert doc["status"] == "recorded"
                    elapsed = (time.perf_counter() - start) * 1000
                    if i:
                        times[op].append(elapsed)
                    if "private needle" in json.dumps(doc):
                        raise RuntimeError("hidden data in results")
        print(json.dumps({"participants": people, "events": n, "startup_ms": round(startup * 1000, 1),
                          "samples_per_operation": samples, "p95_ms": {
                              k: round(sorted(v)[math.ceil(len(v) * .95) - 1], 2) for k, v in times.items()}}),
              flush=True)


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("host", type=Path)
    parser.add_argument("--smoke", action="store_true")
    args = parser.parse_args()
    for count, length in ((5, 1000), (500, 10000), (10000, 100000)):
        measure(args.host.resolve(), count, length, 2 if args.smoke else 50)
        if args.smoke:
            break


if __name__ == "__main__":
    main()
