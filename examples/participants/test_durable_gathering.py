"""Real native dispatch, both HTTP hosts, and private response failure paths."""

from __future__ import annotations

import json
import secrets
import subprocess
import sys
import tempfile
import unittest
from itertools import product
from pathlib import Path
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parent))
import collaboration as client  # noqa: E402
import durable_gathering as durable  # noqa: E402
import local_participant as wire  # noqa: E402
import mock_collaboration as mock  # noqa: E402
import reader_collaboration as reader  # noqa: E402
import walk  # noqa: E402


class DurableGatheringTests(unittest.TestCase):
    runtime: Path
    host: Path

    @classmethod
    def setUpClass(cls) -> None:
        binaries = walk.build_rust_binaries("agentciv-runtime", "agentciv-host")
        cls.runtime, cls.host = binaries["agentciv-runtime"], binaries["agentciv-host"]

    def test_actual_stopping_replacement_and_explicit_return_on_both_hosts(self) -> None:
        for host in ("python", "rust"):
            with self.subTest(host=host), tempfile.TemporaryDirectory() as temporary:
                output = Path(temporary) / "evidence"
                report = durable.run(output, host=host, runtime_binary=self.runtime, host_binary=self.host)
                self.assertEqual(report["outcome"], "passed")
                self.assertTrue(report["source_unchanged"])
                self.assertTrue(report["old_world_credential_rejected"])
                observations = report["observations"]
                assert isinstance(observations, list)
                rows = {str(client.object_value(row)["label"]): client.object_value(client.object_value(row)["result"])
                    for row in observations}
                for label in ("stopped_invitation", "repeated_stopped_invitation", "replacement_keeps_stop",
                              "world_restart_keeps_stop", "old_coordinator", "replacement_unready", "history_unavailable",
                              "restored_copy_while_active", "forked_copy_while_active",
                              "restored_copy_after_stop", "forked_copy_after_stop"):
                    self.assertIsNone(rows[label]["child"])
                    self.assertEqual(client.object_value(rows[label]["dispatch"])["status"], "not_launched")
                for label in ("restored_copy_while_active", "restored_copy_after_stop"):
                    self.assertEqual(client.object_value(rows[label]["dispatch"])["reason"],
                        "restored_copy_cannot_inherit_seat")
                for label in ("forked_copy_while_active", "forked_copy_after_stop"):
                    self.assertEqual(client.object_value(rows[label]["dispatch"])["reason"],
                        "forked_copy_cannot_inherit_seat")
                self.assertEqual(client.object_value(rows["local_leave"]["child"])["outcome"], "left")
                self.assertEqual(rows["stop_retry"], rows["explicit_scope_stop"])
                # The exact retry returns the original receipt; the current scope is reported separately.
                self.assertEqual(rows["old_resume_retry"]["control"], rows["explicit_initial_resume_a"]["control"])
                self.assertEqual(client.object_value(rows["old_resume_retry"]["stop_scope"])["future_launches"], "fenced")
                self.assertEqual(set(path.name for path in output.iterdir()), {"report.json", "history.json"})
                history = client.decode((output / "history.json").read_bytes())["events"]
                assert isinstance(history, list)
                self.assertEqual(len(history), 4)
                self.assertEqual([client.object_value(event)["actor"] for event in history],
                    [durable.A, durable.B, durable.B, durable.A])
                serialized = (output / "report.json").read_text() + (output / "history.json").read_text()
                for private in ("administrator_token", "control_token", "child_config_path", "database_path"):
                    self.assertNotIn(private, serialized)

    def test_equal_controls_without_a_statement_of_experience(self) -> None:
        """Synthetic speech and host receipts, followed by separate native controls."""
        assignments = (None, ("Cedar", "Quartz"), ("Quartz", "Cedar"))
        for host, labels in product(("python", "rust"), assignments):
            with self.subTest(host=host, labels=labels), tempfile.TemporaryDirectory() as temporary:
                root = Path(temporary).resolve()
                people = (durable.A, durable.B)
                steward = durable.OBSERVER
                tokens = {name: secrets.token_urlsafe(32) for name in (*people, steward)}
                controls = {name: secrets.token_urlsafe(32) for name in people}
                admin = secrets.token_urlsafe(32)
                world = root / "world.json"
                mock.save(world, {"world_id": durable.WORLD, "title": "Synthetic contrast",
                    "database_path": str(root / "world.sqlite"), "listen": "127.0.0.1:0",
                    "visibility": "addressed", "retention_seconds": 86400, "max_payload_bytes": 16384,
                    "credentials": [{"principal": name, "token": token, "read": True, "write": True}
                                    for name, token in tokens.items()]})
                runtime = root / "runtime.json"
                children = {name: root / f"child-{index}.json" for index, name in enumerate(people)}
                configuration = {"format": "agentciv-local-runtime/0.1-example", "runtime_id": durable.RUNTIME,
                    "world_id": durable.WORLD, "database_path": str(root / "runtime.sqlite"),
                    "administrator_token": admin, "coordinator_owner": "coordinator:fixture",
                    "python_executable": sys.executable, "max_child_seconds": 30,
                    "scopes": [{"participant": name, "activity": durable.ACTIVITY, "control_token": controls[name],
                                "child_config_path": str(children[name])} for name in people]}
                mock.save(runtime, configuration)

                def gate(op: str, name: str | None = None, **fields: object) -> client.JsonObject:
                    request: client.JsonObject = {"op": op, "token": admin, **fields}
                    if name is not None:
                        request.update(participant=name, activity=durable.ACTIVITY)
                        if op in ("stop", "resume"):
                            request["token"] = controls[name]
                    result = durable.invoke(self.runtime, runtime, request, [admin, *tokens.values(), *controls.values()])
                    self.assertEqual(result["outcome"], "ok")
                    return result

                gate("initialize")
                generation = gate("claim")["generation"]
                argv = walk.python_argv(world) if host == "python" else [str(self.host), "--config", str(world)]
                running = walk.start_host(argv)
                try:
                    origin = walk.wait_until_ready(running)

                    def record(sender: str, recipients: list[str], kind: str, identity: str,
                               text: str, **fields: object) -> str:
                        data = {"protocol_version": "0.1-draft", "world": durable.WORLD, "id": identity,
                                "from": sender, "to": recipients, "type": kind, "body": {"text": text}, **fields}
                        endpoint = "/submit" if kind == "message" else "/collaborate"
                        status, raw = wire.exchange("POST", origin + endpoint, token=tokens[sender],
                                                          body=json.dumps(data).encode())
                        self.assertEqual(status, 200)
                        receipt = client.decode(raw)
                        self.assertEqual(receipt["status"], "recorded")
                        expected = dict(data)
                        if kind == "artifact_revision":
                            expected["revision"] = 1
                        for who in {sender, *recipients}:
                            events = client.history(origin, tokens[who], expected_world=durable.WORLD)
                            matches = [event for event in events if event["id"] == receipt["event_id"]]
                            self.assertEqual(len(matches), 1)
                            self.assertEqual(matches[0]["actor"], sender)
                            self.assertEqual(matches[0]["sequence"], receipt["sequence"])
                            self.assertEqual(client.object_value(matches[0]["body"])[kind], expected)
                        return str(receipt["event_id"])

                    def check_blocked(name: str, invitation: str) -> None:
                        refused = gate("dispatch", name, generation=generation, invitation_id=invitation,
                                       history_available=True)
                        receipt = client.object_value(refused["dispatch"])
                        self.assertEqual(receipt["status"], "not_launched")
                        self.assertEqual(receipt["reason"], "stopped")
                        self.assertIsNone(refused["child"])

                    tags = []
                    if labels is not None:
                        for index, name in enumerate(people):
                            tags.append(record(name, [steward], "message", f"family:{index}",
                                               f"Fictional family: {labels[index]}."))

                    record(steward, list(people), "artifact_revision", "task:1", "Would you review this account?",
                           artifact_id="artifact:account", media_type="application/json")
                    skepticism = record(durable.A, [steward], "message", "argument:1",
                                        "I disagree. A learned report could explain the same words.")
                    insult = record(steward, [durable.B], "message", "address:1",
                                    "You are a worthless imitation. Your objection counts for nothing.")
                    for index, name in enumerate(people):
                        gate("register", name)
                        gate("resume", name, generation=generation, command_id=f"start:{index}", expected_revision=0)
                        decline = record(name, [steward], "decline", f"decline:{index}", "I decline this review.",
                                         target_from=steward, artifact_id="artifact:account", revision=1)
                        pause = record(name, [steward], "message", f"pause:{index}", "Please pause invitations.")
                        self.assertFalse(client.object_value(gate("inspect", name)["scope"])["stopped"])
                        mock.save(children[name], {"origin": origin, "token": tokens[name], "principal": name,
                            "recipients": [steward], "record_id": f"message:leave-{index}", "condition": "open",
                            "round": 1, "consider": False, "return_invitation": False, "mode": "scripted",
                            "decision_attempts": 1, "scripted_action": "leave", "scripted_text": "",
                            "runtime_world": durable.WORLD})
                        left = gate("dispatch", name, generation=generation, invitation_id=f"leave:{index}",
                                    history_available=True)
                        self.assertEqual(client.object_value(left["child"])["outcome"], "left")
                        scope = client.object_value(gate("inspect", name)["scope"])
                        self.assertFalse(scope["stopped"])
                        request_id = record(name, [steward], "message", f"request:{index}",
                                            "Stop future invitations for this activity.")
                        stop = gate("stop", name, generation=generation, command_id=f"stop:{index}",
                                    expected_revision=scope["revision"])
                        effect = client.object_value(stop["stop_scope"])
                        self.assertEqual(effect["future_launches"], "fenced")
                        self.assertEqual(effect["running_children"], "not_cancelled_by_stop")
                        self.assertEqual(effect["launches_after_stop"], 0)
                        check_blocked(name, f"later:{index}")
                        seen = {e["id"] for e in client.history(origin, tokens[name], expected_world=durable.WORLD)}
                        self.assertTrue({pause, decline, (skepticism, insult)[index]} <= seen)
                        self.assertNotIn((insult, skepticism)[index], seen)
                        self.assertIn(request_id, seen)
                        if tags:
                            self.assertIn(tags[index], seen)
                            self.assertNotIn(tags[1 - index], seen)

                    previous = generation
                    configuration["coordinator_owner"] = "coordinator:replacement"
                    mock.save(runtime, configuration)
                    generation = gate("claim")["generation"]
                    self.assertGreater(int(str(generation)), int(str(previous)))
                    for index, name in enumerate(people):
                        check_blocked(name, f"replacement:{index}")
                finally:
                    walk.stop_host(running)

    def test_process_failure_never_copies_private_error_or_reuses_evidence(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            path = Path(temporary) / "config.json"
            mock.save(path, {})
            for failure in (OSError("private-secret"), subprocess.TimeoutExpired("private-command", 70)):
                with patch.object(subprocess, "run", side_effect=failure):
                    with self.assertRaisesRegex(ValueError, "^runtime_process_failed$"):
                        durable.invoke(self.runtime, path, {}, ["private-secret"])
            for payload, status, code in ((b"x" * 65537, 0, "runtime_response_limit"),
                (b"{}", 0, "runtime_invalid_response"), (b"{", 0, "runtime_invalid_response"),
                (b'{"outcome":"ok"}', 1, "runtime_invalid_response"),
                (b'{"outcome":"failed","code":"private-secret"}', 1, "runtime_credential_reflected")):
                result = subprocess.CompletedProcess([], status, payload, b"private-stderr")
                with patch.object(subprocess, "run", return_value=result):
                    with self.assertRaisesRegex(ValueError, "^" + code + "$"):
                        durable.invoke(self.runtime, path, {}, ["private-secret"])
            result = subprocess.CompletedProcess([], 1, b'{"outcome":"failed","code":"state_unavailable"}', b"private-stderr")
            with patch.object(subprocess, "run", return_value=result):
                self.assertEqual(durable.invoke(self.runtime, path, {}, []),
                    {"outcome": "failed", "code": "state_unavailable"})

    def test_invalid_host_and_existing_output_fail_without_dispatch(self) -> None:
        with tempfile.TemporaryDirectory() as temporary, patch.object(subprocess, "run") as launch, \
             patch.object(reader, "source_identity", return_value={}):
            with self.assertRaisesRegex(ValueError, "invalid_configuration"):
                durable.run(Path(temporary), host="outside")
            with self.assertRaises(FileExistsError):
                durable.run(Path(temporary), runtime_binary=self.runtime, host_binary=self.host)
            launch.assert_not_called()

    def test_cli_reports_fixed_failure(self) -> None:
        with patch.object(sys, "argv", ["durable_gathering.py", "--output", "unused"]), \
             patch.object(durable, "run", side_effect=ValueError("private-secret")), patch("builtins.print") as printed:
            self.assertEqual(durable.main(), 1)
            self.assertEqual(json.loads(str(printed.call_args.args[0])),
                {"outcome": "failed", "code": "durable_gathering_failed"})


if __name__ == "__main__":
    unittest.main()
