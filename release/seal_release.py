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

Run = Callable[[Sequence[str]], "subprocess.CompletedProcess[str]"]

MANIFEST = "SHA256SUMS"
RELEASE_WORKFLOW = ".github/workflows/release.yml"
VERSION_PATTERN = re.compile(r"v[0-9]+\.[0-9]+\.[0-9]+")
REPOSITORY_PATTERN = re.compile(r"[A-Za-z0-9_.-]{1,100}/[A-Za-z0-9_.-]{1,100}")
ROW_PATTERN = re.compile(r"([0-9a-f]{64})  ([A-Za-z0-9_.-]+)")
KEY_ID_PATTERN = re.compile(r"[0-9a-f]{64}")
SEAL_PATTERN = re.compile(r"SHA256SUMS\.[0-9a-f]{64}\.seal\.json")
MEMORY_ROOTS = ("/dev/shm", "/run")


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


def active_keys(keyset_path: Path) -> list[ActiveKey]:
    try:
        keyset = json.loads(keyset_path.read_text(encoding="utf-8"))
        keys = keyset["keys"]
        active = [
            ActiveKey(str(key["name"]), str(key["alg"]), str(key["key_id"]))
            for key in keys
            if key["status"] == "active"
        ]
    except (OSError, ValueError, KeyError, TypeError) as error:
        raise SealError(f"release key set is unreadable: {keyset_path}") from error
    if not active:
        raise SealError("no release key has been created yet: the key set lists no active key")
    for key in active:
        if KEY_ID_PATTERN.fullmatch(key.key_id) is None:
            raise SealError("release key set holds a malformed key_id")
    return active


def key_on_memory_storage(key_file: Path, environment: dict[str, str]) -> bool:
    """Whether a key file sits on memory-backed storage (Linux tmpfs locations)."""
    resolved = key_file.resolve()
    roots = [Path(root) for root in MEMORY_ROOTS]
    runtime = environment.get("XDG_RUNTIME_DIR", "")
    if runtime.startswith("/"):
        roots.append(Path(runtime))
    return any(resolved.is_relative_to(root.resolve()) for root in roots)


def sha256_file(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as handle:
        for block in iter(lambda: handle.read(1 << 20), b""):
            digest.update(block)
    return digest.hexdigest()


def check_manifest(assets: Path, version: str) -> str:
    """Check every downloaded asset against SHA256SUMS. Returns the source commit."""
    manifest = assets / MANIFEST
    if not manifest.is_file():
        raise SealError("the draft has no SHA256SUMS asset")
    rows: dict[str, str] = {}
    for row in manifest.read_text(encoding="utf-8").splitlines():
        match = ROW_PATTERN.fullmatch(row)
        if match is None or match[2] in rows:
            raise SealError("SHA256SUMS has a malformed or duplicate row")
        rows[match[2]] = match[1]
    present = {path.name for path in assets.iterdir()}
    seals = {name for name in present if SEAL_PATTERN.fullmatch(name)}
    if seals:
        raise SealError("the draft already carries seals: " + ", ".join(sorted(seals)))
    unlisted = present - set(rows) - {MANIFEST}
    if unlisted:
        raise SealError("assets not listed in SHA256SUMS: " + ", ".join(sorted(unlisted)))
    for name, expected in rows.items():
        path = assets / name
        if not path.is_file():
            raise SealError(f"asset listed in SHA256SUMS is missing from the draft: {name}")
        if sha256_file(path) != expected:
            raise SealError(f"asset does not match SHA256SUMS: {name}")
    for name in ("VERSION", "SOURCE_COMMIT"):
        if name not in rows:
            raise SealError(f"SHA256SUMS does not list {name}")
    if (assets / "VERSION").read_bytes() != (version + "\n").encode():
        raise SealError("the VERSION asset does not match the requested version")
    source = (assets / "SOURCE_COMMIT").read_text(encoding="utf-8")
    if re.fullmatch(r"[0-9a-f]{40}\n", source) is None:
        raise SealError("the SOURCE_COMMIT asset is not a commit id")
    return source.strip()


def seal_release(arguments: argparse.Namespace, run: Run, environment: dict[str, str]) -> dict[str, object]:
    version: str = arguments.version
    repository: str = arguments.repo
    if VERSION_PATTERN.fullmatch(version) is None:
        raise SealError("version must look like vX.Y.Z")
    if REPOSITORY_PATTERN.fullmatch(repository) is None:
        raise SealError("repository must look like owner/name")
    required = active_keys(Path(arguments.keyset))
    key_files = [Path(key) for key in arguments.key]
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
    work = Path(arguments.workdir)
    if work.exists():
        raise SealError(f"work directory already exists: {work}")

    view = checked(run, [arguments.gh, "release", "view", version, "--repo", repository, "--json", "isDraft,tagName"], "reading the release")
    try:
        release = json.loads(view)
        is_draft, tag = release["isDraft"], release["tagName"]
    except (ValueError, KeyError, TypeError) as error:
        raise SealError("gh returned an unreadable release description") from error
    if tag != version:
        raise SealError("gh returned a different release than the one requested")
    if is_draft is not True:
        raise SealError("the release is not a draft; a published release is immutable and cannot be sealed")

    assets = work / "assets"
    assets.mkdir(parents=True)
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
    seal_directory.mkdir()
    for index, key_file in enumerate(key_files):
        pending = seal_directory / f"pending-{index}.seal.json"
        report_text = checked(run, [arguments.archive, "seal-file", str(manifest), str(key_file), "--out", str(pending)], "sealing SHA256SUMS")
        try:
            key_id = str(json.loads(report_text)["key_id"])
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
        satisfied = json.loads(verdict_text)["policy_satisfied"]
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
