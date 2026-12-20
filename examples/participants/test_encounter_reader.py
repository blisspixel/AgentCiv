"""Exact caller views from disposable rooms. No outside connections or installed reader."""

from __future__ import annotations

import contextlib
import io
import json
import sys
import tempfile
import unittest
from pathlib import Path
from unittest.mock import MagicMock, patch

sys.path.insert(0, str(Path(__file__).resolve().parent))
import encounter_client as client
import encounter_private as private
import encounter_reader as reader
import local_encounter as operator
from test_local_encounter import A, C, WORLD, authored, event, free_port, load, obj

JsonObject = dict[str, object]


def response(raw: bytes, status: int = 200, media: str = "application/json") -> MagicMock:
    reply = MagicMock()
    reply.__enter__.return_value = reply
    reply.status = status
    reply.length = 0
    reply.getheader.return_value = "identity"
    reply.headers.get_content_type.return_value = media
    reply.read1.side_effect = io.BytesIO(raw).read1
    return reply


def page(before: list[str], spans: list[str], *, more: bool = False, cursor: str = "tail /?&") -> bytes:
    # A decoy array, escaped top-level key, whitespace, and a comma inside the event.
    fields = {"protocol_version": "0.1-draft", "type": "event_page", "world": WORLD,
              "next_cursor": cursor, "has_more": more, "prefix_validation": "prefix-view/0.1-experimental",
              "validated_prefix_sha256": client._prefix_digest(before),
              "prefix_sha256": client._prefix_digest(before + spans)}
    return (' { "other":{"events":[]}, "\\u0065vents" : [ \n' + ' ,\t'.join(spans) + " ] , " +
            json.dumps(fields)[1:]).encode()


class PythonRoomTests(unittest.TestCase):
    def setUp(self) -> None:
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        state = Path(folder.name).resolve() / "room"
        self.origin = str(operator.initialize(state, WORLD, [A], [C], free_port())["origin"])
        self.config = state / "client-02.json"
        self.settings = load(self.config)
        self.cache = Path(str(self.settings["cache_directory"]))
        self.secret = str(self.settings["token"])
        self.info: JsonObject = {"profile": "http-commons/0.1-draft", "id": WORLD,
            "capabilities": ["events.read", "messages.submit", "events.prefix.validate"],
            "endpoints": {"submit": self.origin + "/submit", "events": self.origin + "/events?room=1"}}
        self.first = json.dumps(event(authored("message", "message:one", A), 1), indent=2)
        self.second = json.dumps(event(authored("artifact_revision", "revision:one", A), 2))
        connection = patch("encounter_reader.http.client.HTTPConnection")
        self.http = connection.start().return_value
        self.addCleanup(connection.stop)

    def serve(self, *replies: MagicMock) -> None:
        self.http.getresponse.side_effect = [response(json.dumps(self.info).encode()), *replies]

    def command(self, *args: str) -> JsonObject:
        with patch.object(sys, "argv", ["local_encounter.py", *args, "--python-reader", "--config", str(self.config)]), \
                patch.object(client, "_binary", side_effect=AssertionError("native lookup")), \
                contextlib.redirect_stdout(io.StringIO()) as output:
            self.assertEqual(operator.main(), 0)
        return obj(json.loads(output.getvalue()))

    def test_exact_utf8_two_pages_opaque_cursor_and_offline_show(self) -> None:
        first = self.first.replace("unfinished", "caf\u00e9 \\u2601, ] {")
        self.serve(response(page([], [first], more=True)), response(page([first], [self.second], cursor="end")))
        summary = self.command("sync")
        path = Path(str(summary["view_path"]))
        self.assertEqual(client._originals(load(path)), [first, self.second])
        self.assertEqual(summary["pages"], 2)
        calls = self.http.request.call_args_list
        self.assertNotIn("Authorization", calls[0].kwargs["headers"])
        self.assertEqual(calls[1].args[1], "/events?room=1&prefix=validate")
        self.assertEqual(calls[2].args[1], "/events?room=1&after=tail+%2F%3F%26&prefix=validate")
        self.assertEqual(calls[2].kwargs["headers"]["Authorization"], "Bearer " + self.secret)
        self.serve(response(page([first, self.second], [], cursor="end")))
        tail = self.command("sync", "--previous", str(path))
        self.assertEqual(tail["cached_events"], 2)
        self.assertEqual(load(Path(str(tail["view_path"])))["resume"], load(path)["resume"])
        self.serve(response(page([], [first, self.second])))
        base = self.command("read")
        self.assertNotIn("prefix=", self.http.request.call_args.args[1])
        self.assertIn(WORLD, client.show(self.config, Path(str(base["view_path"])), since=path))
        with self.assertRaises(private.EncounterError):
            reader.read(self.config, previous=Path(str(base["view_path"])), sync=True)

    def test_changed_or_wrong_cache_never_reaches_discovery(self) -> None:
        self.serve(response(page([], [self.first])))
        previous = Path(str(reader.read(self.config, sync=True)["view_path"]))
        raw = previous.read_bytes()
        for key in ("origin", "cursor", "world", "prefix_sha256", "principal", "snapshot"):
            saved = load(previous)
            if key == "snapshot":
                saved[key] = {**obj(saved[key]), "records": [self.first.replace("unfinished", "different")]}
            elif key == "principal":
                saved[key] = A
            else:
                saved["resume"] = {**obj(saved["resume"]), key: ""}
            tampered = self.cache / f"view-{key}.json"
            private.write_new(tampered, json.dumps(saved).encode())
            with self.subTest(key=key), self.assertRaises(private.EncounterError):
                reader.read(self.config, previous=tampered, sync=True)
        with self.assertRaises(private.EncounterError):
            reader.read(self.config, previous=self.config, sync=True)
        self.assertEqual(self.http.request.call_count, 2)
        self.assertEqual(previous.read_bytes(), raw)

    def test_bad_pages_and_repeated_cursor_save_nothing(self) -> None:
        valid = page([], [self.first])
        extra_revision = self.second.replace("manual-2", "manual-3").replace('"sequence": 2', '"sequence": 3')
        for raw in (b"{}", b"\xff", b'{"events":[],"events":[]}', b'{"x":1e9999}', b"[]",
                    valid.replace(b'"has_more": false', b'"has_more": 0'),
                    valid.replace(WORLD.encode(), b"world:wrong"),
                    valid.replace(client._prefix_digest([]).encode(), b"bad"),
                    valid.replace(client._prefix_digest([self.first]).encode(), b"bad"),
                    page([], [self.first, self.first]), page([], [self.second, extra_revision]),
                    page([], [self.second, self.first]), page([], [self.first.replace('"sequence": 1', '"sequence": 1.01')]),
                    page([], [self.first.replace("message.recorded", "event.redacted")]),
                    page([], [self.second.replace('"revision": 1', '"revision": 0')])):
            self.serve(response(raw))
            with self.assertRaises(private.EncounterError):
                reader.read(self.config, sync=True)
        self.serve(response(page([], [], more=True)), response(page([], [], more=True)))
        with self.assertRaises(private.EncounterError):
            reader.read(self.config, sync=True)
        partial = response(valid)
        partial.length = 5
        for invalid in (partial, response(valid, media="text/plain")):
            self.serve(invalid)
            with self.assertRaises(private.EncounterError):
                reader.read(self.config, sync=True)
        self.assertFalse(list(self.cache.glob("view-*")))

    def test_reflection_endpoints_and_prefix_support(self) -> None:
        encoded = "\\u%04x" % ord(self.secret[0]) + self.secret[1:]
        history = reader._History(WORLD, self.secret)
        with self.assertRaises(private.EncounterError) as cached:
            history.extend([self.first.replace("unfinished", encoded)])
        self.assertEqual(cached.exception.code, "credential_reflected")
        self.serve(response(page([], [self.first.replace("unfinished", encoded)])))
        with self.assertRaises(private.EncounterError) as refused:
            reader.read(self.config)
        self.assertEqual(refused.exception.code, "credential_reflected")
        self.http.request.reset_mock()
        for target in (self.origin + "/events?%61fter=0", self.origin + "/events?prefix=no",
                       self.origin + "//other", "https://outside.invalid/events", self.origin + "/events#fragment"):
            self.info["endpoints"] = {**obj(self.info["endpoints"]), "events": target}
            self.serve()
            with self.assertRaises(private.EncounterError):
                reader.read(self.config)
        self.info["endpoints"] = {**obj(self.info["endpoints"]), "events": self.origin + "/events"}
        self.info["capabilities"] = ["messages.submit", "events.read"]
        self.serve()
        with self.assertRaises(private.EncounterError) as unsupported:
            reader.read(self.config, sync=True)
        self.assertEqual(unsupported.exception.code, "prefix_validation_unsupported")
        self.info["id"] = "world:other"
        self.serve()
        with self.assertRaises(private.EncounterError):
            reader.read(self.config)
        self.assertTrue(all("Authorization" not in call.kwargs["headers"] for call in self.http.request.call_args_list))

    def test_limits_and_fixed_failures_never_publish_partial_pages(self) -> None:
        self.serve(response(page([], [self.first])))
        with patch.object(client, "MAX_OUTPUT", 10), self.assertRaises(private.EncounterError) as too_large:
            reader.read(self.config)
        self.assertEqual(too_large.exception.code, "private_view_too_large")
        for key in ("max_pages", "max_response_bytes", "max_total_bytes", "max_record_bytes", "max_events", "seconds"):
            with self.subTest(key=key), patch.dict(client.BUDGETS, {key: 0}):
                self.serve(response(page([], [self.first])))
                with self.assertRaises(private.EncounterError) as refused:
                    reader.read(self.config)
                self.assertEqual(refused.exception.code, "host_read_timeout" if key == "seconds" else "room_exceeds_client_budget")
        for error in (TimeoutError(), OSError()):
            self.http.getresponse.side_effect = error
            with self.assertRaises(private.EncounterError):
                reader.read(self.config)
        for status in (302, 401, 403, 410):
            self.serve(response(self.secret.encode(), status))
            with self.assertRaises(private.EncounterError) as failure:
                reader.read(self.config)
            self.assertNotIn(self.secret, str(failure.exception))
        problem = {"status": 410, "title": "Changed", "code": "prefix_changed", "type": "urn:example:changed"}
        for raw, code in ((json.dumps(problem).encode(), "prefix_changed"), (b"bad", "cursor_expired")):
            self.serve(response(page([], [self.first], more=True)), response(raw, 410, "application/problem+json"))
            with self.assertRaises(private.EncounterError) as failure:
                reader.read(self.config, sync=True)
            self.assertEqual(failure.exception.code, code)
        self.assertFalse(list(self.cache.glob("view-*")))
