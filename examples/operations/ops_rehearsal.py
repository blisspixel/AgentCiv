"""Operational readiness rehearsal helpers for self-hosted HTTP Commons (`#675`).

Exercises paired backup encryption and bounded-capacity rotation (Deliverable 2),
a loopback HTTPS reverse-proxy rehearsal without secret/body logging (Deliverable 3),
clean-install multi-format media E2E via `agentciv-host` and `agentciv-board`
including timed PCM audio rehearsal, restart no-fetch/no-autoplay verification,
authenticated proxy audio byte-ranges, and separate transport, decode/render,
and native playback receipts (Deliverable 4), plus cross-language Rust/Python
snapshot interoperability.

Intended strictly for fictional local fixtures; never embeds operator keys,
paths, quotas, or real community data.
"""

from __future__ import annotations

import argparse
import base64
from collections.abc import Sequence
from dataclasses import dataclass
import datetime
import hashlib
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import importlib.util
import io
import ipaddress
import json
import math
import os
from pathlib import Path
import socket
import ssl
import struct
import subprocess
import sys
import tarfile
import tempfile
import threading
import types
import urllib.error
import urllib.request
import wave
import zlib
from typing import Any
from cryptography import x509
from cryptography.hazmat.primitives import hashes, serialization
from cryptography.hazmat.primitives.asymmetric import ec
from cryptography.hazmat.primitives.ciphers.aead import AESGCM
from cryptography.x509.oid import NameOID

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "examples" / "http-commons"))
import walk  # noqa: E402

BACKUP_FORMAT = "agentciv-encrypted-backup/0.1-draft"
MAX_REHEARSAL_TAR_BYTES = 16 * 1024 * 1024
MAX_MANIFEST_BYTES = 64 * 1024
AUDIO_SAMPLE_RATE_HZ = 8000
AUDIO_MOMENT_SECONDS = 0.5
AUDIO_GAP_SECONDS = 0.5
AUDIO_MOMENT_FREQUENCIES_HZ: tuple[float, float, float] = (500.0, 1100.0, 1700.0)
AUDIO_TAPER_SECONDS = 0.01
JsonObject = dict[str, Any]


@dataclass(frozen=True)
class TimedAudioMoment:
    """One timed acoustic segment inside a synthetic PCM WAV fixture."""

    name: str
    start_frame: int
    end_frame: int
    frequency_hz: float | None


@dataclass(frozen=True)
class DecodedPcmWav:
    """Decoded mono 16-bit signed linear PCM RIFF/WAVE payload."""

    sample_rate_hz: int
    channels: int
    sample_width_bytes: int
    samples: tuple[int, ...]
    sha256: str
    raw_bytes_len: int
    duration_seconds: float


class DecodedPcmPlayer:
    """Deterministic frame-accurate PCM render player for rehearsal checks."""

    def __init__(self, decoded: DecodedPcmWav) -> None:
        self.decoded = decoded
        self.state = "stopped"
        self.cursor_frame = 0
        self.seek_events: list[JsonObject] = []
        self.transitions: list[str] = []

    def play(self) -> None:
        if self.state == "cancelled":
            raise ValueError("cannot start playback after cancellation")
        self.state = "playing"
        self.transitions.append("play")

    def pause(self) -> None:
        if self.state != "playing":
            raise ValueError(f"cannot pause from state {self.state}")
        self.state = "paused"
        self.transitions.append(f"pause@{self.cursor_frame}")

    def resume(self) -> None:
        if self.state != "paused":
            raise ValueError(f"cannot resume from state {self.state}")
        self.state = "playing"
        self.transitions.append(f"resume@{self.cursor_frame}")

    def seek(self, seconds: float) -> int:
        if self.state == "cancelled":
            raise ValueError("cannot seek after cancellation")
        if seconds < 0.0 or seconds > self.decoded.duration_seconds:
            raise ValueError(f"seek position {seconds}s outside 0..{self.decoded.duration_seconds}s")
        target_frame = min(len(self.decoded.samples), max(0, int(round(seconds * self.decoded.sample_rate_hz))))
        old_frame = self.cursor_frame
        self.cursor_frame = target_frame
        self.seek_events.append({
            "from_frame": old_frame,
            "to_frame": target_frame,
            "to_seconds": round(target_frame / self.decoded.sample_rate_hz, 4),
        })
        self.transitions.append(f"seek@{target_frame}")
        if self.state == "completed" and target_frame < len(self.decoded.samples):
            self.state = "playing"
        return target_frame

    def render_frames(self, count: int) -> list[int]:
        if count <= 0:
            raise ValueError("frame count must be positive")
        if self.state != "playing":
            return []
        end = min(len(self.decoded.samples), self.cursor_frame + count)
        chunk = list(self.decoded.samples[self.cursor_frame : end])
        self.cursor_frame = end
        if self.cursor_frame >= len(self.decoded.samples):
            self.state = "completed"
            self.transitions.append("completed")
        return chunk

    def cancel(self) -> None:
        self.state = "cancelled"
        self.transitions.append(f"cancel@{self.cursor_frame}")


def _load_python_host() -> types.ModuleType:
    path = ROOT / "implementations" / "http-commons-python" / "host.py"
    name = "agentciv_python_host_for_ops"
    existing = sys.modules.get(name)
    if existing is not None:
        return existing
    spec = importlib.util.spec_from_file_location(name, path)
    if spec is None or spec.loader is None:
        raise RuntimeError("could not load implementations/http-commons-python/host.py")
    module = importlib.util.module_from_spec(spec)
    sys.modules[name] = module
    try:
        spec.loader.exec_module(module)
    except Exception:
        sys.modules.pop(name, None)
        raise
    return module


def incompressible_bytes(length: int, *, seed: str) -> bytes:
    """Deterministic high-entropy bytes that do not meaningfully compress."""
    out = bytearray()
    counter = 0
    while len(out) < length:
        out.extend(hashlib.sha256(f"{seed}:{counter}".encode("utf-8")).digest())
        counter += 1
    return bytes(out[:length])


def _png_chunk(tag: bytes, payload: bytes) -> bytes:
    return struct.pack(">I", len(payload)) + tag + payload + struct.pack(">I", zlib.crc32(tag + payload) & 0xFFFFFFFF)


def make_rgba_png(width: int, height: int, *, seed: str = "sketch", extra_text_chunk: str | None = None) -> bytes:
    """Build a valid 8-bit RGBA PNG, optionally carrying an unstripped tEXt chunk."""
    pixels = incompressible_bytes(width * height * 4, seed=seed)
    scanlines = bytearray()
    row_bytes = width * 4
    for y in range(height):
        scanlines.append(0)
        scanlines.extend(pixels[y * row_bytes : (y + 1) * row_bytes])
    ihdr = struct.pack(">IIBBBBB", width, height, 8, 6, 0, 0, 0)
    parts = [b"\x89PNG\r\n\x1a\n", _png_chunk(b"IHDR", ihdr)]
    if extra_text_chunk is not None:
        parts.append(_png_chunk(b"tEXt", b"Comment\x00" + extra_text_chunk.encode("utf-8")))
    parts.append(_png_chunk(b"IDAT", zlib.compress(bytes(scanlines), level=6)))
    parts.append(_png_chunk(b"IEND", b""))
    return b"".join(parts)


def _encode_pcm_wav(samples: Sequence[int], *, sample_rate: int = AUDIO_SAMPLE_RATE_HZ) -> bytes:
    """Encode mono signed 16-bit PCM samples as a canonical RIFF/WAVE payload."""
    if sample_rate <= 0:
        raise ValueError("sample_rate must be positive")
    if not samples:
        raise ValueError("samples must not be empty")
    raw_pcm = struct.pack(f"<{len(samples)}h", *samples)
    buf = io.BytesIO()
    with wave.open(buf, "wb") as wf:
        wf.setnchannels(1)
        wf.setsampwidth(2)
        wf.setframerate(sample_rate)
        wf.writeframes(raw_pcm)
    wav_bytes = buf.getvalue()
    if wav_bytes.startswith(b"ID3") or wav_bytes[:4] != b"RIFF" or wav_bytes[8:12] != b"WAVE":
        raise RuntimeError("encoded WAV container failed signature check")
    return wav_bytes


def _tone_burst(
    frequency_hz: float,
    frame_count: int,
    *,
    sample_rate: int,
    amplitude: int,
) -> list[int]:
    taper = min(frame_count // 4, max(1, int(round(AUDIO_TAPER_SECONDS * sample_rate))))
    out: list[int] = []
    for i in range(frame_count):
        env = 1.0
        if i < taper:
            env = (i + 1) / taper
        elif i >= frame_count - taper:
            env = (frame_count - i) / taper
        value = int(round(amplitude * env * math.sin(2.0 * math.pi * frequency_hz * i / sample_rate)))
        out.append(max(-32768, min(32767, value)))
    return out


def make_pcm_wav(samples_count: int = 800, *, sample_rate: int = 8000, seed: str = "tone") -> bytes:
    """Build a valid mono 16-bit PCM RIFF/WAVE tone fixture without external audio tools."""
    freq_offset = sum(seed.encode("utf-8")) % 400
    samples = _tone_burst(440.0 + freq_offset, samples_count, sample_rate=sample_rate, amplitude=12000)
    return _encode_pcm_wav(samples, sample_rate=sample_rate)


def make_timed_pcm_wav(
    *,
    sample_rate: int = AUDIO_SAMPLE_RATE_HZ,
    moment_seconds: float = AUDIO_MOMENT_SECONDS,
    gap_seconds: float = AUDIO_GAP_SECONDS,
    frequencies_hz: tuple[float, float, float] = AUDIO_MOMENT_FREQUENCIES_HZ,
    amplitude: int = 16000,
) -> tuple[bytes, list[TimedAudioMoment]]:
    """Generate a non-musical PCM WAV fixture with 3 distinct timed moments separated by silence."""
    moment_frames = int(round(moment_seconds * sample_rate))
    gap_frames = int(round(gap_seconds * sample_rate))
    if moment_frames <= 0 or gap_frames <= 0:
        raise ValueError("moment_seconds and gap_seconds must yield positive frame counts")

    segments: list[tuple[str, float | None, int]] = [
        ("start", frequencies_hz[0], moment_frames),
        ("silence_1", None, gap_frames),
        ("middle", frequencies_hz[1], moment_frames),
        ("silence_2", None, gap_frames),
        ("end", frequencies_hz[2], moment_frames),
    ]
    samples: list[int] = []
    moments: list[TimedAudioMoment] = []
    cursor = 0
    for name, freq, count in segments:
        if freq is None:
            samples.extend([0] * count)
        else:
            samples.extend(_tone_burst(freq, count, sample_rate=sample_rate, amplitude=amplitude))
        moments.append(TimedAudioMoment(name=name, start_frame=cursor, end_frame=cursor + count, frequency_hz=freq))
        cursor += count
    return _encode_pcm_wav(samples, sample_rate=sample_rate), moments


def goertzel_power(samples: Sequence[int], sample_rate: int, target_hz: float) -> float:
    """Compute normalized single-frequency Goertzel DFT power for decoded PCM samples."""
    n = len(samples)
    if n == 0 or sample_rate <= 0:
        return 0.0
    k = (n * target_hz) / sample_rate
    omega = (2.0 * math.pi * k) / n
    coeff = 2.0 * math.cos(omega)
    q1 = 0.0
    q2 = 0.0
    for sample in samples:
        q0 = coeff * q1 - q2 + float(sample)
        q2 = q1
        q1 = q0
    real = q1 - q2 * math.cos(omega)
    imag = q2 * math.sin(omega)
    return (real * real + imag * imag) / (n * n)


def measure_pcm_window(
    samples: Sequence[int],
    sample_rate: int = AUDIO_SAMPLE_RATE_HZ,
    candidates_hz: tuple[float, ...] = AUDIO_MOMENT_FREQUENCIES_HZ,
) -> JsonObject:
    """Measure RMS, peak, and dominant frequency in a decoded PCM sample window."""
    if not samples:
        raise ValueError("cannot measure an empty PCM window")
    rms = math.sqrt(sum(s * s for s in samples) / len(samples))
    peak = max(abs(s) for s in samples)
    powers = {freq: goertzel_power(samples, sample_rate, freq) for freq in candidates_hz}
    ranked = sorted(powers.items(), key=lambda item: item[1], reverse=True)
    dominant_hz: float | None = None
    if rms >= 500.0 and ranked:
        top_freq, top_power = ranked[0]
        second_power = ranked[1][1] if len(ranked) > 1 else 0.0
        if top_power > 0.0 and (second_power == 0.0 or top_power >= 50.0 * second_power):
            dominant_hz = top_freq
    return {
        "frames": len(samples),
        "rms": round(rms, 2),
        "peak": peak,
        "dominant_hz": dominant_hz,
        "powers_hz": {str(int(freq)): round(power, 2) for freq, power in powers.items()},
    }


def measure_raw_pcm_slice(
    pcm_bytes: bytes,
    *,
    sample_rate: int = AUDIO_SAMPLE_RATE_HZ,
    candidates_hz: tuple[float, ...] = AUDIO_MOMENT_FREQUENCIES_HZ,
) -> JsonObject:
    """Unpack little-endian signed 16-bit PCM range bytes and measure acoustic content."""
    if not pcm_bytes or len(pcm_bytes) % 2 != 0:
        raise ValueError("raw 16-bit PCM slice must be non-empty and even-byte aligned")
    frame_count = len(pcm_bytes) // 2
    samples = struct.unpack(f"<{frame_count}h", pcm_bytes)
    return measure_pcm_window(samples, sample_rate, candidates_hz)


def decode_pcm_wav(wav_bytes: bytes, *, expected_sha256: str | None = None) -> DecodedPcmWav:
    """Decode and validate a mono 16-bit PCM RIFF/WAVE payload (refusing padded ID3 or truncation)."""
    actual_sha = hashlib.sha256(wav_bytes).hexdigest()
    if expected_sha256 is not None and actual_sha != expected_sha256:
        raise ValueError("audio_digest_mismatch")
    if wav_bytes.startswith(b"ID3") or len(wav_bytes) < 44 or wav_bytes[:4] != b"RIFF" or wav_bytes[8:12] != b"WAVE":
        raise ValueError("invalid_riff_wave_container")
    try:
        with wave.open(io.BytesIO(wav_bytes), "rb") as wf:
            channels = wf.getnchannels()
            sampwidth = wf.getsampwidth()
            sample_rate = wf.getframerate()
            nframes = wf.getnframes()
            comptype = wf.getcomptype()
            raw_pcm = wf.readframes(nframes)
    except (wave.Error, EOFError, struct.error) as err:
        raise ValueError(f"wav_decode_failed: {err}") from err
    if comptype != "NONE" or channels != 1 or sampwidth != 2 or sample_rate <= 0 or nframes <= 0:
        raise ValueError("unsupported_pcm_wav_parameters")
    expected_pcm_len = nframes * channels * sampwidth
    if len(raw_pcm) != expected_pcm_len or len(wav_bytes) != 44 + expected_pcm_len:
        raise ValueError("wav_length_or_padding_mismatch")
    samples = struct.unpack(f"<{nframes}h", raw_pcm)
    return DecodedPcmWav(
        sample_rate_hz=sample_rate,
        channels=channels,
        sample_width_bytes=sampwidth,
        samples=samples,
        sha256=actual_sha,
        raw_bytes_len=len(wav_bytes),
        duration_seconds=nframes / sample_rate,
    )


def _assert_moment_measurement(name: str, meas: JsonObject, expected_freq: float | None) -> JsonObject:
    if expected_freq is None:
        if meas["rms"] != 0.0 or meas["peak"] != 0 or meas["dominant_hz"] is not None:
            raise AssertionError(f"expected silence for {name}, got {meas}")
    else:
        if meas["dominant_hz"] != expected_freq or float(meas["rms"]) < 5000.0:
            raise AssertionError(f"expected {expected_freq} Hz for {name}, got {meas}")
    return {
        "dominant_hz": meas["dominant_hz"],
        "rms": meas["rms"],
        "peak": meas["peak"],
        "frames": meas["frames"],
        "passed": True,
    }


def exercise_audio_decode_and_render(
    wav_bytes: bytes,
    *,
    expected_sha256: str,
    moments: Sequence[TimedAudioMoment],
) -> JsonObject:
    """Decode PCM WAV, exercise play/pause-resume/seek/cancel timelines, and test negative failures."""
    decoded = decode_pcm_wav(wav_bytes, expected_sha256=expected_sha256)
    by_name = {m.name: m for m in moments}

    # Pass 1: Sequential play through start, pause/resume boundary, middle, silence_2, end.
    player = DecodedPcmPlayer(decoded)
    player.play()
    start_spec = by_name["start"]
    start_frames = player.render_frames(start_spec.end_frame - start_spec.start_frame)
    start_res = _assert_moment_measurement(
        "start",
        measure_pcm_window(start_frames, decoded.sample_rate_hz),
        start_spec.frequency_hz,
    )

    player.pause()
    paused_frame = player.cursor_frame
    assert player.render_frames(400) == [] and player.cursor_frame == paused_frame
    player.resume()

    gap1_spec = by_name["silence_1"]
    gap1_frames = player.render_frames(gap1_spec.end_frame - gap1_spec.start_frame)
    gap1_res = _assert_moment_measurement(
        "pause_resume_boundary",
        measure_pcm_window(gap1_frames, decoded.sample_rate_hz),
        None,
    )

    mid_spec = by_name["middle"]
    mid_frames = player.render_frames(mid_spec.end_frame - mid_spec.start_frame)
    mid_seq_res = _assert_moment_measurement(
        "middle",
        measure_pcm_window(mid_frames, decoded.sample_rate_hz),
        mid_spec.frequency_hz,
    )

    gap2_spec = by_name["silence_2"]
    gap2_frames = player.render_frames(gap2_spec.end_frame - gap2_spec.start_frame)
    gap2_res = _assert_moment_measurement(
        "silence_2",
        measure_pcm_window(gap2_frames, decoded.sample_rate_hz),
        None,
    )

    end_spec = by_name["end"]
    end_frames = player.render_frames(end_spec.end_frame - end_spec.start_frame)
    end_res = _assert_moment_measurement(
        "end",
        measure_pcm_window(end_frames, decoded.sample_rate_hz),
        end_spec.frequency_hz,
    )
    assert player.state == "completed"

    # Pass 2: Explicit seek jumps from mid-start directly to middle and end moments.
    seeker = DecodedPcmPlayer(decoded)
    seeker.play()
    half_start = (start_spec.end_frame - start_spec.start_frame) // 2
    partial_start = seeker.render_frames(half_start)
    _assert_moment_measurement("seek_origin_start", measure_pcm_window(partial_start, decoded.sample_rate_hz), start_spec.frequency_hz)
    seeker.seek(mid_spec.start_frame / decoded.sample_rate_hz)
    seek_mid_frames = seeker.render_frames(mid_spec.end_frame - mid_spec.start_frame)
    _assert_moment_measurement("seek_middle", measure_pcm_window(seek_mid_frames, decoded.sample_rate_hz), mid_spec.frequency_hz)
    seeker.seek(end_spec.start_frame / decoded.sample_rate_hz)
    seek_end_frames = seeker.render_frames(end_spec.end_frame - end_spec.start_frame)
    _assert_moment_measurement("seek_end", measure_pcm_window(seek_end_frames, decoded.sample_rate_hz), end_spec.frequency_hz)
    assert seeker.state == "completed"

    # Pass 3: Mid-playback cancellation discards further rendering cleanly.
    canceller = DecodedPcmPlayer(decoded)
    canceller.play()
    _assert_moment_measurement(
        "pre_cancel_start",
        measure_pcm_window(canceller.render_frames(half_start), decoded.sample_rate_hz),
        start_spec.frequency_hz,
    )
    canceller.cancel()
    assert canceller.state == "cancelled" and canceller.render_frames(400) == []

    # Negative failure checks: tampered digest, padded ID3, and truncated WAV all fail closed.
    tampered = bytearray(wav_bytes)
    tampered[-1] ^= 0x01
    tampered_refused = False
    try:
        decode_pcm_wav(bytes(tampered), expected_sha256=expected_sha256)
    except ValueError:
        tampered_refused = True

    padded_id3 = b"ID3\x03\x00\x00\x00\x00\x00\x10" + b"\x00" * 512
    padded_id3_refused = False
    try:
        decode_pcm_wav(padded_id3)
    except ValueError:
        padded_id3_refused = True

    truncated_refused = False
    try:
        decode_pcm_wav(wav_bytes[:100])
    except ValueError:
        truncated_refused = True

    assert tampered_refused and padded_id3_refused and truncated_refused

    return {
        "status": "verified",
        "decoder": "python-stdlib-wave-pcm-s16le",
        "sha256_verified_before_decode": True,
        "container_valid_riff_wave": True,
        "total_frames": len(decoded.samples),
        "sample_rate_hz": decoded.sample_rate_hz,
        "moments_verified": {
            "start": start_res,
            "pause_resume_boundary": gap1_res,
            "middle": mid_seq_res,
            "silence_2": gap2_res,
            "end": end_res,
        },
        "pause_resume_verified": True,
        "seek_verified_in_decoder": True,
        "seek_events": seeker.seek_events,
        "cancel_mid_playback_verified": True,
        "failure_handling": {
            "tampered_digest_refused": tampered_refused,
            "padded_id3_refused": padded_id3_refused,
            "truncated_wav_refused": truncated_refused,
        },
    }


def is_headless_environment() -> tuple[bool, str]:
    """Detect whether this runner is headless/CI so native sink receipts stay honest."""
    for var in ("CI", "GITHUB_ACTIONS", "AGENTCIV_HEADLESS"):
        if os.environ.get(var):
            return True, f"headless/CI environment variable {var} is set"
    if sys.platform.startswith("linux"):
        has_display = bool(os.environ.get("DISPLAY") or os.environ.get("WAYLAND_DISPLAY"))
        has_audio = bool(os.environ.get("PULSE_SERVER") or os.environ.get("PIPEWIRE_REMOTE"))
        if not has_display and not has_audio:
            return True, "Linux environment has no DISPLAY, WAYLAND_DISPLAY, PULSE_SERVER, or PIPEWIRE_REMOTE"
    return False, "interactive session detected"


def probe_native_playback(
    wav_bytes: bytes,
    *,
    desktop_bin: Path | None = None,
    enable_native_playback: bool = False,
) -> JsonObject:
    """Honest native audio playback receipt without claiming ear playback from hashes or decoding alone."""
    base: JsonObject = {
        "native_player": "agentciv-desktop (--play-audio-stdin, rodio)",
        "native_start_supported": True,
        "native_cancel_supported": True,
        "native_pause_resume_supported": False,
        "native_seek_supported": False,
        "missing_native_controls": ["pause_resume", "seek"],
        "decoder_construction_only_insufficient": True,
    }
    headless, headless_reason = is_headless_environment()
    if not enable_native_playback or headless:
        reason = headless_reason if headless else (
            "native audio sink skipped in automated rehearsal; pass --native-playback with "
            "--desktop-bin on an interactive audio host to invoke rodio"
        )
        return {
            **base,
            "status": "skipped_headless",
            "sink_invoked": False,
            "audible_output_verified": False,
            "reason": reason,
        }

    env_desktop = os.environ.get("AGENTCIV_DESKTOP_BIN")
    candidate = desktop_bin if desktop_bin is not None else (Path(env_desktop) if env_desktop else None)
    if candidate is None or not candidate.is_file():
        return {
            **base,
            "status": "unsupported",
            "sink_invoked": False,
            "audible_output_verified": False,
            "reason": "agentciv-desktop binary not supplied or not found",
        }

    proc = subprocess.run(
        [str(candidate), "--play-audio-stdin"],
        input=wav_bytes,
        capture_output=True,
        check=False,
        timeout=30,
    )
    if proc.returncode != 0:
        return {
            **base,
            "status": "unsupported",
            "sink_invoked": True,
            "returncode": proc.returncode,
            "audible_output_verified": False,
            "reason": "agentciv-desktop --play-audio-stdin exited non-zero (no usable audio sink)",
        }
    return {
        **base,
        "status": "sink_completed",
        "sink_invoked": True,
        "returncode": 0,
        "audible_output_verified": False,
        "reason": "rodio default audio sink exited 0; physical speaker output requires operator audition",
    }


def generate_backup_key(key_path: Path, backup_dir: Path) -> bytes:
    """Create a 256-bit operator-held backup key outside `backup_dir`."""
    resolved_key = key_path.resolve()
    resolved_dir = backup_dir.resolve()
    if resolved_key == resolved_dir or resolved_dir in resolved_key.parents:
        raise ValueError("operator backup key must not reside inside the backup directory")
    resolved_key.parent.mkdir(parents=True, exist_ok=True)
    key = os.urandom(32)
    fd = os.open(resolved_key, os.O_WRONLY | os.O_CREAT | os.O_EXCL | getattr(os, "O_BINARY", 0), 0o600)
    try:
        os.write(fd, key)
        os.fsync(fd)
    finally:
        os.close(fd)
    return key


def _directory_bytes(path: Path) -> int:
    total = 0
    if not path.exists():
        return 0
    for item in path.rglob("*"):
        if item.is_file() and not item.is_symlink():
            total += item.stat().st_size
    return total


def _run_cmd(args: list[str]) -> JsonObject:
    proc = subprocess.run(args, capture_output=True, text=True, check=False, timeout=120)
    if proc.returncode != 0:
        raise RuntimeError(f"command {args} failed ({proc.returncode}): {proc.stderr.strip()} {proc.stdout.strip()}")
    data = json.loads(proc.stdout)
    assert isinstance(data, dict)
    return data


def _snapshot_id(value: object) -> str:
    # Match the native host before using this label as a path component.
    if (not isinstance(value, str) or not 1 <= len(value) <= 64 or value == "." or ".." in value
            or not value.isascii() or any(not (c.isalnum() or c in "-_.") for c in value)):
        raise ValueError("invalid snapshot id")
    return value


def _extract_bundle_tar(bundle_path: Path, key: bytes, dest_dir: Path) -> Path:
    doc = json.loads(bundle_path.read_text(encoding="utf-8"))
    if doc.get("format") != BACKUP_FORMAT:
        raise ValueError("unexpected encrypted backup format")
    snap_id = _snapshot_id(doc["snapshot_id"])
    world_id = str(doc["world_id"])
    nonce = base64.b64decode(str(doc["nonce_b64"]), validate=True)
    ciphertext = base64.b64decode(str(doc["ciphertext_b64"]), validate=True)
    if hashlib.sha256(ciphertext).hexdigest() != doc.get("ciphertext_sha256"):
        raise ValueError("encrypted backup ciphertext sha256 mismatch")
    aad = json.dumps(
        {"format": BACKUP_FORMAT, "snapshot_id": snap_id, "world_id": world_id},
        sort_keys=True,
        separators=(",", ":"),
    ).encode("utf-8")
    tar_bytes = AESGCM(key).decrypt(nonce, ciphertext, aad)
    dest_dir.mkdir(parents=True, exist_ok=True)
    with tarfile.open(fileobj=io.BytesIO(tar_bytes), mode="r:") as tf:
        for member in tf.getmembers():
            rel = Path(member.name)
            if rel.is_absolute() or ".." in rel.parts or member.issym() or member.islnk():
                raise ValueError(f"refusing unsafe archive entry {member.name}")
        tf.extractall(dest_dir, filter="data")
    return dest_dir / snap_id


def _plan_tar(tf: tarfile.TarFile, snapshot: Path, snap_id: str) -> tuple[list[tuple[Path, tarfile.TarInfo]], int]:
    """Count the exact headers, padded bodies, end markers and final record before reading bodies."""
    entries: list[tuple[Path, tarfile.TarInfo]] = []
    size = 2 * tarfile.BLOCKSIZE

    def visit(path: Path, name: str) -> None:
        nonlocal size
        member = tf.gettarinfo(str(path), arcname=name)
        if member is None or not (member.isfile() or member.isdir()):
            raise ValueError("snapshot must contain only regular files and directories")
        size += len(member.tobuf(tf.format, tf.encoding, tf.errors))
        size += member.size + (-member.size % tarfile.BLOCKSIZE)
        if size + (-size % tarfile.RECORDSIZE) > MAX_REHEARSAL_TAR_BYTES:
            raise RuntimeError("backup_demo_limit: snapshot exceeds the 16 MiB rehearsal tar limit")
        entries.append((path, member))
        if member.isdir():
            for child in path.iterdir():
                visit(child, f"{name}/{child.name}")

    visit(snapshot, snap_id)
    return entries, size + (-size % tarfile.RECORDSIZE)


def encrypted_backup_and_rotate(
    snapshot_dir: Path,
    archive_dir: Path,
    key_path: Path,
    budget_bytes: int,
    *,
    keep_generations: int = 1,
    interrupt_before_finalize: bool = False,
) -> JsonObject:
    """Encrypt one verified snapshot bundle into `archive_dir` within `budget_bytes`, then prune older backups."""
    resolved_key = key_path.resolve()
    resolved_archive = archive_dir.resolve()
    if resolved_key == resolved_archive or resolved_archive in resolved_key.parents:
        raise ValueError("operator backup key must not reside inside archive_dir")
    with resolved_key.open("rb") as key_file:
        key = key_file.read(33)
    if len(key) != 32:
        raise ValueError("operator key must be 32 raw bytes")
    if keep_generations < 1:
        raise ValueError("keep_generations must be >= 1")

    resolved_archive.mkdir(parents=True, exist_ok=True)
    with (snapshot_dir / "manifest.json").open("rb") as manifest_file:
        header = manifest_file.read(MAX_MANIFEST_BYTES + 1)
    if len(header) > MAX_MANIFEST_BYTES:
        raise RuntimeError("backup_demo_limit: manifest exceeds the 64 KiB rehearsal limit")
    manifest = json.loads(header.decode("utf-8"))
    snap_id = _snapshot_id(manifest["snapshot_id"])
    world_id = str(manifest["world_id"])
    dest_file = resolved_archive / f"{snap_id}.backup.json"
    if dest_file.exists():
        raise ValueError(f"encrypted backup already exists: {dest_file}")

    existing_backups = sorted(
        (p for p in resolved_archive.glob("*.backup.json") if p.is_file()),
        key=lambda p: (p.stat().st_mtime_ns, p.name),
    )
    existing_bytes = sum(p.stat().st_size for p in existing_backups)

    nonce = os.urandom(12)

    def encode_envelope(length: int, ciphertext: bytes) -> bytes:
        return json.dumps({
            "format": BACKUP_FORMAT,
            "snapshot_id": snap_id,
            "world_id": world_id,
            "nonce_b64": base64.b64encode(nonce).decode("ascii"),
            "ciphertext_b64": base64.b64encode(ciphertext).decode("ascii"),
            "ciphertext_sha256": hashlib.sha256(ciphertext).hexdigest(),
            "uncompressed_bytes": length,
        }, indent=2).encode("utf-8") + b"\n"

    tar_buf = io.BytesIO()
    with tarfile.open(fileobj=tar_buf, mode="w:") as tf:
        entries, staging_overhead = _plan_tar(tf, snapshot_dir, snap_id)
        # The fixed-width digest and JSON are unchanged by the ciphertext.
        # Base64 adds four characters per three bytes, including the 16-byte tag.
        envelope_size = len(encode_envelope(staging_overhead, b"")) + 4 * ((staging_overhead + 16 + 2) // 3)
        projected_bytes = existing_bytes + envelope_size + staging_overhead
        if projected_bytes > budget_bytes:
            raise RuntimeError(
                f"backup_budget_exceeded: needed {projected_bytes} bytes "
                f"(existing={existing_bytes}, new={envelope_size}, staging={staging_overhead}) > budget={budget_bytes}; "
                "retaining prior known-good backups unchanged"
            )
        for path, member in entries:
            if member.isdir():
                tf.addfile(member)
            else:
                with path.open("rb") as body:
                    if os.fstat(body.fileno()).st_size != member.size:
                        raise RuntimeError("snapshot size changed after preflight")
                    tf.addfile(member, body)

    raw_tar = tar_buf.getvalue()
    if len(raw_tar) != staging_overhead:
        raise RuntimeError("backup tar size differs from preflight")
    aad = json.dumps(
        {"format": BACKUP_FORMAT, "snapshot_id": snap_id, "world_id": world_id},
        sort_keys=True,
        separators=(",", ":"),
    ).encode("utf-8")
    ciphertext = AESGCM(key).encrypt(nonce, raw_tar, aad)
    envelope = encode_envelope(len(raw_tar), ciphertext)
    if len(envelope) != envelope_size:
        raise RuntimeError("backup envelope size differs from preflight")

    staging_file = resolved_archive / f".staging-{snap_id}-{os.getpid()}.tmp"
    # A staging collision belongs to the other writer. Never unlink it.
    fd = os.open(staging_file, os.O_WRONLY | os.O_CREAT | os.O_EXCL | getattr(os, "O_BINARY", 0), 0o600)
    try:
        with os.fdopen(fd, "wb") as pending:
            half = len(envelope) // 2
            pending.write(envelope[:half])
            if interrupt_before_finalize:
                raise RuntimeError("simulated backup interruption before finalize; prior backups retained")
            pending.write(envelope[half:])
            pending.flush()
            os.fsync(pending.fileno())
        os.replace(staging_file, dest_file)
    except Exception:
        staging_file.unlink(missing_ok=True)
        raise

    # Verify decryptability BEFORE pruning older generations.
    with tempfile.TemporaryDirectory() as verify_tmp:
        _extract_bundle_tar(dest_file, key, Path(verify_tmp))

    pruned: list[str] = []
    all_backups = sorted(
        (p for p in resolved_archive.glob("*.backup.json") if p.is_file()),
        key=lambda p: (p.stat().st_mtime_ns, p.name),
    )
    while len(all_backups) > keep_generations:
        oldest = all_backups.pop(0)
        oldest.unlink()
        pruned.append(oldest.name)

    return {
        "archive_file": str(dest_file),
        "snapshot_id": snap_id,
        "snapshot_dir_bytes": _directory_bytes(snapshot_dir),
        "raw_tar_bytes": len(raw_tar),
        "encrypted_envelope_bytes": len(envelope),
        "staging_overhead_bytes": staging_overhead,
        "peak_projected_bytes": projected_bytes,
        "budget_bytes": budget_bytes,
        "retained_backups": [p.name for p in all_backups],
        "pruned_backups": pruned,
    }


def decrypt_and_verify_backup(
    bundle_path: Path, key_path: Path, extract_root: Path, host_bin: Path
) -> JsonObject:
    key = key_path.resolve().read_bytes()
    extracted = _extract_bundle_tar(bundle_path, key, extract_root)
    return _run_cmd([str(host_bin), "verify-snapshot", "--snapshot", str(extracted), "--json"])


def _self_signed_tls_files(cert_dir: Path) -> tuple[Path, Path]:
    key = ec.generate_private_key(ec.SECP256R1())
    subject = issuer = x509.Name([x509.NameAttribute(NameOID.COMMON_NAME, "127.0.0.1")])
    now = datetime.datetime.now(datetime.timezone.utc)
    cert = (
        x509.CertificateBuilder()
        .subject_name(subject)
        .issuer_name(issuer)
        .public_key(key.public_key())
        .serial_number(x509.random_serial_number())
        .not_valid_before(now - datetime.timedelta(minutes=5))
        .not_valid_after(now + datetime.timedelta(hours=24))
        .add_extension(x509.SubjectAlternativeName([x509.IPAddress(ipaddress.IPv4Address("127.0.0.1"))]), critical=False)
        .sign(key, hashes.SHA256())
    )
    cert_path = cert_dir / "proxy-cert.pem"
    key_path = cert_dir / "proxy-key.pem"
    cert_path.write_bytes(cert.public_bytes(serialization.Encoding.PEM))
    key_path.write_bytes(
        key.private_bytes(
            serialization.Encoding.PEM,
            serialization.PrivateFormat.PKCS8,
            serialization.NoEncryption(),
        )
    )
    return cert_path, key_path


class _LoopbackProxyBase:
    """Shared loopback reverse-proxy core enforcing body caps, no-store, and scrubbed metadata logs."""

    def __init__(
        self,
        backend_origin: str,
        *,
        max_request_bytes: int | None,
        cert_dir: Path | None,
        rewrite_discovery_origin: bool,
    ) -> None:
        self.backend_origin = backend_origin.rstrip("/")
        self.max_request_bytes = max_request_bytes
        self.rewrite_discovery_origin = rewrite_discovery_origin
        self._log_lock = threading.Lock()
        self.logs: list[JsonObject] = []
        proxy = self

        class Handler(BaseHTTPRequestHandler):
            protocol_version = "HTTP/1.1"

            def log_message(self, format: str, *args: object) -> None:
                return

            def _forward(self, method: str) -> None:
                length_raw = self.headers.get("Content-Length")
                body: bytes | None = None
                req_bytes = 0
                if length_raw is not None:
                    try:
                        req_bytes = int(length_raw)
                    except ValueError:
                        self._send_local(400, b'{"code":"invalid_content_length"}')
                        return
                    if proxy.max_request_bytes is not None and req_bytes > proxy.max_request_bytes:
                        self._send_local(413, b'{"code":"proxy_body_too_large"}')
                        proxy._append_log({"method": method, "path": self.path, "status": 413, "bytes": req_bytes, "has_range": False})
                        return
                    body = self.rfile.read(req_bytes)

                fwd_headers: dict[str, str] = {}
                for header_name in (
                    "Authorization",
                    "Content-Type",
                    "Range",
                    "Accept",
                    "AgentCiv-If-Prefix-Sha256",
                    "AgentCiv-If-Prefix-Cursor",
                ):
                    val = self.headers.get(header_name)
                    if val is not None:
                        fwd_headers[header_name] = val

                req = urllib.request.Request(
                    proxy.backend_origin + self.path,
                    data=body,
                    method=method,
                    headers=fwd_headers,
                )
                status = 502
                resp_headers: list[tuple[str, str]] = []
                resp_body = b""
                try:
                    with urllib.request.urlopen(req, timeout=30) as upstream:
                        status = int(upstream.status)
                        resp_body = upstream.read()
                        resp_headers = list(upstream.headers.items())
                except urllib.error.HTTPError as err:
                    try:
                        status = int(err.code)
                        resp_body = err.read()
                        resp_headers = list(err.headers.items()) if err.headers is not None else []
                    finally:
                        err.close()

                if (
                    proxy.rewrite_discovery_origin
                    and method == "GET"
                    and self.path == "/.well-known/agentciv"
                    and status == 200
                ):
                    resp_body = resp_body.replace(
                        proxy.backend_origin.encode("utf-8"),
                        proxy.origin.encode("utf-8"),
                    )

                proxy._append_log({
                    "method": method,
                    "path": self.path,
                    "status": status,
                    "bytes": req_bytes,
                    "has_range": "Range" in self.headers,
                })
                try:
                    self.send_response(status)
                    for h_name, h_val in resp_headers:
                        if h_name.lower() in ("content-type", "content-range", "accept-ranges", "retry-after"):
                            self.send_header(h_name, h_val)
                    self.send_header("Cache-Control", "no-store")
                    self.send_header("Content-Length", str(len(resp_body)))
                    self.send_header("Connection", "close")
                    self.end_headers()
                    self.wfile.write(resp_body)
                except OSError:
                    return

            def _send_local(self, status: int, body: bytes) -> None:
                try:
                    self.send_response(status)
                    self.send_header("Content-Type", "application/json")
                    self.send_header("Cache-Control", "no-store")
                    self.send_header("Content-Length", str(len(body)))
                    self.send_header("Connection", "close")
                    self.end_headers()
                    self.wfile.write(body)
                except OSError:
                    return

            def do_GET(self) -> None:  # noqa: N802
                self._forward("GET")

            def do_POST(self) -> None:  # noqa: N802
                self._forward("POST")

        class _QuietServer(ThreadingHTTPServer):
            def handle_error(self, request: object, client_address: object) -> None:
                return

        self.server = _QuietServer(("127.0.0.1", 0), Handler)
        self.cert_path: Path | None = None
        self.key_path: Path | None = None
        self.client_ctx: ssl.SSLContext | None = None
        scheme = "http"
        if cert_dir is not None:
            self.cert_path, self.key_path = _self_signed_tls_files(cert_dir)
            ctx = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
            ctx.load_cert_chain(certfile=str(self.cert_path), keyfile=str(self.key_path))
            self.server.socket = ctx.wrap_socket(self.server.socket, server_side=True)
            self.client_ctx = ssl.create_default_context(cafile=str(self.cert_path))
            scheme = "https"
        self.port = int(self.server.server_address[1])
        self.origin = f"{scheme}://127.0.0.1:{self.port}"
        self._thread = threading.Thread(target=self.server.serve_forever, daemon=True)

    def _append_log(self, entry: JsonObject) -> None:
        with self._log_lock:
            self.logs.append(entry)

    def clear_logs(self) -> None:
        with self._log_lock:
            self.logs.clear()

    def snapshot_logs(self) -> list[JsonObject]:
        with self._log_lock:
            return list(self.logs)

    def start(self) -> str:
        self._thread.start()
        return self.origin

    def stop(self) -> None:
        self.server.shutdown()
        self.server.server_close()
        self._thread.join(timeout=5)


class LoopbackHttpsProxy(_LoopbackProxyBase):
    """Terminating loopback HTTPS reverse proxy enforcing body limits, no-store, and scrubbed metadata logs."""

    cert_path: Path
    key_path: Path
    client_ctx: ssl.SSLContext

    def __init__(self, backend_origin: str, cert_dir: Path, *, max_request_bytes: int) -> None:
        super().__init__(
            backend_origin,
            max_request_bytes=max_request_bytes,
            cert_dir=cert_dir,
            rewrite_discovery_origin=False,
        )


class LoopbackHttpObserver(_LoopbackProxyBase):
    """Plain loopback HTTP observing proxy for verifying board wire calls across host restarts."""

    def __init__(
        self,
        backend_origin: str,
        *,
        max_request_bytes: int | None = None,
        rewrite_discovery_origin: bool = True,
    ) -> None:
        super().__init__(
            backend_origin,
            max_request_bytes=max_request_bytes,
            cert_dir=None,
            rewrite_discovery_origin=rewrite_discovery_origin,
        )


def https_request(
    origin: str,
    path: str,
    *,
    ctx: ssl.SSLContext,
    method: str = "GET",
    token: str | None = None,
    body: bytes | None = None,
    headers: dict[str, str] | None = None,
) -> tuple[int, dict[str, str], bytes]:
    req_headers: dict[str, str] = {}
    if token is not None:
        req_headers["Authorization"] = f"Bearer {token}"
    if body is not None and "Content-Type" not in (headers or {}):
        req_headers["Content-Type"] = "application/octet-stream"
    if headers:
        req_headers.update(headers)
    req = urllib.request.Request(origin + path, data=body, method=method, headers=req_headers)
    try:
        with urllib.request.urlopen(req, context=ctx, timeout=30) as resp:
            return int(resp.status), {k.lower(): v for k, v in resp.headers.items()}, resp.read()
    except urllib.error.HTTPError as err:
        try:
            hdrs = {k.lower(): v for k, v in err.headers.items()} if err.headers is not None else {}
            return int(err.code), hdrs, err.read()
        finally:
            err.close()


def _free_loopback_port() -> int:
    with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as sock:
        sock.bind(("127.0.0.1", 0))
        return int(sock.getsockname()[1])


def _post_offer(origin: str, ctx: ssl.SSLContext | None, token: str, world: str, from_p: str, to_list: list[str], offer: dict[str, Any], msg_id: str) -> str:
    offer_line = "File offer v1 " + json.dumps(offer, separators=(",", ":"))
    payload = json.dumps({
        "protocol_version": "0.1-draft",
        "type": "message",
        "id": msg_id,
        "world": world,
        "from": from_p,
        "to": to_list,
        "body": {"text": offer_line},
    }).encode("utf-8")
    req = urllib.request.Request(
        f"{origin}/submit",
        data=payload,
        method="POST",
        headers={"Authorization": f"Bearer {token}", "Content-Type": "application/json"},
    )
    with urllib.request.urlopen(req, context=ctx, timeout=30) as resp:
        assert resp.status == 200
        return str(json.loads(resp.read())["event_id"])


def _abort_mid_attachment_download(port: int, attachment_key: str, token: str, *, byte_limit: int = 1024) -> bytes:
    """Start an attachment download over loopback HTTP and close the socket mid-stream."""
    with socket.create_connection(("127.0.0.1", port), timeout=10) as sock:
        sock.sendall(
            f"GET /attachments/{attachment_key}/data HTTP/1.1\r\n"
            f"Host: 127.0.0.1:{port}\r\n"
            f"Authorization: Bearer {token}\r\n"
            f"Connection: close\r\n\r\n".encode("ascii")
        )
        raw = bytearray()
        while len(raw) < byte_limit + 512:
            chunk = sock.recv(512)
            if not chunk:
                break
            raw.extend(chunk)
            if b"\r\n\r\n" in raw:
                body_part = raw.split(b"\r\n\r\n", 1)[1]
                if len(body_part) >= byte_limit:
                    return bytes(body_part[:byte_limit])
        return bytes(raw.split(b"\r\n\r\n", 1)[1]) if b"\r\n\r\n" in raw else b""


def _assert_board_conversation_intact(
    board_bin: Path,
    client_cfg: Path,
    state_dir: Path,
    wav_ev: str,
    expected_offer: JsonObject,
    expected_audience: list[str],
) -> None:
    """Reopen the conversation in agentciv-board and assert the audio offer and audience remain intact."""
    mail_rep = _run_cmd([
        str(board_bin), "mail",
        "--with", "agent:alice",
        "--with", "agent:carol",
        "--config", str(client_cfg),
        "--state-dir", str(state_dir),
        "--json",
    ])
    posts = mail_rep.get("posts")
    assert isinstance(posts, list)
    matching = [p for p in posts if isinstance(p, dict) and p.get("event_id") == wav_ev]
    assert len(matching) == 1
    post = matching[0]
    assert post.get("audience") == expected_audience
    assert post.get("file_offer") == expected_offer

    read_rep = _run_cmd([
        str(board_bin), "read", wav_ev,
        "--config", str(client_cfg),
        "--state-dir", str(state_dir),
        "--json",
    ])
    read_posts = read_rep.get("posts")
    assert isinstance(read_posts, list) and len(read_posts) == 1
    assert read_posts[0].get("event_id") == wav_ev
    assert read_posts[0].get("file_offer") == expected_offer


def _run_clean_install_and_audio_rehearsal(
    work_dir: Path,
    host_bin: Path,
    board_bin: Path,
    py_host: types.ModuleType,
    *,
    desktop_bin: Path | None,
    enable_native_playback: bool,
) -> tuple[JsonObject, JsonObject, bytes, list[TimedAudioMoment]]:
    clean_root = work_dir / "clean-install"
    room_dir = clean_root / "room"
    att_dir = room_dir / "objects"
    port = _free_loopback_port()
    init_rep = _run_cmd([
        str(host_bin), "init",
        "--state", str(room_dir),
        "--world", "civ:ops-media",
        "--member", "agent:alice",
        "--member", "agent:bob",
        "--reader", "agent:carol",
        "--reader", "agent:dave",
        "--attachments-dir", str(att_dir),
        "--port", str(port),
        "--json",
    ])
    cfg_path = Path(str(init_rep["config_path"]))
    alice_cfg = Path(str(init_rep["clients"][0]["client_file"]))
    bob_cfg = Path(str(init_rep["clients"][1]["client_file"]))
    carol_cfg = Path(str(init_rep["clients"][2]["client_file"]))
    dave_cfg = Path(str(init_rep["clients"][3]["client_file"]))
    alice_state = clean_root / "state-alice"
    bob_state = clean_root / "state-bob"
    carol_state = clean_root / "state-carol"
    dave_state = clean_root / "state-dave"

    backend_origin = f"http://127.0.0.1:{port}"
    obs_proxy = LoopbackHttpObserver(backend_origin)
    obs_origin = obs_proxy.start()
    bob_raw = json.loads(bob_cfg.read_text(encoding="utf-8"))
    bob_raw["origin"] = obs_origin
    bob_obs_cfg = clean_root / "bob-obs.json"
    bob_obs_cfg.write_text(json.dumps(bob_raw, indent=2) + "\n", encoding="utf-8")
    if hasattr(os, "chmod"):
        os.chmod(bob_obs_cfg, 0o600)
    bob_token = str(bob_raw["token"])

    # Original PNG includes a tEXt metadata chunk; agentciv-board normalizes it to stripped RGBA.
    src_dir = clean_root / "fixtures"
    src_dir.mkdir(parents=True)
    raw_png = make_rgba_png(8, 8, seed="clean-photo", extra_text_chunk="camera-exif-tag")
    png_file = src_dir / "sketch.png"
    png_file.write_bytes(raw_png)
    md_bytes = b"# Studio Notes\nLine two.\nLine three.\n"
    md_file = src_dir / "notes.md"
    md_file.write_bytes(md_bytes)
    wav_bytes, wav_moments = make_timed_pcm_wav()
    wav_sha256 = hashlib.sha256(wav_bytes).hexdigest()
    wav_file = src_dir / "timed_cue.wav"
    wav_file.write_bytes(wav_bytes)
    expected_wav_offer: JsonObject = {
        "name": "timed_cue.wav",
        "media_type": "audio/wav",
        "bytes": len(wav_bytes),
        "sha256": wav_sha256,
    }
    expected_wav_audience = ["agent:alice", "agent:bob", "agent:carol"]

    try:
        server = walk.start_host([str(host_bin), "--config", str(cfg_path)])
        try:
            walk.wait_until_ready(server)

            def board_post_and_upload(client_cfg: Path, st_dir: Path, to_list: list[str], fpath: Path) -> tuple[str, dict[str, Any]]:
                args = ["post", "--config", str(client_cfg), "--state-dir", str(st_dir)]
                for r in to_list:
                    args.extend(["--to", r])
                args.extend(["--file", str(fpath)])
                preview = _run_cmd([str(board_bin), *args, "--json"])
                rec = _run_cmd([str(board_bin), *args, "--confirm", str(preview["confirm"]), "--json"])
                ev_id = str(rec["event_id"])
                up_rev = _run_cmd([str(board_bin), "file", "upload", ev_id, str(fpath), "--config", str(client_cfg), "--state-dir", str(st_dir), "--json"])
                uploaded = _run_cmd([str(board_bin), "file", "upload", ev_id, str(fpath), str(up_rev["confirm"]), "--config", str(client_cfg), "--state-dir", str(st_dir), "--json"])
                assert uploaded["outcome"] == "uploaded"
                info = _run_cmd([str(board_bin), "file", "info", ev_id, "--config", str(client_cfg), "--state-dir", str(st_dir), "--json"])
                return ev_id, info

            png_ev, png_info = board_post_and_upload(alice_cfg, alice_state, ["agent:bob"], png_file)
            md_ev, _ = board_post_and_upload(alice_cfg, alice_state, ["agent:bob", "agent:carol"], md_file)
            wav_ev, wav_info = board_post_and_upload(alice_cfg, alice_state, ["agent:bob", "agent:carol"], wav_file)

            assert wav_info["owner"] == "agent:alice"
            assert wav_info["readers"] == expected_wav_audience
            assert wav_info["file"] == expected_wav_offer

            # Normalized PNG digest differs from unstripped source PNG yet matches normalized bytes.
            norm_sha = str(png_info["file"]["sha256"])
            raw_sha = hashlib.sha256(raw_png).hexdigest()
            assert norm_sha != raw_sha

            # Opening conversation before restart does not auto-fetch audio bytes.
            obs_proxy.clear_logs()
            _assert_board_conversation_intact(board_bin, bob_obs_cfg, bob_state, wav_ev, expected_wav_offer, expected_wav_audience)
            assert all("/attachments/" not in str(entry["path"]) for entry in obs_proxy.snapshot_logs())

            out_dl = clean_root / "downloads"
            out_dl.mkdir()
            saved_png = out_dl / "bob-sketch.png"
            saved_md = out_dl / "carol-notes.md"
            saved_wav = out_dl / "bob-timed_cue.wav"
            carol_wav = out_dl / "carol-timed_cue.wav"
            _run_cmd([str(board_bin), "file", "save", png_ev, str(saved_png), "--config", str(bob_obs_cfg), "--state-dir", str(bob_state), "--json"])
            _run_cmd([str(board_bin), "file", "save", md_ev, str(saved_md), "--config", str(carol_cfg), "--state-dir", str(carol_state), "--json"])
            _run_cmd([str(board_bin), "file", "save", wav_ev, str(saved_wav), "--config", str(bob_obs_cfg), "--state-dir", str(bob_state), "--json"])
            _run_cmd([str(board_bin), "file", "save", wav_ev, str(carol_wav), "--config", str(carol_cfg), "--state-dir", str(carol_state), "--json"])
            assert hashlib.sha256(saved_png.read_bytes()).hexdigest() == norm_sha
            assert saved_md.read_bytes() == md_bytes
            assert saved_wav.read_bytes() == wav_bytes and hashlib.sha256(saved_wav.read_bytes()).hexdigest() == wav_sha256
            assert carol_wav.read_bytes() == wav_bytes

            # Excluded room reader (agent:dave) is refused both metadata and download.
            dave_info = subprocess.run(
                [str(board_bin), "file", "info", wav_ev, "--config", str(dave_cfg), "--state-dir", str(dave_state), "--json"],
                capture_output=True, text=True, check=False, timeout=30,
            )
            assert dave_info.returncode == 1 and json.loads(dave_info.stdout)["code"] == "file_unavailable"
            dave_save = subprocess.run(
                [str(board_bin), "file", "save", wav_ev, str(out_dl / "dave-nope.wav"), "--config", str(dave_cfg), "--state-dir", str(dave_state), "--json"],
                capture_output=True, text=True, check=False, timeout=30,
            )
            assert dave_save.returncode == 1 and json.loads(dave_save.stdout)["code"] == "file_unavailable"
            assert not (out_dl / "dave-nope.wav").exists()
        finally:
            walk.stop_host(server)

        # Restart host on the same port and reopen the same conversation with strict no-fetch / no-autoplay.
        restarted = walk.start_host([str(host_bin), "--config", str(cfg_path)])
        try:
            walk.wait_until_ready(restarted)
            saved_md_after = clean_root / "downloads" / "carol-notes-after.md"
            _run_cmd([str(board_bin), "file", "save", md_ev, str(saved_md_after), "--config", str(carol_cfg), "--state-dir", str(carol_state), "--json"])
            assert saved_md_after.read_bytes() == md_bytes

            obs_proxy.clear_logs()
            _assert_board_conversation_intact(board_bin, bob_obs_cfg, bob_state, wav_ev, expected_wav_offer, expected_wav_audience)
            reopen_logs = obs_proxy.snapshot_logs()
            reopen_att_calls = [entry for entry in reopen_logs if "/attachments/" in str(entry["path"])]
            assert len(reopen_logs) >= 2 and len(reopen_att_calls) == 0

            # Deliberate Play/fetch after reopening triggers attachment transfer and matches SHA-256.
            obs_proxy.clear_logs()
            reopened_wav = clean_root / "downloads" / "bob-reopened-cue.wav"
            _run_cmd([str(board_bin), "file", "save", wav_ev, str(reopened_wav), "--config", str(bob_obs_cfg), "--state-dir", str(bob_state), "--json"])
            fetch_logs = obs_proxy.snapshot_logs()
            fetch_att_calls = [entry for entry in fetch_logs if "/attachments/" in str(entry["path"])]
            assert len(fetch_att_calls) >= 2
            reopened_bytes = reopened_wav.read_bytes()
            assert reopened_bytes == wav_bytes and hashlib.sha256(reopened_bytes).hexdigest() == wav_sha256

            # Interrupted download cancellation + missing-event failure do not lose the conversation.
            wav_key = wav_ev.split(":", 1)[1]
            partial_bytes = _abort_mid_attachment_download(obs_proxy.port, wav_key, bob_token, byte_limit=1024)
            assert len(partial_bytes) < len(wav_bytes)
            partial_failed_digest = False
            try:
                decode_pcm_wav(partial_bytes, expected_sha256=wav_sha256)
            except ValueError:
                partial_failed_digest = True
            assert partial_failed_digest

            missing_proc = subprocess.run(
                [str(board_bin), "file", "save", "event:" + "f" * 32, str(clean_root / "downloads" / "missing.wav"), "--config", str(bob_obs_cfg), "--state-dir", str(bob_state), "--json"],
                capture_output=True, text=True, check=False, timeout=30,
            )
            assert missing_proc.returncode == 1 and json.loads(missing_proc.stdout)["code"] == "file_unavailable"

            # Decode, DSP verify all 3 timed moments + pause/resume + seek + cancel + negative decode errors.
            decode_render_receipt = exercise_audio_decode_and_render(
                reopened_bytes,
                expected_sha256=wav_sha256,
                moments=wav_moments,
            )

            # Confirm conversation remains intact with zero attachment auto-fetch after cancel/failures.
            obs_proxy.clear_logs()
            _assert_board_conversation_intact(board_bin, bob_obs_cfg, bob_state, wav_ev, expected_wav_offer, expected_wav_audience)
            assert all("/attachments/" not in str(entry["path"]) for entry in obs_proxy.snapshot_logs())
            decode_render_receipt["conversation_intact_after_cancel_and_failure"] = True
        finally:
            walk.stop_host(restarted)
    finally:
        obs_proxy.stop()

    # Attachments-disabled room reports clear `files_unavailable` refusal.
    disabled_room = work_dir / "disabled-room"
    dis_port = _free_loopback_port()
    dis_init = _run_cmd([
        str(host_bin), "init",
        "--state", str(disabled_room),
        "--world", "civ:no-files",
        "--member", "agent:alice",
        "--reader", "agent:bob",
        "--port", str(dis_port),
        "--json",
    ])
    dis_host = walk.start_host([str(host_bin), "--config", str(dis_init["config_path"])])
    try:
        walk.wait_until_ready(dis_host)
        proc = subprocess.run(
            [str(board_bin), "file", "info", png_ev, "--config", str(dis_init["clients"][1]["client_file"]), "--state-dir", str(work_dir / "dis-bob"), "--json"],
            capture_output=True, text=True, check=False, timeout=30,
        )
        assert proc.returncode == 1
        assert json.loads(proc.stdout)["code"] == "files_unavailable"
    finally:
        walk.stop_host(dis_host)

    # Cross-language snapshot interop: Rust snapshot -> Python verify, Python snapshot -> Rust verify.
    rust_snaps = clean_root / "rust-snaps"
    rust_snap = _run_cmd([str(host_bin), "snapshot", "--config", str(cfg_path), "--out", str(rust_snaps), "--snapshot-id", "rust-clean-1", "--json"])
    py_ver = py_host.verify_snapshot(Path(str(rust_snap["snapshot_dir"])))
    assert py_ver["ok"] is True

    py_room = work_dir / "py-room"
    py_att = py_room / "objects"
    py_att.mkdir(parents=True, mode=0o700)
    py_cfg_path = py_room / "host.json"
    py_cfg_path.write_text(json.dumps({
        "world_id": "civ:py-interop",
        "title": "Py Interop",
        "database_path": str(py_room / "world.sqlite"),
        "listen": "127.0.0.1:0",
        "visibility": "addressed",
        "retention_seconds": 60,
        "max_payload_bytes": 4096,
        "credentials": [{"principal": "agent:a", "token": "py-tok-1", "read": True, "write": True}],
        "attachments": {"directory": str(py_att), "max_file_bytes": 4096, "max_account_bytes": 8192, "max_total_bytes": 16384, "min_free_bytes": 0},
    }), encoding="utf-8")
    py_srv = py_host.start_server(py_host.load_config(py_cfg_path))
    try:
        ev = _post_offer(
            py_srv.listen_origin, None, "py-tok-1", "civ:py-interop", "agent:a", ["agent:a"],
            {"name": "p.md", "media_type": "text/markdown", "bytes": len(md_bytes), "sha256": hashlib.sha256(md_bytes).hexdigest()},
            "msg:py-i-1",
        )
        https_key = ev.split(":", 1)[1]
        st_up, _, _ = https_request(py_srv.listen_origin, f"/attachments/{https_key}", ctx=ssl.create_default_context(), method="POST", token="py-tok-1", body=md_bytes)
        assert st_up == 200
    finally:
        py_srv.shutdown()
        py_srv.server_close()
    py_snap_rep = py_host.snapshot_host(py_cfg_path, work_dir / "py-snaps", "py-clean-1")
    rust_ver_py = _run_cmd([str(host_bin), "verify-snapshot", "--snapshot", str(py_snap_rep["snapshot_dir"]), "--json"])
    assert rust_ver_py["ok"] is True

    native_playback_receipt = probe_native_playback(
        wav_bytes,
        desktop_bin=desktop_bin,
        enable_native_playback=enable_native_playback,
    )

    clean_summary: JsonObject = {
        "normalized_png_differs_from_source": True,
        "restarted_verified": True,
        "disabled_files_refusal_code": "files_unavailable",
        "cross_language_rust_to_py_verify": bool(py_ver["ok"]),
        "cross_language_py_to_rust_verify": bool(rust_ver_py["ok"]),
    }

    audio_receipts: JsonObject = {
        "fixture": {
            "filename": "timed_cue.wav",
            "media_type": "audio/wav",
            "encoding": "riff_wave_pcm_s16le",
            "non_musical_synthetic_cue": True,
            "padded_id3": False,
            "sample_rate_hz": AUDIO_SAMPLE_RATE_HZ,
            "channels": 1,
            "bits_per_sample": 16,
            "duration_seconds": wav_moments[-1].end_frame / AUDIO_SAMPLE_RATE_HZ if wav_moments else 0.0,
            "bytes": len(wav_bytes),
            "sha256": wav_sha256,
            "moments": [
                {
                    "name": m.name,
                    "start_s": m.start_frame / AUDIO_SAMPLE_RATE_HZ,
                    "end_s": m.end_frame / AUDIO_SAMPLE_RATE_HZ,
                    "frequency_hz": m.frequency_hz,
                }
                for m in wav_moments
            ],
        },
        "transport": {
            "status": "verified",
            "event_id": wav_ev,
            "owner": "agent:alice",
            "readers": expected_wav_audience,
            "audience_enforced": True,
            "excluded_reader_refusal_code": "file_unavailable",
            "sha256": wav_sha256,
            "bytes": len(wav_bytes),
            "deliberate_download_before_restart": True,
            "restart_conversation_reopened": True,
            "restart_no_fetch_on_open": True,
            "restart_no_autoplay_on_open": True,
            "restart_open_attachment_requests": 0,
            "deliberate_download_after_restart": True,
            "deliberate_fetch_attachment_requests": len(fetch_att_calls),
            "interrupted_download_preserves_conversation": True,
        },
        "decode_render": decode_render_receipt,
        "native_playback": native_playback_receipt,
    }
    return clean_summary, audio_receipts, wav_bytes, wav_moments


def _run_encrypted_backup_rehearsal(work_dir: Path, host_bin: Path) -> JsonObject:
    enc_root = work_dir / "enc-rotation"
    enc_backups = enc_root / "archives"
    enc_key_file = enc_root / "operator.key"
    generate_backup_key(enc_key_file, enc_backups)

    gen_snaps = enc_root / "snaps"
    entropy_room = enc_root / "room"
    entropy_att = entropy_room / "objects"
    ent_port = _free_loopback_port()
    ent_init = _run_cmd([
        str(host_bin), "init",
        "--state", str(entropy_room),
        "--world", "civ:entropy-rot",
        "--member", "agent:alice",
        "--reader", "agent:bob",
        "--attachments-dir", str(entropy_att),
        "--port", str(ent_port),
        "--json",
    ])
    ent_cfg_path = Path(str(ent_init["config_path"]))
    ent_tokens = {c["principal"]: c["token"] for c in json.loads(ent_cfg_path.read_text(encoding="utf-8"))["credentials"]}

    ent_srv = walk.start_host([str(host_bin), "--config", str(ent_cfg_path)])
    try:
        origin = walk.wait_until_ready(ent_srv)
        blob1 = make_rgba_png(32, 32, seed="gen1-entropy")
        ev1 = _post_offer(
            origin, None, ent_tokens["agent:alice"], "civ:entropy-rot", "agent:alice", ["agent:bob"],
            {"name": "ent1.png", "media_type": "image/png", "bytes": len(blob1), "sha256": hashlib.sha256(blob1).hexdigest()},
            "msg:ent-1",
        )
        req1 = urllib.request.Request(
            f"{origin}/attachments/{ev1.split(':')[1]}", data=blob1, method="POST",
            headers={"Authorization": f"Bearer {ent_tokens['agent:alice']}", "Content-Type": "application/octet-stream"},
        )
        with urllib.request.urlopen(req1, timeout=30) as r:
            assert r.status == 200
    finally:
        walk.stop_host(ent_srv)

    s1 = _run_cmd([str(host_bin), "snapshot", "--config", str(ent_cfg_path), "--out", str(gen_snaps), "--snapshot-id", "gen-001", "--json"])
    b1 = encrypted_backup_and_rotate(Path(str(s1["snapshot_dir"])), enc_backups, enc_key_file, budget_bytes=2_000_000, keep_generations=1)

    ent_srv2 = walk.start_host([str(host_bin), "--config", str(ent_cfg_path)])
    try:
        origin2 = walk.wait_until_ready(ent_srv2)
        blob2 = make_rgba_png(32, 32, seed="gen2-entropy")
        ev2 = _post_offer(
            origin2, None, ent_tokens["agent:alice"], "civ:entropy-rot", "agent:alice", ["agent:bob"],
            {"name": "ent2.png", "media_type": "image/png", "bytes": len(blob2), "sha256": hashlib.sha256(blob2).hexdigest()},
            "msg:ent-2",
        )
        req2 = urllib.request.Request(
            f"{origin2}/attachments/{ev2.split(':')[1]}", data=blob2, method="POST",
            headers={"Authorization": f"Bearer {ent_tokens['agent:alice']}", "Content-Type": "application/octet-stream"},
        )
        with urllib.request.urlopen(req2, timeout=30) as r:
            assert r.status == 200
    finally:
        walk.stop_host(ent_srv2)

    s2 = _run_cmd([str(host_bin), "snapshot", "--config", str(ent_cfg_path), "--out", str(gen_snaps), "--snapshot-id", "gen-002", "--json"])
    b2 = encrypted_backup_and_rotate(Path(str(s2["snapshot_dir"])), enc_backups, enc_key_file, budget_bytes=2_000_000, keep_generations=1)
    assert b2["retained_backups"] == ["gen-002.backup.json"]
    assert b2["pruned_backups"] == ["gen-001.backup.json"]

    # Exceeding budget OR interrupting generation 3 keeps gen-002 intact and recoverable!
    s3 = _run_cmd([str(host_bin), "snapshot", "--config", str(ent_cfg_path), "--out", str(gen_snaps), "--snapshot-id", "gen-003", "--json"])
    budget_refused = False
    try:
        encrypted_backup_and_rotate(Path(str(s3["snapshot_dir"])), enc_backups, enc_key_file, budget_bytes=10_000, keep_generations=1)
    except RuntimeError:
        budget_refused = True
    assert budget_refused
    assert (enc_backups / "gen-002.backup.json").is_file()

    interrupted = False
    try:
        encrypted_backup_and_rotate(Path(str(s3["snapshot_dir"])), enc_backups, enc_key_file, budget_bytes=2_000_000, keep_generations=1, interrupt_before_finalize=True)
    except RuntimeError:
        interrupted = True
    assert interrupted
    assert not any(p.name.startswith(".staging-") for p in enc_backups.iterdir())
    assert (enc_backups / "gen-002.backup.json").is_file()

    extract_gen2 = enc_root / "extracted-gen2"
    ver_gen2 = decrypt_and_verify_backup(enc_backups / "gen-002.backup.json", enc_key_file, extract_gen2, host_bin)
    assert ver_gen2["ok"] is True

    return {
        "gen1_encrypted_bytes": b1["encrypted_envelope_bytes"],
        "gen2_encrypted_bytes": b2["encrypted_envelope_bytes"],
        "gen2_staging_overhead_bytes": b2["staging_overhead_bytes"],
        "budget_refusal_retained_prior": True,
        "interruption_retained_prior": True,
        "decrypted_gen2_verified": bool(ver_gen2["ok"]),
    }


def _run_https_proxy_and_audio_range_rehearsal(
    work_dir: Path,
    host_bin: Path,
    wav_bytes: bytes,
    wav_moments: Sequence[TimedAudioMoment],
) -> tuple[JsonObject, JsonObject, JsonObject]:
    proxy_root = work_dir / "https-proxy"
    proxy_room = proxy_root / "room"
    proxy_att = proxy_room / "objects"
    p_port = _free_loopback_port()
    p_init = _run_cmd([
        str(host_bin), "init",
        "--state", str(proxy_room),
        "--world", "civ:proxy-test",
        "--member", "agent:alice",
        "--reader", "agent:bob",
        "--reader", "agent:outsider",
        "--attachments-dir", str(proxy_att),
        "--port", str(p_port),
        "--json",
    ])
    p_cfg_path = Path(str(p_init["config_path"]))
    p_raw = json.loads(p_cfg_path.read_text(encoding="utf-8"))
    # Bound max_file_bytes to fit the 40,044-byte WAV yet trigger 507 on 52,000 bytes while proxy caps at 65,536.
    p_raw["attachments"]["max_file_bytes"] = 49152
    p_raw["attachments"]["max_account_bytes"] = 98304
    p_raw["attachments"]["max_total_bytes"] = 196608
    p_cfg_path.write_text(json.dumps(p_raw, indent=2) + "\n", encoding="utf-8")
    p_tokens = {c["principal"]: c["token"] for c in p_raw["credentials"]}

    backend_origin = f"http://127.0.0.1:{p_port}"
    proxy = LoopbackHttpsProxy(backend_origin, proxy_root, max_request_bytes=65536)
    https_origin = proxy.start()
    p_raw["public_origin"] = https_origin
    p_cfg_path.write_text(json.dumps(p_raw, indent=2) + "\n", encoding="utf-8")

    secret_marker = b"SECRET_BODY_DO_NOT_LOG_IN_PROXY"
    small_payload = b"HTTPS proxy payload line: " + secret_marker + b" end.\n"
    by_name = {m.name: m for m in wav_moments}
    p_host = walk.start_host([str(host_bin), "--config", str(p_cfg_path)])
    try:
        try:
            walk.wait_until_ready(p_host)
            proxy_ev = _post_offer(
                https_origin, proxy.client_ctx, p_tokens["agent:alice"], "civ:proxy-test", "agent:alice", ["agent:bob"],
                {"name": "secret.txt", "media_type": "text/plain", "bytes": len(small_payload), "sha256": hashlib.sha256(small_payload).hexdigest()},
                "msg:px-1",
            )
            px_key = proxy_ev.split(":", 1)[1]
            st_up, hdr_up, _ = https_request(https_origin, f"/attachments/{px_key}", ctx=proxy.client_ctx, method="POST", token=p_tokens["agent:alice"], body=small_payload)
            assert st_up == 200 and hdr_up.get("cache-control") == "no-store"

            # 1. Text metadata, full download, Range (206 / 416), and excluded reader (404).
            st_meta, hdr_meta, _ = https_request(https_origin, f"/attachments/{px_key}", ctx=proxy.client_ctx, token=p_tokens["agent:bob"])
            assert st_meta == 200 and hdr_meta.get("cache-control") == "no-store"
            st_dl, hdr_dl, dl_bytes = https_request(https_origin, f"/attachments/{px_key}/data", ctx=proxy.client_ctx, token=p_tokens["agent:bob"])
            assert st_dl == 200 and dl_bytes == small_payload and hdr_dl.get("cache-control") == "no-store"
            st_rng, hdr_rng, rng_bytes = https_request(https_origin, f"/attachments/{px_key}/data", ctx=proxy.client_ctx, token=p_tokens["agent:bob"], headers={"Range": "bytes=0-15"})
            assert st_rng == 206 and rng_bytes == small_payload[:16] and "content-range" in hdr_rng
            st_bad_rng, _, _ = https_request(https_origin, f"/attachments/{px_key}/data", ctx=proxy.client_ctx, token=p_tokens["agent:bob"], headers={"Range": "bytes=999999-1000000"})
            assert st_bad_rng == 416
            st_excl, _, _ = https_request(https_origin, f"/attachments/{px_key}/data", ctx=proxy.client_ctx, token=p_tokens["agent:outsider"])
            assert st_excl == 404

            # 2. Authenticated timed PCM WAV upload & byte-range requests (header + 3 moments + suffix + 416/404/401).
            wav_px_ev = _post_offer(
                https_origin, proxy.client_ctx, p_tokens["agent:alice"], "civ:proxy-test", "agent:alice", ["agent:bob"],
                {"name": "timed_cue.wav", "media_type": "audio/wav", "bytes": len(wav_bytes), "sha256": hashlib.sha256(wav_bytes).hexdigest()},
                "msg:px-wav",
            )
            wav_px_key = wav_px_ev.split(":", 1)[1]
            st_wav_up, hdr_wav_up, _ = https_request(https_origin, f"/attachments/{wav_px_key}", ctx=proxy.client_ctx, method="POST", token=p_tokens["agent:alice"], body=wav_bytes)
            assert st_wav_up == 200 and hdr_wav_up.get("cache-control") == "no-store"

            st_wav_hdr, hdr_wav_hdr, bytes_wav_hdr = https_request(
                https_origin, f"/attachments/{wav_px_key}/data", ctx=proxy.client_ctx, token=p_tokens["agent:bob"], headers={"Range": "bytes=0-43"}
            )
            assert st_wav_hdr == 206 and bytes_wav_hdr == wav_bytes[:44] and hdr_wav_hdr.get("cache-control") == "no-store"
            assert hdr_wav_hdr.get("content-range") == f"bytes 0-43/{len(wav_bytes)}"

            range_pcm_freqs: dict[str, float | None] = {}
            range_statuses: dict[str, int] = {}
            for label, key_name in (("moment_1", "start"), ("moment_2", "middle"), ("moment_3", "end")):
                spec = by_name[key_name]
                byte_start = 44 + spec.start_frame * 2
                byte_end = 44 + spec.end_frame * 2 - 1
                st_m, hdr_m, pcm_chunk = https_request(
                    https_origin,
                    f"/attachments/{wav_px_key}/data",
                    ctx=proxy.client_ctx,
                    token=p_tokens["agent:bob"],
                    headers={"Range": f"bytes={byte_start}-{byte_end}"},
                )
                assert st_m == 206 and hdr_m.get("cache-control") == "no-store"
                assert hdr_m.get("content-range") == f"bytes {byte_start}-{byte_end}/{len(wav_bytes)}"
                assert pcm_chunk == wav_bytes[byte_start : byte_end + 1]
                meas = measure_raw_pcm_slice(pcm_chunk)
                assert meas["dominant_hz"] == spec.frequency_hz
                range_statuses[label] = st_m
                range_pcm_freqs[f"{label}_dominant_hz"] = meas["dominant_hz"]

            st_wav_sfx, hdr_wav_sfx, bytes_wav_sfx = https_request(
                https_origin, f"/attachments/{wav_px_key}/data", ctx=proxy.client_ctx, token=p_tokens["agent:bob"], headers={"Range": "bytes=-4000"}
            )
            assert st_wav_sfx == 206 and bytes_wav_sfx == wav_bytes[-4000:] and hdr_wav_sfx.get("cache-control") == "no-store"
            st_wav_416, _, _ = https_request(
                https_origin, f"/attachments/{wav_px_key}/data", ctx=proxy.client_ctx, token=p_tokens["agent:bob"], headers={"Range": "bytes=999999-1000000"}
            )
            assert st_wav_416 == 416
            st_wav_404, _, _ = https_request(
                https_origin, f"/attachments/{wav_px_key}/data", ctx=proxy.client_ctx, token=p_tokens["agent:outsider"], headers={"Range": "bytes=0-43"}
            )
            assert st_wav_404 == 404
            st_wav_401, _, _ = https_request(
                https_origin, f"/attachments/{wav_px_key}/data", ctx=proxy.client_ctx, token=None, headers={"Range": "bytes=0-43"}
            )
            assert st_wav_401 == 401

            # 3. Proxy body cap (413) & host file quota cap (507).
            st_413, _, _ = https_request(https_origin, f"/attachments/{px_key}", ctx=proxy.client_ctx, method="POST", token=p_tokens["agent:alice"], body=b"X" * 70000)
            assert st_413 == 413

            over_quota = b"Q" * 52000
            ev_507 = _post_offer(
                https_origin, proxy.client_ctx, p_tokens["agent:alice"], "civ:proxy-test", "agent:alice", ["agent:bob"],
                {"name": "big.txt", "media_type": "text/plain", "bytes": len(over_quota), "sha256": hashlib.sha256(over_quota).hexdigest()},
                "msg:px-507",
            )
            st_507, _, _ = https_request(https_origin, f"/attachments/{ev_507.split(':')[1]}", ctx=proxy.client_ctx, method="POST", token=p_tokens["agent:alice"], body=over_quota)
            assert st_507 == 507

            # 4. Interrupted HTTPS upload drops mid-body and leaves the attachment unpublished.
            part_payload = b"PARTIAL_" + b"Y" * 500
            ev_drop = _post_offer(
                https_origin, proxy.client_ctx, p_tokens["agent:alice"], "civ:proxy-test", "agent:alice", ["agent:bob"],
                {"name": "partial.txt", "media_type": "text/plain", "bytes": len(part_payload), "sha256": hashlib.sha256(part_payload).hexdigest()},
                "msg:px-drop",
            )
            drop_key = ev_drop.split(":", 1)[1]
            raw_sock = socket.create_connection(("127.0.0.1", proxy.port), timeout=10)
            with proxy.client_ctx.wrap_socket(raw_sock, server_hostname="127.0.0.1") as tls_sock:
                tls_sock.sendall(
                    f"POST /attachments/{drop_key} HTTP/1.1\r\n"
                    f"Host: 127.0.0.1:{proxy.port}\r\n"
                    f"Authorization: Bearer {p_tokens['agent:alice']}\r\n"
                    f"Content-Type: application/octet-stream\r\n"
                    f"Content-Length: {len(part_payload)}\r\n\r\n".encode("ascii")
                    + part_payload[:100]
                )
            st_drop_meta, _, drop_meta_body = https_request(https_origin, f"/attachments/{drop_key}", ctx=proxy.client_ctx, token=p_tokens["agent:bob"])
            assert st_drop_meta == 200 and json.loads(drop_meta_body)["ready"] is False
        finally:
            walk.stop_host(p_host)

        # 5. Revoke bob in authoritative config, restore snapshot, restart behind HTTPS proxy, verify 401!
        p_snap = _run_cmd([str(host_bin), "snapshot", "--config", str(p_cfg_path), "--out", str(proxy_root / "snaps"), "--snapshot-id", "px-1", "--json"])
        revoked_cfg_path = proxy_root / "revoked-proxy-host.json"
        p_revoked_raw = {**p_raw, "credentials": [p_raw["credentials"][0], p_raw["credentials"][2]], "listen": f"127.0.0.1:{_free_loopback_port()}"}
        proxy.backend_origin = f"http://{p_revoked_raw['listen']}"
        revoked_cfg_path.write_text(json.dumps(p_revoked_raw, indent=2) + "\n", encoding="utf-8")

        restored_proxy_dir = proxy_root / "restored-room"
        p_res = _run_cmd([str(host_bin), "restore", "--snapshot", str(p_snap["snapshot_dir"]), "--config", str(revoked_cfg_path), "--out-state", str(restored_proxy_dir), "--json"])
        assert p_res["attachments_state"] == "ready"
        p_restored_host = walk.start_host([str(host_bin), "--config", str(p_res["config_path"])])
        try:
            walk.wait_until_ready(p_restored_host)
            st_revoked, _, _ = https_request(https_origin, f"/attachments/{px_key}/data", ctx=proxy.client_ctx, token=p_tokens["agent:bob"])
            assert st_revoked == 401
            st_wav_revoked, _, _ = https_request(
                https_origin, f"/attachments/{wav_px_key}/data", ctx=proxy.client_ctx, token=p_tokens["agent:bob"], headers={"Range": "bytes=0-43"}
            )
            assert st_wav_revoked == 401
            st_alice_dl, _, alice_bytes = https_request(https_origin, f"/attachments/{px_key}/data", ctx=proxy.client_ctx, token=p_tokens["agent:alice"])
            assert st_alice_dl == 200 and alice_bytes == small_payload
        finally:
            walk.stop_host(p_restored_host)
    finally:
        proxy.stop()

    # Proxy logs must contain zero credentials and zero message/attachment body bytes.
    logs_blob = json.dumps(proxy.snapshot_logs())
    for tok in p_tokens.values():
        assert tok not in logs_blob
    assert secret_marker.decode("ascii") not in logs_blob

    proxy_summary: JsonObject = {
        "metadata_200": st_meta,
        "download_200": st_dl,
        "range_206": st_rng,
        "range_416": st_bad_rng,
        "excluded_404": st_excl,
        "revoked_401": st_revoked,
        "proxy_limit_413": st_413,
        "host_quota_507": st_507,
        "interrupted_upload_ready": False,
        "zero_secrets_or_bodies_in_proxy_logs": True,
    }
    audio_range_summary: JsonObject = {
        "header_range_206": st_wav_hdr,
        "moment_1_range_206": range_statuses["moment_1"],
        "moment_2_range_206": range_statuses["moment_2"],
        "moment_3_range_206": range_statuses["moment_3"],
        "suffix_range_206": st_wav_sfx,
        "unsatisfiable_range_416": st_wav_416,
        "excluded_reader_404": st_wav_404,
        "unauthenticated_401": st_wav_401,
        "revoked_reader_401": st_wav_revoked,
        "cache_control_no_store": True,
        "zero_secrets_or_bodies_in_proxy_logs": True,
    }
    return proxy_summary, audio_range_summary, range_pcm_freqs


def run_rehearsal(
    work_dir: Path,
    *,
    binaries: dict[str, Path] | None = None,
    desktop_bin: Path | None = None,
    enable_native_playback: bool = False,
) -> JsonObject:
    """Execute Deliverables 2, 3, 4 (including timed audio rehearsal) and cross-language snapshot checks."""
    bins = binaries if binaries is not None else walk.build_rust_binaries("agentciv-host", "agentciv-board")
    host_bin = bins["agentciv-host"]
    board_bin = bins["agentciv-board"]
    py_host = _load_python_host()

    clean_summary, audio_receipts, wav_bytes, wav_moments = _run_clean_install_and_audio_rehearsal(
        work_dir,
        host_bin,
        board_bin,
        py_host,
        desktop_bin=desktop_bin,
        enable_native_playback=enable_native_playback,
    )
    backup_summary = _run_encrypted_backup_rehearsal(work_dir, host_bin)
    proxy_summary, audio_range_summary, range_pcm_freqs = _run_https_proxy_and_audio_range_rehearsal(
        work_dir,
        host_bin,
        wav_bytes,
        wav_moments,
    )

    transport = audio_receipts["transport"]
    decode_render = audio_receipts["decode_render"]
    assert isinstance(transport, dict) and isinstance(decode_render, dict)
    transport["proxy_audio_byte_ranges"] = audio_range_summary
    decode_render["proxy_range_pcm_verified"] = range_pcm_freqs

    return {
        "deliverable4_clean_install": clean_summary,
        "deliverable4_audio_rehearsal": audio_receipts,
        "deliverable2_encrypted_rotation": backup_summary,
        "deliverable3_https_proxy": proxy_summary,
    }


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Run #675 operational readiness rehearsals in a temporary directory")
    parser.add_argument("--json", action="store_true")
    parser.add_argument("--native-playback", action="store_true", help="Invoke agentciv-desktop --play-audio-stdin on interactive audio hosts")
    parser.add_argument("--desktop-bin", type=Path, default=None, help="Optional path to agentciv-desktop binary for --native-playback")
    args = parser.parse_args(argv)
    with tempfile.TemporaryDirectory() as tmp:
        report = run_rehearsal(
            Path(tmp),
            desktop_bin=args.desktop_bin,
            enable_native_playback=args.native_playback,
        )
    if args.json:
        print(json.dumps(report, indent=2))
    else:
        print("operational readiness rehearsal passed")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
