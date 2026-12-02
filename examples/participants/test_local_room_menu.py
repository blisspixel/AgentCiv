"""Opt-in disclosed first-connection menu seed for the local room (issue 177)."""

from __future__ import annotations

import copy
import hashlib
import json
import sys
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parent))
sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "examples" / "http-commons"))
import collaboration as civic  # noqa: E402
import encounter_client as client  # noqa: E402
import encounter_private as private  # noqa: E402
import local_encounter as operator  # noqa: E402
import walk  # noqa: E402
from test_local_room_features import _free_port  # noqa: E402

JsonObject = dict[str, object]
WORLD = "civ:first-connection-menu-test"
WRITER, READER = "agent:menu-writer", "agent:menu-reader"


class MenuFixtureTests(unittest.TestCase):
    def test_fixture_lists_several_options_with_none_and_labeled_suggestion(self) -> None:
        fixture = operator._load_menu_fixture()
        raw_options = fixture["options"]
        assert isinstance(raw_options, list)
        options = [civic.object_value(item) for item in raw_options]
        ids = [item["id"] for item in options]
        self.assertGreater(len(ids), 1)
        self.assertIn("none", ids)
        self.assertEqual(ids, ["numinous", "fragr", "participant_proposal", "none"])
        suggestion = options[0]
        self.assertEqual(suggestion["label"], "operator_suggestion")
        self.assertEqual(suggestion["label_text"], operator.MENU_SUGGESTION_TEXT)
        self.assertTrue(all(item["status"] == "no_connection_operated" for item in options))
        self.assertTrue(all(item["label"] == "listed_option" for item in options[1:]))
        text = operator._menu_text(fixture)
        self.assertIn("numinous (Operator suggestion, not a requirement)", text)
        self.assertIn("none (Listed option)", text)
        self.assertIn("not a participant-originated choice", text)

    def test_invalid_fixtures_fail_with_fixed_codes(self) -> None:
        original = json.loads(operator.MENU_FIXTURE.read_text(encoding="utf-8"))

        def mutated(change: str) -> JsonObject:
            value: JsonObject = copy.deepcopy(original)
            options = value["options"]
            assert isinstance(options, list)
            if change == "no none":
                value["options"] = [item for item in options if item["id"] != "none"]
            elif change == "one option":
                value["options"] = [options[-1]]
            elif change == "unlabeled suggestion":
                options[0]["label"] = "listed_option"
                options[0]["label_text"] = "Listed option"
            elif change == "label text without label":
                options[1]["label_text"] = operator.MENU_SUGGESTION_TEXT
            elif change == "operated connection":
                options[1]["status"] = "connected"
            elif change == "duplicate id":
                options[1]["id"] = "numinous"
            elif change == "extra field":
                options[2]["grant"] = True
            elif change == "wrong format":
                value["format"] = "other"
            elif change == "empty disclosure":
                value["disclosure"] = ""
            return value

        for change in ("no none", "one option", "unlabeled suggestion", "label text without label",
                       "operated connection", "duplicate id", "extra field", "wrong format", "empty disclosure"):
            with self.subTest(change), tempfile.TemporaryDirectory() as temporary:
                path = Path(temporary) / "menu.json"
                path.write_text(json.dumps(mutated(change)), encoding="utf-8")
                with patch.object(operator, "MENU_FIXTURE", path):
                    with self.assertRaises(private.EncounterError) as raised:
                        operator._load_menu_fixture()
                self.assertEqual(raised.exception.code, "seed_fixture_invalid")
        with tempfile.TemporaryDirectory() as temporary:
            broken = Path(temporary) / "broken.json"
            broken.write_bytes(b"{not json")
            with patch.object(operator, "MENU_FIXTURE", broken), self.assertRaises(private.EncounterError) as raised:
                operator._load_menu_fixture()
            self.assertEqual(raised.exception.code, "seed_fixture_invalid")
            with patch.object(operator, "MENU_FIXTURE", Path(temporary) / "absent.json"), \
                    self.assertRaises(private.EncounterError) as missing:
                operator._load_menu_fixture()
            self.assertEqual(missing.exception.code, "seed_fixture_unavailable")

    def test_invalid_fixture_seeds_nothing_and_principal_conflict_is_refused(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary).resolve()
            broken = root / "broken.json"
            broken.write_bytes(b"[]")
            with patch.object(operator, "MENU_FIXTURE", broken), self.assertRaises(private.EncounterError) as raised:
                operator.initialize(root / "room", WORLD, [WRITER], [READER], _free_port(),
                    seed="first-connection-menu", host="python")
            self.assertEqual(raised.exception.code, "seed_fixture_invalid")
            self.assertFalse((root / "room" / ".seed-host.json").exists())
            self.assertFalse((root / "room" / "host.json").exists())
            with self.assertRaises(private.EncounterError) as conflict:
                operator.initialize(root / "conflict", WORLD, [operator.MENU_SEED_PRINCIPAL], [READER], _free_port(),
                    seed="first-connection-menu", host="python")
            self.assertEqual(conflict.exception.code, "configuration_invalid")


class DualHostMenuSeedTests(unittest.TestCase):
    reader: Path
    host_binary: Path

    @classmethod
    def setUpClass(cls) -> None:
        binaries = walk.build_rust_binaries("agentciv-reader", "agentciv-host")
        cls.reader = binaries["agentciv-reader"]
        cls.host_binary = binaries["agentciv-host"]

    def test_menu_seed_posts_one_disclosed_message_and_none_survives_restart(self) -> None:
        for host in ("rust", "python"):
            with self.subTest(host=host), tempfile.TemporaryDirectory(prefix="agentciv-menu-") as temporary:
                state = Path(temporary).resolve() / "room"
                binary = self.host_binary if host == "rust" else None
                initialized = operator.initialize(state, WORLD, [WRITER], [READER], _free_port(),
                    seed="first-connection-menu", host=host, host_binary=binary)
                self.assertEqual(initialized["seed"], "first-connection-menu")
                self.assertEqual(initialized["seed_principal"], operator.MENU_SEED_PRINCIPAL)
                self.assertEqual(initialized["seeded_events"], 1)
                fixture_sha = hashlib.sha256(operator.MENU_FIXTURE.read_bytes()).hexdigest()
                self.assertEqual(initialized["seed_fixture_sha256"], fixture_sha)
                self.assertIn("operator suggestion, not a requirement", str(initialized["seed_disclosure"]))
                host_config = json.loads((state / "host.json").read_text(encoding="utf-8"))
                self.assertEqual([row["principal"] for row in host_config["credentials"]], [WRITER, READER])
                self.assertFalse((state / ".seed-host.json").exists())

                clients = initialized["clients"]
                assert isinstance(clients, list)
                rows = [civic.object_value(item) for item in clients]
                writer_config, reader_config = (Path(str(row["config"])) for row in rows)
                argv = operator._host_argv(state / "host.json", host, binary)
                for session in ("first", "after restart"):
                    owned = operator._start(argv, str(initialized["origin"]))
                    try:
                        operator._wait_ready(owned)
                        view = client.read(reader_config, reader_binary=self.reader)
                        if session == "first":
                            said = client.say(writer_config, "none, for now", reader_binary=self.reader)
                            self.assertEqual(said["outcome"], "recorded")
                    finally:
                        operator._stop_owned(owned)
                    with self.subTest(session=session):
                        records = json.loads(Path(str(view["view_path"])).read_text(encoding="utf-8"))["snapshot"]["records"]
                        self.assertEqual(len(records), 1 if session == "first" else 2)
                        self.assertIn("Operator suggestion, not a requirement", records[0])
                        seeded = json.loads(records[0])
                        self.assertEqual(seeded["actor"], operator.MENU_SEED_PRINCIPAL)
                        body = seeded["body"]["message"]["body"]
                        self.assertEqual(body["seed_disclosure"]["operator_attribution"], "maintainer-run")
                        self.assertEqual(body["seed_disclosure"]["source_sha256"], fixture_sha)
                        menu_ids = [item["id"] for item in body["first_connection_menu"]["options"]]
                        self.assertIn("none", menu_ids)
                        rendered = client.show(reader_config, Path(str(view["view_path"])))
                        self.assertIn("Operator suggestion, not a requirement", rendered)
                        if session != "first":
                            self.assertIn("none, for now", rendered)


if __name__ == "__main__":
    unittest.main()
