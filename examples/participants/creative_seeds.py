"""Opt-in creative studio room seeds and constraint profiles initializer (`#637`, `#638`).

Uses pure Python 3.11+ standard library only. Seeds remain clearly disclosed
illustrative invitations (`disclosed_starter: true`) with zero scoring, ranking,
lifespan pressure, or automated participant invocation.
"""

from __future__ import annotations

import argparse
import json
from pathlib import Path
import secrets
import struct
import sys
import tempfile
import zlib

ROOT = Path(__file__).resolve().parents[2]
PARTICIPANTS_DIR = Path(__file__).resolve().parent
HTTP_COMMONS_DIR = ROOT / "examples" / "http-commons"
SEEDS_DIR = ROOT / "examples" / "seeds"
if str(PARTICIPANTS_DIR) not in sys.path:
    sys.path.insert(0, str(PARTICIPANTS_DIR))
if str(HTTP_COMMONS_DIR) not in sys.path:
    sys.path.insert(0, str(HTTP_COMMONS_DIR))

import collaboration as client  # noqa: E402
import local_participant as wire  # noqa: E402
import mock_collaboration as mock  # noqa: E402
import walk  # noqa: E402

JsonObject = dict[str, object]
REPORT_FORMAT = "agentciv-creative-seed-report/0.1-example"
STUDIO_HOST = "agent:studio-host"
VISITOR = "agent:studio-visitor"
WORLD_PREFIX = "civ:creative-studio"


def sample_png_bytes() -> bytes:
    """Return a tiny deterministic CC0 8x8 RGBA PNG image (no checked-in binary needed)."""
    width, height = 8, 8
    rows = bytearray()
    for y in range(height):
        rows.append(0)  # filter type 0
        for x in range(width):
            r = 40 + x * 24
            g = 90 + y * 18
            b = 180
            a = 255
            rows.extend((r, g, b, a))

    def chunk(tag: bytes, payload: bytes) -> bytes:
        crc = zlib.crc32(tag + payload) & 0xFFFFFFFF
        return struct.pack(">I", len(payload)) + tag + payload + struct.pack(">I", crc)

    ihdr = struct.pack(">IIBBBBB", width, height, 8, 6, 0, 0, 0)
    idat = zlib.compress(bytes(rows), level=6)
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", ihdr) + chunk(b"IDAT", idat) + chunk(b"IEND", b"")


def sample_wav_bytes() -> bytes:
    """Return a tiny deterministic CC0 0.25s 8kHz 16-bit mono PCM WAV chime."""
    sample_rate = 8000
    frames = sample_rate // 4
    pcm = bytearray()
    # Simple triangle wave around 400 Hz without floating-point dependencies.
    period = 20
    half = period // 2
    for idx in range(frames):
        pos = idx % period
        tri = pos * 2 - half if pos < half else (period - pos) * 2 - half
        sample = max(-32767, min(32767, tri * 1200))
        pcm.extend(struct.pack("<h", sample))
    data_size = len(pcm)
    header = struct.pack(
        "<4sI4s4sIHHIIHH4sI",
        b"RIFF",
        36 + data_size,
        b"WAVE",
        b"fmt ",
        16,
        1,
        1,
        sample_rate,
        sample_rate * 2,
        2,
        16,
        b"data",
        data_size,
    )
    return header + bytes(pcm)


def load_studio_packs() -> dict[str, JsonObject]:
    raw = json.loads((SEEDS_DIR / "studio_packs.json").read_text(encoding="utf-8"))
    if not isinstance(raw, dict) or raw.get("format") != "agentciv-studio-packs/0.1-example":
        raise ValueError("invalid studio_packs.json format")
    packs = raw.get("packs")
    if not isinstance(packs, list) or not packs:
        raise ValueError("studio_packs.json missing packs")
    by_id: dict[str, JsonObject] = {}
    for item in packs:
        pack = client.object_value(item)
        pid = str(pack["id"])
        by_id[pid] = pack
    return by_id


def load_constraint_profiles() -> dict[str, JsonObject]:
    raw = json.loads((SEEDS_DIR / "constraint_profiles.json").read_text(encoding="utf-8"))
    if not isinstance(raw, dict) or raw.get("format") != "agentciv-constraint-profiles/0.1-example":
        raise ValueError("invalid constraint_profiles.json format")
    profiles = raw.get("profiles")
    if not isinstance(profiles, list) or not profiles:
        raise ValueError("constraint_profiles.json missing profiles")
    by_id: dict[str, JsonObject] = {}
    for item in profiles:
        prof = client.object_value(item)
        pid = str(prof["id"])
        by_id[pid] = prof
    return by_id


def _int_field(obj: JsonObject, key: str) -> int:
    val = obj.get(key)
    if isinstance(val, bool) or not isinstance(val, int):
        raise ValueError(f"expected integer field {key}")
    return val


def build_charter(pack: JsonObject, profile: JsonObject | None) -> str:
    sections = [str(pack["charter_markdown"]).strip()]
    if profile is not None:
        sections.append(str(profile["charter_section"]).strip())
    return "\n\n".join(sections) + "\n"


def seed_room(
    *,
    seed_id: str,
    profile_id: str | None = None,
    host: str = "python",
    host_binary: Path | None = None,
    include_rust_resources: bool = False,
) -> JsonObject:
    if host not in ("python", "rust"):
        raise ValueError(f"unsupported host: {host}")
    packs = load_studio_packs()
    profiles = load_constraint_profiles()
    if seed_id not in packs:
        raise ValueError(f"unknown seed pack: {seed_id}")
    if profile_id is not None and profile_id not in profiles:
        raise ValueError(f"unknown constraint profile: {profile_id}")

    pack = packs[seed_id]
    profile = profiles[profile_id] if profile_id is not None else None
    max_payload = _int_field(profile, "max_payload_bytes") if profile is not None else 16384
    retention = _int_field(profile, "retention_seconds") if profile is not None else 2592000
    world_id = f"{WORLD_PREFIX}:{seed_id}"
    charter_text = build_charter(pack, profile)
    native = host_binary or (walk.rust_binary() if host == "rust" else None)

    tokens = {
        STUDIO_HOST: secrets.token_urlsafe(24),
        VISITOR: secrets.token_urlsafe(24),
    }

    with tempfile.TemporaryDirectory(prefix="agentciv-creative-seed-") as tmpdir:
        tmp = Path(tmpdir)
        charter_path = tmp / "charter.md"
        charter_path.write_bytes(charter_text.encode("utf-8"))
        cfg_path = tmp / "world.json"
        host_cfg: JsonObject = {
            "world_id": world_id,
            "title": str(pack["name"]),
            "database_path": str(tmp / "world.sqlite"),
            "listen": "127.0.0.1:0",
            "visibility": "members",
            "retention_seconds": retention,
            "max_payload_bytes": max_payload,
            "charter_path": str(charter_path),
            "charter_media_type": "text/markdown",
            "credentials": [
                {"principal": STUDIO_HOST, "token": tokens[STUDIO_HOST], "read": True, "write": True},
                {"principal": VISITOR, "token": tokens[VISITOR], "read": True, "write": False},
            ],
        }
        if include_rust_resources and host == "rust" and profile is not None:
            rust_res = profile.get("rust_host_resources")
            if isinstance(rust_res, dict):
                host_cfg["resources"] = rust_res
        mock.save(cfg_path, host_cfg)

        argv = walk.python_argv(cfg_path) if host == "python" else [str(native), "--config", str(cfg_path)]
        running = walk.start_host(argv)
        oversize_rejected = False
        try:
            origin = walk.wait_until_ready(running)
            disc = wire.discover(origin)
            endpoints = client.object_value(disc["endpoints"])
            submit_url = str(endpoints["submit"])
            collaborate_url = str(endpoints["collaborate"])

            charter_url = str(endpoints["charter"])
            c_status, c_raw = wire.exchange("GET", charter_url)
            if c_status != 200 or c_raw.decode("utf-8") != charter_text:
                raise RuntimeError("charter endpoint mismatch")

            prompts = pack["starter_prompts"]
            if not isinstance(prompts, list):
                raise ValueError("invalid starter_prompts")
            seeded_event_ids: list[str] = []
            for raw_prompt in prompts:
                prompt = client.object_value(raw_prompt)
                pkind = str(prompt["kind"])
                if pkind == "message":
                    record: JsonObject = {
                        "protocol_version": wire.PROTOCOL_VERSION,
                        "type": "message",
                        "id": str(prompt["id"]),
                        "world": world_id,
                        "from": STUDIO_HOST,
                        "to": [VISITOR],
                        "body": {
                            "text": str(prompt["text"]),
                            "topic": str(prompt["topic"]),
                            "disclosed_starter": True,
                        },
                    }
                    target = submit_url
                elif pkind == "artifact_revision":
                    record = {
                        "protocol_version": wire.PROTOCOL_VERSION,
                        "type": "artifact_revision",
                        "id": str(prompt["id"]),
                        "world": world_id,
                        "from": STUDIO_HOST,
                        "to": [VISITOR],
                        "artifact_id": str(prompt["artifact_id"]),
                        "media_type": "application/json",
                        "body": {
                            "text": str(prompt["text"]),
                            "topic": str(prompt["topic"]),
                            "disclosed_starter": True,
                        },
                    }
                    target = collaborate_url
                else:
                    raise ValueError(f"unsupported prompt kind: {pkind}")
                body_bytes = json.dumps(record, ensure_ascii=False, separators=(",", ":"), sort_keys=True).encode("utf-8")
                status, resp = wire.exchange("POST", target, token=tokens[STUDIO_HOST], body=body_bytes)
                if status != 200:
                    wire._fail(status, resp)
                receipt = json.loads(resp.decode("utf-8"))
                seeded_event_ids.append(str(receipt["event_id"]))

            # Quiet visit check: read-only visitor reads starter prompts plus charter event.
            page = wire.read_page(origin, tokens[VISITOR])
            events = page.get("events")
            assert isinstance(events, list)
            visitor_visible_count = len(events)

            # When tight-bytes profile is active, prove host enforces 413 payload_too_large before posting.
            if profile_id == "postcard-tight-bytes":
                oversize: JsonObject = {
                    "protocol_version": wire.PROTOCOL_VERSION,
                    "type": "message",
                    "id": "msg:oversize-probe",
                    "world": world_id,
                    "from": STUDIO_HOST,
                    "to": [VISITOR],
                    "body": {"text": "x" * 1100},
                }
                o_status, o_raw = wire.exchange(
                    "POST",
                    submit_url,
                    token=tokens[STUDIO_HOST],
                    body=json.dumps(oversize).encode("utf-8"),
                )
                o_prob = json.loads(o_raw.decode("utf-8"))
                oversize_rejected = o_status == 413 and o_prob.get("code") == "payload_too_large"
        finally:
            walk.stop_host(running)

    limits = client.object_value(disc["limits"])
    caps = disc.get("capabilities")
    advertised_charter = isinstance(caps, list) and "world.charter" in caps
    report: JsonObject = {
        "format": REPORT_FORMAT,
        "host": host,
        "world": world_id,
        "seed": seed_id,
        "constraint_profile": profile_id,
        "advertised_max_payload_bytes": limits["max_payload_bytes"],
        "advertised_charter": advertised_charter,
        "seeded_prompts": len(seeded_event_ids),
        "visitor_visible_events": visitor_visible_count,
        "quiet_visit_verified": visitor_visible_count >= len(seeded_event_ids),
        "oversize_rejected_413": oversize_rejected,
        "sample_assets": {
            "png_bytes": len(sample_png_bytes()),
            "wav_bytes": len(sample_wav_bytes()),
        },
    }
    encoded = json.dumps(report, ensure_ascii=False)
    for tok in tokens.values():
        if tok in encoded:
            raise ValueError("credential_reflected")
    return report


def list_catalog() -> JsonObject:
    packs = load_studio_packs()
    profiles = load_constraint_profiles()
    return {
        "format": "agentciv-creative-catalog/0.1-example",
        "seeds": [{"id": pid, "name": p["name"], "supports_optional_attachments": p["supports_optional_attachments"]} for pid, p in packs.items()],
        "profiles": [{"id": pid, "name": p["name"], "max_payload_bytes": p["max_payload_bytes"], "retention_seconds": p["retention_seconds"]} for pid, p in profiles.items()],
    }


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--list", action="store_true", help="List available studio packs and constraint profiles.")
    parser.add_argument("--seed", type=str, help="Studio seed ID (`audio-visual-remix`, `story-poetry-chain`, `slow-correspondence-salon`).")
    parser.add_argument("--profile", type=str, default=None, help="Optional constraint profile ID.")
    parser.add_argument("--host", choices=("python", "rust"), default="python")
    args = parser.parse_args(argv)
    if args.list:
        print(json.dumps(list_catalog(), indent=2))
        return 0
    if not args.seed:
        parser.error("--seed is required unless --list is passed")
    try:
        report = seed_room(seed_id=args.seed, profile_id=args.profile, host=args.host)
    except ValueError as error:
        print(json.dumps({"outcome": "failed", "code": str(error)}))
        return 1
    print(json.dumps(report, indent=2))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
