"""Reference client signer for optional signed HTTP Commons requests (docs/SIGNED_REQUESTS.md).

A single file for standard library clients. It builds the ten-line `agentciv-commons-req-v1`
preimage and the five `X-AgentCiv-*` headers, and signs in one of two ways:

- `sign_request` signs in process with a key file made by `keygen.py` or `agentciv-archive keygen`. That needs
  the third-party `cryptography` package: Ed25519 works with any recent release, and
  `ml-dsa-65` and the recommended composite `ed25519+ml-dsa-65` need a release with ML-DSA
  (48.0.0 or later wheels). It is imported only for cryptographic operations.
- `sign_request_with_cli` runs `agentciv-archive sign-request` and needs only the standard
  library and that binary (built with `pq-seal`, as release binaries are, for the two
  post-quantum algorithms).

Both check the signature before returning it. Neither contacts the network: the caller sends
the request with exactly the method, URL, and body bytes that were signed, plus the returned
headers, and with no `Authorization` header. A signature shows only that the key holder
authorized these bytes for one world, endpoint, and moment; it is not identity or authority.
"""

from __future__ import annotations

import base64
import hashlib
import ipaddress
import json
import os
import secrets
import stat
import subprocess
import tempfile
import time
import unicodedata
from collections.abc import Callable
from dataclasses import dataclass, field
from pathlib import Path
from typing import Any

DOMAIN = "agentciv-commons-req-v1"
ED25519 = "ed25519"
ML_DSA_65 = "ml-dsa-65"
COMPOSITE = "ed25519+ml-dsa-65"
RECOMMENDED_ALG = COMPOSITE
REQUEST_ALGS = (COMPOSITE, ED25519, ML_DSA_65)
HEADER_NAMES = ("X-AgentCiv-Key-Id", "X-AgentCiv-Alg", "X-AgentCiv-Ts", "X-AgentCiv-Nonce", "X-AgentCiv-Sig")
KEY_FILE_VERSION = "agentciv-archive-seal-key/0.1-draft"
MAX_KEY_FILE_BYTES = 16 * 1024
MAX_TARGET_BYTES = 8192
MAX_WORLD_BYTES = 1024
MAX_TIMESTAMP = 999_999_999_999
# RFC 10073 Section 2.2 prefix and the Section 6 label for id-MLDSA65-Ed25519-SHA512.
COMPOSITE_PREFIX = b"CompositeAlgorithmSignatures2025"
COMPOSITE_LABEL = b"COMPSIG-MLDSA65-Ed25519-SHA512"
PRIVATE_KEY_BYTES = {ED25519: 32, ML_DSA_65: 32, COMPOSITE: 64}
PUBLIC_KEY_BYTES = {ED25519: 32, ML_DSA_65: 1952, COMPOSITE: 1984}
SIGNATURE_BYTES = {ED25519: 64, ML_DSA_65: 3309, COMPOSITE: 3373}
CLI_TIMEOUT_SECONDS = 60


class SigningError(ValueError):
    """A request that cannot be signed. `code` matches the Rust signer's codes where they overlap."""

    def __init__(self, code: str) -> None:
        super().__init__(code)
        self.code = code


def _is_lower_hex(text: str, length: int) -> bool:
    return len(text) == length and all(char in "0123456789abcdef" for char in text)


def is_canonical_origin(text: str) -> bool:
    """Lowercase `http` or `https`, a lowercase DNS-style host or bracketed IPv6 literal, and an
    optional port without leading zeros that is not the scheme's default. Nothing else."""
    for scheme in ("https", "http"):
        prefix = f"{scheme}://"
        if text.startswith(prefix):
            rest = text[len(prefix) :]
            break
    else:
        return False
    port: str | None
    if rest.startswith("["):
        literal, closed, after = rest[1:].partition("]")
        if not closed or not literal or "%" in literal or any(char not in "0123456789abcdef:." for char in literal):
            return False
        try:
            ipaddress.IPv6Address(literal)
        except ValueError:
            return False
        if after and not after.startswith(":"):
            return False
        port = after[1:] if after else None
    else:
        host, colon, port_text = rest.partition(":")
        port = port_text if colon else None
        labels = host.split(".")
        if not host or not all(label and all(char in "abcdefghijklmnopqrstuvwxyz0123456789-" for char in label) for label in labels):
            return False
    if port is None:
        return True
    default = "443" if scheme == "https" else "80"
    return (
        0 < len(port) <= 5 and port.isascii() and port.isdigit() and not port.startswith("0")
        and int(port) <= 65535 and port != default
    )


def is_request_target(text: str) -> bool:
    """Origin form, visible ASCII, no `#`: bytes an HTTP client sends unchanged."""
    return (
        text.startswith("/") and len(text) <= MAX_TARGET_BYTES
        and all(0x21 <= ord(char) <= 0x7E and char != "#" for char in text)
    )


def split_url(url: str) -> tuple[str, str]:
    """The canonical origin and the request-target as sent. Scheme and host are lowercased and a
    default port dropped; the path and query are kept exactly, percent-encoding included."""
    if not url.isascii():
        raise SigningError("invalid_url")
    scheme, separator, rest = url.partition("://")
    scheme = scheme.lower()
    if not separator or scheme not in ("http", "https") or "#" in url:
        raise SigningError("invalid_url")
    cut = min((index for index in (rest.find("/"), rest.find("?")) if index >= 0), default=len(rest))
    authority, remainder = rest[:cut].lower(), rest[cut:]
    if not authority or "@" in authority:
        raise SigningError("invalid_url")
    default_port = "443" if scheme == "https" else "80"
    if authority.startswith("["):
        literal, closed, after = authority[1:].partition("]")
        if not closed:
            raise SigningError("invalid_url")
        if after == f":{default_port}":
            authority = f"[{literal}]"
    else:
        host_part, colon, port_part = authority.partition(":")
        if colon and port_part == default_port:
            authority = host_part
    origin = f"{scheme}://{authority}"
    target = remainder if remainder.startswith("/") else f"/{remainder}"
    if not is_canonical_origin(origin) or target.endswith("?") or not is_request_target(target):
        raise SigningError("invalid_url")
    return origin, target


def key_id(alg: str, public_key: bytes) -> str:
    return hashlib.sha256(alg.encode("ascii") + b":" + public_key).hexdigest()


def preimage(
    method: str, origin: str, world: str, target: str, key: str, alg: str, ts: str, nonce: str, body: bytes
) -> bytes:
    """The ten lines joined by a single line feed, with no trailing newline."""
    lines = [DOMAIN, method, origin, world, target, key, alg, ts, nonce, hashlib.sha256(body).hexdigest()]
    return "\n".join(lines).encode("utf-8")


def composite_representative(message: bytes) -> bytes:
    """RFC 10073 `M' = Prefix || Label || len(ctx) || ctx || SHA-512(M)` with an empty `ctx`."""
    return COMPOSITE_PREFIX + COMPOSITE_LABEL + b"\x00" + hashlib.sha512(message).digest()


def _crypto() -> tuple[Any, Any]:
    try:
        from cryptography.hazmat.primitives.asymmetric import ed25519
    except ImportError as error:
        raise SigningError("signing_unavailable") from error
    try:
        from cryptography.hazmat.primitives.asymmetric import mldsa
    except ImportError:
        return ed25519, None
    return ed25519, mldsa


def ml_dsa_available() -> bool:
    """Whether in-process signing can use `ml-dsa-65` and `ed25519+ml-dsa-65`."""
    try:
        _, mldsa = _crypto()
        if mldsa is None:
            return False
        mldsa.MLDSA65PrivateKey.from_seed_bytes(bytes(32))
    except Exception:  # noqa: BLE001 - an unsupported backend raises its own types
        return False
    return True


@dataclass(frozen=True)
class RequestKey:
    """A request signing key in the archive key file format."""

    alg: str
    key_id: str
    public_key: bytes
    private_key: bytes = field(repr=False)

    def registration(self) -> dict[str, str]:
        """The public key in the host credential form, for `credentials[].public_keys`."""
        return {"alg": self.alg, "public_key_b64": base64.b64encode(self.public_key).decode("ascii")}

    def _signer(self) -> tuple[Callable[[bytes], bytes], Callable[[bytes, bytes], None], bytes]:
        if self.alg not in REQUEST_ALGS:
            raise SigningError("unsupported_algorithm")
        if len(self.public_key) != PUBLIC_KEY_BYTES[self.alg] or len(self.private_key) != PRIVATE_KEY_BYTES[self.alg]:
            raise SigningError("invalid_key_file")
        ed25519, mldsa = _crypto()
        if self.alg != ED25519 and (mldsa is None or not ml_dsa_available()):
            raise SigningError("ml_dsa_unavailable")
        if self.key_id != key_id(self.alg, self.public_key):
            raise SigningError("key_material_mismatch")
        if self.alg == ED25519:
            ed_key = ed25519.Ed25519PrivateKey.from_private_bytes(self.private_key)
            public = ed_key.public_key()

            def verify_ed(signature: bytes, message: bytes) -> None:
                public.verify(signature, message)

            return ed_key.sign, verify_ed, public.public_bytes_raw()
        if self.alg == ML_DSA_65:
            ml_key = mldsa.MLDSA65PrivateKey.from_seed_bytes(self.private_key)
            ml_public = ml_key.public_key()

            def verify_ml(signature: bytes, message: bytes) -> None:
                ml_public.verify(signature, message)

            return ml_key.sign, verify_ml, ml_public.public_bytes_raw()
        ml_part = mldsa.MLDSA65PrivateKey.from_seed_bytes(self.private_key[:32])
        ed_part = ed25519.Ed25519PrivateKey.from_private_bytes(self.private_key[32:])
        ml_public_part, ed_public_part = ml_part.public_key(), ed_part.public_key()

        def sign_composite(message: bytes) -> bytes:
            representative = composite_representative(message)
            signature: bytes = ml_part.sign(representative, COMPOSITE_LABEL) + ed_part.sign(representative)
            return signature

        def verify_composite(signature: bytes, message: bytes) -> None:
            representative = composite_representative(message)
            ml_public_part.verify(signature[: SIGNATURE_BYTES[ML_DSA_65]], representative, COMPOSITE_LABEL)
            ed_public_part.verify(signature[SIGNATURE_BYTES[ML_DSA_65] :], representative)

        public_bytes = ml_public_part.public_bytes_raw() + ed_public_part.public_bytes_raw()
        return sign_composite, verify_composite, public_bytes

    def sign(self, message: bytes) -> bytes:
        """Sign `message` and check the signature before returning it."""
        signer, verifier, derived = self._signer()
        if derived != self.public_key:
            raise SigningError("key_material_mismatch")
        signature = signer(message)
        if len(signature) != SIGNATURE_BYTES[self.alg]:
            raise SigningError("signing_failed")
        try:
            verifier(signature, message)
        except Exception as error:  # noqa: BLE001 - cryptography raises InvalidSignature
            raise SigningError("self_verification_failed") from error
        return signature


def generate_key(alg: str = RECOMMENDED_ALG) -> RequestKey:
    """Generate a request or grant signing key. Never substitute a different algorithm."""
    if alg not in REQUEST_ALGS:
        raise SigningError("unsupported_algorithm")
    ed25519, mldsa = _crypto()
    if alg != ED25519 and not ml_dsa_available():
        raise SigningError("ml_dsa_unavailable")
    try:
        seed = secrets.token_bytes(PRIVATE_KEY_BYTES[alg])
    except OSError as error:
        raise SigningError("randomness_unavailable") from error

    # RFC 10073 puts ML-DSA first in the private and public encodings.
    from cryptography.exceptions import UnsupportedAlgorithm

    try:
        public = b""
        if alg != ED25519:
            public += mldsa.MLDSA65PrivateKey.from_seed_bytes(seed[:32]).public_key().public_bytes_raw()
        if alg != ML_DSA_65:
            public += ed25519.Ed25519PrivateKey.from_private_bytes(seed[-32:]).public_key().public_bytes_raw()
    except UnsupportedAlgorithm as error:
        raise SigningError("unsupported_algorithm") from error
    return RequestKey(alg, key_id(alg, public), public, seed)


def _strict_b64(text: object) -> bytes:
    if not isinstance(text, str):
        raise SigningError("invalid_key_file")
    try:
        decoded = base64.b64decode(text, validate=True)
    except ValueError as error:
        raise SigningError("invalid_key_file") from error
    if base64.b64encode(decoded).decode("ascii") != text:
        raise SigningError("invalid_key_file")
    return decoded


class _DuplicateMember(ValueError):
    """A JSON object names one member twice."""


def _unique_members(pairs: list[tuple[str, Any]]) -> dict[str, Any]:
    """Refuse a repeated member, as the Rust key file reader does, instead of keeping the last."""
    document = dict(pairs)
    if len(document) != len(pairs):
        raise _DuplicateMember("duplicate member")
    return document


def _reject_constant(token: str) -> Any:
    raise ValueError(f"non-standard JSON constant {token!r}")


def parse_key_file(text: str) -> RequestKey:
    """Parse an `agentciv-archive keygen` key file and check it describes one request key."""
    if len(text.encode("utf-8")) > MAX_KEY_FILE_BYTES:
        raise SigningError("key_file_too_large")
    try:
        document = json.loads(
            text, object_pairs_hook=_unique_members, parse_constant=_reject_constant
        )
    except (json.JSONDecodeError, _DuplicateMember, ValueError) as error:
        raise SigningError("invalid_key_file") from error
    names = {"key_file_version", "alg", "key_id", "created_at", "pubkey_b64", "private_key_b64"}
    if not isinstance(document, dict) or set(document) != names or document["key_file_version"] != KEY_FILE_VERSION:
        raise SigningError("invalid_key_file")
    if not isinstance(document["created_at"], str) or not document["created_at"].strip():
        raise SigningError("invalid_key_file")
    if not isinstance(document["key_id"], str):
        raise SigningError("invalid_key_file")
    alg = document["alg"]
    if alg not in REQUEST_ALGS:
        raise SigningError("unsupported_algorithm")
    public_key = _strict_b64(document["pubkey_b64"])
    private_key = _strict_b64(document["private_key_b64"])
    if len(public_key) != PUBLIC_KEY_BYTES[alg] or len(private_key) != PRIVATE_KEY_BYTES[alg]:
        raise SigningError("invalid_key_file")
    if document["key_id"] != key_id(alg, public_key):
        raise SigningError("key_material_mismatch")
    return RequestKey(alg, document["key_id"], public_key, private_key)


def load_key(path: Path) -> RequestKey:
    """Read a key file. On POSIX it must be a regular file with no group or other permission bits."""
    try:
        with path.open("rb") as handle:
            status = os.fstat(handle.fileno())
            if not stat.S_ISREG(status.st_mode):
                raise SigningError("key_file_unreadable")
            if os.name == "posix" and status.st_mode & 0o077:
                raise SigningError("key_file_permissions_too_open")
            raw = handle.read(MAX_KEY_FILE_BYTES + 1)
    except OSError as error:
        raise SigningError("key_file_unreadable") from error
    if len(raw) > MAX_KEY_FILE_BYTES:
        raise SigningError("key_file_too_large")
    try:
        return parse_key_file(raw.decode("utf-8"))
    except UnicodeDecodeError as error:
        raise SigningError("invalid_key_file") from error


def _check(method: str, origin: str, world: str, target: str, ts: int, nonce: str) -> None:
    if not (0 < len(method) <= 16 and method.isascii() and method.isalpha() and method.isupper()):
        raise SigningError("invalid_method")
    if not is_canonical_origin(origin):
        raise SigningError("invalid_origin")
    if not world or len(world.encode("utf-8")) > MAX_WORLD_BYTES or any(unicodedata.category(char) == "Cc" for char in world):
        raise SigningError("invalid_world")
    if not is_request_target(target):
        raise SigningError("invalid_target")
    # `bool` is an `int` subclass and `float` formats with a point; neither is a timestamp.
    if type(ts) is not int or not 0 <= ts <= MAX_TIMESTAMP:
        raise SigningError("invalid_timestamp")
    if not _is_lower_hex(nonce, 32):
        raise SigningError("invalid_nonce")


def sign_request(
    key: RequestKey,
    method: str,
    url: str,
    world: str,
    body: bytes = b"",
    *,
    origin: str | None = None,
    ts: int | None = None,
    nonce: str | None = None,
) -> list[tuple[str, str]]:
    """Sign one request in process and return the five headers in contract order.

    `world` is the world descriptor `id`. `origin` defaults to the URL's origin and must equal
    the host's `authentication.signature.canonical_origin`. `ts` defaults to the clock and
    `nonce` to 128 fresh bits; pass them only to reproduce a recorded request.
    """
    url_origin, target = split_url(url)
    used_origin = url_origin if origin is None else origin
    used_ts = int(time.time()) if ts is None else ts
    used_nonce = secrets.token_hex(16) if nonce is None else nonce
    _check(method, used_origin, world, target, used_ts, used_nonce)
    stamp = str(used_ts)
    message = preimage(method, used_origin, world, target, key.key_id, key.alg, stamp, used_nonce, body)
    signature = base64.b64encode(key.sign(message)).decode("ascii")
    return list(zip(HEADER_NAMES, (key.key_id, key.alg, stamp, used_nonce, signature), strict=True))


def sign_request_with_cli(
    archive: Path,
    key_file: Path,
    method: str,
    url: str,
    world: str,
    body: bytes = b"",
    *,
    origin: str | None = None,
    ts: int | None = None,
    nonce: str | None = None,
) -> list[tuple[str, str]]:
    """Sign one request with `agentciv-archive sign-request` and return the five headers.

    Only the standard library is needed. The body is passed through a private temporary file.
    A failure raises `SigningError` with the command's one-line code.
    """
    key_arg = str(key_file)
    if key_arg.startswith("-"):
        key_arg = f".{os.sep}{key_arg}"
    with tempfile.TemporaryDirectory() as directory:
        body_path = Path(directory) / "body"
        body_path.write_bytes(body)
        argv = [str(archive), "sign-request", key_arg, "--method", method, "--url", url, "--world", world, "--body", str(body_path)]
        for flag, value in (("--origin", origin), ("--ts", None if ts is None else str(ts)), ("--nonce", nonce)):
            if value is not None:
                argv += [flag, value]
        try:
            completed = subprocess.run(
                argv,
                capture_output=True,
                text=True,
                encoding="utf-8",
                errors="strict",
                timeout=CLI_TIMEOUT_SECONDS,
                check=False,
            )
        except (OSError, subprocess.TimeoutExpired, UnicodeDecodeError) as error:
            raise SigningError("signer_unavailable") from error
    if completed.returncode != 0:
        lines = completed.stderr.strip().splitlines()
        raise SigningError(lines[0] if lines else "signing_failed")
    try:
        report = json.loads(
            completed.stdout,
            object_pairs_hook=_unique_members,
            parse_constant=_reject_constant,
        )
        if not isinstance(report, dict):
            raise TypeError("report is not an object")
        headers = report["headers"]
        if not isinstance(headers, dict) or set(headers) != set(HEADER_NAMES):
            raise TypeError("headers must contain exactly the five request-signing headers")
        pairs = [(name, headers[name]) for name in HEADER_NAMES]
    except (json.JSONDecodeError, _DuplicateMember, KeyError, TypeError, ValueError) as error:
        raise SigningError("signer_output_invalid") from error
    if report.get("signed") is not True or not all(
        isinstance(value, str) and value and "\r" not in value and "\n" not in value
        for _, value in pairs
    ):
        raise SigningError("signer_output_invalid")
    return pairs
