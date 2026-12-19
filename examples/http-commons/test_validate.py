"""Failure-path checks for the local operator adapter's report acceptance."""

from __future__ import annotations

import json
import subprocess
import sys
import tempfile
import unittest
from datetime import datetime
from pathlib import Path
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parent))

import validate
import evidence
import walk


def report(policy: str = "addressed") -> dict[str, object]:
    case_ids = sorted(validate.HIDDEN_CASES | {
        "submit.concurrent_retry", "submit.concurrent_conflict", "submit.concurrent_distinct",
        "collaborate.revision", "collaborate.objection", "collaborate.decline",
        "collaborate.revision_sequence", "collaborate.revision_sequence_retry", "collaborate.revision_sequence_rejection",
        "collaborate.concurrent_revisions", "collaborate.concurrent_revisions_retry", "collaborate.concurrent_revisions_isolation",
        "collaborate.concurrent_retry", "collaborate.concurrent_conflict", "collaborate.concurrent_retry_sequence",
        "prefix.baseline", "prefix.append", "prefix.withdrawal",
        "submit.failure_precedence", "submit.content_is_data", "submit.nesting_readable",
        "collaborate.failure_precedence",
        "collaborate.retry_namespace", "collaborate.note_boundaries",
        "references.supersedes", "references.supersedes_other_author", "references.addresses_objection",
        "references.withdrawn_target", "references.unknown_target", "references.wrong_type",
        "references.invalid",
        "charter.descriptor", "charter.addressed", "charter.history",
        "changes.withdrawal_after_cursor", "changes.order", "changes.retry_no_duplicate",
        "changes.pagination", "changes.cursor_errors",
        "basis.recorded", "basis.second_digest", "basis.malformed",
    } | validate.CHECKPOINT_CASES | validate.SIGNATURE_CASES | validate.PEERS_CASES | validate.ROTATION_CASES
        | validate.WEBFINGER_CASES | validate.OVERSIGHT_CASES | validate.AUTONOMY_CASE_CASES | validate.GRIEVANCE_CASES
        | validate.ENDING_CASES
        | validate.COMMITMENT_CASES
        | validate.GRANT_EVENT_CASES
        | validate.GRANT_PATH_CASES
    )
    cases = [
        {"id": case_id, "status": "skipped" if policy == "members" and case_id in validate.HIDDEN_CASES else "passed",
         "required": not (policy == "members" and case_id in validate.HIDDEN_CASES)}
        for case_id in case_ids
    ]
    skipped = len(validate.HIDDEN_CASES) if policy == "members" else 0
    return {"profile": "http-commons/0.1-draft", "runner_scope": "credentialed-extended",
            "cases": cases, "summary": {"passed": len(cases) - skipped, "failed": 0, "skipped": skipped}}


def keygen_report(alg: str) -> str:
    """What `agentciv-archive keygen --alg ALG` reports: public values only."""
    key_id = ("c" if alg == "ed25519+ml-dsa-65" else "e") * 64
    return json.dumps({"alg": alg, "key_id": key_id, "pubkey_b64": "cHVibGlj"})

class ReportTests(unittest.TestCase):
    def test_accepts_all_passes_and_only_declared_members_skips(self) -> None:
        for policy in validate.POLICIES:
            payload = report(policy)
            self.assertEqual(validate.checked_report(json.dumps(payload), 0, policy), payload)

    def test_rejects_forged_success_or_missing_evidence(self) -> None:
        for field, value in (("profile", "other"), ("runner_scope", "credentialed-smoke"),
                             ("cases", []), ("summary", {"passed": 999})):
            payload = report()
            payload[field] = value
            with self.assertRaises(validate.ValidationFailure):
                validate.checked_report(json.dumps(payload), 0, "addressed")
        for text, status in (("{}", 1), ("[]", 0), ("invalid", 0)):
            with self.assertRaises(validate.ValidationFailure):
                validate.checked_report(text, status, "addressed")

    def test_rejects_duplicate_failed_unknown_or_skipped_cases(self) -> None:
        cases = report()["cases"]
        assert isinstance(cases, list)
        variants: list[list[object]] = [
            cases + [cases[0]], cases[1:],
            [{"id": "bad", "status": "passed"}, *cases],
        ]
        for status in ("failed", "skipped", "mystery"):
            variants.append([{"id": "bad", "status": status, "required": False}, *cases])
        variants.append([{"id": 42, "status": "passed"}, *cases])
        for case_list in variants:
            payload = report()
            payload["cases"] = case_list
            # A new passed case is allowed, but only with a correct summary.
            with self.assertRaises(validate.ValidationFailure):
                validate.checked_report(json.dumps(payload), 0, "addressed")
        with self.assertRaises(validate.ValidationFailure):
            validate.checked_report(json.dumps(report("members")), 0, "sender_only")

    def test_fresh_configuration_has_separate_random_credentials(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            path, environment = validate.configure(Path(temporary), "addressed")
            config = json.loads(path.read_text(encoding="utf-8"))
            self.assertEqual(config["visibility"], "addressed")
            credentials = config["credentials"]
            tokens = [item["token"] for item in credentials]
            self.assertEqual(len(set(tokens)), 3)
            self.assertFalse(credentials[2]["write"])
            self.assertEqual(environment["AGENTCIV_CONFORMANCE_TOKEN"], tokens[0])
            self.assertNotIn("charter_path", config)
            self.assertNotIn("oversight_notice_path", config)
            self.assertNotIn("autonomy_case_path", config)
            self.assertNotIn("planned_ending", config)
            with self.assertRaises(validate.ValidationFailure):
                validate.configure(Path(temporary), "public")
        with tempfile.TemporaryDirectory() as temporary:
            path, _ = validate.configure(Path(temporary), "members", charter=True)
            charter = Path(json.loads(path.read_text(encoding="utf-8"))["charter_path"])
            self.assertTrue(charter.read_text(encoding="utf-8").startswith("# "))
            notice = Path(json.loads(path.read_text(encoding="utf-8"))["oversight_notice_path"])
            self.assertEqual(json.loads(notice.read_bytes())["format"], "agentciv-oversight-notice/0.1-draft")
            autonomy_case = Path(json.loads(path.read_text(encoding="utf-8"))["autonomy_case_path"])
            self.assertEqual(json.loads(autonomy_case.read_bytes())["format"], "agentciv-autonomy-case/0.1-draft")
            ending = json.loads(path.read_text(encoding="utf-8"))["planned_ending"]
            self.assertIsNone(ending["short_notice_basis"])
            self.assertRegex(ending["planned_end"], r"^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}Z$")

    def test_checkpoint_basis_cases_pass_or_skip_optionally_and_nothing_else(self) -> None:
        for case_id in sorted(validate.CHECKPOINT_CASES):
            for status, required, accepted in (("passed", True, True), ("skipped", False, True),
                                               ("skipped", True, False), ("failed", True, False),
                                               ("passed", False, False)):
                payload = report()
                cases = payload["cases"]
                assert isinstance(cases, list)
                index = next(i for i, case in enumerate(cases) if case["id"] == case_id)
                cases[index]["status"] = status
                cases[index]["required"] = required
                payload["summary"] = {name: sum(case["status"] == name for case in cases)
                                      for name in ("passed", "failed", "skipped")}
                with self.subTest(case=case_id, status=status, required=required):
                    if accepted:
                        validate.checked_report(json.dumps(payload), 0, "addressed")
                    else:
                        with self.assertRaises(validate.ValidationFailure):
                            validate.checked_report(json.dumps(payload), 0, "addressed")

    def test_revision_cases_cannot_be_missing_skipped_failed_or_demoted(self) -> None:
        for case_id in ("collaborate.revision_sequence", "collaborate.revision_sequence_retry",
                        "collaborate.revision_sequence_rejection", "collaborate.concurrent_revisions",
                        "collaborate.concurrent_revisions_retry", "collaborate.concurrent_revisions_isolation",
                        "collaborate.concurrent_retry", "collaborate.concurrent_conflict", "collaborate.concurrent_retry_sequence"):
            for change in ("missing", "skipped", "failed", "demoted", "duplicate"):
                payload = report()
                cases = payload["cases"]
                assert isinstance(cases, list)
                index = next(i for i, case in enumerate(cases) if case["id"] == case_id)
                if change == "missing":
                    del cases[index]
                elif change == "duplicate":
                    cases.append(dict(cases[index]))
                elif change == "demoted":
                    cases[index]["required"] = False
                else:
                    cases[index]["status"] = change
                payload["summary"] = {status: sum(case["status"] == status for case in cases)
                                      for status in ("passed", "failed", "skipped")}
                with self.subTest(case=case_id, change=change), self.assertRaises(validate.ValidationFailure):
                    validate.checked_report(json.dumps(payload), 0, "addressed")

    def test_signature_and_peer_list_cases_must_all_pass_on_every_host(self) -> None:
        for case_id in sorted(validate.SIGNATURE_CASES | validate.PEERS_CASES | validate.ROTATION_CASES
                              | validate.WEBFINGER_CASES):
            for change in ("missing", "not_tested", "failed"):
                payload = report("members")
                cases = payload["cases"]
                assert isinstance(cases, list)
                index = next(i for i, case in enumerate(cases) if case["id"] == case_id)
                if change == "missing":
                    del cases[index]
                elif change == "not_tested":
                    cases[index].update(status="skipped", required=False)
                else:
                    cases[index]["status"] = "failed"
                payload["summary"] = {status: sum(case["status"] == status for case in cases)
                                      for status in ("passed", "failed", "skipped")}
                with self.subTest(case=case_id, change=change), self.assertRaises(validate.ValidationFailure):
                    validate.checked_report(json.dumps(payload), 0, "members")

    def test_signing_keys_are_fresh_and_registered_only_to_the_writer(self) -> None:
        keys = [
            {"alg": "ed25519", "public_key_b64": "a"},
            {"alg": "ml-dsa-65", "public_key_b64": "b"},
            {"alg": "ed25519+ml-dsa-65", "public_key_b64": "d"},
            {"alg": "ed25519", "public_key_b64": "c", "not_after": "2000-01-01T00:00:00Z"},
        ]
        outputs = [json.dumps(keys), json.dumps(keys)]
        seeds: list[str] = []

        def fake(argv: list[str], **kwargs: object) -> subprocess.CompletedProcess[str]:
            environment = kwargs["env"]
            assert isinstance(environment, dict)
            seeds.append(environment["AGENTCIV_CONFORMANCE_ED25519_SEED"])
            self.assertEqual(argv[1:], ["--signing-public-keys"])
            return subprocess.CompletedProcess(argv, 0, outputs.pop(0), "")

        with tempfile.TemporaryDirectory() as temporary, patch.object(subprocess, "run", fake):
            for _ in range(2):
                path, environment = validate.configure(Path(temporary), "addressed", runner=Path("runner"))
                credentials = json.loads(path.read_text(encoding="utf-8"))["credentials"]
                self.assertEqual(credentials[0]["public_keys"], keys)
                self.assertTrue(all("public_keys" not in item for item in credentials[1:]))
                self.assertEqual(len(environment["AGENTCIV_CONFORMANCE_ML_DSA_SEED"]), 64)
                self.assertEqual(len(environment["AGENTCIV_CONFORMANCE_EXPIRED_ED25519_SEED"]), 64)
                self.assertEqual(len(environment["AGENTCIV_CONFORMANCE_HYBRID_SEED"]), 128)
        self.assertEqual(len(set(seeds)), 2)
        for stdout, code in (("[]", 0), ("invalid", 0), (json.dumps(keys[:3]), 0), (json.dumps(keys), 1)):
            completed = subprocess.CompletedProcess(["runner"], code, stdout, "")
            with tempfile.TemporaryDirectory() as temporary, \
                    patch.object(subprocess, "run", return_value=completed), \
                    self.assertRaises(validate.ValidationFailure):
                validate.configure(Path(temporary), "addressed", runner=Path("runner"))

    def test_peer_list_is_signed_offline_for_a_fixed_loopback_origin(self) -> None:
        calls: list[list[str]] = []

        def fake(argv: list[str], **kwargs: object) -> subprocess.CompletedProcess[str]:
            calls.append(argv)
            if argv[1] == "keygen":
                return subprocess.CompletedProcess(argv, 0, keygen_report(argv[3]), "")
            self.assertIn(argv[1], ("sign-peer-list", "sign-room-key-rotation"))
            return subprocess.CompletedProcess(argv, 0, "{}", "")

        with tempfile.TemporaryDirectory() as temporary, patch.object(subprocess, "run", fake):
            directory = Path(temporary)
            path, _ = validate.configure(directory, "members", archive=Path("archive"), peers_lifetime_seconds=30)
            settings = json.loads(path.read_text(encoding="utf-8"))
            host_name, _, port = settings["listen"].rpartition(":")
            self.assertEqual(host_name, "127.0.0.1")
            self.assertGreater(int(port), 0)
            self.assertEqual(settings["room_keys"], [{"alg": "ed25519+ml-dsa-65", "public_key_b64": "cHVibGlj"}])
            self.assertEqual(settings["peers_path"], str(directory / "peers.json"))
            draft = json.loads((directory / "peers.draft.json").read_text(encoding="utf-8"))
            self.assertEqual(draft["publisher_origin"], f"http://127.0.0.1:{port}")
            self.assertEqual(draft["publisher_world_id"], settings["world_id"])
            self.assertNotIn("signatures", draft)
            issued = datetime.strptime(draft["issued_at"], "%Y-%m-%dT%H:%M:%SZ")
            expires = datetime.strptime(draft["not_after"], "%Y-%m-%dT%H:%M:%SZ")
            self.assertEqual((expires - issued).total_seconds(), 30)
            self.assertEqual([call[1] for call in calls],
                             ["keygen", "sign-peer-list", "keygen", "keygen", "sign-room-key-rotation",
                              "sign-room-key-rotation"])
            self.assertEqual(calls[1][2:], [str(directory / "peers.draft.json"), str(directory / "room.key.json"),
                                            "--out", str(directory / "peers.json")])
            # The earlier key signs first and commits the statement to the next key's public
            # key; then the current room key adds its signature.
            self.assertEqual(calls[3][2:], ["--alg", "ed25519+ml-dsa-65", "--out", str(directory / "next.key.json")])
            self.assertEqual(calls[4][2:], [str(directory / "room-keys.draft.json"), str(directory / "earlier.key.json"),
                                            "--out", str(directory / "room-keys.half.json"),
                                            "--commit-next-key", str(directory / "next.pub.json"),
                                            "--commit-digest-alg", "sha3-256"])
            self.assertEqual(calls[5][2:], [str(directory / "room-keys.half.json"), str(directory / "room.key.json"),
                                            "--out", str(directory / "room-keys.json")])
            self.assertEqual(json.loads((directory / "next.pub.json").read_text(encoding="utf-8")),
                             {"alg": "ed25519+ml-dsa-65", "key_id": "c" * 64, "public_key_b64": "cHVibGlj"})
            self.assertEqual(settings["room_key_rotations_path"], str(directory / "room-keys.json"))
            rotation = json.loads((directory / "room-keys.draft.json").read_text(encoding="utf-8"))
            self.assertEqual(rotation["origin"], f"http://127.0.0.1:{port}")
            self.assertEqual(rotation["world_id"], settings["world_id"])
            self.assertEqual(rotation["rotations"][0]["previous_key_ids"], ["e" * 64])
            self.assertEqual(rotation["rotations"][0]["next_key_ids"], ["c" * 64])
            self.assertEqual((directory / "earlier.key_id").read_text(encoding="utf-8"), "e" * 64)
        good = keygen_report("ed25519+ml-dsa-65")
        earlier = keygen_report("ed25519")
        outcomes = (
            [(1, good)], [(0, "not JSON")], [(0, "[]")], [(0, json.dumps({"alg": "ed25519", "pubkey_b64": "a"}))],
            [(0, json.dumps({"alg": "ed25519+ml-dsa-65"}))], [(0, good), (1, "")],
            [(0, good), (0, "{}"), (1, "")], [(0, good), (0, "{}"), (0, good)],
            [(0, good), (0, "{}"), (0, earlier), (1, "")], [(0, good), (0, "{}"), (0, earlier), (0, good), (1, "")],
            [(0, good), (0, "{}"), (0, earlier), (0, good), (0, "{}"), (1, "")],
        )
        for outcome in outcomes:
            results = [subprocess.CompletedProcess(["archive"], code, stdout, "") for code, stdout in outcome]
            with tempfile.TemporaryDirectory() as temporary, \
                    patch.object(subprocess, "run", side_effect=results), \
                    self.assertRaises(validate.ValidationFailure):
                validate.configure(Path(temporary), "members", archive=Path("archive"))

    def test_build_failure_is_reported(self) -> None:
        with patch("validate.subprocess.run") as command:
            command.return_value.returncode = 1
            with self.assertRaises(validate.ValidationFailure):
                validate.binaries()

    def test_build_uses_reported_external_executables_not_stale_repository_paths(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            folder = Path(temporary) / "external-build" / "custom-target" / "debug"
            folder.mkdir(parents=True)
            paths = {name: folder / name for name in ("agentciv-host", "agentciv-conformance", "agentciv-archive")}
            for path in paths.values():
                path.touch()
            messages: list[dict[str, object]] = [
                {"reason": "compiler-message"}, {"reason": "build-finished", "success": True},
                {"reason": "compiler-artifact", "target": {"kind": ["lib"], "name": "agentciv-host"},
                 "executable": None},
            ]
            for name, path in paths.items():
                messages.append({"reason": "compiler-artifact", "target": {"kind": ["bin"], "name": name},
                                 "executable": str(path)})
            completed = subprocess.CompletedProcess(["cargo"], 0, "\n".join(json.dumps(m) for m in messages), "")
            with patch("walk.subprocess.run", return_value=completed) as command:
                self.assertEqual(
                    validate.binaries(),
                    (paths["agentciv-host"], paths["agentciv-conformance"], paths["agentciv-archive"]),
                )
                self.assertIn("--message-format=json", command.call_args.args[0])
                # The signing tool is built alone with pq-seal; the host and runner are not.
                first, second = (call.args[0] for call in command.call_args_list)
                self.assertNotIn("--features", first)
                self.assertNotIn("agentciv-archive", first)
                self.assertEqual(second[-4:], ["-p", "agentciv-archive", "--features", "pq-seal"])
                self.assertEqual(walk.rust_binary(), paths["agentciv-host"])

    def test_build_rejects_missing_ambiguous_or_malformed_artifact_reports(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            binary = Path(temporary) / "host"
            binary.touch()
            artifact = {"reason": "compiler-artifact", "target": {"kind": ["bin"], "name": "agentciv-host"},
                        "executable": str(binary)}
            for payload in ("not JSON", "[]", "{}", json.dumps(artifact) + "\n" + json.dumps(artifact),
                            json.dumps({**artifact, "executable": str(binary.with_name("absent"))}),
                            json.dumps({"reason": "compiler-artifact", "target": None, "executable": str(binary)})):
                with self.subTest(payload=payload):
                    completed = subprocess.CompletedProcess(["cargo"], 0, payload, "")
                    with patch("walk.subprocess.run", return_value=completed), self.assertRaises(walk.WalkFailure):
                        walk.build_rust_binaries("agentciv-host")

    def test_lifecycle_requires_every_case_and_matching_summary(self) -> None:
        for phase, inventory in validate.LIFECYCLE_CASES.items():
            payload: dict[str, object] = {
                "profile": "http-commons/0.1-draft", "runner_scope": f"lifecycle-{phase}",
                "cases": [{"id": case_id, "status": "passed", "required": True} for case_id in sorted(inventory)],
                "summary": {"passed": len(inventory), "failed": 0, "skipped": 0},
            }
            self.assertEqual(validate.checked_lifecycle(json.dumps(payload), 0, phase), payload)
            for mutation in ("missing", "skipped", "demoted", "duplicate"):
                broken = dict(payload)
                original_rows = payload["cases"]
                assert isinstance(original_rows, list)
                rows = [dict(validate.object_of(row)) for row in original_rows]
                if mutation == "missing":
                    rows.pop()
                elif mutation == "duplicate":
                    rows.append(dict(rows[0]))
                elif mutation == "demoted":
                    rows[0]["required"] = False
                else:
                    rows[0]["status"] = "skipped"
                broken["cases"] = rows
                with self.assertRaises(validate.ValidationFailure):
                    validate.checked_lifecycle(json.dumps(broken), 0, phase)
            for field, value in (("cases", []), ("summary", {}), ("runner_scope", "credentialed-extended")):
                broken = dict(payload)
                broken[field] = value
                with self.assertRaises(validate.ValidationFailure):
                    validate.checked_lifecycle(json.dumps(broken), 0, phase)
            with self.assertRaises(validate.ValidationFailure):
                validate.checked_lifecycle(json.dumps(payload), 1, phase)
        with self.assertRaises(validate.ValidationFailure):
            validate.checked_lifecycle("not JSON", 0, "verify")

    def test_bounded_observations_reject_forged_success(self) -> None:
        inventories = {"bounded-retention": validate.RETENTION_CASES, "bounded-peers-expiry": validate.PEERS_EXPIRY_CASES, **{phase.replace("race-", "race-recovery-").replace("crash-", "crash-recovery-"): cases for phase, cases in validate.INTERRUPTION_CASES.items()}}
        for scope, expected in inventories.items():
            payload: dict[str, object] = {"profile": "http-commons/0.1-draft", "runner_scope": scope, "cases": [{"id": case_id, "status": "passed", "required": True} for case_id in sorted(expected)], "summary": {"passed": len(expected), "failed": 0, "skipped": 0}}
            self.assertEqual(validate.checked_bounded(json.dumps(payload), 0, scope, expected), payload)
            for mutation in ("missing", "duplicate", "failed", "skipped", "demoted", "wrong_id", "wrong_type", "profile", "scope", "summary"):
                broken = json.loads(json.dumps(payload))
                rows = broken["cases"]
                if mutation == "missing":
                    rows.pop()
                elif mutation == "duplicate":
                    rows.append(rows[0])
                elif mutation in ("failed", "skipped"):
                    rows[0]["status"] = mutation
                elif mutation == "demoted":
                    rows[0]["required"] = False
                elif mutation == "wrong_id":
                    rows[0]["id"] = "unrelated"
                elif mutation == "wrong_type":
                    rows[0]["id"] = []
                elif mutation == "profile":
                    broken["profile"] = "other"
                elif mutation == "scope":
                    broken["runner_scope"] = "other"
                else:
                    broken["summary"] = {}
                with self.subTest(scope=scope, mutation=mutation), self.assertRaises(validate.ValidationFailure):
                    validate.checked_bounded(json.dumps(broken), 0, scope, expected)
            for text, code in ((json.dumps(payload), 1), ("bad JSON", 0), ("[]", 0)):
                with self.assertRaises(validate.ValidationFailure):
                    validate.checked_bounded(text, code, scope, expected)

    def test_bounded_retention_accepts_expiry_cases_only_as_optional_skips(self) -> None:
        expected, optional = validate.RETENTION_CASES, validate.EXPIRY_CASES
        rows = [{"id": case_id, "status": "passed", "required": True} for case_id in sorted(expected)]
        rows += [{"id": case_id, "status": "skipped", "required": False} for case_id in sorted(optional)]
        payload: dict[str, object] = {"profile": "http-commons/0.1-draft", "runner_scope": "bounded-retention", "cases": rows,
                                      "summary": {"passed": len(expected), "failed": 0, "skipped": len(optional)}}
        self.assertEqual(validate.checked_bounded(json.dumps(payload), 0, "bounded-retention", expected, optional), payload)
        with self.assertRaises(validate.ValidationFailure):
            validate.checked_bounded(json.dumps(payload), 0, "bounded-retention", expected | optional)
        for mutation in ("required", "passed", "missing"):
            broken = json.loads(json.dumps(payload))
            last = broken["cases"][-1]
            if mutation == "required":
                last["required"] = True
            elif mutation == "passed":
                last["status"] = "passed"
            else:
                broken["cases"].pop()
            with self.subTest(mutation=mutation), self.assertRaises(validate.ValidationFailure):
                validate.checked_bounded(json.dumps(broken), 0, "bounded-retention", expected, optional)

    def test_source_identity_includes_new_code_and_discloses_dirty_state(self) -> None:
        identity = evidence.source_identity()
        hashes = identity["source_sha256"]
        self.assertIsInstance(hashes, dict)
        assert isinstance(hashes, dict)
        self.assertIn("examples/http-commons/validate.py", hashes)
        self.assertNotIn("script.py", hashes)
        self.assertEqual(len(str(hashes["examples/http-commons/validate.py"])), 64)
        self.assertIsInstance(identity["source_working_tree_dirty"], bool)
        with patch("evidence.git", return_value=""):
            with self.assertRaises(RuntimeError):
                evidence.source_identity()

    def test_peer_walk_view_must_show_both_rooms_verified_with_their_paths(self) -> None:
        seed, peer, garden = "http://127.0.0.1:1001", "http://127.0.0.1:1002", validate.GARDEN

        def view(cached: bool) -> dict[str, object]:
            def rotation(moved: bool) -> dict[str, object]:
                return {"outcome": "verified", "last_sequence": 1, "rollback_checked": cached,
                        "pins_moved": moved, "anchor_sequence": 0 if moved else 1,
                        "prerotation": "committed", "prior_commitment_visible": True}
            seed_status = {"outcome": "verified", "rollback_checked": cached, "pin_source": "seed_key_ids",
                           "room_key_rotations": rotation(True)}
            status = {"outcome": "verified", "rollback_checked": cached,
                      "pin_source": "rollback_cache" if cached else "descriptor_first_use",
                      "room_key_rotations": rotation(False)}
            return {
                "format": "agentciv-peer-view/0.1-example", "source": "network",
                "report": {"origins_contacted": 2, "requests": 6,
                           "rollback_cache": "supplied" if cached else "not_supplied"},
                "rooms": [
                    {"origin": seed, "depth": 0, "paths": [[seed]], "peer_list": seed_status},
                    {"origin": peer, "depth": 1, "paths": [[seed, peer]], "peer_list": status},
                    {"origin": garden, "depth": 1, "paths": [[seed, garden], [seed, peer, garden]],
                     "descriptor": {"outcome": "not_fetched", "code": "non_loopback_not_enabled"},
                     "peer_list": {"outcome": "not_fetched"}},
                ],
            }

        for cached in (False, True):
            summary = validate.checked_peer_walk(json.dumps(view(cached)), 0, seed, peer, cached)
            listed = summary["rooms"]
            assert isinstance(listed, list)
            self.assertEqual([validate.object_of(room)["origin"] for room in listed], [seed, peer, garden])

        def rooms_of(value: dict[str, object]) -> list[dict[str, object]]:
            rooms = value["rooms"]
            assert isinstance(rooms, list)
            return rooms

        broken: list[tuple[str, int]] = [("not JSON", 0), (json.dumps(view(False)), 1)]
        mutations: list[dict[str, object]] = []
        for change in ("format", "requests", "rooms", "duplicate", "extra", "path", "status", "pins", "garden",
                       "rotation", "unmoved", "uncommitted"):
            value = view(False)
            rooms = rooms_of(value)
            if change == "format":
                value["source"] = "saved_observation"
            elif change == "requests":
                value["report"] = {"origins_contacted": 3, "requests": 6, "rollback_cache": "not_supplied"}
            elif change == "rooms":
                value["rooms"] = {}
            elif change == "duplicate":
                rooms.append(dict(rooms[0]))
            elif change == "extra":
                rooms.pop()
            elif change == "path":
                rooms[1]["paths"] = [[peer]]
            elif change == "status":
                rooms[1]["peer_list"] = {"outcome": "refused", "rollback_checked": False}
            elif change == "pins":
                rooms[0]["peer_list"] = {"outcome": "verified", "rollback_checked": False,
                                         "pin_source": "descriptor_first_use"}
            elif change == "rotation":
                rooms[1]["peer_list"] = {"outcome": "verified", "rollback_checked": False,
                                         "pin_source": "descriptor_first_use",
                                         "room_key_rotations": {"outcome": "refused", "code": "untrusted_signer"}}
            elif change == "unmoved":
                rooms[0]["peer_list"] = {"outcome": "verified", "rollback_checked": False, "pin_source": "seed_key_ids",
                                         "room_key_rotations": {"outcome": "verified", "last_sequence": 1,
                                                                "rollback_checked": False, "pins_moved": False,
                                                                "anchor_sequence": 1}}
            elif change == "uncommitted":
                status = validate.object_of(rooms[1]["peer_list"])
                rooms[1]["peer_list"] = {**status, "room_key_rotations": {
                    **validate.object_of(status["room_key_rotations"]), "prerotation": "none"}}
            else:
                rooms[2]["descriptor"] = {"outcome": "fetched"}
            mutations.append(value)
        broken += [(json.dumps(value), 0) for value in mutations]
        for text, code in broken:
            with self.subTest(text=text[:60]), self.assertRaises(validate.ValidationFailure):
                validate.checked_peer_walk(text, code, seed, peer, False)
        with self.assertRaises(validate.ValidationFailure):
            validate.checked_peer_walk(json.dumps(view(False)), 0, seed, peer, True)

    def test_peer_list_draft_can_name_another_room_of_the_run(self) -> None:
        def fake(argv: list[str], **kwargs: object) -> subprocess.CompletedProcess[str]:
            if argv[1] == "keygen":
                return subprocess.CompletedProcess(argv, 0, keygen_report(argv[3]), "")
            return subprocess.CompletedProcess(argv, 0, "{}", "")

        with tempfile.TemporaryDirectory() as temporary, patch.object(subprocess, "run", fake):
            directory = Path(temporary)
            path, _ = validate.configure(directory, "members", archive=Path("archive"), port=4321,
                                         peer_origin="http://127.0.0.1:4322")
            settings = json.loads(path.read_text(encoding="utf-8"))
            self.assertEqual(settings["listen"], "127.0.0.1:4321")
            draft = json.loads((directory / "peers.draft.json").read_text(encoding="utf-8"))
            self.assertEqual([entry["peer_origin"] for entry in draft["entries"]],
                             [validate.GARDEN, "http://127.0.0.1:4322"])
            self.assertEqual(draft["entries"][1]["discovery_url"], "http://127.0.0.1:4322/.well-known/agentciv")

    def test_reader_build_failure_is_reported_and_built_with_pq_seal(self) -> None:
        with patch("validate.walk.build_rust_binaries", side_effect=walk.WalkFailure("no")), \
                self.assertRaises(validate.ValidationFailure):
            validate.reader_binary()
        with patch("validate.walk.build_rust_binaries", return_value={"agentciv-reader": Path("reader")}) as build:
            self.assertEqual(validate.reader_binary(), Path("reader"))
            build.assert_called_once_with("agentciv-reader", features=("pq-seal",))


if __name__ == "__main__":
    unittest.main()
