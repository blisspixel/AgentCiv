"""Exercise the public verifier's guards and the toolchain installer without network or native binaries."""

from __future__ import annotations

import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest


ROOT = Path(__file__).resolve().parent.parent
WORKFLOW = ROOT / ".github/workflows/native-published.yml"
TOOLCHAIN_INSTALLER = ROOT / ".github/scripts/install-rust-toolchain.sh"
TOOLS = ["agentciv-archive", "agentciv-reader", "agentciv-host", "agentciv-conformance"]


def embedded_python(marker: str) -> str:
    """Keep tests attached to the shipped workflow body, not a copied validator."""
    return WORKFLOW.read_text(encoding="utf-8").split(marker + "\n", 1)[1].split("\n          PY", 1)[0].replace("\n          ", "\n").removeprefix("          ")


class PublishedReleaseGuards(unittest.TestCase):
    def test_standalone_board_is_required_for_new_releases(self) -> None:
        select = embedded_python('          python - "$RELEASE_VERSION" "$RELEASE_TARGET" <<\'PY\'')
        check = embedded_python('          python - downloads "$board" <<\'PY\'')
        for version, target in [
            ("v0.1.6", "x86_64-unknown-linux-gnu"),
            ("v0.1.7", "aarch64-unknown-linux-gnu"),
            ("v0.1.10", "x86_64-pc-windows-msvc"),
            ("v1.0.0", "aarch64-apple-darwin"),
        ]:
            with self.subTest(version=version, target=target), tempfile.TemporaryDirectory() as folder:
                root = Path(folder, "downloads")
                root.mkdir()
                subprocess.run([sys.executable, "-c", select, version, target], cwd=folder, check=True, timeout=10)
                name = root.joinpath("board-name").read_text()
                if version == "v0.1.6":
                    self.assertEqual(name, "legacy")
                    continue
                suffix = ".exe" if "windows" in target else ""
                self.assertEqual(name, f"agentciv-board-{version}-{target}{suffix}")
                root.joinpath(name).write_bytes(b"fixture")
                row = hashlib.sha256(b"fixture").hexdigest() + "  " + name + "\n"
                for rows, valid in [
                    (row, True), ("", False), (row * 2, False),
                    (row.replace(target, "other"), False), (row.replace("  ", " "), False),
                    ("0" * 64 + row[64:], False), (row.replace("board", "reader"), False),
                ]:
                    root.joinpath("SHA256SUMS").write_text(rows)
                    check_result = subprocess.run(
                        [sys.executable, "-c", check, str(root), name],
                        capture_output=True, text=True, check=False, timeout=10,
                    )
                    self.assertEqual(check_result.returncode == 0, valid, check_result.stderr)

    def test_board_smoke_follows_the_exact_build_attestation(self) -> None:
        text = WORKFLOW.read_text(encoding="utf-8")
        stage = text.split("      - name: Verify the separate Board asset", 1)[1]
        verify, exercise = stage.split("      - name: Exercise the verified Board offline", 1)
        self.assertIn('gh attestation verify "downloads/$board"', verify)
        for flag in ["--signer-workflow", '--source-digest "$release_source"', "--source-ref refs/heads/main", "--deny-self-hosted-runners"]:
            self.assertIn(flag, verify)
        smoke = exercise.split("      - name:", 1)[0]
        self.assertNotIn("GH_TOKEN", smoke)
        self.assertIn('"$board" commands --json', smoke)
        self.assertIn("composite_request_signing == true", smoke)

    def test_versions_before_any_download(self) -> None:
        guard = embedded_python("          python - <<'PY'")
        cases = [
            ("v0.1.1", "", True), ("v0.1.1", "v0.1.0", True), ("v10.0.0", "v2.9.9", True),
            ("", "", False), ("0.1.1", "", False), ("v0.1.1-preview.1", "", False),
            ("v0.1.1\n", "", False), ("v0.1.1;touch bad", "", False),
            ("v0.1.1", "v0.1.1", False), ("v0.1.1", "v0.1.2", False),
            ("v2.0.0", "v10.0.0", False), ("v0.1.1", "v0.1.0\n", False),
            ("v0.1.1", "../v0.1.0", False), ("v0.1.1", "v0.1.0$(bad)", False),
            ("v" + "1" * 64 + ".1.1", "", False),
        ]
        for current, previous, valid in cases:
            with self.subTest(current=current, previous=previous):
                result = subprocess.run(
                    [sys.executable, "-c", guard],
                    env={**os.environ, "RELEASE_VERSION": current, "PREVIOUS_RELEASE_VERSION": previous},
                    capture_output=True, text=True, check=False, timeout=10,
                )
                self.assertEqual(result.returncode == 0, valid, result.stderr)

    def test_installed_activation_components_and_checksums(self) -> None:
        checker = embedded_python("          cat > downloads/check-generation.py <<'PY'")
        targets = ["x86_64-unknown-linux-gnu", "aarch64-pc-windows-msvc", "aarch64-apple-darwin"]
        cases = ["valid", "activation", "missing_optional_tool", "tampered_binary", "tampered_notices",
                 "duplicate_manifest", "malformed_manifest", "missing_manifest_hash", "missing_resource", "wrong_target"]
        for target in targets:
            for case in cases:
                with self.subTest(target=target, case=case), tempfile.TemporaryDirectory(prefix="agentciv-release-test-") as temporary:
                    root = Path(temporary)
                    prefix, manifests, output = root / "installed with spaces", root / "manifests", root / "output.json"
                    generation = prefix / "versions" / "v0.1.1"
                    generation.mkdir(parents=True)
                    manifests.mkdir()
                    prefix.joinpath("current").write_text("v0.1.1\n", encoding="utf-8")
                    generation.joinpath("components").write_text(" ".join(TOOLS) + "\n", encoding="utf-8")
                    suffix = ".exe" if "windows" in target else ""
                    rows = []
                    for tool in TOOLS:
                        payload = (tool + " fixture").encode()
                        generation.joinpath(tool + suffix).write_bytes(payload)
                        rows.append(hashlib.sha256(payload).hexdigest() + "  " + tool + "-v0.1.1-" + target + suffix)
                    for resource in ["LICENSE", "THIRD_PARTY_NOTICES.txt", "NOTICE_INVENTORY.json"]:
                        payload = (resource + " fixture").encode()
                        generation.joinpath(resource).write_bytes(payload)
                        rows.append(hashlib.sha256(payload).hexdigest() + "  " + resource)
                    manifest = manifests / "SHA256SUMS"
                    manifest.write_text("\n".join(rows) + "\n", encoding="utf-8")
                    if case == "activation":
                        prefix.joinpath("current").write_text("v0.1.0\n", encoding="utf-8")
                    if case == "missing_optional_tool":
                        generation.joinpath("components").write_text("agentciv-archive agentciv-reader\n", encoding="utf-8")
                    if case == "tampered_binary":
                        generation.joinpath("agentciv-reader" + suffix).write_bytes(b"changed")
                    if case == "tampered_notices":
                        generation.joinpath("NOTICE_INVENTORY.json").write_bytes(b"changed")
                    if case == "duplicate_manifest":
                        manifest.write_text("\n".join(rows + [rows[0]]) + "\n", encoding="utf-8")
                    if case == "malformed_manifest":
                        manifest.write_text("bad checksum\n", encoding="utf-8")
                    if case == "missing_manifest_hash":
                        manifest.write_text("\n".join(rows[1:]) + "\n", encoding="utf-8")
                    if case == "missing_resource":
                        generation.joinpath("LICENSE").unlink()
                    selected_target = "wrong-target" if case == "wrong_target" else target
                    result = subprocess.run(
                        [sys.executable, "-c", checker, str(prefix), "v0.1.1", selected_target, str(manifests), str(output)],
                        capture_output=True, text=True, check=False, timeout=10,
                    )
                    self.assertEqual(result.returncode == 0, case == "valid", result.stderr)
                    self.assertEqual(output.exists(), case == "valid")
                    if case == "valid":
                        evidence = json.loads(output.read_text(encoding="utf-8"))
                        self.assertEqual(len(evidence["checked"]), 7)
                        self.assertEqual(evidence["version"], "v0.1.1")
                        self.assertEqual(evidence["target"], target)


class ReleaseSealJob(unittest.TestCase):
    """The seal job reads its key set from the source commit and never from the release."""

    def setUp(self) -> None:
        text = WORKFLOW.read_text(encoding="utf-8")
        self.job = text.split("\n  release-seal:\n", 1)[1]
        self.assertNotIn("\n  verify:\n", self.job)

    def test_keys_come_from_the_checked_out_source_commit(self) -> None:
        self.assertIn("ref: ${{ env.RELEASE_SOURCE }}", self.job)
        self.assertIn("keyset=source/release/keys/keyset.json", self.job)
        self.assertEqual(self.job.count("keyset="), 2)
        self.assertIn("--source-ref refs/heads/main", self.job)
        patterns = [line.split("--pattern", 1)[1] for line in self.job.splitlines() if "gh release download" in line]
        self.assertEqual(len(patterns), 3)
        for pattern in patterns:
            self.assertNotIn("keyset", pattern)
            self.assertNotIn("keys", pattern)

    def test_seal_steps_run_only_when_required_and_no_failure_is_ignored(self) -> None:
        self.assertEqual(self.job.count("if: env.SEAL_REQUIRED == 'true'"), 4)
        self.assertIn("'not sealed: no release key set at this commit'", self.job)
        self.assertNotIn("continue-on-error", self.job)
        self.assertNotIn("|| true", self.job)
        self.assertEqual(self.job.count("set -euo pipefail"), 3)
        decided = self.job.index("evidence/source-built-verdict.json\n")
        self.assertLess(decided, self.job.index("published-binary-verdict.json"))

    def test_toolchain_installer_comes_from_the_workflow_and_pins_from_the_source_commit(self) -> None:
        self.assertEqual(self.job.count("ref: "), 1)
        self.assertIn("path: tooling\n          sparse-checkout: .github/scripts\n", self.job)
        install = "working-directory: source\n        run: bash ../tooling/.github/scripts/install-rust-toolchain.sh\n"
        self.assertEqual(self.job.count(install), 1)
        self.assertLess(self.job.index(install), self.job.index("run: cargo build --locked --release"))


FAKE_RUSTUP = r"""#!/bin/sh
printf 'rustup %s\n' "$*" >> "$FAKE_STATE/calls"
case "$1 $2" in
  "--version ") echo 'rustup 1.29.3 (fake)' ;;
  "show home") echo "$FAKE_STATE/home" ;;
  "toolchain list") echo 'fake toolchain list' ;;
  "component list") echo 'fake components' ;;
  "toolchain uninstall") rm -f "$FAKE_STATE/installed" ;;
  "toolchain install")
    count=$(($(cat "$FAKE_STATE/installs" 2>/dev/null || echo 0) + 1))
    echo "$count" > "$FAKE_STATE/installs"
    if [ "$count" -le "${FAKE_CONFLICTS:-0}" ]; then
      mkdir -p "$FAKE_STATE/home/toolchains/1.100.0-fake-triple/bin"
      echo "error: failed to install component: 'clippy-preview-fake-triple', detected conflict: 'bin/cargo-clippy'" >&2
      exit 1
    fi
    echo "$count" > "$FAKE_STATE/installed" ;;
  *) echo "unexpected rustup call: $*" >&2; exit 64 ;;
esac
"""

FAKE_PROXY = r"""#!/bin/sh
name=$(basename "$0")
printf '%s %s\n' "$name" "$*" >> "$FAKE_STATE/calls"
[ -f "$FAKE_STATE/installed" ] || { echo "error: toolchain is not installed" >&2; exit 1; }
if [ "$name $1" = "cargo clippy" ] && [ "$(cat "$FAKE_STATE/installed")" -le "${FAKE_BROKEN_CLIPPY:-0}" ]; then
  echo 'cargo-clippy: error while loading shared libraries' >&2
  exit 127
fi
echo "$name fake version"
"""


@unittest.skipIf(os.name == "nt", "the fake rustup is a POSIX shell script")
class ToolchainInstaller(unittest.TestCase):
    """The installer retries a failed install only after removing the toolchain."""

    def run_installer(self, root: Path, toolchain: str | None = 'channel = "1.100.0"', **env: str) -> subprocess.CompletedProcess[str]:
        state, tools, work = root / "state", root / "tools", root / "work"
        for directory in [state / "home" / "toolchains" / "1.100.1-fake-triple", tools, work]:
            directory.mkdir(parents=True, exist_ok=True)
        for name, body in [("rustup", FAKE_RUSTUP), ("rustc", FAKE_PROXY), ("cargo", FAKE_PROXY)]:
            tools.joinpath(name).write_text(body, encoding="utf-8")
            tools.joinpath(name).chmod(0o755)
        if toolchain is not None:
            work.joinpath("rust-toolchain.toml").write_text("[toolchain]\n" + toolchain + '\ncomponents = ["clippy"]\n', encoding="utf-8")
        return subprocess.run(
            ["bash", str(TOOLCHAIN_INSTALLER)], cwd=work, capture_output=True, text=True, check=False, timeout=30,
            env={"PATH": str(tools) + os.pathsep + "/usr/bin" + os.pathsep + "/bin", "FAKE_STATE": str(state),
                 "AGENTCIV_TOOLCHAIN_RETRY_SECONDS": "0", **env},
        )

    def calls(self, root: Path, prefix: str) -> list[str]:
        log = root / "state" / "calls"
        return [line for line in log.read_text(encoding="utf-8").splitlines() if line.startswith(prefix)] if log.exists() else []

    def test_first_attempt_installs_and_reports_versions_without_removal(self) -> None:
        with tempfile.TemporaryDirectory(prefix="agentciv-toolchain-test-") as temporary:
            root = Path(temporary)
            result = self.run_installer(root)
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertEqual(self.calls(root, "rustup toolchain"), ["rustup toolchain install 1.100.0 --no-self-update --component clippy"])
            self.assertEqual(self.calls(root, "rustc") + self.calls(root, "cargo"), ["rustc -V", "cargo -V", "cargo clippy -V", "cargo fmt --version"])
            self.assertIn("rustc fake version\n", result.stdout)
            self.assertIn("toolchain 1.100.0 is ready", result.stdout)

    def test_conflict_removes_the_partial_toolchain_before_each_retry(self) -> None:
        with tempfile.TemporaryDirectory(prefix="agentciv-toolchain-test-") as temporary:
            root = Path(temporary)
            result = self.run_installer(root, FAKE_CONFLICTS="2")
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertIn("detected conflict: 'bin/cargo-clippy'", result.stderr)
            install, remove = "rustup toolchain install 1.100.0 --no-self-update --component clippy", "rustup toolchain uninstall 1.100.0"
            steps = [call for call in self.calls(root, "rustup toolchain") if "list" not in call]
            self.assertEqual(steps, [install, remove, install, remove, install])
            toolchains = root / "state" / "home" / "toolchains"
            self.assertEqual([path.name for path in toolchains.iterdir()], ["1.100.1-fake-triple"])
            self.assertIn("attempt 3 of 3", result.stdout)

    def test_an_install_that_reports_success_but_cannot_run_clippy_is_retried(self) -> None:
        with tempfile.TemporaryDirectory(prefix="agentciv-toolchain-test-") as temporary:
            root = Path(temporary)
            result = self.run_installer(root, FAKE_BROKEN_CLIPPY="1")
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertEqual(self.calls(root, "rustup toolchain uninstall"), ["rustup toolchain uninstall 1.100.0"])
            self.assertEqual(self.calls(root, "cargo clippy"), ["cargo clippy -V", "cargo clippy -V"])

    def test_attempts_are_bounded_and_the_last_failure_fails_the_step(self) -> None:
        for attempts, installs in [("", 3), ("1", 1), ("2", 2)]:
            with self.subTest(attempts=attempts), tempfile.TemporaryDirectory(prefix="agentciv-toolchain-test-") as temporary:
                root = Path(temporary)
                env = {"AGENTCIV_TOOLCHAIN_ATTEMPTS": attempts} if attempts else {}
                result = self.run_installer(root, FAKE_CONFLICTS="99", **env)
                self.assertEqual(result.returncode, 1)
                self.assertIn(f"toolchain 1.100.0 did not install after {installs} attempts", result.stderr)
                self.assertEqual(len(self.calls(root, "rustup toolchain install")), installs)
                self.assertEqual(len(self.calls(root, "rustup toolchain uninstall")), installs - 1)
                self.assertNotIn("is ready", result.stdout)

    def test_invalid_inputs_fail_before_any_rustup_call(self) -> None:
        cases: list[tuple[str | None, dict[str, str], str]] = [
            (None, {}, "rust-toolchain.toml not found"),
            ('profile = "minimal"', {}, "must name a channel"),
            ('channel = "../../outside"', {}, "must name a channel"),
            ('channel = "--force"', {}, "must name a channel"),
            ('channel = "stable"', {"RUSTUP_TOOLCHAIN": "1.100.1;rm"}, "RUSTUP_TOOLCHAIN must be"),
            ('channel = "stable"', {"RUSTUP_TOOLCHAIN": "-flag"}, "RUSTUP_TOOLCHAIN must be"),
            ('channel = "stable"\ncomponents = ["clippy", "$(id)"]', {}, "components must be"),
            ('channel = "stable"\ncomponents = ["--profile"]', {}, "components must be"),
            ('channel = "1.100.0"', {"AGENTCIV_TOOLCHAIN_ATTEMPTS": "0"}, "must be a positive integer"),
            ('channel = "1.100.0"', {"AGENTCIV_TOOLCHAIN_ATTEMPTS": "many"}, "must be a positive integer"),
            ('channel = "1.100.0"', {"AGENTCIV_TOOLCHAIN_RETRY_SECONDS": "-1"}, "must be a non-negative integer"),
        ]
        for toolchain, env, message in cases:
            with self.subTest(toolchain=toolchain, env=env), tempfile.TemporaryDirectory(prefix="agentciv-toolchain-test-") as temporary:
                root = Path(temporary)
                result = self.run_installer(root, toolchain, **env)
                self.assertEqual(result.returncode, 1)
                self.assertIn(message, result.stderr)
                self.assertEqual(self.calls(root, ""), [])

    def test_the_repository_tracks_the_stable_channel_with_its_components(self) -> None:
        with tempfile.TemporaryDirectory(prefix="agentciv-toolchain-test-") as temporary:
            root = Path(temporary)
            root.joinpath("work").mkdir()
            root.joinpath("work", "rust-toolchain.toml").write_bytes(ROOT.joinpath("rust-toolchain.toml").read_bytes())
            result = self.run_installer(root, None, FAKE_CONFLICTS="1")
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertEqual(
                self.calls(root, "rustup toolchain install")[0],
                "rustup toolchain install stable --no-self-update --component clippy --component rustfmt --component llvm-tools-preview",
            )
            self.assertEqual(self.calls(root, "rustup toolchain uninstall"), ["rustup toolchain uninstall stable"])
            self.assertIn("toolchain stable is ready", result.stdout)

    def test_an_exact_toolchain_from_the_environment_overrides_the_channel(self) -> None:
        with tempfile.TemporaryDirectory(prefix="agentciv-toolchain-test-") as temporary:
            root = Path(temporary)
            result = self.run_installer(root, 'channel = "stable"', RUSTUP_TOOLCHAIN="1.100.1")
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertEqual(self.calls(root, "rustup toolchain"), ["rustup toolchain install 1.100.1 --no-self-update --component clippy"])
            self.assertIn("toolchain 1.100.1 is ready", result.stdout)

    def test_a_file_without_components_installs_the_channel_alone(self) -> None:
        with tempfile.TemporaryDirectory(prefix="agentciv-toolchain-test-") as temporary:
            root = Path(temporary)
            work = root / "work"
            work.mkdir(parents=True)
            result = self.run_installer(root, 'channel = "stable"')
            self.assertEqual(result.returncode, 0, result.stderr)
            work.joinpath("rust-toolchain.toml").write_text('[toolchain]\nchannel = "stable"\n', encoding="utf-8")
            (root / "state" / "calls").unlink()
            result = subprocess.run(
                ["bash", str(TOOLCHAIN_INSTALLER)], cwd=work, capture_output=True, text=True, check=False, timeout=30,
                env={"PATH": str(root / "tools") + os.pathsep + "/usr/bin" + os.pathsep + "/bin", "FAKE_STATE": str(root / "state"),
                     "AGENTCIV_TOOLCHAIN_RETRY_SECONDS": "0"},
            )
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertEqual(self.calls(root, "rustup toolchain"), ["rustup toolchain install stable --no-self-update"])


if __name__ == "__main__":
    unittest.main()
