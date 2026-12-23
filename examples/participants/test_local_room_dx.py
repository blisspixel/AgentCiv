"""Tests for local room client diagnostics, safe next steps, and roster warnings."""

from __future__ import annotations

import ast
import io
import json
import re
import sys
import tempfile
import unittest
from contextlib import redirect_stderr
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parent))
sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "examples" / "http-commons"))
import encounter_client as client  # noqa: E402
import encounter_private as private  # noqa: E402
import encounter_request as requests  # noqa: E402
import local_encounter as operator  # noqa: E402

JsonObject = dict[str, object]
WORLD = "civ:local-room-dx-test"
WRITER = "agent:writer"
READER = "agent:reader"


def _make_config(root: Path, *, members: list[str] | None = None) -> tuple[Path, JsonObject]:
    state = root / "private"
    private.create_directory(state)
    cache = state / "cache"
    private.create_directory(cache)
    value: JsonObject = {
        "format": client.CONFIG_FORMAT,
        "origin": "http://127.0.0.1:8787",
        "world": WORLD,
        "principal": WRITER,
        "token": "synthetic-fixture-credential-0123456789",
        "payload_bytes": 16384,
        "cache_directory": str(cache),
        "private_cache_permission": client.CACHE_PERMISSION,
    }
    if members is not None:
        value["members"] = members
    path = state / "client.json"
    private.write_new(path, json.dumps(value).encode("utf-8"))
    return path, value


class LocalRoomBudgetDiagnosticTests(unittest.TestCase):
    def test_reader_budget_codes_map_to_room_exceeds_client_budget(self) -> None:
        cases = (
            ("page_limit", "max_pages", 32),
            ("event_limit", "max_events", 2048),
            ("response_limit", "max_response_bytes", 262144),
            ("record_limit", "max_record_bytes", 16000),
            ("total_byte_limit", "max_total_bytes", 4194304),
        )
        for native_code, expected_limit, expected_value in cases:
            with self.subTest(native_code=native_code):
                stderr = json.dumps({"outcome": "failed", "code": native_code}).encode("utf-8")
                fake = SimpleNamespace(returncode=1, stdout=b"", stderr=stderr)
                with patch("subprocess.run", return_value=fake), self.assertRaises(client.BudgetExceededError) as caught:
                    client._process(Path("/bin/true"), "read", Path("reader.json"))
                error = caught.exception
                self.assertEqual(error.code, "room_exceeds_client_budget")
                self.assertEqual(error.limit, expected_limit)
                self.assertEqual(error.configured_value, expected_value)
                formatted = client.format_error(error)
                self.assertEqual(formatted["outcome"], "failed")
                self.assertEqual(formatted["code"], "room_exceeds_client_budget")
                self.assertEqual(formatted["limit"], expected_limit)
                self.assertEqual(formatted["configured_value"], expected_value)
                self.assertIn(expected_limit, str(formatted["title"]))
                self.assertIn(str(expected_value), str(formatted["title"]))
                self.assertEqual(formatted["next_step"], client.SAFE_NEXT_STEPS["room_exceeds_client_budget"])

    def test_oversized_stdout_reports_max_output_budget(self) -> None:
        oversized = b"x" * (client.MAX_OUTPUT + 1)
        for returncode in (0, 1):
            with self.subTest(returncode=returncode):
                fake = SimpleNamespace(returncode=returncode, stdout=oversized, stderr=b"")
                with patch("subprocess.run", return_value=fake), self.assertRaises(client.BudgetExceededError) as caught:
                    client._process(Path("/bin/true"), "read", Path("reader.json"))
                self.assertEqual(caught.exception.code, "room_exceeds_client_budget")
                self.assertEqual(caught.exception.limit, "max_output")
                self.assertEqual(caught.exception.configured_value, client.MAX_OUTPUT)

    def test_existing_infrastructure_codes_do_not_regress(self) -> None:
        for native_code, expected in (
            ("transport_failed", "host_unreachable"),
            ("deadline_exceeded", "host_read_timeout"),
            ("prefix_changed", "prefix_changed"),
            ("unclassified_error", "reader_failed"),
        ):
            with self.subTest(native_code=native_code):
                stderr = json.dumps({"outcome": "failed", "code": native_code}).encode("utf-8")
                fake = SimpleNamespace(returncode=1, stdout=b"", stderr=stderr)
                with patch("subprocess.run", return_value=fake), self.assertRaises(private.EncounterError) as caught:
                    client._process(Path("/bin/true"), "read", Path("reader.json"))
                self.assertEqual(caught.exception.code, expected)
                self.assertNotIsInstance(caught.exception, client.BudgetExceededError)

    def test_cli_outputs_budget_fields_and_next_step(self) -> None:
        error = client.BudgetExceededError("max_events", 2048)
        with patch.object(sys, "argv", ["local_encounter.py", "read", "--config", "client.json"]), \
                patch.object(client, "read", side_effect=error), patch("builtins.print") as printed:
            self.assertEqual(operator.main(), 1)
            payload = json.loads(printed.call_args.args[0])
            self.assertEqual(payload["outcome"], "failed")
            self.assertEqual(payload["code"], "room_exceeds_client_budget")
            self.assertEqual(payload["limit"], "max_events")
            self.assertEqual(payload["configured_value"], 2048)
            self.assertIn("next_step", payload)


class LocalRoomSafeNextStepTests(unittest.TestCase):
    def test_missing_saved_view_diagnosis_is_private_and_precedes_any_dispatch(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            config, settings = _make_config(Path(temporary).resolve())
            cache = Path(str(settings["cache_directory"]))
            view = str(cache / "view-private-typo.json")
            binary = ["--reader-binary", str(Path(__file__).resolve())]
            for args in (
                ["show", view], ["refusals", view], ["offers", view, *binary],
                ["sync", "--previous", view, *binary], ["sync", "--previous", view, "--python-reader"],
                ["changes", view, "--previous", view, *binary],
                ["say", "--text", "private-message", "--to", READER, "--basis", view, *binary],
            ):
                with self.subTest(command=args[0]), \
                        patch.object(sys, "argv", ["local_encounter.py", *args, "--config", str(config)]), \
                        patch("local_participant.exchange") as exchange, patch("builtins.print") as printed:
                    self.assertEqual(operator.main(), 1)
                    exchange.assert_not_called()
                    payload = json.loads(printed.call_args.args[0])
                    self.assertEqual(payload["code"], "saved_view_missing")
                    self.assertEqual(payload, {"outcome": "failed", "code": "saved_view_missing",
                                               "next_step": client.SAFE_NEXT_STEPS["saved_view_missing"]})
                    for secret in (view, "private-typo", "private-message", str(settings["token"])):
                        self.assertNotIn(secret, printed.call_args.args[0])
            self.assertFalse(list(cache.glob("journal-*")))
            self.assertFalse(Path(view).exists())

    def test_missing_view_preserves_unsafe_file_and_parent_errors(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            config, settings = _make_config(Path(temporary).resolve())
            cache = Path(str(settings["cache_directory"]))
            absent = cache / "view-missing.json"
            with self.assertRaisesRegex(private.EncounterError, "private_file_invalid"):
                private.read_bounded(absent, 100)
            with self.assertRaisesRegex(private.EncounterError, "private_directory_invalid"):
                client._saved_view_bytes(cache / "absent" / "view-a.json")
            with self.assertRaisesRegex(private.EncounterError, "private_file_invalid"):
                client.show(config, cache)
            with patch.object(private, "_permissions", side_effect=private.EncounterError("private_permissions_invalid")), \
                    self.assertRaisesRegex(private.EncounterError, "private_permissions_invalid"):
                client._saved_view_bytes(absent)
            if sys.platform != "win32":
                link = cache / "view-link.json"
                link.symlink_to(absent)
                with self.assertRaisesRegex(private.EncounterError, "private_path_link"):
                    client.show(config, link)
                private.write_new(absent, b"{}")
                absent.chmod(0o644)
                with self.assertRaisesRegex(private.EncounterError, "private_permissions_invalid"):
                    client.show(config, absent)

    def test_missing_config_before_parent_permissions_without_disclosing_paths(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary).resolve()
            config, _ = _make_config(root)
            for directory in (config.parent, root, root / "absent"):
                missing = directory / "private-name-03.json"
                with self.subTest(directory=directory), \
                        patch.object(sys, "argv", ["local_encounter.py", "read", "--config", str(missing)]), \
                        patch.object(private, "_permissions", side_effect=AssertionError("checked absent file")), \
                        patch.object(client, "_binary", side_effect=AssertionError("launched reader")), \
                        patch("builtins.print") as printed:
                    self.assertEqual(operator.main(), 1)
                    self.assertEqual(json.loads(printed.call_args.args[0]), {
                        "outcome": "failed", "code": "client_configuration_missing",
                        "next_step": client.SAFE_NEXT_STEPS["client_configuration_missing"],
                    })
                    self.assertFalse(missing.exists())

    def test_inspector_distinguishes_missing_config_from_missing_journal(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            config, _ = _make_config(Path(temporary).resolve())
            missing = config.with_name("missing.json")
            with self.assertRaisesRegex(private.EncounterError, "client_configuration_missing"):
                requests.inspect(missing, missing, missing)
            with self.assertRaisesRegex(private.EncounterError, "private_file_invalid"):
                requests.inspect(config, missing, missing)

    def test_config_preflight_preserves_path_and_permission_failures(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary).resolve()
            config, _ = _make_config(root)
            with patch.object(private, "_path", return_value=config), \
                    patch.object(Path, "lstat", side_effect=PermissionError), \
                    self.assertRaisesRegex(private.EncounterError, "private_path_invalid"):
                client.read(config)
            with self.assertRaisesRegex(private.EncounterError, "private_path_invalid"):
                client.read(Path("relative-missing.json"))
            with self.assertRaisesRegex(private.EncounterError, "private_path_in_checkout"):
                client.read(operator.ROOT / "missing-config.json")
            with patch.object(private, "_permissions", side_effect=private.EncounterError("private_permissions_invalid")), \
                    self.assertRaisesRegex(private.EncounterError, "private_permissions_invalid"):
                client.read(config)
            if sys.platform != "win32":
                link = root / "dangling"
                link.symlink_to(root / "absent")
                with self.assertRaisesRegex(private.EncounterError, "private_path_link"):
                    client.read(link)

    STABLE_CODES = (
        "saved_view_missing",
        "client_configuration_missing",
        "host_unreachable",
        "host_read_timeout",
        "reader_binary_not_found",
        "private_path_exists",
        "private_lock_unavailable",
        "room_exceeds_client_budget",
        "reader_failed",
        "host_binary_unavailable",
    )

    def test_every_stable_code_has_a_safe_next_step_in_cli_and_docs(self) -> None:
        guide = (operator.ROOT / "docs" / "LOCAL_ENCOUNTER.md").read_text(encoding="utf-8")
        self.assertIn("Do not issue a new `say` id under uncertainty; preserve the request journal", guide)
        for code in self.STABLE_CODES:
            with self.subTest(code=code):
                self.assertIn(f"`{code}`", guide)
                error: private.EncounterError = (
                    client.BudgetExceededError("max_events", 2048)
                    if code == "room_exceeds_client_budget"
                    else private.EncounterError(code)
                )
                with patch.object(sys, "argv", ["local_encounter.py", "read", "--config", "client.json"]), \
                        patch.object(client, "read", side_effect=error), patch("builtins.print") as printed:
                    self.assertEqual(operator.main(), 1)
                    payload = json.loads(printed.call_args.args[0])
                    self.assertEqual(payload["outcome"], "failed")
                    self.assertEqual(payload["code"], code)
                    self.assertEqual(payload["next_step"], client.SAFE_NEXT_STEPS[code])


WRAPPER_SOURCES = ("local_encounter.py", "encounter_client.py", "encounter_private.py", "encounter_reader.py",
    "encounter_request.py", "encounter_return.py")
ERROR_CONSTRUCTORS = ("EncounterError", "BudgetExceededError")
# Non-literal codes reach EncounterError only through these expressions; each is covered below.
DYNAMIC_CODE_SOURCES = {"code", "error.code", "str(diagnostic['code'])"}
GUIDE_ITEM = re.compile(r"^- `([a-z_]+)`: (.+)$")


def _emitted_codes() -> tuple[set[str], set[str]]:
    """Return literal failure codes in the wrapper sources and the non-literal code expressions."""
    literal: set[str] = set()
    dynamic: set[str] = set()
    for name in WRAPPER_SOURCES:
        tree = ast.parse((Path(operator.__file__).parent / name).read_text(encoding="utf-8"))
        for node in ast.walk(tree):
            if not isinstance(node, ast.Call):
                continue
            func = node.func
            called = func.attr if isinstance(func, ast.Attribute) else func.id if isinstance(func, ast.Name) else ""
            if called == "BudgetExceededError":
                literal.add("room_exceeds_client_budget")
            elif called == "EncounterError" and node.args:
                first = node.args[0]
                if isinstance(first, ast.Constant) and isinstance(first.value, str):
                    literal.add(first.value)
                else:
                    dynamic.add(ast.unparse(first))
            elif called == "_read_input" and len(node.args) == 3:
                code = node.args[2]
                if isinstance(code, ast.Constant) and isinstance(code.value, str):
                    literal.add(code.value)
    return literal, dynamic


def _guide_items() -> dict[str, list[str]]:
    items: dict[str, list[str]] = {}
    guide = (operator.ROOT / "docs" / "LOCAL_ENCOUNTER.md").read_text(encoding="utf-8")
    for line in guide.splitlines():
        match = GUIDE_ITEM.match(line)
        if match is not None:
            items.setdefault(match.group(1), []).append(match.group(2))
    return items


class FailureCodeCatalogTests(unittest.TestCase):
    """Every failure code the wrapper can print is documented with the same safe next step."""

    def test_every_emitted_code_has_exactly_one_next_step(self) -> None:
        literal, dynamic = _emitted_codes()
        self.assertEqual(dynamic, DYNAMIC_CODE_SOURCES)
        emitted = literal | set(client.READER_PASSTHROUGH_CODES) | set(client.OFFER_PAGE_CODES) | {"local_operation_failed"}
        self.assertEqual(sorted(emitted - set(client.SAFE_NEXT_STEPS)), [], "emitted code without a next step")
        self.assertEqual(sorted(set(client.SAFE_NEXT_STEPS) - emitted), [], "next step for a code nothing emits")
        for code, step in client.SAFE_NEXT_STEPS.items():
            with self.subTest(code=code):
                self.assertTrue(step.endswith("."))
                self.assertTrue(step.isascii())

    def test_guide_lists_every_code_once_with_the_same_next_step(self) -> None:
        items = _guide_items()
        for code, step in client.SAFE_NEXT_STEPS.items():
            with self.subTest(code=code):
                self.assertEqual(len(items.get(code, [])), 1, "code must be listed exactly once in the guide")
                documented = items[code][0].replace("`", "")
                self.assertEqual(documented, step[0].lower() + step[1:])

    def test_guide_reference_lists_no_unknown_codes(self) -> None:
        guide = (operator.ROOT / "docs" / "LOCAL_ENCOUNTER.md").read_text(encoding="utf-8")
        reference = guide.split("## Failure code reference", 1)[1]
        for line in reference.splitlines():
            match = GUIDE_ITEM.match(line)
            if match is not None:
                with self.subTest(code=match.group(1)):
                    self.assertIn(match.group(1), client.SAFE_NEXT_STEPS)

    def test_every_failure_printed_by_the_cli_carries_its_next_step(self) -> None:
        for code in client.SAFE_NEXT_STEPS:
            error: private.EncounterError = (
                client.BudgetExceededError("max_events", 2048)
                if code == "room_exceeds_client_budget"
                else private.EncounterError(code)
            )
            with self.subTest(code=code), \
                    patch.object(sys, "argv", ["local_encounter.py", "read", "--config", "client.json"]), \
                    patch.object(client, "read", side_effect=error), patch("builtins.print") as printed:
                self.assertEqual(operator.main(), 1)
                payload = json.loads(printed.call_args.args[0])
                self.assertEqual((payload["outcome"], payload["code"]), ("failed", code))
                self.assertEqual(payload["next_step"], client.SAFE_NEXT_STEPS[code])

    def test_unexpected_local_failure_carries_a_next_step(self) -> None:
        for failure in (OSError("private detail"), ValueError("private detail"), RecursionError()):
            with self.subTest(failure=type(failure).__name__), \
                    patch.object(sys, "argv", ["local_encounter.py", "read", "--config", "client.json"]), \
                    patch.object(client, "read", side_effect=failure), patch("builtins.print") as printed:
                self.assertEqual(operator.main(), 1)
                payload = json.loads(printed.call_args.args[0])
                self.assertEqual(payload, {"outcome": "failed", "code": "local_operation_failed",
                    "next_step": client.SAFE_NEXT_STEPS["local_operation_failed"]})
                self.assertNotIn("private detail", printed.call_args.args[0])

    def test_serve_without_a_host_binary_names_the_code_and_next_step(self) -> None:
        with tempfile.TemporaryDirectory(prefix="agentciv-dx-serve-") as temporary:
            state = Path(temporary).resolve() / "room"
            operator.initialize(state, WORLD, [WRITER], [READER], 8787)
            with patch.object(sys, "argv", ["local_encounter.py", "serve", "--state", str(state)]), \
                    patch.object(private, "find_tool", return_value=None) as found, \
                    patch.object(operator, "_start") as started, patch("builtins.print") as printed:
                self.assertEqual(operator.main(), 1)
            found.assert_called_once_with("agentciv-host")
            started.assert_not_called()
            payload = json.loads(printed.call_args.args[0])
            self.assertEqual(payload, {"outcome": "failed", "code": "host_binary_unavailable",
                "next_step": client.SAFE_NEXT_STEPS["host_binary_unavailable"]})
            self.assertIn("--host-binary", payload["next_step"])

    def test_reader_passthrough_codes_keep_their_names_and_next_steps(self) -> None:
        for code in client.READER_PASSTHROUGH_CODES:
            completed = SimpleNamespace(returncode=1, stdout=b"",
                stderr=json.dumps({"outcome": "failed", "code": code}).encode("utf-8"))
            with self.subTest(code=code), patch("subprocess.run", return_value=completed), \
                    self.assertRaises(private.EncounterError) as caught:
                client._process(Path("agentciv-reader"), "read", Path("request.json"))
            self.assertEqual(caught.exception.code, code)
            self.assertEqual(client.format_error(caught.exception)["next_step"], client.SAFE_NEXT_STEPS[code])
        for code in client.OFFER_PAGE_CODES:
            completed = SimpleNamespace(returncode=1, stdout=b"",
                stderr=json.dumps({"outcome": "failed", "code": code}).encode("utf-8"))
            with self.subTest(code=code), patch("subprocess.run", return_value=completed), \
                    self.assertRaises(private.EncounterError) as caught:
                client._process(Path("agentciv-reader"), "offers-page", Path("view.json"))
            self.assertEqual(caught.exception.code, code)
        unknown = SimpleNamespace(returncode=1, stdout=b"",
            stderr=json.dumps({"outcome": "failed", "code": "invented_code"}).encode("utf-8"))
        with patch("subprocess.run", return_value=unknown), \
                self.assertRaises(private.EncounterError) as caught:
            client._process(Path("agentciv-reader"), "read", Path("request.json"))
        self.assertEqual(caught.exception.code, "reader_failed")


class SayRosterWarningTests(unittest.TestCase):
    def test_say_warns_on_unknown_recipient_when_roster_present_without_rewriting(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            config_path, _ = _make_config(Path(temporary).resolve(), members=[WRITER, READER])
            captured_raw: list[bytes] = []

            def fake_publish(settings: JsonObject, raw: bytes, basis: Path | None, reader_binary: Path | None) -> JsonObject:
                captured_raw.append(raw)
                return {"outcome": "recorded", "world": WORLD, "principal": WRITER, "record_id": "message:test"}

            stderr_buf = io.StringIO()
            with patch.object(client, "_publish", side_effect=fake_publish), redirect_stderr(stderr_buf):
                result = client.say(config_path, "hello", to=["agent:readr"])

            stderr_text = stderr_buf.getvalue()
            self.assertIn("agent:readr", stderr_text)
            self.assertIn(WRITER, stderr_text)
            self.assertIn(READER, stderr_text)
            warnings = result.get("warnings")
            self.assertIsInstance(warnings, list)
            assert isinstance(warnings, list)
            self.assertEqual(len(warnings), 1)
            self.assertIn("agent:readr", str(warnings[0]))
            self.assertIn(READER, str(warnings[0]))
            sent = json.loads(captured_raw[0].decode("utf-8"))
            self.assertEqual(sent["to"], ["agent:readr"])

    def test_say_does_not_warn_for_valid_roster_or_self_addressing(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            config_path, _ = _make_config(Path(temporary).resolve(), members=[WRITER, READER])
            for recipients in (None, [READER], [WRITER], [WRITER, READER]):
                with self.subTest(recipients=recipients):
                    stderr_buf = io.StringIO()
                    with patch.object(client, "_publish", return_value={"outcome": "recorded"}), redirect_stderr(stderr_buf):
                        result = client.say(config_path, "hello", to=recipients)
                    self.assertEqual(stderr_buf.getvalue(), "")
                    self.assertNotIn("warnings", result)

    def test_say_does_not_invent_roster_check_for_rooms_without_members(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            config_path, _ = _make_config(Path(temporary).resolve(), members=None)
            stderr_buf = io.StringIO()
            with patch.object(client, "_publish", return_value={"outcome": "recorded"}), redirect_stderr(stderr_buf):
                result = client.say(config_path, "hello", to=["agent:any-peer"])
            self.assertEqual(stderr_buf.getvalue(), "")
            self.assertNotIn("warnings", result)

    def test_say_without_roster_requires_to_before_publish(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            config_path, _ = _make_config(Path(temporary).resolve(), members=None)
            with patch.object(client, "_publish") as publish, self.assertRaises(private.EncounterError) as caught:
                client.say(config_path, "hello")
            self.assertEqual(caught.exception.code, "invalid_recipient")
            publish.assert_not_called()

    def test_say_never_echoes_bearer_token_in_roster_warning(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            config_path, settings = _make_config(Path(temporary).resolve(), members=[WRITER, READER])
            token = str(settings["token"])
            stderr_buf = io.StringIO()
            with redirect_stderr(stderr_buf), self.assertRaises(private.EncounterError) as caught:
                client.say(config_path, "hello", to=[token])
            self.assertEqual(caught.exception.code, "invalid_authored_record")
            self.assertEqual(caught.exception.field, "credential")
            self.assertNotIn(token, stderr_buf.getvalue())


class NoticeAndStatusTests(unittest.TestCase):
    def test_notice_rejects_past_impossible_and_short_endings_without_writing(self) -> None:
        from datetime import UTC, datetime, timedelta
        with tempfile.TemporaryDirectory() as temporary:
            state = Path(temporary).resolve() / "room"
            operator.initialize(state, WORLD, [WRITER], [READER], 8791)
            config = state / "host.json"
            initial = config.read_bytes()
            past = (datetime.now(UTC) - timedelta(days=1)).strftime("%Y-%m-%dT%H:%M:%SZ")
            soon = (datetime.now(UTC) + timedelta(days=2)).strftime("%Y-%m-%dT%H:%M:%SZ")
            refused = (
                (past, None),
                ("2027-02-30T00:00:00Z", None),
                ("2027-06-01T25:00:00Z", None),
                (soon, None),
                ("2027-02-30T00:00:00Z", "calendar"),
            )
            for planned_end, basis in refused:
                with self.subTest(planned_end=planned_end, basis=basis):
                    with self.assertRaises(private.EncounterError) as caught:
                        operator.notice(state, planned_end=planned_end, short_notice_basis=basis)
                    self.assertEqual(caught.exception.code, "configuration_invalid")
                    self.assertEqual(config.read_bytes(), initial)
            far = (datetime.now(UTC) + timedelta(days=31)).strftime("%Y-%m-%dT%H:%M:%SZ")
            recorded = operator.notice(state, planned_end=far)
            self.assertEqual(recorded["outcome"], "notice_configured")
            stored = json.loads(config.read_bytes())
            ending = stored["planned_ending"]
            assert isinstance(ending, dict)
            self.assertEqual(ending["planned_end"], far)
            self.assertIsNone(ending["short_notice_basis"])
            operator.notice(state, planned_end=soon, short_notice_basis="Venue closes.")
            stored = json.loads(config.read_bytes())
            ending = stored["planned_ending"]
            assert isinstance(ending, dict)
            self.assertEqual(ending["planned_end"], soon)
            self.assertEqual(ending["short_notice_basis"], "Venue closes.")

    def test_status_reports_basis_and_copies_live_ending_fields(self) -> None:
        from datetime import UTC, datetime, timedelta
        with tempfile.TemporaryDirectory() as temporary:
            state = Path(temporary).resolve() / "room"
            operator.initialize(state, WORLD, [WRITER], [READER], 8792)
            soon = (datetime.now(UTC) + timedelta(days=2)).strftime("%Y-%m-%dT%H:%M:%SZ")
            operator.notice(state, planned_end=soon, short_notice_basis="Venue closes.")
            offline = operator.status(state)
            notices = offline["notices_configured"]
            assert isinstance(notices, dict)
            self.assertEqual(notices["planned_ending"], soon)
            self.assertEqual(notices["short_notice_basis"], "Venue closes.")
            descriptor = {
                "id": WORLD,
                "capabilities": ["world.ending"],
                "ending": {
                    "planned_end": soon,
                    "noticed_at": "2026-12-16T00:00:00Z",
                    "short_notice_basis": "Venue closes.",
                    "version": 1,
                    "extra": {"ignored": True},
                },
                "endpoints": {},
            }
            raw = json.dumps(descriptor).encode("utf-8")
            with patch.object(operator, "_http_raw", return_value=(200, {}, raw)):
                report = operator.status(state, check_live=True)
            live = report["live"]
            assert isinstance(live, dict)
            self.assertEqual(live["ending"], {
                "planned_end": soon,
                "noticed_at": "2026-12-16T00:00:00Z",
                "short_notice_basis": "Venue closes.",
                "version": 1,
            })
            malformed = dict(descriptor)
            malformed["ending"] = {"planned_end": soon, "version": True}
            raw = json.dumps(malformed).encode("utf-8")
            with patch.object(operator, "_http_raw", return_value=(200, {}, raw)):
                report = operator.status(state, check_live=True)
            live = report["live"]
            assert isinstance(live, dict)
            self.assertNotIn("ending", live)

    def test_host_start_failed_names_notice_when_the_detail_is_a_planned_ending(self) -> None:
        ordinary = client.format_error(private.EncounterError("host_start_failed"))
        self.assertEqual(ordinary["next_step"], client.SAFE_NEXT_STEPS["host_start_failed"])
        refused = client.format_error(private.EncounterError(
            "host_start_failed", detail="planned ending is not in the future"))
        step = refused["next_step"]
        assert isinstance(step, str)
        self.assertIn("notice", step)
        self.assertNotEqual(step, client.SAFE_NEXT_STEPS["host_start_failed"])


if __name__ == "__main__":
    unittest.main()
