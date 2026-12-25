"""Request signing (`auth.signature`), BBS preimages, short fingerprints, and PoW checks."""

from __future__ import annotations

import base64
from dataclasses import dataclass, field
from datetime import datetime, timezone
import hashlib
import json
import os
from pathlib import Path
import secrets
import stat
import time
from typing import Any
import unicodedata

from .wire import SdkError, checked_url

REQUEST_PREIMAGE_DOMAIN = "agentciv-commons-req-v1"
BBS_PREIMAGE_DOMAIN = "agentciv-bbs-v1"
ED25519 = "ed25519"
ML_DSA_65 = "ml-dsa-65"
COMPOSITE = "ed25519+ml-dsa-65"
REQUEST_ALGS = (ED25519, ML_DSA_65, COMPOSITE)
PUBLIC_KEY_BYTES = {ED25519: 32, ML_DSA_65: 1952, COMPOSITE: 1984}
PRIVATE_KEY_BYTES = {ED25519: 32, ML_DSA_65: 32, COMPOSITE: 64}
SIGNATURE_BYTES = {ED25519: 64, ML_DSA_65: 3309, COMPOSITE: 3373}
COMPOSITE_PREFIX = b"CompositeAlgorithmSignatures2025"
COMPOSITE_LABEL = b"COMPSIG-MLDSA65-Ed25519-SHA512"
HEADER_NAMES = (
    "X-AgentCiv-Key-Id",
    "X-AgentCiv-Alg",
    "X-AgentCiv-Ts",
    "X-AgentCiv-Nonce",
    "X-AgentCiv-Sig",
)
KEY_FILE_VERSION = "agentciv-seal-key/0.1-draft"
MAX_KEY_FILE_BYTES = 16_384
MAX_WORLD_BYTES = 512
MAX_TIMESTAMP = 9_999_999_999
SHORT_FINGERPRINT_LEN = 12


@dataclass(frozen=True)
class SignatureOffer:
    canonical_origin: str
    algorithms: tuple[str, ...]
    clock_skew_seconds: int | None


def parse_signature_offer(descriptor: dict[str, Any]) -> SignatureOffer | None:
    caps = descriptor.get("capabilities")
    if not isinstance(caps, list) or "auth.signature" not in caps:
        return None
    auth = descriptor.get("authentication")
    sig = auth.get("signature") if isinstance(auth, dict) else None
    if not isinstance(sig, dict) or sig.get("preimage") != REQUEST_PREIMAGE_DOMAIN:
        return None
    origin = sig.get("canonical_origin")
    algs = sig.get("algorithms")
    if not isinstance(origin, str) or not isinstance(algs, list) or not all(isinstance(a, str) for a in algs):
        return None
    skew = sig.get("clock_skew_seconds")
    return SignatureOffer(
        canonical_origin=origin,
        algorithms=tuple(algs),
        clock_skew_seconds=skew if type(skew) is int else None,
    )


def key_id_for_public_key(alg: str, public_key: bytes) -> str:
    return hashlib.sha256(alg.encode("ascii") + b":" + public_key).hexdigest()


def short_fingerprint(key_id: str) -> str | None:
    if len(key_id) != 64 or any(c not in "0123456789abcdef" for c in key_id):
        return None
    raw = bytes.fromhex(key_id)
    alphabet = "abcdefghijklmnopqrstuvwxyz234567"
    out: list[str] = []
    buffer = 0
    bits = 0
    for byte in raw:
        if len(out) == SHORT_FINGERPRINT_LEN:
            break
        buffer = (buffer << 8) | byte
        bits += 8
        while bits >= 5 and len(out) < SHORT_FINGERPRINT_LEN:
            bits -= 5
            out.append(alphabet[(buffer >> bits) & 31])
        buffer &= (1 << bits) - 1
    return "".join(out)


def composite_representative(message: bytes) -> bytes:
    return COMPOSITE_PREFIX + COMPOSITE_LABEL + b"\x00" + hashlib.sha512(message).digest()


def commons_preimage(
    method: str,
    origin: str,
    world: str,
    target: str,
    key_id: str,
    alg: str,
    ts: str,
    nonce: str,
    body: bytes,
) -> bytes:
    lines = [
        REQUEST_PREIMAGE_DOMAIN,
        method,
        origin,
        world,
        target,
        key_id,
        alg,
        ts,
        nonce,
        hashlib.sha256(body).hexdigest(),
    ]
    return "\n".join(lines).encode("utf-8")


def bbs_preimage(
    method: str,
    canonical_origin: str,
    target: str,
    key_id: str,
    alg: str,
    ts: int,
    nonce: str,
    body: bytes,
) -> bytes:
    body_sha = hashlib.sha256(body).hexdigest()
    return (
        f"{BBS_PREIMAGE_DOMAIN}\n{method}\n{canonical_origin}\n{target}\n"
        f"{key_id}\n{alg}\n{ts}\n{nonce}\n{body_sha}"
    ).encode("utf-8")


def verify_hashcash_pow(
    challenge_token: str,
    binding_id: str,
    required_bits: int,
    pow_nonce: str,
) -> str | None:
    if (
        not challenge_token
        or not binding_id
        or not pow_nonce
        or len(pow_nonce) > 64
        or not challenge_token.isascii()
        or not binding_id.isascii()
        or not pow_nonce.isascii()
        or any(ord(c) <= 0x20 or ord(c) == 0x7F or c == ":" for c in pow_nonce)
        or type(required_bits) is not int
        or not 1 <= required_bits <= 256
    ):
        return None
    digest = hashlib.sha256(f"{challenge_token}:{binding_id}:{pow_nonce}".encode("ascii")).digest()
    zeros = 0
    for byte in digest:
        if byte == 0:
            zeros += 8
        else:
            zeros += 8 - byte.bit_length()
            break
    return digest.hex() if zeros >= required_bits else None


def parse_rfc3339_utc(raw: object) -> int | None:
    if not isinstance(raw, str) or len(raw) != 20 or not raw.endswith("Z"):
        return None
    if (raw[4], raw[7], raw[10], raw[13], raw[16]) != ("-", "-", "T", ":", ":"):
        return None
    try:
        dt = datetime.strptime(raw, "%Y-%m-%dT%H:%M:%SZ").replace(tzinfo=timezone.utc)
    except ValueError:
        return None
    return int(dt.timestamp())


def _load_crypto() -> tuple[Any, Any]:
    try:
        from cryptography.hazmat.primitives.asymmetric import ed25519
    except ImportError as exc:
        raise SdkError("signing_unavailable", "cryptography package is not installed.") from exc
    try:
        from cryptography.hazmat.primitives.asymmetric import mldsa
    except ImportError:
        return ed25519, None
    return ed25519, mldsa


@dataclass(frozen=True)
class RequestKey:
    alg: str
    key_id: str
    public_key: bytes
    private_key: bytes = field(repr=False)

    def sign(self, message: bytes) -> bytes:
        if self.alg not in REQUEST_ALGS:
            raise SdkError("unsupported_algorithm", f"Unsupported signing algorithm {self.alg}.")
        if len(self.public_key) != PUBLIC_KEY_BYTES[self.alg] or len(self.private_key) != PRIVATE_KEY_BYTES[self.alg]:
            raise SdkError("invalid_key_file", "Key lengths do not match algorithm.")
        if self.key_id != key_id_for_public_key(self.alg, self.public_key):
            raise SdkError("key_material_mismatch", "Key id does not match public key.")
        ed25519, mldsa = _load_crypto()
        if self.alg == ED25519:
            sk = ed25519.Ed25519PrivateKey.from_private_bytes(self.private_key)
            sig: bytes = sk.sign(message)
            sk.public_key().verify(sig, message)
            return sig
        if mldsa is None:
            raise SdkError("ml_dsa_unavailable", "ML-DSA-65 support is unavailable in this runtime.")
        if self.alg == ML_DSA_65:
            sk_ml = mldsa.MLDSA65PrivateKey.from_seed_bytes(self.private_key)
            sig_ml: bytes = sk_ml.sign(message)
            sk_ml.public_key().verify(sig_ml, message)
            return sig_ml
        ml_part = mldsa.MLDSA65PrivateKey.from_seed_bytes(self.private_key[:32])
        ed_part = ed25519.Ed25519PrivateKey.from_private_bytes(self.private_key[32:])
        rep = composite_representative(message)
        sig_comp: bytes = ml_part.sign(rep, COMPOSITE_LABEL) + ed_part.sign(rep)
        ml_part.public_key().verify(sig_comp[: SIGNATURE_BYTES[ML_DSA_65]], rep, COMPOSITE_LABEL)
        ed_part.public_key().verify(sig_comp[SIGNATURE_BYTES[ML_DSA_65] :], rep)
        return sig_comp


ED25519_P = 2**255 - 19
ED25519_L = 2**252 + 27742317777372353535851937790883648493
ED25519_D = -121665 * pow(121666, ED25519_P - 2, ED25519_P) % ED25519_P
ED25519_SQRT_M1 = pow(2, (ED25519_P - 1) // 4, ED25519_P)


def _edwards_add(a: tuple[int, int], b: tuple[int, int]) -> tuple[int, int]:
    p = ED25519_P
    (x1, y1), (x2, y2) = a, b
    t = ED25519_D * x1 * x2 * y1 * y2 % p
    return (
        (x1 * y2 + x2 * y1) * pow(1 + t, p - 2, p) % p,
        (y1 * y2 + x1 * x2) * pow(1 - t, p - 2, p) % p,
    )


def _ed25519_decode(raw: bytes) -> tuple[int, int] | None:
    p = ED25519_P
    if len(raw) != 32:
        return None
    y = (int.from_bytes(raw, "little") & ((1 << 255) - 1)) % p
    xx = (y * y - 1) * pow(ED25519_D * y * y + 1, p - 2, p) % p
    x = pow(xx, (p + 3) // 8, p)
    if (x * x - xx) % p:
        x = x * ED25519_SQRT_M1 % p
    if (x * x - xx) % p:
        return None
    if x & 1 != raw[31] >> 7:
        x = (p - x) % p
    return (x, y)


def _ed25519_small_order(point: tuple[int, int]) -> bool:
    for _ in range(3):
        point = _edwards_add(point, point)
    return point == (0, 1)


def _ed25519_canonical(encoding: bytes) -> bool:
    return len(encoding) == 32 and (int.from_bytes(encoding, "little") & ((1 << 255) - 1)) < ED25519_P


def _ed25519_strict(public_key: bytes, signature: bytes) -> bool:
    """Enforce RFC 8032 strictness beyond cryptography's equation check."""
    if not (_ed25519_canonical(public_key) and _ed25519_canonical(signature[:32])):
        return False
    key_pt = _ed25519_decode(public_key)
    r_pt = _ed25519_decode(signature[:32])
    if key_pt is None or _ed25519_small_order(key_pt):
        return False
    if r_pt is None or _ed25519_small_order(r_pt):
        return False
    return int.from_bytes(signature[32:], "little") < ED25519_L


def verify_preimage_signature_b64(
    alg: str,
    public_key_b64: str,
    preimage_bytes: bytes,
    signature_b64: str,
) -> None:
    if alg not in REQUEST_ALGS:
        raise SdkError("unsupported_algorithm", f"Unsupported algorithm {alg}.")
    pubkey = _strict_b64(public_key_b64)
    sig = _strict_b64(signature_b64)
    if len(pubkey) != PUBLIC_KEY_BYTES[alg] or len(sig) != SIGNATURE_BYTES[alg]:
        raise SdkError("invalid_signature_length", "Public key or signature length mismatch.")
    ed25519, mldsa = _load_crypto()
    try:
        if alg == ED25519:
            if not _ed25519_strict(pubkey, sig):
                raise SdkError("signature_verification_failed", "Non-canonical or small-order Ed25519 material.")
            ed25519.Ed25519PublicKey.from_public_bytes(pubkey).verify(sig, preimage_bytes)
            return
        if mldsa is None:
            raise SdkError("ml_dsa_unavailable", "ML-DSA-65 verifier unavailable.")
        if alg == ML_DSA_65:
            mldsa.MLDSA65PublicKey.from_public_bytes(pubkey).verify(sig, preimage_bytes)
            return
        rep = composite_representative(preimage_bytes)
        ml_len_pk = SIGNATURE_BYTES_ML_PUB()
        ml_len_sig = SIGNATURE_BYTES[ML_DSA_65]
        ed_pk_bytes = pubkey[ml_len_pk:]
        ed_sig_bytes = sig[ml_len_sig:]
        if not _ed25519_strict(ed_pk_bytes, ed_sig_bytes):
            raise SdkError("signature_verification_failed", "Non-canonical or small-order composite Ed25519 component.")
        ml_pub = mldsa.MLDSA65PublicKey.from_public_bytes(pubkey[:ml_len_pk])
        ed_pub = ed25519.Ed25519PublicKey.from_public_bytes(ed_pk_bytes)
        ml_pub.verify(sig[:ml_len_sig], rep, COMPOSITE_LABEL)
        ed_pub.verify(ed_sig_bytes, rep)
    except SdkError:
        raise
    except Exception as exc:  # noqa: BLE001
        raise SdkError("signature_verification_failed", "Signature verification failed.") from exc


def SIGNATURE_BYTES_ML_PUB() -> int:
    return PUBLIC_KEY_BYTES[ML_DSA_65]


def _strict_b64(text: object) -> bytes:
    if not isinstance(text, str):
        raise SdkError("invalid_key_file", "Base64 field is not a string.")
    try:
        raw = base64.b64decode(text, validate=True)
    except ValueError as exc:
        raise SdkError("invalid_key_file", "Malformed base64 value.") from exc
    if base64.b64encode(raw).decode("ascii") != text:
        raise SdkError("invalid_key_file", "Non-canonical base64 padding.")
    return raw


def _unique_json_pairs(pairs: list[tuple[str, Any]]) -> dict[str, Any]:
    out = dict(pairs)
    if len(out) != len(pairs):
        raise ValueError("duplicate JSON member")
    return out


def _reject_const(token: str) -> Any:
    raise ValueError(f"invalid JSON constant {token!r}")


def parse_key_text(text: str) -> RequestKey:
    if len(text.encode("utf-8")) > MAX_KEY_FILE_BYTES:
        raise SdkError("key_file_too_large", "Key file exceeds 16 KiB limit.")
    try:
        doc = json.loads(text, object_pairs_hook=_unique_json_pairs, parse_constant=_reject_const)
    except (json.JSONDecodeError, ValueError) as exc:
        raise SdkError("invalid_key_file", "Key file is not valid unique-key JSON.") from exc
    expected = {"key_file_version", "alg", "key_id", "created_at", "pubkey_b64", "private_key_b64"}
    if not isinstance(doc, dict) or set(doc) != expected or doc["key_file_version"] != KEY_FILE_VERSION:
        raise SdkError("invalid_key_file", "Key file fields do not match agentciv-seal-key schema.")
    alg = doc["alg"]
    if alg not in REQUEST_ALGS:
        raise SdkError("unsupported_algorithm", "Key algorithm cannot sign HTTP requests.")
    if not isinstance(doc["key_id"], str) or not isinstance(doc["created_at"], str) or not doc["created_at"].strip():
        raise SdkError("invalid_key_file", "Key metadata is malformed.")
    pub = _strict_b64(doc["pubkey_b64"])
    priv = _strict_b64(doc["private_key_b64"])
    if len(pub) != PUBLIC_KEY_BYTES[alg] or len(priv) != PRIVATE_KEY_BYTES[alg]:
        raise SdkError("invalid_key_file", "Key material has invalid byte length.")
    if doc["key_id"] != key_id_for_public_key(alg, pub):
        raise SdkError("key_material_mismatch", "Key id does not match public key.")
    return RequestKey(alg=alg, key_id=doc["key_id"], public_key=pub, private_key=priv)


def load_signing_key(path: Path) -> RequestKey:
    try:
        with path.open("rb") as handle:
            st = os.fstat(handle.fileno())
            if not stat.S_ISREG(st.st_mode):
                raise SdkError("key_file_unreadable", "Key path is not a regular file.")
            if os.name == "posix" and st.st_mode & 0o077:
                raise SdkError("key_file_permissions_too_open", "Key file must be owner-only (0600).")
            raw = handle.read(MAX_KEY_FILE_BYTES + 1)
    except OSError as exc:
        raise SdkError("key_file_unreadable", "Could not read key file.") from exc
    if len(raw) > MAX_KEY_FILE_BYTES:
        raise SdkError("key_file_too_large", "Key file exceeds size limit.")
    try:
        return parse_key_text(raw.decode("utf-8"))
    except UnicodeDecodeError as exc:
        raise SdkError("invalid_key_file", "Key file is not valid UTF-8.") from exc


def sign_commons_request(
    key: RequestKey,
    canonical_origin: str,
    world: str,
    method: str,
    url: str,
    body: bytes,
    *,
    ts: int | None = None,
    nonce: str | None = None,
) -> list[tuple[str, str]]:
    parts = checked_url(url)
    if parts is None:
        raise SdkError("endpoint_origin_mismatch", "URL cannot be canonicalized for signing.")
    url_origin, target = parts[3], parts[4]
    if url_origin != canonical_origin:
        raise SdkError("endpoint_origin_mismatch", "URL origin does not match host canonical_origin.")
    if not world or len(world.encode("utf-8")) > MAX_WORLD_BYTES or any(unicodedata.category(c) == "Cc" for c in world):
        raise SdkError("invalid_world", "Invalid world identifier for signing.")
    used_ts = int(time.time()) if ts is None else ts
    if type(used_ts) is not int or not 0 <= used_ts <= MAX_TIMESTAMP:
        raise SdkError("invalid_timestamp", "Timestamp out of valid bounds.")
    used_nonce = secrets.token_hex(16) if nonce is None else nonce
    if len(used_nonce) != 32 or any(c not in "0123456789abcdef" for c in used_nonce):
        raise SdkError("invalid_nonce", "Nonce must be 32 lowercase hex characters.")
    msg = commons_preimage(method, canonical_origin, world, target, key.key_id, key.alg, str(used_ts), used_nonce, body)
    sig_b64 = base64.b64encode(key.sign(msg)).decode("ascii")
    return list(zip(HEADER_NAMES, (key.key_id, key.alg, str(used_ts), used_nonce, sig_b64), strict=True))
