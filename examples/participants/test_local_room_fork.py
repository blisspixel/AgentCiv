"""Fork a local room from an agentciv-archive bundle with a lineage message (issue 258)."""

from __future__ import annotations

import hashlib
import io
import json
import subprocess
import sys
import tempfile
import unittest
from contextlib import redirect_stdout
from pathlib import Path
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parent))
sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "examples" / "http-commons"))
import collaboration as civic  # noqa: E402
import encounter_client as client  # noqa: E402
import encounter_private as private  # noqa: E402
import local_encounter as operator  # noqa: E402
import walk  # noqa: E402
from test_local_room_features import WORLD, WRITER, _event, _free_port, _make_config, _save_synthetic_view  # noqa: E402

JsonObject = dict[str, object]
PARENT_WORLD = "civ:fork-parent-test"
CHILD_WORLD = "civ:fork-child-test"
FOUNDER, MEMBER = "agent:founder", "agent:member"
DISSENTER, NEWCOMER = "agent:dissenter", "agent:newcomer"
FIXTURE_BUNDLE = operator.ROOT / "conformance" / "fixtures" / "valid" / "archive-bundle.json"
STATEMENT = "We reject the founders' rule that every visit must produce a deliverable.\nThis branch keeps quiet visits."


def _tree_digest(directory: Path) -> dict[str, str]:
    return {
        path.relative_to(directory).as_posix(): hashlib.sha256(path.read_bytes()).hexdigest()
        for path in sorted(directory.rglob("*"))
        if path.is_file()
    }


def _native_root_digest(archive: Path, bundle: Path) -> JsonObject:
    completed = subprocess.run([str(archive), "root-digest", str(bundle)], capture_output=True, check=True)
    value = json.loads(completed.stdout)
    assert isinstance(value, dict)
    return value


def _credentials(state: Path) -> list[JsonObject]:
    config = json.loads((state / "host.json").read_text(encoding="utf-8"))
    rows = config["credentials"]
    assert isinstance(rows, list)
    return [civic.object_value(row) for row in rows]


class ForkInputFailureTests(unittest.TestCase):
    archive: Path

    @classmethod
    def setUpClass(cls) -> None:
        cls.archive = walk.build_rust_binaries("agentciv-archive")["agentciv-archive"]

    def test_root_digest_matches_native_output_and_bundle_bytes(self) -> None:
        summary, parent_world = operator.archive_root_digest(FIXTURE_BUNDLE, self.archive)
        self.assertEqual(summary, _native_root_digest(self.archive, FIXTURE_BUNDLE))
        self.assertEqual(summary["bundle_sha256"], hashlib.sha256(FIXTURE_BUNDLE.read_bytes()).hexdigest())
        self.assertEqual(parent_world, json.loads(FIXTURE_BUNDLE.read_text(encoding="utf-8"))["world"])

    def test_forged_or_mismatched_digests_and_bad_inputs_create_no_state(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary).resolve()
            state = root / "child"
            bundle = json.loads(FIXTURE_BUNDLE.read_text(encoding="utf-8"))
            forged = root / "forged-entry.json"
            entries = bundle["entries"]
            entries[0]["sha256"] = "0" * 64
            forged.write_text(json.dumps(bundle), encoding="utf-8")
            not_json = root / "not-json.json"
            not_json.write_bytes(b"\xff not json")
            no_world = root / "no-world.json"
            no_world.write_text(json.dumps({"entries": []}), encoding="utf-8")
            cases: list[tuple[str, dict[str, object], str]] = [
                ("forged entry digest", {"bundle": forged}, "archive_bundle_invalid"),
                ("not json", {"bundle": not_json}, "archive_bundle_invalid"),
                ("no world", {"bundle": no_world}, "archive_bundle_invalid"),
                ("missing bundle", {"bundle": root / "absent.json"}, "archive_bundle_invalid"),
                ("mismatched expected digest", {"expect_root_digest": "f" * 64}, "lineage_digest_mismatch"),
                ("malformed expected digest", {"expect_root_digest": "F" * 64}, "configuration_invalid"),
                ("same world as parent", {"world": json.loads(FIXTURE_BUNDLE.read_text(encoding="utf-8"))["world"]},
                 "fork_world_matches_parent"),
            ]
            for label, overrides, code in cases:
                with self.subTest(label):
                    with self.assertRaises(private.EncounterError) as raised:
                        operator.fork(
                            Path(str(overrides.get("bundle", FIXTURE_BUNDLE))),
                            state,
                            str(overrides.get("world", CHILD_WORLD)),
                            [DISSENTER],
                            [],
                            _free_port(),
                            expect_root_digest=(None if "expect_root_digest" not in overrides
                                else str(overrides["expect_root_digest"])),
                            host="python",
                            archive_binary=self.archive,
                        )
                    self.assertEqual(raised.exception.code, code)
                    self.assertFalse(state.exists())

    def test_invalid_statements_create_no_state(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary).resolve()
            state = root / "child"
            statements = {
                "empty": b"  \n",
                "not utf-8": b"\xff\xfe",
                "byte order mark": "﻿hello".encode("utf-8"),
                "nul": b"a\x00b",
                "too large": b"x" * (operator.MAX_STATEMENT_BYTES + 1),
            }
            for label, content in statements.items():
                with self.subTest(label):
                    path = root / "statement.txt"
                    path.write_bytes(content)
                    with self.assertRaises(private.EncounterError) as raised:
                        operator.fork(FIXTURE_BUNDLE, state, CHILD_WORLD, [DISSENTER], [], _free_port(),
                            statement=path, host="python", archive_binary=self.archive)
                    self.assertEqual(raised.exception.code, "statement_invalid")
                    self.assertFalse(state.exists())

    def test_native_tool_failures_use_fixed_codes(self) -> None:
        with patch.object(private, "find_tool", return_value=None):
            with self.assertRaises(private.EncounterError) as missing:
                operator.archive_root_digest(FIXTURE_BUNDLE)
        self.assertEqual(missing.exception.code, "archive_binary_unavailable")
        with self.assertRaises(private.EncounterError) as unstartable:
            operator.archive_root_digest(FIXTURE_BUNDLE, Path("/nonexistent/agentciv-archive"))
        self.assertEqual(unstartable.exception.code, "archive_binary_unavailable")

        native = _native_root_digest(self.archive, FIXTURE_BUNDLE)
        changed = dict(native, bundle_sha256="a" * 64)
        malformed = dict(native, extra=True)
        for label, stdout, code in (
            ("bundle replaced between reads", json.dumps(changed).encode(), "archive_bundle_changed"),
            ("unexpected summary field", json.dumps(malformed).encode(), "archive_bundle_invalid"),
            ("not json", b"[]", "archive_bundle_invalid"),
            ("wrong preimage", json.dumps(dict(native, preimage_version="other")).encode(), "archive_bundle_invalid"),
        ):
            with self.subTest(label):
                completed = subprocess.CompletedProcess([], 0, stdout, b"")
                with patch.object(subprocess, "run", return_value=completed):
                    with self.assertRaises(private.EncounterError) as raised:
                        operator.archive_root_digest(FIXTURE_BUNDLE, self.archive)
                self.assertEqual(raised.exception.code, code)

    def test_verify_lineage_rejects_forged_claims_and_missing_lineage(self) -> None:
        summary, parent_world = operator.archive_root_digest(FIXTURE_BUNDLE, self.archive)
        genuine = operator._fork_lineage(summary, parent_world, True)
        forged = dict(genuine, parent_root_digest_sha256="b" * 64)
        wrong_world = dict(genuine, parent_world="civ:somewhere-else")

        def lineage_event(lineage: JsonObject | None) -> JsonObject:
            body: JsonObject = {"text": "branch"}
            if lineage is not None:
                body["fork_lineage"] = lineage
            return _event(1, "event:lineage", "message.recorded", WRITER, {"message": {
                "protocol_version": "0.1-draft", "type": "message", "id": operator.FORK_LINEAGE_ID,
                "world": WORLD, "from": WRITER, "to": [WRITER], "body": body}})

        with tempfile.TemporaryDirectory() as temporary:
            config, _, cache = _make_config(Path(temporary).resolve())
            views = {
                "genuine": _save_synthetic_view(cache, "view-genuine.json", WRITER, [lineage_event(genuine)],
                    started="2026-12-01T00:00:00+00:00", finished="2026-12-01T00:00:01+00:00"),
                "forged": _save_synthetic_view(cache, "view-forged.json", WRITER, [lineage_event(forged)],
                    started="2026-12-01T00:00:00+00:00", finished="2026-12-01T00:00:01+00:00"),
                "wrong world": _save_synthetic_view(cache, "view-world.json", WRITER, [lineage_event(wrong_world)],
                    started="2026-12-01T00:00:00+00:00", finished="2026-12-01T00:00:01+00:00"),
                "no lineage": _save_synthetic_view(cache, "view-plain.json", WRITER, [lineage_event(None)],
                    started="2026-12-01T00:00:00+00:00", finished="2026-12-01T00:00:01+00:00"),
                "empty": _save_synthetic_view(cache, "view-empty.json", WRITER, [],
                    started="2026-12-01T00:00:00+00:00", finished="2026-12-01T00:00:01+00:00"),
            }
            verified = operator.verify_lineage(config, views["genuine"], FIXTURE_BUNDLE, self.archive)
            self.assertEqual(verified["outcome"], "verified")
            self.assertEqual(verified["branched_from"], summary["root_digest_sha256"])
            self.assertIs(verified["authority_transferred"], False)
            rendered = client.show(config, views["forged"])
            self.assertIn(f'branched from "{"b" * 64}"', rendered)
            self.assertIn("sender's claim", rendered)
            for label, code in (("forged", "lineage_digest_mismatch"), ("wrong world", "lineage_digest_mismatch"),
                                ("no lineage", "lineage_not_found"), ("empty", "lineage_not_found")):
                with self.subTest(label):
                    with self.assertRaises(private.EncounterError) as raised:
                        operator.verify_lineage(config, views[label], FIXTURE_BUNDLE, self.archive)
                    self.assertEqual(raised.exception.code, code)

            # The CLI reports the same fixed code and refuses combining verification with other show modes.
            for argv, code in (
                (["show", str(views["forged"]), "--config", str(config), "--verify-lineage", str(FIXTURE_BUNDLE),
                  "--archive-binary", str(self.archive)], "lineage_digest_mismatch"),
                (["show", str(views["genuine"]), "--config", str(config), "--verify-lineage", str(FIXTURE_BUNDLE),
                  "--since", str(views["empty"])], "configuration_invalid"),
            ):
                with self.subTest(argv=argv[-1]):
                    output = io.StringIO()
                    with patch.object(sys, "argv", ["local_encounter.py", *argv]), redirect_stdout(output):
                        self.assertEqual(operator.main(), 1)
                    failure = json.loads(output.getvalue())
                    self.assertEqual(failure["code"], code)
            output = io.StringIO()
            with patch.object(sys, "argv", ["local_encounter.py", "show", str(views["genuine"]), "--config", str(config),
                                            "--verify-lineage", str(FIXTURE_BUNDLE), "--archive-binary", str(self.archive)]), \
                    redirect_stdout(output):
                self.assertEqual(operator.main(), 0)
            self.assertEqual(json.loads(output.getvalue())["outcome"], "verified")

    def test_cli_mismatched_digest_names_safe_next_step(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            state = Path(temporary).resolve() / "child"
            output = io.StringIO()
            argv = ["local_encounter.py", "fork", "--from-bundle", str(FIXTURE_BUNDLE), "--state", str(state),
                    "--world", CHILD_WORLD, "--writer", DISSENTER, "--expect-root-digest", "e" * 64,
                    "--archive-binary", str(self.archive), "--host", "python"]
            with patch.object(sys, "argv", argv), redirect_stdout(output):
                self.assertEqual(operator.main(), 1)
            failure = json.loads(output.getvalue())
            self.assertEqual(failure["code"], "lineage_digest_mismatch")
            self.assertIn("next_step", failure)
            self.assertFalse(state.exists())


class DualHostForkTests(unittest.TestCase):
    archive: Path
    reader: Path
    host_binary: Path

    @classmethod
    def setUpClass(cls) -> None:
        binaries = walk.build_rust_binaries("agentciv-archive", "agentciv-reader", "agentciv-host")
        cls.archive = binaries["agentciv-archive"]
        cls.reader = binaries["agentciv-reader"]
        cls.host_binary = binaries["agentciv-host"]

    def _parent_bundle(self, root: Path, host: str) -> tuple[Path, Path]:
        """Run a parent room with one founder message, then export the founder's view as a bundle."""
        state = root / "parent"
        initialized = operator.initialize(state, PARENT_WORLD, [FOUNDER], [MEMBER], _free_port())
        rows = initialized["clients"]
        assert isinstance(rows, list)
        founder_config = Path(str(civic.object_value(rows[0])["config"]))
        argv = operator._host_argv(state / "host.json", host, self.host_binary if host == "rust" else None)
        owned = operator._start(argv, str(initialized["origin"]))
        try:
            operator._wait_ready(owned)
            said = client.say(founder_config, "Every visit must produce a deliverable.", reader_binary=self.reader)
            self.assertEqual(said["outcome"], "recorded")
            view = client.read(founder_config, reader_binary=self.reader)
        finally:
            operator._stop_owned(owned)
        saved = json.loads(Path(str(view["view_path"])).read_text(encoding="utf-8"))
        snapshot = saved["snapshot"]
        event_ids = [json.loads(record)["id"] for record in snapshot["records"]]
        exports = root / "exports"
        exports.mkdir()
        (exports / "snapshot.json").write_text(json.dumps(snapshot), encoding="utf-8")
        (exports / "permit.json").write_text(json.dumps(
            {"world": PARENT_WORLD, "audience": ["civ:fork-child-test"], "event_ids": event_ids}), encoding="utf-8")
        exported = subprocess.run([str(self.archive), "export", str(exports / "snapshot.json"),
            str(exports / "permit.json")], capture_output=True, check=True)
        bundle = exports / "parent-bundle.json"
        bundle.write_bytes(exported.stdout)
        return state, bundle

    def test_fork_cites_native_root_digest_and_copies_no_parent_grant_on_both_hosts(self) -> None:
        for host in ("rust", "python"):
            with self.subTest(host=host), tempfile.TemporaryDirectory(prefix="agentciv-fork-") as temporary:
                root = Path(temporary).resolve()
                parent_state, bundle = self._parent_bundle(root, host)
                parent_before = _tree_digest(parent_state)
                native = _native_root_digest(self.archive, bundle)
                statement = root / "exports" / "statement.txt"
                statement.write_text(STATEMENT, encoding="utf-8")
                child_state = root / "child"
                forked = operator.fork(bundle, child_state, CHILD_WORLD, [DISSENTER], [NEWCOMER], _free_port(),
                    statement=statement, expect_root_digest=str(native["root_digest_sha256"]), host=host,
                    host_binary=self.host_binary if host == "rust" else None, archive_binary=self.archive)

                # The parent room is byte-unchanged: fork reads only the exported bundle file.
                self.assertEqual(_tree_digest(parent_state), parent_before)
                self.assertEqual(forked["outcome"], "forked")
                self.assertEqual(forked["branched_from"], native["root_digest_sha256"])
                self.assertEqual(forked["parent_world"], PARENT_WORLD)
                self.assertIs(forked["authority_transferred"], False)
                self.assertNotIn("token", json.dumps(forked))

                # The child holds none of the parent principals' grants.
                parent_rows, child_rows = _credentials(parent_state), _credentials(child_state)
                self.assertEqual([row["principal"] for row in child_rows], [DISSENTER, NEWCOMER])
                self.assertFalse({row["token"] for row in parent_rows} & {row["token"] for row in child_rows})
                self.assertFalse({row["principal"] for row in parent_rows} & {row["principal"] for row in child_rows})
                self.assertFalse((child_state / ".seed-host.json").exists())

                rows = forked["clients"]
                assert isinstance(rows, list)
                newcomer_config = Path(str(civic.object_value(rows[1])["config"]))
                origin = str(forked["origin"])
                argv = operator._host_argv(child_state / "host.json", host, self.host_binary if host == "rust" else None)
                owned = operator._start(argv, origin)
                try:
                    operator._wait_ready(owned)
                    status, descriptor = operator._http_json("GET", f"{origin}/.well-known/agentciv", expected_origin=origin)
                    self.assertEqual(status, 200)
                    events_url = str(civic.object_value(descriptor["endpoints"])["events"])
                    founder_token = str(parent_rows[0]["token"])
                    denied, _ = operator._http_json("GET", events_url, token=founder_token, expected_origin=origin)
                    self.assertEqual(denied, 401)
                    view = client.read(newcomer_config, reader_binary=self.reader)
                finally:
                    operator._stop_owned(owned)

                # The lineage message is retrievable and its digest matches native root-digest.
                view_path = Path(str(view["view_path"]))
                records = json.loads(view_path.read_text(encoding="utf-8"))["snapshot"]["records"]
                self.assertEqual(len(records), 1)
                first = json.loads(records[0])
                self.assertEqual(first["kind"], "message.recorded")
                self.assertEqual(first["actor"], DISSENTER)
                message = first["body"]["message"]
                self.assertEqual(message["id"], operator.FORK_LINEAGE_ID)
                self.assertEqual(message["body"]["text"], STATEMENT)
                lineage = message["body"]["fork_lineage"]
                self.assertEqual(lineage["parent_root_digest_sha256"], native["root_digest_sha256"])
                self.assertEqual(lineage["parent_bundle_sha256"], native["bundle_sha256"])
                self.assertEqual(lineage["parent_record_count"], native["record_count"])
                self.assertTrue(lineage["statement_supplied"])
                self.assertIn("consent", lineage["carries"])

                rendered = client.show(newcomer_config, view_path)
                self.assertIn(f'branched from "{native["root_digest_sha256"]}"', rendered)
                verified = operator.verify_lineage(newcomer_config, view_path, bundle, self.archive)
                self.assertEqual(verified["branched_from"], native["root_digest_sha256"])

                # A different bundle does not match the child's claimed lineage.
                with self.assertRaises(private.EncounterError) as other:
                    operator.verify_lineage(newcomer_config, view_path, FIXTURE_BUNDLE, self.archive)
                self.assertEqual(other.exception.code, "lineage_digest_mismatch")

    def test_fork_without_statement_states_none_was_supplied(self) -> None:
        with tempfile.TemporaryDirectory(prefix="agentciv-fork-") as temporary:
            root = Path(temporary).resolve()
            forked = operator.fork(FIXTURE_BUNDLE, root / "child", CHILD_WORLD, [DISSENTER], [], _free_port(),
                host="python", archive_binary=self.archive)
            self.assertIs(forked["statement_supplied"], False)
            rows = forked["clients"]
            assert isinstance(rows, list)
            config = Path(str(civic.object_value(rows[0])["config"]))
            owned = operator._start(operator._host_argv(root / "child" / "host.json", "python", None), str(forked["origin"]))
            try:
                operator._wait_ready(owned)
                view = client.read(config, reader_binary=self.reader)
            finally:
                operator._stop_owned(owned)
            first = json.loads(json.loads(Path(str(view["view_path"])).read_text(encoding="utf-8"))["snapshot"]["records"][0])
            message = first["body"]["message"]
            self.assertEqual(message["to"], [DISSENTER])
            self.assertIn("No statement was supplied.", message["body"]["text"])
            self.assertIs(message["body"]["fork_lineage"]["statement_supplied"], False)

    def test_failed_lineage_submission_reports_fork_code(self) -> None:
        with tempfile.TemporaryDirectory(prefix="agentciv-fork-") as temporary:
            root = Path(temporary).resolve()
            with patch.object(operator, "_http_json", side_effect=private.EncounterError("seed_submission_failed")):
                with self.assertRaises(private.EncounterError) as raised:
                    operator.fork(FIXTURE_BUNDLE, root / "child", CHILD_WORLD, [DISSENTER], [], _free_port(),
                        host="python", archive_binary=self.archive)
            self.assertEqual(raised.exception.code, "fork_submission_failed")
            self.assertFalse((root / "child" / ".seed-host.json").exists())


if __name__ == "__main__":
    unittest.main()
