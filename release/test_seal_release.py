"""Tests for the release sealing helper.

`gh` is always replaced by a local stand-in, so nothing here touches the network or a real
release. When AGENTCIV_ARCHIVE_BIN names a built `agentciv-archive`, the sealing and
verification steps run through that real binary with public test keys from the conformance
vectors; otherwise only the stand-in tests run. No project key exists or is used.
"""

from __future__ import annotations

from collections.abc import Sequence
import contextlib
import hashlib
import io
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from unittest import mock

from release import seal_release

ROOT = Path(__file__).resolve().parent.parent
VERSION = "v0.0.1"
REPOSITORY = "example/project"
SOURCE = "a" * 40
KEY_A = "1" * 64
KEY_B = "2" * 64
Completed = subprocess.CompletedProcess


def completed(command: Sequence[str], returncode: int = 0, stdout: str = "", stderr: str = "") -> "Completed[str]":
    return subprocess.CompletedProcess(list(command), returncode, stdout, stderr)


def manifest_for(files: dict[str, bytes]) -> bytes:
    return "".join(f"{hashlib.sha256(data).hexdigest()}  {name}\n" for name, data in files.items()).encode()


def draft_assets() -> dict[str, bytes]:
    files = {
        f"agentciv-archive-{VERSION}-x86_64-unknown-linux-gnu": b"synthetic test binary",
        "VERSION": (VERSION + "\n").encode(),
        "SOURCE_COMMIT": (SOURCE + "\n").encode(),
    }
    files[seal_release.MANIFEST] = manifest_for(files)
    return files


def keyset(keys: list[tuple[str, str, str]]) -> str:
    return json.dumps({
        "keyset_version": "agentciv-release-keys/0.1-draft",
        "state": "keys_published" if keys else "no_release_key",
        "keys": [{"name": name, "alg": "ed25519", "key_id": key_id, "status": status} for name, key_id, status in keys],
    })


class FakeTools:
    """Stands in for `gh` and, unless a real binary is given, for `agentciv-archive`."""

    def __init__(self, assets: dict[str, bytes], archive: str | None = None) -> None:
        self.assets = assets
        self.archive = archive
        self.calls: list[list[str]] = []
        self.draft: object = True
        self.tag = VERSION
        self.fail: str | None = None
        self.key_ids: dict[str, str] = {}
        self.satisfied: object = True
        self.report: str | None = None
        self.verdict: str | None = None

    def __call__(self, command: Sequence[str]) -> "Completed[str]":
        argv = list(command)
        self.calls.append(argv)
        action = " ".join(argv[1:3]) if argv[0] == "gh" else argv[1]
        if self.fail == action:
            return completed(argv, 1, stderr=f"{action} failed")
        if argv[0] != "gh":
            if self.archive is not None:
                return subprocess.run([self.archive, *argv[1:]], capture_output=True, text=True, check=False, timeout=120)
            return self.fake_archive(argv)
        if action == "release view":
            return completed(argv, stdout=json.dumps({"isDraft": self.draft, "tagName": self.tag}))
        if action == "release download":
            directory = Path(argv[argv.index("--dir") + 1])
            for name, data in self.assets.items():
                directory.joinpath(name).write_bytes(data)
        return completed(argv)

    def fake_archive(self, argv: list[str]) -> "Completed[str]":
        if argv[1] == "seal-file":
            Path(argv[argv.index("--out") + 1]).write_text("{}", encoding="utf-8")
            report = self.report if self.report is not None else json.dumps({"key_id": self.key_ids[argv[3]]})
            return completed(argv, stdout=report)
        verdict = self.verdict if self.verdict is not None else json.dumps({"policy_satisfied": self.satisfied})
        return completed(argv, stdout=verdict)

    def actions(self) -> list[str]:
        return [" ".join(call[1:3]) if call[0] == "gh" else call[1] for call in self.calls]


class Workspace:
    def __init__(self, directory: str, keys: list[tuple[str, str, str]]) -> None:
        self.root = Path(directory)
        self.keyset = self.root / "keyset.json"
        self.keyset.write_text(keyset(keys), encoding="utf-8")
        self.work = self.root / "work"

    def key(self, name: str, content: str = "{}") -> Path:
        path = self.root / name
        path.write_text(content, encoding="utf-8")
        path.chmod(0o600)
        return path

    def arguments(self, keys: Sequence[Path], *extra: str) -> list[str]:
        result = [VERSION, "--repo", REPOSITORY, "--keyset", str(self.keyset), "--workdir", str(self.work), "--allow-key-on-disk", *extra]
        for key in keys:
            result += ["--key", str(key)]
        return result


def run_main(arguments: Sequence[str], tools: FakeTools) -> tuple[int, str, str]:
    out, err = io.StringIO(), io.StringIO()
    with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
        code = seal_release.main(arguments, tools)
    return code, out.getvalue(), err.getvalue()


class SealReleaseWithStandIns(unittest.TestCase):
    def setUp(self) -> None:
        temporary = tempfile.TemporaryDirectory(prefix="agentciv-seal-test-")
        self.addCleanup(temporary.cleanup)
        self.ws = Workspace(temporary.name, [("test-only-a", KEY_A, "active"), ("test-only-b", KEY_B, "active"), ("test-only-old", "3" * 64, "retired")])
        self.keys = [self.ws.key("a.key.json"), self.ws.key("b.key.json")]
        self.tools = FakeTools(draft_assets())
        self.tools.key_ids = {str(self.keys[0]): KEY_A, str(self.keys[1]): KEY_B}

    def refused(self, needle: str, *extra: str, keys: Sequence[Path] | None = None) -> None:
        code, out, err = run_main(self.ws.arguments(self.keys if keys is None else keys, *extra), self.tools)
        self.assertEqual(code, 1, out)
        self.assertEqual(out, "")
        self.assertIn("refused: ", err)
        self.assertIn(needle, err)
        self.assertNotIn("release upload", self.tools.actions())

    def test_seals_verifies_and_uploads_one_seal_per_active_key(self) -> None:
        code, out, err = run_main(self.ws.arguments(self.keys), self.tools)
        self.assertEqual((code, err), (0, ""))
        report = json.loads(out)
        self.assertEqual(self.tools.actions(), ["release view", "release download", "attestation verify", "seal-file", "seal-file", "verify-file-seal-set", "release upload"])
        names = [Path(path).name for path in report["seals"]]
        self.assertEqual(names, [f"SHA256SUMS.{KEY_A}.seal.json", f"SHA256SUMS.{KEY_B}.seal.json"])
        self.assertTrue(all(Path(path).is_file() for path in report["seals"]))
        self.assertEqual(report["source_commit"], SOURCE)
        self.assertEqual(report["uploaded"], True)
        self.assertEqual(report["published"], False)
        self.assertEqual(self.tools.calls[-1], ["gh", "release", "upload", VERSION, *report["seals"], "--repo", REPOSITORY])
        attestation = self.tools.calls[2]
        self.assertIn(f"{REPOSITORY}/.github/workflows/release.yml", attestation)
        self.assertEqual(attestation[attestation.index("--source-digest") + 1], SOURCE)
        self.assertEqual(attestation[attestation.index("--source-ref") + 1], "refs/heads/main")
        self.assertIn("--deny-self-hosted-runners", attestation)
        verify = self.tools.calls[5]
        self.assertEqual(verify.count("--member"), 2)
        # Nothing publishes the release or edits it.
        self.assertFalse(any("edit" in call or "--draft=false" in call for call in self.tools.calls))

    def test_dry_run_does_everything_except_the_upload(self) -> None:
        code, out, _ = run_main(self.ws.arguments(self.keys, "--dry-run"), self.tools)
        self.assertEqual(code, 0)
        report = json.loads(out)
        self.assertNotIn("release upload", self.tools.actions())
        self.assertIn("verify-file-seal-set", self.tools.actions())
        self.assertEqual((report["dry_run"], report["uploaded"]), (True, False))
        self.assertEqual(report["upload_command"][:4], ["gh", "release", "upload", VERSION])
        self.assertTrue(all(Path(path).is_file() for path in report["seals"]))

    def test_argument_and_key_set_refusals_happen_before_any_command(self) -> None:
        for arguments, needle in [
            (["v1.2", *self.ws.arguments(self.keys)[1:]], "vX.Y.Z"),
            ([*self.ws.arguments(self.keys), "--repo", "not a repository"], "owner/name"),
            (self.ws.arguments(self.keys[:1]), "exactly one --key for each"),
            (self.ws.arguments([*self.keys, self.keys[0]]), "exactly one --key for each"),
            (self.ws.arguments([self.keys[0], self.ws.root / "absent"]), "key file not found"),
            ([*self.ws.arguments(self.keys), "--keyset", str(self.ws.root / "absent")], "unreadable"),
        ]:
            with self.subTest(needle=needle):
                code, _, err = run_main(arguments, self.tools)
                self.assertEqual(code, 1)
                self.assertIn(needle, err)
        self.ws.work.mkdir()
        self.refused("work directory already exists")
        self.assertEqual(self.tools.calls, [])

    def test_empty_malformed_and_inactive_key_sets_are_refused(self) -> None:
        for text, needle in [
            (keyset([]), "no release key has been created yet"),
            (keyset([("test-only-old", KEY_A, "revoked")]), "no release key has been created yet"),
            (keyset([("test-only-a", "short", "active"), ("test-only-b", KEY_B, "active")]), "malformed key_id"),
            ("not json", "unreadable"),
            ("{}", "unreadable"),
            ('{"keys": [1]}', "unreadable"),
        ]:
            with self.subTest(needle=needle, text=text[:20]):
                self.ws.keyset.write_text(text, encoding="utf-8")
                self.refused(needle)
        # The key set shipped in the repository is empty, so the helper refuses to run with it.
        self.ws.keyset = ROOT / "release/keys/keyset.json"
        self.refused("no release key has been created yet")
        self.assertEqual(self.tools.calls, [])

    def test_key_files_must_be_on_memory_backed_storage_by_default(self) -> None:
        arguments = [argument for argument in self.ws.arguments(self.keys) if argument != "--allow-key-on-disk"]
        code, _, err = run_main(arguments, self.tools)
        self.assertEqual(code, 1)
        self.assertIn("not on memory-backed storage", err)
        self.assertEqual(self.tools.calls, [])
        key = self.keys[0]
        self.assertFalse(seal_release.key_on_memory_storage(key, {}))
        self.assertFalse(seal_release.key_on_memory_storage(key, {"XDG_RUNTIME_DIR": "relative"}))
        with mock.patch.object(seal_release, "_mount_fstype", return_value="tmpfs"):
            if str(self.ws.root).startswith("/"):
                self.assertTrue(seal_release.key_on_memory_storage(key, {"XDG_RUNTIME_DIR": str(self.ws.root)}))
            self.assertTrue(seal_release.key_on_memory_storage(Path("/dev/shm/agentciv/key.json"), {}))
        with mock.patch.object(sys, "platform", "linux"), \
                mock.patch.object(seal_release, "_mount_fstype", return_value="ext4"):
            self.assertFalse(seal_release.key_on_memory_storage(Path("/dev/shm/agentciv/key.json"), {}))
            self.assertFalse(seal_release.key_on_memory_storage(key, {"XDG_RUNTIME_DIR": str(self.ws.root)}))
        with mock.patch.object(sys, "platform", "linux"), \
                mock.patch.object(seal_release, "_mount_fstype", return_value=None):
            self.assertFalse(seal_release.key_on_memory_storage(Path("/dev/shm/agentciv/key.json"), {}))
        self.assertEqual(seal_release._unescape_mountinfo(r"/run/user/1000\040dir\011x\134y"), "/run/user/1000 dir\tx\\y")
        self.assertFalse(seal_release.key_on_memory_storage(Path("/dev/shm/../home/key.json"), {}))
        self.assertFalse(seal_release.key_on_memory_storage(Path("/run/media/alice/usb/key.json"), {}))
        self.assertFalse(seal_release.key_on_memory_storage(key, {"XDG_RUNTIME_DIR": "/"}))
        self.assertFalse(seal_release.key_on_memory_storage(Path("/run/media/alice/usb/key.json"), {"XDG_RUNTIME_DIR": "/run/media/alice/usb"}))

    def test_repo_traversal_flag_injection_and_crlf_or_non_utf8_assets_are_refused(self) -> None:
        for bad_repo in ["../other", "-a/b", "a/-b", "a/b..c"]:
            code, _, err = run_main([*self.ws.arguments(self.keys), f"--repo={bad_repo}"], self.tools)
            self.assertEqual(code, 1, bad_repo)
            self.assertIn("owner/name", err)

        for flag, bad_val in [("--workdir", "-evil"), ("--keyset", "-evil")]:
            code, _, err = run_main([*self.ws.arguments(self.keys), f"{flag}={bad_val}"], self.tools)
            self.assertEqual(code, 1, flag)
            self.assertIn("must not start with `-`", err)

        # CRLF or invalid UTF-8 in SHA256SUMS / SOURCE_COMMIT must refuse cleanly as SealError.
        crlf_manifest = draft_assets()[seal_release.MANIFEST].replace(b"\n", b"\r\n")
        for bad_manifest, needle in [
            (crlf_manifest, "LF line endings"),
            (b"\xff\xfe", "not valid UTF-8"),
        ]:
            assets = draft_assets()
            assets[seal_release.MANIFEST] = bad_manifest
            with tempfile.TemporaryDirectory(prefix="agentciv-seal-test-") as directory:
                self.ws.work = Path(directory) / "work"
                self.tools = FakeTools(assets)
                self.refused(needle)
        assets = draft_assets()
        assets["SOURCE_COMMIT"] = (SOURCE + "\r\n").encode()
        del assets[seal_release.MANIFEST]
        assets[seal_release.MANIFEST] = manifest_for(assets)
        with tempfile.TemporaryDirectory(prefix="agentciv-seal-test-") as directory:
            self.ws.work = Path(directory) / "work"
            self.tools = FakeTools(assets)
            self.refused("LF line endings")

    def test_only_an_existing_draft_of_the_requested_version_is_sealed(self) -> None:
        self.tools.draft = False
        self.refused("not a draft")
        self.tools.draft, self.tools.tag = True, "v9.9.9"
        self.refused("different release")
        self.tools.tag, self.tools.draft = VERSION, "true"
        self.refused("not a draft")
        self.tools.draft, self.tools.fail = True, "release view"
        self.refused("reading the release failed: release view failed")
        self.assertFalse(self.ws.work.exists())

    def test_every_asset_must_match_the_manifest(self) -> None:
        def with_assets(change: dict[str, bytes | None], needle: str, remanifest: bool = False) -> None:
            assets = draft_assets()
            for name, data in change.items():
                if data is None:
                    del assets[name]
                else:
                    assets[name] = data
            if remanifest:
                del assets[seal_release.MANIFEST]
                assets[seal_release.MANIFEST] = manifest_for(assets)
            with tempfile.TemporaryDirectory(prefix="agentciv-seal-test-") as directory:
                self.ws.work = Path(directory) / "work"
                self.tools = FakeTools(assets)
                self.refused(needle)
                self.assertNotIn("seal-file", self.tools.actions())
                self.assertNotIn("attestation verify", self.tools.actions())

        binary = f"agentciv-archive-{VERSION}-x86_64-unknown-linux-gnu"
        with_assets({seal_release.MANIFEST: None}, "no SHA256SUMS asset")
        with_assets({binary: b"changed after the manifest was written"}, "does not match SHA256SUMS")
        with_assets({binary: None}, "missing from the draft")
        with_assets({"unlisted.txt": b"x"}, "not listed in SHA256SUMS: unlisted.txt")
        with_assets({f"SHA256SUMS.{KEY_A}.seal.json": b"{}"}, "already carries seals")
        with_assets({seal_release.MANIFEST: b"not a manifest\n"}, "malformed or duplicate row")
        # Mid-file blank lines in SHA256SUMS must be rejected rather than skipped.
        manifest_rows = draft_assets()[seal_release.MANIFEST].splitlines(keepends=True)
        with_assets({seal_release.MANIFEST: manifest_rows[0] + b"\n" + b"".join(manifest_rows[1:])}, "malformed or duplicate row")
        # Oversized SHA256SUMS fails bounded read cleanly.
        with_assets({seal_release.MANIFEST: b"a" * (seal_release.MAX_MANIFEST_BYTES + 1)}, "exceeds size limit")
        row = draft_assets()[seal_release.MANIFEST].splitlines(keepends=True)[0]
        with_assets({seal_release.MANIFEST: draft_assets()[seal_release.MANIFEST] + row}, "malformed or duplicate row")
        with_assets({"VERSION": b"v9.9.9\n"}, "does not match the requested version", remanifest=True)
        with_assets({"SOURCE_COMMIT": b"main\n"}, "not a commit id", remanifest=True)
        with_assets({"VERSION": None}, "does not list VERSION", remanifest=True)
        with_assets({"SOURCE_COMMIT": None}, "does not list SOURCE_COMMIT", remanifest=True)

    def test_a_failed_download_or_attestation_stops_before_sealing(self) -> None:
        for action, needle in [("release download", "downloading the draft assets failed"), ("attestation verify", "verifying the build provenance of SHA256SUMS failed")]:
            with self.subTest(action=action), tempfile.TemporaryDirectory(prefix="agentciv-seal-test-") as directory:
                self.ws.work = Path(directory) / "work"
                self.tools.calls.clear()
                self.tools.fail = action
                self.refused(needle)
                self.assertNotIn("seal-file", self.tools.actions())

    def test_seals_must_come_from_distinct_active_keys_and_verify_together(self) -> None:
        cases: list[tuple[str, str]] = [
            ("foreign", "is not an active key in the release key set"),
            ("repeat", "repeats a key that was already used"),
            ("report", "unreadable seal report"),
            ("seal-file", "sealing SHA256SUMS failed"),
            ("verify-file-seal-set", "verifying the seal set failed"),
            ("unsatisfied", "does not satisfy the release key set"),
            ("verdict", "unreadable verdict"),
            ("release upload", "uploading the seals failed"),
        ]
        for case, needle in cases:
            with self.subTest(case=case), tempfile.TemporaryDirectory(prefix="agentciv-seal-test-") as directory:
                self.ws.work = Path(directory) / "work"
                self.tools = FakeTools(draft_assets())
                self.tools.key_ids = {str(self.keys[0]): KEY_A, str(self.keys[1]): KEY_B}
                if case == "foreign":
                    self.tools.key_ids[str(self.keys[1])] = "3" * 64
                elif case == "repeat":
                    self.tools.key_ids[str(self.keys[1])] = KEY_A
                elif case == "report":
                    self.tools.report = "[]"
                elif case == "unsatisfied":
                    self.tools.satisfied = False
                elif case == "verdict":
                    self.tools.verdict = "{}"
                else:
                    self.tools.fail = case
                code, out, err = run_main(self.ws.arguments(self.keys), self.tools)
                self.assertEqual((code, out), (1, ""))
                self.assertIn(needle, err)
                if case != "release upload":
                    self.assertNotIn("release upload", self.tools.actions())
                if case in ("foreign", "repeat"):
                    self.assertEqual(list((self.ws.work / "seals").glob("pending-*")), [])

    def test_a_command_that_fails_silently_is_still_reported(self) -> None:
        def silent(command: Sequence[str]) -> "Completed[str]":
            return completed(command, 1)

        with self.assertRaisesRegex(seal_release.SealError, "probe failed: no output"):
            seal_release.checked(silent, ["gh"], "probe")
        result = seal_release.system_run(["python3", "-c", "print('ok')"])
        self.assertEqual((result.returncode, result.stdout), (0, "ok\n"))


@unittest.skipUnless(os.environ.get("AGENTCIV_ARCHIVE_BIN"), "set AGENTCIV_ARCHIVE_BIN to a built agentciv-archive")
class SealReleaseWithTheRealArchiveTool(unittest.TestCase):
    """Runs the real `agentciv-archive` with public Ed25519 test keys from the vectors."""

    def setUp(self) -> None:
        self.archive = os.environ["AGENTCIV_ARCHIVE_BIN"]
        self.assertTrue(Path(self.archive).is_file(), "AGENTCIV_ARCHIVE_BIN does not name a file")
        temporary = tempfile.TemporaryDirectory(prefix="agentciv-seal-test-")
        self.addCleanup(temporary.cleanup)
        vectors = json.loads(ROOT.joinpath("conformance/vectors/archive-seal-issuing-vectors.json").read_text(encoding="utf-8"))
        files = {entry["id"]: entry for entry in vectors["key_files"]}
        self.public = [files[name]["public_summary"] for name in ("ed25519_a", "ed25519_b")]
        self.ws = Workspace(temporary.name, [])
        self.keys = [self.ws.key(f"{name}.key.json", files[name]["key_file_utf8"]) for name in ("ed25519_a", "ed25519_b")]
        self.write_keyset(["active", "active"])
        self.tools = FakeTools(draft_assets(), self.archive)

    def write_keyset(self, statuses: list[str]) -> None:
        keys = []
        for index, (public, status) in enumerate(zip(self.public, statuses)):
            entry = {"name": f"test-only-{index}", "alg": public["alg"], "key_id": public["key_id"], "pubkey_b64": public["pubkey_b64"],
                     "not_before": "2026-12-01T00:00:00Z", "status": status, "introduced_by": "genesis"}
            if status != "active":
                entry["status_changed_at"] = "2026-12-02T00:00:00Z"
            keys.append(entry)
        self.ws.keyset.write_text(json.dumps({"keyset_version": "agentciv-release-keys/0.1-draft", "state": "keys_published", "keys": keys}), encoding="utf-8")

    def test_real_seals_verify_as_a_set_and_alone(self) -> None:
        code, out, err = run_main(self.ws.arguments(self.keys, "--dry-run"), self.tools)
        self.assertEqual((code, err), (0, ""))
        report = json.loads(out)
        manifest = self.ws.work / "assets" / seal_release.MANIFEST
        self.assertEqual(report["manifest_sha256"], hashlib.sha256(manifest.read_bytes()).hexdigest())
        for path, public in zip(report["seals"], self.public):
            self.assertEqual(Path(path).name, f"SHA256SUMS.{public['key_id']}.seal.json")
            seal = json.loads(Path(path).read_text(encoding="utf-8"))
            self.assertEqual(seal["purpose"], "agentciv-release-manifest")
            self.assertEqual(seal["subject_name"], "SHA256SUMS")
            alone = subprocess.run([self.archive, "verify-file-seal", str(manifest), path, "--trusted-key-id", public["key_id"]], capture_output=True, text=True, check=False, timeout=60)
            self.assertEqual(alone.returncode, 0, alone.stderr)
        # One seal alone does not satisfy the key set.
        partial = subprocess.run([self.archive, "verify-file-seal-set", str(manifest), "--keys", str(self.ws.keyset), "--member", report["seals"][0]], capture_output=True, text=True, check=False, timeout=60)
        self.assertEqual(partial.returncode, 1)
        self.assertEqual(json.loads(partial.stdout)["failures"], ["seal_set_incomplete"])

    def test_a_key_that_is_not_active_in_the_key_set_is_refused(self) -> None:
        self.write_keyset(["active", "retired"])
        code, _, err = run_main(self.ws.arguments(self.keys[:1], "--dry-run"), self.tools)
        self.assertEqual(code, 0, err)
        with tempfile.TemporaryDirectory(prefix="agentciv-seal-test-") as directory:
            self.ws.work = Path(directory) / "work"
            code, _, err = run_main(self.ws.arguments(self.keys[1:], "--dry-run"), self.tools)
            self.assertEqual(code, 1)
            self.assertIn("is not an active key in the release key set", err)
            self.assertEqual(list((self.ws.work / "seals").iterdir()), [])


if __name__ == "__main__":
    unittest.main()
