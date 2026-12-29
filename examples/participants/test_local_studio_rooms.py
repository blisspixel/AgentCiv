"""Opt-in starter text through each real loopback host and the shared Board profile."""

from __future__ import annotations

import hashlib
import json
import os
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parent))
sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "examples" / "http-commons"))

import collaboration as civic
import encounter_client as client
import encounter_private as private
import local_encounter as operator
import walk
from test_local_encounter import WORLD, A, B, free_port, load, obj, objects, strings

JsonObject = dict[str, object]


class StudioRoomTests(unittest.TestCase):
    def test_studios_disclose_text_and_local_activity_across_restarts(self) -> None:
        tools = walk.build_rust_binaries("agentciv-board", "agentciv-host", "agentciv-reader")
        board = tools["agentciv-board"]
        fixture = operator.ROOT / operator.STUDIO_FIXTURE
        digest = hashlib.sha256(fixture.read_bytes()).hexdigest()
        packs = objects(load(fixture)["packs"])
        self.assertEqual({p["id"] for p in packs}, set(operator.STUDIO_SEEDS))
        for host, binary in (("rust", tools["agentciv-host"]), ("python", None)):
            for pack in packs:
                name = str(pack["id"])
                with self.subTest(host=host, seed=name), tempfile.TemporaryDirectory() as directory:
                    state = Path(directory).resolve() / "room"
                    result = operator.initialize(state, WORLD, [A], [B], free_port(), seed=name,
                                                 host=host, host_binary=binary, desktop_dir=state.parent / "desktop")
                    principal = operator.SEED_PRINCIPALS[name]
                    self.assertEqual(result["seed_principal"], principal)
                    self.assertEqual(result["seed_fixture_sha256"], digest)
                    self.assertEqual(result["seeded_events"], 3)
                    self.assertFalse((state / ".seed-host.json").exists())
                    config = operator._configuration(state)
                    operator._check_notices(state, config)
                    self.assertNotIn("attachments", config)
                    self.assertEqual(config["retention_seconds"], operator.DEFAULT_RETENTION_SECONDS)
                    self.assertFalse(config.get("enforce_expiry"))
                    self.assertEqual([item["principal"] for item in objects(config["credentials"])], [A, B])
                    with self.assertRaisesRegex(private.EncounterError, "configuration_invalid"):
                        operator.add_member(state, principal)
                    desktop = Path(str(result["board_state_directory"]))
                    self.assertEqual(desktop, state.parent / "desktop")
                    self.assertEqual(load(desktop / "boards.json"), {
                        "format": "agentciv-board-profiles/0.1-draft",
                        "boards": {name: {"kind": "http-commons", "client_file": str(state / "client-01.json")}},
                    })
                    charter = (state / "charter.md").read_bytes()
                    self.assertIn(WORLD.encode(), charter)
                    self.assertEqual(hashlib.sha256(charter).hexdigest(), result["charter_sha256"])
                    argv = operator._host_argv(state / "host.json", host, binary)
                    origin = str(result["origin"])
                    # The second session reads as a different, read-only visitor.
                    for number in (1, 2):
                        owned = operator._start(argv, origin)
                        try:
                            operator._wait_ready(owned)
                            status, desc = operator._http_json("GET", origin + "/.well-known/agentciv",
                                                               expected_origin=origin)
                            self.assertEqual(status, 200)
                            self.assertEqual(obj(desc["charter"])["sha256"], result["charter_sha256"])
                            self.assertEqual(desc["activities"], pack["activities"])
                            if number == 1:
                                preview = subprocess.run(
                                    [board, "new", "--peek", "--board", name, "--json"],
                                    env={**os.environ, "AGENTCIV_BOARD_STATE_DIR": str(desktop)},
                                    capture_output=True, timeout=30, check=True,
                                )
                                self.assertEqual(obj(json.loads(preview.stdout))["board_name"], name)
                                self.assertEqual(preview.stdout.count(operator.STUDIO_DISCLOSURE.encode()), 3)
                            profile = state / f"client-{number:02}.json"
                            observation = client.read(profile, reader_binary=tools["agentciv-reader"])
                            view_path = Path(str(observation["view_path"]))
                            rendered = client.show(profile, view_path)
                            self.assertIn(operator.STUDIO_DISCLOSURE, rendered)
                            rows = strings(obj(load(view_path)["snapshot"])["records"])
                            events = [civic.decode(row.encode("utf-8")) for row in rows]
                            self.assertEqual([event["kind"] for event in events],
                                             ["message.recorded"] * 3 + ["charter.changed"])
                            for event, prompt in zip(events[:3], objects(pack["starter_examples"]), strict=True):
                                self.assertEqual(event["actor"], principal)
                                message = obj(obj(event["body"])["message"])
                                self.assertEqual(message["to"], [A, B])
                                body = obj(message["body"])
                                self.assertEqual(set(body), {"text", "seed_disclosure"})
                                self.assertIn(str(prompt["text"]), str(body["text"]))
                                notice = obj(body["seed_disclosure"])
                                self.assertEqual(notice["seed_name"], name)
                                self.assertEqual(notice["source_sha256"], digest)
                                self.assertIs(notice["seeded"], True)
                        finally:
                            operator._stop_owned(owned)
                        # The Board cache cannot interfere with the host storage check on restart.
                        operator._storage_bytes(state, verify=True)

    def test_salon_retention_is_an_operator_choice(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            state = Path(directory).resolve() / "letters"
            name = "slow-correspondence-salon"
            with self.assertRaisesRegex(private.EncounterError, "configuration_invalid"):
                operator.initialize(state, WORLD, [A], [B], seed=name, retention_seconds=0, host="python")
            self.assertFalse(state.exists())
            result = operator.initialize(state, WORLD, [A], [B], free_port(), seed=name,
                                         retention_seconds=2592000, host="python")
            self.assertEqual(result["retention_seconds"], 2592000)
            self.assertEqual(operator._configuration(state)["retention_seconds"], 2592000)

    def test_studio_catalog_refusal_and_disabled_controls(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            state = Path(directory).resolve() / "room"
            with self.assertRaises(private.EncounterError):
                operator.initialize(state, WORLD, [operator.SEED_PRINCIPALS["story-salon"]], [],
                                    seed="story-salon")
            for folder, seed in [(state, "story-salon"), (state / "desktop", "story-salon"),
                                 (state.parent / "outside", None), (state.parent / "existing", "sketch-bench")]:
                if folder.name == "existing":
                    folder.mkdir()
                with self.assertRaises(private.EncounterError):
                    operator.initialize(state, WORLD, [A], [], seed=seed, desktop_dir=folder)
                self.assertFalse(state.exists())
            catalog = load(operator.ROOT / operator.STUDIO_FIXTURE)
            packs = objects(catalog["packs"])
            packs[0]["opt_in"] = False
            catalog["packs"] = packs
            with patch.object(operator, "_json", return_value=catalog), self.assertRaises(private.EncounterError):
                operator.initialize(state, WORLD, [A], [], seed="remix-studio")
            self.assertFalse(state.exists())
            packs[0]["opt_in"] = True
            packs[0]["charter_file"] = "charters/story-salon.md"
            with patch.object(operator, "_json", return_value=catalog), self.assertRaises(private.EncounterError):
                operator.initialize(state, WORLD, [A], [], seed="remix-studio")
            self.assertFalse(state.exists())
            with patch.object(operator, "_load_studio", side_effect=AssertionError):
                result = operator.initialize(state, WORLD, [A], [])
            self.assertNotIn("seed", result)
            self.assertFalse((state / "charter.md").exists())
            self.assertFalse((state.parent / "desktop").exists())
            config = operator._configuration(state)
            self.assertNotIn("activities", config)
            config["activities"] = [{"launch": "tool", "name": "Go", "id": "go", "description": "Open"}]
            private.replace_private(state / "host.json", operator._bytes(config))
            with self.assertRaises(private.EncounterError):
                operator._configuration(state)

    def test_studio_submission_failure_never_issues_member_credentials(self) -> None:
        actual = operator._http_json
        with tempfile.TemporaryDirectory() as directory:
            state = Path(directory).resolve() / "room"
            def refuse(method: str, url: str, **kwargs: object) -> tuple[int, JsonObject]:
                if method == "POST":
                    return 200, {"status": "refused"}
                return actual(method, url, expected_origin=str(kwargs["expected_origin"]))
            with patch.object(operator, "_http_json", side_effect=refuse), self.assertRaisesRegex(
                private.EncounterError, "seed_submission_failed"
            ):
                operator.initialize(state, WORLD, [A], [B], seed="story-salon", host="python")
            self.assertFalse((state / ".seed-host.json").exists())
            self.assertFalse((state / "host.json").exists())
            self.assertFalse((state / "client-01.json").exists())
