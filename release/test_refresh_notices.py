"""Offline tests for the notice inventory refresh. No network, cargo, or registry cache."""

from __future__ import annotations

import hashlib
import io
import json
import subprocess
import tarfile
import tempfile
import unittest
from collections.abc import Callable
from pathlib import Path
from typing import Any
from unittest import mock

from release import refresh_notices as rn

COMMIT = "a" * 40
OTHER = "b" * 40


def crate(name: str, version: str, files: dict[str, bytes], license_expr: str = "MIT", commit: str | None = None) -> bytes:
    members = dict(files)
    members["Cargo.toml"] = f'[package]\nname = "{name}"\nversion = "{version}"\nlicense = "{license_expr}"\n'.encode()
    if commit is not None:
        members[".cargo_vcs_info.json"] = json.dumps({"git": {"sha1": commit}, "path_in_vcs": name}).encode()
    buffer = io.BytesIO()
    with tarfile.open(fileobj=buffer, mode="w:gz") as tar:
        for relative, data in members.items():
            info = tarfile.TarInfo(f"{name}-{version}/{relative}")
            info.size = len(data)
            tar.addfile(info, io.BytesIO(data))
        directory = tarfile.TarInfo(f"{name}-{version}/src")
        directory.type = tarfile.DIRTYPE
        tar.addfile(directory)
    return buffer.getvalue()


def sha(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


class Repo:
    """A minimal repository with an inventory, notices file, lock, toolchain file and CBOM."""

    def __init__(self, root: Path) -> None:
        self.root = root
        (root / "release").mkdir()
        self.archives: dict[tuple[str, str], bytes] = {}
        old_license = b"MIT License old\n"
        self.notices = bytearray(b"Introduction\n")
        self.notices += b"\n===== old-1.0.0 / LICENSE =====\n"
        old_offset = len(self.notices)
        self.notices += old_license + b"\n"
        self.notices += b"\n===== old-1.0.0 / src/lib.rs (source header @0) =====\n"
        header = b"// Copyright old\n"
        header_offset = len(self.notices)
        self.notices += header + b"\n"
        doc = b"rust license\n"
        self.notices += b"\n===== rust / share/doc/rust/COPYRIGHT.html =====\n"
        doc_offset = len(self.notices)
        self.notices += doc + b"\n"
        self.inventory: dict[str, Any] = {
            "status": "reviewed_complete",
            "workspace_packages_excluded_from_third_party_inventory": [
                {"name": "agentciv-local", "version": "0.1.0"},
            ],
            "scope": "All 2 exact-lock registry packages; Rust 1.0.0 toolchain notices.",
            "source_lock_sha256": "",
            "toolchain_file_sha256": "",
            "notices_sha256": sha(bytes(self.notices)),
            "counts": {
                "locked_registry_packages": 2,
                "available_crate_sources": 2,
                "crate_source_notice_files": 1,
                "compiler_notice_files": 1,
                "total_embedded_source_sections": 3,
                "additional_original_source_headers": 1,
                "source_notice_sections_including_headers": 2,
            },
            "entries": [
                {
                    "name": "keep",
                    "version": "1.0.0",
                    "source_notices": [],
                    "included_in_native_windows_metadata": False,
                },
                {
                    "name": "old",
                    "version": "1.0.0",
                    "source_notices": [
                        {"filename": "LICENSE", "sha256": sha(old_license), "byte_offset": old_offset,
                         "byte_length": len(old_license), "kind": "license_text"},
                        {"filename": "src/lib.rs", "sha256": sha(header), "byte_offset": header_offset,
                         "byte_length": len(header), "kind": "original_source_header"},
                    ],
                    "included_in_native_windows_metadata": True,
                },
            ],
            "compiler": {
                "metadata": {"version_line": "rustc 1.0.0 (x 2026-01-01)", "release": "1.0.0"},
                "notice_scope": "Original Rust 1.0.0 toolchain notice bytes.",
                "source_notices": [
                    {"filename": "share/doc/rust/COPYRIGHT.html", "sha256": sha(doc), "byte_offset": doc_offset,
                     "byte_length": len(doc)},
                    {"filename": "release/provider.docx", "sha256": "0" * 64, "byte_offset": 0, "byte_length": 1},
                ],
            },
            "release_blockers": [],
        }
        self.cbom: dict[str, Any] = {
            "components": [
                {"type": "library", "bom-ref": "pkg:cargo/keep@1.0.0", "name": "keep", "version": "1.0.0",
                 "purl": "pkg:cargo/keep@1.0.0"},
            ],
            "dependencies": [{"ref": "pkg:cargo/keep@1.0.0", "provides": ["crypto:x"]}],
        }
        self.lock: dict[tuple[str, str], str] = {}
        self.add_archive("keep", "1.0.0", crate("keep", "1.0.0", {"LICENSE": b"keep\n"}))
        self.write()

    def add_archive(self, name: str, version: str, raw: bytes, checksum: str | None = None) -> None:
        self.archives[(name, version)] = raw
        self.lock[(name, version)] = checksum or sha(raw)

    def write(self) -> None:
        lock = "version = 4\n"
        lock += '\n[[package]]\nname = "agentciv-local"\nversion = "0.1.0"\n'
        for (name, version), checksum in sorted(self.lock.items()):
            lock += (f'\n[[package]]\nname = "{name}"\nversion = "{version}"\n'
                     f'source = "{rn.REGISTRY}"\nchecksum = "{checksum}"\n')
        (self.root / "Cargo.lock").write_text(lock, encoding="utf-8")
        (self.root / "rust-toolchain.toml").write_text('[toolchain]\nchannel = "stable"\n', encoding="utf-8")
        (self.root / rn.INVENTORY).write_text(json.dumps(self.inventory, indent=2) + "\n", encoding="utf-8")
        (self.root / rn.NOTICES).write_bytes(bytes(self.notices))
        (self.root / rn.CBOM).write_text(json.dumps(self.cbom, indent=2) + "\n", encoding="utf-8")

    def reader(self) -> Callable[[str, str], bytes]:
        return lambda name, version: self.archives[(name, version)]

    def run(self, rustc: dict[str, Any] | None = None, sysroot: Path | None = None,
            windows: set[tuple[str, str]] | None = None) -> tuple[rn.Changes, dict[str, bytes]]:
        result: tuple[rn.Changes, dict[str, bytes]] = rn.refresh(
            self.root, read_archive=self.reader(), windows_packages=windows or set(),
            rustc=rustc, sysroot=sysroot, today="2026-12-05")
        return result


def check_slices(inventory: dict[str, Any], aggregate: bytes) -> None:
    groups = [entry["source_notices"] for entry in inventory["entries"]]
    groups.append([n for n in inventory["compiler"]["source_notices"] if n["filename"].startswith("share/")])
    for group in groups:
        for notice in group:
            start = notice["byte_offset"]
            assert sha(aggregate[start:start + notice["byte_length"]]) == notice["sha256"], notice


class Refresh(unittest.TestCase):
    def setUp(self) -> None:
        self.temporary = tempfile.TemporaryDirectory(prefix="agentciv-refresh-test-")
        self.repo = Repo(Path(self.temporary.name))

    def tearDown(self) -> None:
        self.temporary.cleanup()

    def test_local_tool_list_repaired_even_when_the_lock_hash_matches(self) -> None:
        _, refreshed = self.repo.run()
        for relative, data in refreshed.items():
            (self.repo.root / relative).write_bytes(data)
        self.assertFalse(self.repo.run()[1])
        path = self.repo.root / rn.INVENTORY
        old = json.loads(path.read_bytes())
        key = "workspace_packages_excluded_from_third_party_inventory"
        old[key] = [{"name": "retired", "version": "0.0.1"}]
        path.write_text(json.dumps(old), encoding="utf-8")
        _, repaired = self.repo.run()
        fixed = json.loads(repaired[rn.INVENTORY])
        self.assertEqual(fixed[key], [{"name": "agentciv-local", "version": "0.1.0"}])
        self.assertEqual(fixed["entries"], old["entries"])
        self.assertEqual(repaired[rn.NOTICES], (self.repo.root / rn.NOTICES).read_bytes())
        check_slices(fixed, repaired[rn.NOTICES])

    def test_repair_summary_from_active_notices_without_lock_or_payload_changes(self) -> None:
        _, files = self.repo.run()
        for relative, data in files.items():
            (self.repo.root / relative).write_bytes(data)
        record = self.repo.root / rn.INVENTORY
        original = json.loads(record.read_bytes())
        stale = json.loads(record.read_bytes())
        stale["counts"]["source_notice_sections_including_headers"] = 900
        stale["counts"]["total_embedded_source_sections"] = 901
        record.write_text(json.dumps(stale), encoding="utf-8")
        _, repaired = self.repo.run()
        self.assertEqual(json.loads(repaired[rn.INVENTORY])["counts"], original["counts"])
        self.assertEqual(repaired[rn.NOTICES], files[rn.NOTICES])
        record.write_bytes(repaired[rn.INVENTORY])
        self.assertFalse(self.repo.run()[1])

    def test_supplements_and_provider_records_count_once(self) -> None:
        inv = self.repo.inventory
        inv["compiler"]["source_notices"].append({"filename": "provider", "kind": "provider_license_readable_text"})
        inv["entries"][0]["source_notices"] = [
            {"kind": "license_text", "published_crate_member": False},
            {"kind": "license_text", "source_kind": "canonical_license_text"},
        ]
        inv["non_crate_sources"] = [{"source_notices": [{}]}]
        counts = rn.active_counts(inv)
        for key in ("crate_source_notice_files", "supplemental_repository_notice_files", "canonical_license_texts",
                    "additional_original_source_headers", "provider_notice_files", "non_crate_notice_sections",
                    "compiler_notice_files"):
            self.assertEqual(counts[key], 1, key)
        self.assertEqual(counts["source_notice_sections_including_headers"], 4)
        self.assertEqual(counts["total_embedded_source_sections"], 7)

    def test_new_and_removed_packages_append_only(self) -> None:
        source = b"// Copyright 2026 New Authors\n// SPDX-License-Identifier: MIT\nfn a() {}\n/* Copyright again\n */\n/* plain */\n"
        self.repo.add_archive("new", "2.0.0", crate("new", "2.0.0", {
            "LICENSE-MIT": b"MIT text\n",
            "AUTHORS": b"Someone\n",
            "licenses/extra.txt": b"extra\n",
            "NOTICE-empty": b"",
            "src/lib.rs": source,
            "src/dup.rs": b"// Copyright 2026 New Authors\n// SPDX-License-Identifier: MIT\n",
            "src/bin.rs": b"\xff\xfe",
            "README.md": b"readme",
        }, "MIT OR Apache-2.0"))
        self.repo.write()
        changes, files = self.repo.run(windows={("new", "2.0.0")})
        self.assertEqual(changes.added, ["new:2.0.0"])
        self.assertEqual(changes.removed, ["old:1.0.0"])
        self.assertEqual(changes.windows_changed, [])
        self.assertEqual(len(changes.retained), 2)
        aggregate = files[rn.NOTICES]
        self.assertTrue(aggregate.startswith(bytes(self.repo.notices)))
        inventory = json.loads(files[rn.INVENTORY])
        check_slices(inventory, aggregate)
        entry = inventory["entries"][1]
        self.assertEqual(entry["name"], "new")
        self.assertTrue(entry["included_in_native_windows_metadata"])
        kinds = sorted(notice["kind"] for notice in entry["source_notices"])
        self.assertEqual(kinds, ["copyright_or_authors_notice", "license_text", "license_text",
                                 "original_source_header", "original_source_header"])
        self.assertEqual(inventory["counts"]["locked_registry_packages"], 2)
        self.assertEqual(inventory["counts"]["crate_source_notice_files"], 3)
        self.assertEqual(inventory["counts"]["additional_original_source_headers"], 2)
        self.assertEqual(inventory["counts"]["total_embedded_source_sections"], 6)
        step = inventory["automated_refresh_2026_12_05"]
        self.assertEqual(step["removed_or_superseded_packages"], ["old:1.0.0"])
        self.assertEqual(inventory["notices_sha256"], sha(aggregate))
        self.assertEqual(inventory["release_blockers"], [])
        self.assertNotIn(rn.CBOM, files)

    def test_windows_membership_changes_are_recorded(self) -> None:
        self.repo.inventory["entries"].pop()
        self.repo.notices = bytearray(self.repo.notices)
        self.repo.write()
        changes, files = self.repo.run(windows={("keep", "1.0.0")})
        self.assertEqual(changes.windows_changed, ["keep:1.0.0"])
        self.assertTrue(json.loads(files[rn.INVENTORY])["entries"][0]["included_in_native_windows_metadata"])

    def test_a_package_without_notices_is_supplemented_from_a_same_commit_sibling(self) -> None:
        self.repo.add_archive("fam-core", "3.0.0", crate("fam-core", "3.0.0", {"LICENSE": b"fam license\n"}, commit=COMMIT))
        self.repo.add_archive("fam-other", "3.0.0", crate("fam-other", "3.0.0", {"LICENSE": b"other\n"}, commit=OTHER))
        self.repo.add_archive("fam-gpl", "3.0.0", crate("fam-gpl", "3.0.0", {"LICENSE": b"gpl\n"}, "GPL-3.0", COMMIT))
        self.repo.add_archive("fam-none", "3.0.0", crate("fam-none", "3.0.0", {}, commit=None))
        self.repo.add_archive("fam-bare", "3.0.0", crate("fam-bare", "3.0.0", {"README": b"x"}, commit=COMMIT))
        self.repo.add_archive("fam-regex", "3.0.0", crate("fam-regex", "3.0.0", {"src/lib.rs": b"fn f() {}\n"}, commit=COMMIT))
        self.repo.write()
        changes, files = self.repo.run()
        self.assertEqual(changes.without_notices, ["fam-none:3.0.0"])
        inventory = json.loads(files[rn.INVENTORY])
        regex = next(e for e in inventory["entries"] if e["name"] == "fam-regex")
        self.assertEqual(regex["notice_status"], "source_notice_files_found_review_required")
        notice = regex["source_notices"][0]
        self.assertEqual(notice["source_kind"], "same_commit_locked_sibling")
        self.assertEqual(notice["applicability_evidence"]["same_commit_locked_sibling"], "fam-core 3.0.0")
        self.assertEqual(notice["sha256"], sha(b"fam license\n"))
        self.assertEqual(regex["source_vcs"]["commit"], COMMIT)
        self.assertEqual(inventory["release_blockers"][0]["package"], "fam-none:3.0.0")
        check_slices(inventory, files[rn.NOTICES])

    def test_unusable_vcs_metadata_is_not_a_supplement(self) -> None:
        bad = crate("solo", "1.0.0", {".cargo_vcs_info.json": b'{"git": {"sha1": "not-a-commit"}}'})
        self.repo.add_archive("solo", "1.0.0", bad)
        self.repo.write()
        changes, _ = self.repo.run()
        self.assertEqual(changes.without_notices, ["solo:1.0.0"])

    def test_checksum_mismatch_and_missing_manifest_refuse(self) -> None:
        self.repo.add_archive("bad", "1.0.0", crate("bad", "1.0.0", {"LICENSE": b"x"}), checksum="0" * 64)
        self.repo.write()
        with self.assertRaisesRegex(rn.RefreshError, "does not match Cargo.lock"):
            self.repo.run()
        buffer = io.BytesIO()
        with tarfile.open(fileobj=buffer, mode="w:gz") as tar:
            info = tarfile.TarInfo("empty-1.0.0/LICENSE")
            tar.addfile(info, io.BytesIO(b""))
        with self.assertRaisesRegex(rn.RefreshError, "no Cargo.toml"):
            rn.archive_members("empty", "1.0.0", buffer.getvalue())

        # Path traversal, duplicate members, and excessive member counts fail closed.
        for bad_name, expected in [
            ("bad-1.0.0/../escape", "unsafe archive member path"),
            ("bad-1.0.0/src\\escape", "unsafe archive member path"),
        ]:
            buf = io.BytesIO()
            with tarfile.open(fileobj=buf, mode="w:gz") as tar:
                info = tarfile.TarInfo(bad_name)
                info.size = 1
                tar.addfile(info, io.BytesIO(b"x"))
            with self.assertRaisesRegex(rn.RefreshError, expected):
                rn.archive_members("bad", "1.0.0", buf.getvalue())

        dup_buf = io.BytesIO()
        with tarfile.open(fileobj=dup_buf, mode="w:gz") as tar:
            for body in (b"one", b"two"):
                info = tarfile.TarInfo("dup-1.0.0/Cargo.toml")
                info.size = len(body)
                tar.addfile(info, io.BytesIO(body))
        with self.assertRaisesRegex(rn.RefreshError, "duplicate archive member"):
            rn.archive_members("dup", "1.0.0", dup_buf.getvalue())

        with (
            mock.patch.object(rn, "MAX_ARCHIVE_MEMBERS", 2),
            self.assertRaisesRegex(rn.RefreshError, "member count limit"),
        ):
            rn.archive_members("many", "1.0.0", crate("many", "1.0.0", {"a.txt": b"1", "b.txt": b"2"}))

    def test_an_inconsistent_notices_file_refuses(self) -> None:
        (self.repo.root / rn.NOTICES).write_bytes(b"changed")
        with self.assertRaisesRegex(rn.RefreshError, "notices_sha256"):
            self.repo.run()

    def test_compiler_notices_follow_the_installed_toolchain(self) -> None:
        sysroot = self.repo.root / "sysroot"
        docs = sysroot / "share/doc/rust"
        (docs / "licenses").mkdir(parents=True)
        (docs / "COPYRIGHT.html").write_bytes(b"rust license\n")
        (docs / "licenses/MIT.txt").write_bytes(b"mit\n")
        (sysroot / "share/doc/cargo").mkdir(parents=True)
        (sysroot / "share/doc/cargo/LICENSE-MIT").write_bytes(b"cargo mit\n")
        rustc = {"version_line": "rustc 1.1.0 (y 2026-02-01)", "release": "1.1.0", "cargo_version": "cargo 1.1.0"}
        changes, files = self.repo.run(rustc=rustc, sysroot=sysroot)
        self.assertEqual(changes.compiler, "rustc 1.0.0 (x 2026-01-01) -> rustc 1.1.0 (y 2026-02-01)")
        inventory = json.loads(files[rn.INVENTORY])
        names = [n["filename"] for n in inventory["compiler"]["source_notices"]]
        self.assertEqual(names, ["share/doc/cargo/LICENSE-MIT", "share/doc/rust/COPYRIGHT.html",
                                 "share/doc/rust/licenses/MIT.txt", "release/provider.docx"])
        unchanged = inventory["compiler"]["source_notices"][1]
        self.assertEqual(unchanged, self.repo.inventory["compiler"]["source_notices"][0])
        self.assertIn("Rust 1.1.0", inventory["compiler"]["notice_scope"])
        self.assertIn("Rust 1.1.0", inventory["scope"])
        self.assertEqual(inventory["counts"]["compiler_notice_files"], 3)
        self.assertEqual(inventory["compiler"]["metadata"]["release"], "1.1.0")
        check_slices(inventory, files[rn.NOTICES])

        (docs / "COPYRIGHT.html").write_bytes(b"rust license changed\n")
        self.repo.inventory["compiler"]["metadata"]["version_line"] = "rustc 1.0.0 (x 2026-01-01)"
        self.repo.write()
        changes, files = self.repo.run(rustc=rustc, sysroot=sysroot)
        inventory = json.loads(files[rn.INVENTORY])
        moved = [n for n in inventory["compiler"]["source_notices"] if n["filename"] == "share/doc/rust/COPYRIGHT.html"]
        self.assertEqual(moved[0]["sha256"], sha(b"rust license changed\n"))
        check_slices(inventory, files[rn.NOTICES])

        (docs / "COPYRIGHT.html").unlink()
        with self.assertRaisesRegex(rn.RefreshError, "lacks recorded notice files"):
            self.repo.run(rustc=rustc, sysroot=sysroot)

    def test_the_same_toolchain_changes_nothing(self) -> None:
        self.repo.inventory["entries"].pop()
        # This case needs a consistent inventory after dropping the obsolete package.
        self.repo.inventory["counts"] = rn.active_counts(self.repo.inventory)
        lock = (self.repo.root / "Cargo.lock")
        self.repo.write()
        self.repo.inventory["source_lock_sha256"] = sha(lock.read_bytes())
        self.repo.inventory["toolchain_file_sha256"] = sha((self.repo.root / "rust-toolchain.toml").read_bytes())
        self.repo.write()
        rustc = {"version_line": "rustc 1.0.0 (x 2026-01-01)", "release": "1.0.0"}
        changes, files = self.repo.run(rustc=rustc, sysroot=self.repo.root)
        self.assertFalse(changes.any())
        self.assertEqual(files, {})

    def test_cbom_libraries_move_to_the_one_new_locked_version(self) -> None:
        self.repo.lock.pop(("keep", "1.0.0"))
        self.repo.add_archive("keep", "1.1.0", crate("keep", "1.1.0", {"LICENSE": b"keep\n"}))
        self.repo.cbom["components"].append({"type": "cryptographic-asset", "bom-ref": "crypto:x",
                                             "description": "Uses (keep 1.0.0)."})
        self.repo.write()
        changes, files = self.repo.run()
        self.assertEqual(changes.cbom, ["keep:1.0.0 -> keep:1.1.0"])
        cbom = json.loads(files[rn.CBOM])
        self.assertEqual(cbom["components"][0]["version"], "1.1.0")
        self.assertEqual(cbom["components"][0]["purl"], "pkg:cargo/keep@1.1.0")
        self.assertEqual(cbom["components"][1]["description"], "Uses (keep 1.1.0).")
        self.assertEqual(cbom["dependencies"][0]["ref"], "pkg:cargo/keep@1.1.0")

    def test_cbom_ambiguity_and_unrewritable_versions_refuse(self) -> None:
        self.repo.lock.pop(("keep", "1.0.0"))
        self.repo.add_archive("keep", "1.1.0", crate("keep", "1.1.0", {"LICENSE": b"keep\n"}))
        self.repo.add_archive("keep", "2.0.0", crate("keep", "2.0.0", {"LICENSE": b"keep\n"}))
        self.repo.write()
        with self.assertRaisesRegex(rn.RefreshError, "choose among"):
            self.repo.run()
        compact = json.dumps({"components": [{"type": "library", "name": "keep", "version": "1.0.0"}]})
        with self.assertRaisesRegex(rn.RefreshError, "could not rewrite"):
            rn.refresh_cbom(compact, {("keep", "1.1.0")})
        # Duplicate library entries or colliding moves to the same locked version fail closed.
        two_old = json.dumps({
            "components": [
                {"type": "library", "bom-ref": "pkg:cargo/keep@1.0.0", "name": "keep", "version": "1.0.0", "purl": "pkg:cargo/keep@1.0.0"},
                {"type": "library", "bom-ref": "pkg:cargo/keep@0.9.0", "name": "keep", "version": "0.9.0", "purl": "pkg:cargo/keep@0.9.0"},
            ]
        }, indent=2)
        with self.assertRaisesRegex(rn.RefreshError, "choose among"):
            rn.refresh_cbom(two_old, {("keep", "1.1.0")})

    def test_step_names_do_not_collide(self) -> None:
        inventory: dict[str, Any] = {"automated_refresh_2026_12_05": {}, "automated_refresh_2026_12_05_2": {}}
        self.assertEqual(rn.step_key(inventory, "2026-12-05"), "automated_refresh_2026_12_05_3")

    def test_sibling_supplement_verifies_checksum_and_refuses_missing_license(self) -> None:
        # Tampered sibling archive must be rejected against its Cargo.lock checksum.
        sibling = crate("fam-core", "3.0.0", {"LICENSE": b"fam license\n"}, commit=COMMIT)
        target = crate("fam-sub", "3.0.0", {"src/lib.rs": b"fn f() {}\n"}, commit=COMMIT)
        self.repo.add_archive("fam-core", "3.0.0", sibling)
        self.repo.add_archive("fam-sub", "3.0.0", target)
        self.repo.inventory["entries"].append({
            "name": "fam-core",
            "version": "3.0.0",
            "source_notices": [],
            "included_in_native_windows_metadata": False,
        })
        self.repo.write()
        # Corrupt the cached sibling bytes without changing Cargo.lock checksum.
        self.repo.archives[("fam-core", "3.0.0")] = crate("fam-core", "3.0.0", {"LICENSE": b"tampered\n"}, commit=COMMIT)
        with self.assertRaisesRegex(rn.RefreshError, "sibling archive SHA-256"):
            self.repo.run()

    def test_sibling_supplement_never_matches_none_license_and_handles_corrupt_vcs(self) -> None:
        def crate_no_license(name: str, files: dict[str, bytes]) -> bytes:
            members = dict(files)
            members["Cargo.toml"] = f'[package]\nname = "{name}"\nversion = "1.0.0"\n'.encode()
            members[".cargo_vcs_info.json"] = json.dumps({"git": {"sha1": COMMIT}}).encode()
            buffer = io.BytesIO()
            with tarfile.open(fileobj=buffer, mode="w:gz") as tar:
                for relative, data in members.items():
                    info = tarfile.TarInfo(f"{name}-1.0.0/{relative}")
                    info.size = len(data)
                    tar.addfile(info, io.BytesIO(data))
            return buffer.getvalue()

        self.repo.add_archive("nol-a", "1.0.0", crate_no_license("nol-a", {"LICENSE": b"custom\n"}))
        self.repo.add_archive("nol-b", "1.0.0", crate_no_license("nol-b", {"src/lib.rs": b"fn f() {}\n"}))
        self.repo.write()
        changes, _ = self.repo.run()
        self.assertIn("nol-b:1.0.0", changes.without_notices)
        self.assertIsNone(rn.vcs_commit({".cargo_vcs_info.json": b"not-json"}))
        self.assertIsNone(rn.vcs_commit({".cargo_vcs_info.json": b'{"git": "not-a-dict"}'}))

    def test_crlf_lock_raw_hash_metachar_sysroot_and_compiler_section_count(self) -> None:
        # Raw bytes hash must preserve CRLF rather than normalizing.
        lock_path = self.repo.root / "Cargo.lock"
        crlf_bytes = lock_path.read_bytes().replace(b"\r\n", b"\n").replace(b"\n", b"\r\n")
        lock_path.write_bytes(crlf_bytes)
        sysroot = self.repo.root / "sys[root]"
        docs = sysroot / "share/doc/rust"
        (docs / "licenses").mkdir(parents=True)
        (docs / "COPYRIGHT.html").write_bytes(b"rust license\n")
        (docs / "licenses/MIT.txt").write_bytes(b"mit\n")
        rustc = {"version_line": "rustc 1.2.0 (z 2026-03-01)", "release": "1.2.0", "cargo_version": "cargo 1.2.0"}
        _, files = self.repo.run(rustc=rustc, sysroot=sysroot)
        inventory = json.loads(files[rn.INVENTORY])
        self.assertEqual(inventory["source_lock_sha256"], sha(crlf_bytes))
        self.assertEqual(inventory["counts"]["compiler_notice_files"], 2)
        # Started at 3 embedded sections (1 crate file + 1 header + 1 compiler); old removed (-2), compiler +1 -> 2.
        self.assertEqual(inventory["counts"]["total_embedded_source_sections"], 2)


class CommandLine(unittest.TestCase):
    def test_main_checks_then_writes(self) -> None:
        with tempfile.TemporaryDirectory(prefix="agentciv-refresh-test-") as temporary:
            repo = Repo(Path(temporary))
            repo.add_archive("new", "2.0.0", crate("new", "2.0.0", {"LICENSE": b"n\n"}))
            repo.write()
            with mock.patch.object(rn, "registry_reader", return_value=repo.reader()), \
                    mock.patch.object(rn, "windows_packages", return_value=set()), \
                    mock.patch("sys.stdout", new_callable=io.StringIO) as out:
                self.assertEqual(rn.main(["--root", temporary, "--no-compiler", "--check", "--date", "2026-12-05"]), 1)
                self.assertIn('"new:2.0.0"', out.getvalue())
                self.assertEqual(rn.main(["--root", temporary, "--no-compiler", "--date", "2026-12-05"]), 0)
                self.assertEqual(rn.main(["--root", temporary, "--no-compiler", "--check", "--date", "2026-12-05"]), 0)
            inventory = json.loads((Path(temporary) / rn.INVENTORY).read_text(encoding="utf-8"))
            self.assertIn("automated_refresh_2026_12_05", inventory)

    def test_main_reports_refusals_and_bad_dates(self) -> None:
        with tempfile.TemporaryDirectory(prefix="agentciv-refresh-test-") as temporary:
            Repo(Path(temporary))
            (Path(temporary) / rn.NOTICES).write_bytes(b"changed")
            with mock.patch.object(rn, "registry_reader", return_value=lambda n, v: b""), \
                    mock.patch.object(rn, "windows_packages", return_value=set()), \
                    mock.patch("sys.stderr", new_callable=io.StringIO) as err:
                self.assertEqual(rn.main(["--root", temporary, "--no-compiler"]), 2)
                self.assertIn("notices_sha256", err.getvalue())
            with mock.patch("sys.stderr", new_callable=io.StringIO), self.assertRaises(SystemExit):
                rn.main(["--date", "yesterday"])

    def test_registry_reader_fetches_once_then_refuses(self) -> None:
        with tempfile.TemporaryDirectory(prefix="agentciv-refresh-test-") as temporary:
            home = Path(temporary)
            cache = home / "registry/cache/index.crates.io-0"
            cache.mkdir(parents=True)
            (cache / "have-1.0.0.crate").write_bytes(b"bytes")
            calls: list[list[str]] = []

            def fake_run(args: list[str], **kwargs: Any) -> subprocess.CompletedProcess[bytes]:
                calls.append(args)
                return subprocess.CompletedProcess(args, 0)

            with mock.patch.dict("os.environ", {"CARGO_HOME": str(home)}), \
                    mock.patch.object(subprocess, "run", side_effect=fake_run):
                read = rn.registry_reader(home)
                self.assertEqual(read("have", "1.0.0"), b"bytes")
                with self.assertRaisesRegex(rn.RefreshError, "no archive"):
                    read("missing", "1.0.0")
                with self.assertRaisesRegex(rn.RefreshError, "no archive"):
                    read("missing", "2.0.0")
                # Glob metacharacters in crate name must never match unrelated cache entries.
                with self.assertRaisesRegex(rn.RefreshError, "no archive"):
                    read("*", "1.0.0")
            self.assertEqual(calls, [["cargo", "fetch", "--locked"]])

            # When multiple cache directories hold the same filename, prefer the Cargo.lock SHA-256 match.
            cache2 = home / "registry/cache/index.crates.io-1"
            cache2.mkdir(parents=True)
            good = b"good-crate-bytes"
            (cache / "dup-1.0.0.crate").write_bytes(b"stale-bytes")
            (cache2 / "dup-1.0.0.crate").write_bytes(good)
            (home / "Cargo.lock").write_text(
                f'[[package]]\nname = "dup"\nversion = "1.0.0"\nsource = "{rn.REGISTRY}"\nchecksum = "{sha(good)}"\n',
                encoding="utf-8",
            )
            with mock.patch.dict("os.environ", {"CARGO_HOME": str(home)}):
                self.assertEqual(rn.registry_reader(home)("dup", "1.0.0"), good)

    def test_cargo_and_rustc_queries_are_parsed(self) -> None:
        metadata = {
            "packages": [
                {"id": "a", "name": "a", "version": "1.0.0", "source": rn.REGISTRY},
                {"id": "b", "name": "b", "version": "1.0.0", "source": rn.REGISTRY},
                {"id": "w", "name": "w", "version": "0.1.0", "source": None},
            ],
            "resolve": {"nodes": [{"id": "a"}, {"id": "w"}]},
        }
        outputs = {
            "metadata": json.dumps(metadata).encode(),
            "-vV": "rustc 1.2.3 (abc 2026-01-01)\nbinary: rustc\nrelease: 1.2.3\nnoise\n",
            "-V": "cargo 1.2.3 (def 2026-01-01)\n",
            "--print": "/sysroot\n",
        }

        def fake_run(args: list[str], **kwargs: Any) -> subprocess.CompletedProcess[Any]:
            key = next(k for k in outputs if k in args)
            return subprocess.CompletedProcess(args, 0, stdout=outputs[key])

        with mock.patch.object(subprocess, "run", side_effect=fake_run):
            self.assertEqual(rn.windows_packages(Path(".")), {("a", "1.0.0")})
            info, sysroot = rn.installed_rustc(Path("."))
        self.assertEqual(info["version_line"], "rustc 1.2.3 (abc 2026-01-01)")
        self.assertEqual(info["release"], "1.2.3")
        self.assertEqual(info["cargo_version"], "cargo 1.2.3 (def 2026-01-01)")
        self.assertEqual(sysroot, Path("/sysroot"))


if __name__ == "__main__":
    unittest.main()
