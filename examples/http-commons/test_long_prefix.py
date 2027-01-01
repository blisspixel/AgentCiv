"""Loopback conformance case for a distant withdrawal at a 5,000-event cursor."""

from __future__ import annotations

from contextlib import closing
from http.client import HTTPConnection
import json
from pathlib import Path
import secrets
import sys
import tempfile
import unittest
from urllib.parse import urlencode, urlsplit

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(Path(__file__).resolve().parent))
import walk


class LongPrefixTests(unittest.TestCase):
    def test_withdrawal_at_ten_after_five_thousand(self) -> None:
        rust = walk.build_rust_binaries("agentciv-host")["agentciv-host"]
        python = ROOT / "implementations/http-commons-python/host.py"
        for name, command in (("rust", [str(rust)]), ("python", [sys.executable, str(python)])):
            with self.subTest(host=name), tempfile.TemporaryDirectory() as tmp:
                token = secrets.token_urlsafe(32)
                cfg = Path(tmp) / "host.json"
                cfg.write_text(json.dumps({
                    "world_id": "civ:prefix", "title": "Fictional long prefix",
                    "database_path": str(Path(tmp) / "events.sqlite"),
                    "listen": "127.0.0.1:0", "visibility": "addressed",
                    "retention_seconds": 86400, "max_payload_bytes": 4096,
                    "credentials": [
                        {"principal": "agent:a", "token": token, "read": True, "write": True},
                        {"principal": "agent:b", "token": secrets.token_urlsafe(32), "read": True, "write": False},
                    ],
                }), encoding="utf-8")
                cfg.chmod(0o600)
                server = walk.start_host([*command, "--config", str(cfg)])
                try:
                    url = urlsplit(walk.wait_until_ready(server))
                    self.assertEqual(url.hostname, "127.0.0.1")
                    self.assertIsNotNone(url.port)
                    with closing(HTTPConnection("127.0.0.1", url.port, timeout=20)) as connection:
                        self._exercise(connection, token)
                finally:
                    walk.stop_host(server)

    def _exercise(self, conn: HTTPConnection, token: str) -> None:
        def request(path: str, data: dict[str, object] | None = None, *,
                    expected: int = 200, condition: dict[str, str] | None = None) -> dict[str, object]:
            headers = {"Authorization": f"Bearer {token}", **(condition or {})}
            body = None
            if data is not None:
                headers["Content-Type"] = "application/json"
                body = json.dumps(data).encode()
            conn.request("GET" if data is None else "POST", path, body, headers)
            response = conn.getresponse()
            doc: object = json.loads(response.read())
            assert isinstance(doc, dict)
            self.assertEqual(response.status, expected, doc.get("code"))
            return doc

        world = request("/.well-known/agentciv")
        capabilities = world["capabilities"]
        limits = world["limits"]
        assert isinstance(capabilities, list) and isinstance(limits, dict)
        self.assertIn("events.prefix.validate", capabilities)
        # Omission means unknown. Check presence as well as the value.
        for name in ("max_prefix_events", "max_prefix_bytes"):
            self.assertIsNone(limits[name])
        self.assertEqual(limits["max_payload_bytes"], 4096)
        self.assertGreater(limits["max_cursors_per_principal"], 0)

        common = {"world": "civ:prefix", "from": "agent:a", "protocol_version": "0.1-draft"}
        artifact = "artifact:early"
        message: dict[str, object] = {
            **common, "to": ["agent:b"], "type": "message", "body": {"text": "fictional filler"},
        }
        receipts: list[str] = []
        for seq in range(1, 5001):
            if seq == 10:
                receipt = request("/collaborate", {
                    **common, "to": ["agent:b"], "type": "artifact_revision", "id": "revision:early",
                    "artifact_id": artifact, "media_type": "application/json", "body": {"text": "early"},
                })
            else:
                receipt = request("/submit", {**message, "id": f"message:fill-{seq}"})
            event_id = receipt["event_id"]
            assert isinstance(event_id, str)
            receipts.append(event_id)

        def page(after: str, status: int = 200) -> dict[str, object]:
            query = {"prefix": "validate"}
            if after:
                query["after"] = after
            return request("/events?" + urlencode(query), expected=status)

        cursor = ""
        ids: list[str] = []
        digest = ""
        while len(ids) < 5000:
            data = page(cursor)
            if cursor:
                self.assertEqual(data["validated_prefix_sha256"], digest)
            events = data["events"]
            assert isinstance(events, list) and events
            ids.extend(event["id"] for event in events)
            cursor, digest = str(data["next_cursor"]), str(data["prefix_sha256"])
            self.assertEqual(data["has_more"], len(ids) < 5000)
        self.assertEqual(ids, receipts)
        self.assertEqual(page(cursor)["events"], [])

        request("/collaborate", {
            **common, "type": "withdrawal", "id": "withdrawal:early", "target_from": "agent:a",
            "artifact_id": artifact, "revision": 1,
        })
        stale = page(cursor, 410)
        self.assertEqual(stale["code"], "prefix_changed")
        self.assertNotIn("events", stale)
        refusal = request("/submit", {**message, "id": "message:stale"}, expected=412, condition={
            "AgentCiv-If-Prefix-Cursor": cursor, "AgentCiv-If-Prefix-Sha256": digest,
        })
        self.assertEqual(refusal["code"], "basis_changed")
        tail = request("/events?" + urlencode({"after": cursor}))
        events = tail["events"]
        assert isinstance(events, list)
        # Withdrawal replaces event ten in place. Neither it nor the refused
        # conditional submission may append an event beyond the saved cursor.
        self.assertEqual(events, [])
        self.assertFalse(tail["has_more"])
        first_page = page("")["events"]
        assert isinstance(first_page, list)
        withdrawn = first_page[9]
        self.assertEqual(withdrawn["sequence"], 10)
        self.assertEqual(withdrawn["id"], receipts[9])
        self.assertEqual(withdrawn["kind"], "artifact.withdrawn")
        self.assertEqual(withdrawn["body"], {})
