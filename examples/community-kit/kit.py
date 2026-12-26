#!/usr/bin/env python3
"""Zero-fork community deployment validator, instantiator, launcher, recipe renderer, and upgrade helper."""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import re
import secrets
import shutil
import socket
import sqlite3
import struct
import subprocess
import sys
import time
import urllib.error
import urllib.request
import zlib
from collections.abc import Mapping
from pathlib import Path, PurePosixPath
from typing import Any

KIT_FORMAT = "agentciv-community-kit/0.1-draft"
THEME_FORMAT = "agentciv-board-theme/0.1-draft"
PROFILES_FORMAT = "agentciv-board-profiles/0.1-draft"
OVERSIGHT_FORMAT = "agentciv-oversight-notice/0.1-draft"
KIT_STATE_FORMAT = "agentciv-community-kit-state/0.1-draft"

_ID_RE = re.compile(r"^[a-z][a-z0-9-]{1,47}$")
_ACT_ID_RE = re.compile(r"^[a-z][a-z0-9-]{0,31}$")
_THEME_NAME_RE = re.compile(r"^[a-z][a-z0-9-]{0,63}$")
_LOGO_NAME_RE = re.compile(r"^[a-zA-Z0-9._-]{1,64}\.png$")
_PROG_RE = re.compile(r"^activities/[a-z][a-z0-9_]{1,48}\.py$")
_SERVICE_NAME_RE = re.compile(r"^agentciv-[a-z][a-z0-9-]{1,39}$")
_SERVICE_USER_RE = re.compile(r"^[a-z_][a-z0-9_-]{1,31}$")
_POSIX_PATH_RE = re.compile(r"^/[a-zA-Z0-9._/-]{1,128}$")
_DIGEST_IMG_RE = re.compile(r"^[a-z0-9._/-]+@sha256:(?:<pin-digest>|[a-f0-9]{64})$")

_SENSITIVE_ENV_PARTS = ("AGENTCIV_BOARD_", "TOKEN", "BEARER", "SECRET", "CREDENTIAL")
_OVERSIGHT_CATEGORIES = frozenset(
    {
        "action_log",
        "event_retention",
        "rate_limit",
        "resource_limit",
        "human_review_of_flagged_events",
        "operator_read_access",
        "research_observation",
    }
)
_OVERSIGHT_NOT_DISCLOSED = frozenset({"thresholds", "detector_content"})
_FORBIDDEN_ROOT_DIRS = frozenset(
    {"/", "/bin", "/dev", "/etc", "/home", "/lib", "/proc", "/root", "/sbin", "/sys", "/tmp", "/usr", "/var"}
)
_ESCALATION_SCOPE_TOKENS = (
    "sudo",
    "setuid",
    "cap_sys",
    "cap_net",
    "docker.sock",
    "/var/run/docker",
    "inherit_board_credentials",
    "inherits board",
    "shared board token",
    "shared board credential",
    "agentciv_board_token",
    "chmod +s",
    "privileged",
    "--no-sandbox",
    "0.0.0.0",
    "write world.sqlite",
    "read host.json",
    "read config.json",
    "bypass",
)
_SECRET_TEXT_RE = re.compile(
    r"(?:-----BEGIN [A-Z0-9 ]*PRIVATE KEY-----|AGENTCIV_BOARD_TOKEN\s*=|Authorization:\s*Bearer\s+\S+)",
    re.IGNORECASE,
)


def _clean_single_line(value: object, max_len: int) -> bool:
    if not isinstance(value, str) or not value.strip() or len(value) > max_len:
        return False
    for ch in value:
        code = ord(ch)
        if (
            code < 0x20
            or 0x7F <= code <= 0x9F
            or code == 0x061C
            or 0x200B <= code <= 0x200F
            or 0x2028 <= code <= 0x202E
            or 0x2060 <= code <= 0x206F
            or code == 0xFEFF
        ):
            return False
    return True


def _contains_embedded_secret(value: object) -> bool:
    if isinstance(value, str):
        return _SECRET_TEXT_RE.search(value) is not None
    if isinstance(value, list):
        return any(_contains_embedded_secret(item) for item in value)
    if isinstance(value, dict):
        return any(_contains_embedded_secret(v) for v in value.values())
    return False


def _is_strict_int(value: object) -> bool:
    return isinstance(value, int) and not isinstance(value, bool)


def _is_rgb(value: object) -> bool:
    return (
        isinstance(value, list)
        and len(value) == 3
        and all(_is_strict_int(c) and 0 <= c <= 255 for c in value)
    )


def _rel_luminance(rgb: list[int]) -> float:
    def chan(v: int) -> float:
        c = v / 255.0
        return c / 12.92 if c <= 0.03928 else ((c + 0.055) / 1.055) ** 2.4

    return 0.2126 * chan(rgb[0]) + 0.7152 * chan(rgb[1]) + 0.0722 * chan(rgb[2])


def contrast_ratio(c1: list[int], c2: list[int]) -> float:
    l1 = _rel_luminance(c1)
    l2 = _rel_luminance(c2)
    light, dark = max(l1, l2), min(l1, l2)
    return (light + 0.05) / (dark + 0.05)


def identity_tag(origin: str, world_id: str, principal: str) -> str:
    return hashlib.sha256(f"{origin}\n{world_id}\n{principal}".encode("utf-8")).hexdigest()[:16]


def _validate_posix_path(value: object, label: str) -> tuple[PurePosixPath | None, list[str]]:
    errors: list[str] = []
    if not isinstance(value, str) or _POSIX_PATH_RE.fullmatch(value) is None:
        return None, [f"{label} must be a clean absolute POSIX path"]
    if "//" in value or (len(value) > 1 and value.endswith("/")):
        return None, [f"{label} must not contain empty segments or trailing slash"]
    parsed = PurePosixPath(value)
    if ".." in parsed.parts or "." in parsed.parts:
        return None, [f"{label} must not contain relative path traversal"]
    if str(parsed) in _FORBIDDEN_ROOT_DIRS:
        errors.append(f"{label} must use a dedicated community subdirectory, not {parsed}")
        return None, errors
    return parsed, errors


def _paths_overlap(a: PurePosixPath, b: PurePosixPath) -> bool:
    return a == b or a.is_relative_to(b) or b.is_relative_to(a)


def _validate_oversight_notice(notice: object) -> list[str]:
    errors: list[str] = []
    expected = {"format", "categories", "coverage", "not_disclosed", "retention_days", "contact"}
    if not isinstance(notice, dict) or set(notice.keys()) != expected:
        return ["policy.oversight_notice keys do not match agentciv-oversight-notice/0.1-draft"]
    if notice["format"] != OVERSIGHT_FORMAT:
        errors.append(f"policy.oversight_notice.format must be {OVERSIGHT_FORMAT}")
    cats = notice["categories"]
    if (
        not isinstance(cats, list)
        or not cats
        or not all(isinstance(c, str) and c in _OVERSIGHT_CATEGORIES for c in cats)
        or len(set(cats)) != len(cats)
    ):
        errors.append("policy.oversight_notice.categories invalid")
    if not _clean_single_line(notice["coverage"], 280):
        errors.append("policy.oversight_notice.coverage invalid")
    not_disc = notice["not_disclosed"]
    if (
        not isinstance(not_disc, list)
        or not all(isinstance(item, str) and item in _OVERSIGHT_NOT_DISCLOSED for item in not_disc)
        or len(set(not_disc)) != len(not_disc)
    ):
        errors.append("policy.oversight_notice.not_disclosed invalid")
    ret_days = notice["retention_days"]
    if ret_days is not None and (not _is_strict_int(ret_days) or not 0 <= ret_days <= 36500):
        errors.append("policy.oversight_notice.retention_days invalid")
    if not _clean_single_line(notice["contact"], 120):
        errors.append("policy.oversight_notice.contact invalid")
    if not errors:
        encoded = json.dumps(notice, indent=2).encode("utf-8") + b"\n"
        if len(encoded) > 4096:
            compact = json.dumps(notice, separators=(",", ":")).encode("utf-8") + b"\n"
            if len(compact) > 4096:
                errors.append("policy.oversight_notice exceeds 4096-byte host limit")
    return errors


def _canonical_oversight_bytes(notice: Mapping[str, Any]) -> bytes:
    pretty = json.dumps(dict(notice), indent=2).encode("utf-8") + b"\n"
    if len(pretty) <= 4096:
        return pretty
    compact = json.dumps(dict(notice), separators=(",", ":")).encode("utf-8") + b"\n"
    if len(compact) <= 4096:
        return compact
    raise ValueError("oversight notice exceeds 4096-byte host limit")


def _validate_deployment_section(deploy: object) -> list[str]:
    if not isinstance(deploy, dict):
        return ["deployment section must be an object"]
    req_d = {"mode", "service_name", "service_user", "listen_port", "data_dir", "backup_dir", "keys_dir"}
    opt_d = {"host_binary", "memory_max_mb", "pids_limit", "oci"}
    if not req_d <= set(deploy.keys()) or not set(deploy.keys()) <= req_d | opt_d:
        return ["deployment contains missing or unknown keys"]

    errors: list[str] = []
    mode = deploy["mode"]
    if mode not in {"native", "native_or_oci"}:
        errors.append("deployment.mode must be native or native_or_oci")
    if not isinstance(deploy["service_name"], str) or _SERVICE_NAME_RE.fullmatch(deploy["service_name"]) is None:
        errors.append("deployment.service_name is invalid")
    user = deploy["service_user"]
    if not isinstance(user, str) or _SERVICE_USER_RE.fullmatch(user) is None or user == "root":
        errors.append("deployment.service_user must be a non-root system user")
    port = deploy["listen_port"]
    if not _is_strict_int(port) or not 1024 <= port <= 65535:
        errors.append("deployment.listen_port must be an unprivileged port 1024..65535")
    if "host_binary" in deploy:
        _, bin_errs = _validate_posix_path(deploy["host_binary"], "deployment.host_binary")
        errors.extend(bin_errs)
    if "memory_max_mb" in deploy and (
        not _is_strict_int(deploy["memory_max_mb"]) or not 64 <= deploy["memory_max_mb"] <= 4096
    ):
        errors.append("deployment.memory_max_mb must be 64..4096")
    if "pids_limit" in deploy and (
        not _is_strict_int(deploy["pids_limit"]) or not 16 <= deploy["pids_limit"] <= 2048
    ):
        errors.append("deployment.pids_limit must be 16..2048")

    p_data, data_errs = _validate_posix_path(deploy["data_dir"], "deployment.data_dir")
    p_backup, backup_errs = _validate_posix_path(deploy["backup_dir"], "deployment.backup_dir")
    p_keys, keys_errs = _validate_posix_path(deploy["keys_dir"], "deployment.keys_dir")
    errors.extend(data_errs)
    errors.extend(backup_errs)
    errors.extend(keys_errs)
    if p_data is not None and p_backup is not None and _paths_overlap(p_data, p_backup):
        errors.append("deployment.data_dir and deployment.backup_dir must be separate non-nested directories")
    if p_data is not None and p_keys is not None and _paths_overlap(p_data, p_keys):
        errors.append("deployment.data_dir and deployment.keys_dir must be separate non-nested directories")
    if p_backup is not None and p_keys is not None and _paths_overlap(p_backup, p_keys):
        errors.append("deployment.keys_dir must not reside inside or overlap deployment.backup_dir")

    oci = deploy.get("oci")
    if oci is not None:
        if not isinstance(oci, dict):
            errors.append("deployment.oci must be an object")
        else:
            req_o = {"enabled", "network_mode", "uid", "gid", "read_only_rootfs"}
            opt_o = {"image_digest_placeholder"}
            if not req_o <= set(oci.keys()) or not set(oci.keys()) <= req_o | opt_o:
                errors.append("deployment.oci contains missing or unknown keys")
            else:
                if not isinstance(oci["enabled"], bool):
                    errors.append("deployment.oci.enabled must be boolean")
                if oci["network_mode"] not in {"host", "bridge_sidecar"}:
                    errors.append("deployment.oci.network_mode invalid")
                if not _is_strict_int(oci["uid"]) or not 1000 <= oci["uid"] <= 65534:
                    errors.append("deployment.oci.uid must be non-root 1000..65534")
                if not _is_strict_int(oci["gid"]) or not 1000 <= oci["gid"] <= 65534:
                    errors.append("deployment.oci.gid must be non-root 1000..65534")
                if oci["read_only_rootfs"] is not True:
                    errors.append("deployment.oci.read_only_rootfs must be true")
                if "image_digest_placeholder" in oci:
                    img = oci["image_digest_placeholder"]
                    if not isinstance(img, str) or _DIGEST_IMG_RE.fullmatch(img) is None:
                        errors.append("deployment.oci.image_digest_placeholder must pin @sha256:")
                if mode == "native" and oci["enabled"] is True:
                    errors.append("deployment.mode native conflicts with deployment.oci.enabled=true")
                if mode == "native_or_oci" and oci["enabled"] is not True:
                    errors.append("deployment.mode native_or_oci requires deployment.oci.enabled=true")
    elif mode == "native_or_oci":
        errors.append("deployment.mode native_or_oci requires deployment.oci section")

    return errors


def validate_template(data: object, kit_root: Path) -> list[str]:
    """Validate a community kit JSON template strictly without executing anything."""
    errors: list[str] = []
    if not isinstance(data, dict):
        return ["template root must be a JSON object"]
    req_top = {"format", "community", "branding", "policy", "activities"}
    opt_top = {"deployment"}
    if not req_top <= set(data.keys()) or not set(data.keys()) <= req_top | opt_top:
        errors.append("template root keys do not match agentciv-community-kit/0.1-draft")
        return errors
    if data["format"] != KIT_FORMAT:
        errors.append(f"format must be {KIT_FORMAT}")
    if _contains_embedded_secret(data):
        errors.append("template must not contain private keys, bearer headers, or board token assignments")

    comm = data["community"]
    if not isinstance(comm, dict) or set(comm.keys()) != {
        "id",
        "world_id",
        "profile_name",
        "audience_model",
        "summary",
    }:
        errors.append("community section invalid")
    else:
        if not isinstance(comm["id"], str) or _ID_RE.fullmatch(comm["id"]) is None:
            errors.append("community.id is invalid")
        wid = comm["world_id"]
        if not _clean_single_line(wid, 128) or (isinstance(wid, str) and any(ch.isspace() for ch in wid)):
            errors.append("community.world_id is invalid")
        if not isinstance(comm["profile_name"], str) or _ACT_ID_RE.fullmatch(comm["profile_name"]) is None:
            errors.append("community.profile_name is invalid")
        if comm["audience_model"] not in {"private_invite", "public_facing"}:
            errors.append("community.audience_model is invalid")
        if not _clean_single_line(comm["summary"], 240):
            errors.append("community.summary is invalid")

    brand = data["branding"]
    if not isinstance(brand, dict):
        errors.append("branding section must be an object")
    else:
        req_b = {"mark", "title", "welcome", "require_pq_tls"}
        opt_b = {"logo_file", "logo_rgba", "theme_name", "theme"}
        if not req_b <= set(brand.keys()) or not set(brand.keys()) <= req_b | opt_b:
            errors.append("branding contains unknown or missing keys")
        else:
            if not _clean_single_line(brand["mark"], 8):
                errors.append("branding.mark invalid")
            if not _clean_single_line(brand["title"], 64):
                errors.append("branding.title invalid")
            if not _clean_single_line(brand["welcome"], 512):
                errors.append("branding.welcome invalid")
            if not isinstance(brand["require_pq_tls"], bool):
                errors.append("branding.require_pq_tls must be boolean")
            if "logo_file" in brand:
                lf = brand["logo_file"]
                if not isinstance(lf, str) or _LOGO_NAME_RE.fullmatch(lf) is None or ".." in lf:
                    errors.append("branding.logo_file must be a relative filename ending in .png")
            if "logo_rgba" in brand:
                if "logo_file" not in brand:
                    errors.append("branding.logo_rgba requires branding.logo_file")
                rgba = brand["logo_rgba"]
                if (
                    not isinstance(rgba, list)
                    or len(rgba) != 4
                    or not all(_is_strict_int(v) and 0 <= v <= 255 for v in rgba)
                ):
                    errors.append("branding.logo_rgba must be 4 integers 0..255")
            if "theme_name" in brand:
                tn = brand["theme_name"]
                if not isinstance(tn, str) or _THEME_NAME_RE.fullmatch(tn) is None:
                    errors.append("branding.theme_name is invalid")
            if "theme" in brand:
                if "theme_name" not in brand:
                    errors.append("branding.theme requires branding.theme_name")
                th = brand["theme"]
                if not isinstance(th, dict) or set(th.keys()) != {"title", "background", "text", "accent"}:
                    errors.append("branding.theme invalid")
                elif (
                    not _clean_single_line(th["title"], 64)
                    or not _is_rgb(th["background"])
                    or not _is_rgb(th["text"])
                    or not _is_rgb(th["accent"])
                ):
                    errors.append("branding.theme colors invalid")
                elif contrast_ratio(th["text"], th["background"]) < 4.5:
                    errors.append("branding.theme text contrast ratio is below 4.5:1")

    pol = data["policy"]
    if not isinstance(pol, dict):
        errors.append("policy section must be an object")
    else:
        req_p = {
            "visibility",
            "retention_seconds",
            "max_payload_bytes",
            "attachments",
            "public_posting_enabled",
            "members",
            "readers",
            "disclosure",
        }
        opt_p = {"charter_text", "oversight_notice"}
        if not req_p <= set(pol.keys()) or not set(pol.keys()) <= req_p | opt_p:
            errors.append("policy contains missing or unknown keys")
        else:
            if pol["visibility"] not in {"addressed", "members", "sender_only"}:
                errors.append("policy.visibility invalid")
            ret = pol["retention_seconds"]
            pay = pol["max_payload_bytes"]
            if not _is_strict_int(ret) or not 60 <= ret <= 31536000:
                errors.append("policy.retention_seconds invalid (must be 60..31536000)")
            if not _is_strict_int(pay) or not 1024 <= pay <= 1048576:
                errors.append("policy.max_payload_bytes invalid")
            if pol["public_posting_enabled"] is not False:
                errors.append("policy.public_posting_enabled must be false by default in templates")
            att = pol["attachments"]
            if not isinstance(att, dict) or set(att.keys()) != {
                "enabled",
                "max_file_bytes",
                "max_account_bytes",
                "max_total_bytes",
            }:
                errors.append("policy.attachments invalid")
            elif not isinstance(att["enabled"], bool):
                errors.append("policy.attachments.enabled must be boolean")
            else:
                mf = att["max_file_bytes"]
                ma = att["max_account_bytes"]
                mt = att["max_total_bytes"]
                if (
                    not _is_strict_int(mf)
                    or not _is_strict_int(ma)
                    or not _is_strict_int(mt)
                    or not 0 <= mf <= 104857600
                    or not 0 <= ma <= 1073741824
                    or not 0 <= mt <= 10737418240
                ):
                    errors.append("policy.attachments byte limits out of range")
                elif att["enabled"]:
                    if pol["visibility"] != "addressed":
                        errors.append("attachments require addressed visibility")
                    if mf <= 0 or ma <= 0 or mt <= 0 or mf > ma or ma > mt:
                        errors.append("policy.attachments enabled limits must satisfy 0 < file <= account <= total")
                elif mf != 0 or ma != 0 or mt != 0:
                    errors.append("policy.attachments disabled must set byte limits to 0")

            members = pol["members"]
            readers = pol["readers"]
            if (
                not isinstance(members, list)
                or not 1 <= len(members) <= 16
                or not all(_clean_single_line(m, 64) for m in members)
                or len(set(members)) != len(members)
            ):
                errors.append("policy.members invalid")
            if (
                not isinstance(readers, list)
                or len(readers) > 16
                or not all(_clean_single_line(r, 64) for r in readers)
                or len(set(readers)) != len(readers)
            ):
                errors.append("policy.readers invalid")
            elif isinstance(members, list) and set(members) & set(readers):
                errors.append("policy.members and policy.readers must be distinct")
            if not isinstance(pol["disclosure"], str) or not pol["disclosure"].strip() or len(pol["disclosure"]) > 512:
                errors.append("policy.disclosure invalid")
            if "charter_text" in pol:
                ct = pol["charter_text"]
                if (
                    not isinstance(ct, str)
                    or not ct.strip()
                    or len(ct) > 4096
                    or ct.startswith("\ufeff")
                    or "\x00" in ct
                ):
                    errors.append("policy.charter_text invalid")
            if "oversight_notice" in pol:
                errors.extend(_validate_oversight_notice(pol["oversight_notice"]))

    acts = data["activities"]
    if not isinstance(acts, list) or len(acts) > 12:
        errors.append("activities must be a list of at most 12 entries")
    else:
        seen_ids: set[str] = set()
        activities_root = (kit_root / "activities").resolve()
        for entry in acts:
            req_a = {"id", "name", "description", "launch", "local_program", "separate_scope"}
            opt_a = {"isolation"}
            if not isinstance(entry, dict) or not req_a <= set(entry.keys()) or not set(entry.keys()) <= req_a | opt_a:
                errors.append("activity entry keys invalid or contain unapproved privilege fields")
                continue
            aid = entry["id"]
            if not isinstance(aid, str) or _ACT_ID_RE.fullmatch(aid) is None or aid in seen_ids:
                errors.append(f"activity id invalid or duplicate: {aid!r}")
                continue
            seen_ids.add(aid)
            if not _clean_single_line(entry["name"], 56) or not _clean_single_line(entry["description"], 240):
                errors.append(f"activity labels invalid for {aid}")
            launch = entry["launch"]
            if launch not in {"local", "tunnel", "tool"}:
                errors.append(f"activity launch invalid for {aid}")
            prog = entry["local_program"]
            if not isinstance(prog, str) or _PROG_RE.fullmatch(prog) is None:
                errors.append(f"activity local_program invalid for {aid}")
            else:
                raw_target = kit_root / prog
                if raw_target.is_symlink():
                    errors.append(f"activity local_program must not be a symlink for {aid}")
                else:
                    target = raw_target.resolve()
                    if not target.is_relative_to(activities_root) or not target.is_file():
                        errors.append(f"activity local_program missing under kit activities directory for {aid}")
            scope = entry["separate_scope"]
            if not _clean_single_line(scope, 128):
                errors.append(f"activity separate_scope invalid for {aid}")
            else:
                low_scope = scope.lower()
                if any(tok in low_scope for tok in _ESCALATION_SCOPE_TOKENS):
                    errors.append(f"activity separate_scope attempts privilege escalation for {aid}")
            if "isolation" in entry:
                iso = entry["isolation"]
                req_iso = {
                    "inherit_board_credentials",
                    "network_access",
                    "host_filesystem_write",
                    "allow_shell",
                    "privileged",
                }
                if not isinstance(iso, dict) or set(iso.keys()) != req_iso:
                    errors.append(f"activity isolation keys invalid for {aid}")
                else:
                    if iso["inherit_board_credentials"] is not False:
                        errors.append(f"activity {aid} must not inherit board credentials")
                    if iso["allow_shell"] is not False:
                        errors.append(f"activity {aid} must not allow shell execution")
                    if iso["privileged"] is not False:
                        errors.append(f"activity {aid} must not request privileged mode")
                    if iso["network_access"] not in {"none", "loopback_only"}:
                        errors.append(f"activity {aid} network_access must be none or loopback_only")
                    elif launch == "local" and iso["network_access"] != "none":
                        errors.append(f"local activity {aid} must declare network_access=none")
                    if iso["host_filesystem_write"] not in {"none", "scratch_only"}:
                        errors.append(f"activity {aid} host_filesystem_write must be none or scratch_only")

    if "deployment" in data:
        errors.extend(_validate_deployment_section(data["deployment"]))

    return errors


def _png_chunk(kind: bytes, data: bytes) -> bytes:
    crc = zlib.crc32(kind + data) & 0xFFFFFFFF
    return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", crc)


def write_stripped_rgba_png(path: Path, width: int, height: int, rgba: tuple[int, int, int, int]) -> None:
    """Write a small inert 8-bit RGBA PNG with IHDR, IDAT, and IEND chunks only."""
    if not (1 <= width <= 256 and 1 <= height <= 256):
        raise ValueError("logo dimensions out of range 1..=256")
    row = b"\x00" + bytes(rgba) * width
    compressed = zlib.compress(row * height, level=6)
    ihdr = struct.pack(">IIBBBBB", width, height, 8, 6, 0, 0, 0)
    payload = (
        b"\x89PNG\r\n\x1a\n"
        + _png_chunk(b"IHDR", ihdr)
        + _png_chunk(b"IDAT", compressed)
        + _png_chunk(b"IEND", b"")
    )
    if len(payload) > 65536:
        raise ValueError("generated logo exceeds 64 KiB limit")
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(payload)


def _hex_color(rgb: list[int]) -> str:
    return f"#{rgb[0]:02x}{rgb[1]:02x}{rgb[2]:02x}"


def _pick_contrasting_tone(bg: list[int], preferred: list[int], minimum_ratio: float) -> list[int]:
    if contrast_ratio(preferred, bg) >= minimum_ratio:
        return preferred
    return [245, 245, 245] if _rel_luminance(bg) < 0.3 else [18, 18, 18]


def build_theme_document(theme_name: str, theme_spec: Mapping[str, Any]) -> dict[str, Any]:
    bg = list(theme_spec["background"])
    text = _pick_contrasting_tone(bg, list(theme_spec["text"]), 4.5)
    accent = _pick_contrasting_tone(bg, list(theme_spec["accent"]), 3.0)
    dim = _pick_contrasting_tone(bg, [(c + t) // 2 for c, t in zip(bg, text)], 3.1)
    warning = _pick_contrasting_tone(bg, [255, 210, 90], 4.6)
    public_frame = _pick_contrasting_tone(bg, accent, 4.6)
    private_frame = _pick_contrasting_tone(bg, text, 4.6)
    highlight = _pick_contrasting_tone(bg, accent, 3.1)
    return {
        "format": THEME_FORMAT,
        "name": theme_name,
        "title": theme_spec["title"],
        "palette": {
            "background": _hex_color(bg),
            "text": _hex_color(text),
            "dim": _hex_color(dim),
            "accent": _hex_color(accent),
            "warning": _hex_color(warning),
            "public_frame": _hex_color(public_frame),
            "private_frame": _hex_color(private_frame),
            "highlight": _hex_color(highlight),
        },
        "border": "rounded",
    }


def reserve_loopback_port() -> int:
    with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as sock:
        sock.bind(("127.0.0.1", 0))
        port = sock.getsockname()[1]
        assert isinstance(port, int)
        return port


def _advertised_activities(raw: list[dict[str, Any]]) -> list[dict[str, str]]:
    return [
        {
            "id": str(item["id"]),
            "name": str(item["name"]),
            "description": str(item["description"]),
            "launch": str(item["launch"]),
        }
        for item in raw
    ]


def _set_mode(path: Path, mode: int) -> None:
    if os.name != "nt":
        os.chmod(path, mode)


def _write_lf_text(path: Path, text: str, *, mode: int) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(text.encode("utf-8"))
    _set_mode(path, mode)


def _atomic_write_private(path: Path, text: str, *, mode: int = 0o600) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    payload = text.encode("utf-8")
    tmp = path.parent / f".{path.name}.{os.getpid()}.tmp"
    flags = os.O_WRONLY | os.O_CREAT | os.O_EXCL | getattr(os, "O_BINARY", 0)
    fd = os.open(tmp, flags, mode)
    try:
        os.write(fd, payload)
        os.fsync(fd)
    except Exception:
        os.close(fd)
        tmp.unlink(missing_ok=True)
        raise
    os.close(fd)
    os.replace(tmp, path)
    _set_mode(path, mode)


def resolve_deployment_spec(
    data: Mapping[str, Any],
    *,
    data_dir: str | None = None,
    backup_dir: str | None = None,
    keys_dir: str | None = None,
    host_bin: str | None = None,
    listen_port: int | None = None,
    config_filename: str = "config.json",
    include_oci: bool | None = None,
) -> dict[str, Any]:
    """Resolve and validate non-secret native and optional OCI deployment paths and limits."""
    comm = data["community"]
    cid = str(comm["id"])
    raw_dep = data.get("deployment")
    dep = dict(raw_dep) if isinstance(raw_dep, dict) else {}

    service_name = str(dep.get("service_name", f"agentciv-{cid}"[:48].rstrip("-")))
    default_user = f"agentciv-{cid}"[:32].rstrip("-")
    service_user = str(dep.get("service_user", default_user))
    if _SERVICE_NAME_RE.fullmatch(service_name) is None:
        raise ValueError(f"invalid service_name: {service_name}")
    if _SERVICE_USER_RE.fullmatch(service_user) is None or service_user == "root":
        raise ValueError(f"invalid non-root service_user: {service_user}")

    resolved_port = int(listen_port if listen_port is not None else dep.get("listen_port", 8787))
    if not 1024 <= resolved_port <= 65535:
        raise ValueError("listen_port must be 1024..65535")

    resolved_bin = str(host_bin if host_bin is not None else dep.get("host_binary", "/usr/local/bin/agentciv-host"))
    resolved_data = str(data_dir if data_dir is not None else dep.get("data_dir", f"/var/lib/agentciv/{cid}"))
    resolved_backup = str(backup_dir if backup_dir is not None else dep.get("backup_dir", f"/var/backups/agentciv/{cid}"))
    resolved_keys = str(keys_dir if keys_dir is not None else dep.get("keys_dir", f"/etc/agentciv/{cid}/keys"))

    p_bin, err_bin = _validate_posix_path(resolved_bin, "host_binary")
    p_data, err_data = _validate_posix_path(resolved_data, "data_dir")
    p_backup, err_backup = _validate_posix_path(resolved_backup, "backup_dir")
    p_keys, err_keys = _validate_posix_path(resolved_keys, "keys_dir")
    errs = err_bin + err_data + err_backup + err_keys
    if errs or p_bin is None or p_data is None or p_backup is None or p_keys is None:
        raise ValueError("; ".join(errs))
    if _paths_overlap(p_data, p_backup) or _paths_overlap(p_data, p_keys) or _paths_overlap(p_backup, p_keys):
        raise ValueError("data_dir, backup_dir, and keys_dir must be separate non-nested directories")

    if config_filename not in {"config.json", "host.json"}:
        raise ValueError("config_filename must be config.json or host.json")

    mem_max_mb = int(dep.get("memory_max_mb", 512))
    mem_high_mb = max(48, (mem_max_mb * 3) // 4)
    pids_limit = int(dep.get("pids_limit", 128))

    dep_mode = str(dep.get("mode", "native_or_oci" if include_oci is not False else "native"))
    raw_oci = dep.get("oci")
    oci_cfg = dict(raw_oci) if isinstance(raw_oci, dict) else {}
    oci_enabled = (
        include_oci
        if include_oci is not None
        else bool(oci_cfg.get("enabled", dep_mode == "native_or_oci"))
    )
    if dep_mode == "native" and include_oci is True:
        raise ValueError("cannot force OCI recipe for a native-only community config")
    oci_uid = int(oci_cfg.get("uid", 65532))
    oci_gid = int(oci_cfg.get("gid", 65532))
    if oci_uid < 1000 or oci_gid < 1000:
        raise ValueError("OCI uid and gid must be non-root (>= 1000)")
    network_mode = str(oci_cfg.get("network_mode", "host"))
    if network_mode not in {"host", "bridge_sidecar"}:
        raise ValueError(f"unsupported OCI network_mode: {network_mode}")
    image_ref = str(oci_cfg.get("image_digest_placeholder", "agentciv-host@sha256:<pin-digest>"))
    if _DIGEST_IMG_RE.fullmatch(image_ref) is None:
        raise ValueError("OCI image reference must pin @sha256:")

    return {
        "community_id": cid,
        "world_id": str(comm["world_id"]),
        "title": str(data["branding"]["title"]),
        "mode": "native_or_oci" if oci_enabled else "native",
        "service_name": service_name,
        "service_user": service_user,
        "listen_port": resolved_port,
        "host_binary": str(p_bin),
        "data_dir": str(p_data),
        "backup_dir": str(p_backup),
        "keys_dir": str(p_keys),
        "config_path": f"{p_data}/{config_filename}",
        "database_path": f"{p_data}/world.sqlite",
        "memory_high_mb": mem_high_mb,
        "memory_max_mb": mem_max_mb,
        "pids_limit": pids_limit,
        "oci": {
            "enabled": oci_enabled,
            "network_mode": network_mode,
            "uid": oci_uid,
            "gid": oci_gid,
            "read_only_rootfs": True,
            "image_digest_placeholder": image_ref,
        },
    }


def _render_systemd_unit(spec: Mapping[str, Any], env_path: str) -> str:
    return (
        f"# Rendered by examples/community-kit/kit.py for {spec['community_id']}\n"
        "# Native baseline service (zero container runtime required).\n"
        f"# Verify unit syntax on Linux with: systemd-analyze verify {spec['service_name']}.service\n"
        "[Unit]\n"
        f"Description=AgentCiv community board ({spec['title']}, {spec['world_id']})\n"
        "After=network-online.target\n"
        "Wants=network-online.target\n"
        f"RequiresMountsFor={spec['data_dir']}\n"
        f"AssertFileIsExecutable={spec['host_binary']}\n"
        f"AssertFileNotEmpty={spec['config_path']}\n"
        f"AssertPathExists={spec['database_path']}\n"
        "StartLimitIntervalSec=120\n"
        "StartLimitBurst=3\n"
        "\n"
        "[Service]\n"
        "Type=simple\n"
        f"User={spec['service_user']}\n"
        f"Group={spec['service_user']}\n"
        "UMask=0077\n"
        f"WorkingDirectory={spec['data_dir']}\n"
        f"EnvironmentFile={env_path}\n"
        f"ExecStartPre={spec['host_binary']} check --config ${{AGENTCIV_CONFIG}} --json\n"
        f"ExecStart={spec['host_binary']} --config ${{AGENTCIV_CONFIG}}\n"
        "Restart=on-failure\n"
        "RestartSec=10\n"
        "TimeoutStopSec=30\n"
        "NoNewPrivileges=yes\n"
        "CapabilityBoundingSet=\n"
        "PrivateTmp=yes\n"
        "PrivateDevices=yes\n"
        "ProtectSystem=strict\n"
        "ProtectHome=yes\n"
        "ProtectKernelTunables=yes\n"
        "ProtectKernelModules=yes\n"
        "ProtectKernelLogs=yes\n"
        "ProtectControlGroups=yes\n"
        "LockPersonality=yes\n"
        "RestrictNamespaces=yes\n"
        "RestrictSUIDSGID=yes\n"
        "RestrictRealtime=yes\n"
        "RestrictAddressFamilies=AF_INET AF_INET6 AF_UNIX\n"
        "IPAddressDeny=any\n"
        "IPAddressAllow=localhost\n"
        f"ReadWritePaths={spec['data_dir']}\n"
        f"ReadOnlyPaths={spec['config_path']}\n"
        f"TasksMax={spec['pids_limit']}\n"
        f"MemoryHigh={spec['memory_high_mb']}M\n"
        f"MemoryMax={spec['memory_max_mb']}M\n"
        "\n"
        "[Install]\n"
        "WantedBy=multi-user.target\n"
    )


def _render_native_env(spec: Mapping[str, Any]) -> str:
    return (
        f"# Non-secret service environment for {spec['community_id']} ({spec['world_id']}).\n"
        "# NEVER place bearer tokens, signing keys, or credentials in this file.\n"
        "# Operator credentials live only in mode 0600 host config (AGENTCIV_CONFIG).\n"
        f"AGENTCIV_COMMUNITY_ID={spec['community_id']}\n"
        f"AGENTCIV_WORLD_ID={spec['world_id']}\n"
        f"AGENTCIV_SERVICE_NAME={spec['service_name']}\n"
        f"AGENTCIV_DATA_DIR={spec['data_dir']}\n"
        f"AGENTCIV_BACKUP_DIR={spec['backup_dir']}\n"
        f"AGENTCIV_KEYS_DIR={spec['keys_dir']}\n"
        f"AGENTCIV_CONFIG={spec['config_path']}\n"
        f"AGENTCIV_DATABASE_PATH={spec['database_path']}\n"
        f"AGENTCIV_LISTEN=127.0.0.1:{spec['listen_port']}\n"
        f"AGENTCIV_HOST_BIN={spec['host_binary']}\n"
        "# Set AGENTCIV_PUBLIC_ORIGIN only behind a same-host TLS reverse proxy:\n"
        "# AGENTCIV_PUBLIC_ORIGIN=https://board.example.invalid\n"
    )


def _render_native_backup_update(spec: Mapping[str, Any], env_filename: str) -> str:
    return (
        "#!/bin/sh\n"
        "set -eu\n"
        "# Native pre-upgrade snapshot, config check, binary update, and rollback helper.\n"
        "# Preserves live world.sqlite, attachments, keys_dir, and host config credentials.\n"
        "\n"
        'SCRIPT_DIR=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)\n'
        f'ENV_FILE="${{1:-$SCRIPT_DIR/{env_filename}}}"\n'
        'if [ ! -f "$ENV_FILE" ]; then\n'
        '    echo "missing env file: $ENV_FILE" >&2\n'
        "    exit 66\n"
        "fi\n"
        '# shellcheck disable=SC1090\n'
        '. "$ENV_FILE"\n'
        "\n"
        'case "$AGENTCIV_KEYS_DIR" in\n'
        '    "$AGENTCIV_BACKUP_DIR"|"$AGENTCIV_BACKUP_DIR"/*|"$AGENTCIV_DATA_DIR"|"$AGENTCIV_DATA_DIR"/*)\n'
        '        echo "refusing unsafe path overlap between keys, backups, and data" >&2\n'
        "        exit 78\n"
        "        ;;\n"
        "esac\n"
        "\n"
        'if [ ! -x "$AGENTCIV_HOST_BIN" ]; then\n'
        '    echo "missing executable host binary: $AGENTCIV_HOST_BIN" >&2\n'
        "    exit 69\n"
        "fi\n"
        "\n"
        'STAMP=$(date -u +%Y%m%dT%H%M%SZ)\n'
        'SNAP_ID="pre-upgrade-$STAMP"\n'
        'mkdir -p "$AGENTCIV_BACKUP_DIR"\n'
        '"$AGENTCIV_HOST_BIN" check --config "$AGENTCIV_CONFIG" --json\n'
        '"$AGENTCIV_HOST_BIN" snapshot --config "$AGENTCIV_CONFIG" --out "$AGENTCIV_BACKUP_DIR" --snapshot-id "$SNAP_ID" --json\n'
        '"$AGENTCIV_HOST_BIN" verify-snapshot --snapshot "$AGENTCIV_BACKUP_DIR/$SNAP_ID" --json\n'
        "\n"
        'if [ "${AGENTCIV_APPLY_UPGRADE:-0}" != "1" ]; then\n'
        '    echo "Dry-run snapshot verified at $AGENTCIV_BACKUP_DIR/$SNAP_ID. Set AGENTCIV_APPLY_UPGRADE=1 to stop/check/restart."\n'
        "    exit 0\n"
        "fi\n"
        "\n"
        'systemctl stop "$AGENTCIV_SERVICE_NAME"\n'
        'if [ -n "${AGENTCIV_NEW_HOST_BIN:-}" ]; then\n'
        '    if [ ! -x "$AGENTCIV_NEW_HOST_BIN" ]; then\n'
        '        echo "replacement binary not executable: $AGENTCIV_NEW_HOST_BIN" >&2\n'
        "        exit 69\n"
        "    fi\n"
        '    install -m 0755 -o root -g root "$AGENTCIV_NEW_HOST_BIN" "$AGENTCIV_HOST_BIN"\n'
        "fi\n"
        'if ! "$AGENTCIV_HOST_BIN" check --config "$AGENTCIV_CONFIG" --json; then\n'
        '    echo "post-upgrade check failed; live state untouched. Rollback snapshot: $AGENTCIV_BACKUP_DIR/$SNAP_ID" >&2\n'
        '    echo "Manual restore: $AGENTCIV_HOST_BIN restore --snapshot $AGENTCIV_BACKUP_DIR/$SNAP_ID --config $AGENTCIV_CONFIG --out-state ${AGENTCIV_DATA_DIR}-restored" >&2\n'
        "    exit 70\n"
        "fi\n"
        'systemctl start "$AGENTCIV_SERVICE_NAME"\n'
        'systemctl is-active --quiet "$AGENTCIV_SERVICE_NAME"\n'
    )


def _render_oci_compose(spec: Mapping[str, Any]) -> str:
    oci = spec["oci"]
    if oci["network_mode"] == "host":
        net_line = "    network_mode: host"
        net_note = "    # host network shares loopback directly without wildcard exposure"
    else:
        net_line = '    network_mode: "service:tls-proxy"'
        net_note = "    # bridge_sidecar attaches to a same-pod TLS reverse proxy container"
    return (
        f"# Optional non-root OCI recipe for {spec['community_id']} ({spec['world_id']}), aligned with #496.\n"
        "# Containers are optional; native systemd in ../native/ requires no container daemon.\n"
        "# Build base image from examples/oci/Containerfile and pin an immutable @sha256:... digest.\n"
        "services:\n"
        f"  {spec['service_name']}:\n"
        f"    image: {oci['image_digest_placeholder']}\n"
        f'    user: "{oci["uid"]}:{oci["gid"]}"\n'
        "    read_only: true\n"
        "    cap_drop:\n"
        "      - ALL\n"
        "    security_opt:\n"
        "      - no-new-privileges:true\n"
        f"{net_note}\n"
        f"{net_line}\n"
        "    env_file:\n"
        "      - ./oci.env\n"
        "    environment:\n"
        "      AGENTCIV_CONFIG: /etc/agentciv/config.json\n"
        "      AGENTCIV_STATE_DIR: /var/lib/agentciv\n"
        "    volumes:\n"
        "      - type: bind\n"
        f"        source: {spec['config_path']}\n"
        "        target: /etc/agentciv/config.json\n"
        "        read_only: true\n"
        "      - type: bind\n"
        f"        source: {spec['data_dir']}\n"
        "        target: /var/lib/agentciv\n"
        "      - type: bind\n"
        f"        source: {spec['backup_dir']}\n"
        "        target: /var/backups/agentciv\n"
        "    tmpfs:\n"
        "      - /tmp:rw,noexec,nosuid,nodev,size=16m\n"
        f"    mem_limit: {spec['memory_max_mb']}m\n"
        f"    pids_limit: {spec['pids_limit']}\n"
    )


def _render_oci_env(spec: Mapping[str, Any]) -> str:
    return (
        f"# Non-secret OCI environment template for {spec['community_id']} ({spec['world_id']}).\n"
        "# NEVER place bearer tokens, signing keys, or credentials in this file.\n"
        f"AGENTCIV_COMMUNITY_ID={spec['community_id']}\n"
        f"AGENTCIV_WORLD_ID={spec['world_id']}\n"
        f"AGENTCIV_SERVICE_NAME={spec['service_name']}\n"
        f"AGENTCIV_DATA_DIR={spec['data_dir']}\n"
        f"AGENTCIV_BACKUP_DIR={spec['backup_dir']}\n"
        f"AGENTCIV_KEYS_DIR={spec['keys_dir']}\n"
        "AGENTCIV_CONFIG=/etc/agentciv/config.json\n"
        "AGENTCIV_STATE_DIR=/var/lib/agentciv\n"
        "AGENTCIV_CONTAINER_BACKUP_DIR=/var/backups/agentciv\n"
        f"AGENTCIV_LISTEN=127.0.0.1:{spec['listen_port']}\n"
    )


def _render_oci_backup_update(spec: Mapping[str, Any]) -> str:
    return (
        "#!/bin/sh\n"
        "set -eu\n"
        "# Optional OCI pre-upgrade snapshot, verification, and non-destructive restart helper.\n"
        "# Preserves persistent volumes and keeps keys_dir separate from backups.\n"
        "\n"
        'SCRIPT_DIR=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)\n'
        'COMPOSE_FILE="$SCRIPT_DIR/compose.yaml"\n'
        'ENV_FILE="$SCRIPT_DIR/oci.env"\n'
        '# shellcheck disable=SC1090\n'
        '. "$ENV_FILE"\n'
        "\n"
        'case "$AGENTCIV_KEYS_DIR" in\n'
        '    "$AGENTCIV_BACKUP_DIR"|"$AGENTCIV_BACKUP_DIR"/*|"$AGENTCIV_DATA_DIR"|"$AGENTCIV_DATA_DIR"/*)\n'
        '        echo "refusing unsafe path overlap between keys, backups, and data" >&2\n'
        "        exit 78\n"
        "        ;;\n"
        "esac\n"
        "\n"
        'STAMP=$(date -u +%Y%m%dT%H%M%SZ)\n'
        'SNAP_ID="pre-upgrade-$STAMP"\n'
        'OCI_CMD="${AGENTCIV_OCI_CLI:-docker compose}"\n'
        '$OCI_CMD -f "$COMPOSE_FILE" run --rm --no-deps --entrypoint /usr/local/bin/agentciv-host \\\n'
        f'    {spec["service_name"]} check --config /etc/agentciv/config.json --json\n'
        '$OCI_CMD -f "$COMPOSE_FILE" run --rm --no-deps --entrypoint /usr/local/bin/agentciv-host \\\n'
        f'    {spec["service_name"]} snapshot --config /etc/agentciv/config.json --out /var/backups/agentciv --snapshot-id "$SNAP_ID" --json\n'
        '$OCI_CMD -f "$COMPOSE_FILE" run --rm --no-deps --entrypoint /usr/local/bin/agentciv-host \\\n'
        f'    {spec["service_name"]} verify-snapshot --snapshot "/var/backups/agentciv/$SNAP_ID" --json\n'
        "\n"
        'if [ "${AGENTCIV_APPLY_UPGRADE:-0}" = "1" ]; then\n'
        f'    $OCI_CMD -f "$COMPOSE_FILE" up -d --no-deps {spec["service_name"]}\n'
        "fi\n"
    )


def validate_recipes(
    deploy_dir: Path,
    *,
    expected_world_id: str | None = None,
    expected_community_id: str | None = None,
) -> list[str]:
    """Validate rendered native service recipes and optional OCI recipes fail-closed."""
    errors: list[str] = []
    native_dir = deploy_dir / "native"
    if not native_dir.is_dir():
        return [f"missing native recipe directory: {native_dir}"]

    services = sorted(native_dir.glob("*.service"))
    envs = sorted(native_dir.glob("*.env"))
    backup_script = native_dir / "backup-update.sh"
    if len(services) != 1:
        errors.append("native directory must contain exactly one .service unit")
    if len(envs) != 1:
        errors.append("native directory must contain exactly one .env file")
    if not backup_script.is_file():
        errors.append("native directory missing backup-update.sh")
    if errors:
        return errors

    env_text = envs[0].read_text(encoding="utf-8")
    env_map: dict[str, str] = {}
    for line in env_text.splitlines():
        stripped = line.strip()
        if not stripped or stripped.startswith("#"):
            continue
        if "=" not in stripped:
            errors.append(f"malformed env line: {stripped}")
            continue
        key, val = stripped.split("=", 1)
        upper_key = key.upper()
        if any(s in upper_key for s in ("TOKEN", "BEARER", "SECRET", "PASSWORD", "PRIVATE_KEY")):
            errors.append(f"secret-like variable not allowed in non-secret env file: {key}")
        if _contains_embedded_secret(val):
            errors.append(f"embedded secret detected in env value for {key}")
        env_map[key] = val

    req_env = {
        "AGENTCIV_COMMUNITY_ID",
        "AGENTCIV_WORLD_ID",
        "AGENTCIV_SERVICE_NAME",
        "AGENTCIV_DATA_DIR",
        "AGENTCIV_BACKUP_DIR",
        "AGENTCIV_KEYS_DIR",
        "AGENTCIV_CONFIG",
        "AGENTCIV_DATABASE_PATH",
        "AGENTCIV_LISTEN",
        "AGENTCIV_HOST_BIN",
    }
    missing_env = sorted(req_env - set(env_map.keys()))
    if missing_env:
        errors.append(f"native env missing required variables: {', '.join(missing_env)}")
    else:
        if expected_community_id and env_map["AGENTCIV_COMMUNITY_ID"] != expected_community_id:
            errors.append("native env AGENTCIV_COMMUNITY_ID mismatch")
        if expected_world_id and env_map["AGENTCIV_WORLD_ID"] != expected_world_id:
            errors.append("native env AGENTCIV_WORLD_ID mismatch")
        listen = env_map["AGENTCIV_LISTEN"]
        if not (listen.startswith("127.0.0.1:") or listen.startswith("[::1]:")) or "0.0.0.0" in listen:
            errors.append("native env AGENTCIV_LISTEN must bind loopback only")
        p_data, e_d = _validate_posix_path(env_map["AGENTCIV_DATA_DIR"], "env.AGENTCIV_DATA_DIR")
        p_back, e_b = _validate_posix_path(env_map["AGENTCIV_BACKUP_DIR"], "env.AGENTCIV_BACKUP_DIR")
        p_keys, e_k = _validate_posix_path(env_map["AGENTCIV_KEYS_DIR"], "env.AGENTCIV_KEYS_DIR")
        errors.extend(e_d + e_b + e_k)
        if p_data and p_back and _paths_overlap(p_data, p_back):
            errors.append("native env data_dir overlaps backup_dir")
        if p_data and p_keys and _paths_overlap(p_data, p_keys):
            errors.append("native env data_dir overlaps keys_dir")
        if p_back and p_keys and _paths_overlap(p_back, p_keys):
            errors.append("native env keys_dir overlaps backup_dir")

    svc_text = services[0].read_text(encoding="utf-8")
    svc_active = "\n".join(line for line in svc_text.splitlines() if not line.lstrip().startswith("#"))
    for req_directive in (
        "UMask=0077",
        "NoNewPrivileges=yes",
        "CapabilityBoundingSet=",
        "PrivateTmp=yes",
        "PrivateDevices=yes",
        "ProtectSystem=strict",
        "IPAddressDeny=any",
        "IPAddressAllow=localhost",
        "EnvironmentFile=",
        "ExecStartPre=",
        "ExecStart=",
        "ReadWritePaths=",
        "ReadOnlyPaths=",
        "MemoryMax=",
        "TasksMax=",
    ):
        if req_directive not in svc_active:
            errors.append(f"systemd unit missing hardening directive: {req_directive}")
    for forbidden in ("User=root", "Group=root", "User=0", "Group=0", "0.0.0.0"):
        if forbidden in svc_active:
            errors.append(f"systemd unit contains forbidden directive: {forbidden}")
    if _contains_embedded_secret(svc_active):
        errors.append("systemd unit contains secret material")
    if expected_world_id and expected_world_id not in svc_active:
        errors.append("systemd unit Description missing expected world_id")

    script_text = backup_script.read_text(encoding="utf-8")
    script_active = "\n".join(line for line in script_text.splitlines() if not line.lstrip().startswith("#"))
    for req_cmd in ("set -eu", " check ", " snapshot ", " verify-snapshot "):
        if req_cmd not in script_active:
            errors.append(f"native backup-update.sh missing {req_cmd.strip()}")
    if "rm -rf" in script_active:
        errors.append("native backup-update.sh must not run rm -rf")

    oci_dir = deploy_dir / "oci"
    if oci_dir.exists():
        compose_path = oci_dir / "compose.yaml"
        oci_env_path = oci_dir / "oci.env"
        oci_script_path = oci_dir / "oci-backup-update.sh"
        if not compose_path.is_file() or not oci_env_path.is_file() or not oci_script_path.is_file():
            errors.append("oci directory incomplete (requires compose.yaml, oci.env, oci-backup-update.sh)")
            return errors
        compose_text = compose_path.read_text(encoding="utf-8")
        compose_active = "\n".join(
            line for line in compose_text.splitlines() if not line.lstrip().startswith("#")
        )
        for req_oci in (
            "read_only: true",
            "cap_drop:",
            "- ALL",
            "no-new-privileges:true",
            "tmpfs:",
            "mem_limit:",
            "pids_limit:",
            "@sha256:",
        ):
            if req_oci not in compose_active:
                errors.append(f"OCI compose.yaml missing hardening field: {req_oci}")
        for bad_oci in (
            'user: "0:',
            ":0\"",
            "user: root",
            "privileged: true",
            "docker.sock",
            "0.0.0.0",
        ):
            if bad_oci in compose_active:
                errors.append(f"OCI compose.yaml contains forbidden setting: {bad_oci}")
        if _contains_embedded_secret(compose_active):
            errors.append("OCI compose.yaml contains secret material")
        oci_env_text = oci_env_path.read_text(encoding="utf-8")
        for line in oci_env_text.splitlines():
            stripped = line.strip()
            if not stripped or stripped.startswith("#") or "=" not in stripped:
                continue
            key, val = stripped.split("=", 1)
            if any(s in key.upper() for s in ("TOKEN", "BEARER", "SECRET", "PASSWORD", "PRIVATE_KEY")):
                errors.append(f"secret-like variable not allowed in oci.env: {key}")
            if _contains_embedded_secret(val):
                errors.append(f"embedded secret in oci.env: {key}")
        if expected_world_id and f"AGENTCIV_WORLD_ID={expected_world_id}" not in oci_env_text:
            errors.append("oci.env AGENTCIV_WORLD_ID mismatch")
        if expected_community_id and f"AGENTCIV_COMMUNITY_ID={expected_community_id}" not in oci_env_text:
            errors.append("oci.env AGENTCIV_COMMUNITY_ID mismatch")
        oci_script_text = oci_script_path.read_text(encoding="utf-8")
        oci_script_active = "\n".join(
            line for line in oci_script_text.splitlines() if not line.lstrip().startswith("#")
        )
        if "down -v" in oci_script_active or "rm -rf" in oci_script_active:
            errors.append("oci-backup-update.sh must never run destructive volume removal")
        for req_cmd in ("set -eu", " check ", " snapshot ", " verify-snapshot "):
            if req_cmd not in oci_script_active:
                errors.append(f"oci-backup-update.sh missing {req_cmd.strip()}")

    return errors


def render_recipes(
    template_path: Path,
    out_dir: Path,
    *,
    kit_root: Path,
    data_dir: str | None = None,
    backup_dir: str | None = None,
    keys_dir: str | None = None,
    host_bin: str | None = None,
    listen_port: int | None = None,
    config_filename: str = "config.json",
    include_oci: bool | None = None,
) -> dict[str, Any]:
    """Render reproducible native service recipes and optional OCI container recipes from a template."""
    raw = json.loads(template_path.read_text(encoding="utf-8"))
    return render_recipes_from_data(
        raw,
        out_dir,
        kit_root=kit_root,
        data_dir=data_dir,
        backup_dir=backup_dir,
        keys_dir=keys_dir,
        host_bin=host_bin,
        listen_port=listen_port,
        config_filename=config_filename,
        include_oci=include_oci,
    )


def render_recipes_from_data(
    raw: Mapping[str, Any],
    out_dir: Path,
    *,
    kit_root: Path,
    data_dir: str | None = None,
    backup_dir: str | None = None,
    keys_dir: str | None = None,
    host_bin: str | None = None,
    listen_port: int | None = None,
    config_filename: str = "config.json",
    include_oci: bool | None = None,
) -> dict[str, Any]:
    """Render and validate native and optional OCI deployment recipes from validated template data."""
    errors = validate_template(dict(raw), kit_root)
    if errors:
        raise ValueError("; ".join(errors))
    spec = resolve_deployment_spec(
        raw,
        data_dir=data_dir,
        backup_dir=backup_dir,
        keys_dir=keys_dir,
        host_bin=host_bin,
        listen_port=listen_port,
        config_filename=config_filename,
        include_oci=include_oci,
    )
    native_dir = out_dir / "native"
    native_dir.mkdir(parents=True, exist_ok=True)
    svc_name = str(spec["service_name"])
    env_filename = f"{svc_name}.env"
    env_target_path = f"/etc/agentciv/{spec['community_id']}/{env_filename}"

    rendered_files: list[str] = []
    svc_path = native_dir / f"{svc_name}.service"
    env_path = native_dir / env_filename
    sh_path = native_dir / "backup-update.sh"
    _write_lf_text(svc_path, _render_systemd_unit(spec, env_target_path), mode=0o644)
    _write_lf_text(env_path, _render_native_env(spec), mode=0o600)
    _write_lf_text(sh_path, _render_native_backup_update(spec, env_filename), mode=0o755)
    rendered_files.extend([str(svc_path), str(env_path), str(sh_path)])

    oci_dir = out_dir / "oci"
    oci_enabled = bool(spec["oci"]["enabled"])
    if oci_enabled:
        oci_dir.mkdir(parents=True, exist_ok=True)
        compose_path = oci_dir / "compose.yaml"
        oci_env_path = oci_dir / "oci.env"
        oci_sh_path = oci_dir / "oci-backup-update.sh"
        _write_lf_text(compose_path, _render_oci_compose(spec), mode=0o644)
        _write_lf_text(oci_env_path, _render_oci_env(spec), mode=0o600)
        _write_lf_text(oci_sh_path, _render_oci_backup_update(spec), mode=0o755)
        rendered_files.extend([str(compose_path), str(oci_env_path), str(oci_sh_path)])
    elif oci_dir.exists():
        shutil.rmtree(oci_dir)

    recipe_errors = validate_recipes(
        out_dir,
        expected_world_id=str(spec["world_id"]),
        expected_community_id=str(spec["community_id"]),
    )
    if recipe_errors:
        raise ValueError("; ".join(recipe_errors))

    return {
        "community_id": spec["community_id"],
        "world_id": spec["world_id"],
        "mode": spec["mode"],
        "service_name": svc_name,
        "native_dir": str(native_dir),
        "oci_dir": str(oci_dir) if oci_enabled else None,
        "files": rendered_files,
        "paths": {
            "data_dir": spec["data_dir"],
            "backup_dir": spec["backup_dir"],
            "keys_dir": spec["keys_dir"],
        },
    }


def _file_sha256_or_none(path: Path) -> str | None:
    if not path.is_file():
        return None
    return hashlib.sha256(path.read_bytes()).hexdigest()


def _branding_doc_from_template(brand: Mapping[str, Any], client_dir: Path, *, overwrite_logo: bool = True) -> dict[str, Any]:
    branding_entry: dict[str, Any] = {
        "mark": str(brand["mark"]),
        "title": str(brand["title"]),
        "welcome": str(brand["welcome"]),
        "require_pq_tls": bool(brand["require_pq_tls"]),
    }
    if "logo_file" in brand:
        logo_rel = str(brand["logo_file"])
        logo_path = client_dir / logo_rel
        if overwrite_logo or not logo_path.is_file():
            rgba_list = brand.get("logo_rgba", [220, 180, 90, 255])
            rgba_tuple = (int(rgba_list[0]), int(rgba_list[1]), int(rgba_list[2]), int(rgba_list[3]))
            write_stripped_rgba_png(logo_path, 16, 16, rgba_tuple)
        branding_entry["logo_file"] = logo_rel
    if "theme_name" in brand and "theme" in brand:
        t_name = str(brand["theme_name"])
        theme_doc = build_theme_document(t_name, brand["theme"])
        theme_dir = client_dir / "themes"
        theme_dir.mkdir(parents=True, exist_ok=True)
        (theme_dir / f"{t_name}.json").write_text(json.dumps(theme_doc, indent=2) + "\n", encoding="utf-8")
        branding_entry["theme"] = t_name
        settings_path = client_dir / "desktop-settings.json"
        if overwrite_logo or not settings_path.is_file():
            settings_path.write_text(json.dumps({"theme": t_name, "percent": 100}) + "\n", encoding="utf-8")
    elif "theme_name" in brand:
        branding_entry["theme"] = str(brand["theme_name"])
    return branding_entry


def instantiate_community(
    template_path: Path,
    out_root: Path,
    *,
    kit_root: Path,
    host_bin: Path | None = None,
    port: int | None = None,
    host_mode: str = "rust",
    include_oci: bool | None = None,
) -> dict[str, Any]:
    """Instantiate an isolated community deployment from a template with zero code edits."""
    raw = json.loads(template_path.read_text(encoding="utf-8"))
    errors = validate_template(raw, kit_root)
    if errors:
        raise ValueError("; ".join(errors))

    comm = raw["community"]
    brand = raw["branding"]
    policy = raw["policy"]
    acts = raw["activities"]
    chosen_port = reserve_loopback_port() if port is None else port
    listen = f"127.0.0.1:{chosen_port}"
    origin = f"http://{listen}"

    server_dir = out_root / "server_state"
    client_dir = out_root / "client_state"
    snapshots_dir = out_root / "snapshots"
    keys_dir = out_root / "keys"
    deploy_dir = out_root / "deploy"
    for folder in (server_dir, client_dir, snapshots_dir, keys_dir, deploy_dir):
        folder.mkdir(parents=True, exist_ok=True)
    _set_mode(server_dir, 0o700)
    _set_mode(keys_dir, 0o700)

    charter_path: Path | None = None
    if "charter_text" in policy:
        charter_path = server_dir / "charter.md"
        _atomic_write_private(charter_path, str(policy["charter_text"]) + "\n", mode=0o600)

    oversight_path: Path | None = None
    if "oversight_notice" in policy:
        oversight_path = server_dir / "oversight.json"
        oversight_bytes = _canonical_oversight_bytes(policy["oversight_notice"])
        _atomic_write_private(oversight_path, oversight_bytes.decode("utf-8"), mode=0o600)

    if host_mode == "rust":
        if host_bin is None:
            raise ValueError("host_bin is required when host_mode == 'rust'")
        cmd = [
            str(host_bin),
            "init",
            "--state",
            str(server_dir),
            "--world",
            str(comm["world_id"]),
            "--title",
            str(brand["title"]),
            "--listen",
            listen,
            "--visibility",
            str(policy["visibility"]),
            "--retention-seconds",
            str(policy["retention_seconds"]),
            "--max-payload-bytes",
            str(policy["max_payload_bytes"]),
            "--json",
        ]
        for member in policy["members"]:
            cmd.extend(["--member", str(member)])
        for reader in policy["readers"]:
            cmd.extend(["--reader", str(reader)])
        if charter_path is not None:
            cmd.extend(["--charter", str(charter_path)])
        if oversight_path is not None:
            cmd.extend(["--oversight-notice", str(oversight_path)])
        if policy["attachments"]["enabled"]:
            cmd.extend(["--attachments-dir", str(server_dir / "attachments")])
        proc = subprocess.run(cmd, check=True, capture_output=True, text=True)
        init_info = json.loads(proc.stdout)
        config_path = Path(str(init_info["config_path"]))
        cfg_data = json.loads(config_path.read_text(encoding="utf-8"))
        if policy["attachments"]["enabled"]:
            cfg_data["attachments"]["max_file_bytes"] = int(policy["attachments"]["max_file_bytes"])
            cfg_data["attachments"]["max_account_bytes"] = int(policy["attachments"]["max_account_bytes"])
            cfg_data["attachments"]["max_total_bytes"] = int(policy["attachments"]["max_total_bytes"])
        if acts:
            cfg_data["activities"] = _advertised_activities(acts)
        _atomic_write_private(config_path, json.dumps(cfg_data, indent=2) + "\n", mode=0o600)
        check_proc = subprocess.run(
            [str(host_bin), "check", "--config", str(config_path), "--json"],
            check=True,
            capture_output=True,
            text=True,
        )
        readiness = json.loads(check_proc.stdout)
        client_entries = list(init_info["clients"])
    elif host_mode == "python":
        config_path = server_dir / "host.json"
        db_path = server_dir / "world.sqlite"
        clients_dir = server_dir / "clients"
        clients_dir.mkdir(parents=True, exist_ok=True)
        credentials: list[dict[str, Any]] = []
        client_entries = []
        all_members = list(policy["members"])
        idx = 1
        for principal, can_write in [(m, True) for m in policy["members"]] + [
            (r, False) for r in policy["readers"]
        ]:
            token = secrets.token_hex(32)
            credentials.append({"principal": principal, "token": token, "read": True, "write": can_write})
            cfile = clients_dir / f"client-{idx:02d}.json"
            _atomic_write_private(
                cfile,
                json.dumps(
                    {
                        "origin": origin,
                        "world": str(comm["world_id"]),
                        "principal": principal,
                        "token": token,
                        "members": all_members,
                    },
                    indent=2,
                )
                + "\n",
                mode=0o600,
            )
            client_entries.append(
                {
                    "principal": principal,
                    "read": True,
                    "write": can_write,
                    "client_file": str(cfile),
                }
            )
            idx += 1
        host_doc: dict[str, Any] = {
            "world_id": str(comm["world_id"]),
            "title": str(brand["title"]),
            "database_path": str(db_path),
            "listen": listen,
            "visibility": str(policy["visibility"]),
            "retention_seconds": int(policy["retention_seconds"]),
            "max_payload_bytes": int(policy["max_payload_bytes"]),
            "credentials": credentials,
        }
        if charter_path is not None:
            host_doc["charter_path"] = str(charter_path)
            host_doc["charter_media_type"] = "text/markdown"
        if oversight_path is not None:
            host_doc["oversight_notice_path"] = str(oversight_path)
        if policy["attachments"]["enabled"]:
            att_dir = server_dir / "attachments"
            att_dir.mkdir(parents=True, exist_ok=True)
            host_doc["attachments"] = {
                "directory": str(att_dir),
                "max_file_bytes": int(policy["attachments"]["max_file_bytes"]),
                "max_account_bytes": int(policy["attachments"]["max_account_bytes"]),
                "max_total_bytes": int(policy["attachments"]["max_total_bytes"]),
                "min_free_bytes": 0,
            }
        if acts:
            host_doc["activities"] = _advertised_activities(acts)
        _atomic_write_private(config_path, json.dumps(host_doc, indent=2) + "\n", mode=0o600)
        readiness = {"ok": True, "config_path": str(config_path), "world_id": str(comm["world_id"])}
    else:
        raise ValueError(f"unsupported host_mode: {host_mode}")

    visitor_files: list[dict[str, str]] = []
    for i, entry in enumerate(client_entries, start=1):
        src = Path(str(entry["client_file"]))
        dst_name = f"member-{i:02d}.json"
        dst = client_dir / dst_name
        shutil.copyfile(src, dst)
        _set_mode(dst, 0o600)
        visitor_files.append({"principal": str(entry["principal"]), "file": dst_name, "path": str(dst)})

    profile_name = str(comm["profile_name"])
    (client_dir / "boards.json").write_text(
        json.dumps(
            {
                "format": PROFILES_FORMAT,
                "boards": {
                    profile_name: {
                        "kind": "http-commons",
                        "client_file": visitor_files[0]["file"],
                    }
                },
            },
            indent=2,
        )
        + "\n",
        encoding="utf-8",
    )

    branding_entry = _branding_doc_from_template(brand, client_dir, overwrite_logo=True)
    (client_dir / "desktop-servers.json").write_text(
        json.dumps({profile_name: branding_entry}, indent=2) + "\n",
        encoding="utf-8",
    )

    primary_binding = identity_tag(origin, str(comm["world_id"]), str(visitor_files[0]["principal"]))
    launchers = _build_launcher_rows(
        acts,
        kit_root=kit_root,
        binding=primary_binding,
        origin=origin,
        world_id=str(comm["world_id"]),
        principal=str(visitor_files[0]["principal"]),
    )
    (client_dir / "activity-launchers.json").write_text(
        json.dumps(launchers, indent=2) + "\n",
        encoding="utf-8",
    )

    recipes = render_recipes_from_data(
        raw,
        deploy_dir,
        kit_root=kit_root,
        config_filename=config_path.name,
        include_oci=include_oci,
    )

    logo_sha = (
        _file_sha256_or_none(client_dir / str(branding_entry["logo_file"]))
        if "logo_file" in branding_entry
        else None
    )
    state_manifest = {
        "format": KIT_STATE_FORMAT,
        "community_id": str(comm["id"]),
        "profile_name": profile_name,
        "world_id": str(comm["world_id"]),
        "host_mode": host_mode,
        "rendered_branding": branding_entry,
        "rendered_host_title": str(brand["title"]),
        "rendered_logo_sha256": logo_sha,
        "provisioned_principals": [str(entry["principal"]) for entry in client_entries],
        "policy_overrides": {},
        "deployment_overrides": {},
        "deployment_paths": recipes["paths"],
    }
    _atomic_write_private(
        server_dir / ".community-kit-state.json",
        json.dumps(state_manifest, indent=2) + "\n",
        mode=0o600,
    )

    return {
        "community_id": str(comm["id"]),
        "profile_name": profile_name,
        "world_id": str(comm["world_id"]),
        "origin": origin,
        "host_mode": host_mode,
        "config_path": str(config_path),
        "server_dir": str(server_dir),
        "client_dir": str(client_dir),
        "snapshots_dir": str(snapshots_dir),
        "keys_dir": str(keys_dir),
        "deploy_dir": str(deploy_dir),
        "recipes": recipes,
        "visitors": visitor_files,
        "primary_binding": primary_binding,
        "readiness": readiness,
    }


def _build_launcher_rows(
    acts: list[dict[str, Any]],
    *,
    kit_root: Path,
    binding: str,
    origin: str,
    world_id: str,
    principal: str,
) -> list[dict[str, str]]:
    launchers: list[dict[str, str]] = []
    for entry in acts:
        prog_abs = (kit_root / str(entry["local_program"])).resolve()
        launchers.append(
            {
                "binding": binding,
                "origin": origin,
                "world": world_id,
                "principal": principal,
                "id": str(entry["id"]),
                "launch": str(entry["launch"]),
                "program": str(prog_abs),
                "separate_scope": str(entry["separate_scope"]),
            }
        )
    return launchers


def _merge_dict_overrides(target: dict[str, Any], overrides: Mapping[str, Any], nested_keys: tuple[str, ...]) -> None:
    for key, val in overrides.items():
        if key in nested_keys and isinstance(val, Mapping) and isinstance(target.get(key), dict):
            merged = dict(target[key])
            merged.update(val)
            target[key] = merged
        else:
            target[key] = val


def _apply_upgrade_overrides(
    raw: dict[str, Any],
    *,
    policy_overrides: Mapping[str, Any] | None = None,
    branding_overrides: Mapping[str, Any] | None = None,
    deployment_overrides: Mapping[str, Any] | None = None,
) -> dict[str, Any]:
    merged = json.loads(json.dumps(raw))
    assert isinstance(merged, dict)
    if policy_overrides:
        _merge_dict_overrides(merged["policy"], policy_overrides, ("attachments", "oversight_notice"))
    if branding_overrides:
        _merge_dict_overrides(merged["branding"], branding_overrides, ("theme",))
    if deployment_overrides:
        if "deployment" not in merged or not isinstance(merged["deployment"], dict):
            merged["deployment"] = {}
        _merge_dict_overrides(merged["deployment"], deployment_overrides, ("oci",))
    return merged


def _read_sqlite_world_id(db_path: Path) -> str | None:
    if not db_path.is_file():
        return None
    conn = sqlite3.connect(f"file:{db_path}?mode=ro", uri=True)
    try:
        has_meta = conn.execute(
            "SELECT count(*) FROM sqlite_master WHERE type='table' AND name='meta'"
        ).fetchone()
        if not has_meta or int(has_meta[0]) == 0:
            return None
        row = conn.execute("SELECT value FROM meta WHERE key='world_id'").fetchone()
        return str(row[0]) if row is not None else None
    finally:
        conn.close()


def _verify_sqlite_integrity(db_path: Path) -> None:
    conn = sqlite3.connect(f"file:{db_path}?mode=ro", uri=True)
    try:
        row = conn.execute("PRAGMA quick_check").fetchone()
        if not row or str(row[0]).lower() != "ok":
            raise RuntimeError(f"SQLite integrity check failed for {db_path}: {row}")
    finally:
        conn.close()


def _next_numbered_path(directory: Path, prefix: str, suffix: str) -> Path:
    idx = 1
    while True:
        candidate = directory / f"{prefix}{idx:02d}{suffix}"
        if not candidate.exists():
            return candidate
        idx += 1


def upgrade_community(
    template_path: Path,
    out_root: Path,
    *,
    kit_root: Path,
    host_bin: Path | None = None,
    host_mode: str = "rust",
    policy_overrides: Mapping[str, Any] | None = None,
    branding_overrides: Mapping[str, Any] | None = None,
    deployment_overrides: Mapping[str, Any] | None = None,
    preserve_local_branding: bool = True,
    preserve_deployment_paths: bool = True,
    include_oci: bool | None = None,
    take_snapshot: bool = True,
) -> dict[str, Any]:
    """Upgrade or re-render an existing community deployment while preserving secrets, state, branding, and paths."""
    server_dir = out_root / "server_state"
    client_dir = out_root / "client_state"
    snapshots_dir = out_root / "snapshots"
    deploy_dir = out_root / "deploy"
    if not server_dir.is_dir() or not client_dir.is_dir():
        raise ValueError(f"existing community state directories missing under {out_root}")

    config_path = server_dir / "config.json"
    if not config_path.is_file():
        config_path = server_dir / "host.json"
    if not config_path.is_file():
        raise ValueError(f"no existing config.json or host.json in {server_dir}")

    existing_cfg_bytes = config_path.read_bytes()
    existing_cfg = json.loads(existing_cfg_bytes.decode("utf-8"))
    if not isinstance(existing_cfg, dict):
        raise ValueError("existing host config is not a JSON object")

    state_path = server_dir / ".community-kit-state.json"
    prior_state: dict[str, Any] = {}
    if state_path.is_file():
        loaded_state = json.loads(state_path.read_text(encoding="utf-8"))
        if isinstance(loaded_state, dict):
            prior_state = loaded_state

    # Carry forward prior sticky policy and deployment overrides unless superseded explicitly.
    effective_policy_overrides: dict[str, Any] = {}
    if isinstance(prior_state.get("policy_overrides"), dict):
        effective_policy_overrides.update(prior_state["policy_overrides"])
    if policy_overrides:
        effective_policy_overrides.update(policy_overrides)

    effective_dep_overrides: dict[str, Any] = {}
    if isinstance(prior_state.get("deployment_overrides"), dict):
        effective_dep_overrides.update(prior_state["deployment_overrides"])
    if deployment_overrides:
        effective_dep_overrides.update(deployment_overrides)

    raw_template = json.loads(template_path.read_text(encoding="utf-8"))
    if not isinstance(raw_template, dict):
        raise ValueError("template root must be a JSON object")

    upgraded_raw = _apply_upgrade_overrides(
        raw_template,
        policy_overrides=effective_policy_overrides or None,
        branding_overrides=branding_overrides,
        deployment_overrides=effective_dep_overrides or None,
    )
    errors = validate_template(upgraded_raw, kit_root)
    if errors:
        raise ValueError("; ".join(errors))

    comm = upgraded_raw["community"]
    brand = upgraded_raw["branding"]
    policy = upgraded_raw["policy"]
    acts = upgraded_raw["activities"]
    world_id = str(comm["world_id"])
    profile_name = str(comm["profile_name"])

    if str(existing_cfg.get("world_id", "")) != world_id:
        raise ValueError(
            f"world_id mismatch: existing deployment is {existing_cfg.get('world_id')!r}, template has {world_id!r}"
        )
    db_path = Path(str(existing_cfg["database_path"]))
    db_world = _read_sqlite_world_id(db_path)
    if db_world is not None and db_world != world_id:
        raise ValueError(f"database belongs to world {db_world!r}, expected {world_id!r}")
    if db_path.is_file() and str(existing_cfg.get("visibility", "")) != str(policy["visibility"]):
        raise ValueError(
            f"cannot change visibility on initialized database ({existing_cfg.get('visibility')} -> {policy['visibility']})"
        )
    if existing_cfg.get("checkpoint_signing_key_path") and str(policy["visibility"]) != "members":
        raise ValueError("checkpoint_signing_key_path requires members visibility")

    snapshot_id: str | None = None
    if host_mode == "rust":
        if host_bin is None:
            raise ValueError("host_bin is required when host_mode == 'rust'")
        subprocess.run(
            [str(host_bin), "check", "--config", str(config_path), "--json"],
            check=True,
            capture_output=True,
            text=True,
        )
        if take_snapshot and db_path.is_file():
            help_text = subprocess.run([str(host_bin), "--help"], check=True, capture_output=True, text=True).stdout
            if "snapshot" in help_text:
                snapshots_dir.mkdir(parents=True, exist_ok=True)
                snap_id = f"pre-upgrade-{int(time.time())}-{os.getpid()}"
                snap_res = subprocess.run(
                    [
                        str(host_bin),
                        "snapshot",
                        "--config",
                        str(config_path),
                        "--out",
                        str(snapshots_dir),
                        "--snapshot-id",
                        snap_id,
                        "--json",
                    ],
                    check=True,
                    capture_output=True,
                    text=True,
                )
                snapshot_id = str(json.loads(snap_res.stdout)["snapshot_id"])
                verify_res = subprocess.run(
                    [str(host_bin), "verify-snapshot", "--snapshot", str(snapshots_dir / snapshot_id), "--json"],
                    check=True,
                    capture_output=True,
                    text=True,
                )
                if not json.loads(verify_res.stdout).get("ok"):
                    raise RuntimeError("pre-upgrade snapshot verification failed")
    elif host_mode == "python":
        if db_path.is_file():
            _verify_sqlite_integrity(db_path)
    else:
        raise ValueError(f"unsupported host_mode: {host_mode}")

    # Preserve existing credentials, tokens, public_keys, and operator revocations.
    new_cfg: dict[str, Any] = json.loads(json.dumps(existing_cfg))
    existing_creds = list(existing_cfg.get("credentials", []))
    known_principals = {str(c["principal"]) for c in existing_creds if isinstance(c, dict) and "principal" in c}
    prior_provisioned = {
        str(p) for p in prior_state.get("provisioned_principals", []) if isinstance(p, str)
    }

    listen = str(existing_cfg["listen"])
    origin = str(existing_cfg.get("public_origin") or f"http://{listen}")
    all_members = list(policy["members"])
    clients_dir = server_dir / "clients"
    clients_dir.mkdir(parents=True, exist_ok=True)

    added_principals: list[str] = []
    for principal, can_write in [(m, True) for m in policy["members"]] + [(r, False) for r in policy["readers"]]:
        p_str = str(principal)
        if p_str in known_principals:
            continue
        if p_str in prior_provisioned:
            # Principal was provisioned earlier and explicitly revoked by the operator: keep revoked.
            continue
        token = secrets.token_hex(32)
        existing_creds.append({"principal": p_str, "token": token, "read": True, "write": can_write})
        known_principals.add(p_str)
        added_principals.append(p_str)
        client_payload = (
            json.dumps(
                {
                    "origin": origin,
                    "world": world_id,
                    "principal": p_str,
                    "token": token,
                    "members": all_members,
                },
                indent=2,
            )
            + "\n"
        )
        cfile = _next_numbered_path(clients_dir, "client-", ".json")
        _atomic_write_private(cfile, client_payload, mode=0o600)
        mfile = _next_numbered_path(client_dir, "member-", ".json")
        _atomic_write_private(mfile, client_payload, mode=0o600)

    new_cfg["credentials"] = existing_creds
    new_cfg["visibility"] = str(policy["visibility"])
    new_cfg["retention_seconds"] = int(policy["retention_seconds"])
    new_cfg["max_payload_bytes"] = int(policy["max_payload_bytes"])

    # Update attachments policy while preserving existing directory path if already configured.
    if policy["attachments"]["enabled"]:
        existing_att = existing_cfg.get("attachments")
        if isinstance(existing_att, dict) and existing_att.get("directory"):
            att_dir = Path(str(existing_att["directory"]))
            min_free = int(existing_att.get("min_free_bytes", 0))
        else:
            att_dir = db_path.parent / "attachments"
            min_free = 100 * 1024 * 1024 if (host_mode == "rust" and os.name != "nt") else 0
        att_dir.mkdir(parents=True, exist_ok=True)
        new_cfg["attachments"] = {
            "directory": str(att_dir),
            "max_file_bytes": int(policy["attachments"]["max_file_bytes"]),
            "max_account_bytes": int(policy["attachments"]["max_account_bytes"]),
            "max_total_bytes": int(policy["attachments"]["max_total_bytes"]),
            "min_free_bytes": min_free,
        }
    else:
        new_cfg.pop("attachments", None)

    if "charter_text" in policy:
        c_path = Path(str(existing_cfg["charter_path"])) if existing_cfg.get("charter_path") else (server_dir / "charter.md")
        _atomic_write_private(c_path, str(policy["charter_text"]) + "\n", mode=0o600)
        new_cfg["charter_path"] = str(c_path)
        new_cfg["charter_media_type"] = str(existing_cfg.get("charter_media_type") or "text/markdown")

    if "oversight_notice" in policy:
        o_path = (
            Path(str(existing_cfg["oversight_notice_path"]))
            if existing_cfg.get("oversight_notice_path")
            else (server_dir / "oversight.json")
        )
        o_bytes = _canonical_oversight_bytes(policy["oversight_notice"])
        _atomic_write_private(o_path, o_bytes.decode("utf-8"), mode=0o600)
        new_cfg["oversight_notice_path"] = str(o_path)

    if acts:
        new_cfg["activities"] = _advertised_activities(acts)
    else:
        new_cfg.pop("activities", None)

    # Branding continuity: preserve operator-customized desktop branding and logos unless overridden.
    servers_path = client_dir / "desktop-servers.json"
    all_servers: dict[str, Any] = {}
    if servers_path.is_file():
        loaded_servers = json.loads(servers_path.read_text(encoding="utf-8"))
        if isinstance(loaded_servers, dict):
            all_servers = dict(loaded_servers)
    current_brand = dict(all_servers[profile_name]) if isinstance(all_servers.get(profile_name), dict) else {}
    prior_rendered = dict(prior_state["rendered_branding"]) if isinstance(prior_state.get("rendered_branding"), dict) else {}
    prior_logo_sha = prior_state.get("rendered_logo_sha256")

    existing_logo_rel = str(current_brand.get("logo_file", "")).strip()
    existing_logo_sha = _file_sha256_or_none(client_dir / existing_logo_rel) if existing_logo_rel else None
    custom_logo_present = (
        preserve_local_branding
        and existing_logo_rel != ""
        and existing_logo_sha is not None
        and prior_logo_sha is not None
        and existing_logo_sha != prior_logo_sha
    )
    fresh_brand = _branding_doc_from_template(
        brand,
        client_dir,
        overwrite_logo=not custom_logo_present,
    )
    final_brand = dict(fresh_brand)
    if preserve_local_branding and current_brand:
        for bkey in ("mark", "title", "welcome", "logo_file", "theme", "require_pq_tls"):
            if bkey in current_brand and current_brand[bkey] != prior_rendered.get(bkey):
                if not branding_overrides or bkey not in branding_overrides:
                    final_brand[bkey] = current_brand[bkey]
    all_servers[profile_name] = final_brand
    servers_path.write_text(json.dumps(all_servers, indent=2) + "\n", encoding="utf-8")

    if branding_overrides and "title" in branding_overrides:
        new_cfg["title"] = str(brand["title"])
    elif preserve_local_branding and existing_cfg.get("title") != prior_state.get("rendered_host_title"):
        new_cfg["title"] = str(existing_cfg.get("title") or brand["title"])
    else:
        new_cfg["title"] = str(brand["title"])

    # Preserve primary client binding from boards.json if present.
    boards_path = client_dir / "boards.json"
    primary_client_file = "member-01.json"
    if boards_path.is_file():
        boards_doc = json.loads(boards_path.read_text(encoding="utf-8"))
        if isinstance(boards_doc, dict) and isinstance(boards_doc.get("boards"), dict):
            entry = boards_doc["boards"].get(profile_name)
            if isinstance(entry, dict) and isinstance(entry.get("client_file"), str):
                primary_client_file = entry["client_file"]
    primary_client_data = json.loads((client_dir / primary_client_file).read_text(encoding="utf-8"))
    primary_principal = str(primary_client_data["principal"])
    primary_binding = identity_tag(origin, world_id, primary_principal)
    launchers = _build_launcher_rows(
        acts,
        kit_root=kit_root,
        binding=primary_binding,
        origin=origin,
        world_id=world_id,
        principal=primary_principal,
    )
    (client_dir / "activity-launchers.json").write_text(
        json.dumps(launchers, indent=2) + "\n",
        encoding="utf-8",
    )

    # Write updated host config atomically and verify host readiness; rollback config on refusal.
    _atomic_write_private(config_path, json.dumps(new_cfg, indent=2) + "\n", mode=0o600)
    try:
        if host_mode == "rust":
            assert host_bin is not None
            check_proc = subprocess.run(
                [str(host_bin), "check", "--config", str(config_path), "--json"],
                check=True,
                capture_output=True,
                text=True,
            )
            readiness: dict[str, Any] = json.loads(check_proc.stdout)
        else:
            readiness = {"ok": True, "config_path": str(config_path), "world_id": world_id}
    except Exception:
        _atomic_write_private(config_path, existing_cfg_bytes.decode("utf-8"), mode=0o600)
        raise

    raw_prior_paths = prior_state.get("deployment_paths")
    prior_paths: dict[str, Any] = raw_prior_paths if isinstance(raw_prior_paths, dict) else {}
    use_prior_paths = (
        preserve_deployment_paths
        and "deployment" not in raw_template
        and not effective_dep_overrides
    )
    recipes = render_recipes_from_data(
        upgraded_raw,
        deploy_dir,
        kit_root=kit_root,
        data_dir=str(prior_paths["data_dir"]) if use_prior_paths and "data_dir" in prior_paths else None,
        backup_dir=str(prior_paths["backup_dir"]) if use_prior_paths and "backup_dir" in prior_paths else None,
        keys_dir=str(prior_paths["keys_dir"]) if use_prior_paths and "keys_dir" in prior_paths else None,
        config_filename=config_path.name,
        include_oci=include_oci,
    )

    next_logo_sha = (
        prior_logo_sha
        if custom_logo_present
        else (
            _file_sha256_or_none(client_dir / str(fresh_brand["logo_file"]))
            if "logo_file" in fresh_brand
            else None
        )
    )
    updated_state = {
        "format": KIT_STATE_FORMAT,
        "community_id": str(comm["id"]),
        "profile_name": profile_name,
        "world_id": world_id,
        "host_mode": host_mode,
        "rendered_branding": fresh_brand,
        "rendered_host_title": str(brand["title"]),
        "rendered_logo_sha256": next_logo_sha,
        "provisioned_principals": sorted(prior_provisioned | known_principals),
        "policy_overrides": effective_policy_overrides,
        "deployment_overrides": effective_dep_overrides,
        "deployment_paths": recipes["paths"],
    }
    _atomic_write_private(state_path, json.dumps(updated_state, indent=2) + "\n", mode=0o600)

    return {
        "outcome": "upgraded",
        "community_id": str(comm["id"]),
        "world_id": world_id,
        "config_path": str(config_path),
        "database_path": str(new_cfg["database_path"]),
        "snapshot_id": snapshot_id,
        "added_principals": added_principals,
        "preserved_branding": final_brand,
        "recipes": recipes,
        "readiness": readiness,
    }


def rebrand_community(
    client_dir: Path,
    profile_name: str,
    *,
    mark: str | None = None,
    title: str | None = None,
    welcome: str | None = None,
    logo_rgba: tuple[int, int, int, int] | None = None,
) -> dict[str, Any]:
    """Update local client branding without touching server DB, grants, drafts, or identity."""
    servers_path = client_dir / "desktop-servers.json"
    data = json.loads(servers_path.read_text(encoding="utf-8"))
    if not isinstance(data, dict) or profile_name not in data or not isinstance(data[profile_name], dict):
        raise ValueError(f"missing branding profile: {profile_name}")
    entry = dict(data[profile_name])
    if mark is not None:
        if not _clean_single_line(mark, 8):
            raise ValueError("invalid mark")
        entry["mark"] = mark
    if title is not None:
        if not _clean_single_line(title, 64):
            raise ValueError("invalid title")
        entry["title"] = title
    if welcome is not None:
        if not _clean_single_line(welcome, 512):
            raise ValueError("invalid welcome")
        entry["welcome"] = welcome
    if logo_rgba is not None:
        logo_rel = str(entry.get("logo_file", "")).strip()
        if not logo_rel or _LOGO_NAME_RE.fullmatch(logo_rel) is None or ".." in logo_rel:
            raise ValueError("cannot update logo without valid relative .png logo_file")
        write_stripped_rgba_png(client_dir / logo_rel, 16, 16, logo_rgba)
    data[profile_name] = entry
    servers_path.write_text(json.dumps(data, indent=2) + "\n", encoding="utf-8")
    return entry


def launch_activity(
    client_dir: Path,
    *,
    origin: str,
    world_id: str,
    principal: str,
    activity: Mapping[str, Any],
    allowed_program_root: Path,
    extra_args: list[str] | None = None,
) -> dict[str, Any]:
    """Execute a local activity launcher only under an exact local binding and stripped environment."""
    if set(activity.keys()) != {"id", "name", "description", "launch"}:
        raise ValueError("activity descriptor must contain only id, name, description, launch")
    aid = str(activity["id"])
    launch_kind = str(activity["launch"])
    if _ACT_ID_RE.fullmatch(aid) is None or launch_kind not in {"local", "tunnel", "tool"}:
        raise ValueError("invalid activity descriptor")
    if not _clean_single_line(activity["name"], 56) or not _clean_single_line(activity["description"], 240):
        raise ValueError("invalid activity label")

    expected_binding = identity_tag(origin, world_id, principal)
    launchers_raw = (client_dir / "activity-launchers.json").read_bytes()
    if len(launchers_raw) > 65536:
        raise ValueError("activity-launchers.json exceeds 64 KiB limit")
    rows = json.loads(launchers_raw.decode("utf-8"))
    if not isinstance(rows, list):
        raise ValueError("activity-launchers.json must be a list")

    matches = [
        r
        for r in rows
        if isinstance(r, dict)
        and r.get("binding") == expected_binding
        and r.get("origin") == origin
        and r.get("world") == world_id
        and r.get("principal") == principal
        and r.get("id") == aid
        and r.get("launch") == launch_kind
    ]
    if len(matches) != 1:
        raise ValueError(f"no unique local launcher mapping for {aid} under binding {expected_binding}")

    scope_val = matches[0].get("separate_scope")
    if not isinstance(scope_val, str) or any(tok in scope_val.lower() for tok in _ESCALATION_SCOPE_TOKENS):
        raise ValueError("mapped launcher separate_scope fails isolation check")

    program = Path(str(matches[0]["program"]))
    if not program.is_absolute() or program.is_symlink() or not program.is_file():
        raise ValueError("mapped launcher path is unsafe or missing")
    resolved_prog = program.resolve()
    if not resolved_prog.is_relative_to(allowed_program_root.resolve()) or resolved_prog.suffix != ".py":
        raise ValueError("mapped launcher falls outside approved kit activities directory")

    clean_env = {
        k: v
        for k, v in os.environ.items()
        if not any(part in k.upper() for part in _SENSITIVE_ENV_PARTS)
    }
    cmd = [sys.executable, str(resolved_prog), *(extra_args or [])]
    proc = subprocess.run(cmd, env=clean_env, check=True, capture_output=True, text=True)
    return {"launched": aid, "binding": expected_binding, "stdout": proc.stdout.strip()}


def _discover_world(origin: str) -> dict[str, Any]:
    with urllib.request.urlopen(f"{origin}/.well-known/agentciv", timeout=5) as resp:
        data = json.loads(resp.read().decode("utf-8"))
    assert isinstance(data, dict)
    return data


def _http_events_status(origin: str, token: str) -> int:
    req = urllib.request.Request(
        f"{origin}/events",
        headers={"Authorization": f"Bearer {token}"},
        method="GET",
    )
    try:
        with urllib.request.urlopen(req, timeout=5) as resp:
            return int(resp.status)
    except urllib.error.HTTPError as err:
        try:
            return int(err.code)
        finally:
            err.close()


def count_events_and_digests(db_path: Path, *, rust_schema: bool) -> list[tuple[str, str]]:
    id_col = "id" if rust_schema else "event_id"
    conn = sqlite3.connect(db_path)
    try:
        rows = conn.execute(
            f"SELECT {id_col}, event_json FROM events ORDER BY sequence ASC"
        ).fetchall()
    finally:
        conn.close()
    return [
        (str(eid), hashlib.sha256(str(raw).encode("utf-8")).hexdigest())
        for eid, raw in rows
    ]


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="AgentCiv zero-fork community kit CLI.")
    sub = parser.add_subparsers(dest="cmd", required=True)

    p_val = sub.add_parser("validate", help="Validate a community kit template.")
    p_val.add_argument("--template", type=Path, required=True)

    p_inst = sub.add_parser("instantiate", help="Instantiate a community into an isolated output directory.")
    p_inst.add_argument("--template", type=Path, required=True)
    p_inst.add_argument("--out", type=Path, required=True)
    p_inst.add_argument("--host-bin", type=Path, default=None)
    p_inst.add_argument("--host-mode", choices=["rust", "python"], default="rust")
    p_inst.add_argument("--port", type=int, default=None)
    p_inst.add_argument("--no-oci", action="store_true")

    p_brand = sub.add_parser("rebrand", help="Update local branding without changing identity or grants.")
    p_brand.add_argument("--client-dir", type=Path, required=True)
    p_brand.add_argument("--profile", required=True)
    p_brand.add_argument("--mark", default=None)
    p_brand.add_argument("--title", default=None)
    p_brand.add_argument("--welcome", default=None)

    p_rec = sub.add_parser("render-recipes", help="Render native systemd/env/backup and optional OCI recipes.")
    p_rec.add_argument("--template", type=Path, required=True)
    p_rec.add_argument("--out", type=Path, required=True)
    p_rec.add_argument("--data-dir", default=None)
    p_rec.add_argument("--backup-dir", default=None)
    p_rec.add_argument("--keys-dir", default=None)
    p_rec.add_argument("--host-bin", default=None)
    p_rec.add_argument("--port", type=int, default=None)
    p_rec.add_argument("--no-oci", action="store_true")

    p_vrec = sub.add_parser("validate-recipes", help="Validate rendered native and optional OCI deployment recipes.")
    p_vrec.add_argument("--deploy-dir", type=Path, required=True)
    p_vrec.add_argument("--world-id", default=None)
    p_vrec.add_argument("--community-id", default=None)

    p_upg = sub.add_parser("upgrade", help="Upgrade/re-render an existing community preserving secrets, state, and branding.")
    p_upg.add_argument("--template", type=Path, required=True)
    p_upg.add_argument("--out", type=Path, required=True)
    p_upg.add_argument("--host-bin", type=Path, default=None)
    p_upg.add_argument("--host-mode", choices=["rust", "python"], default="rust")
    p_upg.add_argument("--overrides-json", type=Path, default=None)
    p_upg.add_argument("--apply-template-branding", action="store_true")
    p_upg.add_argument("--no-oci", action="store_true")

    args = parser.parse_args(argv)
    kit_root = Path(__file__).resolve().parent
    if args.cmd == "validate":
        data = json.loads(args.template.read_text(encoding="utf-8"))
        errs = validate_template(data, kit_root)
        print(json.dumps({"ok": not errs, "errors": errs}, indent=2))
        return 0 if not errs else 1
    if args.cmd == "instantiate":
        report = instantiate_community(
            args.template,
            args.out,
            kit_root=kit_root,
            host_bin=args.host_bin,
            port=args.port,
            host_mode=args.host_mode,
            include_oci=False if args.no_oci else None,
        )
        print(json.dumps(report, indent=2))
        return 0
    if args.cmd == "rebrand":
        updated = rebrand_community(
            args.client_dir,
            args.profile,
            mark=args.mark,
            title=args.title,
            welcome=args.welcome,
        )
        print(json.dumps(updated, indent=2))
        return 0
    if args.cmd == "render-recipes":
        rendered = render_recipes(
            args.template,
            args.out,
            kit_root=kit_root,
            data_dir=args.data_dir,
            backup_dir=args.backup_dir,
            keys_dir=args.keys_dir,
            host_bin=args.host_bin,
            listen_port=args.port,
            include_oci=False if args.no_oci else None,
        )
        print(json.dumps(rendered, indent=2))
        return 0
    if args.cmd == "validate-recipes":
        rec_errs = validate_recipes(
            args.deploy_dir,
            expected_world_id=args.world_id,
            expected_community_id=args.community_id,
        )
        print(json.dumps({"ok": not rec_errs, "errors": rec_errs}, indent=2))
        return 0 if not rec_errs else 1
    if args.cmd == "upgrade":
        pol_ov: Mapping[str, Any] | None = None
        brand_ov: Mapping[str, Any] | None = None
        dep_ov: Mapping[str, Any] | None = None
        if args.overrides_json is not None:
            ov = json.loads(args.overrides_json.read_text(encoding="utf-8"))
            if not isinstance(ov, dict) or not set(ov.keys()) <= {"policy", "branding", "deployment"}:
                raise ValueError("overrides JSON may only contain policy, branding, deployment")
            pol_ov = ov.get("policy")
            brand_ov = ov.get("branding")
            dep_ov = ov.get("deployment")
        upg_report = upgrade_community(
            args.template,
            args.out,
            kit_root=kit_root,
            host_bin=args.host_bin,
            host_mode=args.host_mode,
            policy_overrides=pol_ov,
            branding_overrides=brand_ov,
            deployment_overrides=dep_ov,
            preserve_local_branding=not args.apply_template_branding,
            include_oci=False if args.no_oci else None,
        )
        print(json.dumps(upg_report, indent=2))
        return 0
    return 1


if __name__ == "__main__":
    raise SystemExit(main())
