"""A findable refusal view that survives restart and budgeted context views (issue 257)."""

from __future__ import annotations

import io
import json
import sys
import tempfile
import unittest
from contextlib import redirect_stdout
from pathlib import Path
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parent))
sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "examples" / "http-commons"))
import collaboration as civic  # noqa: E402
import context_view as context  # noqa: E402
import encounter_client as client  # noqa: E402
import encounter_private as private  # noqa: E402
import local_encounter as operator  # noqa: E402
import reading_table as table  # noqa: E402
import local_participant as wire  # noqa: E402
import walk  # noqa: E402
from test_local_room_features import READER, WORLD, WRITER, _event, _free_port, _make_config, _save_synthetic_view  # noqa: E402

JsonObject = dict[str, object]
AUTHOR, PEER, LATER = "agent:refusal-author", "agent:refusal-peer", "agent:refusal-later"
FIXTURE = Path(__file__).resolve().parent / "fixtures" / "reading-table.json"
TIMES = {"started": "2026-12-01T00:00:00+00:00", "finished": "2026-12-01T00:00:01+00:00"}


def _collab(kind: str, actor: str, record: JsonObject) -> JsonObject:
    return {kind: {"protocol_version": "0.1-draft", "type": kind, "id": f"{kind}:{actor}", "world": WORLD,
                   "from": actor, "to": [WRITER, READER], **record}}


def _target(revision: int = 1) -> JsonObject:
    return {"target_from": WRITER, "artifact_id": "artifact:plan", "revision": revision}


class RefusalListTests(unittest.TestCase):
    def _events(self) -> list[JsonObject]:
        return [
            _event(1, "event:plan", "artifact.recorded", WRITER, _collab("artifact_revision", WRITER, {
                "artifact_id": "artifact:plan", "media_type": "application/json", "revision": 1,
                "body": {"text": "plan"}})),
            _event(2, "event:withdrawn", "artifact.withdrawn", WRITER, {}),
            _event(3, "event:decline", "decline.recorded", READER, _collab("decline", READER, {
                **_target(), "body": {"text": "Not joining this one."}})),
            _event(4, "event:objection", "objection.recorded", READER, _collab("objection", READER, {
                **_target(), "body": {"text": "The plan skips quiet visits."}})),
            _event(5, "event:note", "message.recorded", WRITER, {"message": {
                "protocol_version": "0.1-draft", "type": "message", "id": "message:5", "world": WORLD,
                "from": WRITER, "to": [READER], "body": {"text": "thanks"}}}),
        ]

    def test_lists_declines_objections_and_withdrawals_without_scores(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            config, _, cache = _make_config(Path(temporary).resolve())
            view = _save_synthetic_view(cache, "view-refusals.json", WRITER, self._events(), **TIMES)
            with patch.object(wire, "exchange") as network:
                listed = client.refusals(config, view)
            network.assert_not_called()
        self.assertEqual(listed["outcome"], "listed")
        self.assertEqual(listed["count"], 3)
        self.assertEqual(listed["event_ids"], ["event:withdrawn", "event:decline", "event:objection"])
        rows = [civic.object_value(item) for item in table.rows(listed["refusals"])]
        withdrawn, decline, objection = rows
        self.assertEqual(withdrawn["status"], "withdrawn")
        self.assertEqual(withdrawn["note"], "withdrawn at sequence 2; content not shown")
        self.assertNotIn("text", withdrawn)
        self.assertNotIn("target", withdrawn)
        self.assertEqual(decline["kind"], "decline")
        self.assertEqual(decline["target"], {"from": WRITER, "artifact_id": "artifact:plan", "revision": 1})
        self.assertEqual(decline["text"], "Not joining this one.")
        self.assertEqual(objection["kind"], "objection")
        # Refusal is not reputation: no score, rank, or per-author tally anywhere in the result.
        self.assertEqual(set(listed), {"outcome", "world", "principal", "scope", "count", "event_ids", "refusals", "notice"})
        for row in rows:
            self.assertLessEqual(set(row), {"event_id", "sequence", "kind", "actor", "timestamp", "status", "note",
                                            "target", "text"})
        self.assertIn("not negative reputation", str(listed["notice"]))

    def test_malformed_declines_stay_listed_and_bad_views_fail(self) -> None:
        malformed = [
            _event(1, "event:no-record", "decline.recorded", READER, {}),
            _event(2, "event:wrong-actor", "decline.recorded", READER, _collab("decline", WRITER, {
                **_target(), "body": {}})),
            _event(3, "event:zero-rev", "decline.recorded", READER, _collab("decline", READER, {
                **_target(0), "body": {}})),
            _event(4, "event:extra", "decline.recorded", READER, {**_collab("decline", READER, {
                **_target(), "body": {}}), "objection": {}}),
            _event(5, "event:body-tombstone", "artifact.withdrawn", WRITER, {"artifact_revision": {}}),
        ]
        with tempfile.TemporaryDirectory() as temporary:
            config, _, cache = _make_config(Path(temporary).resolve())
            view = _save_synthetic_view(cache, "view-malformed.json", WRITER, malformed, **TIMES)
            listed = client.refusals(config, view)
            self.assertEqual(listed["count"], 5)
            for row in table.rows(listed["refusals"]):
                item = civic.object_value(row)
                self.assertEqual(item["status"], "malformed")
                self.assertNotIn("text", item)

            no_sequence = _event(1, "event:x", "decline.recorded", READER, {})
            no_sequence["sequence"] = "one"
            bad = _save_synthetic_view(cache, "view-bad.json", WRITER, [no_sequence], **TIMES)
            with self.assertRaises(private.EncounterError) as raised:
                client.refusals(config, bad)
            self.assertEqual(raised.exception.code, "invalid_private_view")
            private.write_new(cache / "view-garbage.json", b"[]")
            with self.assertRaises(private.EncounterError) as garbage:
                client.refusals(config, cache / "view-garbage.json")
            self.assertEqual(garbage.exception.code, "invalid_private_view")

            output = io.StringIO()
            with patch.object(sys, "argv", ["local_encounter.py", "refusals", str(view), "--config", str(config)]), \
                    redirect_stdout(output):
                self.assertEqual(operator.main(), 0)
            self.assertEqual(json.loads(output.getvalue())["count"], 5)

    def test_smallest_context_budget_still_names_every_refusal(self) -> None:
        events = self._events()
        originals = [json.dumps(item, separators=(",", ":")) for item in events]
        refusal_ids = ["event:withdrawn", "event:decline", "event:objection"]
        for lens_name in context.ALLOWED_LENSES:
            with self.subTest(lens=lens_name):
                result = context.build_context(originals, {"name": lens_name, "author": "agent:test",
                    "purpose": "smallest budget", "version": "0.1-example", "byte_budget": 64})
                delivered = str(result["delivered_context"])
                for identifier in refusal_ids:
                    self.assertIn(identifier, delivered)
                accounting = civic.object_value(result["accounting"])
                markers = civic.object_value(accounting["refusal_markers"])
                self.assertEqual(markers["event_ids"], refusal_ids)
                self.assertEqual(markers["count"], 3)
                self.assertIs(markers["exceeds_byte_budget"], True)
                self.assertIs(markers["scored"], False)
                statuses = {civic.object_value(row)["status"] for row in table.rows(accounting["records"])}
                self.assertEqual(statuses, {"omitted_by_budget"})

    def test_reading_table_fixture_markers_survive_every_budget(self) -> None:
        _, _, originals = table.load(FIXTURE)
        expected = [json.loads(item)["id"] for item in originals
                    if json.loads(item)["kind"] in ("decline.recorded", "objection.recorded")]
        self.assertEqual(len(expected), 2)
        for budget in (64, 200, 1200, 2500, None):
            with self.subTest(budget=budget):
                result = context.build_context(originals, {"name": "passages", "author": "agent:test",
                    "purpose": "budget sweep", "version": "0.1-example", "byte_budget": budget})
                first_line = str(result["delivered_context"]).splitlines()[0]
                self.assertTrue(first_line.startswith("Refusals in this observation (2, unscored): "))
                for identifier in expected:
                    self.assertIn(identifier, first_line)

    def test_observation_without_refusals_adds_no_marker(self) -> None:
        events = [self._events()[0], self._events()[4]]
        originals = [json.dumps(item, separators=(",", ":")) for item in events]
        result = context.build_context(originals, {"name": "chronological", "author": "agent:test",
            "purpose": "none", "version": "0.1-example", "byte_budget": None})
        self.assertNotIn("Refusals in this observation", str(result["delivered_context"]))
        markers = civic.object_value(civic.object_value(result["accounting"])["refusal_markers"])
        self.assertEqual(markers["count"], 0)
        self.assertIs(markers["exceeds_byte_budget"], False)


class DualHostRefusalRestartTests(unittest.TestCase):
    reader: Path
    host_binary: Path

    @classmethod
    def setUpClass(cls) -> None:
        binaries = walk.build_rust_binaries("agentciv-reader", "agentciv-host")
        cls.reader = binaries["agentciv-reader"]
        cls.host_binary = binaries["agentciv-host"]

    def test_decline_objection_and_withdrawal_survive_restart_on_both_hosts(self) -> None:
        for host in ("rust", "python"):
            with self.subTest(host=host), tempfile.TemporaryDirectory(prefix="agentciv-refusals-") as temporary:
                root = Path(temporary).resolve()
                state = root / "room"
                world = "civ:refusal-restart-test"
                initialized = operator.initialize(state, world, [AUTHOR, PEER], [LATER], _free_port())
                configs = {str(civic.object_value(row)["principal"]): Path(str(civic.object_value(row)["config"]))
                           for row in table.rows(initialized["clients"])}
                records = root / "records"
                records.mkdir()

                def submit(principal: str, name: str, record: JsonObject) -> JsonObject:
                    path = records / f"{name}.json"
                    path.write_text(json.dumps({"protocol_version": "0.1-draft", "id": f"{name}:1", "world": world,
                                                "from": principal, **record}), encoding="utf-8")
                    result = client.submit(configs[principal], path, reader_binary=self.reader)
                    self.assertEqual(result["outcome"], "recorded", name)
                    return result

                everyone = [AUTHOR, PEER, LATER]
                argv = operator._host_argv(state / "host.json", host, self.host_binary if host == "rust" else None)
                owned = operator._start(argv, str(initialized["origin"]))
                try:
                    operator._wait_ready(owned)
                    for artifact in ("artifact:plan", "artifact:draft"):
                        submit(AUTHOR, artifact.replace(":", "-"), {"type": "artifact_revision", "to": everyone,
                            "artifact_id": artifact, "media_type": "application/json", "body": {"text": artifact}})
                    target: JsonObject = {"target_from": AUTHOR, "artifact_id": "artifact:plan", "revision": 1}
                    submit(PEER, "decline", {"type": "decline", "to": everyone, **target,
                        "body": {"text": "I will not take this on."}})
                    submit(PEER, "objection", {"type": "objection", "to": everyone, **target,
                        "body": {"text": "This plan leaves no room for quiet."}})
                    submit(AUTHOR, "withdrawal", {"type": "withdrawal", "target_from": AUTHOR,
                        "artifact_id": "artifact:draft", "revision": 1})
                finally:
                    operator._stop_owned(owned)

                owned = operator._start(argv, str(initialized["origin"]))
                try:
                    operator._wait_ready(owned)
                    view = client.read(configs[LATER], reader_binary=self.reader)
                finally:
                    operator._stop_owned(owned)

                listed = client.refusals(configs[LATER], Path(str(view["view_path"])))
                rows = [civic.object_value(item) for item in table.rows(listed["refusals"])]
                self.assertEqual([row["kind"] for row in rows], ["withdrawal", "decline", "objection"])
                withdrawn, decline, objection = rows
                self.assertEqual(withdrawn["status"], "withdrawn")
                self.assertEqual(withdrawn["note"], f"withdrawn at sequence {withdrawn['sequence']}; content not shown")
                self.assertNotIn("artifact:draft", json.dumps(withdrawn))
                self.assertEqual(decline["status"], "recorded")
                self.assertEqual(decline["actor"], PEER)
                self.assertEqual(decline["text"], "I will not take this on.")
                self.assertEqual(objection["target"], {"from": AUTHOR, "artifact_id": "artifact:plan", "revision": 1})
                self.assertEqual(listed["count"], 3)


if __name__ == "__main__":
    unittest.main()
