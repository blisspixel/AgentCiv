"""Seal the SHA256SUMS manifest of a draft release with offline release keys.

This is the per-release sealing step of docs/RELEASE_SIGNING.md, for the owner's machine. It
uses only the Python standard library, the GitHub CLI (`gh`), and `agentciv-archive`.

Steps, each refusing on any mismatch:

1. Read the release key set and require at least one active key.
2. Require the release to exist and to still be a draft (published releases are immutable).
3. Download every asset of the draft into a new, empty work directory.
4. Check every asset against SHA256SUMS, and VERSION and SOURCE_COMMIT against the request.
5. Verify the build provenance attestation of SHA256SUMS for release.yml at that commit.
6. Seal SHA256SUMS once with each key file. Every seal must come from an active key, and
   every active key must be used.
7. Verify the seals together with `verify-file-seal-set`.
8. Upload the seals to the draft. With `--dry-run` nothing is uploaded.

This script never reads a key file itself, never prints key material, never publishes the
release, and never changes the key set. A seal shows that the holders of the release keys
approved these exact bytes. It does not show how the binaries were built.
"""

from __future__ import annotations

import argparse
from collections.abc import Callable, Sequence
from dataclasses import dataclass
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import sys
from typing import Any

Run = Callable[[Sequence[str]], "subprocess.CompletedProcess[str]"]

MANIFEST = "SHA256SUMS"
RELEASE_WORKFLOW = ".github/workflows/release.yml"
VERSION_PATTERN = re.compile(r"v[0-9]+\.[0-9]+\.[0-9]+")
REPOSITORY_PATTERN = re.compile(
    r"[A-Za-z0-9](?:[A-Za-z0-9_.-]{0,98}[A-Za-z0-9])?/[A-Za-z0-9](?:[A-Za-z0-9_.-]{0,98}[A-Za-z0-9])?"
)
ROW_PATTERN = re.compile(r"([0-9a-f]{64})  ([A-Za-z0-9_.-]+)")
KEY_ID_PATTERN = re.compile(r"[0-9a-f]{64}")
SEAL_PATTERN = re.compile(r"SHA256SUMS\.[0-9a-f]{64}\.seal\.json")
OCTAL_ESCAPE = re.compile(r"\\([0-7]{3})")
MEMORY_ROOTS = ("/dev/shm", "/run/user")
DISK_MOUNT_PREFIXES = ("/run/media", "/media", "/mnt")
MEMORY_FSTYPES = frozenset({"tmpfs", "ramfs"})
MAX_KEYSET_BYTES = 1 * 1024 * 1024
MAX_MANIFEST_BYTES = 1 * 1024 * 1024
MAX_SMALL_ASSET_BYTES = 256


class SealError(Exception):
    """A refusal. The message says what did not match."""


@dataclass(frozen=True)
class ActiveKey:
    name: str
    alg: str
    key_id: str


def system_run(command: Sequence[str]) -> "subprocess.CompletedProcess[str]":
    return subprocess.run(list(command), capture_output=True, text=True, check=False, timeout=900)


def checked(run: Run, command: Sequence[str], what: str) -> str:
    """Run a command and return its standard output, or refuse with its error text."""
    result = run(command)
    if result.returncode != 0:
        detail = (result.stderr or result.stdout).strip()
        raise SealError(f"{what} failed: {detail or 'no output'}")
    return result.stdout


def _loads_unique(text: str) -> Any:
    def reject_duplicates(pairs: list[tuple[str, Any]]) -> dict[str, Any]:
        result: dict[str, Any] = {}
        for key, value in pairs:
            if key in result:
                raise ValueError(f"duplicate JSON key: {key}")
            result[key] = value
        return result

    return json.loads(text, object_pairs_hook=reject_duplicates)


def _read_bounded_bytes(path: Path, limit: int, label: str) -> bytes:
    if path.is_symlink() or not path.is_file():
        raise SealError(f"{label} is missing or not a regular file: {path}")
    try:
        with path.open("rb") as handle:
            data = handle.read(limit + 1)
    except OSError as error:
        raise SealError(f"{label} is unreadable: {path}") from error
    if len(data) > limit:
        raise SealError(f"{label} exceeds size limit ({limit} bytes)")
    return data


def active_keys(keyset_path: Path) -> list[ActiveKey]:
    try:
        keyset_bytes = _read_bounded_bytes(keyset_path, MAX_KEYSET_BYTES, "release key set")
        keyset = _loads_unique(keyset_bytes.decode("utf-8"))
        keys = keyset["keys"]
        active = [
            ActiveKey(str(key["name"]), str(key["alg"]), str(key["key_id"]))
            for key in keys
            if key["status"] == "active"
        ]
    except (SealError, OSError, ValueError, KeyError, TypeError) as error:
        raise SealError(f"release key set is unreadable: {keyset_path}") from error
    if not active:
        raise SealError("no release key has been created yet: the key set lists no active key")
    for key in active:
        if KEY_ID_PATTERN.fullmatch(key.key_id) is None:
            raise SealError("release key set holds a malformed key_id")
    return active


def _unescape_mountinfo(raw: str) -> str:
    return OCTAL_ESCAPE.sub(lambda match: chr(int(match.group(1), 8)), raw)


def _mount_fstype(target: Path) -> str | None:
    """Return the Linux mount filesystem type for `target` from /proc/self/mountinfo, if readable."""
    if sys.platform != "linux":
        return None
    try:
        mountinfo = Path("/proc/self/mountinfo").read_text(encoding="utf-8")
    except OSError:
        return None
    best_len = -1
    best_fstype: str | None = None
    for line in mountinfo.splitlines():
        if " - " not in line:
            continue
        left, right = line.split(" - ", 1)
        left_parts = left.split()
        right_parts = right.split()
        if len(left_parts) < 5 or not right_parts:
            continue
        mount_point = Path(_unescape_mountinfo(left_parts[4]))
        fstype = right_parts[0]
        if target.is_relative_to(mount_point):
            length = len(mount_point.as_posix())
            if length > best_len:
                best_len = length
                best_fstype = fstype
    return best_fstype


def _is_memory_mount(resolved: Path) -> bool:
    if sys.platform != "linux":
        return True
    fstype = _mount_fstype(resolved)
    return fstype in MEMORY_FSTYPES


def key_on_memory_storage(key_file: Path, environment: dict[str, str]) -> bool:
    """Whether a key file sits on memory-backed storage (Linux tmpfs locations)."""
    resolved = key_file.resolve()
    disk_prefixes = [Path(prefix).resolve() for prefix in DISK_MOUNT_PREFIXES]
    for disk_prefix in disk_prefixes:
        if resolved.is_relative_to(disk_prefix):
            return False
    for root in MEMORY_ROOTS:
        root_path = Path(root).resolve()
        if resolved.is_relative_to(root_path):
            return _is_memory_mount(resolved)
    runtime = environment.get("XDG_RUNTIME_DIR", "")
    if runtime.startswith("/"):
        runtime_path = Path(runtime).resolve()
        if runtime_path == Path("/").resolve() or runtime_path == runtime_path.parent:
            return False
        if any(runtime_path.is_relative_to(disk_prefix) for disk_prefix in disk_prefixes):
            return False
        if resolved.is_relative_to(runtime_path):
            return _is_memory_mount(resolved)
    return False


def sha256_file(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as handle:
        for block in iter(lambda: handle.read(1 << 20), b""):
            digest.update(block)
    return digest.hexdigest()


def check_manifest(assets: Path, version: str) -> str:
    """Check every downloaded asset against SHA256SUMS. Returns the source commit."""
    present: set[str] = set()
    for path in assets.iterdir():
        if path.is_symlink() or not path.is_file():
            raise SealError(f"draft assets directory contains a non-regular file: {path.name}")
        present.add(path.name)
    manifest = assets / MANIFEST
    if MANIFEST not in present:
        raise SealError("the draft has no SHA256SUMS asset")
    try:
        manifest_bytes = _read_bounded_bytes(manifest, MAX_MANIFEST_BYTES, MANIFEST)
        if b"\r" in manifest_bytes:
            raise SealError("SHA256SUMS must use LF line endings")
        manifest_text = manifest_bytes.decode("utf-8")
    except UnicodeDecodeError as error:
        raise SealError("SHA256SUMS is not valid UTF-8") from error
    lines = manifest_text[:-1].split("\n") if manifest_text.endswith("\n") else manifest_text.split("\n")
    rows: dict[str, str] = {}
    for row in lines:
        match = ROW_PATTERN.fullmatch(row)
        if match is None or match[2] in rows:
            raise SealError("SHA256SUMS has a malformed or duplicate row")
        rows[match[2]] = match[1]
    seals = {name for name in present if SEAL_PATTERN.fullmatch(name)}
    if seals:
        raise SealError("the draft already carries seals: " + ", ".join(sorted(seals)))
    unlisted = present - set(rows) - {MANIFEST}
    if unlisted:
        raise SealError("assets not listed in SHA256SUMS: " + ", ".join(sorted(unlisted)))
    for name, expected in rows.items():
        path = assets / name
        if name not in present:
            raise SealError(f"asset listed in SHA256SUMS is missing from the draft: {name}")
        if sha256_file(path) != expected:
            raise SealError(f"asset does not match SHA256SUMS: {name}")
    for name in ("VERSION", "SOURCE_COMMIT"):
        if name not in rows:
            raise SealError(f"SHA256SUMS does not list {name}")
    if _read_bounded_bytes(assets / "VERSION", MAX_SMALL_ASSET_BYTES, "VERSION") != (version + "\n").encode():
        raise SealError("the VERSION asset does not match the requested version")
    try:
        source_bytes = _read_bounded_bytes(assets / "SOURCE_COMMIT", MAX_SMALL_ASSET_BYTES, "SOURCE_COMMIT")
        if b"\r" in source_bytes:
            raise SealError("the SOURCE_COMMIT asset must use LF line endings")
        source = source_bytes.decode("utf-8")
    except UnicodeDecodeError as error:
        raise SealError("the SOURCE_COMMIT asset is not valid UTF-8") from error
    if re.fullmatch(r"[0-9a-f]{40}\n", source) is None:
        raise SealError("the SOURCE_COMMIT asset is not a commit id")
    return source.strip()


def _safe_cli_path(raw: str, label: str) -> Path:
    if not raw or raw.startswith("-"):
        raise SealError(f"{label} must not start with `-`: {raw}")
    return Path(raw)


def seal_release(arguments: argparse.Namespace, run: Run, environment: dict[str, str]) -> dict[str, object]:
    version: str = arguments.version
    repository: str = arguments.repo
    if VERSION_PATTERN.fullmatch(version) is None:
        raise SealError("version must look like vX.Y.Z")
    if REPOSITORY_PATTERN.fullmatch(repository) is None or ".." in repository:
        raise SealError("repository must look like owner/name")
    keyset_path = _safe_cli_path(str(arguments.keyset), "keyset path")
    required = active_keys(keyset_path)
    key_files = [_safe_cli_path(str(key), "key file path") for key in arguments.key]
    if len(key_files) != len(required):
        raise SealError(f"the key set lists {len(required)} active keys; pass exactly one --key for each")
    for key_file in key_files:
        if not key_file.is_file():
            raise SealError(f"key file not found: {key_file}")
        if not arguments.allow_key_on_disk and not key_on_memory_storage(key_file, environment):
            raise SealError(
                f"key file is not on memory-backed storage: {key_file} "
                "(decrypt it under /dev/shm or $XDG_RUNTIME_DIR, or pass --allow-key-on-disk)"
            )
    work = _safe_cli_path(str(arguments.workdir), "work directory")
    if work.exists() or work.is_symlink():
        raise SealError(f"work directory already exists: {work}")

    view = checked(run, [arguments.gh, "release", "view", version, "--repo", repository, "--json", "isDraft,tagName"], "reading the release")
    try:
        release = _loads_unique(view)
        is_draft, tag = release["isDraft"], release["tagName"]
    except (ValueError, KeyError, TypeError) as error:
        raise SealError("gh returned an unreadable release description") from error
    if tag != version:
        raise SealError("gh returned a different release than the one requested")
    if is_draft is not True:
        raise SealError("the release is not a draft; a published release is immutable and cannot be sealed")

    try:
        work.parent.mkdir(parents=True, exist_ok=True)
        work.mkdir(mode=0o700, exist_ok=False)
    except FileExistsError as error:
        raise SealError(f"work directory already exists: {work}") from error
    assets = work / "assets"
    assets.mkdir(mode=0o700)
    checked(run, [arguments.gh, "release", "download", version, "--repo", repository, "--dir", str(assets)], "downloading the draft assets")
    source = check_manifest(assets, version)
    manifest = assets / MANIFEST
    checked(
        run,
        [
            arguments.gh, "attestation", "verify", str(manifest), "--repo", repository,
            "--signer-workflow", f"{repository}/{RELEASE_WORKFLOW}", "--source-digest", source,
            "--source-ref", "refs/heads/main", "--deny-self-hosted-runners",
        ],
        "verifying the build provenance of SHA256SUMS",
    )

    by_id = {key.key_id: key for key in required}
    seals: dict[str, Path] = {}
    seal_directory = work / "seals"
    seal_directory.mkdir(mode=0o700)
    for index, key_file in enumerate(key_files):
        pending = seal_directory / f"pending-{index}.seal.json"
        report_text = checked(run, [arguments.archive, "seal-file", str(manifest), str(key_file), "--out", str(pending)], "sealing SHA256SUMS")
        try:
            key_id = str(_loads_unique(report_text)["key_id"])
        except (ValueError, KeyError, TypeError) as error:
            raise SealError("agentciv-archive returned an unreadable seal report") from error
        if key_id not in by_id:
            pending.unlink(missing_ok=True)
            raise SealError(f"key file {key_file} is not an active key in the release key set")
        if key_id in seals:
            pending.unlink(missing_ok=True)
            raise SealError(f"key file {key_file} repeats a key that was already used")
        final = seal_directory / f"{MANIFEST}.{key_id}.seal.json"
        pending.rename(final)
        seals[key_id] = final

    verify = [arguments.archive, "verify-file-seal-set", str(manifest), "--keys", str(arguments.keyset)]
    for key in required:
        verify += ["--member", str(seals[key.key_id])]
    verdict_text = checked(run, verify, "verifying the seal set")
    try:
        satisfied = _loads_unique(verdict_text)["policy_satisfied"]
    except (ValueError, KeyError, TypeError) as error:
        raise SealError("agentciv-archive returned an unreadable verdict") from error
    if satisfied is not True:
        raise SealError("the seal set does not satisfy the release key set")

    seal_paths = [str(seals[key.key_id]) for key in required]
    upload = [arguments.gh, "release", "upload", version, *seal_paths, "--repo", repository]
    if not arguments.dry_run:
        checked(run, upload, "uploading the seals")
    return {
        "version": version,
        "repository": repository,
        "source_commit": source,
        "manifest_sha256": sha256_file(manifest),
        "sealed_with": [{"name": key.name, "alg": key.alg, "key_id": key.key_id} for key in required],
        "seals": seal_paths,
        "dry_run": bool(arguments.dry_run),
        "uploaded": not arguments.dry_run,
        "upload_command": upload,
        "published": False,
        "next": "Delete the decrypted key files, review the draft, then publish it yourself. This script never publishes.",
        "scope": "Seals show key possession and owner approval of these bytes, not build provenance.",
    }


def parser() -> argparse.ArgumentParser:
    result = argparse.ArgumentParser(description="Seal the SHA256SUMS manifest of a draft release with offline release keys.")
    result.add_argument("version", help="the draft release, vX.Y.Z")
    result.add_argument("--key", action="append", default=[], required=True, help="a decrypted key file on memory-backed storage; once per active key")
    result.add_argument("--keyset", default="release/keys/keyset.json", help="the release key set (default: release/keys/keyset.json)")
    result.add_argument("--repo", default="blisspixel/AgentCiv", help="owner/name (default: blisspixel/AgentCiv)")
    result.add_argument("--workdir", required=True, help="a new directory for downloads and seals; it must not exist")
    result.add_argument("--archive", default="agentciv-archive", help="the agentciv-archive binary, built with pq-seal")
    result.add_argument("--gh", default="gh", help="the GitHub CLI binary")
    result.add_argument("--dry-run", action="store_true", help="do everything except uploading the seals")
    result.add_argument("--allow-key-on-disk", action="store_true", help="accept key files outside /dev/shm, /run, and $XDG_RUNTIME_DIR")
    return result


def main(argv: Sequence[str] | None = None, run: Run = system_run) -> int:
    arguments = parser().parse_args(argv)
    try:
        report = seal_release(arguments, run, dict(os.environ))
    except SealError as error:
        print(f"refused: {error}", file=sys.stderr)
        return 1
    print(json.dumps(report, indent=2))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
