"""Refresh the release notice inventory, notices file and CBOM libraries for the current lock.

Usage: python release/refresh_notices.py [--root PATH] [--date YYYY-MM-DD] [--check]

The workspace follows the latest release of every dependency and the stable Rust
channel, so Cargo.lock and the toolchain change often. This tool keeps
release/NOTICE_INVENTORY.json, release/THIRD_PARTY_NOTICES.txt and the library
components of release/CBOM.cdx.json in step with them, using only the standard
library:

- A registry package in Cargo.lock without an inventory entry gets one. Its exact
  locked .crate archive is read from the Cargo registry cache (running
  `cargo fetch --locked` first when an archive is missing), checked against the
  Cargo.lock SHA-256, and its license, notice, copyright and authors files plus
  distinct copyright-bearing source comment blocks are appended to the notices
  file as original bytes.
- An inventory entry whose package left the lock is removed. Its earlier bytes stay
  in the notices file, listed under retained_superseded_sections.
- When the installed rustc differs from the recorded compiler, every recorded
  share/doc notice is re-read from the installed sysroot. Changed bytes are
  appended and the slice moves to them.
- A CBOM library whose version left the lock moves to the single new locked
  version of the same crate.

Every append happens after every earlier byte, so earlier offsets and slice hashes
never change. A step record named automated_refresh_<date> describes the change.
The tool does not review licenses. A package whose archive has no notice file is
written with a release blocker so that the repository checker fails until a person
supplements it. --check reports what would change and exits 1 if anything would.
"""

from __future__ import annotations

import argparse
import datetime
import hashlib
import io
import json
import os
import re
import subprocess
import sys
import tarfile
import tempfile
import tomllib
from collections.abc import Callable
from dataclasses import dataclass, field
from pathlib import Path
from typing import Any

MAX_MEMBER_BYTES = 16 * 1024 * 1024
MAX_ARCHIVE_UNCOMPRESSED_BYTES = 64 * 1024 * 1024
MAX_ARCHIVE_MEMBERS = 20_000

REGISTRY = "registry+https://github.com/rust-lang/crates.io-index"
INVENTORY = "release/NOTICE_INVENTORY.json"
NOTICES = "release/THIRD_PARTY_NOTICES.txt"
CBOM = "release/CBOM.cdx.json"
NOTICE_RE = re.compile(r"^(licen[cs]e|copying|notice|notices|copyright|unlicense|authors)([-._].*)?$", re.IGNORECASE)
SOURCE_EXTS = (".rs", ".c", ".h", ".cc", ".S", ".s")
COMPILER_NOTICE_GLOBS = (
    "share/doc/*/LICENSE*",
    "share/doc/rust/COPYRIGHT*",
    "share/doc/rust/licenses/*",
)
AUTOMATED_REVIEW = (
    "Automated refresh: license expression and original notice files recorded from the exact locked "
    "archive, which matched its Cargo.lock SHA-256. All conjunctive notices are retained. This is a "
    "record of original bytes, not a separate human license review."
)

Package = tuple[str, str]
Json = dict[str, Any]


class RefreshError(Exception):
    """The inventory cannot be refreshed without a person's decision."""


def sha256(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def lock_packages(lock_text: str) -> dict[Package, str]:
    """Registry packages in a Cargo.lock and their archive SHA-256."""
    data = tomllib.loads(lock_text)
    return {
        (package["name"], package["version"]): package.get("checksum", "")
        for package in data.get("package", [])
        if package.get("source") == REGISTRY
    }


def is_notice(relative: str) -> bool:
    parts = relative.split("/")
    if any(part.lower() in ("licenses", "licences") for part in parts[:-1]):
        return True
    return bool(NOTICE_RE.match(parts[-1]))


def notice_kind(relative: str) -> str:
    base = relative.rsplit("/", 1)[-1].lower()
    if base.startswith(("authors", "copyright", "notice")):
        return "copyright_or_authors_notice"
    return "license_text"


def comment_blocks(text: str) -> list[tuple[int, str]]:
    """Byte offset and text of each contiguous // run or /* */ block."""
    blocks: list[tuple[int, str]] = []
    lines = text.splitlines(keepends=True)
    offset = 0
    index = 0
    while index < len(lines):
        stripped = lines[index].lstrip()
        if stripped.startswith(("//", "/*")):
            start = offset
            block: list[str] = []
            line_comment = stripped.startswith("//")
            while index < len(lines):
                line = lines[index]
                if line_comment and not line.lstrip().startswith("//"):
                    break
                block.append(line)
                offset += len(line.encode())
                index += 1
                if not line_comment and "*/" in line:
                    break
            blocks.append((start, "".join(block)))
            continue
        offset += len(lines[index].encode())
        index += 1
    return blocks


@dataclass
class Aggregate:
    """The notices file, growing only at its end."""

    data: bytearray

    def append(self, label: str, body: bytes) -> tuple[int, int]:
        self.data += f"\n===== {label} =====\n".encode()
        offset = len(self.data)
        self.data += body + b"\n"
        return offset, len(body)


@dataclass
class Changes:
    added: list[str] = field(default_factory=list)
    removed: list[str] = field(default_factory=list)
    retained: list[Json] = field(default_factory=list)
    without_notices: list[str] = field(default_factory=list)
    compiler: str | None = None
    cbom: list[str] = field(default_factory=list)
    windows_changed: list[str] = field(default_factory=list)

    def any(self) -> bool:
        return bool(self.added or self.removed or self.compiler or self.cbom or self.windows_changed)


def _loads_unique(text: str) -> Any:
    def reject_duplicates(pairs: list[tuple[str, Any]]) -> dict[str, Any]:
        result: dict[str, Any] = {}
        for key, value in pairs:
            if key in result:
                raise RefreshError(f"duplicate JSON key: {key}")
            result[key] = value
        return result

    return json.loads(text, object_pairs_hook=reject_duplicates)


def _validate_archive_relative(name: str, version: str, relative: str) -> None:
    if not relative or relative.startswith("/") or "\\" in relative or "\x00" in relative:
        raise RefreshError(f"{name} {version}: unsafe archive member path: {relative!r}")
    parts = relative.split("/")
    if any(part in ("", ".", "..") for part in parts):
        raise RefreshError(f"{name} {version}: unsafe archive member path: {relative!r}")


def archive_members(name: str, version: str, raw: bytes) -> dict[str, bytes]:
    prefix = f"{name}-{version}/"
    # Generated Windows API bindings. Allow exactly the measured unpacked
    # bytes for this verified archive only. Keep all member checks in force.
    byte_limit = MAX_ARCHIVE_UNCOMPRESSED_BYTES
    if (name, version) == ("windows", "0.62.2") and sha256(raw) == (
        "527fadee13e0c05939a6a05d5bd6eec6cd2e3dbd648b9f8e447c6518133d8580"
    ):
        byte_limit = 114_212_919
    members: dict[str, bytes] = {}
    total_bytes = 0
    member_count = 0
    with tarfile.open(fileobj=io.BytesIO(raw), mode="r:gz") as tar:
        for member in tar:
            member_count += 1
            if member_count > MAX_ARCHIVE_MEMBERS:
                raise RefreshError(f"{name} {version}: archive exceeds member count limit")
            if not member.name.startswith(prefix):
                continue
            relative = member.name[len(prefix):]
            if not member.isfile():
                continue
            _validate_archive_relative(name, version, relative)
            if relative in members:
                raise RefreshError(f"{name} {version}: duplicate archive member: {relative}")
            if member.size < 0 or member.size > MAX_MEMBER_BYTES:
                raise RefreshError(f"{name} {version}: archive member exceeds size limit: {member.name}")
            extracted = tar.extractfile(member)
            if extracted is not None:
                data = extracted.read(MAX_MEMBER_BYTES + 1)
                if len(data) > MAX_MEMBER_BYTES:
                    raise RefreshError(f"{name} {version}: archive member exceeds size limit: {member.name}")
                total_bytes += len(data)
                if total_bytes > byte_limit:
                    raise RefreshError(f"{name} {version}: uncompressed archive exceeds size limit")
                members[relative] = data
    if "Cargo.toml" not in members:
        raise RefreshError(f"{name} {version}: archive has no Cargo.toml")
    return members


def new_entry(name: str, version: str, raw: bytes, checksum: str, aggregate: Aggregate, windows: bool) -> Json:
    if sha256(raw) != checksum:
        raise RefreshError(f"{name} {version}: archive SHA-256 does not match Cargo.lock")
    members = archive_members(name, version, raw)
    package = tomllib.loads(members["Cargo.toml"].decode()).get("package", {})
    notices: list[Json] = []
    for relative in sorted(members):
        if relative in ("Cargo.toml", "Cargo.toml.orig", "Cargo.lock") or not is_notice(relative):
            continue
        data = members[relative]
        if not data:
            continue
        offset, length = aggregate.append(f"{name}-{version} / {relative}", data)
        notices.append({
            "filename": relative,
            "sha256": sha256(data),
            "byte_offset": offset,
            "byte_length": length,
            "kind": notice_kind(relative),
        })
    # Distinct blocks, deduplicated by exact text within the package.
    seen: set[str] = set()
    for relative in sorted(members):
        if not relative.endswith(SOURCE_EXTS):
            continue
        data = members[relative]
        try:
            text = data.decode()
        except UnicodeDecodeError:
            continue
        for start, block in comment_blocks(text):
            if "copyright" not in block.lower() or block in seen:
                continue
            seen.add(block)
            block_bytes = block.encode()
            offset, length = aggregate.append(f"{name}-{version} / {relative} (source header @{start})", block_bytes)
            notices.append({
                "filename": relative,
                "source_byte_offset": start,
                "source_file_sha256": sha256(data),
                "sha256": sha256(block_bytes),
                "byte_offset": offset,
                "byte_length": length,
                "kind": "original_source_header",
            })
    has_files = any(notice["kind"] != "original_source_header" for notice in notices)
    return {
        "name": name,
        "version": version,
        "source": REGISTRY,
        "registry_archive_sha256": checksum,
        "source_available": True,
        "license": package.get("license"),
        "license_file": package.get("license-file"),
        "source_manifest": {"filename": "Cargo.toml", "sha256": sha256(members["Cargo.toml"])},
        "source_notices": notices,
        "notice_status": "source_notice_files_found_review_required" if has_files else "no_notice_file_in_archive",
        "included_in_native_windows_metadata": windows,
        "cached_archive_verified": True,
        "applicability_review": AUTOMATED_REVIEW,
    }


def vcs_commit(members: dict[str, bytes]) -> tuple[str, str] | None:
    raw = members.get(".cargo_vcs_info.json")
    if raw is None:
        return None
    try:
        info = json.loads(raw)
    except (ValueError, UnicodeDecodeError):
        return None
    if not isinstance(info, dict):
        return None
    git = info.get("git")
    if not isinstance(git, dict):
        return None
    commit = git.get("sha1")
    if not isinstance(commit, str) or not re.fullmatch(r"[0-9a-f]{40}", commit):
        return None
    return commit, sha256(raw)


def supplement_from_sibling(
    entry: Json,
    raw: bytes,
    lock: dict[Package, str],
    read_archive: Callable[[str, str], bytes],
    aggregate: Aggregate,
) -> None:
    """Supplement a package without notice files from a same-commit locked sibling.

    A workspace crate often publishes without the repository LICENSE that its
    sibling crates carry. When another locked package from the same family was
    published from the exact same VCS commit with the same license expression,
    its license files are the repository's files at that commit, so they are
    appended for this package and recorded as a supplement.
    """
    entry_license = entry.get("license")
    if not isinstance(entry_license, str) or not entry_license.strip():
        return
    name, version = entry["name"], entry["version"]
    found = vcs_commit(archive_members(name, version, raw))
    if found is None:
        return
    commit, vcs_sha = found
    family = name.split("-")[0].split("_")[0]
    for sibling, sibling_version in sorted(lock):
        if sibling == name or sibling.split("-")[0].split("_")[0] != family:
            continue
        sibling_raw = read_archive(sibling, sibling_version)
        expected_checksum = lock[(sibling, sibling_version)]
        if sha256(sibling_raw) != expected_checksum:
            raise RefreshError(
                f"{sibling} {sibling_version}: sibling archive SHA-256 does not match Cargo.lock"
            )
        members = archive_members(sibling, sibling_version, sibling_raw)
        sibling_package = tomllib.loads(members["Cargo.toml"].decode()).get("package", {})
        if sibling_package.get("license") != entry_license:
            continue
        sibling_commit = vcs_commit(members)
        if sibling_commit is None or sibling_commit[0] != commit:
            continue
        licenses = [rel for rel in sorted(members) if "/" not in rel and is_notice(rel) and notice_kind(rel) == "license_text" and members[rel]]
        if not licenses:
            continue
        for relative in licenses:
            data = members[relative]
            offset, length = aggregate.append(f"{name}-{version} / {relative} (from {sibling}-{sibling_version})", data)
            entry["source_notices"].append({
                "filename": relative,
                "sha256": sha256(data),
                "byte_offset": offset,
                "byte_length": length,
                "kind": "license_text",
                "source_kind": "same_commit_locked_sibling",
                "vcs_commit": commit,
                "published_crate_member": False,
                "applicability_evidence": {
                    "same_commit_locked_sibling": f"{sibling} {sibling_version}",
                    "sibling_license": sibling_package.get("license"),
                    "sibling_member": relative,
                },
            })
        entry["source_vcs"] = {
            "commit": commit,
            "metadata_filename": ".cargo_vcs_info.json",
            "metadata_sha256": vcs_sha,
            "locked_archive_member_verified": True,
        }
        entry["notice_status"] = "source_notice_files_found_review_required"
        entry["notice_review_note"] = (
            f"The published archive has no license file. Supplemented with the license files of {sibling} "
            f"{sibling_version}, published from the same VCS commit {commit} under the same license expression."
        )
        return


def refresh_compiler(inventory: Json, aggregate: Aggregate, rustc: Json, sysroot: Path) -> str | None:
    """Re-record the compiler notices when the installed toolchain differs."""
    compiler = inventory["compiler"]
    metadata = compiler["metadata"]
    if metadata.get("version_line") == rustc["version_line"]:
        return None
    previous = metadata.get("version_line")
    recorded = {notice["filename"]: notice for notice in compiler["source_notices"]}
    resolved_sysroot = sysroot.resolve()
    found_set: set[str] = set()
    for pattern in COMPILER_NOTICE_GLOBS:
        for path in sysroot.glob(pattern):
            if path.is_symlink():
                raise RefreshError(f"installed toolchain notice path is a symlink: {path}")
            if not path.is_file():
                continue
            if not path.resolve().is_relative_to(resolved_sysroot):
                raise RefreshError(f"installed toolchain notice escapes sysroot: {path}")
            found_set.add(path.relative_to(sysroot).as_posix())
    found = sorted(found_set)
    kept: list[Json] = [notice for name, notice in recorded.items() if not name.startswith("share/doc/")]
    missing = sorted(name for name in recorded if name.startswith("share/doc/") and name not in found)
    if missing:
        raise RefreshError("installed toolchain lacks recorded notice files: " + ", ".join(missing))
    toolchain: list[Json] = []
    release = rustc["release"]
    for name in found:
        data = (sysroot / name).read_bytes()
        notice = recorded.get(name)
        if notice is not None and notice["sha256"] == sha256(data):
            toolchain.append(notice)
            continue
        offset, length = aggregate.append(f"rust-toolchain-{release} / {name}", data)
        toolchain.append({"filename": name, "sha256": sha256(data), "byte_offset": offset, "byte_length": length})
    compiler["source_notices"] = toolchain + kept
    compiler["metadata"] = {**metadata, **rustc}
    compiler["notice_scope"] = re.sub(r"Rust \d+\.\d+\.\d+", f"Rust {release}", compiler.get("notice_scope", ""))
    inventory["scope"] = re.sub(r"Rust \d+\.\d+\.\d+", f"Rust {release}", inventory.get("scope", ""))
    return f"{previous} -> {rustc['version_line']}"


def refresh_cbom(cbom_text: str, lock: set[Package]) -> tuple[str, list[str]]:
    """Move each CBOM library whose version left the lock to the one new locked version."""
    cbom = _loads_unique(cbom_text)
    listed_list = [(c["name"], c["version"]) for c in cbom.get("components", []) if c.get("type") == "library"]
    listed = set(listed_list)
    if len(listed) != len(listed_list):
        raise RefreshError(f"{CBOM}: duplicate library component entries before refresh")
    moves: list[str] = []
    claimed: set[Package] = set(listed)
    text = cbom_text
    for name, version in sorted(listed):
        if (name, version) in lock:
            continue
        candidates = sorted(v for n, v in lock if n == name and (n, v) not in claimed)
        if len(candidates) != 1:
            raise RefreshError(f"{CBOM}: library {name} {version} left the lock; choose among {candidates or 'no versions'} by hand")
        new = candidates[0]
        claimed.add((name, new))
        text = text.replace(f"pkg:cargo/{name}@{version}\"", f"pkg:cargo/{name}@{new}\"")
        text = text.replace(f"({name} {version})", f"({name} {new})")
        text = text.replace(
            f"\"name\": \"{name}\",\n      \"version\": \"{version}\"",
            f"\"name\": \"{name}\",\n      \"version\": \"{new}\"",
        )
        moves.append(f"{name}:{version} -> {name}:{new}")
    after = _loads_unique(text)
    after_list = [(c["name"], c["version"]) for c in after.get("components", []) if c.get("type") == "library"]
    if len(set(after_list)) != len(after_list):
        raise RefreshError(f"{CBOM}: rewrite produced duplicate library components")
    still = set(after_list) - lock
    if still:
        raise RefreshError(f"{CBOM}: could not rewrite library versions {sorted(still)}")
    return text, moves


def step_key(inventory: Json, today: str) -> str:
    base = "automated_refresh_" + today.replace("-", "_")
    key, count = base, 1
    while key in inventory:
        count += 1
        key = f"{base}_{count}"
    return key


def active_counts(inventory: Json) -> dict[str, int]:
    """Count referenced sections, excluding superseded bytes preserved for audit."""
    entries = inventory["entries"]
    notices = [notice for entry in entries for notice in entry["source_notices"]]
    headers = sum(n.get("kind") == "original_source_header" for n in notices)
    supplements = sum(n.get("published_crate_member") is False for n in notices)
    canonical = sum(n.get("source_kind") == "canonical_license_text" for n in notices)
    compiler = inventory["compiler"]["source_notices"]
    toolchain = sum(n["filename"].startswith("share/doc/") for n in compiler)
    providers = sum(n.get("kind") == "provider_license_readable_text" for n in compiler)
    other = sum(len(entry["source_notices"]) for entry in inventory.get("non_crate_sources", []))
    return {
        "locked_registry_packages": len(entries),
        "available_crate_sources": sum(entry.get("source_available", True) for entry in entries),
        "crate_source_notice_files": len(notices) - headers - supplements - canonical,
        "supplemental_repository_notice_files": supplements,
        "canonical_license_texts": canonical,
        "additional_original_source_headers": headers,
        "source_notice_sections_including_headers": len(notices),
        "compiler_notice_files": toolchain,
        "provider_notice_files": providers,
        "non_crate_notice_sections": other,
        "total_embedded_source_sections": len(notices) + toolchain + providers + other,
    }


def refresh(
    root: Path,
    *,
    read_archive: Callable[[str, str], bytes],
    windows_packages: set[Package],
    rustc: Json | None,
    sysroot: Path | None,
    today: str,
) -> tuple[Changes, dict[str, bytes]]:
    """Compute the refreshed files. Returns the changes and the new file bytes by path."""
    inventory: Json = json.loads((root / INVENTORY).read_text(encoding="utf-8"))
    original = (root / NOTICES).read_bytes()
    if sha256(original) != inventory["notices_sha256"]:
        raise RefreshError(f"{NOTICES} does not match notices_sha256; refresh from a consistent state")
    lock_bytes = (root / "Cargo.lock").read_bytes()
    lock_text = lock_bytes.decode("utf-8")
    lock = lock_packages(lock_text)
    toolchain_sha = sha256((root / "rust-toolchain.toml").read_bytes())
    aggregate = Aggregate(bytearray(original))
    changes = Changes()
    entries: list[Json] = inventory["entries"]
    current = {(entry["name"], entry["version"]) for entry in entries}
    kept: list[Json] = []
    for entry in entries:
        package = (entry["name"], entry["version"])
        if package in lock:
            windows = package in windows_packages
            if entry.get("included_in_native_windows_metadata") != windows:
                entry["included_in_native_windows_metadata"] = windows
                changes.windows_changed.append(f"{package[0]}:{package[1]}")
            kept.append(entry)
            continue
        changes.removed.append(f"{package[0]}:{package[1]}")
        for notice in entry["source_notices"]:
            changes.retained.append({
                "package": f"{package[0]}:{package[1]}",
                "filename": notice["filename"],
                "byte_offset": notice["byte_offset"],
                "byte_length": notice["byte_length"],
                "sha256": notice["sha256"],
            })
    for name, version in sorted(set(lock) - current):
        raw_archive = read_archive(name, version)
        entry = new_entry(name, version, raw_archive, lock[(name, version)], aggregate,
                          (name, version) in windows_packages)
        kept.append(entry)
        changes.added.append(f"{name}:{version}")
        if entry["notice_status"] != "source_notice_files_found_review_required":
            supplement_from_sibling(entry, raw_archive, lock, read_archive, aggregate)
        if entry["notice_status"] != "source_notice_files_found_review_required":
            changes.without_notices.append(f"{name}:{version}")
    kept.sort(key=lambda entry: (entry["name"], entry["version"]))
    inventory["entries"] = kept

    if rustc is not None and sysroot is not None:
        changes.compiler = refresh_compiler(inventory, aggregate, rustc, sysroot)

    cbom_text = (root / CBOM).read_text(encoding="utf-8")
    new_cbom, changes.cbom = refresh_cbom(cbom_text, set(lock))

    lock_sha = sha256(lock_bytes)
    files: dict[str, bytes] = {}
    # A workspace tool can join a release without adding a registry dependency.
    workspace = [
        {"name": package["name"], "version": package["version"]}
        for package in tomllib.loads(lock_text).get("package", [])
        if "source" not in package
    ]
    workspace_key = "workspace_packages_excluded_from_third_party_inventory"
    counts = active_counts(inventory)
    if (not changes.any() and inventory["source_lock_sha256"] == lock_sha
            and inventory["toolchain_file_sha256"] == toolchain_sha and inventory.get(workspace_key) == workspace
            and inventory["counts"] == counts):
        return changes, files
    inventory[workspace_key] = workspace
    inventory["counts"] = counts
    inventory["scope"] = re.sub(r"All \d+ exact-lock", f"All {len(kept)} exact-lock", inventory["scope"])
    blockers: list[Json] = inventory.setdefault("release_blockers", [])
    for missing in changes.without_notices:
        blockers.append({
            "package": missing,
            "reason": "The locked archive has no license or notice file. Supplement original notice bytes from the "
                      "exact upstream source by hand, then remove this blocker.",
        })
    previous_lock = inventory["source_lock_sha256"]
    previous_notices = inventory["notices_sha256"]
    inventory["source_lock_sha256"] = lock_sha
    inventory["toolchain_file_sha256"] = toolchain_sha
    inventory["notices_sha256"] = sha256(bytes(aggregate.data))
    inventory["source_review_date"] = today
    inventory[step_key(inventory, today)] = {
        "refreshed": today,
        "method": "release/refresh_notices.py",
        "previous_lock_sha256": previous_lock,
        "current_lock_sha256": lock_sha,
        "previous_notices_sha256": previous_notices,
        "previous_notices_bytes": len(original),
        "current_notices_bytes": len(aggregate.data),
        "new_or_updated_packages": changes.added,
        "removed_or_superseded_packages": changes.removed,
        "retained_superseded_sections": changes.retained,
        "packages_without_selected_notice_files": changes.without_notices,
        "native_windows_membership_changed": changes.windows_changed,
        "compiler_change": changes.compiler,
        "cbom_library_moves": changes.cbom,
        "append_method": "New sections were appended after every earlier byte of THIRD_PARTY_NOTICES.txt; all "
                         "earlier bytes, byte offsets and slice hashes are unchanged. Removed packages' sections "
                         "remain in the file at the byte ranges listed in retained_superseded_sections and no "
                         "entry references them.",
        "review_scope": "Automated record of original bytes from exact locked archives and the installed "
                        "toolchain. It is not a license review; cargo deny check advisories and the repository "
                        "checker run on the result in CI.",
    }
    files[INVENTORY] = (json.dumps(inventory, indent=2, ensure_ascii=False) + "\n").encode()
    files[NOTICES] = bytes(aggregate.data)
    if new_cbom != cbom_text:
        files[CBOM] = new_cbom.encode()
    return changes, files


def registry_reader(root: Path) -> Callable[[str, str], bytes]:
    fetched = False
    expected_checksums: dict[Package, str] = {}
    lock_file = root / "Cargo.lock"
    if lock_file.is_file() and not lock_file.is_symlink():
        try:
            expected_checksums = lock_packages(lock_file.read_text(encoding="utf-8"))
        except (OSError, ValueError):
            expected_checksums = {}

    def read(name: str, version: str) -> bytes:
        nonlocal fetched
        if "/" in name or "\\" in name or "/" in version or "\\" in version:
            raise RefreshError(f"{name} {version}: invalid package name or version")
        crate_name = f"{name}-{version}.crate"
        expected = expected_checksums.get((name, version))
        for attempt in range(2):
            home = Path(os.environ.get("CARGO_HOME", Path.home() / ".cargo"))
            cache_root = home / "registry" / "cache"
            fallback: bytes | None = None
            if cache_root.is_dir() and not cache_root.is_symlink():
                for entry in sorted(cache_root.iterdir()):
                    if entry.is_symlink() or not entry.is_dir():
                        continue
                    candidate = entry / crate_name
                    if candidate.is_symlink() or not candidate.is_file():
                        continue
                    data = candidate.read_bytes()
                    if expected and sha256(data) == expected:
                        return data
                    if fallback is None:
                        fallback = data
            if fallback is not None:
                return fallback
            if attempt == 0 and not fetched:
                subprocess.run(["cargo", "fetch", "--locked"], cwd=root, check=True)
                fetched = True
        raise RefreshError(f"{name} {version}: no archive in the Cargo registry cache after cargo fetch --locked")

    return read


def windows_packages(root: Path) -> set[Package]:
    output = subprocess.run(
        ["cargo", "metadata", "--locked", "--format-version", "1", "--filter-platform", "x86_64-pc-windows-msvc"],
        cwd=root, check=True, capture_output=True,
    ).stdout
    meta = json.loads(output)
    ids = {node["id"] for node in meta["resolve"]["nodes"]}
    return {(p["name"], p["version"]) for p in meta["packages"] if p["id"] in ids and p.get("source") == REGISTRY}


def installed_rustc(root: Path) -> tuple[Json, Path]:
    verbose = subprocess.run(["rustc", "-vV"], cwd=root, check=True, capture_output=True, text=True).stdout
    lines = verbose.splitlines()
    info: Json = {"version_line": lines[0].strip()}
    for line in lines[1:]:
        key, _, value = line.partition(": ")
        if value:
            info[key.strip()] = value.strip()
    info["cargo_version"] = subprocess.run(
        ["cargo", "-V"], cwd=root, check=True, capture_output=True, text=True
    ).stdout.strip()
    sysroot = subprocess.run(["rustc", "--print", "sysroot"], cwd=root, check=True, capture_output=True, text=True)
    return info, Path(sysroot.stdout.strip())


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--root", type=Path, default=Path(__file__).resolve().parent.parent)
    parser.add_argument("--date", default=datetime.date.today().isoformat())
    parser.add_argument("--check", action="store_true", help="report and exit 1 if a refresh is needed")
    parser.add_argument("--no-compiler", action="store_true", help="leave the recorded compiler notices unchanged")
    args = parser.parse_args(argv)
    if not re.fullmatch(r"\d{4}-\d{2}-\d{2}", args.date):
        parser.error("--date must be YYYY-MM-DD")
    root: Path = args.root
    try:
        rustc, sysroot = (None, None) if args.no_compiler else installed_rustc(root)
        changes, files = refresh(
            root,
            read_archive=registry_reader(root),
            windows_packages=windows_packages(root),
            rustc=rustc,
            sysroot=sysroot,
            today=args.date,
        )
    except (RefreshError, subprocess.CalledProcessError) as error:
        print(f"refresh_notices: {error}", file=sys.stderr)
        return 2
    report = {
        "added": changes.added,
        "removed": changes.removed,
        "without_notice_files": changes.without_notices,
        "compiler": changes.compiler,
        "cbom": changes.cbom,
        "files": sorted(files),
    }
    print(json.dumps(report, indent=2))
    if args.check:
        return 1 if files else 0
    # Write the aggregate notices file atomically before the inventory that indexes into it.
    write_order = [path for path in (NOTICES, CBOM, INVENTORY) if path in files]
    write_order.extend(path for path in files if path not in write_order)
    for relative in write_order:
        target = root / relative
        fd, temp_name = tempfile.mkstemp(prefix=f".{target.name}.", suffix=".tmp", dir=target.parent)
        try:
            with os.fdopen(fd, "wb") as handle:
                handle.write(files[relative])
            os.replace(temp_name, target)
        except BaseException:
            Path(temp_name).unlink(missing_ok=True)
            raise
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
