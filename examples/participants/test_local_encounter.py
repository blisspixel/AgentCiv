"""Private persistent local rooms, authored acts, and honest bounded failures."""

from __future__ import annotations

import copy
import ctypes
import hashlib
import json
import os
import signal
import socket
import stat
import subprocess
import sys
import tempfile
import threading
import time
import unittest
import urllib.error
from collections.abc import Callable
from pathlib import Path
from decimal import Decimal
from types import SimpleNamespace
from contextlib import nullcontext
from unittest.mock import MagicMock, patch
from urllib.parse import urlencode

sys.path.insert(0, str(Path(__file__).resolve().parent))
sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "examples" / "http-commons"))
import collaboration as civic  # noqa: E402
import encounter_client as client  # noqa: E402
import encounter_reader as python_reader  # noqa: E402
import encounter_return as returns  # noqa: E402
import encounter_request as requests  # noqa: E402
import encounter_private as private  # noqa: E402
import local_encounter as operator  # noqa: E402
import local_participant as wire  # noqa: E402
import walk  # noqa: E402

JsonObject = dict[str, object]
WORLD = "civ:manual-encounter-test"
A, B, C = "agent:encounter-a", "agent:encounter-b", "agent:encounter-c"


def obj(value: object) -> JsonObject:
    return civic.object_value(value)


def objects(value: object) -> list[JsonObject]:
    if not isinstance(value, list):
        raise AssertionError("expected object list")
    return [obj(item) for item in value]


def strings(value: object) -> list[str]:
    if not isinstance(value, list) or not all(isinstance(item, str) for item in value):
        raise AssertionError("expected exact original strings")
    return [str(item) for item in value]


def load(path: Path) -> JsonObject:
    return civic.decode(path.read_bytes())


def authored(kind: str, identifier: str, author: str, *, audience: list[str] | None = None) -> JsonObject:
    record: JsonObject = {"protocol_version": "0.1-draft", "type": kind, "id": identifier, "world": WORLD,
        "from": author, "to": [A, B, C] if audience is None else audience,
        "body": {"text": "An unfinished question: how should a return reader preserve older corrections?"}}
    if kind == "artifact_revision":
        record.update({"artifact_id": "artifact:shared-reader", "media_type": "application/json"})
    if kind in ("objection", "decline", "withdrawal"):
        record.update({"target_from": A, "artifact_id": "artifact:shared-reader", "revision": 1})
    if kind == "withdrawal":
        record.pop("to")
        record.pop("body")
    return record


def event(record: JsonObject, sequence: int) -> JsonObject:
    kind = {"message": "message.recorded", "artifact_revision": "artifact.recorded",
            "objection": "objection.recorded", "decline": "decline.recorded"}[str(record["type"])]
    stored = {**record, **({"revision": 1} if record["type"] == "artifact_revision" else {})}
    return {"protocol_version": "0.1-draft", "type": "event", "id": f"event:manual-{sequence}", "world": WORLD,
        "sequence": sequence, "timestamp": "2026-10-08T12:00:00Z", "kind": kind, "actor": record["from"],
        "body": {str(record["type"]): stored}}


def native(events: list[JsonObject], *, complete: bool = True) -> JsonObject:
    originals = [json.dumps(value, ensure_ascii=False) for value in events]
    return {"snapshot": {"world": WORLD, "records": originals}, "report": {"pages": max(1, (len(events) + 99) // 100),
        "events": len(events), "response_bytes": sum(len(value.encode("utf-8")) for value in originals) + 100,
        "reached_end": complete, "scope": "current_caller_view", "copying_permission": "not_granted"}}


def free_port() -> int:
    with socket.socket() as listener:
        listener.bind(("127.0.0.1", 0))
        return int(listener.getsockname()[1])


# WSAENOBUFS. Windows reports it from connect() when it cannot give a new loopback
# connection a socket buffer or an ephemeral port. One exchange here is one connection,
# because the Python host closes after every response, so a test that seeds a thousand
# records opens a thousand connections in a few seconds on a runner that earlier suites
# already loaded.
WINSOCK_NO_BUFFER_SPACE = 10055
SEED_RETRY_DELAYS = (1.0, 2.0, 4.0, 8.0, 16.0)


def local_sockets_exhausted(error: wire.ParticipantError) -> bool:
    cause = error.__cause__
    if not isinstance(cause, urllib.error.URLError) or not isinstance(cause.reason, OSError):
        return False
    return getattr(cause.reason, "winerror", None) == WINSOCK_NO_BUFFER_SPACE


def seed(send: Callable[[], int], pause: Callable[[float], None] = time.sleep) -> int:
    """Send one bulk seeding request and return its HTTP status.

    Only for filling a room before the behavior under test. It waits and sends again
    only when the operating system refused to open the connection (WinError 10055),
    which is a fault of the runner and not a host response. Any HTTP status, timeout,
    refusal, or other transport error is returned or raised on the first attempt. The
    resend carries the same id and bytes, which the hosts answer with the original
    receipt, and the calling test still asserts the exact number of recorded events.
    Do not use it where a single delivery or a refusal is what the test observes.
    """
    for delay in SEED_RETRY_DELAYS:
        try:
            return send()
        except wire.ParticipantError as error:
            if not local_sockets_exhausted(error):
                raise
            pause(delay)
    return send()


def settings(root: Path, principal: str = A) -> tuple[Path, JsonObject, Path]:
    state = root / "private"
    private.create_directory(state)
    cache = state / "cache"
    private.create_directory(cache)
    value: JsonObject = {"format": client.CONFIG_FORMAT, "origin": "http://127.0.0.1:8787", "world": WORLD,
        "principal": principal, "token": "synthetic-fixture-credential-0123456789", "payload_bytes": 16384,
        "cache_directory": str(cache), "private_cache_permission": client.CACHE_PERMISSION}
    path = state / "client.json"
    private.write_new(path, json.dumps(value).encode())
    return path, value, cache


def projection(value: JsonObject) -> JsonObject:
    return {"format": "agentciv-offer-view/0.1-example", "world": WORLD, "offers": [],
        "report": {**obj(value["report"]), "truncated": False}}


class PrivateEncounterFilesTests(unittest.TestCase):
    def test_private_bytes_bounds_replacement_and_no_overwrite(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            directory = Path(temporary).resolve() / "private"
            private.create_directory(directory)
            path = directory / "record.json"
            private.write_new(path, b"original")
            self.assertEqual(private.read_bounded(path, 100), b"original")
            with self.assertRaises(private.EncounterError) as caught:
                private.write_new(path, b"replacement")
            self.assertEqual(caught.exception.code, "private_path_exists")
            self.assertEqual(path.read_bytes(), b"original")
            private.replace_private(path, b"new")
            self.assertEqual(private.read_bounded(path, 100), b"new")
            with self.assertRaises(private.EncounterError) as caught:
                private.read_bounded(path, 2)
            self.assertEqual(caught.exception.code, "private_file_too_large")
            for maximum in (0, -1, private.MAX_PRIVATE_BYTES + 1):
                with self.subTest(maximum=maximum), self.assertRaises(private.EncounterError):
                    private.read_bounded(path, maximum)
            self.assertEqual(set(item.name for item in directory.iterdir()), {"record.json"})

    def test_relative_checkout_reparse_and_foreign_owner_are_rejected(self) -> None:
        for path in (Path("relative-private-directory"), private.ROOT / ".agents" / "forbidden-private-state"):
            with self.subTest(path=path), self.assertRaises(private.EncounterError):
                private.create_directory(path)
        with tempfile.TemporaryDirectory() as temporary:
            directory = Path(temporary).resolve() / "private"
            private.create_directory(directory)
            with patch.object(Path, "lstat", return_value=SimpleNamespace(st_mode=stat.S_IFDIR | 0o700,
                st_file_attributes=0x400)), self.assertRaises(private.EncounterError) as caught:
                private.check_directory(directory)
            self.assertEqual(caught.exception.code, "private_path_link")
            if os.name == "nt":
                with patch.object(private, "_windows_acl", side_effect=private.EncounterError("private_permissions_invalid")), \
                    self.assertRaises(private.EncounterError):
                    private.check_directory(directory)
            else:
                with patch.object(os, "getuid", return_value=int(getattr(os, "getuid")()) + 1), self.assertRaises(private.EncounterError):
                    private.check_directory(directory)

    def test_symbolic_and_hard_links_cannot_be_private_state(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary).resolve()
            target = root / "private"
            private.create_directory(target)
            source = target / "record.json"
            private.write_new(source, b"original")
            duplicate = target / "hard-linked.json"
            try:
                duplicate.hardlink_to(source)
            except OSError:
                self.skipTest("hard links unavailable on this filesystem")
            with self.assertRaises(private.EncounterError):
                private.check_file(source)
            duplicate.unlink()
            link = root / "directory-link"
            try:
                link.symlink_to(target, target_is_directory=True)
            except OSError:
                return  # The reparse guard above is exercised even without link-creation rights.
            with self.assertRaises(private.EncounterError) as caught:
                private.check_directory(link)
            self.assertEqual(caught.exception.code, "private_path_link")
            self.assertEqual(source.read_bytes(), b"original")

    def test_windows_acl_verification_fails_closed_without_private_trace(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            path = Path(temporary).resolve()
            with patch.object(private, "_WIN32_ACL_API", None), patch.object(ctypes, "WinDLL", None, create=True), \
                self.assertRaises(private.EncounterError) as caught:
                private._windows_acl(path, "check", True)
            self.assertEqual(caught.exception.code, "private_permissions_unavailable")
            with patch.object(private, "_WIN32_ACL_API", None), \
                patch.object(ctypes, "WinDLL", side_effect=OSError("private-trace"), create=True), \
                self.assertRaises(private.EncounterError) as caught:
                private._windows_acl(path, "set", False)
            self.assertEqual(caught.exception.code, "private_permissions_unavailable")
            self.assertNotIn("private-trace", str(caught.exception))
            with self.assertRaises(private.EncounterError) as caught:
                private._windows_acl(path, "unknown", False)
            self.assertEqual(caught.exception.code, "private_permissions_invalid")

    def test_win32_acl_api_enforces_owner_only_policy_and_frees_handles(self) -> None:
        owner_sid = ctypes.create_string_buffer(b"\x01\x01\x00\x00\x00\x00\x00\x05\x12\x00\x00\x00", 12)
        other_sid = ctypes.create_string_buffer(b"\x01\x01\x00\x00\x00\x00\x00\x05\x13\x00\x00\x00", 12)

        def make_ace(ace_type: int, ace_flags: int, mask: int, sid_buf: ctypes.Array[ctypes.c_char]) -> ctypes.Array[ctypes.c_char]:
            header_size = ctypes.sizeof(private._AccessAllowedAceHeader)
            sid_bytes = bytes(sid_buf)
            ace_buf = ctypes.create_string_buffer(header_size + len(sid_bytes))
            header = private._AccessAllowedAceHeader.from_buffer(ace_buf)
            header.AceType = ace_type
            header.AceFlags = ace_flags
            header.AceSize = header_size + len(sid_bytes)
            header.Mask = mask
            ctypes.memmove(ctypes.addressof(ace_buf) + header_size, sid_bytes, len(sid_bytes))
            return ace_buf

        def make_fake_win32() -> tuple[SimpleNamespace, SimpleNamespace, dict[str, object]]:
            state: dict[str, object] = {
                "owner_buf": owner_sid,
                "aces": [],
                "dacl_present": True,
                "control": private._SE_DACL_PROTECTED,
                "closed_handles": [],
                "freed_sds": [],
                "set_status": 0,
                "get_status": 0,
                "open_token_ok": True,
                "token_info_size": ctypes.sizeof(private._SidAndAttributes),
                "token_info_ok": True,
                "valid_sid": True,
                "sid_len": len(owner_sid),
                "copy_sid_ok": True,
                "init_acl_ok": True,
                "add_ace_ok": True,
                "sd_control_ok": True,
                "acl_info_ok": True,
                "get_ace_ok": True,
                "last_set_flags": None,
                "last_set_sec_info": None,
            }

            def _sid_bytes(ptr: object) -> bytes:
                addr = ptr.value if isinstance(ptr, ctypes.c_void_p) else int(ptr) if isinstance(ptr, int) else 0
                return ctypes.string_at(addr, len(owner_sid)) if addr else b""

            def open_process_token(_proc: object, _access: int, out_token: object) -> int:
                if not state["open_token_ok"]:
                    return 0
                getattr(out_token, "_obj").value = 0x1001
                return 1

            def get_token_information(_token: object, _cls: int, buf: ctypes.Array[ctypes.c_char] | None, length: int, needed: object) -> int:
                size = int(state["token_info_size"]) if isinstance(state["token_info_size"], int) else 0
                getattr(needed, "_obj").value = size
                if buf is None or length == 0:
                    return 0
                if not state["token_info_ok"]:
                    return 0
                info = private._SidAndAttributes.from_buffer(buf)
                info.Sid = ctypes.addressof(owner_sid)
                info.Attributes = 0
                return 1

            def is_valid_sid(ptr: object) -> int:
                return 1 if (state["valid_sid"] and ptr) else 0

            def get_length_sid(_ptr: object) -> int:
                return int(state["sid_len"]) if isinstance(state["sid_len"], int) else 0

            def copy_sid(length: int, dst: object, src: object) -> int:
                if not state["copy_sid_ok"]:
                    return 0
                dst_addr = (dst.value or 0) if isinstance(dst, ctypes.c_void_p) else int(dst) if isinstance(dst, int) else 0
                src_addr = (src.value or 0) if isinstance(src, ctypes.c_void_p) else int(src) if isinstance(src, int) else 0
                ctypes.memmove(dst_addr, src_addr, length)
                return 1

            def equal_sid(left: object, right: object) -> int:
                return 1 if _sid_bytes(left) == _sid_bytes(right) else 0

            def initialize_acl(_acl: object, _size: int, _rev: int) -> int:
                return 1 if state["init_acl_ok"] else 0

            def add_access_allowed_ace_ex(_acl: object, _rev: int, flags: int, mask: int, sid: object) -> int:
                if not state["add_ace_ok"]:
                    return 0
                state["last_set_flags"] = flags
                copied_sid = ctypes.create_string_buffer(_sid_bytes(sid), len(owner_sid))
                state["aces"] = [make_ace(private._ACCESS_ALLOWED_ACE_TYPE, flags, mask, copied_sid)]
                return 1

            def set_named_security_info(_name: str, _obj_type: int, sec_info: int, _owner: object, _grp: object, _dacl: object, _sacl: object) -> int:
                state["last_set_sec_info"] = sec_info
                if sec_info & private._PROTECTED_DACL_SECURITY_INFORMATION:
                    state["control"] = private._SE_DACL_PROTECTED
                return int(state["set_status"]) if isinstance(state["set_status"], int) else 0

            def get_named_security_info(_name: str, _obj_type: int, _sec_info: int, out_owner: object, _grp: object, out_dacl: object, _sacl: object, out_sd: object) -> int:
                status = int(state["get_status"]) if isinstance(state["get_status"], int) else 0
                if status != 0:
                    return status
                owner_buf = state["owner_buf"]
                getattr(out_owner, "_obj").value = ctypes.addressof(owner_buf) if isinstance(owner_buf, ctypes.Array) else None
                getattr(out_dacl, "_obj").value = 0x2002 if state["dacl_present"] else None
                getattr(out_sd, "_obj").value = 0x3003
                return 0

            def get_security_descriptor_control(_sd: object, out_ctrl: object, out_rev: object) -> int:
                if not state["sd_control_ok"]:
                    return 0
                getattr(out_ctrl, "_obj").value = int(state["control"]) if isinstance(state["control"], int) else 0
                getattr(out_rev, "_obj").value = 1
                return 1

            def get_acl_information(_dacl: object, out_info: object, _length: int, _cls: int) -> int:
                if not state["acl_info_ok"]:
                    return 0
                aces = state["aces"]
                getattr(out_info, "_obj").AceCount = len(aces) if isinstance(aces, list) else 0
                return 1

            def get_ace(_dacl: object, index: int, out_ace: object) -> int:
                if not state["get_ace_ok"]:
                    return 0
                aces = state["aces"]
                if not isinstance(aces, list) or index >= len(aces):
                    return 0
                getattr(out_ace, "_obj").value = ctypes.addressof(aces[index])
                return 1

            def close_handle(handle: object) -> int:
                closed = state["closed_handles"]
                if isinstance(closed, list):
                    closed.append(handle.value if isinstance(handle, ctypes.c_void_p) else handle)
                return 1

            def local_free(ptr: object) -> None:
                freed = state["freed_sds"]
                if isinstance(freed, list):
                    freed.append(ptr.value if isinstance(ptr, ctypes.c_void_p) else ptr)
                return None

            advapi32 = SimpleNamespace(
                OpenProcessToken=open_process_token,
                GetTokenInformation=get_token_information,
                IsValidSid=is_valid_sid,
                GetLengthSid=get_length_sid,
                CopySid=copy_sid,
                EqualSid=equal_sid,
                InitializeAcl=initialize_acl,
                AddAccessAllowedAceEx=add_access_allowed_ace_ex,
                SetNamedSecurityInfoW=set_named_security_info,
                GetNamedSecurityInfoW=get_named_security_info,
                GetSecurityDescriptorControl=get_security_descriptor_control,
                GetAclInformation=get_acl_information,
                GetAce=get_ace,
            )
            kernel32 = SimpleNamespace(
                GetCurrentProcess=lambda: 0xFFFF,
                CloseHandle=close_handle,
                LocalFree=local_free,
            )
            return advapi32, kernel32, state

        advapi32, kernel32, state = make_fake_win32()
        with patch.object(private, "_WIN32_ACL_API", None), \
            patch.object(ctypes, "WinDLL", side_effect=lambda name: advapi32 if name == "advapi32" else kernel32, create=True):
            target = Path("/tmp/fake-private-target")
            private._windows_acl(target, "set", True)
            self.assertEqual(state["last_set_flags"], private._DIR_INHERIT_FLAGS)
            self.assertEqual(state["closed_handles"], [0x1001])
            self.assertEqual(state["freed_sds"], [0x3003])

            private._windows_acl(target, "set", False)
            self.assertEqual(state["last_set_flags"], 0)
            self.assertEqual(len(state["freed_sds"]) if isinstance(state["freed_sds"], list) else 0, 2)

            # Policy failure cases must all raise private_permissions_invalid and still LocalFree(sd).
            policy_cases: list[tuple[str, bool, dict[str, object]]] = [
                ("wrong_owner", False, {"owner_buf": other_sid}),
                ("null_owner", False, {"owner_buf": None}),
                ("null_dacl", False, {"dacl_present": False}),
                ("unprotected_dir", True, {"control": 0, "aces": [make_ace(0, private._DIR_INHERIT_FLAGS, private._FILE_ALL_ACCESS, owner_sid)]}),
                ("empty_dacl", False, {"aces": []}),
                ("deny_ace", False, {"aces": [make_ace(1, 0, private._FILE_ALL_ACCESS, owner_sid)]}),
                ("foreign_sid_ace", False, {"aces": [
                    make_ace(0, 0, private._FILE_ALL_ACCESS, owner_sid),
                    make_ace(0, 0, private._FILE_ALL_ACCESS, other_sid),
                ]}),
                ("partial_rights", False, {"aces": [make_ace(0, 0, 0x00120089, owner_sid)]}),
                ("dir_missing_inherit", True, {"aces": [make_ace(0, 0, private._FILE_ALL_ACCESS, owner_sid)]}),
                ("inherit_only_ace", True, {"aces": [make_ace(0, private._DIR_INHERIT_FLAGS | private._INHERIT_ONLY_ACE, private._FILE_ALL_ACCESS, owner_sid)]}),
            ]
            for label, is_dir, overrides in policy_cases:
                with self.subTest(case=label):
                    saved = dict(state)
                    state.update(owner_buf=owner_sid, dacl_present=True, control=private._SE_DACL_PROTECTED,
                        aces=[make_ace(0, private._DIR_INHERIT_FLAGS if is_dir else 0, private._FILE_ALL_ACCESS, owner_sid)])
                    state.update(overrides)
                    before_frees = len(state["freed_sds"]) if isinstance(state["freed_sds"], list) else 0
                    with self.assertRaises(private.EncounterError) as caught:
                        private._windows_acl(target, "check", is_dir)
                    self.assertEqual(caught.exception.code, "private_permissions_invalid")
                    after_frees = len(state["freed_sds"]) if isinstance(state["freed_sds"], list) else 0
                    self.assertEqual(after_frees, before_frees + 1)
                    state.update(saved)

            # Win32 API error cases must fail closed with private_permissions_unavailable.
            api_error_cases: list[tuple[str, str, bool, dict[str, object]]] = [
                ("init_acl_failed", "set", False, {"init_acl_ok": False}),
                ("add_ace_failed", "set", False, {"add_ace_ok": False}),
                ("set_sec_info_failed", "set", False, {"set_status": 5}),
                ("get_sec_info_failed", "check", False, {"get_status": 5}),
                ("sd_control_failed", "check", True, {"sd_control_ok": False}),
                ("acl_info_failed", "check", False, {"acl_info_ok": False}),
                ("get_ace_failed", "check", False, {"get_ace_ok": False}),
            ]
            for label, action, is_dir, overrides in api_error_cases:
                with self.subTest(case=label):
                    saved = dict(state)
                    state.update(owner_buf=owner_sid, dacl_present=True, control=private._SE_DACL_PROTECTED,
                        aces=[make_ace(0, private._DIR_INHERIT_FLAGS if is_dir else 0, private._FILE_ALL_ACCESS, owner_sid)])
                    state.update(overrides)
                    with self.assertRaises(private.EncounterError) as caught:
                        private._windows_acl(target, action, is_dir)
                    self.assertEqual(caught.exception.code, "private_permissions_unavailable")
                    state.update(saved)

        # Token/SID resolution failures during API construction must fail closed.
        init_cases: list[tuple[str, dict[str, object]]] = [
            ("open_token_failed", {"open_token_ok": False}),
            ("token_size_zero", {"token_info_size": 0}),
            ("token_info_failed", {"token_info_ok": False}),
            ("invalid_sid", {"valid_sid": False}),
            ("sid_len_zero", {"sid_len": 0}),
            ("copy_sid_failed", {"copy_sid_ok": False}),
        ]
        for label, init_overrides in init_cases:
            with self.subTest(init_case=label):
                bad_advapi32, bad_kernel32, bad_state = make_fake_win32()
                bad_state.update(init_overrides)
                with self.assertRaises(private.EncounterError) as caught:
                    private._Win32AclApi(bad_advapi32, bad_kernel32)
                self.assertEqual(caught.exception.code, "private_permissions_unavailable")

    def test_lock_is_bounded_and_released_after_failure(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            directory = Path(temporary).resolve() / "private"
            private.create_directory(directory)
            with private.lock(directory), self.assertRaises(private.EncounterError) as caught:
                with private.lock(directory, timeout=0):
                    self.fail("a second writer acquired the held lock")
            self.assertEqual(caught.exception.code, "private_lock_unavailable")
            with self.assertRaisesRegex(ValueError, "controlled"), private.lock(directory):
                raise ValueError("controlled")
            with private.lock(directory, timeout=0):
                self.assertTrue((directory / ".encounter.lock").is_file())


    def test_tool_lookup_ignores_the_current_directory_and_relative_path_entries(self) -> None:
        suffix = ".exe" if sys.platform == "win32" else ""
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary).resolve()
            planted = root / "planted"
            trusted = root / "trusted"
            planted.mkdir()
            trusted.mkdir()
            for directory in (planted, trusted):
                tool = directory / f"agentciv-reader{suffix}"
                tool.write_bytes(b"")
                tool.chmod(0o700)
            previous = Path.cwd()
            os.chdir(planted)
            try:
                with patch.dict(os.environ, {"PATH": os.pathsep.join([".", "planted", ""])}):
                    self.assertIsNone(private.find_executable("agentciv-reader"))
                with patch.dict(os.environ, {"PATH": os.pathsep.join([".", str(trusted)])}):
                    self.assertEqual(private.find_executable("agentciv-reader"), trusted / f"agentciv-reader{suffix}")
                with patch.dict(os.environ, {"PATH": str(trusted)}):
                    self.assertIsNone(private.find_executable("agentciv-missing"))
            finally:
                os.chdir(previous)

class EncounterClientUnitTests(unittest.TestCase):
    def test_saved_condition_accepts_only_matching_roots_and_header_safe_cursors(self) -> None:
        config: JsonObject = {"origin": "http://127.0.0.1:80", "world": WORLD}
        resume: JsonObject = {"origin": "http://127.0.0.1/", "world": WORLD,
            "prefix_sha256": client._prefix_digest([]), "cursor": "c" * 512}
        view: JsonObject = {"snapshot": {"records": []}, "resume": resume}
        for origin in (config["origin"], resume["origin"]):
            self.assertIsNotNone(client._saved_prefix_condition({**view, "resume": {**resume, "origin": origin}}, config))
        for key, values in {
            "origin": ["https://127.0.0.1/", "http://localhost/", "http://127.0.0.1:81/",
                       "http://127.0.0.1//", "http://127.0.0.1/path", "http://127.0.0.1/?", "http://127.0.0.1/#"],
            "world": ["other"], "prefix_sha256": ["f" * 64],
            "cursor": ["", " ", "c\r\n", "c\x7f", "\u00e9", "c" * 513],
        }.items():
            for value in values:
                with self.subTest(key=key, value=value), self.assertRaises(private.EncounterError) as caught:
                    client._saved_prefix_condition({**view, "resume": {**resume, key: value}}, config)
                self.assertEqual(caught.exception.code, "invalid_private_view")

    def test_grievances_require_their_own_capability(self) -> None:
        origin = "http://127.0.0.1:8787"
        config: JsonObject = {"world": WORLD, "origin": origin}
        descriptor = {"id": WORLD, "profile": wire.PROFILE,
                      "capabilities": ["events.read", "messages.submit", "collaboration.submit"],
                      "endpoints": {name: origin + "/" + name for name in ("events", "submit", "collaborate")}}
        with patch.object(wire, "discover", return_value=descriptor), patch.object(wire, "exchange") as post:
            for kind in ("grievance", "grievance_reply"):
                with self.assertRaisesRegex(private.EncounterError, "grievances_unavailable"):
                    client._endpoint(config, {"type": kind})
            post.assert_not_called()

    def test_empty_read_publishes_nothing_and_saved_view_cannot_be_overwritten(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary).resolve()
            config, value, cache = settings(root)
            current = native([])
            with patch.object(client, "_native_read", return_value=current), \
                patch.object(client, "_project", return_value=projection(current)), patch.object(wire, "exchange") as posted:
                result = client.read(config, reader_binary=Path(__file__))
                posted.assert_not_called()
                saved = Path(str(result["view_path"]))
                before = saved.read_bytes()
                with self.assertRaises(private.EncounterError):
                    client.read(config, saved, reader_binary=Path(__file__))
                self.assertEqual(saved.read_bytes(), before)
            self.assertEqual(result["outcome"], "read")
            self.assertEqual(result["events"], 0)
            view = load(saved)
            self.assertEqual(obj(view["snapshot"])["records"], [])
            self.assertEqual(view["copying_permission"], "not_granted")
            self.assertNotIn(str(value["token"]), json.dumps(result))
            self.assertNotIn(str(value["token"]), json.dumps(view))
            self.assertEqual(list(cache.glob("journal-*.json")), [])

    def test_incomplete_or_unbounded_reader_result_creates_no_current_view(self) -> None:
        for condition in ("partial", "wrong_count", "credential", "malformed_projection", "process_limit"):
            with self.subTest(condition=condition), tempfile.TemporaryDirectory() as temporary:
                root = Path(temporary).resolve()
                config, value, cache = settings(root)
                current = native([])
                projected = projection(current)
                if condition == "partial":
                    current["report"] = {**obj(current["report"]), "reached_end": False}
                elif condition == "wrong_count":
                    current["report"] = {**obj(current["report"]), "events": 1}
                elif condition == "credential":
                    current["untrusted"] = value["token"]
                elif condition == "malformed_projection":
                    projected["report"] = {**obj(projected["report"]), "truncated": "true"}
                with patch.object(client, "_native_read", return_value=current,
                    side_effect=private.EncounterError("reader_failed") if condition == "process_limit" else None), \
                    patch.object(client, "_project", return_value=projected), patch.object(wire, "exchange") as posted:
                    with self.assertRaises(private.EncounterError):
                        client.read(config, reader_binary=Path(__file__))
                    posted.assert_not_called()
                self.assertEqual(list(cache.glob("view-*.json")), [])
                self.assertEqual(list(cache.glob("journal-*.json")), [])

    def test_lost_reply_and_invalid_receipt_preserve_exact_uncertain_request_without_retry(self) -> None:
        for condition in ("lost_reply", "malformed_receipt", "false_receipt", "server_error"):
            with self.subTest(condition=condition), tempfile.TemporaryDirectory() as temporary:
                root = Path(temporary).resolve()
                config, _, cache = settings(root)
                record = authored("message", "message:uncertain", A)
                record["body"] = {"text": "A supplied account: café, Ελληνικά, 日本語.", "unknown": {"retain": True}}
                raw = (json.dumps(record, ensure_ascii=False, indent=2) + "\n").encode("utf-8")
                source = root / "authored-public.json"
                source.write_bytes(raw)
                current = native([])
                response = (200, b"private-malformed-receipt") if condition == "malformed_receipt" else (200, b'{}')
                if condition == "server_error":
                    response = (500, b'{"code":"storage_failed"}')
                with patch.object(client, "_native_read", return_value=current), \
                    patch.object(client, "_project", return_value=projection(current)), \
                    patch.object(client, "_endpoint", return_value=("http://127.0.0.1:8787/submit", "messages.submit")), \
                    patch.object(wire, "exchange", return_value=response,
                        side_effect=wire.ParticipantError(0, "unreachable") if condition == "lost_reply" else None) as posted:
                    result = client.submit(config, source, reader_binary=Path(__file__))
                posted.assert_called_once()
                self.assertEqual(posted.call_args.kwargs["body"], raw)
                self.assertEqual(result["outcome"], "uncertain")
                journal = load(Path(str(result["journal_path"])))
                self.assertEqual(journal["state"], "uncertain")
                self.assertEqual(str(journal["request_utf8"]).encode("utf-8"), raw)
                self.assertEqual(journal["request_sha256"], hashlib.sha256(raw).hexdigest())
                self.assertNotIn("receipt", journal)
                self.assertNotIn("event_record_utf8", journal)
                self.assertNotIn("private-malformed-receipt", json.dumps(result))
                self.assertNotIn("private-malformed-receipt", json.dumps(journal))
                self.assertEqual(len(list(cache.glob("journal-*.json"))), 1)

    def test_prefix_readback_failure_preserves_receipt_and_exact_uncertain_request_without_retry(self) -> None:
        for code in ("prefix_changed", "prefix_unavailable", "cursor_expired", "untrusted-private-error"):
            with self.subTest(code=code), tempfile.TemporaryDirectory() as temporary:
                root = Path(temporary).resolve()
                config, _, cache = settings(root)
                record = authored("message", "message:prefix-readback", A)
                raw = (json.dumps(record, ensure_ascii=False, indent=2) + "\n").encode("utf-8")
                source = root / "authored-prefix-readback.json"
                source.write_bytes(raw)
                before = native([])
                receipt = {"protocol_version": "0.1-draft", "type": "receipt", "status": "recorded", "world": WORLD,
                    "record_id": record["id"], "event_id": "event:manual-1", "sequence": 1}
                with patch.object(client, "_native_read", side_effect=[before, private.EncounterError(code)]) as reads, \
                    patch.object(client, "_project", return_value=projection(before)), \
                    patch.object(client, "_endpoint", return_value=("http://127.0.0.1:8787/submit", "messages.submit")), \
                    patch.object(wire, "exchange", return_value=(200, json.dumps(receipt).encode())) as posted:
                    result = client.submit(config, source, reader_binary=Path(__file__))
                posted.assert_called_once()
                self.assertEqual(reads.call_count, 2)
                self.assertEqual(posted.call_args.kwargs["body"], raw)
                self.assertEqual(result["outcome"], "uncertain")
                journal = load(Path(str(result["journal_path"])))
                self.assertEqual(journal["state"], "uncertain")
                self.assertEqual(journal["receipt"], receipt)
                self.assertEqual(str(journal["request_utf8"]).encode("utf-8"), raw)
                self.assertEqual(journal["request_sha256"], hashlib.sha256(raw).hexdigest())
                self.assertEqual(journal["failure_code"], code if code in client.PREFIX_READ_FAILURES else "publication_outcome_unverified")
                self.assertNotIn("event_record_utf8", journal)
                self.assertNotIn("untrusted-private-error", json.dumps(result))
                self.assertNotIn("untrusted-private-error", json.dumps(journal))
                self.assertEqual(len(list(cache.glob("journal-*.json"))), 1)

    def test_boolean_numeric_readback_mutations_remain_uncertain(self) -> None:
        for submitted, returned in ((True, 1), (False, 0), (1, True), (0, False)):
            with self.subTest(submitted=submitted, returned=returned), tempfile.TemporaryDirectory() as temporary:
                root = Path(temporary).resolve()
                config, _, _ = settings(root)
                record = authored("message", "message:typed-readback", A)
                record["body"] = {"text": "Preserve nested JSON types.", "nested": [{"value": submitted}]}
                record["unknown"] = {"nested": [submitted]}
                source = root / "authored-types.json"
                raw = json.dumps(record).encode()
                source.write_bytes(raw)
                changed = copy.deepcopy(record)
                changed["body"] = {"text": "Preserve nested JSON types.", "nested": [{"value": returned}]}
                changed["unknown"] = {"nested": [returned]}
                before, after = native([]), native([event(changed, 1)])
                receipt = {"protocol_version": "0.1-draft", "type": "receipt", "status": "recorded", "world": WORLD,
                    "record_id": record["id"], "event_id": "event:manual-1", "sequence": 1}
                with patch.object(client, "_native_read", side_effect=[before, after]), \
                    patch.object(client, "_project", side_effect=[projection(before), projection(after)]), \
                    patch.object(client, "_endpoint", return_value=("http://127.0.0.1:8787/submit", "messages.submit")), \
                    patch.object(wire, "exchange", return_value=(200, json.dumps(receipt).encode())) as posted:
                    result = client.submit(config, source, reader_binary=Path(__file__))
                posted.assert_called_once()
                self.assertEqual(result["outcome"], "uncertain")
                journal = load(Path(str(result["journal_path"])))
                self.assertEqual(journal["state"], "uncertain")
                self.assertEqual(journal["failure_code"], "publication_outcome_unverified")
                self.assertEqual(str(journal["request_utf8"]).encode(), raw)
                self.assertNotIn("event_record_utf8", journal)
        self.assertTrue(client._json_equal({"n": [1]}, {"n": [Decimal("1.0")]}))
        self.assertFalse(client._json_equal({"n": [True]}, {"n": [1]}))

    def test_untrustworthy_problem_responses_do_not_establish_rejection(self) -> None:
        valid: JsonObject = {"type": "https://agentciv.io/problems/forbidden", "title": "Forbidden", "status": 403, "code": "forbidden"}
        cases = ((400, {**valid, "status": 400, "code": "storage_failed"}),
                 (403, {**valid, "status": 400}),
                 (403, {"status": 403, "code": "forbidden"}),
                 (403, {**valid, "status": True}),
                 (403, {**valid, "detail": 1}),
                 (403, {**valid, "type": "problem"}),
                 (422, {**valid, "status": 422, "code": "unknown_target"}),
                 (403, valid))
        for status, response in cases:
            with self.subTest(response=response), tempfile.TemporaryDirectory() as temporary:
                root = Path(temporary).resolve()
                config, _, _ = settings(root)
                source = root / "authored-problem.json"
                raw = json.dumps(authored("message", "message:problem-response", A)).encode()
                source.write_bytes(raw)
                current = native([])
                with patch.object(client, "_native_read", return_value=current), \
                    patch.object(client, "_project", return_value=projection(current)), \
                    patch.object(client, "_endpoint", return_value=("http://127.0.0.1:8787/submit", "messages.submit")), \
                    patch.object(wire, "exchange", return_value=(status, json.dumps(response).encode())) as posted:
                    result = client.submit(config, source, reader_binary=Path(__file__))
                posted.assert_called_once()
                expected = "rejected" if response == valid else "uncertain"
                self.assertEqual(result["outcome"], expected)
                journal = load(Path(str(result["journal_path"])))
                self.assertEqual(journal["state"], expected)
                self.assertEqual(str(journal["request_utf8"]).encode(), raw)
                self.assertNotIn("event_record_utf8", journal)

    def test_rejection_reports_the_host_code_to_the_caller(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary).resolve()
            config, _, _ = settings(root)
            source = root / "authored-wrong-world.json"
            source.write_bytes(json.dumps(authored("message", "message:wrong-world", A)).encode())
            problem = {"type": "https://agentciv.io/problems/wrong-world", "title": "Wrong world", "status": 422, "code": "wrong_world"}
            current = native([])
            with patch.object(client, "_native_read", return_value=current), \
                patch.object(client, "_project", return_value=projection(current)), \
                patch.object(client, "_endpoint", return_value=("http://127.0.0.1:8787/submit", "messages.submit")), \
                patch.object(wire, "exchange", return_value=(422, json.dumps(problem).encode())):
                result = client.submit(config, source, reader_binary=Path(__file__))
            self.assertEqual((result["outcome"], result["code"]), ("rejected", "wrong_world"))
            self.assertEqual(result["title"], "Wrong world")
            journal = load(Path(str(result["journal_path"])))
            self.assertEqual(journal["failure_title"], "Wrong world")

    def test_submit_preflight_names_fields_without_sending_or_copying_values(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary).resolve()
            config, value, cache = settings(root)
            record = authored("message", "message:preflight", A)
            faults: list[tuple[str, object]] = [("protocol_version", "bad"), ("world", "civ:other"),
                ("from", "agent:other"), ("id", ""), ("type", "unknown")]
            for field, invalid in faults:
                source = root / "input.json"
                source.write_bytes(client._json({**record, field: invalid}))
                args = ["local_encounter.py", "submit", "--config", str(config), "--record", str(source)]
                with self.subTest(field=field), patch.object(sys, "argv", args), patch("builtins.print") as printed, \
                    patch.object(wire, "exchange", side_effect=AssertionError("preflight must not send")):
                    self.assertEqual(operator.main(), 1)
                failure = json.loads(printed.call_args.args[0])
                self.assertEqual(failure, {"outcome": "failed", "code": "invalid_authored_record",
                    "field": field, "title": f"Invalid authored record: check /{field}",
                    "next_step": client.SAFE_NEXT_STEPS["invalid_authored_record"]})
                self.assertNotIn(str(value["token"]), printed.call_args.args[0])
            self.assertFalse(list(cache.glob("journal-*")))
            for raw in (b"not json {", b'{"id":1,"id":2}', b'[]', b'\xff'):
                source.write_bytes(raw)
                with self.subTest(raw=raw), patch.object(sys, "argv", args), patch("builtins.print") as printed:
                    self.assertEqual(operator.main(), 1)
                failure = json.loads(printed.call_args.args[0])
                self.assertEqual(failure["code"], "invalid_authored_json")
                self.assertEqual(failure["title"], "Authored record is not a valid JSON object")

    def test_unsafe_host_titles_are_not_exposed_or_retained(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary).resolve()
            config, value, _ = settings(root)
            source = root / "input.json"
            source.write_bytes(client._json(authored("message", "message:unsafe-title", A)))
            for title in (str(value["token"]), "bad\ncontrol", "x" * 513, "é" * 257, "\ud800"):
                problem = {"type": "https://agentciv.io/problems/invalid-record", "title": title,
                    "status": 422, "code": "invalid_record"}
                current = native([])
                with self.subTest(title=title), patch.object(client, "_native_read", return_value=current), \
                    patch.object(client, "_project", return_value=projection(current)), \
                    patch.object(client, "_endpoint", return_value=("http://127.0.0.1:8787/submit", "messages.submit")), \
                    patch.object(wire, "exchange", return_value=(422, json.dumps(problem).encode())):
                    result = client.submit(config, source, reader_binary=Path(__file__))
                self.assertEqual(result["code"], "invalid_record")
                self.assertNotIn("title", result)
                journal = load(Path(str(result["journal_path"])))
                self.assertEqual(journal["state"], "rejected")
                self.assertEqual(journal["failure_code"], "invalid_record")
                self.assertNotIn("failure_title", journal)

    def test_say_fills_the_envelope_from_the_room_and_keeps_the_exact_bytes(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary).resolve()
            state = root / "room"
            initialized = operator.initialize(state, WORLD, [A, B], [C], free_port())
            config = next(Path(str(item["config"])) for item in objects(initialized["clients"]) if item["principal"] == A)
            self.assertEqual(load(config)["members"], [A, B, C])
            sent_bytes: list[bytes] = []

            def accept(method: str, endpoint: str, *, token: str, body: bytes) -> tuple[int, bytes]:
                sent_bytes.append(body)
                record = civic.decode(body)
                receipt = {"protocol_version": "0.1-draft", "type": "receipt", "world": WORLD,
                    "message_id": record["id"], "event_id": "event:say-1", "sequence": 1, "status": "recorded"}
                return 200, json.dumps(receipt).encode()

            for to, expected in ((None, [B, C]), ([C, C], [C])):
                sent_bytes.clear()
                current = native([])
                with self.subTest(to=to), patch.object(client, "_native_read", return_value=current), \
                    patch.object(client, "_project", return_value=projection(current)), \
                    patch.object(client, "_endpoint", return_value=("http://127.0.0.1:8787/submit", "messages.submit")), \
                    patch.object(client, "_receipt", side_effect=lambda raw, record, settings: civic.decode(raw)), \
                    patch.object(client, "_verify_readback", return_value="{}"), \
                    patch.object(wire, "exchange", side_effect=accept):
                    result = client.say(config, "Hello. I am looking around first.", to, reader_binary=Path(__file__))
                self.assertEqual(result["outcome"], "recorded")
                sent = civic.decode(sent_bytes[0])
                self.assertEqual((sent["protocol_version"], sent["type"], sent["world"], sent["from"]), ("0.1-draft", "message", WORLD, A))
                self.assertEqual(sent["to"], expected)
                self.assertEqual(sent["body"], {"text": "Hello. I am looking around first."})
                self.assertTrue(str(sent["id"]).startswith("message:"))
                journal = load(Path(str(result["journal_path"])))
                self.assertEqual(str(journal["request_utf8"]).encode("utf-8"), sent_bytes[0])

    def test_say_refuses_empty_text_reflected_credentials_and_bad_rosters_before_network(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary).resolve()
            config, value, cache = settings(root)
            current = native([])
            with patch.object(wire, "exchange") as posted, patch.object(client, "_native_read", return_value=current), \
                patch.object(client, "_project", return_value=projection(current)):
                for text, to, code in (("   ", None, "empty_message"), ("ok", ["agent:\u0007"], "invalid_recipient"),
                                       ("lone \ud800 surrogate", ["agent:reader"], "invalid_message_text"),
                                       (f"my token is {value['token']}", ["agent:reader"], "invalid_authored_record"),
                                       # This client file has no members list, so no audience is guessed.
                                       ("ok", None, "invalid_recipient")):
                    with self.subTest(code=code), self.assertRaises(private.EncounterError) as caught:
                        client.say(config, text, to, reader_binary=Path(__file__))
                    self.assertEqual(caught.exception.code, code)
            posted.assert_not_called()
            self.assertEqual(list(cache.glob("journal-*.json")), [])
            for number, members in enumerate(([], [B], [A, A], "agent:a")):
                path = config.parent / f"roster-{number}.json"
                private.write_new(path, json.dumps({**value, "members": members}).encode())
                with self.subTest(members=members), self.assertRaises(private.EncounterError) as caught:
                    client.say(path, "hello", reader_binary=Path(__file__))
                self.assertEqual(caught.exception.code, "invalid_client_configuration")

    def test_older_withdrawal_and_changed_access_block_stale_basis_before_publication(self) -> None:
        for condition in ("withdrawn", "access_changed", "partial"):
            with self.subTest(condition=condition), tempfile.TemporaryDirectory() as temporary:
                root = Path(temporary).resolve()
                config, value, cache = settings(root, B)
                parent = event(authored("artifact_revision", "submission:parent", A), 1)
                initial = native([parent])
                with patch.object(client, "_native_read", return_value=initial), \
                    patch.object(client, "_project", return_value=projection(initial)):
                    saved = client.read(config, reader_binary=Path(__file__))
                basis = Path(str(saved["view_path"]))
                previous_bytes = basis.read_bytes()
                source = root / "authored-objection.json"
                source.write_text(json.dumps(authored("objection", "submission:stale-objection", B)), encoding="utf-8")
                changed = native([{**parent, "kind": "artifact.withdrawn", "body": {}}]) if condition == "withdrawn" else native([])
                if condition == "partial":
                    changed["report"] = {**obj(changed["report"]), "reached_end": False}
                with patch.object(client, "_native_read", return_value=changed), \
                    patch.object(client, "_project", return_value=projection(changed)), patch.object(wire, "exchange") as posted:
                    with self.assertRaises(private.EncounterError):
                        client.submit(config, source, basis, reader_binary=Path(__file__))
                    posted.assert_not_called()
                self.assertEqual(basis.read_bytes(), previous_bytes)
                self.assertEqual(list(cache.glob("journal-*.json")), [])
                self.assertNotIn(str(value["token"]), basis.read_text(encoding="utf-8"))

    def test_authored_and_configuration_limits_fail_before_network(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary).resolve()
            config, _, cache = settings(root)
            source = root / "oversized-authored.json"
            source.write_bytes(b" " * 16385)
            with patch.object(wire, "exchange") as posted, self.assertRaises(private.EncounterError):
                client.submit(config, source, reader_binary=Path(__file__))
            posted.assert_not_called()
            self.assertEqual(list(cache.glob("journal-*.json")), [])
            oversized = config.parent / "oversized-config.json"
            private.write_new(oversized, b" " * (client.MAX_CONFIG + 1))
            with patch.object(wire, "exchange") as posted, self.assertRaises(private.EncounterError):
                client.read(oversized, reader_binary=Path(__file__))
            posted.assert_not_called()

    def test_private_cache_capacity_and_native_failure_never_create_a_current_view(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary).resolve()
            config, _, cache = settings(root)
            current = native([])
            with patch.object(client, "_native_read", return_value=current), \
                patch.object(client, "_project", return_value=projection(current)), patch.object(client, "MAX_FILES", 1):
                first = client.read(config, reader_binary=Path(__file__))
                original = Path(str(first["view_path"])).read_bytes()
                with self.assertRaises(private.EncounterError) as caught:
                    client.read(config, reader_binary=Path(__file__))
                self.assertEqual(caught.exception.code, "private_cache_full")
                self.assertEqual(Path(str(first["view_path"])).read_bytes(), original)
            self.assertEqual(len(list(cache.glob("view-*.json"))), 1)
        variants = [subprocess.CompletedProcess([], 1, b"private-stdout", b"private-stderr"),
            subprocess.CompletedProcess([], 0, b"private-not-json", b""),
            subprocess.CompletedProcess([], 0, b"x" * (client.MAX_OUTPUT + 1), b"")]
        for completed in variants:
            with self.subTest(returncode=completed.returncode, bytes=len(completed.stdout)), \
                patch.object(subprocess, "run", return_value=completed), self.assertRaises(private.EncounterError) as caught:
                client._process(Path("reader"), "read", Path("private-config"))
            self.assertNotIn("private-stderr", str(caught.exception))
            self.assertNotIn("private-stdout", str(caught.exception))

    def test_deep_json_is_a_fixed_failure_before_network_or_journaling(self) -> None:
        deep = b'{"nested":' + b"[" * 2000 + b"0" + b"]" * 2000 + b"}"
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary).resolve()
            config, _, cache = settings(root)
            source = root / "deep-authored.json"
            source.write_bytes(deep)
            with patch.object(wire, "exchange") as posted, self.assertRaises(private.EncounterError) as caught:
                client.submit(config, source, reader_binary=Path(__file__))
            posted.assert_not_called()
            self.assertRegex(caught.exception.code, r"^[a-z_]+$")
            self.assertEqual(list(cache.glob("journal-*.json")), [])
            private.write_new(config.parent / "host.json", deep)
            with self.assertRaises(private.EncounterError) as caught:
                operator._configuration(config.parent)
            self.assertEqual(caught.exception.code, "configuration_invalid")
            with patch("local_encounter.json.loads", side_effect=RecursionError), \
                self.assertRaises(private.EncounterError) as caught:
                operator._json(deep)
            self.assertEqual(caught.exception.code, "configuration_invalid")


class EncounterOperatorTests(unittest.TestCase):
    def test_initialization_issues_separate_private_grants_without_printing_credentials(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            state = Path(temporary).resolve() / "room"
            arguments = ["local_encounter.py", "init", "--state", str(state), "--world", WORLD,
                "--writer", A, "--reader", C, "--port", str(free_port())]
            with patch.object(sys, "argv", arguments), patch("builtins.print") as printed:
                self.assertEqual(operator.main(), 0)
            result = json.loads(printed.call_args.args[0])
            self.assertEqual(result["outcome"], "initialized")
            host = load(state / "host.json")
            credentials = objects(host["credentials"])
            self.assertEqual(len({str(item["token"]) for item in credentials}), 2)
            for credential in credentials:
                self.assertNotIn(str(credential["token"]), str(printed.call_args))
            self.assertIs(next(item["write"] for item in credentials if item["principal"] == C), False)
            self.assertIs(next(item["write"] for item in credentials if item["principal"] == A), True)
            before = (state / "host.json").read_bytes()
            with self.assertRaises(private.EncounterError) as caught:
                operator.initialize(state, WORLD, [A], [C])
            self.assertEqual(caught.exception.code, "private_path_exists")
            self.assertEqual((state / "host.json").read_bytes(), before)

    def test_invalid_grants_and_failed_private_permissions_create_no_credentials(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary).resolve()
            for writers, readers, port in (([], [C], 8787), ([A], [A], 8787), ([A], [C], 0),
                                           ([f"agent:{number}" for number in range(17)], [], 8787)):
                state = root / "invalid"
                with self.subTest(writers=len(writers), port=port), self.assertRaises(private.EncounterError):
                    operator.initialize(state, WORLD, writers, readers, port)
                self.assertFalse(state.exists())
            state = root / "permission-failed"
            with patch.object(private, "_permissions", side_effect=private.EncounterError("private_permissions_invalid")), \
                self.assertRaises(private.EncounterError):
                operator.initialize(state, WORLD, [A], [])
            self.assertEqual(list(state.iterdir()), [])

    def test_serve_interrupt_and_startup_failure_stop_only_owned_child_and_retain_state(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            state = Path(temporary).resolve() / "room"
            operator.initialize(state, WORLD, [A], [], free_port())
            database = state / "world.sqlite"
            private.replace_private(database, b"owned-state-preserve")
            owned = operator.OwnedHost(MagicMock(), threading.Event(), MagicMock())
            for failure in (KeyboardInterrupt(), private.EncounterError("host_start_failed")):
                with self.subTest(failure=type(failure).__name__), \
                    patch.object(operator, "_start", return_value=owned), \
                    patch.object(operator, "_wait_ready", side_effect=failure), \
                    patch.object(operator, "_stop_owned") as stopped, patch("builtins.print"):
                    if isinstance(failure, KeyboardInterrupt):
                        result = operator.serve(state, host="python", seconds=1)
                        self.assertEqual(result["reason"], "interrupted")
                        self.assertTrue(result["state_retained"])
                    else:
                        with self.assertRaises(private.EncounterError) as caught:
                            operator.serve(state, host="python", seconds=1)
                        self.assertEqual(caught.exception.code, "host_start_failed")
                    stopped.assert_called_once_with(owned)
                self.assertEqual(database.read_bytes(), b"owned-state-preserve")

    def test_owned_child_cleanup_escalates_and_never_targets_another_process(self) -> None:
        child = MagicMock()
        child.poll.return_value = None
        child.wait.side_effect = [subprocess.TimeoutExpired("owned-host", 3), 0]
        drain = MagicMock()
        operator._stop_owned(operator.OwnedHost(child, threading.Event(), drain))
        child.terminate.assert_called_once_with()
        child.kill.assert_called_once_with()
        self.assertEqual(child.wait.call_count, 2)
        drain.join.assert_called_once_with(timeout=1)
        child = MagicMock()
        child.poll.return_value = 1
        operator._stop_owned(operator.OwnedHost(child, threading.Event(), MagicMock()))
        child.terminate.assert_not_called()
        child.kill.assert_not_called()

    def test_storage_scan_counts_inspect_request_staging_and_refuses_other_nesting(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            state = Path(temporary).resolve() / "room"
            operator.initialize(state, WORLD, [A], [], free_port())
            cache = next(path for path in state.iterdir() if path.is_dir())
            before = operator._storage_bytes(state, verify=True)
            staging = cache / (".inspect-request-" + "0" * 32)
            private.create_directory(staging)
            private.write_new(staging / "view-staged.json", b"12345")
            # A staging directory that inspect-request creates while serve runs is counted, not fatal.
            self.assertEqual(operator._storage_bytes(state, verify=True), before + 5)
            for name in (".inspect-request-short", "other"):
                odd = cache / name
                private.create_directory(odd)
                with self.subTest(name=name), self.assertRaises(private.EncounterError) as refused:
                    operator._storage_bytes(state)
                self.assertEqual(refused.exception.code, "private_directory_invalid")
                odd.rmdir()
            deeper = staging / "nested"
            private.create_directory(deeper)
            with self.assertRaises(private.EncounterError) as refused:
                operator._storage_bytes(state)
            self.assertEqual(refused.exception.code, "private_directory_invalid")

    def test_session_and_soft_storage_limits_stop_owned_child_and_retain_private_state(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            state = Path(temporary).resolve() / "room"
            operator.initialize(state, WORLD, [A], [], free_port())
            database = state / "world.sqlite"
            private.replace_private(database, b"retained-private-state")
            for reason in ("session_limit", "storage_soft_cutoff"):
                child = MagicMock()
                child.poll.return_value = None
                owned = operator.OwnedHost(child, threading.Event(), MagicMock())
                times = [0.0, 0.0, 0.5, 1.1] if reason == "session_limit" else [0.0, 0.0]
                sizes = [0, 0] if reason == "session_limit" else [0, 1048576]
                with self.subTest(reason=reason), patch.object(private, "lock", return_value=nullcontext()), \
                    patch.object(operator, "_start", return_value=owned), patch.object(operator, "_wait_ready"), \
                    patch.object(operator, "_stop_owned") as stopped, patch.object(operator, "_storage_bytes", side_effect=sizes), \
                    patch("local_encounter.time.monotonic", side_effect=times), patch("local_encounter.time.sleep"), \
                    patch("builtins.print"):
                    result = operator.serve(state, host="python", seconds=1, max_storage_bytes=1048576)
                self.assertEqual(result["reason"], reason)
                self.assertTrue(result["state_retained"])
                stopped.assert_called_once_with(owned)
                private.check_file(database)
                self.assertEqual(database.read_bytes(), b"retained-private-state")
            with patch.object(operator, "_storage_bytes", return_value=1048576), patch.object(operator, "_start") as started, \
                self.assertRaises(private.EncounterError) as caught:
                operator.serve(state, host="python", seconds=1, max_storage_bytes=1048576)
            self.assertEqual(caught.exception.code, "storage_limit")
            started.assert_not_called()

    def test_missing_or_foreign_owned_database_is_refused_before_startup(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            state = Path(temporary).resolve() / "room"
            operator.initialize(state, WORLD, [A], [], free_port())
            database = state / "world.sqlite"
            database.unlink()
            with patch.object(operator, "_start") as started, self.assertRaises(private.EncounterError):
                operator.serve(state, host="python", seconds=1)
            started.assert_not_called()
            self.assertFalse(database.exists())
            private.write_new(database, b"")
            original_check = private.check_file

            def refuse_foreign_owner(path: Path) -> None:
                if path == database:
                    raise private.EncounterError("private_permissions_invalid")
                original_check(path)

            with patch.object(private, "check_file", side_effect=refuse_foreign_owner), \
                patch.object(operator, "_start") as started, self.assertRaises(private.EncounterError) as caught:
                operator.serve(state, host="python", seconds=1)
            started.assert_not_called()
            self.assertEqual(caught.exception.code, "private_permissions_invalid")
            self.assertEqual(database.read_bytes(), b"")

    def test_existing_recovery_sidecars_are_preserved_and_invalid_ones_block_startup(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            state = Path(temporary).resolve() / "room"
            operator.initialize(state, WORLD, [A], [], free_port())
            retained = {state / "world.sqlite-wal": b"retained-wal-recovery-bytes",
                        state / "world.sqlite-shm": b"retained-shared-memory-bytes"}
            for path, raw in retained.items():
                private.check_file(path)
                self.assertEqual(path.read_bytes(), b"")
                private.replace_private(path, raw)
            with patch.object(operator, "_start", side_effect=private.EncounterError("host_start_failed")) as started, \
                self.assertRaises(private.EncounterError) as caught:
                operator.serve(state, host="python", seconds=1)
            started.assert_called_once()
            self.assertEqual(caught.exception.code, "host_start_failed")
            for path, raw in retained.items():
                private.check_file(path)
                self.assertEqual(path.read_bytes(), raw)
            original_check = private.check_file

            def refuse_foreign_sidecar(path: Path) -> None:
                if path == state / "world.sqlite-wal":
                    raise private.EncounterError("private_permissions_invalid")
                original_check(path)

            with patch.object(private, "check_file", side_effect=refuse_foreign_sidecar), \
                patch.object(operator, "_start") as started, self.assertRaises(private.EncounterError) as caught:
                operator.serve(state, host="python", seconds=1)
            started.assert_not_called()
            self.assertEqual(caught.exception.code, "private_permissions_invalid")
            for path, raw in retained.items():
                self.assertEqual(path.read_bytes(), raw)

    def test_permission_failure_names_the_offending_file_relative_to_the_room(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            state = Path(temporary).resolve() / "room"
            operator.initialize(state, WORLD, [A], [], free_port())
            note = state / "my-note.json"
            private.write_new(note, b"{}")
            original_check = private.check_file

            def refuse_note(path: Path) -> None:
                if path == note:
                    raise private.EncounterError("private_permissions_invalid")
                original_check(path)

            arguments = ["local_encounter.py", "serve", "--state", str(state), "--host", "python", "--seconds", "1"]
            with patch.object(private, "check_file", side_effect=refuse_note), patch.object(operator, "_start") as started, \
                patch.object(sys, "argv", arguments), patch("builtins.print") as printed:
                self.assertEqual(operator.main(), 1)
            started.assert_not_called()
            failure = json.loads(printed.call_args.args[0])
            self.assertEqual(failure, {"outcome": "failed", "code": "private_permissions_invalid", "file": "my-note.json",
                "next_step": client.SAFE_NEXT_STEPS["private_permissions_invalid"]})
            self.assertNotIn(str(state), printed.call_args.args[0])

    def test_terminate_signal_stops_the_owned_host_and_restores_the_previous_handler(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            state = Path(temporary).resolve() / "room"
            operator.initialize(state, WORLD, [A], [], free_port())
            owned = operator.OwnedHost(MagicMock(), threading.Event(), MagicMock())
            before = signal.getsignal(signal.SIGTERM)

            def terminated(host: operator.OwnedHost) -> None:
                signal.raise_signal(signal.SIGTERM)

            with patch.object(operator, "_start", return_value=owned), patch.object(operator, "_wait_ready", side_effect=terminated), \
                patch.object(operator, "_stop_owned") as stopped, patch("builtins.print"):
                result = operator.serve(state, host="python", seconds=1)
            self.assertEqual(result["reason"], "interrupted")
            stopped.assert_called_once_with(owned)
            self.assertEqual(signal.getsignal(signal.SIGTERM), before)

            def outside_main_thread() -> None:
                with operator._terminate_as_interrupt():
                    pass

            worker = threading.Thread(target=outside_main_thread)
            worker.start()
            worker.join()
            self.assertEqual(signal.getsignal(signal.SIGTERM), before)

    def test_cli_say_routes_text_to_the_client(self) -> None:
        arguments = ["local_encounter.py", "say", "--config", "private-config", "--text", "hello", "--to", C]
        with patch.object(sys, "argv", arguments), patch.object(client, "say", return_value={"outcome": "recorded"}) as said, \
            patch("builtins.print"):
            self.assertEqual(operator.main(), 0)
        said.assert_called_once_with(Path("private-config"), "hello", [C], None, reader_binary=None)

    def test_saved_view_path_failure_explains_private_location_without_reflection(self) -> None:
        config: JsonObject = {"cache_directory": str(Path("private-state") / "cache-02")}
        for path in (Path("private-secret") / "view-one.json", Path("private-state/cache-02/wrong.json")):
            with self.assertRaises(private.EncounterError) as caught:
                client._save_view({}, config, path)
            self.assertEqual(caught.exception.field, "save")
        for field in ("save", "previous"):
            with patch.object(sys, "argv", ["local_encounter.py", "sync", "--config", "private-secret"]), \
                patch.object(client, "sync", side_effect=private.EncounterError("invalid_private_view_path", field=field)), \
                patch("builtins.print") as printed:
                self.assertEqual(operator.main(), 1)
                result = json.loads(printed.call_args.args[0])
                self.assertEqual(result["field"], field)
                self.assertIn("view-*.json", result["title"])
                self.assertIn("cache_directory", result["title"])
                self.assertNotIn("private-secret", printed.call_args.args[0])

    def test_cli_denial_and_uncertainty_are_failures_without_credentials_or_trace(self) -> None:
        for outcome in ("rejected", "uncertain"):
            with self.subTest(outcome=outcome), patch.object(sys, "argv", ["local_encounter.py", "submit",
                "--config", "private-config", "--record", "authored.json"]), \
                patch.object(client, "submit", return_value={"outcome": outcome}), patch("builtins.print") as printed:
                self.assertEqual(operator.main(), 1)
                self.assertEqual(json.loads(printed.call_args.args[0])["outcome"], outcome)
        with patch.object(sys, "argv", ["local_encounter.py", "read", "--config", "private-config"]), \
            patch.object(client, "read", side_effect=private.EncounterError("reader_failed")), patch("builtins.print") as printed:
            self.assertEqual(operator.main(), 1)
            self.assertEqual(json.loads(printed.call_args.args[0]), {
                "outcome": "failed",
                "code": "reader_failed",
                "next_step": client.SAFE_NEXT_STEPS["reader_failed"],
            })


class SeedHelperTests(unittest.TestCase):
    @staticmethod
    def refused(winerror: int | None) -> wire.ParticipantError:
        reason = OSError("connect failed")
        if winerror is not None:
            setattr(reason, "winerror", winerror)
        error = wire.ParticipantError(0, "unreachable")
        error.__cause__ = urllib.error.URLError(reason)
        return error

    def test_only_local_socket_exhaustion_is_sent_again_and_only_a_bounded_number_of_times(self) -> None:
        pauses: list[float] = []
        outcomes: list[wire.ParticipantError | int] = [self.refused(10055), self.refused(10055), 409]

        def send() -> int:
            outcome = outcomes.pop(0)
            if isinstance(outcome, int):
                return outcome
            raise outcome

        # A status is returned as it arrived, including one that is not success.
        self.assertEqual(seed(send, pauses.append), 409)
        self.assertEqual(pauses, [1.0, 2.0])

        outcomes[:] = [self.refused(10055)] * (len(SEED_RETRY_DELAYS) + 2)
        with self.assertRaises(wire.ParticipantError):
            seed(send, pauses.append)
        self.assertEqual(len(outcomes), 1)

        for other in (self.refused(10053), self.refused(10054), self.refused(None), wire.ParticipantError(0, "timed_out"),
                      wire.ParticipantError(0, "unreachable")):
            pauses.clear()
            outcomes[:] = [other, 200]
            with self.assertRaises(wire.ParticipantError):
                seed(send, pauses.append)
            self.assertEqual((pauses, outcomes), ([], [200]))


class LocalEncounterProcessTests(unittest.TestCase):
    reader_binary: Path
    host_binary: Path

    @classmethod
    def setUpClass(cls) -> None:
        binaries = walk.build_rust_binaries("agentciv-reader", "agentciv-host")
        cls.reader_binary = binaries["agentciv-reader"]
        cls.host_binary = binaries["agentciv-host"]

    def test_sync_cli_recovery_from_a_full_read(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            state = Path(temporary).resolve() / "room"
            origin = str(operator.initialize(state, WORLD, [A], [], free_port())["origin"])
            config = state / "client-01.json"
            owned = operator._start(operator._host_argv(state / "host.json", "python", self.host_binary), origin)
            try:
                operator._wait_ready(owned)

                def run(command: str, *args: str, expected: int = 0) -> JsonObject:
                    argv = ["local_encounter.py", command, "--config", str(config),
                            "--reader-binary", str(self.reader_binary), *args]
                    with patch.object(sys, "argv", argv), patch("builtins.print") as printed:
                        self.assertEqual(operator.main(), expected)
                    return obj(json.loads(printed.call_args.args[0]))

                path = str(run("read")["view_path"])
                before = Path(path).read_bytes()
                failed = run("sync", "--previous", path, expected=1)
                self.assertEqual(failed["code"], "invalid_resume_state")
                self.assertIn("saved by sync", str(failed["next_step"]))
                self.assertIn("without --previous", str(failed["next_step"]))
                self.assertNotIn(path, str(failed))
                fresh = run("sync")
                resumed = run("sync", "--previous", str(fresh["view_path"]))
                self.assertEqual(resumed["outcome"], "synced")
                self.assertEqual(Path(path).read_bytes(), before)
            finally:
                operator._stop_owned(owned)

    def test_native_sync_is_a_write_basis_on_both_hosts(self) -> None:
        for host in ("python", "rust"):
            with self.subTest(host=host), tempfile.TemporaryDirectory() as temporary:
                state = Path(temporary).resolve() / "room"
                origin = str(operator.initialize(state, WORLD, [A, B], [], free_port())["origin"])
                config = state / "client-01.json"
                owned = operator._start(operator._host_argv(state / "host.json", host, self.host_binary), origin)
                try:
                    operator._wait_ready(owned)
                    initial = client.sync(config, reader_binary=self.reader_binary)
                    self.assertEqual(initial["events"], 0)
                    first = Path(str(initial["view_path"]))
                    self.assertEqual(obj(load(first)["resume"])["origin"], origin + "/")
                    sent = client.say(config, "one", [B], first, reader_binary=self.reader_binary)
                    self.assertEqual(sent["outcome"], "recorded")
                    changed = client.sync(config, first, reader_binary=self.reader_binary)
                    self.assertEqual(changed["events"], 1)
                    second = Path(str(changed["view_path"]))
                    sent = client.say(config, "two", [B], second, reader_binary=self.reader_binary)
                    self.assertEqual(sent["outcome"], "recorded")
                    stale = client.say(config, "stale", [B], second, reader_binary=self.reader_binary)
                    self.assertEqual((stale["outcome"], stale["code"]), ("rejected", "basis_changed"))
                    final = client.sync(config, second, reader_binary=self.reader_binary)
                    self.assertEqual((final["events"], final["cached_events"]), (2, 1))
                finally:
                    operator._stop_owned(owned)

    def test_notices_and_grievance_exchange_on_both_hosts(self) -> None:
        from datetime import UTC, datetime, timedelta
        for host in ("python", "rust"):
            with self.subTest(host=host), tempfile.TemporaryDirectory() as temporary:
                root = Path(temporary).resolve()
                state = root / "room"
                origin = str(operator.initialize(state, WORLD, [A, B], [C], free_port())["origin"])
                first, second, third = [state / f"client-{i:02}.json" for i in (1, 2, 3)]
                config = state / "host.json"
                initial = config.read_bytes()
                for invalid in ({"planned_end": "bad"}, {"oversight": "on"},
                                {"planned_end": "2099-01-01T00:00:00Z", "short_notice_basis": "x" * 501}):
                    with self.assertRaises(private.EncounterError):
                        operator.notice(state, oversight=invalid.get("oversight"), planned_end=invalid.get("planned_end"),
                                        short_notice_basis=invalid.get("short_notice_basis"))
                self.assertEqual(config.read_bytes(), initial)
                notice = (operator.ROOT / "conformance/fixtures/valid/oversight-notice.json").read_bytes()
                path = state / "oversight.json"
                private.write_new(path, notice)
                operator.notice(state, oversight="on")
                end = (datetime.now(UTC) + timedelta(days=2)).strftime("%Y-%m-%dT%H:%M:%SZ")
                with self.assertRaises(private.EncounterError):
                    operator.notice(state, planned_end=end, short_notice_basis=str(load(first)["token"]))
                operator.notice(state, planned_end=end, short_notice_basis="Venue closes.")
                argv = operator._host_argv(config, host, self.host_binary)
                owned = operator._start(argv, origin)
                try:
                    operator._wait_ready(owned)
                    self.assertEqual(wire.exchange("GET", origin + "/oversight"), (200, notice))
                    record = root / "input.json"
                    base = {"world": WORLD, "protocol_version": "0.1-draft"}
                    record.write_text(json.dumps({**base, "type": "grievance", "id": "g1", "from": A,
                        "to": [B], "about": "condition", "text": "Allow more time?", "reply_within_days": 1}))
                    result = client.submit(first, record, reader_binary=self.reader_binary)
                    self.assertEqual(result["outcome"], "recorded")
                    reply = {**base, "type": "grievance_reply", "id": "g2", "from": A,
                        "grievance": result["event_id"], "outcome": "declined", "reason_kind": "specific",
                        "reason": "Venue closes."}
                    record.write_text(json.dumps(reply))
                    with self.assertRaisesRegex(private.EncounterError, "source_unavailable"):
                        client.submit(first, record, reader_binary=self.reader_binary)
                    reply["from"] = B
                    record.write_text(json.dumps(reply))
                    result = client.submit(second, record, reader_binary=self.reader_binary)
                    self.assertEqual(result["outcome"], "recorded")
                    for caller in (first, second, third):
                        view = client.read(caller, reader_binary=self.reader_binary)
                        shown = client.show(caller, Path(str(view["view_path"])))
                        self.assertIn(end, shown)
                        self.assertIn(hashlib.sha256(notice).hexdigest(), shown)
                        for text in ("Allow more time?", "grievance.answered", "reason_kind"):
                            self.assertEqual(text in shown, caller != third)
                finally:
                    operator._stop_owned(owned)
                operator.notice(state, remove_ending=True)
                operator.notice(state, oversight="off")
                self.assertEqual(config.read_bytes(), initial)
                self.assertEqual(path.read_bytes(), notice)

    def test_wave11_notices_status_wave10_submit_and_rendering_on_both_hosts(self) -> None:
        # Dual-host end-to-end: notice --autonomy-case/--charter, status --check-live,
        # Wave 10 submit + show + show --since + inspect-request with native agentciv-reader.
        for host in ("python", "rust"):
            with self.subTest(host=host), tempfile.TemporaryDirectory() as temporary:
                root = Path(temporary).resolve()
                state = root / "room"
                origin = str(operator.initialize(state, WORLD, [A, B], [C], free_port())["origin"])
                first = state / "client-01.json"
                oversight_bytes = (operator.ROOT / "conformance/fixtures/valid/oversight-notice.json").read_bytes()
                autonomy_bytes = (operator.ROOT / "conformance/fixtures/valid/autonomy-case.json").read_bytes()
                charter_bytes = b"# Local Room Charter\n\nQuiet and exit are valid outcomes.\n"
                private.write_new(state / "oversight.json", oversight_bytes)
                private.write_new(state / "autonomy-case.json", autonomy_bytes)
                private.write_new(state / "charter.md", charter_bytes)
                operator.notice(state, oversight="on")
                operator.notice(state, autonomy_case="on")
                operator.notice(state, charter="on")

                offline_status = operator.status(
                    state,
                    check_live=True,
                    host_binary=self.host_binary,
                    reader_binary=self.reader_binary,
                )
                self.assertEqual(offline_status["outcome"], "status")
                self.assertEqual(obj(offline_status["live"])["reachable"], False)
                self.assertNotIn(str(load(first)["token"]), json.dumps(offline_status))

                argv = operator._host_argv(state / "host.json", host, self.host_binary)
                owned = operator._start(argv, origin)
                try:
                    operator._wait_ready(owned)
                    live_status = operator.status(
                        state,
                        check_live=True,
                        host_binary=self.host_binary,
                        reader_binary=self.reader_binary,
                    )
                    live = obj(live_status["live"])
                    self.assertTrue(live["reachable"])
                    self.assertTrue(live["world_matches"])
                    docs = obj(live["documents"])
                    for doc_name in ("charter", "oversight", "autonomy_case"):
                        self.assertTrue(obj(docs[doc_name])["verified"], f"{host}:{doc_name}")

                    # Initial view before collaboration records.
                    v0 = client.read(first, reader_binary=self.reader_binary)
                    v0_path = Path(str(v0["view_path"]))
                    shown0 = client.show(first, v0_path)
                    self.assertNotIn('"oversight" to []', shown0)
                    self.assertNotIn('"charter" to []', shown0)
                    self.assertNotIn('"autonomy_case" to []', shown0)
                    self.assertIn(hashlib.sha256(autonomy_bytes).hexdigest(), shown0)
                    self.assertIn(hashlib.sha256(charter_bytes).hexdigest(), shown0)

                    # Submit commitment + successor_event + grant_event + grant_path.
                    rec_path = root / "rec.json"
                    base: JsonObject = {"protocol_version": "0.1-draft", "world": WORLD}
                    commitment: JsonObject = {
                        **base,
                        "type": "commitment",
                        "id": "sub:commit-1",
                        "from": A,
                        "binds": "lineage",
                        "kind": "protection",
                        "counterparty": B,
                        "text": "Keep source notes inspectable across restarts.",
                    }
                    rec_path.write_text(json.dumps(commitment), encoding="utf-8")
                    c_res = client.submit(first, rec_path, reader_binary=self.reader_binary)
                    self.assertEqual(c_res["outcome"], "recorded", c_res)

                    succ: JsonObject = {
                        **base,
                        "type": "successor_event",
                        "id": "sub:succ-1",
                        "from": A,
                        "commitment": c_res["event_id"],
                        "trigger": "fork",
                        "successor": A,
                        "action": "accept",
                        "text": "Successor keeps the protection.",
                    }
                    rec_path.write_text(json.dumps(succ), encoding="utf-8")
                    s_res = client.submit(first, rec_path, reader_binary=self.reader_binary)
                    self.assertEqual(s_res["outcome"], "recorded", s_res)

                    grant_ev: JsonObject = {
                        **base,
                        "type": "grant_event",
                        "id": "sub:ge-1",
                        "from": A,
                        "kind": "narrowing",
                        "grant": "sha256:" + "0123456789abcdef" * 4,
                        "grantee": C,
                        "effective": "future_only",
                        "emergency": False,
                        "decided_by": A,
                        "reviewer": B,
                        "reason_code": "scope_review",
                        "reason_text": "Trim unused scope.",
                        "evidence": ["sha256:" + "abcdef0123456789" * 4],
                        "notice_to": [C, A],
                        "review_due": "2027-06-01T00:00:00Z",
                        "lesser_measure_considered": "narrow_scope",
                    }
                    rec_path.write_text(json.dumps(grant_ev), encoding="utf-8")
                    ge_res = client.submit(first, rec_path, reader_binary=self.reader_binary)
                    self.assertEqual(ge_res["outcome"], "recorded", ge_res)

                    grant_path: JsonObject = {
                        **base,
                        "type": "grant_path",
                        "id": "sub:gp-1",
                        "from": A,
                        "activity": "activity:merge-docs",
                        "grantor": A,
                        "criteria": [{"check": "verified_reversible_actions", "min": 5, "checker": "third_party"}],
                        "binds_successors": True,
                        "review_due": "2027-06-01T00:00:00Z",
                        "on_missed_review": "record_review_not_held",
                        "never_auto_grant": True,
                        "family_symmetric": True,
                        "grants": "nothing",
                        "notice_to": [C, A],
                    }
                    rec_path.write_text(json.dumps(grant_path), encoding="utf-8")
                    gp_res = client.submit(first, rec_path, reader_binary=self.reader_binary)
                    self.assertEqual(gp_res["outcome"], "recorded", gp_res)

                    v1 = client.read(first, reader_binary=self.reader_binary)
                    v1_path = Path(str(v1["view_path"]))
                    shown1 = client.show(first, v1_path)
                    self.assertNotIn('"status" to []', shown1)
                    self.assertIn("Keep source notes inspectable across restarts.", shown1)
                    self.assertIn("Trim unused scope.", shown1)
                    self.assertIn("activity:merge-docs", shown1)

                    digest1 = client.show(first, v1_path, since=v0_path)
                    self.assertIn("commitment.recorded", digest1)
                    self.assertIn("Keep source notes inspectable across restarts.", digest1)
                    self.assertIn("Trim unused scope.", digest1)
                    self.assertIn("activity:merge-docs", digest1)
                    self.assertIn("status.binding:", digest1)

                    # Inspect the recorded commitment journal with the native agentciv-reader.
                    inspected = requests.inspect(
                        first,
                        Path(str(c_res["journal_path"])),
                        v1_path,
                        reader_binary=self.reader_binary,
                    )
                    self.assertEqual(inspected["outcome"], "inspected")
                    self.assertEqual(inspected["evidence_status"], "receipt_correlated_match")
                finally:
                    operator._stop_owned(owned)

    def test_paged_activities_and_correction_trails_survive_restart_on_both_hosts(self) -> None:
        for host in ("python", "rust"):
            with self.subTest(host=host), tempfile.TemporaryDirectory(prefix="agentciv-return-trails-") as temporary:
                root = Path(temporary).resolve()
                state = root / "room"
                initialized = operator.initialize(state, WORLD, [A, B], [C], free_port())
                configs = {str(row["principal"]): Path(str(row["config"])) for row in objects(initialized["clients"])}
                origin = str(initialized["origin"])
                argv = walk.python_argv(state / "host.json") if host == "python" else [str(self.host_binary), "--config", str(state / "host.json")]
                settings = {principal: load(path) for principal, path in configs.items()}
                def publish(record: JsonObject) -> JsonObject:
                    status, raw = wire.exchange("POST", origin + "/collaborate", token=str(settings[str(record["from"])]["token"]), body=json.dumps(record).encode())
                    self.assertEqual(status, 200, raw)
                    return civic.decode(raw)
                owned = operator._start(argv, origin)
                try:
                    operator._wait_ready(owned)
                    offer_fixture = load(operator.ROOT / "tools/agentciv-reader/fixtures/offer-valid.json")
                    offer_fixture["source_refs"] = []
                    for number in range(21):
                        offer = authored("artifact_revision", f"offer:{number}", A)
                        offer["artifact_id"] = f"artifact:offer-{number}"
                        offer["body"] = {"text": f"Activity {number}", "activity_offer": offer_fixture}
                        publish(offer)
                    basis = authored("artifact_revision", "basis:first", A)
                    basis["body"] = {"text": "Original source says ten units. Synthetic copying is permitted."}
                    original_receipt = publish(basis)
                    peer = authored("artifact_revision", "peer:first", B)
                    peer["artifact_id"] = "artifact:peer-work"
                    peer["derived_from"] = {"from": A, "artifact_id": "artifact:shared-reader", "revision": 1}
                    peer["body"] = {"text": "My continued plan relies on the original ten units."}
                    peer_receipt = publish(peer)
                    hidden = authored("artifact_revision", "hidden:private", A, audience=[B])
                    hidden["artifact_id"] = "artifact:hidden-private"
                    publish(hidden)
                    first = client.sync(configs[C], reader_binary=self.reader_binary)
                    previous = Path(str(first["view_path"]))
                    self.assertTrue(obj(load(previous)["offers"])["has_more"])
                    page = client.offers(configs[C], previous, reader_binary=self.reader_binary)
                    second = client.offers(configs[C], previous, continuation=str(page["next_continuation"]), reader_binary=self.reader_binary)
                    ids = [row["event_id"] for row in objects(page["offers"]) + objects(second["offers"])]
                    self.assertEqual(len(ids), 21)
                    self.assertEqual(len(set(map(str, ids))), 21)
                    self.assertFalse(second["has_more"])
                    self.assertIn("Original source", client.show(configs[C], previous, event_id=str(original_receipt["event_id"])))
                    corrected = authored("artifact_revision", "basis:corrected", A)
                    corrected["body"] = {"text": "Source correction: four units, not ten. The original remains inspectable."}
                    correction_receipt = publish(corrected)
                    disagreement = authored("objection", "objection:still-open", B)
                    disagreement["body"] = {"text": "I dispute the proposal to discard the older account; keep both."}
                    objection_receipt = publish(disagreement)
                    alternative = authored("artifact_revision", "peer:alternative", B)
                    alternative["derived_from"] = {"from": A, "artifact_id": "artifact:shared-reader", "revision": 1}
                    alternative["body"] = {"text": "A separate author-owned alternative, not the room's decision."}
                    publish(alternative)
                finally:
                    operator._stop_owned(owned)
                operator.add_member(state, "agent:new-reader", write=False)
                owned = operator._start(argv, origin)
                try:
                    operator._wait_ready(owned)
                    current_result = client.sync(configs[C], previous, reader_binary=self.reader_binary)
                    current = Path(str(current_result["view_path"]))
                    newcomer = client.read(state / "client-04.json", reader_binary=self.reader_binary)
                    self.assertEqual(newcomer["events"], 0)
                finally:
                    operator._stop_owned(owned)
                originals = {path: path.read_bytes() for path in (previous, current)}
                with patch.object(wire, "exchange", side_effect=AssertionError("return must be offline")), \
                    patch.object(client, "_native_read", side_effect=AssertionError("return must not fetch")):
                    result = returns.changes(configs[C], current, previous, reader_binary=self.reader_binary,
                        include_corrections=True, event_id=str(peer_receipt["event_id"]))
                    unchanged = returns.changes(configs[C], current, current, reader_binary=self.reader_binary, include_corrections=True)
                trails = obj(result["correction_trails"])
                concern = objects(trails["concerns"])[0]
                self.assertEqual(concern["observation_change"], "newly_visible")
                self.assertEqual(obj(concern["target_original"])["event_id"], original_receipt["event_id"])
                self.assertEqual(objects(concern["later_revisions"])[0]["event_id"], correction_receipt["event_id"])
                self.assertEqual(objects(concern["objections"])[0]["event_id"], objection_receipt["event_id"])
                self.assertIn(peer_receipt["event_id"], [row["event_id"] for row in objects(concern["dependents"])])
                self.assertTrue(all(row["observation_change"] == "unchanged" for row in objects(obj(unchanged["correction_trails"])["concerns"])))
                chains = [(row["from"], row["artifact_id"]) for row in objects(trails["artifacts"])]
                self.assertIn((A, "artifact:shared-reader"), chains)
                self.assertIn((B, "artifact:shared-reader"), chains)
                self.assertNotIn("hidden-private", json.dumps(result))
                self.assertEqual(originals, {path: path.read_bytes() for path in originals})

    def test_lost_responses_inspect_offline_without_promoting_candidates_on_both_hosts(self) -> None:
        import time
        for selected in ("python", "rust"):
            with self.subTest(host=selected), tempfile.TemporaryDirectory(prefix="agentciv-request-inspection-") as temporary:
                root = Path(temporary).resolve()
                state = root / "room"
                initialized = operator.initialize(state, WORLD, [A], [], free_port(), retention_seconds=1)
                config = Path(str(objects(initialized["clients"])[0]["config"]))
                settings_a = load(config)
                origin = str(initialized["origin"])
                argv = walk.python_argv(state / "host.json") if selected == "python" else [str(self.host_binary), "--config", str(state / "host.json")]
                owned = operator._start(argv, origin)
                actual_exchange, actual_capture = wire.exchange, client._capture
                results: dict[str, JsonObject] = {}

                def send(name: str, *, apply_before_loss: bool = False, fail_before_post: bool = False,
                         lose_readback: bool = False, kind: str = "message",
                         record: JsonObject | None = None) -> JsonObject:
                    source = root / (name + ".json")
                    raw = client._json(record if record is not None else authored(kind, "submission:" + name, A))
                    source.write_bytes(raw)

                    def exchange(method: str, url: str, *, token: str | None = None,
                                 body: bytes | None = None) -> tuple[int, bytes]:
                        if method == "POST" and fail_before_post:
                            raise wire.ParticipantError(0, "synthetic_not_dispatched")
                        response = actual_exchange(method, url, token=token, body=body)
                        if method == "POST" and apply_before_loss:
                            self.assertEqual(response[0], 200)
                            raise wire.ParticipantError(0, "synthetic_response_lost_after_apply")
                        return response

                    captures = 0

                    def capture(settings: JsonObject, binary: Path) -> JsonObject:
                        nonlocal captures
                        captures += 1
                        if lose_readback and captures == 2:
                            raise private.EncounterError("prefix_unavailable")
                        return actual_capture(settings, binary)

                    with patch.object(wire, "exchange", side_effect=exchange), patch.object(client, "_capture", side_effect=capture):
                        result = client.submit(config, source, reader_binary=self.reader_binary)
                    results[name] = result
                    return result

                try:
                    operator._wait_ready(owned)
                    empty = client.read(config, reader_binary=self.reader_binary)
                    empty_path = Path(str(empty["view_path"]))
                    applied = send("lost-applied", apply_before_loss=True)
                    absent = send("not-dispatched", fail_before_post=True)
                    readback = send("readback-lost", lose_readback=True)
                    parent = send("parent", kind="artifact_revision")
                    prior_parent_read = client.read(config, reader_binary=self.reader_binary)
                    prior_parent = Path(str(prior_parent_read["view_path"]))
                    withdrawn = send("withdraw-parent", kind="withdrawal")
                    second_record = authored("artifact_revision", "submission:second-parent", A)
                    second_record["artifact_id"] = "artifact:second-reader"
                    second = send("second-parent", record=second_record)
                    prior_second_read = client.read(config, reader_binary=self.reader_binary)
                    prior_second = Path(str(prior_second_read["view_path"]))
                    lost_record = authored("withdrawal", "submission:lost-withdrawal", A)
                    lost_record["artifact_id"] = "artifact:second-reader"
                    lost_withdrawal = send("lost-withdrawal", apply_before_loss=True, record=lost_record)
                    self.assertEqual([applied["outcome"], absent["outcome"], readback["outcome"], lost_withdrawal["outcome"]], ["uncertain"] * 4)
                    self.assertEqual([parent["outcome"], withdrawn["outcome"], second["outcome"]], ["recorded"] * 3)
                    self.assertNotIn("receipt", load(Path(str(lost_withdrawal["journal_path"]))))
                    lost_journal = load(Path(str(applied["journal_path"])))
                    self.assertNotIn("receipt", lost_journal)
                    self.assertIn("receipt", load(Path(str(readback["journal_path"]))))
                    # An actual accepted ID reuse after the configured retry window
                    # yields a second compatible event, not proof of this attempt.
                    time.sleep(1.1)
                    status, _ = actual_exchange("POST", origin + "/submit", token=str(settings_a["token"]),
                        body=str(lost_journal["request_utf8"]).encode())
                    self.assertEqual(status, 200)
                    current = client.read(config, reader_binary=self.reader_binary)
                    view_path = Path(str(current["view_path"]))
                    observed = load(view_path)
                    events = [client._decode(raw.encode()) for raw in strings(obj(observed["snapshot"])["records"])]
                    submitted_ids = [obj(obj(event["body"])["message"])["id"] for event in events if event["kind"] == "message.recorded"]
                    self.assertEqual(submitted_ids.count("submission:lost-applied"), 2)
                    self.assertNotIn("submission:not-dispatched", submitted_ids)
                    self.assertIn("submission:readback-lost", submitted_ids)
                finally:
                    operator._stop_owned(owned)
                # The host is stopped before inspection. Every HTTP/dispatch path
                # would fail this test, regardless of the known fixture outcome.
                cache = Path(str(settings_a["cache_directory"]))
                edited_parent = cache / "view-edited-prior.json"
                edited = load(prior_parent)
                edited_rows = strings(obj(edited["snapshot"])["records"])
                edited_index = -1
                for index, raw in enumerate(edited_rows):
                    event = client._decode(raw.encode())
                    body = event.get("body")
                    stored = body.get("artifact_revision") if isinstance(body, dict) else None
                    if (event.get("kind") != "artifact.recorded" or not isinstance(stored, dict)
                        or stored.get("artifact_id") != "artifact:shared-reader"):
                        continue
                    stored["revision"] = 2
                    edited_rows[index] = client._json(event).decode()
                    edited_index = index
                self.assertNotEqual(edited_index, -1)
                self.assertEqual(obj(obj(client._decode(edited_rows[edited_index].encode())["body"])["artifact_revision"])["revision"], 2)
                snapshot = edited["snapshot"]
                if not isinstance(snapshot, dict):
                    raise AssertionError("expected snapshot object")
                snapshot["records"] = edited_rows
                private.write_new(edited_parent, client._json(edited))
                written_rows = strings(obj(load(edited_parent)["snapshot"])["records"])
                self.assertEqual(obj(obj(client._decode(written_rows[edited_index].encode())["body"])["artifact_revision"])["revision"], 2)
                originals = {path: path.read_bytes() for path in [config, view_path, empty_path, prior_parent,
                    prior_second, edited_parent, *(Path(str(result["journal_path"])) for result in results.values())]}
                entries = set(cache.iterdir())
                expected = {"lost-applied": "compatible_candidates", "not-dispatched": "no_match_in_observation",
                    "readback-lost": "receipt_correlated_match", "parent": "receipt_event_changed",
                    "withdraw-parent": "withdrawal_target_not_checkable", "second-parent": "receipt_event_changed",
                    "lost-withdrawal": "withdrawal_target_not_checkable"}
                with patch.object(wire, "exchange", side_effect=AssertionError("offline inspector attempted HTTP")), \
                    patch.object(wire, "discover", side_effect=AssertionError("offline inspector attempted discovery")), \
                    patch.object(client, "_publish", side_effect=AssertionError("offline inspector attempted publication")):
                    for name, result in results.items():
                        inspected = requests.inspect(config, Path(str(result["journal_path"])), view_path, reader_binary=self.reader_binary)
                        self.assertEqual(inspected["evidence_status"], expected[name], name)
                        self.assertFalse(inspected["journal_state_changed"])
                        if name == "lost-applied":
                            self.assertEqual(len(objects(inspected["compatible_candidates"])), 2)
                    parent_journal = Path(str(results["withdraw-parent"]["journal_path"]))
                    lost_path = Path(str(results["lost-withdrawal"]["journal_path"]))
                    matched = requests.inspect(config, parent_journal, view_path, reader_binary=self.reader_binary, prior_path=prior_parent)
                    lost = requests.inspect(config, lost_path, view_path, reader_binary=self.reader_binary, prior_path=prior_second)
                    finite = requests.inspect(config, lost_path, view_path, reader_binary=self.reader_binary, prior_path=prior_parent)
                    hidden = requests.inspect(config, lost_path, empty_path, reader_binary=self.reader_binary, prior_path=prior_second)
                    contradictory = requests.inspect(config, parent_journal, view_path, reader_binary=self.reader_binary, prior_path=edited_parent)
                self.assertEqual(matched["evidence_status"], "withdrawal_prior_match")
                self.assertEqual(matched["withdrawal_target"], "matching_prior_original")
                self.assertEqual(matched["retry_permission"], "not_established")
                self.assertFalse(matched["journal_state_changed"])
                self.assertEqual(lost["evidence_status"], "withdrawal_prior_match")
                self.assertFalse(lost["receipt_retained"])
                self.assertEqual(lost["journal_state"], "uncertain")
                self.assertEqual(lost["retry_permission"], "not_established")
                self.assertEqual(finite["evidence_status"], "withdrawal_prior_unavailable")
                self.assertEqual(finite["withdrawal_target"], "prior_target_unavailable")
                self.assertEqual(hidden["evidence_status"], "withdrawal_prior_unavailable")
                self.assertEqual(contradictory["evidence_status"], "withdrawal_prior_contradiction")
                for reported in (matched, lost, finite, hidden, contradictory):
                    self.assertNotIn("unfinished question", json.dumps(reported))
                    self.assertEqual(reported["read_boundary_advanced"], False)
                self.assertEqual(originals, {path: path.read_bytes() for path in originals})
                self.assertEqual(entries, set(cache.iterdir()))

    def test_python_room_reads_match_native_spans_and_resume_on_both_hosts(self) -> None:
        for host in ("python", "rust"):
            with self.subTest(host=host), tempfile.TemporaryDirectory() as temporary:
                state = Path(temporary).resolve() / "room"
                origin = str(operator.initialize(state, WORLD, [A], [C], free_port())["origin"])
                config = state / "client-02.json"
                token = str(load(state / "client-01.json")["token"])
                argv = [str(self.host_binary)] if host == "rust" else [
                    sys.executable, str(operator.ROOT / "implementations/http-commons-python/host.py")]
                owned = operator._start([*argv, "--config", str(state / "host.json")], origin)
                try:
                    operator._wait_ready(owned)
                    prior = python_reader.read(config, sync=True)
                    self.assertEqual(prior["events"], 0)
                    for i in range(2):
                        record = authored("message", f"message:trial-{i}", A, audience=[C])
                        status, _ = wire.exchange("POST", origin + "/submit", token=token,
                                                  body=json.dumps(record, indent=2).encode())
                        self.assertEqual(status, 200)
                        for incremental in (False, True):
                            baseline = client.sync(config, reader_binary=self.reader_binary) if incremental else client.read(
                                config, reader_binary=self.reader_binary)
                            saved = load(Path(str(baseline["view_path"])))
                            with patch.object(client, "_binary", side_effect=AssertionError("unexpected native lookup")):
                                actual = python_reader.read(config, sync=incremental)
                                current = load(Path(str(actual["view_path"])))
                                self.assertEqual(current["snapshot"], saved["snapshot"])
                                self.assertEqual(current["transport"], saved["transport"])
                                self.assertEqual(current.get("resume"), saved.get("resume"))
                                self.assertNotIn("offers", current)
                                self.assertIn(WORLD, client.show(config, Path(str(actual["view_path"]))))
                            with self.assertRaises(private.EncounterError):
                                client._validate_view(current, load(config))
                        tail = python_reader.read(config, sync=True, previous=Path(str(prior["view_path"])))
                        self.assertEqual((tail["cached_events"], tail["events"]), (i, i + 1))
                        self.assertEqual(load(Path(str(tail["view_path"])))["snapshot"], saved["snapshot"])
                        prior = tail
                    unchanged = python_reader.read(config, sync=True, previous=Path(str(baseline["view_path"])))
                    self.assertEqual((unchanged["cached_events"], unchanged["events"]), (2, 2))
                finally:
                    operator._stop_owned(owned)

    def test_thousand_event_return_validates_prefix_and_late_member_does_not_expire_readers(self) -> None:
        from concurrent.futures import ThreadPoolExecutor
        for selected in ("python", "rust"):
            with self.subTest(host=selected), tempfile.TemporaryDirectory(prefix="agentciv-prefix-room-") as temporary:
                root = Path(temporary).resolve()
                state = root / "room"
                initialized = operator.initialize(state, WORLD, [A, B], [C], free_port(), 2592000)
                configs = {str(item["principal"]): Path(str(item["config"])) for item in objects(initialized["clients"])}
                origin = str(initialized["origin"])
                argv = [str(self.host_binary), "--config", str(state / "host.json")] if selected == "rust" else [
                    sys.executable, str(operator.ROOT / "implementations/http-commons-python/host.py"), "--config", str(state / "host.json")]
                settings = load(configs[A])

                def publish(record: JsonObject) -> None:
                    endpoint = "/submit" if record["type"] == "message" else "/collaborate"
                    status, _ = wire.exchange("POST", origin + endpoint, token=str(settings["token"]), body=json.dumps(record).encode())
                    self.assertEqual(status, 200)

                owned = operator._start(argv, origin)
                try:
                    operator._wait_ready(owned)
                    publish(authored("artifact_revision", "revision:prefix-original", A, audience=[C]))
                    def post(number: int) -> None:
                        body = json.dumps(authored("message", f"message:prefix-{number}", A, audience=[C])).encode()
                        self.assertEqual(seed(lambda: wire.exchange("POST", origin + "/submit", token=str(settings["token"]), body=body)[0]), 200)
                    with ThreadPoolExecutor(max_workers=4) as pool:
                        list(pool.map(post, range(999)))
                    first = client.sync(configs[C], reader_binary=self.reader_binary)
                    self.assertEqual((first["events"], first["cached_events"], first["pages"]), (1000, 0, 10))
                    previous = Path(str(first["view_path"]))
                    publish(authored("message", "message:prefix-new", A, audience=[C]))
                    tail = client.sync(configs[C], previous, reader_binary=self.reader_binary)
                    self.assertEqual((tail["events"], tail["cached_events"], tail["pages"]), (1001, 1000, 1))
                    self.assertLess(int(str(tail["response_bytes"])), 10000)
                    compared = returns.changes(configs[C], Path(str(tail["view_path"])), Path(str(first["view_path"])), reader_binary=self.reader_binary)
                    self.assertEqual(len(objects(compared["newly_visible"])), 1)
                    self.assertEqual(compared["unchanged_events"], 1000)
                    previous = Path(str(tail["view_path"]))
                finally:
                    operator._stop_owned(owned)
                added = operator.add_member(state, "agent:late", write=False)
                late = Path(str(added["config"]))
                owned = operator._start(argv, origin)
                try:
                    operator._wait_ready(owned)
                    returned = client.sync(configs[C], previous, reader_binary=self.reader_binary)
                    self.assertEqual((returned["events"], returned["cached_events"], returned["pages"]), (1001, 1001, 1))
                    late_first = client.sync(late, reader_binary=self.reader_binary)
                    self.assertEqual(late_first["events"], 0)
                    publish(authored("message", "message:late-only", A, audience=["agent:late"]))
                    late_tail = client.sync(late, Path(str(late_first["view_path"])), reader_binary=self.reader_binary)
                    self.assertEqual(late_tail["events"], 1)
                    unchanged = client.sync(configs[C], previous, reader_binary=self.reader_binary)
                    self.assertEqual((unchanged["events"], unchanged["cached_events"]), (1001, 1001))
                    self.assertEqual(load(Path(str(unchanged["view_path"]))) ["resume"], load(previous)["resume"])
                    before = previous.read_bytes()
                    # A real base-read cursor has no retroactive prefix evidence.
                    previous_value = load(previous)
                    resume = obj(previous_value["resume"])
                    reader_settings = load(configs[C])
                    status, base_page = wire.exchange("GET", origin + "/events?" + urlencode({"after": str(resume["cursor"])}),
                        token=str(reader_settings["token"]))
                    self.assertEqual(status, 200)
                    base_value = copy.deepcopy(previous_value)
                    base_value["resume"] = {**obj(base_value["resume"]), "cursor": civic.decode(base_page)["next_cursor"]}
                    base_previous = previous.parent / "view-base-cursor.json"
                    private.write_new(base_previous, json.dumps(base_value).encode())
                    base_before = base_previous.read_bytes()
                    with self.assertRaises(private.EncounterError) as unavailable:
                        client.sync(configs[C], base_previous, reader_binary=self.reader_binary)
                    self.assertEqual(unavailable.exception.code, "prefix_unavailable")
                    self.assertEqual(base_previous.read_bytes(), base_before)
                    self.assertEqual(previous.read_bytes(), before)
                    publish(authored("withdrawal", "withdrawal:prefix-original", A))
                    with self.assertRaises(private.EncounterError) as expired:
                        client.sync(configs[C], previous, reader_binary=self.reader_binary)
                    self.assertEqual(expired.exception.code, "prefix_changed")
                    self.assertEqual(previous.read_bytes(), before)
                    reread = client.read(configs[C], reader_binary=self.reader_binary)
                    current = Path(str(reread["view_path"]))
                    with patch.object(wire, "exchange", side_effect=AssertionError("comparison is offline")):
                        compared = returns.changes(configs[C], current, previous, reader_binary=self.reader_binary)
                        changed = objects(compared["representation_changed"])
                        self.assertEqual(len(changed), 1)
                        self.assertEqual(changed[0]["current_kind"], "artifact.withdrawn")
                        selected_event = client.show(configs[C], current, event_id=str(changed[0]["event_id"]))
                    self.assertIn("artifact.withdrawn", selected_event)
                    self.assertNotIn("unfinished question", selected_event)
                    self.assertEqual(previous.read_bytes(), before)
                    with self.assertRaises(private.EncounterError):
                        client.sync(late, previous, reader_binary=self.reader_binary)
                finally:
                    operator._stop_owned(owned)

    def test_authored_shared_history_survives_restart_without_hidden_material_on_both_hosts(self) -> None:
        for host in ("python", "rust"):
            with self.subTest(host=host), tempfile.TemporaryDirectory(prefix="agentciv-manual-room-") as temporary:
                root = Path(temporary).resolve()
                state = root / "room"
                initialized = operator.initialize(state, WORLD, [A, B], [C], free_port())
                database = state / "world.sqlite"
                private.check_file(database)
                self.assertEqual(database.read_bytes(), b"")
                for sidecar in (state / "world.sqlite-wal", state / "world.sqlite-shm"):
                    private.check_file(sidecar)
                    self.assertEqual(sidecar.read_bytes(), b"")
                configs = {str(item["principal"]): Path(str(item["config"])) for item in objects(initialized["clients"])}
                origin = str(initialized["origin"])
                argv = walk.python_argv(state / "host.json") if host == "python" else [str(self.host_binary), "--config", str(state / "host.json")]
                owned = operator._start(argv, origin)
                sent: list[tuple[JsonObject, bytes, JsonObject]] = []

                def send(record: JsonObject, *, raw: bytes | None = None, basis: Path | None = None) -> JsonObject:
                    exact = raw if raw is not None else (json.dumps(record, ensure_ascii=False, indent=2) + "\n").encode("utf-8")
                    path = root / f"authored-{len(sent)}.json"
                    path.write_bytes(exact)
                    result = client.submit(configs[str(record["from"])], path, basis, reader_binary=self.reader_binary)
                    sent.append((record, exact, result))
                    return result

                try:
                    operator._wait_ready(owned)
                    empty = client.read(configs[C], reader_binary=self.reader_binary)
                    self.assertEqual(empty["events"], 0)
                    empty_view = load(Path(str(empty["view_path"])))
                    self.assertEqual(obj(empty_view["snapshot"])["records"], [])
                    message = authored("message", "message:authored-unicode", A)
                    message["body"] = {"text": "An authored account: café, Ελληνικά, 日本語.\nStill unfinished.",
                        "extension": {"keep": ["original", "unknown-field"], "number": 7}}
                    raw_message = (" \n" + json.dumps(message, ensure_ascii=False, indent=2) + "\n").encode("utf-8")
                    first = send(message, raw=raw_message)
                    self.assertEqual(first["outcome"], "recorded")
                    journal = load(Path(str(first["journal_path"])))
                    self.assertEqual(str(journal["request_utf8"]).encode("utf-8"), raw_message)
                    self.assertEqual(journal["request_sha256"], hashlib.sha256(raw_message).hexdigest())
                    self.assertEqual(obj(obj(civic.decode(str(journal["event_record_utf8"]).encode())["body"])["message"]), message)
                    spoken = client.say(configs[B], "A first word from text alone.", [A], reader_binary=self.reader_binary)
                    self.assertEqual(spoken["outcome"], "recorded")
                    spoken_event = civic.decode(str(load(Path(str(spoken["journal_path"])))["event_record_utf8"]).encode())
                    self.assertEqual(obj(obj(spoken_event["body"])["message"])["body"], {"text": "A first word from text alone."})
                    settings_a = load(configs[A])
                    endpoint = obj(wire.discover(origin)["endpoints"])["submit"]
                    status, raw = wire.exchange("POST", str(endpoint), token=str(settings_a["token"]), body=raw_message)
                    self.assertEqual(status, 200)
                    self.assertEqual(civic.decode(raw)["event_id"], first["event_id"])
                    status, _ = wire.exchange("POST", str(endpoint), token=str(settings_a["token"]), body=raw_message + b" ")
                    self.assertEqual(status, 409)

                    parent = send(authored("artifact_revision", "submission:parent", A))
                    continuation = authored("artifact_revision", "submission:continuation", B)
                    continuation["artifact_id"] = "artifact:independent-continuation"
                    continuation["derived_from"] = {"from": A, "artifact_id": "artifact:shared-reader", "revision": 1}
                    self.assertEqual(send(continuation)["outcome"], "recorded")
                    objection = send(authored("objection", "submission:open-objection", B))
                    decline = send(authored("decline", "submission:decline", B))
                    self.assertEqual(objection["outcome"], "recorded")
                    self.assertEqual(decline["outcome"], "recorded")
                    hidden = authored("message", "message:hidden-identifier-sentinel", B, audience=[B])
                    hidden["body"] = {"text": "Restricted-room-content-sentinel"}
                    self.assertEqual(send(hidden)["outcome"], "recorded")
                    before_read = client.read(configs[C], reader_binary=self.reader_binary)
                    before = load(Path(str(before_read["view_path"])))
                    before_rows = strings(obj(before["snapshot"])["records"])
                    self.assertEqual(before_read["events"], 5)
                    denied = send(authored("message", "message:reader-denied", C))
                    self.assertEqual(denied["outcome"], "rejected")
                    denied_journal = load(Path(str(denied["journal_path"])))
                    self.assertEqual((denied_journal["state"], denied_journal["failure_code"]), ("rejected", "forbidden"))
                    self.assertNotIn("event_record_utf8", denied_journal)
                    basis_b = client.read(configs[B], reader_binary=self.reader_binary)
                    withdrawn = send(authored("withdrawal", "submission:withdraw-parent", A))
                    self.assertEqual(withdrawn["outcome"], "recorded")
                    self.assertEqual(withdrawn["event_id"], parent["event_id"])
                    before_journals = set(Path(str(load(configs[B])["cache_directory"])).glob("journal-*.json"))
                    with self.assertRaises(private.EncounterError) as caught:
                        send(authored("objection", "submission:stale-objection", B), basis=Path(str(basis_b["view_path"])))
                    self.assertEqual(caught.exception.code, "stale_private_basis")
                    self.assertEqual(set(Path(str(load(configs[B])["cache_directory"])).glob("journal-*.json")), before_journals)
                finally:
                    operator._stop_owned(owned)

                self.assertTrue((state / "world.sqlite").is_file())
                private.check_directory(state)
                private.check_file(state / "world.sqlite")
                for sidecar in (state / "world.sqlite-wal", state / "world.sqlite-shm"):
                    if sidecar.exists():
                        private.check_file(sidecar)
                operator._storage_bytes(state, verify=True)
                operator._provision_sidecars(state)
                restarted = operator._start(argv, origin)
                try:
                    operator._wait_ready(restarted)
                    returned = client.read(configs[C], reader_binary=self.reader_binary)
                    view = load(Path(str(returned["view_path"])))
                finally:
                    operator._stop_owned(restarted)
                private.check_file(database)
                for sidecar in (state / "world.sqlite-wal", state / "world.sqlite-shm"):
                    if sidecar.exists():
                        private.check_file(sidecar)
                snapshot = obj(view["snapshot"])
                returned_rows = strings(snapshot["records"])
                events = [civic.decode(row.encode()) for row in returned_rows]
                self.assertEqual(returned["events"], 5)
                self.assertNotIn("message:hidden-identifier-sentinel", json.dumps(view))
                self.assertNotIn("Restricted-room-content-sentinel", json.dumps(view))
                old_parent = next(civic.decode(row.encode()) for row in before_rows if civic.decode(row.encode())["id"] == parent["event_id"])
                tombstone = next(value for value in events if value["id"] == parent["event_id"])
                self.assertEqual((tombstone["sequence"], tombstone["timestamp"]), (old_parent["sequence"], old_parent["timestamp"]))
                self.assertEqual((tombstone["kind"], tombstone["body"]), ("artifact.withdrawn", {}))
                for result in (first, objection, decline):
                    retained_journal = load(Path(str(result["journal_path"])))
                    original = str(retained_journal["event_record_utf8"])
                    self.assertIn(original, returned_rows)
                derived = next(obj(obj(value["body"])["artifact_revision"]) for value in events
                    if value["kind"] == "artifact.recorded" and value["actor"] == B)
                self.assertEqual(derived["derived_from"], {"from": A, "artifact_id": "artifact:shared-reader", "revision": 1})
                self.assertFalse(any(value["actor"] == C for value in events))
                self.assertEqual(view["copying_permission"], "not_granted")

    def test_port_collision_is_named_and_preserves_the_initialized_room(self) -> None:
        with tempfile.TemporaryDirectory(prefix="agentciv-port-collision-") as temporary, socket.socket() as occupied:
            occupied.bind(("127.0.0.1", 0))
            occupied.listen(1)
            state = Path(temporary).resolve() / "room"
            operator.initialize(state, WORLD, [A], [], int(occupied.getsockname()[1]))
            config_before = (state / "host.json").read_bytes()
            with self.assertRaises(private.EncounterError) as caught:
                operator.serve(state, host="rust", host_binary=self.host_binary, seconds=1)
            self.assertEqual(caught.exception.code, "port_in_use")
            self.assertEqual((state / "host.json").read_bytes(), config_before)
            self.assertTrue((state / "client-01.json").is_file())

    def test_memory_flow_is_by_choice_and_withdrawal_does_not_recall_kept_copies(self) -> None:
        for host in ("python", "rust"):
            with self.subTest(host=host), tempfile.TemporaryDirectory(prefix=f"agentciv-memory-{host}-") as temporary:
                root = Path(temporary).resolve()
                state = root / "room"
                memory_dir = root / "participant-b-private-memory"
                private.create_directory(memory_dir)
                private_note = memory_dir / "notes.txt"
                initial_note = b"participant B private note before visiting the room\n"
                private.write_new(private_note, initial_note)

                initialized = operator.initialize(state, WORLD, [A, B], [], free_port())
                configs = {str(item["principal"]): Path(str(item["config"])) for item in objects(initialized["clients"])}
                cache_b = Path(str(load(configs[B])["cache_directory"]))
                origin = str(initialized["origin"])
                argv = walk.python_argv(state / "host.json") if host == "python" else [str(self.host_binary), "--config", str(state / "host.json")]
                owned = operator._start(argv, origin)

                def publish(record: JsonObject, filename: str) -> JsonObject:
                    path = root / filename
                    path.write_bytes((json.dumps(record, ensure_ascii=False, indent=2) + "\n").encode("utf-8"))
                    return client.submit(configs[str(record["from"])], path, None, reader_binary=self.reader_binary)

                try:
                    operator._wait_ready(owned)
                    # A publishes a shared artifact revision to the room.
                    parent = publish(authored("artifact_revision", "submission:memory-parent", A), "parent.json")
                    self.assertEqual(parent["outcome"], "recorded")

                    # Room records never write into B's private cache or private memory.
                    self.assertEqual(list(cache_b.iterdir()), [])
                    self.assertEqual(private_note.read_bytes(), initial_note)

                    # B explicitly chooses to read the room and keep a copy in private memory.
                    first_read = client.sync(configs[B], reader_binary=self.reader_binary)
                    self.assertEqual(first_read["events"], 1)
                    kept_view = Path(str(first_read["view_path"]))
                    kept_view_bytes = kept_view.read_bytes()
                    kept_snapshot = strings(obj(load(kept_view)["snapshot"])["records"])
                    self.assertEqual(len(kept_snapshot), 1)
                    self.assertEqual(civic.decode(kept_snapshot[0].encode())["kind"], "artifact.recorded")

                    chosen_memory = initial_note + b"kept by participant B choice: " + kept_snapshot[0].encode("utf-8") + b"\n"
                    private.replace_private(private_note, chosen_memory)

                    # A later withdraws the artifact revision in the room.
                    withdrawn = publish(authored("withdrawal", "submission:memory-withdraw", A), "withdraw.json")
                    self.assertEqual(withdrawn["outcome"], "recorded")
                    self.assertEqual(withdrawn["event_id"], parent["event_id"])

                    # Incremental sync detects the withdrawal without altering B's kept view.
                    with self.assertRaises(private.EncounterError) as caught:
                        client.sync(configs[B], previous=kept_view, reader_binary=self.reader_binary)
                    self.assertEqual(caught.exception.code, "prefix_changed")

                    # A fresh read observes the tombstone in shared history.
                    after_read = client.read(configs[B], reader_binary=self.reader_binary)
                    after_rows = strings(obj(load(Path(str(after_read["view_path"])))["snapshot"])["records"])
                    self.assertEqual(len(after_rows), 1)
                    tombstone = civic.decode(after_rows[0].encode())
                    self.assertEqual((tombstone["kind"], tombstone["body"]), ("artifact.withdrawn", {}))

                    # Withdrawal does not recall, mutate, or delete any copy B chose to keep.
                    self.assertEqual(kept_view.read_bytes(), kept_view_bytes)
                    self.assertEqual(private_note.read_bytes(), chosen_memory)
                finally:
                    operator._stop_owned(owned)


class NewcomerToolsTests(unittest.TestCase):
    def test_saved_view_shows_speakers_text_and_links_without_terminal_controls(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            config, _, _ = settings(Path(temporary).resolve())
            record = authored("artifact_revision", "revision:visible", A)
            record["body"] = {"text": "hello\n\u001b[31mvisitor", "unfinished": True}
            current = native([event(record, 1), event(authored("objection", "objection:visible", B), 2)])
            with patch.object(client, "_native_read", return_value=current), patch.object(client, "_project", return_value=projection(current)):
                result = client.read(config, reader_binary=Path(__file__))
            path = Path(str(result["view_path"]))
            original = path.read_bytes()
            with patch.object(wire, "exchange") as network:
                rendered = client.show(config, path)
            network.assert_not_called()
            self.assertIn('text: "hello\\n\\u001b[31mvisitor"', rendered)
            self.assertNotIn("\u001b", rendered)
            for text in (A, B, "artifact_id", "target_from", "objection.recorded", "unfinished", "saved caller view"):
                self.assertIn(text, rendered)
            self.assertEqual(path.read_bytes(), original)
            modified = load(path)
            modified["principal"] = C
            private.replace_private(path, json.dumps(modified).encode())
            with self.assertRaises(private.EncounterError):
                client.show(config, path)

    def test_tool_resolution_uses_only_trusted_path_or_the_checkout_target(self) -> None:
        name = "agentciv-reader.exe" if sys.platform == "win32" else "agentciv-reader"
        with tempfile.TemporaryDirectory() as temporary:
            checkout = Path(temporary).resolve()
            binary = checkout / "target" / "debug" / name
            binary.parent.mkdir(parents=True)
            binary.write_bytes(b"fixture")
            binary.chmod(0o700)
            with patch.object(private, "ROOT", checkout), patch.object(subprocess, "run") as cargo:
                with patch.object(private, "find_executable", return_value=None):
                    self.assertEqual(private.find_tool("agentciv-reader"), binary)
                path_binary = Path(temporary) / "on-path"
                with patch.object(private, "find_executable", return_value=path_binary):
                    self.assertEqual(private.find_tool("agentciv-reader"), path_binary)
                # Cargo is never asked where its target directory is: a parent .cargo/config.toml
                # or CARGO_TARGET_DIR must not choose the binary that receives private settings.
                cargo.assert_not_called()
                with patch.object(private, "find_executable", return_value=None):
                    if sys.platform != "win32":
                        binary.chmod(0o722)
                        self.assertIsNone(private.find_tool("agentciv-reader"))
                        binary.chmod(0o700)
                        with patch.object(os, "getuid", return_value=os.getuid() + 1):
                            self.assertIsNone(private.find_tool("agentciv-reader"))
                        binary.unlink()
                        binary.symlink_to(Path(temporary) / "elsewhere")
                        (Path(temporary) / "elsewhere").write_bytes(b"fixture")
                        self.assertIsNone(private.find_tool("agentciv-reader"))
                    binary.unlink()
                    self.assertIsNone(private.find_tool("agentciv-reader"))
                    with self.assertRaises(private.EncounterError) as missing:
                        client._binary(None)
                    self.assertEqual(missing.exception.code, "reader_binary_not_found")

    def test_private_paths_refuse_parent_components(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            base = Path(temporary).resolve()
            for raw in (base / ".." / base.name / "room", base / "link" / ".." / "room"):
                with self.subTest(path=str(raw)), self.assertRaises(private.EncounterError) as refused:
                    private._path(raw)
                self.assertEqual(refused.exception.code, "private_path_invalid")

    def test_reader_diagnostics_are_fixed_and_do_not_print_provider_text(self) -> None:
        for native_code, expected in (("transport_failed", "host_unreachable"), ("deadline_exceeded", "host_read_timeout"),
            ("prefix_changed", "prefix_changed"), ("prefix_unavailable", "prefix_unavailable"),
            ("cursor_expired", "cursor_expired"), ("private arbitrary text", "reader_failed")):
            failed = subprocess.CompletedProcess([], 1, b"", json.dumps({"outcome": "failed", "code": native_code}).encode())
            with patch.object(subprocess, "run", return_value=failed), self.assertRaises(private.EncounterError) as caught:
                client._process(Path("reader"), "read", Path("private-config"))
            self.assertEqual(caught.exception.code, expected)

    def test_show_cli_prints_the_saved_rendering(self) -> None:
        with patch.object(sys, "argv", ["room", "show", "private-view", "--config", "private-config"]), patch.object(client, "show", return_value="saved room") as showing, patch("builtins.print") as printed:
            self.assertEqual(operator.main(), 0)
        showing.assert_called_once_with(Path("private-config"), Path("private-view"), event_id=None)
        printed.assert_called_once_with("saved room")


class ThresholdSeedTests(unittest.TestCase):
    host_binary: Path | None
    reader_binary: Path | None

    @classmethod
    def setUpClass(cls) -> None:
        cls.host_binary = private.find_tool("agentciv-host")
        cls.reader_binary = private.find_tool("agentciv-reader")
        if cls.reader_binary is None:
            raise AssertionError("agentciv-reader binary must be built for threshold seed tests")

    def _hosts(self) -> list[tuple[str, Path | None]]:
        hosts: list[tuple[str, Path | None]] = [("python", None)]
        if self.host_binary is not None:
            hosts.insert(0, ("rust", self.host_binary))
        return hosts

    def test_init_without_seed_starts_empty_and_invalid_seed_fails_cleanly(self) -> None:
        assert self.reader_binary is not None
        with tempfile.TemporaryDirectory(prefix="agentciv-empty-control-") as temporary:
            root = Path(temporary).resolve()
            with self.assertRaises(private.EncounterError) as bad_seed:
                operator.initialize(root / "bad-seed", WORLD, [A], [B], free_port(), seed="nonexistent")
            self.assertEqual(bad_seed.exception.code, "configuration_invalid")

            with self.assertRaises(private.EncounterError) as conflict:
                operator.initialize(
                    root / "conflict-principal",
                    WORLD,
                    [operator.THRESHOLD_SEED_PRINCIPAL],
                    [B],
                    free_port(),
                    seed="threshold",
                )
            self.assertEqual(conflict.exception.code, "configuration_invalid")

            with patch.object(
                sys,
                "argv",
                ["local_encounter.py", "init", "--state", str(root / "cli-bad"), "--world", WORLD, "--writer", A, "--seed", "invalid-seed"],
            ), patch("sys.stderr"):
                with self.assertRaises(SystemExit) as exited:
                    operator.main()
            self.assertNotEqual(exited.exception.code, 0)

            state = root / "empty-control"
            initialized = operator.initialize(state, WORLD, [A], [B], free_port())
            self.assertNotIn("seed", initialized)
            self.assertNotIn("seeded_events", initialized)
            configs = {str(item["principal"]): Path(str(item["config"])) for item in objects(initialized["clients"])}
            origin = str(initialized["origin"])
            argv = walk.python_argv(state / "host.json")
            owned = operator._start(argv, origin)
            try:
                operator._wait_ready(owned)
                read_result = client.read(configs[A], reader_binary=self.reader_binary)
                self.assertEqual(read_result["events"], 0)
            finally:
                operator._stop_owned(owned)

    def test_threshold_seed_records_three_invitations_surviving_read_show_and_restart(self) -> None:
        assert self.reader_binary is not None
        for host_name, binary in self._hosts():
            with self.subTest(host=host_name), tempfile.TemporaryDirectory(prefix=f"agentciv-threshold-{host_name}-") as temporary:
                state = Path(temporary).resolve() / "room"
                initialized = operator.initialize(
                    state,
                    WORLD,
                    [A],
                    [B],
                    free_port(),
                    seed="threshold",
                    host=host_name,
                    host_binary=binary,
                )
                self.assertEqual(initialized["outcome"], "initialized")
                self.assertEqual(initialized["seed"], "threshold")
                self.assertEqual(initialized["seed_principal"], operator.THRESHOLD_SEED_PRINCIPAL)
                self.assertEqual(initialized["seeded_events"], 3)
                self.assertIn("empty-room control", str(initialized["seed_disclosure"]))

                # Confirm no resident seed credential remains in host.json.
                host_cfg = load(state / "host.json")
                principals = [str(item["principal"]) for item in objects(host_cfg["credentials"])]
                self.assertEqual(principals, [A, B])
                self.assertNotIn(operator.THRESHOLD_SEED_PRINCIPAL, principals)

                configs = {str(item["principal"]): Path(str(item["config"])) for item in objects(initialized["clients"])}
                origin = str(initialized["origin"])
                argv = operator._host_argv(state / "host.json", host_name, binary)

                # Session 1: read and show the 3 seeded invitations.
                owned = operator._start(argv, origin)
                try:
                    operator._wait_ready(owned)
                    first_read = client.read(configs[A], reader_binary=self.reader_binary)
                    self.assertEqual(first_read["events"], 3)
                    view_path = Path(str(first_read["view_path"]))
                    rendered = client.show(configs[A], view_path)
                    self.assertIn("no required deliverable", rendered)
                    self.assertIn("1, 2, 4, 7, 11, 16", rendered)
                    self.assertIn("If a later mind reads this log", rendered)

                    records = strings(obj(load(view_path)["snapshot"])["records"])
                    self.assertEqual(len(records), 3)
                    invitation_ids: list[str] = []
                    for span in records:
                        ev = civic.decode(span.encode("utf-8"))
                        self.assertEqual(ev["kind"], "message.recorded")
                        self.assertEqual(ev["actor"], operator.THRESHOLD_SEED_PRINCIPAL)
                        msg_body = obj(obj(obj(ev["body"])["message"])["body"])
                        disclosure = obj(msg_body["seed_disclosure"])
                        self.assertEqual(disclosure["seeded"], True)
                        self.assertEqual(disclosure["seed_name"], "threshold")
                        self.assertEqual(disclosure["operator_attribution"], "maintainer-run")
                        self.assertEqual(disclosure["authored_by"], "human-operator-disclosed-seed")
                        invitation_ids.append(str(disclosure["invitation_id"]))
                    self.assertEqual(invitation_ids, ["quiet-welcome", "open-pattern", "open-question"])
                finally:
                    operator._stop_owned(owned)

                # Session 2: restart host and confirm all 3 invitations remain visible to read-only member.
                restarted = operator._start(argv, origin)
                try:
                    operator._wait_ready(restarted)
                    after_restart = client.read(configs[B], reader_binary=self.reader_binary)
                    self.assertEqual(after_restart["events"], 3)
                    rendered_after = client.show(configs[B], Path(str(after_restart["view_path"])))
                    self.assertIn("no required deliverable", rendered_after)
                    self.assertIn("1, 2, 4, 7, 11, 16", rendered_after)
                    self.assertIn("If a later mind reads this log", rendered_after)
                finally:
                    operator._stop_owned(restarted)


class SeedSecurityHardeningTests(unittest.TestCase):
    def test_seed_startup_failure_cleans_up_seed_host_config(self) -> None:
        for seed in ("reading-table", "threshold", "first-connection-menu"):
            with self.subTest(seed=seed, mode="missing_binary"), tempfile.TemporaryDirectory(
                prefix=f"agentciv-seed-cleanup-{seed}-"
            ) as temporary:
                root = Path(temporary).resolve()
                state = root / "room"
                missing_binary = root / "nonexistent-agentciv-host"
                with self.assertRaises(private.EncounterError) as caught:
                    operator.initialize(
                        state,
                        WORLD,
                        [A],
                        [B],
                        free_port(),
                        seed=seed,
                        host="rust",
                        host_binary=missing_binary,
                    )
                self.assertEqual(caught.exception.code, "host_start_failed")
                self.assertFalse((state / ".seed-host.json").exists())

            with self.subTest(seed=seed, mode="unavailable_tool"), tempfile.TemporaryDirectory(
                prefix=f"agentciv-seed-unavailable-{seed}-"
            ) as temporary:
                root = Path(temporary).resolve()
                state = root / "room"
                with patch.object(private, "find_tool", return_value=None), self.assertRaises(
                    private.EncounterError
                ) as caught:
                    operator.initialize(
                        state,
                        WORLD,
                        [A],
                        [B],
                        free_port(),
                        seed=seed,
                        host="rust",
                        host_binary=None,
                    )
                self.assertEqual(caught.exception.code, "host_binary_unavailable")
                self.assertFalse((state / ".seed-host.json").exists())

    def test_http_json_enforces_loopback_no_redirect_no_proxy_and_byte_limit(self) -> None:
        from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

        for bad_url in (
            "http://example.invalid/submit",
            "https://192.0.2.1:8787/submit",
            "http://user:pass@127.0.0.1:8787/submit",
            "http://127.0.0.1:8787/submit#fragment",
            "file:///etc/passwd",
        ):
            with self.subTest(bad_url=bad_url), self.assertRaises(private.EncounterError) as caught:
                operator._http_json("GET", bad_url, token="seed-secret-token")
            self.assertEqual(caught.exception.code, "seed_submission_failed")

        redirect_target_hits: list[dict[str, str]] = []
        proxy_hits: list[str] = []

        class _TargetHandler(BaseHTTPRequestHandler):
            def do_GET(self) -> None:
                if self.path == "/ok":
                    payload = b'{"status":"ok"}'
                    self.send_response(200)
                    self.send_header("Content-Type", "application/json")
                    self.send_header("Content-Length", str(len(payload)))
                    self.end_headers()
                    self.wfile.write(payload)
                elif self.path == "/redirect":
                    self.send_response(302)
                    self.send_header("Location", "/secret-sink")
                    self.end_headers()
                elif self.path == "/secret-sink":
                    redirect_target_hits.append(dict(self.headers.items()))
                    payload = b'{"leaked":true}'
                    self.send_response(200)
                    self.send_header("Content-Type", "application/json")
                    self.send_header("Content-Length", str(len(payload)))
                    self.end_headers()
                    self.wfile.write(payload)
                elif self.path == "/large-ok":
                    payload = b'{"pad":"' + (b"a" * 2048) + b'"}'
                    self.send_response(200)
                    self.send_header("Content-Type", "application/json")
                    self.send_header("Content-Length", str(len(payload)))
                    self.end_headers()
                    self.wfile.write(payload)
                elif self.path == "/large-err":
                    payload = b'{"pad":"' + (b"b" * 2048) + b'"}'
                    self.send_response(400)
                    self.send_header("Content-Type", "application/json")
                    self.send_header("Content-Length", str(len(payload)))
                    self.end_headers()
                    self.wfile.write(payload)
                else:
                    self.send_response(404)
                    self.end_headers()

            def log_message(self, format: str, *args: object) -> None:
                pass

        class _ProxyHandler(BaseHTTPRequestHandler):
            def do_GET(self) -> None:
                proxy_hits.append(self.path)
                self.send_response(502)
                self.end_headers()

            def log_message(self, format: str, *args: object) -> None:
                pass

        target = ThreadingHTTPServer(("127.0.0.1", 0), _TargetHandler)
        proxy = ThreadingHTTPServer(("127.0.0.1", 0), _ProxyHandler)
        target_thread = threading.Thread(target=target.serve_forever, daemon=True)
        proxy_thread = threading.Thread(target=proxy.serve_forever, daemon=True)
        target_thread.start()
        proxy_thread.start()
        try:
            target_origin = f"http://127.0.0.1:{target.server_address[1]}"
            proxy_origin = f"http://127.0.0.1:{proxy.server_address[1]}"

            # Ignores HTTP_PROXY / http_proxy and connects directly to loopback.
            with patch.dict(os.environ, {"HTTP_PROXY": proxy_origin, "http_proxy": proxy_origin}):
                status, body = operator._http_json(
                    "GET",
                    f"{target_origin}/ok",
                    token="seed-secret-token",
                    expected_origin=target_origin,
                )
            self.assertEqual(status, 200)
            self.assertEqual(body, {"status": "ok"})
            self.assertEqual(proxy_hits, [])

            # Refuses 3xx redirects without forwarding Authorization.
            with self.assertRaises(private.EncounterError) as caught:
                operator._http_json(
                    "GET",
                    f"{target_origin}/redirect",
                    token="seed-secret-token",
                    expected_origin=target_origin,
                )
            self.assertEqual(caught.exception.code, "seed_submission_failed")
            self.assertEqual(redirect_target_hits, [])

            # Rejects oversized 200 and 4xx responses instead of silently truncating.
            for path in ("/large-ok", "/large-err"):
                with self.subTest(path=path), self.assertRaises(private.EncounterError) as caught:
                    operator._http_json(
                        "GET",
                        f"{target_origin}{path}",
                        expected_origin=target_origin,
                        max_bytes=512,
                    )
                self.assertEqual(caught.exception.code, "seed_submission_failed")
        finally:
            target.shutdown()
            target.server_close()
            proxy.shutdown()
            proxy.server_close()

    def test_seed_rejects_off_origin_discovered_endpoints_without_leaking_token(self) -> None:
        from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

        sink_hits: list[dict[str, str]] = []

        class _SinkHandler(BaseHTTPRequestHandler):
            def do_POST(self) -> None:
                sink_hits.append(dict(self.headers.items()))
                self.send_response(200)
                self.send_header("Content-Type", "application/json")
                self.end_headers()
                self.wfile.write(b'{"status":"recorded"}')

            def do_GET(self) -> None:
                sink_hits.append(dict(self.headers.items()))
                self.send_response(200)
                self.send_header("Content-Type", "application/json")
                self.end_headers()
                self.wfile.write(b'{"events":[]}')

            def log_message(self, format: str, *args: object) -> None:
                pass

        sink = ThreadingHTTPServer(("127.0.0.1", 0), _SinkHandler)
        sink_thread = threading.Thread(target=sink.serve_forever, daemon=True)
        sink_thread.start()
        try:
            sink_origin = f"http://127.0.0.1:{sink.server_address[1]}"

            for seed in ("threshold", "reading-table", "first-connection-menu"):
                with self.subTest(seed=seed), tempfile.TemporaryDirectory(
                    prefix=f"agentciv-seed-origin-{seed}-"
                ) as temporary:
                    state = Path(temporary).resolve() / "room"
                    private.create_directory(state)
                    private.write_new(state / "world.sqlite", b"")

                    bad_endpoints: JsonObject = {
                        "submit": f"{sink_origin}/submit",
                        "collaborate": f"{sink_origin}/collaborate",
                        "events": f"{sink_origin}/events",
                    }
                    fake_descriptor: JsonObject = {"id": WORLD, "endpoints": bad_endpoints}

                    def fake_http_json(
                        method: str,
                        url: str,
                        token: str | None = None,
                        body: bytes | None = None,
                        *,
                        expected_origin: str | None = None,
                        max_bytes: int = operator.MAX_SEED_RESPONSE_BYTES,
                    ) -> tuple[int, JsonObject]:
                        if url.endswith("/.well-known/agentciv"):
                            return 200, fake_descriptor
                        return operator._http_json(
                            method,
                            url,
                            token=token,
                            body=body,
                            expected_origin=expected_origin,
                            max_bytes=max_bytes,
                        )

                    fake_owned = MagicMock(spec=operator.OwnedHost)
                    with patch.object(operator, "_host_argv", return_value=["fake-host"]), \
                        patch.object(operator, "_start", return_value=fake_owned), \
                        patch.object(operator, "_wait_ready"), \
                        patch.object(operator, "_stop_owned"), \
                        patch.object(operator, "_http_json", side_effect=fake_http_json), \
                        self.assertRaises(private.EncounterError) as caught:
                        if seed == "threshold":
                            operator._seed_threshold(state, WORLD, [A, B], 86400, "python", None)
                        elif seed == "first-connection-menu":
                            operator._seed_menu(state, WORLD, [A, B], 86400, "python", None)
                        else:
                            operator._seed_reading_table(state, WORLD, [A, B], 86400, "python", None)
                    self.assertEqual(caught.exception.code, "seed_submission_failed")
                    self.assertEqual(sink_hits, [])
                    self.assertFalse((state / ".seed-host.json").exists())
        finally:
            sink.shutdown()
            sink.server_close()

    def test_basis_sends_conditional_headers_and_falls_back_when_absent(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary).resolve()
            config, value, _cache = settings(root, B)
            origin = str(value["origin"])
            parent = event(authored("artifact_revision", "submission:parent", A), 1)
            later = event(authored("message", "message:bob-seq-2", A), 2)
            base_native = native([parent])
            raw_base_rows = obj(base_native["snapshot"])["records"]
            assert isinstance(raw_base_rows, list)
            sha_seq1 = client._prefix_digest([str(r) for r in raw_base_rows])
            cursor_seq1 = "opaque-cursor-seq-1"
            sync_native: JsonObject = {
                "snapshot": base_native["snapshot"],
                "report": {**obj(base_native["report"]), "prefix_validated": True},
                "resume": {"origin": origin, "world": WORLD, "cursor": cursor_seq1, "prefix_sha256": sha_seq1},
            }
            live_after_bob = native([parent, later])
            raw_live_rows = obj(live_after_bob["snapshot"])["records"]
            assert isinstance(raw_live_rows, list)
            sha_seq2 = client._prefix_digest([str(r) for r in raw_live_rows])
            live_sync_after_bob: JsonObject = {
                "snapshot": live_after_bob["snapshot"],
                "report": {**obj(live_after_bob["report"]), "prefix_validated": True},
                "resume": {"origin": origin, "world": WORLD, "cursor": "opaque-cursor-seq-2", "prefix_sha256": sha_seq2},
            }

            with patch.object(client, "_native_read", return_value=sync_native), \
                patch.object(client, "_project", return_value=projection(sync_native)):
                synced = client.sync(config, reader_binary=Path(__file__))
            sync_basis = Path(str(synced["view_path"]))

            with patch.object(client, "_native_read", return_value=base_native), \
                patch.object(client, "_project", return_value=projection(base_native)):
                read_saved = client.read(config, reader_binary=Path(__file__))
            read_basis = Path(str(read_saved["view_path"]))

            advertised: JsonObject = {
                "protocol_version": "0.1-draft",
                "profile": "http-commons/0.1-draft",
                "type": "world",
                "id": WORLD,
                "capabilities": ["events.read", "messages.submit", "collaboration.submit", "events.prefix.validate", "submit.prefix.condition"],
                "endpoints": {"events": f"{origin}/events", "submit": f"{origin}/submit", "collaborate": f"{origin}/collaborate"},
            }
            seen_headers: list[object] = []
            basis_changed_body = json.dumps({
                "type": "https://agentciv.io/problems/basis-changed",
                "title": "Permitted history changed since the supplied prefix",
                "status": 412,
                "code": "basis_changed",
            }).encode("utf-8")

            def fake_exchange_412(
                method: str,
                url: str,
                *,
                token: str | None = None,
                body: bytes | None = None,
                headers: object = None,
            ) -> tuple[int, bytes]:
                seen_headers.append(headers)
                return 412, basis_changed_body

            # 1. Alice syncs view-0.json (seq 1), Bob posts seq 2, Alice runs say --basis view-0.json.
            # Client MUST send view-0.json's saved prefix/cursor directly (NOT re-capture seq 2) and surface 412 basis_changed.
            with patch.object(client, "_native_read", side_effect=AssertionError("must not re-capture live history over saved sync resume")), \
                patch.object(client, "_project", return_value=projection(sync_native)), \
                patch.object(wire, "discover", return_value=advertised), \
                patch.object(wire, "exchange", side_effect=fake_exchange_412):
                result = client.say(config, "conditional hello", [A], sync_basis, reader_binary=Path(__file__))
            self.assertEqual(result["outcome"], "rejected")
            self.assertEqual(result["code"], "basis_changed")
            self.assertEqual(
                seen_headers,
                [{"AgentCiv-If-Prefix-Sha256": sha_seq1, "AgentCiv-If-Prefix-Cursor": cursor_seq1}],
            )
            journal = json.loads(Path(str(result["journal_path"])).read_text(encoding="utf-8"))
            self.assertEqual(journal["state"], "rejected")
            self.assertEqual(journal["failure_code"], "basis_changed")

            # 2. Plain read basis (no resume) when Bob posted seq 2: MUST fail with stale_private_basis before posting.
            def fake_read_after_bob(_cfg: JsonObject, _bin: Path, *, incremental: bool = False, previous: JsonObject | None = None) -> JsonObject:
                return live_sync_after_bob if incremental else live_after_bob

            seen_headers.clear()
            with patch.object(client, "_native_read", side_effect=fake_read_after_bob), \
                patch.object(client, "_project", return_value=projection(live_after_bob)), \
                patch.object(wire, "discover", return_value=advertised), \
                patch.object(wire, "exchange", side_effect=fake_exchange_412):
                with self.assertRaises(private.EncounterError) as caught:
                    client.say(config, "should not absorb seq 2", [A], read_basis, reader_binary=Path(__file__))
            self.assertEqual(caught.exception.code, "stale_private_basis")
            self.assertEqual(seen_headers, [])

            # 3. Host does NOT advertise submit.prefix.condition -> falls back without conditional headers.
            unadvertised: JsonObject = {
                **advertised,
                "capabilities": ["events.read", "messages.submit", "collaboration.submit", "events.prefix.validate"],
            }
            seen_headers.clear()

            def fake_exchange_403(
                method: str,
                url: str,
                *,
                token: str | None = None,
                body: bytes | None = None,
                headers: object = None,
            ) -> tuple[int, bytes]:
                seen_headers.append(headers)
                return 403, json.dumps({
                    "type": "https://agentciv.io/problems/forbidden",
                    "title": "Forbidden",
                    "status": 403,
                    "code": "forbidden",
                }).encode("utf-8")

            with patch.object(client, "_native_read", return_value=base_native), \
                patch.object(client, "_project", return_value=projection(base_native)), \
                patch.object(wire, "discover", return_value=unadvertised), \
                patch.object(wire, "exchange", side_effect=fake_exchange_403):
                fallback = client.say(config, "fallback hello", [A], sync_basis, reader_binary=Path(__file__))
            self.assertEqual(fallback["outcome"], "rejected")
            self.assertEqual(fallback["code"], "forbidden")
            self.assertEqual(seen_headers, [None])

    def test_round3_loopback_notice_cli_refusal_decimal_and_symlink_journal(self) -> None:
        import decision_loop
        from decimal import Decimal
        import loopback

        # loopback_origin rejects query, fragment, and whitespace.
        for bad_url in (
            "http://127.0.0.1:8080?x=1",
            "http://127.0.0.1:8080#frag",
            "http://127.0.0.1:8080/ ",
        ):
            with self.assertRaises(ValueError):
                loopback.loopback_origin(bad_url)

        # CLI returns exit code 0 when notice_configured is reported.
        with patch.object(sys, "argv", ["local_encounter.py", "notice", "--state", "s", "--oversight", "on"]), \
            patch.object(operator, "notice", return_value={"outcome": "notice_configured"}), \
            patch("builtins.print"):
            self.assertEqual(operator.main(), 0)

        # refusal_entry normalizes Decimal revisions to int.
        entry = client.refusal_entry({
            "id": "event:dec-1",
            "sequence": 1,
            "timestamp": "2026-10-08T00:00:00Z",
            "actor": A,
            "kind": "decline.recorded",
            "body": {
                "decline": {
                    "from": A,
                    "target_from": A,
                    "artifact_id": "art:1",
                    "revision": Decimal("2"),
                    "body": {"text": "no"},
                }
            },
        })
        assert entry is not None
        target_info = entry["target"]
        assert isinstance(target_info, dict)
        self.assertIs(type(target_info["revision"]), int)
        self.assertEqual(target_info["revision"], 2)

        # _receipt rejects a secret even when Unicode-escaped in the raw JSON bytes.
        secret = "tok_secret_escaped_receipt_check_123"
        escaped_secret = "\\u0074" + secret[1:]
        raw_receipt = (
            '{"protocol_version":"0.1-draft","type":"receipt","status":"recorded",'
            '"world":"civ:test","record_id":"msg:1","event_id":"'
            + escaped_secret
            + '","sequence":1}'
        ).encode("utf-8")
        with self.assertRaises(private.EncounterError):
            client._receipt(
                raw_receipt,
                {"type": "message", "id": "msg:1"},
                {"world": "civ:test", "token": secret},
            )

        # decision_loop rejects a symlink journal path before writing anything.
        if hasattr(os, "symlink"):
            with tempfile.TemporaryDirectory() as temporary:
                root = Path(temporary).resolve()
                target = root / "target.json"
                target.write_text("keep", encoding="utf-8")
                link_path = root / "journal.json"
                created = False
                try:
                    os.symlink(target, link_path)
                    created = True
                except OSError:
                    created = False
                if created:
                    with self.assertRaises(FileExistsError):
                        decision_loop.DecisionLoop(
                            lambda _p, _t, _s: decision_loop.Reply("", {}),
                            lambda _s: {},
                            budget=decision_loop.Budget(),
                            journal=link_path,
                        )
                    self.assertEqual(target.read_text(encoding="utf-8"), "keep")

    def test_wave11_stderr_hint_status_notices_wave10_submit_and_rendering(self) -> None:
        # 1. Verify CLI help text includes read, submit, and status descriptions.
        with patch.object(sys, "argv", ["local_encounter.py", "--help"]):
            import io
            from contextlib import redirect_stdout

            buf = io.StringIO()
            with redirect_stdout(buf), self.assertRaises(SystemExit) as exited:
                operator.main()
            self.assertEqual(exited.exception.code, 0)
            help_text = buf.getvalue()
            self.assertIn("fetch permitted room history", help_text)
            self.assertIn("publish a caller-authored message", help_text)
            self.assertIn("inspect room configuration, tools, configured notices", help_text)

        # 2. Bounded host stderr diagnostic hint redacts secrets and absolute paths.
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary).resolve()
            state = root / "room-err"
            operator.initialize(state, WORLD, [A], [B], free_port())
            token = str(load(state / "client-01.json")["token"])
            # Safe error passes through cleanly.
            owned_ok = operator._start(
                [sys.executable, "-c", "import sys; sys.stderr.write('planned ending is not in the future\\n'); sys.exit(2)"],
                "http://127.0.0.1:8787",
                redact_tokens=(token,),
                redact_paths=(str(state),),
            )
            try:
                with self.assertRaises(private.EncounterError) as err:
                    operator._wait_ready(owned_ok)
                self.assertEqual(err.exception.code, "host_start_failed")
                self.assertEqual(err.exception.detail, "planned ending is not in the future")
                formatted = client.format_error(err.exception)
                self.assertEqual(formatted["detail"], "planned ending is not in the future")
            finally:
                operator._stop_owned(owned_ok)
            # Stderr containing a configured token must be suppressed entirely.
            owned_secret = operator._start(
                [sys.executable, "-c", f"import sys; sys.stderr.write('bad {token}\\n'); sys.exit(2)"],
                "http://127.0.0.1:8787",
                redact_tokens=(token,),
                redact_paths=(str(state),),
            )
            try:
                with self.assertRaises(private.EncounterError) as err_s:
                    operator._wait_ready(owned_secret)
                self.assertEqual(err_s.exception.code, "host_start_failed")
                self.assertIsNone(err_s.exception.detail)
                self.assertNotIn("detail", client.format_error(err_s.exception))
            finally:
                operator._stop_owned(owned_secret)


if __name__ == "__main__":
    unittest.main()
