"""Operational readiness rehearsal helpers for self-hosted HTTP Commons (`#675`).

Exercises paired backup encryption and bounded-capacity rotation (Deliverable 2),
a loopback HTTPS reverse-proxy rehearsal without secret/body logging (Deliverable 3),
clean-install multi-format media E2E via `agentciv-host` and `agentciv-board` (Deliverable 4),
and cross-language Rust/Python snapshot interoperability.

Intended strictly for fictional local fixtures; never embeds operator keys,
paths, quotas, or real community data.
"""

from __future__ import annotations

import argparse
import base64
import datetime
import hashlib
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import importlib.util
import io
import ipaddress
import json
import os
from pathlib import Path
import shutil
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
JsonObject = dict[str, Any]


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


def make_pcm_wav(samples_count: int = 800, *, sample_rate: int = 8000, seed: str = "tone") -> bytes:
    """Build a valid mono 16-bit PCM RIFF/WAVE fixture without external audio tools."""
    pcm = incompressible_bytes(samples_count * 2, seed=seed)
    data_len = len(pcm)
    header = (
        b"RIFF"
        + struct.pack("<I", 36 + data_len)
        + b"WAVEfmt "
        + struct.pack("<IHHIIHH", 16, 1, 1, sample_rate, sample_rate * 2, 2, 16)
        + b"data"
        + struct.pack("<I", data_len)
    )
    return header + pcm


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


def _extract_bundle_tar(bundle_path: Path, key: bytes, dest_dir: Path) -> Path:
    doc = json.loads(bundle_path.read_text(encoding="utf-8"))
    if doc.get("format") != BACKUP_FORMAT:
        raise ValueError("unexpected encrypted backup format")
    snap_id = str(doc["snapshot_id"])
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
    key = resolved_key.read_bytes()
    if len(key) != 32:
        raise ValueError("operator key must be 32 raw bytes")
    if keep_generations < 1:
        raise ValueError("keep_generations must be >= 1")

    resolved_archive.mkdir(parents=True, exist_ok=True)
    manifest = json.loads((snapshot_dir / "manifest.json").read_text(encoding="utf-8"))
    snap_id = str(manifest["snapshot_id"])
    world_id = str(manifest["world_id"])
    dest_file = resolved_archive / f"{snap_id}.backup.json"
    if dest_file.exists():
        raise ValueError(f"encrypted backup already exists: {dest_file}")

    existing_backups = sorted(
        (p for p in resolved_archive.glob("*.backup.json") if p.is_file()),
        key=lambda p: (p.stat().st_mtime_ns, p.name),
    )
    existing_bytes = sum(p.stat().st_size for p in existing_backups)

    tar_buf = io.BytesIO()
    with tarfile.open(fileobj=tar_buf, mode="w:") as tf:
        tf.add(snapshot_dir, arcname=snap_id, recursive=True)
    raw_tar = tar_buf.getvalue()

    aad = json.dumps(
        {"format": BACKUP_FORMAT, "snapshot_id": snap_id, "world_id": world_id},
        sort_keys=True,
        separators=(",", ":"),
    ).encode("utf-8")
    nonce = os.urandom(12)
    ciphertext = AESGCM(key).encrypt(nonce, raw_tar, aad)
    envelope = json.dumps({
        "format": BACKUP_FORMAT,
        "snapshot_id": snap_id,
        "world_id": world_id,
        "nonce_b64": base64.b64encode(nonce).decode("ascii"),
        "ciphertext_b64": base64.b64encode(ciphertext).decode("ascii"),
        "ciphertext_sha256": hashlib.sha256(ciphertext).hexdigest(),
        "uncompressed_bytes": len(raw_tar),
    }, indent=2).encode("utf-8") + b"\n"

    staging_overhead = len(raw_tar)
    projected_bytes = existing_bytes + len(envelope) + staging_overhead
    if projected_bytes > budget_bytes:
        raise RuntimeError(
            f"backup_budget_exceeded: needed {projected_bytes} bytes "
            f"(existing={existing_bytes}, new={len(envelope)}, staging={staging_overhead}) > budget={budget_bytes}; "
            "retaining prior known-good backups unchanged"
        )

    staging_file = resolved_archive / f".staging-{snap_id}-{os.getpid()}.tmp"
    try:
        fd = os.open(staging_file, os.O_WRONLY | os.O_CREAT | os.O_EXCL | getattr(os, "O_BINARY", 0), 0o600)
        try:
            half = len(envelope) // 2
            os.write(fd, envelope[:half])
            if interrupt_before_finalize:
                raise RuntimeError("simulated backup interruption before finalize; prior backups retained")
            os.write(fd, envelope[half:])
            os.fsync(fd)
        finally:
            os.close(fd)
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


class LoopbackHttpsProxy:
    """Terminating loopback HTTPS reverse proxy enforcing body limits, no-store, and scrubbed metadata logs."""

    def __init__(self, backend_origin: str, cert_dir: Path, *, max_request_bytes: int) -> None:
        self.backend_origin = backend_origin.rstrip("/")
        self.max_request_bytes = max_request_bytes
        self.cert_path, self.key_path = _self_signed_tls_files(cert_dir)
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
                    if req_bytes > proxy.max_request_bytes:
                        self._send_local(413, b'{"code":"proxy_body_too_large"}')
                        proxy.logs.append({"method": method, "path": self.path, "status": 413, "bytes": req_bytes})
                        return
                    body = self.rfile.read(req_bytes)

                fwd_headers: dict[str, str] = {}
                for header_name in ("Authorization", "Content-Type", "Range", "Accept", "AgentCiv-If-Prefix-Sha256", "AgentCiv-If-Prefix-Cursor"):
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

                proxy.logs.append({"method": method, "path": self.path, "status": status, "bytes": req_bytes})
                self.send_response(status)
                for h_name, h_val in resp_headers:
                    if h_name.lower() in ("content-type", "content-range", "accept-ranges", "retry-after"):
                        self.send_header(h_name, h_val)
                self.send_header("Cache-Control", "no-store")
                self.send_header("Content-Length", str(len(resp_body)))
                self.send_header("Connection", "close")
                self.end_headers()
                self.wfile.write(resp_body)

            def _send_local(self, status: int, body: bytes) -> None:
                self.send_response(status)
                self.send_header("Content-Type", "application/json")
                self.send_header("Cache-Control", "no-store")
                self.send_header("Content-Length", str(len(body)))
                self.send_header("Connection", "close")
                self.end_headers()
                self.wfile.write(body)

            def do_GET(self) -> None:  # noqa: N802
                self._forward("GET")

            def do_POST(self) -> None:  # noqa: N802
                self._forward("POST")

        class _QuietTlsServer(ThreadingHTTPServer):
            def handle_error(self, request: object, client_address: object) -> None:
                return

        self.server = _QuietTlsServer(("127.0.0.1", 0), Handler)
        ctx = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
        ctx.load_cert_chain(certfile=str(self.cert_path), keyfile=str(self.key_path))
        self.server.socket = ctx.wrap_socket(self.server.socket, server_side=True)
        self.port = int(self.server.server_address[1])
        self.origin = f"https://127.0.0.1:{self.port}"
        self.client_ctx = ssl.create_default_context(cafile=str(self.cert_path))
        self._thread = threading.Thread(target=self.server.serve_forever, daemon=True)

    def start(self) -> str:
        self._thread.start()
        return self.origin

    def stop(self) -> None:
        self.server.shutdown()
        self.server.server_close()
        self._thread.join(timeout=5)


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


def run_rehearsal(work_dir: Path, *, binaries: dict[str, Path] | None = None) -> JsonObject:
    """Execute Deliverables 2, 3, 4 and cross-language Rust/Python snapshot checks end to end."""
    bins = binaries if binaries is not None else walk.build_rust_binaries("agentciv-host", "agentciv-board")
    host_bin = bins["agentciv-host"]
    board_bin = bins["agentciv-board"]
    py_host = _load_python_host()

    results: JsonObject = {}

    # ------------------------------------------------------------------
    # Part 1: Clean-install multi-format media E2E + restart + cross-lang snapshot
    # ------------------------------------------------------------------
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
        "--attachments-dir", str(att_dir),
        "--port", str(port),
        "--json",
    ])
    cfg_path = Path(str(init_rep["config_path"]))
    cfg_data = json.loads(cfg_path.read_text(encoding="utf-8"))
    alice_cfg = Path(str(init_rep["clients"][0]["client_file"]))
    bob_cfg = Path(str(init_rep["clients"][1]["client_file"]))
    carol_cfg = Path(str(init_rep["clients"][2]["client_file"]))
    alice_state = clean_root / "state-alice"
    bob_state = clean_root / "state-bob"
    carol_state = clean_root / "state-carol"

    # Original PNG includes a tEXt metadata chunk; agentciv-board normalizes it to stripped RGBA.
    src_dir = clean_root / "fixtures"
    src_dir.mkdir(parents=True)
    raw_png = make_rgba_png(8, 8, seed="clean-photo", extra_text_chunk="camera-exif-tag")
    png_file = src_dir / "sketch.png"
    png_file.write_bytes(raw_png)
    md_bytes = b"# Studio Notes\nLine two.\nLine three.\n"
    md_file = src_dir / "notes.md"
    md_file.write_bytes(md_bytes)
    wav_bytes = make_pcm_wav(800, seed="studio-chime")
    wav_file = src_dir / "chime.wav"
    wav_file.write_bytes(wav_bytes)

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
        wav_ev, _ = board_post_and_upload(alice_cfg, alice_state, ["agent:bob", "agent:carol"], wav_file)

        # Normalized PNG digest differs from unstripped source PNG yet matches normalized bytes.
        norm_sha = str(png_info["file"]["sha256"])
        raw_sha = hashlib.sha256(raw_png).hexdigest()
        assert norm_sha != raw_sha

        out_dl = clean_root / "downloads"
        out_dl.mkdir()
        saved_png = out_dl / "bob-sketch.png"
        saved_md = out_dl / "carol-notes.md"
        saved_wav = out_dl / "bob-chime.wav"
        _run_cmd([str(board_bin), "file", "save", png_ev, str(saved_png), "--config", str(bob_cfg), "--state-dir", str(bob_state), "--json"])
        _run_cmd([str(board_bin), "file", "save", md_ev, str(saved_md), "--config", str(carol_cfg), "--state-dir", str(carol_state), "--json"])
        _run_cmd([str(board_bin), "file", "save", wav_ev, str(saved_wav), "--config", str(bob_cfg), "--state-dir", str(bob_state), "--json"])
        assert hashlib.sha256(saved_png.read_bytes()).hexdigest() == norm_sha
        assert saved_md.read_bytes() == md_bytes
        assert saved_wav.read_bytes() == wav_bytes
    finally:
        walk.stop_host(server)

    # Restart host and confirm attachments + chat survive cleanly.
    restarted = walk.start_host([str(host_bin), "--config", str(cfg_path)])
    try:
        walk.wait_until_ready(restarted)
        saved_md_after = clean_root / "downloads" / "carol-notes-after.md"
        _run_cmd([str(board_bin), "file", "save", md_ev, str(saved_md_after), "--config", str(carol_cfg), "--state-dir", str(carol_state), "--json"])
        assert saved_md_after.read_bytes() == md_bytes
    finally:
        walk.stop_host(restarted)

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

    results["deliverable4_clean_install"] = {
        "normalized_png_differs_from_source": True,
        "restarted_verified": True,
        "disabled_files_refusal_code": "files_unavailable",
        "cross_language_rust_to_py_verify": bool(py_ver["ok"]),
        "cross_language_py_to_rust_verify": bool(rust_ver_py["ok"]),
    }

    # ------------------------------------------------------------------
    # Part 2: Deliverable 2 Encrypted Backup & Bounded-Capacity Rotation (incompressible data)
    # ------------------------------------------------------------------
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

    results["deliverable2_encrypted_rotation"] = {
        "gen1_encrypted_bytes": b1["encrypted_envelope_bytes"],
        "gen2_encrypted_bytes": b2["encrypted_envelope_bytes"],
        "gen2_staging_overhead_bytes": b2["staging_overhead_bytes"],
        "budget_refusal_retained_prior": True,
        "interruption_retained_prior": True,
        "decrypted_gen2_verified": bool(ver_gen2["ok"]),
    }

    # ------------------------------------------------------------------
    # Part 3: Deliverable 3 Loopback HTTPS Reverse Proxy Rehearsal
    # ------------------------------------------------------------------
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
    # Bound max_file_bytes tightly (1024 bytes) so quota refusal (507) triggers cleanly.
    p_raw["attachments"]["max_file_bytes"] = 1024
    p_raw["attachments"]["max_account_bytes"] = 2048
    p_raw["attachments"]["max_total_bytes"] = 4096
    p_cfg_path.write_text(json.dumps(p_raw, indent=2) + "\n", encoding="utf-8")
    p_tokens = {c["principal"]: c["token"] for c in p_raw["credentials"]}

    backend_origin = f"http://127.0.0.1:{p_port}"
    proxy = LoopbackHttpsProxy(backend_origin, proxy_root, max_request_bytes=8192)
    https_origin = proxy.start()
    p_raw["public_origin"] = https_origin
    p_cfg_path.write_text(json.dumps(p_raw, indent=2) + "\n", encoding="utf-8")

    secret_marker = b"SECRET_BODY_DO_NOT_LOG_IN_PROXY"
    small_payload = b"HTTPS proxy payload line: " + secret_marker + b" end.\n"
    p_host = walk.start_host([str(host_bin), "--config", str(p_cfg_path)])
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

        # 1. Metadata & full download & Range (206 / 416) & excluded reader (404).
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

        # 2. Proxy body cap (413) & host file quota cap (507).
        st_413, _, _ = https_request(https_origin, f"/attachments/{px_key}", ctx=proxy.client_ctx, method="POST", token=p_tokens["agent:alice"], body=b"X" * 9000)
        assert st_413 == 413

        over_quota = b"Q" * 1500
        ev_507 = _post_offer(
            https_origin, proxy.client_ctx, p_tokens["agent:alice"], "civ:proxy-test", "agent:alice", ["agent:bob"],
            {"name": "big.txt", "media_type": "text/plain", "bytes": len(over_quota), "sha256": hashlib.sha256(over_quota).hexdigest()},
            "msg:px-507",
        )
        st_507, _, _ = https_request(https_origin, f"/attachments/{ev_507.split(':')[1]}", ctx=proxy.client_ctx, method="POST", token=p_tokens["agent:alice"], body=over_quota)
        assert st_507 == 507

        # 3. Interrupted HTTPS upload drops mid-body and leaves the attachment unpublished.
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

    # 4. Revoke bob in authoritative config, restore snapshot, restart behind HTTPS proxy, verify 401!
    p_snap = _run_cmd([str(host_bin), "snapshot", "--config", str(p_cfg_path), "--out", str(proxy_root / "snaps"), "--snapshot-id", "px-1", "--json"])
    revoked_cfg_path = proxy_root / "revoked-proxy-host.json"
    p_revoked_raw = {**p_raw, "credentials": [p_raw["credentials"][0], p_raw["credentials"][2]], "listen": f"127.0.0.1:{_free_loopback_port()}"}
    # Update backend port proxy points to for restored host!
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
        st_alice_dl, _, alice_bytes = https_request(https_origin, f"/attachments/{px_key}/data", ctx=proxy.client_ctx, token=p_tokens["agent:alice"])
        assert st_alice_dl == 200 and alice_bytes == small_payload
    finally:
        walk.stop_host(p_restored_host)
        proxy.stop()

    # Proxy logs must contain zero credentials and zero message/attachment body bytes.
    logs_blob = json.dumps(proxy.logs)
    for tok in p_tokens.values():
        assert tok not in logs_blob
    assert secret_marker.decode("ascii") not in logs_blob

    results["deliverable3_https_proxy"] = {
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
    return results


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Run #675 operational readiness rehearsals in a temporary directory")
    parser.add_argument("--json", action="store_true")
    args = parser.parse_args(argv)
    with tempfile.TemporaryDirectory() as tmp:
        report = run_rehearsal(Path(tmp))
    if args.json:
        print(json.dumps(report, indent=2))
    else:
        print("operational readiness rehearsal passed")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
