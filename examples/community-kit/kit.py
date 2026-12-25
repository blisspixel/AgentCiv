#!/usr/bin/env python3
"""Zero-fork community deployment validator, instantiator, launcher, and continuity helper."""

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
import urllib.error
import urllib.request
import zlib
from collections.abc import Mapping
from pathlib import Path
from typing import Any

KIT_FORMAT = "agentciv-community-kit/0.1-draft"
THEME_FORMAT = "agentciv-board-theme/0.1-draft"
PROFILES_FORMAT = "agentciv-board-profiles/0.1-draft"

_ID_RE = re.compile(r"^[a-z][a-z0-9-]{1,47}$")
_ACT_ID_RE = re.compile(r"^[a-z][a-z0-9-]{0,31}$")
_THEME_NAME_RE = re.compile(r"^[a-z][a-z0-9-]{0,63}$")
_LOGO_NAME_RE = re.compile(r"^[a-zA-Z0-9._-]{1,64}\.png$")
_PROG_RE = re.compile(r"^activities/[a-z][a-z0-9_]{1,48}\.py$")
_SENSITIVE_ENV_PARTS = ("AGENTCIV_BOARD_", "TOKEN", "BEARER", "SECRET", "CREDENTIAL")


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


def _is_rgb(value: object) -> bool:
    return (
        isinstance(value, list)
        and len(value) == 3
        and all(isinstance(c, int) and not isinstance(c, bool) and 0 <= c <= 255 for c in value)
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


def validate_template(data: object, kit_root: Path) -> list[str]:
    """Validate a community kit JSON template strictly without executing anything."""
    errors: list[str] = []
    if not isinstance(data, dict):
        return ["template root must be a JSON object"]
    expected_top = {"format", "community", "branding", "policy", "activities"}
    if set(data.keys()) != expected_top:
        errors.append("template root keys do not match agentciv-community-kit/0.1-draft")
        return errors
    if data["format"] != KIT_FORMAT:
        errors.append(f"format must be {KIT_FORMAT}")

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
        if not _clean_single_line(comm["world_id"], 128):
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
                rgba = brand["logo_rgba"]
                if (
                    not isinstance(rgba, list)
                    or len(rgba) != 4
                    or not all(isinstance(v, int) and not isinstance(v, bool) and 0 <= v <= 255 for v in rgba)
                ):
                    errors.append("branding.logo_rgba must be 4 integers 0..255")
            if "theme_name" in brand:
                tn = brand["theme_name"]
                if not isinstance(tn, str) or _THEME_NAME_RE.fullmatch(tn) is None:
                    errors.append("branding.theme_name is invalid")
            if "theme" in brand:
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
            if not isinstance(ret, int) or isinstance(ret, bool) or ret < 60:
                errors.append("policy.retention_seconds invalid")
            if not isinstance(pay, int) or isinstance(pay, bool) or not 1024 <= pay <= 1048576:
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
            elif att["enabled"] and pol["visibility"] != "addressed":
                errors.append("attachments require addressed visibility")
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
            if "charter_text" in pol and (
                not isinstance(pol["charter_text"], str) or not pol["charter_text"].strip()
            ):
                errors.append("policy.charter_text invalid")

    acts = data["activities"]
    if not isinstance(acts, list) or len(acts) > 12:
        errors.append("activities must be a list of at most 12 entries")
    else:
        seen_ids: set[str] = set()
        resolved_kit = kit_root.resolve()
        for entry in acts:
            if not isinstance(entry, dict) or set(entry.keys()) != {
                "id",
                "name",
                "description",
                "launch",
                "local_program",
                "separate_scope",
            }:
                errors.append("activity entry keys invalid")
                continue
            aid = entry["id"]
            if not isinstance(aid, str) or _ACT_ID_RE.fullmatch(aid) is None or aid in seen_ids:
                errors.append(f"activity id invalid or duplicate: {aid!r}")
                continue
            seen_ids.add(aid)
            if not _clean_single_line(entry["name"], 56) or not _clean_single_line(entry["description"], 240):
                errors.append(f"activity labels invalid for {aid}")
            if entry["launch"] not in {"local", "tunnel", "tool"}:
                errors.append(f"activity launch invalid for {aid}")
            prog = entry["local_program"]
            if not isinstance(prog, str) or _PROG_RE.fullmatch(prog) is None:
                errors.append(f"activity local_program invalid for {aid}")
                continue
            target = (kit_root / prog).resolve()
            if not target.is_relative_to(resolved_kit) or not target.is_file():
                errors.append(f"activity local_program missing under kit root for {aid}")
            if not _clean_single_line(entry["separate_scope"], 128):
                errors.append(f"activity separate_scope invalid for {aid}")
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


def instantiate_community(
    template_path: Path,
    out_root: Path,
    *,
    kit_root: Path,
    host_bin: Path | None = None,
    port: int | None = None,
    host_mode: str = "rust",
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
    for folder in (server_dir, client_dir, snapshots_dir):
        folder.mkdir(parents=True, exist_ok=True)

    charter_path: Path | None = None
    if "charter_text" in policy:
        charter_path = server_dir / "charter.md"
        charter_path.write_text(str(policy["charter_text"]) + "\n", encoding="utf-8")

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
        config_path.write_text(json.dumps(cfg_data, indent=2) + "\n", encoding="utf-8")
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
            cfile.write_text(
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
                encoding="utf-8",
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
        config_path.write_text(json.dumps(host_doc, indent=2) + "\n", encoding="utf-8")
        readiness = {"ok": True, "config_path": str(config_path), "world_id": str(comm["world_id"])}
    else:
        raise ValueError(f"unsupported host_mode: {host_mode}")

    # Populate visitor client_state independently from server_state (never copy operator credentials).
    visitor_files: list[dict[str, str]] = []
    for i, entry in enumerate(client_entries, start=1):
        src = Path(str(entry["client_file"]))
        dst_name = f"member-{i:02d}.json"
        dst = client_dir / dst_name
        shutil.copyfile(src, dst)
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

    branding_entry: dict[str, Any] = {
        "mark": str(brand["mark"]),
        "title": str(brand["title"]),
        "welcome": str(brand["welcome"]),
        "require_pq_tls": bool(brand["require_pq_tls"]),
    }
    if "logo_file" in brand:
        logo_rel = str(brand["logo_file"])
        rgba_list = brand.get("logo_rgba", [220, 180, 90, 255])
        rgba_tuple = (int(rgba_list[0]), int(rgba_list[1]), int(rgba_list[2]), int(rgba_list[3]))
        write_stripped_rgba_png(client_dir / logo_rel, 16, 16, rgba_tuple)
        branding_entry["logo_file"] = logo_rel
    if "theme_name" in brand and "theme" in brand:
        t_name = str(brand["theme_name"])
        theme_doc = build_theme_document(t_name, brand["theme"])
        theme_dir = client_dir / "themes"
        theme_dir.mkdir(parents=True, exist_ok=True)
        (theme_dir / f"{t_name}.json").write_text(json.dumps(theme_doc, indent=2) + "\n", encoding="utf-8")
        branding_entry["theme"] = t_name
        (client_dir / "desktop-settings.json").write_text(
            json.dumps({"theme": t_name, "percent": 100}) + "\n",
            encoding="utf-8",
        )

    (client_dir / "desktop-servers.json").write_text(
        json.dumps({profile_name: branding_entry}, indent=2) + "\n",
        encoding="utf-8",
    )

    primary_binding = identity_tag(origin, str(comm["world_id"]), str(visitor_files[0]["principal"]))
    launchers = []
    for entry in acts:
        prog_abs = (kit_root / str(entry["local_program"])).resolve()
        launchers.append(
            {
                "binding": primary_binding,
                "origin": origin,
                "world": str(comm["world_id"]),
                "principal": str(visitor_files[0]["principal"]),
                "id": str(entry["id"]),
                "launch": str(entry["launch"]),
                "program": str(prog_abs),
                "separate_scope": str(entry["separate_scope"]),
            }
        )
    (client_dir / "activity-launchers.json").write_text(
        json.dumps(launchers, indent=2) + "\n",
        encoding="utf-8",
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
        "visitors": visitor_files,
        "primary_binding": primary_binding,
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

    p_brand = sub.add_parser("rebrand", help="Update local branding without changing identity or grants.")
    p_brand.add_argument("--client-dir", type=Path, required=True)
    p_brand.add_argument("--profile", required=True)
    p_brand.add_argument("--mark", default=None)
    p_brand.add_argument("--title", default=None)
    p_brand.add_argument("--welcome", default=None)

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
    return 1


if __name__ == "__main__":
    raise SystemExit(main())
