"""Opt-in creative studio packs and constraint profiles (#637, #638).

Static, disclosed starter material built only on existing HTTP Commons
constructs: room charters, the activities catalog, attachments, and host
limits. Nothing here changes the wire protocol, scores anyone, or posts on a
participant's behalf. The CLI inspects and validates packs, writes a local
seed bundle for a loopback host, and checks a loopback host's discovery
against the chosen settings.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import re
import struct
import sys
import urllib.error
import urllib.parse
import urllib.request
import zlib
from dataclasses import dataclass
from pathlib import Path
from typing import Any, Sequence

PACK_DIR = Path(__file__).resolve().parent
DEFAULT_CATALOG = PACK_DIR / "packs.json"
CATALOG_FORMAT = "agentciv-studio-packs/0.1-example"
DISCOVERY_PATH = "/.well-known/agentciv"
LOOPBACK_HOSTS = frozenset({"127.0.0.1", "localhost", "::1", "[::1]"})
CHARTER_MAX_BYTES = 65536
MIN_PAYLOAD_BYTES = 1024
ID_PATTERN = re.compile(r"^[a-z][a-z0-9-]{0,31}$")
LAUNCH_KINDS = frozenset({"local", "tunnel", "tool"})
MEDIA_TYPES = frozenset({"image/png", "audio/wav", "audio/mpeg"})
ENFORCEMENT = frozenset({"host", "charter_only"})
SAMPLE_KINDS = frozenset({"png", "wav"})
FORBIDDEN_KEYS = frozenset(
    {
        "score", "scores", "rank", "ranking", "leaderboard", "streak", "deadline",
        "required_deliverable", "mortality", "lifespan", "penalty", "punishment",
    }
)
REQUIRED_PACK_KEYS = (
    "id", "name", "summary", "opt_in", "disclosed_starter_text", "quiet_reading_allowed",
    "charter_file", "attachments", "activities", "allowed_outcomes", "starter_examples",
)
REQUIRED_PROFILE_KEYS = (
    "id", "name", "opt_in", "quiet_reading_allowed", "constrains", "host_config",
    "enforcement", "discoverable", "charter_text", "refusal_text",
)


class StudioError(Exception):
    """A pack, profile, or request that is refused with a plain explanation."""


@dataclass(frozen=True)
class Check:
    """One verification result: status is ok, mismatch, or unverifiable."""

    name: str
    status: str
    detail: str


def load_catalog(path: Path = DEFAULT_CATALOG) -> dict[str, Any]:
    """Read a catalog and refuse it unless it validates."""
    try:
        data = json.loads(path.read_text(encoding="utf-8"))
    except (OSError, ValueError) as exc:
        raise StudioError(f"cannot read catalog {path.name}: {exc}") from exc
    errors = validate_catalog(data, path.parent)
    if errors:
        raise StudioError("invalid catalog: " + "; ".join(errors))
    assert isinstance(data, dict)
    return data


def _scan_forbidden(value: object, where: str, errors: list[str]) -> None:
    if isinstance(value, dict):
        for key, child in value.items():
            if str(key).lower() in FORBIDDEN_KEYS:
                errors.append(f"{where}: forbidden key {key!r}")
            _scan_forbidden(child, f"{where}.{key}", errors)
    elif isinstance(value, list):
        for index, child in enumerate(value):
            _scan_forbidden(child, f"{where}[{index}]", errors)


def _single_line(value: object) -> bool:
    return isinstance(value, str) and bool(value.strip()) and "\n" not in value and "\r" not in value


def validate_activity(entry: object) -> list[str]:
    """Check one activities-catalog entry against docs/ACTIVITIES.md."""
    if not isinstance(entry, dict):
        return ["activity must be an object"]
    errors: list[str] = []
    ident = entry.get("id")
    if not isinstance(ident, str) or not ID_PATTERN.match(ident):
        errors.append("activity id must be lowercase, up to 32 characters")
    for key in ("name", "description"):
        if not _single_line(entry.get(key)):
            errors.append(f"activity {key} must be single-line text")
    if entry.get("launch") not in LAUNCH_KINDS:
        errors.append("activity launch must be local, tunnel, or tool")
    if set(entry) - {"id", "name", "description", "launch"}:
        errors.append("activity has unknown fields")
    return errors


def _validate_pack(pack: object, base: Path) -> list[str]:
    if not isinstance(pack, dict):
        return ["pack must be an object"]
    label = f"pack {pack.get('id', '?')}"
    errors = [f"{label}: missing {key}" for key in REQUIRED_PACK_KEYS if key not in pack]
    if errors:
        return errors
    if not isinstance(pack["id"], str) or not ID_PATTERN.match(pack["id"]):
        errors.append(f"{label}: bad id")
    for flag in ("opt_in", "disclosed_starter_text", "quiet_reading_allowed"):
        if pack[flag] is not True:
            errors.append(f"{label}: {flag} must be true")
    charter = base / str(pack["charter_file"])
    if not charter.is_file() or not 1 <= charter.stat().st_size <= CHARTER_MAX_BYTES:
        errors.append(f"{label}: charter file missing or outside 1 to {CHARTER_MAX_BYTES} bytes")
    attachments = pack["attachments"]
    if not isinstance(attachments, dict) or set(attachments.get("media_types", [])) - MEDIA_TYPES:
        errors.append(f"{label}: attachments use unsupported media types")
    elif attachments.get("text_fallback") is not True:
        errors.append(f"{label}: text_fallback must be true")
    acts = pack["activities"]
    if not isinstance(acts, list) or not 1 <= len(acts) <= 12:
        errors.append(f"{label}: activities need 1 to 12 entries")
    else:
        for act in acts:
            errors.extend(f"{label}: {e}" for e in validate_activity(act))
    outcomes = pack["allowed_outcomes"]
    if not isinstance(outcomes, list) or "read_quietly" not in outcomes or "decline" not in outcomes:
        errors.append(f"{label}: allowed_outcomes must include decline and read_quietly")
    examples = pack["starter_examples"]
    if not isinstance(examples, list) or not 1 <= len(examples) <= 5:
        errors.append(f"{label}: 1 to 5 starter examples required")
    else:
        for example in examples:
            if not isinstance(example, dict) or example.get("disclosed_example") is not True:
                errors.append(f"{label}: every starter example must be disclosed_example true")
            elif example.get("sample") not in SAMPLE_KINDS | {None}:
                errors.append(f"{label}: unknown sample kind")
            elif not _single_line(example.get("text")):
                errors.append(f"{label}: example text must be single-line")
    return errors


def _validate_profile(profile: object) -> list[str]:
    if not isinstance(profile, dict):
        return ["profile must be an object"]
    label = f"profile {profile.get('id', '?')}"
    errors = [f"{label}: missing {key}" for key in REQUIRED_PROFILE_KEYS if key not in profile]
    if errors:
        return errors
    for flag in ("opt_in", "quiet_reading_allowed"):
        if profile[flag] is not True:
            errors.append(f"{label}: {flag} must be true")
    if profile["enforcement"] not in ENFORCEMENT:
        errors.append(f"{label}: enforcement must be host or charter_only")
    host_config = profile["host_config"]
    if not isinstance(host_config, dict):
        errors.append(f"{label}: host_config must be an object")
        return errors
    if profile["enforcement"] == "host" and not host_config:
        errors.append(f"{label}: host enforcement needs host_config")
    if profile["enforcement"] == "charter_only" and host_config:
        errors.append(f"{label}: charter_only profiles must not claim host_config")
    payload = host_config.get("max_payload_bytes")
    if payload is not None and (
        not isinstance(payload, int) or isinstance(payload, bool) or payload < MIN_PAYLOAD_BYTES
    ):
        errors.append(f"{label}: max_payload_bytes must be an integer of at least {MIN_PAYLOAD_BYTES}")
    for key in ("charter_text", "refusal_text"):
        if not _single_line(profile[key]):
            errors.append(f"{label}: {key} must be single-line text")
    return errors


def validate_catalog(data: object, base: Path = PACK_DIR) -> list[str]:
    """Return every problem found, or an empty list when the catalog is sound."""
    if not isinstance(data, dict):
        return ["catalog must be an object"]
    errors: list[str] = []
    if data.get("format") != CATALOG_FORMAT:
        errors.append("unknown catalog format")
    packs = data.get("packs")
    profiles = data.get("constraint_profiles")
    if not isinstance(packs, list) or not packs:
        errors.append("packs must be a non-empty list")
        packs = []
    if not isinstance(profiles, list) or not profiles:
        errors.append("constraint_profiles must be a non-empty list")
        profiles = []
    _scan_forbidden(data, "catalog", errors)
    for pack in packs:
        errors.extend(_validate_pack(pack, base))
    for profile in profiles:
        errors.extend(_validate_profile(profile))
    ids = [p.get("id") for p in packs + profiles if isinstance(p, dict)]
    if len(ids) != len(set(ids)):
        errors.append("ids must be unique across packs and profiles")
    return errors


def _find(items: Sequence[dict[str, Any]], ident: str, kind: str) -> dict[str, Any]:
    for item in items:
        if item["id"] == ident:
            return item
    known = ", ".join(sorted(item["id"] for item in items))
    raise StudioError(f"unknown {kind} {ident!r}; known: {known}")


def get_pack(catalog: dict[str, Any], ident: str) -> dict[str, Any]:
    return _find(catalog["packs"], ident, "pack")


def get_profile(catalog: dict[str, Any], ident: str) -> dict[str, Any]:
    return _find(catalog["constraint_profiles"], ident, "profile")


def render_charter(
    catalog: dict[str, Any],
    pack_id: str,
    profile_ids: Sequence[str] = (),
    room_name: str = "Studio room",
    base: Path = PACK_DIR,
) -> bytes:
    """Render the charter: pack template plus a plain disclosure for each profile."""
    if not _single_line(room_name):
        raise StudioError("room name must be single-line text")
    pack = get_pack(catalog, pack_id)
    text = (base / pack["charter_file"]).read_text(encoding="utf-8").replace("{room_name}", room_name)
    if profile_ids:
        text += "\n## Room settings\n\n"
        for ident in profile_ids:
            profile = get_profile(catalog, ident)
            text += f"- {profile['name']}: {profile['charter_text']}\n"
    data: bytes = text.encode("utf-8")
    if not 1 <= len(data) <= CHARTER_MAX_BYTES:
        raise StudioError("rendered charter is outside 1 to 65536 bytes")
    return data


def merge_host_config(catalog: dict[str, Any], profile_ids: Sequence[str]) -> dict[str, Any]:
    """Combine the host settings of the chosen profiles, refusing disagreement."""
    merged: dict[str, Any] = {}
    for ident in profile_ids:
        for key, value in get_profile(catalog, ident)["host_config"].items():
            if key in merged and merged[key] != value:
                raise StudioError(f"profiles disagree about {key}; choose one")
            merged[key] = value
    return merged


def make_sample_png() -> bytes:
    """A deterministic 16x16 generated PNG, created in code and free to reuse."""
    rows = b"".join(
        b"\x00" + b"".join(bytes((16 * x, 16 * y, 128)) for x in range(16)) for y in range(16)
    )

    def chunk(tag: bytes, body: bytes) -> bytes:
        crc = zlib.crc32(tag + body) & 0xFFFFFFFF
        return struct.pack(">I", len(body)) + tag + body + struct.pack(">I", crc)

    header = struct.pack(">IIBBBBB", 16, 16, 8, 2, 0, 0, 0)
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", header) + chunk(b"IDAT", zlib.compress(rows)) + chunk(b"IEND", b"")


def make_sample_wav() -> bytes:
    """A deterministic half-second generated 8-bit mono WAV motif."""
    rate = 8000
    frames = bytes(128 + (60 if (i // (rate // 440 // 2 or 1)) % 2 else -60) for i in range(rate // 2))
    header = b"RIFF" + struct.pack("<I", 36 + len(frames)) + b"WAVEfmt "
    header += struct.pack("<IHHIIHH", 16, 1, 1, rate, rate, 1, 8) + b"data" + struct.pack("<I", len(frames))
    return header + frames


def build_seed(
    catalog: dict[str, Any],
    pack_id: str,
    profile_ids: Sequence[str],
    opted_in: Sequence[str],
    room_name: str,
    base_config: dict[str, Any] | None = None,
    base: Path = PACK_DIR,
) -> dict[str, Any]:
    """Return the files of a seed bundle. Refuses unless every choice was opted in."""
    chosen = [pack_id, *profile_ids]
    missing = [ident for ident in chosen if ident not in opted_in]
    if missing:
        raise StudioError(
            "not opted in: " + ", ".join(missing) + ". Nothing was written. "
            "Pass each pack and profile you want with --opt-in; declining needs no action."
        )
    pack = get_pack(catalog, pack_id)
    charter = render_charter(catalog, pack_id, profile_ids, room_name, base)
    config: dict[str, Any] = dict(base_config or {})
    for key, value in merge_host_config(catalog, profile_ids).items():
        if isinstance(value, dict) and isinstance(config.get(key), dict):
            config[key] = {**config[key], **value}
        else:
            config[key] = value
    config["charter_path"] = "charter.md"
    config["activities"] = pack["activities"]
    return {
        "charter.md": charter,
        "host-config.json": (json.dumps(config, indent=2, sort_keys=True) + "\n").encode("utf-8"),
        "expected.json": (
            json.dumps(expected_discovery(catalog, pack_id, profile_ids, charter), indent=2, sort_keys=True)
            + "\n"
        ).encode("utf-8"),
        "disclosure.txt": disclosure_text(catalog, pack_id, profile_ids).encode("utf-8"),
    }


def write_seed(files: dict[str, bytes], out: Path, with_samples: bool = False) -> list[Path]:
    """Write a seed bundle, refusing to overwrite an existing file."""
    out.mkdir(parents=True, exist_ok=True)
    if with_samples:
        files = {**files, "sample.png": make_sample_png(), "sample.wav": make_sample_wav()}
    for name in files:
        if (out / name).exists():
            raise StudioError(f"{name} already exists in {out}; nothing was written")
    written = []
    for name, data in files.items():
        (out / name).write_bytes(data)
        written.append(out / name)
    return written


def disclosure_text(catalog: dict[str, Any], pack_id: str, profile_ids: Sequence[str]) -> str:
    """Plain-language list of everything active, for an operator to show visitors."""
    pack = get_pack(catalog, pack_id)
    lines = [f"Pack: {pack['name']} (starter text, opt-in, no scores or required deliverables)"]
    for ident in profile_ids:
        profile = get_profile(catalog, ident)
        lines.append(f"Setting: {profile['name']} [{profile['enforcement']}]. {profile['charter_text']}")
        lines.append(f"If declined or exceeded: {profile['refusal_text']}")
    return "\n".join(lines) + "\n"


def expected_discovery(
    catalog: dict[str, Any], pack_id: str, profile_ids: Sequence[str], charter: bytes
) -> dict[str, Any]:
    """What discovery should show for the chosen seed."""
    pack = get_pack(catalog, pack_id)
    config = merge_host_config(catalog, profile_ids)
    expected: dict[str, Any] = {
        "charter_sha256": hashlib.sha256(charter).hexdigest(),
        "activity_ids": sorted(a["id"] for a in pack["activities"]),
        "unverifiable": sorted(
            p for p in profile_ids if get_profile(catalog, p)["enforcement"] == "charter_only"
        ),
    }
    if "max_payload_bytes" in config:
        expected["max_payload_bytes"] = config["max_payload_bytes"]
    if "attachments" in config:
        expected["max_file_bytes"] = config["attachments"]["max_file_bytes"]
    return expected


def verify_discovery(discovery: dict[str, Any], expected: dict[str, Any]) -> list[Check]:
    """Compare a discovery document with the expected seed, never guessing."""
    checks: list[Check] = []

    def compare(name: str, actual: object, wanted: object) -> None:
        if actual == wanted:
            checks.append(Check(name, "ok", f"{wanted}"))
        else:
            checks.append(Check(name, "mismatch", f"expected {wanted}, host reports {actual}"))

    charter = discovery.get("charter")
    compare("charter", charter.get("sha256") if isinstance(charter, dict) else None, expected["charter_sha256"])
    activities = discovery.get("activities")
    ids = sorted(str(a.get("id")) for a in activities if isinstance(a, dict)) if isinstance(activities, list) else []
    compare("activities", ids, expected["activity_ids"])
    limits = discovery.get("limits")
    if "max_payload_bytes" in expected:
        compare(
            "max_payload_bytes",
            limits.get("max_payload_bytes") if isinstance(limits, dict) else None,
            expected["max_payload_bytes"],
        )
    if "max_file_bytes" in expected:
        att = discovery.get("attachments")
        compare(
            "attachments.max_file_bytes",
            att.get("max_file_bytes") if isinstance(att, dict) else None,
            expected["max_file_bytes"],
        )
    for ident in expected["unverifiable"]:
        checks.append(Check(ident, "unverifiable", "charter-only setting; the host does not report it"))
    return checks


def fetch_discovery(url: str, timeout: float = 5.0) -> dict[str, Any]:
    """Fetch discovery from a loopback host only."""
    parsed = urllib.parse.urlparse(url)
    if parsed.scheme not in ("http", "https") or parsed.hostname is None:
        raise StudioError("url must be http or https with a host")
    if parsed.hostname not in LOOPBACK_HOSTS and f"[{parsed.hostname}]" not in LOOPBACK_HOSTS:
        raise StudioError("verify only contacts a loopback host; this one is not")
    target = urllib.parse.urlunparse((parsed.scheme, parsed.netloc, DISCOVERY_PATH, "", "", ""))
    try:
        with urllib.request.urlopen(target, timeout=timeout) as response:  # noqa: S310
            data = json.loads(response.read(1_048_576))
    except (urllib.error.URLError, OSError, ValueError) as exc:
        raise StudioError(f"cannot read discovery: {exc}") from exc
    if not isinstance(data, dict):
        raise StudioError("discovery is not an object")
    return data


def _cmd_list(catalog: dict[str, Any], _args: argparse.Namespace) -> int:
    for pack in catalog["packs"]:
        print(f"pack {pack['id']}: {pack['name']}")
    for profile in catalog["constraint_profiles"]:
        print(f"profile {profile['id']}: {profile['name']} [{profile['enforcement']}]")
    return 0


def _cmd_inspect(catalog: dict[str, Any], args: argparse.Namespace) -> int:
    known = {p["id"] for p in catalog["packs"]}
    item = get_pack(catalog, args.id) if args.id in known else get_profile(catalog, args.id)
    print(json.dumps(item, indent=2, sort_keys=True))
    return 0


def _cmd_validate(args: argparse.Namespace) -> int:
    path = Path(args.file) if args.file else DEFAULT_CATALOG
    try:
        data = json.loads(path.read_text(encoding="utf-8"))
    except (OSError, ValueError) as exc:
        raise StudioError(f"cannot read catalog {path.name}: {exc}") from exc
    errors = validate_catalog(data, path.parent)
    for error in errors:
        print(f"error: {error}", file=sys.stderr)
    if not errors:
        print("catalog ok")
    return 1 if errors else 0


def _cmd_seed(catalog: dict[str, Any], args: argparse.Namespace) -> int:
    base_config = None
    if args.base_config:
        loaded = json.loads(Path(args.base_config).read_text(encoding="utf-8"))
        if not isinstance(loaded, dict):
            raise StudioError("base config must be a JSON object")
        base_config = loaded
    files = build_seed(
        catalog, args.pack, args.profile, args.opt_in, args.room_name, base_config
    )
    for path in write_seed(files, Path(args.out), args.samples):
        print(f"wrote {path}")
    print(files["disclosure.txt"].decode("utf-8"), end="")
    return 0


def _cmd_verify(args: argparse.Namespace) -> int:
    expected = json.loads((Path(args.seed) / "expected.json").read_text(encoding="utf-8"))
    checks = verify_discovery(fetch_discovery(args.url), expected)
    for check in checks:
        print(f"{check.status}: {check.name}: {check.detail}")
    return 1 if any(c.status == "mismatch" for c in checks) else 0


def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(description="Opt-in creative studio packs and constraint profiles")
    parser.add_argument("--catalog", default=str(DEFAULT_CATALOG))
    sub = parser.add_subparsers(dest="command", required=True)
    sub.add_parser("list")
    inspect = sub.add_parser("inspect")
    inspect.add_argument("id")
    validate = sub.add_parser("validate")
    validate.add_argument("--file")
    seed = sub.add_parser("seed", help="write a local seed bundle; requires --opt-in")
    seed.add_argument("--pack", required=True)
    seed.add_argument("--profile", action="append", default=[])
    seed.add_argument("--opt-in", action="append", default=[], dest="opt_in")
    seed.add_argument("--room-name", default="Studio room")
    seed.add_argument("--base-config")
    seed.add_argument("--samples", action="store_true", help="also write generated sample PNG and WAV")
    seed.add_argument("--out", required=True)
    verify = sub.add_parser("verify", help="check a loopback host against a seed bundle")
    verify.add_argument("--seed", required=True)
    verify.add_argument("--url", required=True)
    return parser


def main(argv: Sequence[str] | None = None) -> int:
    args = build_parser().parse_args(argv)
    try:
        if args.command == "validate":
            return _cmd_validate(args)
        if args.command == "verify":
            return _cmd_verify(args)
        catalog = load_catalog(Path(args.catalog))
        if args.command == "list":
            return _cmd_list(catalog, args)
        if args.command == "inspect":
            return _cmd_inspect(catalog, args)
        return _cmd_seed(catalog, args)
    except StudioError as exc:
        print(f"refused: {exc}", file=sys.stderr)
        return 2


if __name__ == "__main__":
    sys.exit(main())
