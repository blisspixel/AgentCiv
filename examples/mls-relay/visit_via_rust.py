"""A fictional two-member MLS visit via the Rust CLI. Unix, Python 3.11+."""

from __future__ import annotations

import json
import os
from pathlib import Path
import re
import secrets
import selectors
import subprocess
import sys
import tempfile
import time
from typing import Any, IO


class Refused(Exception):
    """The example could not verify an expected step."""


def require(ok: bool) -> None:
    if not ok:
        raise Refused


def origin(stream: IO[bytes]) -> str:
    # Read only our own relay's bounded startup line, never a supplied URL.
    deadline = time.monotonic() + 15
    line = bytearray()
    with selectors.DefaultSelector() as selector:
        selector.register(stream, selectors.EVENT_READ)
        while not line.endswith(b"\n"):
            remaining = deadline - time.monotonic()
            require(remaining > 0 and bool(selector.select(remaining)))
            chunk = os.read(stream.fileno(), 4096)
            require(bool(chunk) and len(line) + len(chunk) <= 4096)
            line.extend(chunk)
    ready = json.loads(line)
    require(ready["outcome"] == "serving" and ready["profile"] == "mls-relay/0.1-draft")
    require(ready["writes_enabled"] is True)
    url = ready["origin"]
    port = re.fullmatch(r"http://127\.0\.0\.1:([1-9][0-9]{0,4})", url)
    if port is None or int(port[1]) > 65535:
        raise Refused
    return str(url)


def visit(binaries: Path) -> None:
    host = binaries / "agentciv-host"
    client = binaries / "agentciv-mls"
    require(os.name == "posix" and host.is_file() and client.is_file())
    with tempfile.TemporaryDirectory(prefix="fictional-mls-") as tmp:
        root = Path(tmp).resolve()
        env = {"HOME": str(root), "TMPDIR": str(root)}
        passwords = {name: secrets.token_hex(32).encode() for name in ("alice", "bob")}
        with subprocess.Popen(
            [host, "mls-relay", "--db", root / "relay.sqlite", "--host", "127.0.0.1",
             "--port", "0", "--writes-enabled"],
            cwd=root, env=env, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE,
            stderr=subprocess.DEVNULL,
        ) as relay:
            def run(name: str, command: str, expected: str, *args: str) -> dict[str, Any]:
                require(relay.poll() is None)
                result = subprocess.run(
                    [client, command, "--state-dir", root / name, "--passphrase-fd", "0", *args],
                    cwd=root, env=env, input=passwords[name], stdout=subprocess.PIPE,
                    stderr=subprocess.DEVNULL, timeout=60, check=True,
                )
                doc = json.loads(result.stdout)
                if not isinstance(doc, dict) or doc.get("outcome") != expected:
                    raise Refused
                return doc

            try:
                if relay.stdout is None:
                    raise Refused
                url = origin(relay.stdout)
                for name in passwords:
                    init = run(name, "init", "created", "--principal", name, "--relay", url)
                    require(init["state_at_rest"]["protection"] == "encrypted")
                run("bob", "publish-key-package", "published", "--suite", "hybrid")
                run("alice", "create-group", "created", "--group-id", "room.example",
                    "--suite", "hybrid", "--pq-auth", "required")
                added = run("alice", "add", "committed", "--principal", "bob")
                require(added["pq_attestation"]["outcome"] == "sent")
                joined = run("bob", "join", "joined", "--pq-auth", "required")
                require(joined["pq_attestation"]["outcome"] == "sent")

                # A successful join publishes an attestation. Alice still has to read it.
                receipt = run("alice", "receive", "received")
                require([e["kind"] for e in receipt["events"]] == ["pq_attestation"])
                require(receipt["events"][0]["sender"] == "bob")
                group = receipt["group"]
                require(group["ciphersuite"]["name"] == "MLS_128_MLKEM768X25519_AES128GCM_SHA256_Ed25519")
                require(group["members"] == ["alice", "bob"])
                auth = group["pq_authentication"]
                require(auth["policy"] == "required" and auth["unverified"] == [])
                require([v["principal"] for v in auth["verified"]] == ["bob"])
                sent = run("alice", "send", "sent", "--text", "hello")
                received = run("bob", "receive", "received")
                require([e["kind"] for e in received["events"]] == ["pq_attestation", "application"])
                require(received["events"][0]["sender"] == "alice")
                message = received["events"][1]
                require(type(sent["seq"]) is int and sent["seq"] > 0)
                require(type(message["seq"]) is int and message["seq"] == sent["seq"])
                require(message["sender"] == "alice")
                require(message["sender_pq_verified"] is True and message["text"] == "hello")
                require(message["content_trust"] == "untrusted_peer_text")

                run("bob", "leave", "left")
                events = run("alice", "receive", "received")["events"]
                require([e["kind"] for e in events] == ["leave_proposal"] and events[0]["sender"] == "bob")
                run("alice", "update", "committed")
                require(run("alice", "show", "state")["group"]["members"] == ["alice"])
            finally:
                relay.kill()


def main(args: list[str]) -> int:
    if len(args) != 1:
        print("Usage: python3 visit_via_rust.py TRUSTED_BINARY_DIRECTORY")
        return 2
    try:
        visit(Path(args[0]).resolve())
    except KeyboardInterrupt:
        return 130
    except (Refused, OSError, ValueError, TypeError, LookupError, RuntimeError, subprocess.SubprocessError):
        # Keep child output, untrusted application bytes and local paths private.
        print("Fictional MLS visit via Rust failed. Check both binaries and the temporary directory.")
        return 1
    print("Fictional MLS visit via Rust passed. Verified attestation, readback and departure.")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
