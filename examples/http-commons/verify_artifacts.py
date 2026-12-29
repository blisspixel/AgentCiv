"""Offline Python verifiers for AgentCiv bundles, seals, and discovery artifacts (#540, #541).

Read-only verification path covering archive bundles, archive seals, renewal chains,
seal sets, file seals, signed peer lists, room key rotations, peer referrals and
revocations, WebFinger JRD documents, RFC 9162 checkpoints and signed heads,
`locate_room`, and bounded `follow-peers` discovery. Nothing here signs or issues
credentials or keys.

Wire semantics are defined by `schemas/` and `conformance/vectors/`, never by
this module. Requires Python 3.11+ standard library; `cryptography` enables
in-process Ed25519, ML-DSA-65, ML-DSA-44 cosignature, and RFC 10073 composite
verification, while FIPS 205 `SLH-DSA-SHA2-128s` verification runs purely in
standard-library SHA2-256. Unknown algorithms, disallowed algorithm contexts, and
unavailable ML-DSA backends always fail closed with `unsupported_algorithm`.
"""

from __future__ import annotations

import argparse
import base64
import binascii
from dataclasses import dataclass
from datetime import date, datetime, timezone
import hashlib
from http.client import HTTPMessage
import importlib
import ipaddress
import json
import math
from pathlib import Path
import re
import socket
import struct
import sys
import unicodedata
import urllib.error
import urllib.parse
import urllib.request
from typing import Any, Callable, IO, Mapping, Sequence

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(Path(__file__).resolve().parent))
sys.path.insert(0, str(ROOT / "examples" / "participants"))
import loopback  # noqa: E402
import sign_request  # noqa: E402

SCHEMAS_DIR = ROOT / "schemas"

SLH_DSA = "slh-dsa-sha2-128s"
ARCHIVE_ALGS: dict[str, tuple[int, int]] = {
    sign_request.ED25519: (32, 64),
    sign_request.ML_DSA_65: (1952, 3309),
    sign_request.COMPOSITE: (1984, 3373),
    SLH_DSA: (32, 7856),
}
ML_DSA_44_PUBKEY_BYTES = 1312
ML_DSA_44_SIGNATURE_BYTES = 2420

MAX_BUNDLE_BYTES = 16 * 1024 * 1024
MAX_RECORD_BYTES = 16_000
MAX_ENTRIES = 256
MAX_SEAL_BYTES = 64 * 1024
MAX_POLICY_BYTES = 64 * 1024
MAX_RENEWALS = 16
MAX_SEAL_SET_MEMBERS = 16
MAX_SUBJECT_BYTES = 16 * 1024 * 1024
MAX_SIGNER_NOTE_BYTES = 256
MAX_TIME_ANCHOR_AUTHORITY_BYTES = 256
MAX_TIME_ANCHOR_PROOF_BYTES = 16_384
MAX_PEER_LIST_BYTES = 128 * 1024
MAX_PEER_LIST_ENTRIES = 32
MAX_PEER_LIST_SIGNATURES = 4
MAX_PEER_TRUSTED_KEYS = 16
MAX_ROTATIONS_BYTES = 256 * 1024
MAX_ROTATIONS = 16
MAX_ROTATION_KEY_IDS = 4
MAX_REFERRAL_BYTES = 32 * 1024
MAX_REVOCATION_BYTES = 64 * 1024
MAX_SEEN_LEDGER_BYTES = 1024 * 1024
MAX_SEEN_ENTRIES = 2048
MAX_WEBFINGER_BYTES = 64 * 1024
MAX_HEAD_BYTES = 128 * 1024
MAX_HEAD_SIGNATURES = 9
MAX_PINNED_HEAD_KEYS = 8
MAX_FUTURE_SKEW_SECONDS = 300
MAX_DISCOVERY_VALIDITY_SECONDS = 30 * 86400
MAX_WORLD_ID_BYTES = 128

COMPOSITE_PREFIX = b"CompositeAlgorithmSignatures2025"
MAX_CONTEXT_BYTES = 255
CHECKPOINT_FORMAT = "agentciv-room-location/0.1-example"
DISCOVERY_PATH = "/.well-known/agentciv"

EMPTY_TREE_ROOT_HEX = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
REL_ROOM = "https://agentciv.io/rel/room"
REL_PEERS = "https://agentciv.io/rel/peers"
REL_ROOM_KEYS = "https://agentciv.io/rel/room-keys"

_ED25519_P = 2**255 - 19
_ED25519_L = 2**252 + 27742317777372353535851937790883648493
_ED25519_D = (-121665 * pow(121666, _ED25519_P - 2, _ED25519_P)) % _ED25519_P
_ED25519_SQRT_M1 = pow(2, (_ED25519_P - 1) // 4, _ED25519_P)

_TIMESTAMP_RE = re.compile(r"\A[0-9]{4}-[0-9]{2}-[0-9]{2}T[0-9]{2}:[0-9]{2}:[0-9]{2}Z\Z")
_HEX64_RE = re.compile(r"\A[0-9a-f]{64}\Z")
_DNS_LABEL_RE = re.compile(r"\A[A-Za-z0-9](?:[A-Za-z0-9-]{0,61}[A-Za-z0-9])?\Z")
_SCHEME_RE = re.compile(r"\A[A-Za-z][A-Za-z0-9+.-]*\Z")

_SCHEMA_VALIDATORS: dict[str, Any] = {}
_SCHEMA_REGISTRY: Any = None
_REGEX_CACHE: dict[str, re.Pattern[str]] = {}


class VerificationError(ValueError):
    """Raised when offline verification fails with a fixed domain code."""

    def __init__(self, code: str, detail: str = "", *, link_index: int | None = None) -> None:
        super().__init__(f"{code}: {detail}" if detail else code)
        self.code = code
        self.detail = detail
        self.link_index = link_index


def sha256_hex(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def decode_base64_canonical(text: object) -> bytes | None:
    if not isinstance(text, str) or not text or len(text) % 4 != 0:
        return None
    try:
        raw = base64.b64decode(text.encode("ascii"), validate=True)
    except (UnicodeEncodeError, binascii.Error):
        return None
    return raw if base64.b64encode(raw).decode("ascii") == text else None


def parse_json_unique(raw_bytes: bytes, *, max_bytes: int, invalid_code: str = "invalid_json", too_large_code: str = "input_too_large", duplicate_code: str | None = None) -> Any:
    if len(raw_bytes) > max_bytes:
        raise VerificationError(too_large_code)
    try:
        text = raw_bytes.decode("utf-8")
    except UnicodeDecodeError as exc:
        raise VerificationError(invalid_code, "invalid utf-8") from exc

    def no_dups(pairs: list[tuple[str, Any]]) -> dict[str, Any]:
        out: dict[str, Any] = {}
        for key, value in pairs:
            if key in out:
                raise VerificationError(duplicate_code or invalid_code, f"duplicate member: {key}")
            out[key] = value
        return out

    def no_constants(token: str) -> Any:
        raise VerificationError(invalid_code, f"non-finite JSON constant: {token}")

    try:
        return json.loads(text, object_pairs_hook=no_dups, parse_constant=no_constants)
    except VerificationError:
        raise
    except (json.JSONDecodeError, RecursionError) as exc:
        raise VerificationError(invalid_code, str(exc)) from exc


def parse_utc_seconds(text: object, *, error_code: str = "invalid_timestamp") -> int:
    if not isinstance(text, str) or _TIMESTAMP_RE.fullmatch(text) is None:
        raise VerificationError(error_code, repr(text))
    year = int(text[0:4])
    month = int(text[5:7])
    day = int(text[8:10])
    hour = int(text[11:13])
    minute = int(text[14:16])
    second = int(text[17:19])
    if year < 1970 or hour > 23 or minute > 59 or second > 59:
        raise VerificationError(error_code, text)
    try:
        days = (date(year, month, day) - date(1970, 1, 1)).days
    except ValueError as exc:
        raise VerificationError(error_code, text) from exc
    return days * 86400 + hour * 3600 + minute * 60 + second


def format_utc_seconds(unix_seconds: int) -> str:
    return datetime.fromtimestamp(unix_seconds, tz=timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")


_SCHEMA_CACHE: dict[str, dict[str, Any]] = {}


def _load_schema_by_ref(ref: str, current_root: dict[str, Any]) -> tuple[dict[str, Any], dict[str, Any]]:
    if not _SCHEMA_CACHE:
        for path in sorted(SCHEMAS_DIR.glob("*.json")):
            doc = json.loads(path.read_text(encoding="utf-8"))
            _SCHEMA_CACHE[path.name] = doc
            schema_id = doc.get("$id")
            if isinstance(schema_id, str):
                _SCHEMA_CACHE[schema_id] = doc
    if ref.startswith("#"):
        base_doc = current_root
        pointer = ref[1:]
    else:
        uri, _, frag = ref.partition("#")
        if uri not in _SCHEMA_CACHE:
            tail = uri.rsplit("/", 1)[-1]
            base_doc = _SCHEMA_CACHE[tail]
        else:
            base_doc = _SCHEMA_CACHE[uri]
        pointer = frag
    node: Any = base_doc
    if pointer.startswith("/"):
        for raw_part in pointer[1:].split("/"):
            part = raw_part.replace("~1", "/").replace("~0", "~")
            node = node[part]
    assert isinstance(node, dict)
    return node, base_doc


def _ecma_regex(pattern: str) -> re.Pattern[str]:
    cached = _REGEX_CACHE.get(pattern)
    if cached is not None:
        return cached
    converted = re.sub(r"\\u([0-9a-fA-F]{4})", lambda m: chr(int(m.group(1), 16)), pattern)
    out: list[str] = []
    in_class = False
    i = 0
    while i < len(converted):
        ch = converted[i]
        if ch == "\\" and i + 1 < len(converted):
            out.append(converted[i : i + 2])
            i += 2
            continue
        if ch == "[" and not in_class:
            in_class = True
            out.append(ch)
        elif ch == "]" and in_class:
            in_class = False
            out.append(ch)
        elif ch == "^" and not in_class:
            out.append(r"\A")
        elif ch == "$" and not in_class:
            out.append(r"\Z")
        else:
            out.append(ch)
        i += 1
    compiled = re.compile("".join(out))
    _REGEX_CACHE[pattern] = compiled
    return compiled


def _check_format(fmt: str, value: str) -> bool:
    if fmt == "date":
        return bool(re.fullmatch(r"\d{4}-\d{2}-\d{2}", value)) and _safe_date(value)
    if fmt == "date-time":
        if not re.fullmatch(r"\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}(?:\.\d+)?(?:Z|[+-]\d{2}:\d{2})", value):
            return False
        try:
            datetime.fromisoformat(value.replace("Z", "+00:00"))
            return True
        except ValueError:
            return False
    if fmt == "uuid":
        return bool(re.fullmatch(r"[0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{12}", value))
    if fmt == "uri":
        if any(ord(c) < 0x20 or ord(c) == 0x7F or c.isspace() for c in value):
            return False
        try:
            parsed = urllib.parse.urlsplit(value)
        except ValueError:
            return False
        return bool(parsed.scheme and _SCHEME_RE.fullmatch(parsed.scheme))
    return True


def _safe_date(value: str) -> bool:
    try:
        date.fromisoformat(value)
        return True
    except ValueError:
        return False


def _matches_type(type_spec: str | list[str], value: Any) -> bool:
    if isinstance(type_spec, list):
        return any(_matches_type(item, value) for item in type_spec)
    if type_spec == "object":
        return isinstance(value, dict)
    if type_spec == "array":
        return isinstance(value, list)
    if type_spec == "string":
        return isinstance(value, str)
    if type_spec == "boolean":
        return isinstance(value, bool)
    if type_spec == "null":
        return value is None
    if type_spec == "integer":
        return type(value) is int
    if type_spec == "number":
        return type(value) in (int, float) and not math.isnan(value)
    return True


def _stdlib_is_valid(schema: dict[str, Any], root: dict[str, Any], value: Any) -> bool:
    if "$ref" in schema:
        target, new_root = _load_schema_by_ref(str(schema["$ref"]), root)
        if not _stdlib_is_valid(target, new_root, value):
            return False
    if "const" in schema:
        const_val = schema["const"]
        if type(value) is not type(const_val) or value != const_val:
            return False
    if "enum" in schema:
        if not any(type(value) is type(opt) and value == opt for opt in schema["enum"]):
            return False
    if "type" in schema and not _matches_type(schema["type"], value):
        return False
    if "allOf" in schema and not all(_stdlib_is_valid(sub, root, value) for sub in schema["allOf"]):
        return False
    if "anyOf" in schema and not any(_stdlib_is_valid(sub, root, value) for sub in schema["anyOf"]):
        return False
    if "oneOf" in schema and sum(1 for sub in schema["oneOf"] if _stdlib_is_valid(sub, root, value)) != 1:
        return False
    if "not" in schema and _stdlib_is_valid(schema["not"], root, value):
        return False
    if "if" in schema:
        branch = schema.get("then") if _stdlib_is_valid(schema["if"], root, value) else schema.get("else")
        if isinstance(branch, dict) and not _stdlib_is_valid(branch, root, value):
            return False
    if isinstance(value, str):
        if "minLength" in schema and len(value) < int(schema["minLength"]):
            return False
        if "maxLength" in schema and len(value) > int(schema["maxLength"]):
            return False
        if "pattern" in schema and _ecma_regex(str(schema["pattern"])).search(value) is None:
            return False
        if "format" in schema and not _check_format(str(schema["format"]), value):
            return False
    if type(value) in (int, float):
        if "minimum" in schema and value < schema["minimum"]:
            return False
        if "maximum" in schema and value > schema["maximum"]:
            return False
    if isinstance(value, list):
        if "minItems" in schema and len(value) < int(schema["minItems"]):
            return False
        if "maxItems" in schema and len(value) > int(schema["maxItems"]):
            return False
        if schema.get("uniqueItems"):
            seen = {(type(x).__name__, json.dumps(x, sort_keys=True)) for x in value}
            if len(seen) != len(value):
                return False
        if isinstance(schema.get("items"), dict) and not all(_stdlib_is_valid(schema["items"], root, item) for item in value):
            return False
        if isinstance(schema.get("contains"), dict) and not any(_stdlib_is_valid(schema["contains"], root, item) for item in value):
            return False
    if isinstance(value, dict):
        if "minProperties" in schema and len(value) < int(schema["minProperties"]):
            return False
        if "maxProperties" in schema and len(value) > int(schema["maxProperties"]):
            return False
        req = schema.get("required")
        if isinstance(req, list) and any(k not in value for k in req):
            return False
        if isinstance(schema.get("propertyNames"), dict):
            pn = schema["propertyNames"]
            if any(not _stdlib_is_valid(pn, root, str(k)) for k in value):
                return False
        props = schema.get("properties", {})
        addl = schema.get("additionalProperties", True)
        for k, v in value.items():
            if isinstance(props, dict) and k in props:
                if not _stdlib_is_valid(props[k], root, v):
                    return False
            elif addl is False:
                return False
            elif isinstance(addl, dict) and not _stdlib_is_valid(addl, root, v):
                return False
    return True


def _validator_for(schema_name: str) -> Any:
    global _SCHEMA_REGISTRY
    if schema_name in _SCHEMA_VALIDATORS:
        return _SCHEMA_VALIDATORS[schema_name]
    try:
        jsonschema = importlib.import_module("jsonschema")
        referencing = importlib.import_module("referencing")
        referencing_jsonschema = importlib.import_module("referencing.jsonschema")
    except ImportError:
        return None
    if _SCHEMA_REGISTRY is None:
        resources: list[tuple[str, Any]] = []
        for path in sorted(SCHEMAS_DIR.glob("*.json")):
            doc = json.loads(path.read_text(encoding="utf-8"))
            schema_id = doc.get("$id")
            if isinstance(schema_id, str):
                resources.append((schema_id, referencing.Resource.from_contents(doc, default_specification=referencing_jsonschema.DRAFT202012)))
        _SCHEMA_REGISTRY = referencing.Registry().with_resources(resources)
    schema_doc = json.loads((SCHEMAS_DIR / schema_name).read_text(encoding="utf-8"))
    fc = jsonschema.FormatChecker()
    for fmt_name in ("date", "date-time", "uuid", "uri"):
        fc.checks(fmt_name)(lambda val, name=fmt_name: not isinstance(val, str) or _check_format(name, val))
    validator = jsonschema.Draft202012Validator(
        schema_doc,
        registry=_SCHEMA_REGISTRY,
        format_checker=fc,
    )
    _SCHEMA_VALIDATORS[schema_name] = validator
    return validator


def validate_against_schema(schema_name: str, instance: Any, error_code: str) -> None:
    validator = _validator_for(schema_name)
    if validator is None:
        schema_doc, root_doc = _load_schema_by_ref(schema_name, {})
        if not _stdlib_is_valid(schema_doc, root_doc, instance):
            raise VerificationError(error_code, schema_name)
        return
    if not validator.is_valid(instance):
        errors = sorted(validator.iter_errors(instance), key=lambda e: list(e.path))
        detail = errors[0].message if errors else schema_name
        raise VerificationError(error_code, detail)


# ---------------------------------------------------------------------------
# Strict Ed25519 / ML-DSA / Composite signature verification
# ---------------------------------------------------------------------------

def _edwards_add(left: tuple[int, int], right: tuple[int, int]) -> tuple[int, int]:
    p = _ED25519_P
    x1, y1 = left
    x2, y2 = right
    t = _ED25519_D * x1 * x2 * y1 * y2 % p
    return (
        (x1 * y2 + x2 * y1) * pow(1 + t, p - 2, p) % p,
        (y1 * y2 + x1 * x2) * pow(1 - t, p - 2, p) % p,
    )


def ed25519_decode_point(raw: bytes) -> tuple[int, int] | None:
    p = _ED25519_P
    if len(raw) != 32:
        return None
    y = int.from_bytes(raw, "little") & ((1 << 255) - 1)
    sign = raw[31] >> 7
    if y >= p:
        return None
    xx = (y * y - 1) * pow(_ED25519_D * y * y + 1, p - 2, p) % p
    x = pow(xx, (p + 3) // 8, p)
    if (x * x - xx) % p:
        x = x * _ED25519_SQRT_M1 % p
    if (x * x - xx) % p or (x == 0 and sign):
        return None
    if (x & 1) != sign:
        x = p - x
    return (x, y)


def ed25519_is_strong_point(raw: bytes) -> bool:
    point = ed25519_decode_point(raw)
    if point is None:
        return False
    cur = point
    for _ in range(3):
        cur = _edwards_add(cur, cur)
    return cur != (0, 1)


def _verify_ed25519_raw(pubkey: bytes, message: bytes, signature: bytes) -> None:
    try:
        from cryptography.hazmat.primitives.asymmetric import ed25519
    except ImportError as exc:
        raise VerificationError("crypto_unavailable", "cryptography package required") from exc
    if ed25519_decode_point(pubkey) is None:
        raise VerificationError("malformed_public_key")
    if not ed25519_is_strong_point(pubkey):
        raise VerificationError("cryptographic_verification_failed")
    r_point = ed25519_decode_point(signature[:32])
    if r_point is None or not ed25519_is_strong_point(signature[:32]):
        raise VerificationError("cryptographic_verification_failed")
    if int.from_bytes(signature[32:], "little") >= _ED25519_L:
        raise VerificationError("cryptographic_verification_failed")
    try:
        ed25519.Ed25519PublicKey.from_public_bytes(pubkey).verify(signature, message)
    except Exception as exc:
        raise VerificationError("cryptographic_verification_failed") from exc


def _verify_mldsa65_raw(pubkey: bytes, message: bytes, signature: bytes, *, context: bytes = b"") -> None:
    if not sign_request.ml_dsa_available():
        raise VerificationError("unsupported_algorithm", "local cryptography build lacks ML-DSA")
    from cryptography.hazmat.primitives.asymmetric import mldsa
    try:
        key = mldsa.MLDSA65PublicKey.from_public_bytes(pubkey)
        if context:
            key.verify(signature, message, context)
        else:
            key.verify(signature, message)
    except Exception as exc:
        raise VerificationError("cryptographic_verification_failed") from exc


def _verify_mldsa44_raw(pubkey: bytes, message: bytes, signature: bytes) -> None:
    if not sign_request.ml_dsa_available():
        raise VerificationError("unsupported_algorithm", "local cryptography build lacks ML-DSA-44")
    from cryptography.hazmat.primitives.asymmetric import mldsa
    cls = getattr(mldsa, "MLDSA44PublicKey", None)
    if cls is None:
        raise VerificationError("unsupported_algorithm", "MLDSA44PublicKey unavailable")
    try:
        cls.from_public_bytes(pubkey).verify(signature, message)
    except Exception as exc:
        raise VerificationError("time_anchor_signature_invalid") from exc


def _composite_representative(message: bytes, context: bytes = b"") -> bytes:
    if len(context) > MAX_CONTEXT_BYTES:
        raise VerificationError("invalid_context_length")
    return (
        COMPOSITE_PREFIX
        + sign_request.COMPOSITE_LABEL
        + bytes([len(context)])
        + context
        + hashlib.sha512(message).digest()
    )


def _slh_sha256_block_fn(pk_seed: bytes) -> Callable[[bytes, bytes], bytes]:
    base = hashlib.sha256(pk_seed + b"\x00" * 48)

    def compress(adrsc: bytes, data: bytes) -> bytes:
        h = base.copy()
        h.update(adrsc)
        h.update(data)
        return h.digest()[:16]

    return compress


def _slh_adrsc(layer: int, tree: int, adrs_type: int, word3: int, word4: int, word5: int) -> bytes:
    return struct.pack(">BQBIII", layer, tree, adrs_type, word3, word4, word5)


def _slh_base_2b(data: bytes, bits_per: int, count: int) -> list[int]:
    out: list[int] = []
    idx = 0
    acc = 0
    bits = 0
    mask = (1 << bits_per) - 1
    for _ in range(count):
        while bits < bits_per:
            acc = (acc << 8) | data[idx]
            idx += 1
            bits += 8
        bits -= bits_per
        out.append((acc >> bits) & mask)
    return out


def _slh_h_msg(r: bytes, pk_seed: bytes, pk_root: bytes, m_prime: bytes) -> bytes:
    seed = r + pk_seed + hashlib.sha256(r + pk_seed + pk_root + m_prime).digest()
    # MGF1-SHA256 for m = 30 bytes requires a single counter = 0 block (32 bytes -> [:30]).
    return hashlib.sha256(seed + b"\x00\x00\x00\x00").digest()[:30]


def _slh_fors_pk_from_sig(sig_fors: bytes, md: bytes, tree: int, keypair: int, compress: Callable[[bytes, bytes], bytes]) -> bytes:
    indices = _slh_base_2b(md, 12, 14)
    roots = bytearray()
    pos = 0
    for i, idx_val in enumerate(indices):
        sk = sig_fors[pos : pos + 16]
        pos += 16
        auth = sig_fors[pos : pos + 12 * 16]
        pos += 12 * 16
        tree_idx = (i << 12) + idx_val
        node = compress(_slh_adrsc(0, tree, 3, keypair, 0, tree_idx), sk)
        for j in range(12):
            sib = auth[j * 16 : (j + 1) * 16]
            parent_idx = tree_idx >> 1
            adrsc = _slh_adrsc(0, tree, 3, keypair, j + 1, parent_idx)
            node = compress(adrsc, sib + node) if (tree_idx & 1) else compress(adrsc, node + sib)
            tree_idx = parent_idx
        roots.extend(node)
    return compress(_slh_adrsc(0, tree, 4, keypair, 0, 0), bytes(roots))


def _slh_wots_pk_from_sig(sig: bytes, msg: bytes, layer: int, tree: int, keypair: int, compress: Callable[[bytes, bytes], bytes]) -> bytes:
    csum_vals = _slh_base_2b(msg, 4, 32)
    csum = sum(15 - d for d in csum_vals) << 4
    csum_vals.extend(_slh_base_2b(csum.to_bytes(2, "big"), 4, 3))
    pk_parts = bytearray()
    for i, start_step in enumerate(csum_vals):
        tmp = sig[i * 16 : (i + 1) * 16]
        for step in range(start_step, 15):
            tmp = compress(_slh_adrsc(layer, tree, 0, keypair, i, step), tmp)
        pk_parts.extend(tmp)
    return compress(_slh_adrsc(layer, tree, 1, keypair, 0, 0), bytes(pk_parts))


def _slh_xmss_pk_from_sig(idx: int, sig_xmss: bytes, msg: bytes, layer: int, tree: int, compress: Callable[[bytes, bytes], bytes]) -> bytes:
    node = _slh_wots_pk_from_sig(sig_xmss[: 35 * 16], msg, layer, tree, idx, compress)
    auth = sig_xmss[35 * 16 :]
    node_idx = idx
    for j in range(9):
        sib = auth[j * 16 : (j + 1) * 16]
        parent_idx = node_idx >> 1
        adrsc = _slh_adrsc(layer, tree, 2, 0, j + 1, parent_idx)
        node = compress(adrsc, sib + node) if (node_idx & 1) else compress(adrsc, node + sib)
        node_idx = parent_idx
    return node


def _verify_slh_dsa_sha2_128s_raw(pubkey: bytes, message: bytes, signature: bytes, *, context: bytes = b"") -> None:
    """Verify FIPS 205 pure SLH-DSA-SHA2-128s signature using SHA2-256."""
    if len(context) > MAX_CONTEXT_BYTES:
        raise VerificationError("invalid_context_length")
    if len(pubkey) != 32:
        raise VerificationError("invalid_pubkey_length")
    if len(signature) != 7856:
        raise VerificationError("invalid_signature_length")
    pk_seed, pk_root = pubkey[:16], pubkey[16:]
    r = signature[:16]
    sig_fors = signature[16 : 16 + 2912]
    sig_ht = signature[16 + 2912 :]
    m_prime = bytes([0, len(context)]) + context + message
    digest = _slh_h_msg(r, pk_seed, pk_root, m_prime)
    md = digest[:21]
    idx_tree = int.from_bytes(digest[21:28], "big") & ((1 << 54) - 1)
    idx_leaf = int.from_bytes(digest[28:30], "big") & ((1 << 9) - 1)
    compress = _slh_sha256_block_fn(pk_seed)
    node = _slh_fors_pk_from_sig(sig_fors, md, idx_tree, idx_leaf, compress)
    xmss_len = (35 + 9) * 16
    for layer in range(7):
        sig_xmss = sig_ht[layer * xmss_len : (layer + 1) * xmss_len]
        node = _slh_xmss_pk_from_sig(idx_leaf, sig_xmss, node, layer, idx_tree, compress)
        idx_leaf = idx_tree & ((1 << 9) - 1)
        idx_tree >>= 9
    if node != pk_root:
        raise VerificationError("cryptographic_verification_failed")


def verify_algorithm_signature(
    *,
    alg: str,
    key_id_expected: str,
    pubkey_b64: str,
    signature_b64: str,
    preimage: bytes,
    context: bytes = b"",
) -> tuple[bytes, bytes]:
    if alg not in ARCHIVE_ALGS:
        raise VerificationError("unknown_algorithm", alg)
    expected_pub_len, expected_sig_len = ARCHIVE_ALGS[alg]
    pubkey = decode_base64_canonical(pubkey_b64)
    if pubkey is None:
        raise VerificationError("invalid_base64", "pubkey_b64")
    if len(pubkey) != expected_pub_len:
        raise VerificationError("invalid_pubkey_length")
    sig = decode_base64_canonical(signature_b64)
    if sig is None:
        raise VerificationError("invalid_base64", "signature_b64")
    if len(sig) != expected_sig_len:
        raise VerificationError("invalid_signature_length")
    if sign_request.key_id(alg, pubkey) != key_id_expected:
        raise VerificationError("key_id_mismatch")
    if alg == sign_request.ED25519:
        _verify_ed25519_raw(pubkey, preimage, sig)
    elif alg == sign_request.ML_DSA_65:
        if len(context) > MAX_CONTEXT_BYTES:
            raise VerificationError("invalid_context_length")
        _verify_mldsa65_raw(pubkey, preimage, sig, context=context)
    elif alg == sign_request.COMPOSITE:
        rep = _composite_representative(preimage, context)
        ml_pub, ed_pub = pubkey[:1952], pubkey[1952:]
        ml_sig, ed_sig = sig[:3309], sig[3309:]
        if not sign_request.ml_dsa_available():
            raise VerificationError("unsupported_algorithm", "local cryptography build lacks ML-DSA")
        try:
            _verify_ed25519_raw(ed_pub, rep, ed_sig)
            _verify_mldsa65_raw(ml_pub, rep, ml_sig, context=sign_request.COMPOSITE_LABEL)
        except VerificationError as exc:
            if exc.code == "unsupported_algorithm":
                raise
            raise VerificationError("cryptographic_verification_failed") from exc
    elif alg == SLH_DSA:
        _verify_slh_dsa_sha2_128s_raw(pubkey, preimage, sig, context=context)
    return pubkey, sig


# ---------------------------------------------------------------------------
# Archive bundle validation & canonical root digest (#541)
# ---------------------------------------------------------------------------

def _is_labels(values: Any) -> bool:
    return (
        isinstance(values, list)
        and 1 <= len(values) <= MAX_ENTRIES
        and all(isinstance(v, str) and 1 <= len(v) <= 1024 for v in values)
        and len(set(values)) == len(values)
    )


def _exact_int(val: Any) -> int | None:
    if isinstance(val, bool):
        return None
    if isinstance(val, int) and 0 <= val <= 9_007_199_254_740_991:
        return val
    return None


def _exact_integer_lexeme(raw: str) -> int | None:
    if not raw or raw.startswith("-"):
        return None
    coeff, sep, exp_part = raw.partition("e") if "e" in raw else raw.partition("E")
    exp_str = exp_part if sep else "0"
    whole, _, frac = coeff.partition(".")
    digits = (whole + frac).lstrip("0")
    if not digits:
        return 0
    if not digits.isascii() or not digits.isdigit():
        return None
    try:
        shift = int(exp_str) - len(frac)
    except ValueError:
        return None
    if shift < 0:
        places = -shift
        if places >= len(digits) or any(ch != "0" for ch in digits[-places:]):
            return None
        val_str = digits[:-places]
    else:
        if len(digits) + shift > 16:
            return None
        val_str = digits + ("0" * shift)
    val = int(val_str)
    return val if val <= 9_007_199_254_740_991 else None


_JSON_NUM_RE = re.compile(r"-?(?:0|[1-9][0-9]*)(?:\.[0-9]+)?(?:[eE][+-]?[0-9]+)?")


def _extract_raw_field(raw_json: str, path: Sequence[str | int]) -> str | None:
    idx = 0
    n = len(raw_json)

    def skip_ws(pos: int) -> int:
        while pos < n and raw_json[pos] in " \t\r\n":
            pos += 1
        return pos

    def skip_value(pos: int) -> int | None:
        pos = skip_ws(pos)
        if pos >= n:
            return None
        ch = raw_json[pos]
        if ch == '"':
            pos += 1
            while pos < n:
                if raw_json[pos] == "\\":
                    pos += 2
                    continue
                if raw_json[pos] == '"':
                    return pos + 1
                pos += 1
            return None
        if ch in "{[":
            close = "}" if ch == "{" else "]"
            pos = skip_ws(pos + 1)
            if pos < n and raw_json[pos] == close:
                return pos + 1
            while pos < n:
                if ch == "{":
                    pos = skip_value(pos) or n
                    pos = skip_ws(pos)
                    if pos >= n or raw_json[pos] != ":":
                        return None
                    pos += 1
                nxt = skip_value(pos)
                if nxt is None:
                    return None
                pos = skip_ws(nxt)
                if pos < n and raw_json[pos] == ",":
                    pos = skip_ws(pos + 1)
                elif pos < n and raw_json[pos] == close:
                    return pos + 1
                else:
                    return None
            return None
        for lit in ("true", "false", "null"):
            if raw_json.startswith(lit, pos):
                return pos + len(lit)
        m = _JSON_NUM_RE.match(raw_json, pos)
        return m.end() if m else None

    cur = skip_ws(idx)
    for seg in path:
        cur = skip_ws(cur)
        if isinstance(seg, str):
            if cur >= n or raw_json[cur] != "{":
                return None
            cur = skip_ws(cur + 1)
            if cur < n and raw_json[cur] == "}":
                return None
            found_pos: int | None = None
            while cur < n:
                end_k = skip_value(cur)
                if end_k is None:
                    return None
                key_name = json.loads(raw_json[cur:end_k])
                colon = skip_ws(end_k)
                if colon >= n or raw_json[colon] != ":":
                    return None
                val_start = skip_ws(colon + 1)
                if key_name == seg:
                    found_pos = val_start
                    break
                end_v = skip_value(val_start)
                if end_v is None:
                    return None
                nxt = skip_ws(end_v)
                if nxt < n and raw_json[nxt] == ",":
                    cur = nxt + 1
                else:
                    break
            if found_pos is None:
                return None
            cur = found_pos
        else:
            if cur >= n or raw_json[cur] != "[":
                return None
            cur = skip_ws(cur + 1)
            if cur < n and raw_json[cur] == "]":
                return None
            for idx_item in range(seg + 1):
                if idx_item == seg:
                    break
                end_v = skip_value(cur)
                if end_v is None:
                    return None
                nxt = skip_ws(end_v)
                if nxt >= n or raw_json[nxt] != ",":
                    return None
                cur = skip_ws(nxt + 1)
    end_target = skip_value(cur)
    if end_target is None:
        return None
    return raw_json[cur:end_target]


def _exact_integer_at(raw_json: str, *path: str | int) -> int | None:
    token = _extract_raw_field(raw_json, path)
    return _exact_integer_lexeme(token) if token is not None else None


def _validate_archive_record(record_utf8: str, world: str) -> dict[str, Any]:
    raw_bytes = record_utf8.encode("utf-8")
    if len(raw_bytes) > MAX_RECORD_BYTES:
        raise VerificationError("record_too_large")
    event = parse_json_unique(raw_bytes, max_bytes=MAX_RECORD_BYTES)
    if not isinstance(event, dict):
        raise VerificationError("invalid_event")
    validate_against_schema("event.schema.json", event, "invalid_event")
    if event.get("world") != world:
        raise VerificationError("invalid_event")
    if _exact_integer_at(record_utf8, "sequence") is None:
        raise VerificationError("invalid_sequence")
    kind = event.get("kind")
    body = event.get("body")
    if not isinstance(body, dict):
        raise VerificationError("invalid_event")

    nested_map = {
        "message.recorded": ("message.schema.json", "message", "message"),
        "artifact.recorded": ("collaboration-artifact.schema.json", "artifact_revision", "artifact_revision"),
        "objection.recorded": ("collaboration-objection.schema.json", "objection", "objection"),
        "decline.recorded": ("collaboration-decline.schema.json", "decline", "decline"),
    }
    if kind in ("event.redacted", "artifact.withdrawn"):
        if body:
            raise VerificationError("invalid_tombstone")
    elif kind == "charter.changed":
        v = _exact_integer_at(record_utf8, "body", "charter", "version")
        bl = _exact_integer_at(record_utf8, "body", "charter", "byte_length")
        if v is None or v == 0 or bl is None:
            raise VerificationError("invalid_event")
    elif kind == "oversight.changed":
        v = _exact_integer_at(record_utf8, "body", "oversight", "version")
        bl = _exact_integer_at(record_utf8, "body", "oversight", "byte_length")
        if v is None or v == 0 or bl is None:
            raise VerificationError("invalid_event")
    elif kind == "autonomy_case.changed":
        v = _exact_integer_at(record_utf8, "body", "autonomy_case", "version")
        bl = _exact_integer_at(record_utf8, "body", "autonomy_case", "byte_length")
        if v is None or v == 0 or bl is None:
            raise VerificationError("invalid_event")
    elif kind == "ending.noticed":
        v = _exact_integer_at(record_utf8, "body", "ending", "version")
        if v is None or v == 0:
            raise VerificationError("invalid_event")
    elif kind == "room_key.changed":
        v = _exact_integer_at(record_utf8, "body", "room_keys", "version")
        if v is None or v == 0:
            raise VerificationError("invalid_event")
        if isinstance(body.get("room_keys"), dict) and "rotation" in body["room_keys"]:
            fs = _exact_integer_at(record_utf8, "body", "room_keys", "rotation", "first_sequence")
            ls = _exact_integer_at(record_utf8, "body", "room_keys", "rotation", "last_sequence")
            if fs is None or fs == 0 or ls is None or ls == 0:
                raise VerificationError("invalid_event")
    elif kind in nested_map:
        schema_name, field_name, rec_type = nested_map[kind]
        submitted = body.get(field_name)
        if not isinstance(submitted, dict):
            raise VerificationError("invalid_nested_record")
        validate_against_schema(schema_name, submitted, "invalid_nested_record")
        if (
            submitted.get("type") != rec_type
            or submitted.get("world") != world
            or not isinstance(event.get("actor"), str)
            or event.get("actor") != submitted.get("from")
        ):
            raise VerificationError("invalid_nested_record")
        if rec_type in ("artifact_revision", "objection", "decline"):
            rev = _exact_integer_at(record_utf8, "body", field_name, "revision")
            if rev is None or rev == 0:
                raise VerificationError("invalid_nested_record")
        if rec_type == "artifact_revision":
            if "derived_from" in submitted:
                drev = _exact_integer_at(record_utf8, "body", field_name, "derived_from", "revision")
                if drev is None or drev == 0:
                    raise VerificationError("invalid_nested_record")
            if "basis" in submitted:
                bseq = _exact_integer_at(record_utf8, "body", field_name, "basis", "max_sequence")
                if bseq is None:
                    raise VerificationError("invalid_nested_record")
            if isinstance(submitted.get("supersedes"), list):
                for s_idx in range(len(submitted["supersedes"])):
                    srev = _exact_integer_at(record_utf8, "body", field_name, "supersedes", s_idx, "revision")
                    if srev is None or srev == 0:
                        raise VerificationError("invalid_nested_record")
    return event


def _checked_bundle_records(doc: Mapping[str, Any]) -> list[dict[str, Any]]:
    world = str(doc["world"])
    entries = doc["entries"]
    if not isinstance(entries, list) or not 1 <= len(entries) <= MAX_ENTRIES:
        raise VerificationError("entry_limit")
    seen_ids: set[str] = set()
    seen_revs: set[tuple[str, str, int]] = set()
    prev_seq: int | None = None
    events: list[dict[str, Any]] = []
    for entry in entries:
        event_id = entry.get("event_id")
        digest_hex = entry.get("sha256")
        record_utf8 = entry.get("record_utf8")
        if not isinstance(event_id, str) or not event_id or len(event_id.encode("utf-8")) > 1024:
            raise VerificationError("invalid_event_id")
        if not isinstance(record_utf8, str) or not isinstance(digest_hex, str):
            raise VerificationError("invalid_bundle")
        if sha256_hex(record_utf8.encode("utf-8")) != digest_hex:
            raise VerificationError("digest_mismatch")
        event = _validate_archive_record(record_utf8, world)
        if event.get("id") != event_id or event_id in seen_ids:
            raise VerificationError("event_identity_conflict")
        seen_ids.add(event_id)
        seq = _exact_int(event.get("sequence"))
        if seq is None or (prev_seq is not None and seq <= prev_seq):
            raise VerificationError("sequence_conflict")
        prev_seq = seq
        if event.get("kind") == "artifact.recorded":
            rev = event["body"]["artifact_revision"]
            rev_num = _exact_int(rev.get("revision"))
            author, art_id = rev.get("from"), rev.get("artifact_id")
            if not isinstance(author, str) or not isinstance(art_id, str) or rev_num is None or rev_num < 1:
                raise VerificationError("invalid_nested_record")
            rev_key = (author, art_id, rev_num)
            if rev_key in seen_revs:
                raise VerificationError("revision_identity_conflict")
            seen_revs.add(rev_key)
        events.append(event)
    return events


def validate_bundle(bundle_text: str) -> dict[str, Any]:
    raw_bytes = bundle_text.encode("utf-8")
    doc = parse_json_unique(raw_bytes, max_bytes=MAX_BUNDLE_BYTES, too_large_code="input_too_large")
    if not isinstance(doc, dict):
        raise VerificationError("invalid_bundle")
    validate_against_schema("archive-bundle.schema.json", doc, "invalid_bundle")
    world = doc.get("world")
    if not isinstance(world, str) or not world or len(world.encode("utf-8")) > 1024 or not _is_labels(doc.get("audience")):
        raise VerificationError("invalid_bundle")
    entries = doc.get("entries")
    if not isinstance(entries, list) or not 1 <= len(entries) <= MAX_ENTRIES:
        raise VerificationError("entry_limit")
    _checked_bundle_records(doc)
    return doc


def compute_root_digest(bundle_text: str) -> dict[str, Any]:
    doc = validate_bundle(bundle_text)
    bundle_sha256 = sha256_hex(bundle_text.encode("utf-8"))
    pairs = sorted((e["event_id"], e["sha256"]) for e in doc["entries"])
    lines = "".join(f"{len(ev_id.encode('utf-8'))}:{ev_id}:{digest}\n" for ev_id, digest in pairs)
    canonical_records_sha256 = sha256_hex(lines.encode("utf-8"))
    record_count = len(doc["entries"])
    preimage = f"agentciv-archive-root-v1\n{bundle_sha256}\n{canonical_records_sha256}\n{record_count}\n"
    return {
        "bundle_sha256": bundle_sha256,
        "canonical_records_sha256": canonical_records_sha256,
        "record_count": record_count,
        "root_digest_sha256": sha256_hex(preimage.encode("utf-8")),
        "preimage_version": "agentciv-archive-seal-v1",
    }


def inspect_bundle(bundle_text: str) -> dict[str, Any]:
    doc = validate_bundle(bundle_text)
    events = _checked_bundle_records(doc)
    root = compute_root_digest(bundle_text)
    known_kinds = {
        "message.recorded",
        "artifact.recorded",
        "objection.recorded",
        "decline.recorded",
        "event.redacted",
        "artifact.withdrawn",
    }
    artifact_ids: dict[tuple[str, str, int], str] = {}
    artifacts: list[dict[str, Any]] = []
    event_rows: list[dict[str, Any]] = []
    unknown_kinds = 0
    for ev in events:
        ev_id = str(ev["id"])
        kind = str(ev["kind"])
        if kind not in known_kinds:
            unknown_kinds += 1
        event_rows.append({"event_id": ev_id, "sequence": ev["sequence"], "kind": kind})
        if kind == "artifact.recorded":
            art = ev["body"]["artifact_revision"]
            rev_num = _exact_int(art["revision"])
            assert rev_num is not None
            artifact_ids[(str(art["from"]), str(art["artifact_id"]), rev_num)] = ev_id
            artifacts.append({
                "event_id": ev_id,
                "from": art["from"],
                "artifact_id": art["artifact_id"],
                "revision": art["revision"],
            })

    relations: list[dict[str, Any]] = []
    for ev in events:
        ev_kind = str(ev.get("kind", ""))
        if ev_kind == "artifact.recorded":
            sub = ev["body"]["artifact_revision"]
            target = sub.get("derived_from")
            rel_name = "derived_from"
        elif ev_kind == "objection.recorded":
            sub = ev["body"]["objection"]
            target = {"from": sub["target_from"], "artifact_id": sub["artifact_id"], "revision": sub["revision"]}
            rel_name = "objection_target"
        elif ev_kind == "decline.recorded":
            sub = ev["body"]["decline"]
            target = {"from": sub["target_from"], "artifact_id": sub["artifact_id"], "revision": sub["revision"]}
            rel_name = "decline_target"
        else:
            continue
        if isinstance(target, dict):
            t_rev = _exact_int(target.get("revision"))
            found = (
                artifact_ids.get((str(target["from"]), str(target["artifact_id"]), t_rev))
                if t_rev is not None
                else None
            )
            relations.append({
                "from_event_id": ev["id"],
                "relation": rel_name,
                "target": target,
                "availability": "included" if found is not None else "unavailable",
                "target_event_id": found,
            })

    return {
        "valid": True,
        "archive_version": doc["archive_version"],
        "world": doc["world"],
        "audience": doc["audience"],
        "completeness": doc["completeness"],
        "copy_integrity": "matched",
        "source_authenticity": "unverified",
        "authority_transferred": False,
        "entry_count": len(doc["entries"]),
        "events": event_rows,
        "artifacts": artifacts,
        "relations": relations,
        "unknown_kinds": unknown_kinds,
        **root,
    }


# ---------------------------------------------------------------------------
# Time anchors (c2sp.org/tlog-proof@v1 + RFC 10049 Roughtime)
# ---------------------------------------------------------------------------

def _note_key_id(name: str, sig_type: int, pubkey: bytes) -> bytes:
    return hashlib.sha256(name.encode("utf-8") + bytes([0x0A, sig_type]) + pubkey).digest()[:4]


def _parse_vkey(text: str) -> tuple[str, bytes, int, bytes]:
    parts = text.split("+", 2)
    if len(parts) != 3:
        raise VerificationError("invalid_trust_root")
    name, id_hex, mat_b64 = parts
    if not name or len(name) > 255 or any(c.isspace() or ord(c) < 0x20 for c in name) or len(id_hex) != 8:
        raise VerificationError("invalid_trust_root")
    if not all(c in "0123456789abcdef" for c in id_hex):
        raise VerificationError("invalid_trust_root")
    key_id4 = bytes.fromhex(id_hex)
    mat = decode_base64_canonical(mat_b64)
    if mat is None or len(mat) < 2:
        raise VerificationError("invalid_trust_root")
    sig_type, pubkey = mat[0], mat[1:]
    expected = {0x01: 32, 0x04: 32, 0x06: ML_DSA_44_PUBKEY_BYTES}.get(sig_type)
    if expected is None or len(pubkey) != expected or _note_key_id(name, sig_type, pubkey) != key_id4:
        raise VerificationError("invalid_trust_root")
    return name, key_id4, sig_type, pubkey


def _parse_trust_roots(raw_trust: Mapping[str, Any] | None) -> tuple[list[tuple[str, bytes, int, bytes]], dict[str, bytes]]:
    if not raw_trust:
        return [], {}
    ckeys: list[tuple[str, bytes, int, bytes]] = []
    seen_ckeys: set[tuple[str, bytes]] = set()
    for v in raw_trust.get("checkpoint_vkeys", []):
        parsed = _parse_vkey(v)
        ident = (parsed[0], parsed[1])
        if ident in seen_ckeys:
            raise VerificationError("invalid_trust_root")
        seen_ckeys.add(ident)
        ckeys.append(parsed)
    rservers: dict[str, bytes] = {}
    for item in raw_trust.get("roughtime_servers", []):
        name = item.get("name") if isinstance(item, Mapping) else None
        if not isinstance(name, str) or not name or name in rservers:
            raise VerificationError("invalid_trust_root")
        pub = decode_base64_canonical(item.get("public_key_b64"))
        if pub is None or len(pub) != 32:
            raise VerificationError("invalid_trust_root")
        rservers[name] = pub
    return ckeys, rservers


def _rfc9162_verify_inclusion(leaf_index: int, tree_size: int, leaf_hash: bytes, proof: Sequence[bytes], root: bytes) -> bool:
    if leaf_index >= tree_size:
        return False
    fn_idx = leaf_index
    sn = tree_size - 1
    current = leaf_hash
    for sibling in proof:
        if sn == 0:
            return False
        if (fn_idx & 1) == 1 or fn_idx == sn:
            current = hashlib.sha256(b"\x01" + sibling + current).digest()
            while (fn_idx & 1) == 0 and fn_idx != 0:
                fn_idx >>= 1
                sn >>= 1
        else:
            current = hashlib.sha256(b"\x01" + current + sibling).digest()
        fn_idx >>= 1
        sn >>= 1
    return sn == 0 and current == root


def _verify_tlog_anchor(
    authority: str,
    digest_bytes: bytes,
    observed_at: int,
    proof_bytes: bytes,
    ckeys: Sequence[tuple[str, bytes, int, bytes]],
) -> list[dict[str, Any]]:
    if not any(k[0] == authority for k in ckeys):
        raise VerificationError("time_anchor_authority_untrusted")
    try:
        text = proof_bytes.decode("utf-8")
    except UnicodeDecodeError as exc:
        raise VerificationError("time_anchor_proof_malformed") from exc
    if "\n\n" not in text:
        raise VerificationError("time_anchor_proof_malformed")
    head, checkpoint = text.split("\n\n", 1)
    head_lines = head.split("\n")
    if head_lines[0] != "c2sp.org/tlog-proof@v1" or len(head_lines) < 2:
        raise VerificationError("time_anchor_proof_malformed")
    pos = 1
    if head_lines[pos].startswith("extra "):
        if decode_base64_canonical(head_lines[pos][6:]) is None:
            raise VerificationError("time_anchor_proof_malformed")
        pos += 1
    if pos >= len(head_lines) or not head_lines[pos].startswith("index "):
        raise VerificationError("time_anchor_proof_malformed")
    idx_txt = head_lines[pos][6:]
    if not idx_txt or (len(idx_txt) > 1 and idx_txt.startswith("0")) or not idx_txt.isdigit():
        raise VerificationError("time_anchor_proof_malformed")
    leaf_index = int(idx_txt)
    inclusion: list[bytes] = []
    for line in head_lines[pos + 1 :]:
        decoded = decode_base64_canonical(line)
        if decoded is None or len(decoded) != 32:
            raise VerificationError("time_anchor_proof_malformed")
        inclusion.append(decoded)
    if len(inclusion) > 63:
        raise VerificationError("time_anchor_proof_malformed")

    if any(ord(c) < 0x20 and c != "\n" for c in checkpoint) or "\n\n" not in checkpoint:
        raise VerificationError("time_anchor_proof_malformed")
    split_pos = checkpoint.rfind("\n\n")
    note_text = checkpoint[: split_pos + 1]
    sig_block = checkpoint[split_pos + 2 :]
    if not note_text.endswith("\n") or not sig_block.endswith("\n"):
        raise VerificationError("time_anchor_proof_malformed")
    note_lines = note_text[:-1].split("\n")
    if len(note_lines) < 3 or any(line == "" for line in note_lines):
        raise VerificationError("time_anchor_proof_malformed")
    origin = note_lines[0]
    size_txt = note_lines[1]
    if not size_txt or (len(size_txt) > 1 and size_txt.startswith("0")) or not size_txt.isdigit():
        raise VerificationError("time_anchor_proof_malformed")
    tree_size = int(size_txt)
    root_hash = decode_base64_canonical(note_lines[2])
    if root_hash is None or len(root_hash) != 32:
        raise VerificationError("time_anchor_proof_malformed")
    if origin != authority:
        raise VerificationError("time_anchor_authority_mismatch")

    log_auth = False
    attestations: list[dict[str, Any]] = []
    seen_sigs: set[tuple[str, bytes]] = set()
    for sline in sig_block[:-1].split("\n"):
        if not sline.startswith("\u2014 "):
            raise VerificationError("time_anchor_proof_malformed")
        rest = sline[2:]
        if " " not in rest:
            raise VerificationError("time_anchor_proof_malformed")
        name, val_b64 = rest.split(" ", 1)
        raw_val = decode_base64_canonical(val_b64)
        if raw_val is None or len(raw_val) < 5:
            raise VerificationError("time_anchor_proof_malformed")
        kid4, payload = raw_val[:4], raw_val[4:]
        if (name, kid4) in seen_sigs:
            raise VerificationError("time_anchor_proof_malformed")
        seen_sigs.add((name, kid4))
        matched = next((k for k in ckeys if k[0] == name and k[1] == kid4), None)
        if matched is None:
            continue
        _, _, stype, spub = matched
        is_log = name == origin
        if stype == 0x01:
            if len(payload) != 64:
                raise VerificationError("time_anchor_signature_invalid")
            try:
                _verify_ed25519_raw(spub, note_text.encode("utf-8"), payload)
            except VerificationError as exc:
                raise VerificationError("time_anchor_signature_invalid") from exc
            log_auth = log_auth or is_log
        elif stype == 0x04:
            if len(payload) != 72:
                raise VerificationError("time_anchor_signature_invalid")
            ts = struct.unpack(">Q", payload[:8])[0]
            msg = f"cosignature/v1\ntime {ts}\n".encode("utf-8") + note_text.encode("utf-8")
            try:
                _verify_ed25519_raw(spub, msg, payload[8:])
            except VerificationError as exc:
                raise VerificationError("time_anchor_signature_invalid") from exc
            log_auth = log_auth or is_log
            attestations.append({
                "signer": name,
                "algorithm": "ed25519",
                "existed_no_later_than": format_utc_seconds(ts),
                "unix_seconds": ts,
            })
        elif stype == 0x06:
            if len(payload) != 8 + ML_DSA_44_SIGNATURE_BYTES:
                raise VerificationError("time_anchor_signature_invalid")
            ts = struct.unpack(">Q", payload[:8])[0]
            sub_msg = (
                b"subtree/v1\n\x00"
                + bytes([len(name.encode("utf-8"))])
                + name.encode("utf-8")
                + struct.pack(">Q", ts)
                + bytes([len(origin.encode("utf-8"))])
                + origin.encode("utf-8")
                + struct.pack(">QQ", 0, tree_size)
                + root_hash
            )
            _verify_mldsa44_raw(spub, sub_msg, payload[8:])
            log_auth = log_auth or is_log
            attestations.append({
                "signer": name,
                "algorithm": "ml-dsa-44",
                "existed_no_later_than": format_utc_seconds(ts),
                "unix_seconds": ts,
            })
    if not log_auth:
        raise VerificationError("time_anchor_log_unauthenticated")
    leaf_hash = hashlib.sha256(b"\x00" + digest_bytes).digest()
    if not _rfc9162_verify_inclusion(leaf_index, tree_size, leaf_hash, inclusion, root_hash):
        raise VerificationError("time_anchor_inclusion_invalid")
    if not attestations:
        raise VerificationError("time_anchor_not_timestamped")
    if not any(att["unix_seconds"] == observed_at for att in attestations):
        raise VerificationError("time_anchor_time_mismatch")
    return attestations


def _rt_tag(name: bytes) -> int:
    return int.from_bytes(name.ljust(4, b"\x00"), "little")


def _parse_rt_msg(data: bytes) -> dict[int, bytes]:
    if len(data) < 4:
        raise VerificationError("time_anchor_proof_malformed")
    count = struct.unpack("<I", data[:4])[0]
    if count == 0 or count > 64:
        raise VerificationError("time_anchor_proof_malformed")
    header = 4 + 4 * (count - 1) + 4 * count
    if len(data) < header:
        raise VerificationError("time_anchor_proof_malformed")
    offsets = [0] + [struct.unpack("<I", data[4 + 4 * i : 8 + 4 * i])[0] for i in range(count - 1)]
    values = data[header:]
    pairs: dict[int, bytes] = {}
    prev_tag: int | None = None
    for i in range(count):
        tag = struct.unpack("<I", data[4 + 4 * (count - 1) + 4 * i : 8 + 4 * (count - 1) + 4 * i])[0]
        if prev_tag is not None and prev_tag >= tag:
            raise VerificationError("time_anchor_proof_malformed")
        prev_tag = tag
        start = offsets[i]
        end = offsets[i + 1] if i + 1 < count else len(values)
        if start % 4 or end % 4 or start > end or end > len(values):
            raise VerificationError("time_anchor_proof_malformed")
        pairs[tag] = values[start:end]
    return pairs


def _split_rt_packet(raw: bytes) -> tuple[bytes, bytes, bytes]:
    if not raw.startswith(b"ROUGHTIM") or len(raw) < 12:
        raise VerificationError("time_anchor_proof_malformed")
    length = struct.unpack("<I", raw[8:12])[0]
    end = 12 + length
    if end > len(raw):
        raise VerificationError("time_anchor_proof_malformed")
    return raw[:end], raw[12:end], raw[end:]


def _rt_req(msg: Mapping[int, bytes], name: bytes, exact_len: int | None = None) -> bytes:
    val = msg.get(_rt_tag(name))
    if val is None or (exact_len is not None and len(val) != exact_len):
        raise VerificationError("time_anchor_proof_malformed")
    return val


def _rt_u32(msg: Mapping[int, bytes], name: bytes) -> int:
    return int(struct.unpack("<I", _rt_req(msg, name, 4))[0])


def _rt_u64(msg: Mapping[int, bytes], name: bytes) -> int:
    return int(struct.unpack("<Q", _rt_req(msg, name, 8))[0])


def _rt_version_has_v1(raw: bytes) -> bool:
    if not raw or len(raw) % 4 != 0:
        return False
    count = len(raw) // 4
    return 1 in struct.unpack(f"<{count}I", raw)


def _verify_roughtime_anchor(
    authority: str,
    digest_bytes: bytes,
    observed_at: int,
    proof_bytes: bytes,
    servers: Mapping[str, bytes],
) -> list[dict[str, Any]]:
    server_key = servers.get(authority)
    if server_key is None:
        raise VerificationError("time_anchor_authority_untrusted")
    req_pkt, req_msg_bytes, rest = _split_rt_packet(proof_bytes)
    _resp_pkt, resp_msg_bytes, tail = _split_rt_packet(rest)
    if tail:
        raise VerificationError("time_anchor_proof_malformed")
    req = _parse_rt_msg(req_msg_bytes)
    resp = _parse_rt_msg(resp_msg_bytes)
    if not _rt_version_has_v1(_rt_req(req, b"VER")):
        raise VerificationError("time_anchor_proof_malformed")
    if _rt_u32(req, b"TYPE") != 0:
        raise VerificationError("time_anchor_proof_malformed")
    req_nonce = _rt_req(req, b"NONC", 32)
    srv = req.get(_rt_tag(b"SRV"))
    if srv is not None and srv != hashlib.sha512(b"\xff" + server_key).digest()[:32]:
        raise VerificationError("time_anchor_authority_mismatch")
    if req_nonce != digest_bytes:
        raise VerificationError("time_anchor_nonce_mismatch")
    if _rt_u32(resp, b"TYPE") != 1:
        raise VerificationError("time_anchor_proof_malformed")
    if _rt_req(resp, b"NONC", 32) != digest_bytes:
        raise VerificationError("time_anchor_nonce_mismatch")
    srep_bytes = _rt_req(resp, b"SREP")
    cert_bytes = _rt_req(resp, b"CERT")
    sig = _rt_req(resp, b"SIG")
    srep = _parse_rt_msg(srep_bytes)
    version = _rt_u32(srep, b"VER")
    radi = _rt_u32(srep, b"RADI")
    midp = _rt_u64(srep, b"MIDP")
    root = _rt_req(srep, b"ROOT", 32)
    if version != 1 or not _rt_version_has_v1(_rt_req(srep, b"VERS")) or radi == 0:
        raise VerificationError("time_anchor_proof_malformed")
    cert = _parse_rt_msg(cert_bytes)
    dele_bytes = _rt_req(cert, b"DELE")
    cert_sig = _rt_req(cert, b"SIG", 64)
    dele = _parse_rt_msg(dele_bytes)
    delegated_key = _rt_req(dele, b"PUBK", 32)
    mint = _rt_u64(dele, b"MINT")
    maxt = _rt_u64(dele, b"MAXT")
    try:
        _verify_ed25519_raw(server_key, b"Roughtime v1 delegation signature\x00" + dele_bytes, cert_sig)
    except VerificationError as exc:
        raise VerificationError("time_anchor_delegation_invalid") from exc
    if midp < mint or midp > maxt:
        raise VerificationError("time_anchor_delegation_invalid")
    try:
        _verify_ed25519_raw(delegated_key, b"Roughtime v1 response signature\x00" + srep_bytes, sig)
    except VerificationError as exc:
        raise VerificationError("time_anchor_signature_invalid") from exc
    path = resp.get(_rt_tag(b"PATH"), b"")
    indx = _rt_u32(resp, b"INDX")
    if len(path) % 32 != 0 or len(path) // 32 > 32:
        raise VerificationError("time_anchor_proof_malformed")
    node_hash = hashlib.sha512(b"\x00" + req_pkt).digest()[:32]
    for pos in range(0, len(path), 32):
        sib = path[pos : pos + 32]
        if (indx & 1) == 0:
            node_hash = hashlib.sha512(b"\x01" + node_hash + sib).digest()[:32]
        else:
            node_hash = hashlib.sha512(b"\x01" + sib + node_hash).digest()[:32]
        indx >>= 1
    if indx != 0 or node_hash != root:
        raise VerificationError("time_anchor_inclusion_invalid")
    if midp != observed_at:
        raise VerificationError("time_anchor_time_mismatch")
    bound = midp + radi
    if bound > 253_402_300_799:
        raise VerificationError("time_anchor_proof_malformed")
    return [{
        "signer": authority,
        "algorithm": "ed25519",
        "existed_no_later_than": format_utc_seconds(bound),
        "unix_seconds": bound,
    }]


def validate_time_anchor(
    anchor: Mapping[str, Any],
    expected_preimage_sha256: str,
) -> tuple[int, bytes, dict[str, Any]]:
    authority = anchor.get("authority")
    if (
        not isinstance(authority, str)
        or not authority.strip()
        or len(authority.encode("utf-8")) > MAX_TIME_ANCHOR_AUTHORITY_BYTES
        or any(ord(ch) < 0x20 or ord(ch) == 0x7F for ch in authority)
    ):
        raise VerificationError("invalid_time_anchor_authority")
    if anchor.get("anchored_digest_sha256") != expected_preimage_sha256:
        raise VerificationError("time_anchor_digest_mismatch")
    proof_bytes = decode_base64_canonical(anchor.get("proof_base64"))
    if proof_bytes is None:
        raise VerificationError("invalid_base64", "time_anchor.proof_base64")
    if len(proof_bytes) > MAX_TIME_ANCHOR_PROOF_BYTES:
        raise VerificationError("time_anchor_proof_too_large")
    observed_at = parse_utc_seconds(anchor.get("observed_at"), error_code="time_anchor_time_mismatch")
    summary = {
        "kind": anchor.get("kind"),
        "anchored_digest_sha256": anchor["anchored_digest_sha256"],
        "observed_at": anchor["observed_at"],
        "authority": authority,
        "proof_bytes": len(proof_bytes),
    }
    return observed_at, proof_bytes, summary


def evaluate_time_anchor(
    anchor: Mapping[str, Any] | None,
    expected_preimage_sha256: str,
    trust: Mapping[str, Any] | None,
) -> tuple[str, list[dict[str, Any]], str | None]:
    if anchor is None:
        return "not_present", [], None
    observed_at, proof_bytes, _ = validate_time_anchor(anchor, expected_preimage_sha256)
    if trust is None:
        return "not_attempted", [], None
    kind = anchor.get("kind")
    if kind == "rfc3161_tsa":
        return "kind_unsupported", [], "time_anchor_kind_unsupported"
    ckeys, rservers = _parse_trust_roots(trust)
    digest_bytes = bytes.fromhex(expected_preimage_sha256)
    try:
        if kind == "transparency_log_inclusion":
            atts = _verify_tlog_anchor(str(anchor["authority"]), digest_bytes, observed_at, proof_bytes, ckeys)
        elif kind == "roughtime":
            atts = _verify_roughtime_anchor(str(anchor["authority"]), digest_bytes, observed_at, proof_bytes, rservers)
        else:
            raise VerificationError("time_anchor_kind_unsupported")
        return "verified", atts, None
    except VerificationError as exc:
        if exc.code == "time_anchor_authority_untrusted":
            return "authority_untrusted", [], exc.code
        raise


# ---------------------------------------------------------------------------
# Archive seals, renewal chains, seal sets, and file seals (#541)
# ---------------------------------------------------------------------------

def parse_seal_policy(policy: str | bytes | Mapping[str, Any]) -> dict[str, Any]:
    if isinstance(policy, (str, bytes)):
        raw = policy.encode("utf-8") if isinstance(policy, str) else policy
        doc = parse_json_unique(raw, max_bytes=MAX_POLICY_BYTES, too_large_code="policy_too_large")
        validate_schema = True
    elif isinstance(policy, Mapping):
        doc = dict(policy)
        validate_schema = "policy_version" in doc
    else:
        raise VerificationError("invalid_policy")
    if not isinstance(doc, dict):
        raise VerificationError("invalid_policy")
    if validate_schema:
        validate_against_schema("archive-seal-policy.schema.json", doc, "invalid_policy")
    eval_raw = doc.get("evaluation_time")
    if eval_raw is not None:
        parse_utc_seconds(eval_raw, error_code="invalid_evaluation_time")
    seen_algs: set[str] = set()
    for item in doc.get("weak_algorithms", []):
        if not isinstance(item, Mapping):
            raise VerificationError("invalid_policy")
        alg = str(item.get("alg", ""))
        if not alg or alg in seen_algs:
            raise VerificationError("invalid_policy")
        seen_algs.add(alg)
        parse_utc_seconds(item.get("weak_after"), error_code="invalid_policy")
    seen_kids: set[str] = set()
    for req in doc.get("required_seal_keys", []):
        if not isinstance(req, Mapping):
            raise VerificationError("invalid_policy")
        kid = str(req.get("key_id", ""))
        if kid in seen_kids:
            raise VerificationError("invalid_policy")
        seen_kids.add(kid)
    _parse_trust_roots(doc.get("time_anchor_trust"))
    return doc


def _check_seal_or_renewal_structure(
    text: str,
    *,
    is_renewal: bool,
    bundle_summary: Mapping[str, Any] | None,
    prior_file_sha256: str | None,
) -> dict[str, Any]:
    doc = parse_json_unique(text.encode("utf-8"), max_bytes=MAX_SEAL_BYTES, too_large_code="seal_too_large")
    schema_name = "archive-seal-renewal.schema.json" if is_renewal else "archive-seal.schema.json"
    err_code = "invalid_renewal_schema" if is_renewal else "invalid_seal_schema"
    if not isinstance(doc, dict):
        raise VerificationError(err_code)
    validate_against_schema(schema_name, doc, err_code)
    signer_note = doc.get("signer_note")
    if isinstance(signer_note, str) and len(signer_note.encode("utf-8")) > MAX_SIGNER_NOTE_BYTES:
        raise VerificationError("signer_note_too_large")
    parse_utc_seconds(doc.get("sealed_at"), error_code=err_code)
    if is_renewal:
        if prior_file_sha256 is not None and doc.get("prior_seal_sha256") != prior_file_sha256:
            raise VerificationError("renewal_prior_seal_mismatch")
        preimage = (
            f"agentciv-archive-renewal-v1\n{doc['bundle_sha256']}\n{doc['root_digest_sha256']}\n"
            f"{doc['prior_seal_sha256']}\n{doc['alg']}\n{doc['key_id']}\n{doc['sealed_at']}\n"
        )
    else:
        preimage = (
            f"agentciv-archive-seal-v1\n{doc['bundle_sha256']}\n{doc['root_digest_sha256']}\n"
            f"{doc['alg']}\n{doc['key_id']}\n{doc['sealed_at']}\n"
        )
    if bundle_summary is not None:
        if doc["bundle_sha256"] != bundle_summary["bundle_sha256"]:
            raise VerificationError("bundle_digest_mismatch")
        if doc["root_digest_sha256"] != bundle_summary["root_digest_sha256"]:
            raise VerificationError("root_digest_mismatch")
    alg = str(doc["alg"])
    if alg not in ARCHIVE_ALGS:
        raise VerificationError("unknown_algorithm", alg)
    expected_pub_len, expected_sig_len = ARCHIVE_ALGS[alg]
    pubkey = decode_base64_canonical(doc.get("pubkey_b64"))
    if pubkey is None:
        raise VerificationError("invalid_base64", "pubkey_b64")
    if len(pubkey) != expected_pub_len:
        raise VerificationError("invalid_pubkey_length")
    sig = decode_base64_canonical(doc.get("signature_b64"))
    if sig is None:
        raise VerificationError("invalid_base64", "signature_b64")
    if len(sig) != expected_sig_len:
        raise VerificationError("invalid_signature_length")
    if sign_request.key_id(alg, pubkey) != doc["key_id"]:
        raise VerificationError("key_id_mismatch")
    preimage_sha = sha256_hex(preimage.encode("utf-8"))
    anchor_raw = doc.get("time_anchor")
    anchor_summary: dict[str, Any] | None = None
    if anchor_raw is not None:
        _, _, anchor_summary = validate_time_anchor(anchor_raw, preimage_sha)
    return {
        "doc": doc,
        "preimage": preimage,
        "preimage_sha256": preimage_sha,
        "anchor_summary": anchor_summary,
        "file_sha256": sha256_hex(text.encode("utf-8")),
    }


def _verify_seal_or_renewal(
    text: str,
    *,
    is_renewal: bool,
    bundle_summary: Mapping[str, Any] | None,
    prior_file_sha256: str | None,
    trust: Mapping[str, Any] | None,
) -> dict[str, Any]:
    checked = _check_seal_or_renewal_structure(
        text,
        is_renewal=is_renewal,
        bundle_summary=bundle_summary,
        prior_file_sha256=prior_file_sha256,
    )
    doc = checked["doc"]
    verify_algorithm_signature(
        alg=str(doc["alg"]),
        key_id_expected=str(doc["key_id"]),
        pubkey_b64=str(doc["pubkey_b64"]),
        signature_b64=str(doc["signature_b64"]),
        preimage=checked["preimage"].encode("utf-8"),
    )
    anchor_raw = doc.get("time_anchor")
    anchor_status, attestations, anchor_err = evaluate_time_anchor(anchor_raw, checked["preimage_sha256"], trust)
    return {
        "kind": "renewal" if is_renewal else "seal",
        "file_sha256": checked["file_sha256"],
        "prior_seal_sha256": doc.get("prior_seal_sha256") if is_renewal else None,
        "alg": doc["alg"],
        "key_id": doc["key_id"],
        "sealed_at": doc["sealed_at"],
        "bundle_sha256": doc["bundle_sha256"],
        "root_digest_sha256": doc["root_digest_sha256"],
        "preimage_sha256": checked["preimage_sha256"],
        "time_anchor_present": anchor_raw is not None,
        "time_anchor_kind": anchor_raw.get("kind") if isinstance(anchor_raw, Mapping) else None,
        "time_anchor_verification": anchor_status,
        "time_anchor_verification_error": anchor_err,
        "attestations": attestations,
    }


def inspect_archive_seal(
    seal_text: str,
    *,
    bundle_text: str | None = None,
    trust: Mapping[str, Any] | None = None,
) -> dict[str, Any]:
    """Inspect a detached archive seal without turning crypto/anchor failures into exceptions."""
    bundle_summary = compute_root_digest(bundle_text) if bundle_text is not None else None
    checked = _check_seal_or_renewal_structure(
        seal_text,
        is_renewal=False,
        bundle_summary=bundle_summary,
        prior_file_sha256=None,
    )
    doc = checked["doc"]
    crypto_status = "verified"
    crypto_error: str | None = None
    verified = False
    try:
        verify_algorithm_signature(
            alg=str(doc["alg"]),
            key_id_expected=str(doc["key_id"]),
            pubkey_b64=str(doc["pubkey_b64"]),
            signature_b64=str(doc["signature_b64"]),
            preimage=checked["preimage"].encode("utf-8"),
        )
        verified = True
    except VerificationError as exc:
        if exc.code == "unsupported_algorithm":
            crypto_status = "unsupported_algorithm"
        else:
            crypto_status = "failed"
        crypto_error = exc.code

    anchor_raw = doc.get("time_anchor")
    anchor_present = anchor_raw is not None
    if anchor_present:
        try:
            anchor_status, attestations, anchor_err = evaluate_time_anchor(
                anchor_raw,
                checked["preimage_sha256"],
                trust,
            )
        except VerificationError as exc:
            anchor_status, attestations, anchor_err = "failed", [], exc.code
    else:
        anchor_status, attestations, anchor_err = "not_present", [], None
    anchor_verified = anchor_status == "verified"

    return {
        "valid": True,
        "seal_version": doc["seal_version"],
        "preimage_version": doc["preimage_version"],
        "alg": doc["alg"],
        "key_id": doc["key_id"],
        "sealed_at": doc["sealed_at"],
        "bundle_sha256": doc["bundle_sha256"],
        "canonical_records_sha256": bundle_summary["canonical_records_sha256"] if bundle_summary else None,
        "record_count": bundle_summary["record_count"] if bundle_summary else None,
        "root_digest_sha256": doc["root_digest_sha256"],
        "preimage_sha256": checked["preimage_sha256"],
        "verification_scope": "structural_digest_and_signature" if verified else "structural_and_digest_only",
        "structural_checks_passed": True,
        "cryptographic_verification": crypto_status,
        "cryptographic_verification_error": crypto_error,
        "cryptographic_signature_verified": verified,
        "pq_seal_feature_enabled": sign_request.ml_dsa_available(),
        "time_anchor_present": anchor_present,
        "time_anchor_verification_scope": (
            ("cryptographic_time_anchor" if anchor_verified else "structural_and_digest_only")
            if anchor_present
            else None
        ),
        "time_anchor_verification": anchor_status,
        "time_anchor_verification_error": anchor_err,
        "time_anchor_cryptographically_verified": anchor_verified,
        "time_anchor_attestations": attestations,
        "time_anchor": checked["anchor_summary"],
        "source_authenticity": "key_possession_verified_only" if verified else "unverified",
        "authority_transferred": False,
    }


def verify_archive_seal(
    seal_text: str,
    *,
    bundle_text: str | None = None,
    trust: Mapping[str, Any] | None = None,
    policy: str | bytes | Mapping[str, Any] | None = None,
) -> dict[str, Any]:
    if policy is not None:
        parsed_policy = parse_seal_policy(policy)
        if parsed_policy.get("required_seal_keys"):
            raise VerificationError("seal_set_policy_requires_verify_seal_set")
        if parsed_policy.get("weak_algorithms"):
            raise VerificationError("weak_algorithm_policy_requires_verify_seal_chain")
        if trust is None:
            trust = parsed_policy.get("time_anchor_trust")
    bundle_summary = compute_root_digest(bundle_text) if bundle_text is not None else None
    return _verify_seal_or_renewal(
        seal_text,
        is_renewal=False,
        bundle_summary=bundle_summary,
        prior_file_sha256=None,
        trust=trust,
    )


def verify_seal_renewal_chain(
    file_texts: Sequence[str],
    *,
    bundle_text: str | None = None,
    policy: str | bytes | Mapping[str, Any] | None = None,
    evaluation_time: int | str | None = None,
    _allow_required_keys: bool = False,
) -> dict[str, Any]:
    if not file_texts:
        raise VerificationError("empty_chain", link_index=0)
    parsed_policy = parse_seal_policy(policy) if policy is not None else None
    if parsed_policy is not None and not _allow_required_keys and parsed_policy.get("required_seal_keys"):
        raise VerificationError("seal_set_policy_requires_verify_seal_set", link_index=0)
    if len(file_texts) - 1 > MAX_RENEWALS:
        raise VerificationError("renewal_chain_too_long", link_index=MAX_RENEWALS + 1)

    eval_raw = evaluation_time if evaluation_time is not None else (parsed_policy.get("evaluation_time") if parsed_policy else None)
    eval_time = (
        eval_raw
        if isinstance(eval_raw, int) and not isinstance(eval_raw, bool)
        else (parse_utc_seconds(eval_raw, error_code="invalid_evaluation_time") if eval_raw is not None else None)
    )
    bundle_summary = compute_root_digest(bundle_text) if bundle_text is not None else None
    trust = parsed_policy.get("time_anchor_trust") if parsed_policy is not None else None
    weak_map: dict[str, int] = {}
    if parsed_policy is not None:
        for entry in parsed_policy.get("weak_algorithms", []):
            weak_map[str(entry["alg"])] = parse_utc_seconds(entry["weak_after"], error_code="invalid_policy")

    seen_hashes: set[str] = set()
    link_reports: list[dict[str, Any]] = []
    expected_bundle_sha: str | None = None
    expected_root_sha: str | None = None
    prior_hash: str | None = None

    for idx, raw_text in enumerate(file_texts):
        file_sha = sha256_hex(raw_text.encode("utf-8"))
        if file_sha in seen_hashes:
            raise VerificationError("renewal_chain_cycle", f"link {idx}", link_index=idx)
        seen_hashes.add(file_sha)
        try:
            res = _verify_seal_or_renewal(
                raw_text,
                is_renewal=idx > 0,
                bundle_summary=bundle_summary,
                prior_file_sha256=prior_hash,
                trust=trust,
            )
        except VerificationError as exc:
            raise VerificationError(exc.code, f"link {idx}", link_index=idx) from exc
        if idx == 0:
            expected_bundle_sha = res["bundle_sha256"]
            expected_root_sha = res["root_digest_sha256"]
        else:
            if res["bundle_sha256"] != expected_bundle_sha:
                raise VerificationError("bundle_digest_mismatch", f"link {idx}", link_index=idx)
            if res["root_digest_sha256"] != expected_root_sha:
                raise VerificationError("root_digest_mismatch", f"link {idx}", link_index=idx)
        link_reports.append(res)
        prior_hash = file_sha

    n = len(link_reports)
    trusted: list[list[bool]] = [[] for _ in range(n)]

    def is_weak_at(alg: str, at_unix: int) -> bool:
        return alg in weak_map and weak_map[alg] <= at_unix

    def find_protector(after: int, deadline: int) -> int | None:
        for k in range(after + 1, n):
            k_alg = str(link_reports[k]["alg"])
            for att, ok in zip(link_reports[k]["attestations"], trusted[k]):
                ts = int(att["unix_seconds"])
                if ok and ts < deadline and not is_weak_at(k_alg, ts):
                    return k
        return None

    for j in range(n - 1, -1, -1):
        flags: list[bool] = []
        for att in link_reports[j]["attestations"]:
            a_alg = str(att["algorithm"])
            ts = int(att["unix_seconds"])
            if is_weak_at(a_alg, ts):
                flags.append(False)
            elif eval_time is not None and a_alg in weak_map and weak_map[a_alg] <= eval_time:
                flags.append(find_protector(j, weak_map[a_alg]) is not None)
            else:
                flags.append(True)
        trusted[j] = flags

    evaluated: list[dict[str, Any]] = []
    policy_satisfied = True
    for idx, link in enumerate(link_reports):
        alg = str(link["alg"])
        deadline = weak_map.get(alg)
        weak_after_str = format_utc_seconds(deadline) if deadline is not None else None
        if eval_time is not None and deadline is not None and deadline <= eval_time:
            prot = find_protector(idx, deadline)
            if prot is not None:
                p_status, p_fail = "protected_by_renewal", None
            else:
                policy_satisfied = False
                p_status = "unprotected"
                if idx + 1 == n:
                    p_fail = "no_later_renewal"
                else:
                    best = 0
                    for k in range(idx + 1, n):
                        k_alg = str(link_reports[k]["alg"])
                        for att, ok in zip(link_reports[k]["attestations"], trusted[k]):
                            ts = int(att["unix_seconds"])
                            rank = 1 if not ok else (2 if is_weak_at(k_alg, ts) else (3 if ts >= deadline else 0))
                            best = max(best, rank)
                    p_fail = (
                        "renewal_time_not_anchored",
                        "time_anchor_algorithm_weak",
                        "renewal_algorithm_weak_when_made",
                        "renewal_after_weak_date",
                    )[best]
        else:
            p_status, prot, p_fail = "algorithm_not_weak", None, None
        evaluated.append({
            **link,
            "index": idx,
            "cryptographic_signature_verified": True,
            "time_anchor_attestations": link["attestations"],
            "time_basis": "verified_time_anchor" if link["time_anchor_verification"] == "verified" else "signer_claimed",
            "signature_algorithm_weak_after": weak_after_str,
            "policy_status": p_status,
            "protected_by_link": prot,
            "policy_failure": p_fail,
        })

    return {
        "chain_verified": True,
        "policy_satisfied": policy_satisfied,
        "evaluation_time": format_utc_seconds(eval_time) if eval_time is not None else None,
        "bundle_sha256": expected_bundle_sha,
        "root_digest_sha256": expected_root_sha,
        "record_count": bundle_summary["record_count"] if bundle_summary else None,
        "chain_length": len(evaluated),
        "links": evaluated,
        "verification_scope": "structure_signatures_chain_time_anchors_and_policy",
        "pq_seal_feature_enabled": sign_request.ml_dsa_available(),
        "source_authenticity": "key_possession_verified_only",
        "authority_transferred": False,
    }


def _extract_member_link_keys(chain: Sequence[str]) -> list[dict[str, str] | None]:
    keys: list[dict[str, str] | None] = []
    for pos, raw_text in enumerate(chain):
        try:
            doc = parse_json_unique(raw_text.encode("utf-8"), max_bytes=MAX_SEAL_BYTES, too_large_code="seal_too_large")
            schema_name = "archive-seal.schema.json" if pos == 0 else "archive-seal-renewal.schema.json"
            validate_against_schema(schema_name, doc, "invalid_seal_schema" if pos == 0 else "invalid_renewal_schema")
            keys.append({"alg": str(doc["alg"]), "key_id": str(doc["key_id"])})
        except VerificationError:
            keys.append(None)
    return keys


def verify_seal_set(
    member_chains: Sequence[Sequence[str]],
    *,
    bundle_text: str | None = None,
    policy: str | bytes | Mapping[str, Any],
    evaluation_time: int | str | None = None,
) -> dict[str, Any]:
    parsed_policy = parse_seal_policy(policy)
    required = list(parsed_policy.get("required_seal_keys", []))
    if not required:
        raise VerificationError("seal_set_policy_without_required_keys")
    if not member_chains or len(member_chains) > MAX_SEAL_SET_MEMBERS:
        raise VerificationError("seal_set_member_count")

    eval_raw = evaluation_time if evaluation_time is not None else parsed_policy.get("evaluation_time")
    eval_time = (
        eval_raw
        if isinstance(eval_raw, int) and not isinstance(eval_raw, bool)
        else (parse_utc_seconds(eval_raw, error_code="invalid_evaluation_time") if eval_raw is not None else None)
    )
    weak_map: dict[str, int] = {
        str(e["alg"]): parse_utc_seconds(e["weak_after"], error_code="invalid_policy")
        for e in parsed_policy.get("weak_algorithms", [])
    }
    pinned_set = {(str(r["alg"]), str(r["key_id"])) for r in required}

    member_results: list[dict[str, Any]] = []
    bundle_sha: str | None = None
    root_sha: str | None = None
    record_count: int | None = None
    if bundle_text is not None:
        summary = compute_root_digest(bundle_text)
        bundle_sha = summary["bundle_sha256"]
        root_sha = summary["root_digest_sha256"]
        record_count = summary["record_count"]

    raw_outcomes: list[tuple[int, Sequence[str], list[dict[str, str] | None], bool, dict[str, Any] | None, VerificationError | None]] = []
    for idx, chain in enumerate(member_chains):
        keys = _extract_member_link_keys(chain)
        pinned = any(lk is None or (lk["alg"], lk["key_id"]) in pinned_set for lk in keys)
        try:
            rep = verify_seal_renewal_chain(
                chain,
                bundle_text=bundle_text,
                policy=parsed_policy,
                evaluation_time=eval_time,
                _allow_required_keys=True,
            )
            raw_outcomes.append((idx, chain, keys, pinned, rep, None))
        except VerificationError as exc:
            raw_outcomes.append((idx, chain, keys, pinned, None, exc))

    if bundle_sha is None:
        first_pinned_ok = next((o[4] for o in raw_outcomes if o[3] and o[4] is not None), None)
        first_ok = first_pinned_ok or next((o[4] for o in raw_outcomes if o[4] is not None), None)
        if first_ok is not None:
            bundle_sha = first_ok["bundle_sha256"]
            root_sha = first_ok["root_digest_sha256"]

    for idx, chain, keys, pinned, m_rep, m_err in raw_outcomes:
        if m_rep is not None and bundle_sha is not None and root_sha is not None:
            if m_rep["bundle_sha256"] != bundle_sha:
                m_rep, m_err = None, VerificationError("bundle_digest_mismatch", link_index=0)
            elif m_rep["root_digest_sha256"] != root_sha:
                m_rep, m_err = None, VerificationError("root_digest_mismatch", link_index=0)
        if m_rep is not None:
            status = "counted" if pinned else "unpinned_ignored"
            member_results.append({
                "index": idx,
                "link_count": len(chain),
                "link_keys": keys,
                "pinned": pinned,
                "chain_verified": True,
                "error": None,
                "error_link": None,
                "status": status,
                "links": m_rep["links"],
                "report": m_rep,
            })
        else:
            assert m_err is not None
            status = "failed" if pinned else "unpinned_ignored"
            member_results.append({
                "index": idx,
                "link_count": len(chain),
                "link_keys": keys,
                "pinned": pinned,
                "chain_verified": False,
                "error": m_err.code,
                "error_link": m_err.link_index if m_err.link_index is not None else 0,
                "status": status,
                "links": [],
                "report": None,
            })

    required_reports: list[dict[str, Any]] = []
    for r in required:
        alg = str(r["alg"])
        kid = str(r["key_id"])
        deadline = weak_map.get(alg)
        weak_now = eval_time is not None and deadline is not None and deadline <= eval_time
        chosen: tuple[int, dict[str, Any]] | None = None
        for member in member_results:
            if member["status"] != "counted":
                continue
            for link in member["links"]:
                if link["alg"] == alg and link["key_id"] == kid:
                    if weak_now:
                        if link["policy_status"] == "protected_by_renewal":
                            chosen = (member["index"], link)
                            break
                    elif link["policy_status"] != "unprotected":
                        chosen = (member["index"], link)
                        break
            if chosen is not None:
                break
        if weak_now:
            r_status = "protected_by_renewal" if chosen is not None else "dropped_weak"
        else:
            r_status = "satisfied" if chosen is not None else "missing"
        required_reports.append({
            "alg": alg,
            "key_id": kid,
            "algorithm_weak_after": format_utc_seconds(deadline) if deadline is not None else None,
            "weak_at_evaluation_time": weak_now,
            "status": r_status,
            "member": chosen[0] if chosen is not None else None,
            "link": chosen[1]["index"] if chosen is not None else None,
        })

    strong_required_keys = sum(1 for item in required_reports if not item["weak_at_evaluation_time"])
    failures: list[str] = []
    if any(member["status"] == "failed" for member in member_results):
        failures.append("seal_set_member_failed")
    if any(item["status"] == "missing" for item in required_reports):
        failures.append("seal_set_incomplete")
    if strong_required_keys == 0:
        failures.append("no_strong_member")

    missing = [
        {"alg": item["alg"], "key_id": item["key_id"]}
        for item in required_reports
        if item["status"] in ("missing", "dropped_weak")
    ]
    return {
        "policy_satisfied": not failures,
        "failures": failures,
        "evaluation_time": format_utc_seconds(eval_time) if eval_time is not None else None,
        "bundle_sha256": bundle_sha,
        "root_digest_sha256": root_sha,
        "record_count": record_count,
        "required_keys": required_reports,
        "strong_required_keys": strong_required_keys,
        "members": member_results,
        "missing_required_keys": missing,
        "verification_scope": "seal_set_all_pinned_keys_structure_signatures_chains_time_anchors_and_policy",
        "pq_seal_feature_enabled": sign_request.ml_dsa_available(),
        "source_authenticity": "key_possession_verified_only",
        "authority_transferred": False,
    }


def check_file_seal(
    subject_bytes: bytes,
    seal_text: str,
    *,
    expected_purpose: str | None = None,
    expected_subject_name: str | None = None,
) -> dict[str, Any]:
    if len(subject_bytes) > MAX_SUBJECT_BYTES:
        raise VerificationError("subject_too_large")
    doc = parse_json_unique(seal_text.encode("utf-8"), max_bytes=MAX_SEAL_BYTES, too_large_code="seal_too_large")
    if not isinstance(doc, dict):
        raise VerificationError("invalid_file_seal_schema")
    validate_against_schema("file-seal.schema.json", doc, "invalid_file_seal_schema")
    signer_note = doc.get("signer_note")
    if isinstance(signer_note, str) and len(signer_note.encode("utf-8")) > MAX_SIGNER_NOTE_BYTES:
        raise VerificationError("signer_note_too_large")
    if expected_purpose is not None and doc.get("purpose") != expected_purpose:
        raise VerificationError("purpose_mismatch")
    if expected_subject_name is not None and doc.get("subject_name") != expected_subject_name:
        raise VerificationError("subject_name_mismatch")
    actual_sha = sha256_hex(subject_bytes)
    if doc.get("subject_bytes") != len(subject_bytes):
        raise VerificationError("subject_length_mismatch")
    if doc.get("subject_sha256") != actual_sha:
        raise VerificationError("subject_digest_mismatch")
    parse_utc_seconds(doc.get("sealed_at"), error_code="invalid_sealed_at")
    preimage = (
        f"agentciv-file-seal-v1\n{doc['purpose']}\n{doc['subject_name']}\n{doc['subject_bytes']}\n"
        f"{doc['subject_sha256']}\n{doc['alg']}\n{doc['key_id']}\n{doc['sealed_at']}\n"
    )
    pre_bytes = preimage.encode("utf-8")
    verify_algorithm_signature(
        alg=str(doc["alg"]),
        key_id_expected=str(doc["key_id"]),
        pubkey_b64=str(doc["pubkey_b64"]),
        signature_b64=str(doc["signature_b64"]),
        preimage=pre_bytes,
    )
    return {
        "verified": True,
        "file_seal_version": doc["file_seal_version"],
        "preimage_version": doc["preimage_version"],
        "purpose": doc["purpose"],
        "subject_name": doc["subject_name"],
        "subject_bytes": doc["subject_bytes"],
        "subject_sha256": actual_sha,
        "alg": doc["alg"],
        "key_id": doc["key_id"],
        "key_trusted": False,
        "sealed_at": doc["sealed_at"],
        "sealed_at_basis": "signer_claimed",
        "preimage_sha256": sha256_hex(pre_bytes),
        "file_sha256": sha256_hex(seal_text.encode("utf-8")),
        "verification_scope": "file_digest_length_name_purpose_and_signature",
        "pq_seal_feature_enabled": sign_request.ml_dsa_available(),
        "source_authenticity": "key_possession_verified_only",
        "build_provenance": "not_established_by_a_file_seal",
        "authority_transferred": False,
    }


def verify_file_seal(
    subject_bytes: bytes,
    seal_text: str,
    *,
    expected_purpose: str | None = None,
    expected_subject_name: str | None = None,
    trusted_key_ids: Sequence[str] | None = None,
) -> dict[str, Any]:
    if trusted_key_ids is not None and not trusted_key_ids:
        raise VerificationError("no_trusted_key")
    report = check_file_seal(
        subject_bytes,
        seal_text,
        expected_purpose=expected_purpose,
        expected_subject_name=expected_subject_name,
    )
    if trusted_key_ids is not None:
        if report["key_id"] not in trusted_key_ids:
            raise VerificationError("key_not_trusted")
        report["key_trusted"] = True
    return report


# ---------------------------------------------------------------------------
# Discovery verifiers: peer lists, rotations, referrals, revocations (#540)
# ---------------------------------------------------------------------------

def _origin_is_canonical(origin: str) -> bool:
    if origin.startswith("https://"):
        scheme, rest = "https", origin[len("https://") :]
    elif origin.startswith("http://"):
        scheme, rest = "http", origin[len("http://") :]
    else:
        return False
    host, sep, port = rest.rpartition(":")
    if not sep or "]" in port:
        host, port = rest, ""
    if port == ("443" if scheme == "https" else "80"):
        return False
    if scheme == "http" and host not in ("127.0.0.1", "[::1]"):
        return False
    if scheme == "https" and all(lbl.isdigit() for lbl in host.split(".")):
        return False
    return bool(host)


def _peer_list_content(doc: Mapping[str, Any]) -> str:
    lines = [
        "agentciv-peer-list-v1",
        str(doc["list_version"]),
        str(doc["content_trust"]),
        str(doc["outside_systems"]),
        str(doc["publisher_world_id"]),
        str(doc["publisher_origin"]),
        str(doc["sequence"]),
        str(doc["issued_at"]),
        str(doc["not_after"]),
        str(len(doc["entries"])),
    ]
    for entry in doc["entries"]:
        consent = entry["consent"]
        kids = entry.get("peer_key_ids") or []
        lines.extend([
            "entry",
            str(entry["peer_origin"]),
            str(entry["discovery_url"]),
            ",".join(str(k) for k in kids),
            str(consent["method"]),
            str(consent["obtained_at"]),
            str(consent["statement"]),
            str(consent.get("evidence_sha256") or ""),
            str(entry.get("note") or ""),
        ])
    return "".join(f"{line}\n" for line in lines)


def parse_peer_list(body: bytes) -> dict[str, Any]:
    doc = parse_json_unique(body, max_bytes=MAX_PEER_LIST_BYTES, too_large_code="peer_list_too_large")
    if not isinstance(doc, dict):
        raise VerificationError("invalid_peer_list_schema")
    validate_against_schema("peer-list.schema.json", doc, "invalid_peer_list_schema")
    issued = parse_utc_seconds(doc.get("issued_at"))
    not_after = parse_utc_seconds(doc.get("not_after"))
    if issued >= not_after:
        raise VerificationError("invalid_validity_window")
    if not_after - issued > MAX_DISCOVERY_VALIDITY_SECONDS:
        raise VerificationError("validity_window_too_long")
    pub_origin = str(doc["publisher_origin"])
    if not _origin_is_canonical(pub_origin):
        raise VerificationError("non_canonical_origin")
    peers: set[str] = set()
    for entry in doc["entries"]:
        if parse_utc_seconds(entry["consent"]["obtained_at"]) > issued:
            raise VerificationError("consent_after_issue")
        p_origin = str(entry["peer_origin"])
        if not _origin_is_canonical(p_origin):
            raise VerificationError("non_canonical_origin")
        if not str(entry["discovery_url"]).startswith(p_origin + "/"):
            raise VerificationError("discovery_url_origin_mismatch")
        if p_origin == pub_origin:
            raise VerificationError("self_listed")
        if p_origin in peers:
            raise VerificationError("duplicate_peer")
        peers.add(p_origin)
    signers: set[str] = set()
    for sig in doc["signatures"]:
        kid = str(sig["key_id"])
        if kid in signers:
            raise VerificationError("duplicate_signer")
        signers.add(kid)
    return doc


def verify_peer_list(
    body: bytes,
    *,
    now: int,
    world_id: str | None = None,
    origin: str | None = None,
    trusted_key_ids: Sequence[str] = (),
    previous: bytes | None = None,
) -> dict[str, Any]:
    doc = parse_peer_list(body)
    if origin is not None and origin != doc["publisher_origin"]:
        raise VerificationError("publisher_mismatch")
    if world_id is not None and world_id != doc["publisher_world_id"]:
        raise VerificationError("publisher_world_mismatch")
    content = _peer_list_content(doc)
    for sig in doc["signatures"]:
        preimage = f"{content}{sig['alg']}\n{sig['key_id']}\n".encode("utf-8")
        verify_algorithm_signature(
            alg=str(sig["alg"]),
            key_id_expected=str(sig["key_id"]),
            pubkey_b64=str(sig["pubkey_b64"]),
            signature_b64=str(sig["signature_b64"]),
            preimage=preimage,
        )
    if trusted_key_ids and not any(sig["key_id"] in trusted_key_ids for sig in doc["signatures"]):
        raise VerificationError("untrusted_signer")
    if previous is not None:
        try:
            prev_doc = parse_peer_list(previous)
        except VerificationError as exc:
            raise VerificationError("invalid_previous_list") from exc
        if prev_doc["publisher_origin"] != doc["publisher_origin"] or prev_doc["publisher_world_id"] != doc["publisher_world_id"]:
            raise VerificationError("previous_publisher_mismatch")
        if doc["sequence"] < prev_doc["sequence"]:
            raise VerificationError("sequence_rollback")
        if doc["sequence"] == prev_doc["sequence"] and content != _peer_list_content(prev_doc):
            raise VerificationError("sequence_reused")
    not_after = parse_utc_seconds(doc["not_after"])
    if now < parse_utc_seconds(doc["issued_at"]) - MAX_FUTURE_SKEW_SECONDS:
        raise VerificationError("not_yet_valid")
    if now > not_after:
        raise VerificationError("expired")
    sig_reports = [
        {
            "alg": s["alg"],
            "key_id": s["key_id"],
            "verified": True,
            "pinned": s["key_id"] in trusted_key_ids,
        }
        for s in doc["signatures"]
    ]
    return {
        "valid": True,
        "publisher_world_id": doc["publisher_world_id"],
        "publisher_origin": doc["publisher_origin"],
        "sequence": doc["sequence"],
        "not_after": not_after,
        "content_sha256": sha256_hex(content.encode("utf-8")),
        "signatures": sig_reports,
        "entries": [dict(e) for e in doc["entries"]],
    }


def _rotation_content(doc: Mapping[str, Any], rot: Mapping[str, Any]) -> str:
    commit = rot.get("next_key_commitment")
    domain = "agentciv-room-key-rotation-v2" if commit is not None else "agentciv-room-key-rotation-v1"
    lines = [
        domain,
        str(doc["rotations_version"]),
        str(doc["content_trust"]),
        str(doc["outside_systems"]),
        str(doc["world_id"]),
        str(doc["origin"]),
        str(rot["sequence"]),
        str(rot["issued_at"]),
        ",".join(rot["previous_key_ids"]),
        ",".join(rot["next_key_ids"]),
    ]
    if commit is not None:
        lines.extend([str(commit["digest_alg"]), str(commit["key_count"]), str(commit["digest_hex"])])
    return "".join(f"{line}\n" for line in lines)


def _commitment_preimage(digest_alg: str, world_id: str, origin: str, keys: Sequence[tuple[str, str, str]]) -> bytes:
    lines = ["agentciv-room-key-commitment-v1", digest_alg, world_id, origin, str(len(keys))]
    lines.extend(f"{alg} {pk}" for _, alg, pk in sorted(keys))
    return "".join(f"{line}\n" for line in lines).encode("utf-8")


def _check_prior_commitment(doc: Mapping[str, Any], before: Mapping[str, Any], rot: Mapping[str, Any]) -> str:
    commit = before.get("next_key_commitment")
    if commit is None:
        return "none"
    keys: list[tuple[str, str, str]] = []
    sigs = {s["key_id"]: s for s in rot["signatures"]}
    for kid in rot["next_key_ids"]:
        s = sigs[kid]
        keys.append((kid, s["alg"], s["pubkey_b64"]))
    d_alg = str(commit["digest_alg"])
    preimage = _commitment_preimage(d_alg, str(doc["world_id"]), str(doc["origin"]), keys)
    computed = hashlib.sha3_256(preimage).hexdigest() if d_alg == "sha3-256" else sha256_hex(preimage)
    if computed != commit["digest_hex"]:
        raise VerificationError("rotation_commitment_mismatch")
    return "satisfied"


def _check_rotation_pair(before: Mapping[str, Any] | None, rot: Mapping[str, Any]) -> None:
    unchanged = set(rot["previous_key_ids"]) == set(rot["next_key_ids"])
    commits_first = rot.get("next_key_commitment") is not None and (before is None or before.get("next_key_commitment") is None)
    if unchanged and not commits_first:
        raise VerificationError("rotation_without_change")
    if before is not None:
        if set(before["next_key_ids"]) != set(rot["previous_key_ids"]):
            raise VerificationError("rotation_chain_break")
        commit = before.get("next_key_commitment")
        if commit is not None:
            if rot.get("next_key_commitment") is None:
                raise VerificationError("rotation_commitment_dropped")
            if len(rot["next_key_ids"]) != commit["key_count"]:
                raise VerificationError("rotation_commitment_size_mismatch")


def parse_room_key_rotations(body: bytes) -> dict[str, Any]:
    doc = parse_json_unique(body, max_bytes=MAX_ROTATIONS_BYTES, too_large_code="room_key_rotations_too_large")
    if not isinstance(doc, dict):
        raise VerificationError("invalid_room_key_rotations_schema")
    validate_against_schema("room-key-rotations.schema.json", doc, "invalid_room_key_rotations_schema")
    if not _origin_is_canonical(str(doc["origin"])):
        raise VerificationError("non_canonical_origin")
    earlier: tuple[dict[str, Any], int] | None = None
    for rot in doc["rotations"]:
        issued = parse_utc_seconds(rot["issued_at"])
        if earlier is not None:
            if rot["sequence"] != earlier[0]["sequence"] + 1:
                raise VerificationError("rotation_sequence_gap")
            if issued <= earlier[1]:
                raise VerificationError("rotation_out_of_order")
        _check_rotation_pair(earlier[0] if earlier is not None else None, rot)
        req = list(rot["previous_key_ids"]) + [k for k in rot["next_key_ids"] if k not in rot["previous_key_ids"]]
        seen: set[str] = set()
        for sig in rot["signatures"]:
            kid = sig["key_id"]
            if kid in seen:
                raise VerificationError("duplicate_signer")
            if kid not in req:
                raise VerificationError("unexpected_signer")
            seen.add(kid)
        if len(seen) != len(req):
            raise VerificationError("missing_rotation_signature")
        earlier = (rot, issued)
    return doc


def verify_room_key_rotations(
    body: bytes,
    *,
    now: int,
    world_id: str | None = None,
    origin: str | None = None,
    current_key_ids: Sequence[str] | None = None,
    trusted_key_ids: Sequence[str] = (),
    previous: bytes | None = None,
) -> dict[str, Any]:
    doc = parse_room_key_rotations(body)
    if origin is not None and origin != doc["origin"]:
        raise VerificationError("publisher_mismatch")
    if world_id is not None and world_id != doc["world_id"]:
        raise VerificationError("publisher_world_mismatch")
    rots = doc["rotations"]
    for rot in rots:
        content = _rotation_content(doc, rot)
        for sig in rot["signatures"]:
            preimage = f"{content}{sig['alg']}\n{sig['key_id']}\n".encode("utf-8")
            verify_algorithm_signature(
                alg=str(sig["alg"]),
                key_id_expected=str(sig["key_id"]),
                pubkey_b64=str(sig["pubkey_b64"]),
                signature_b64=str(sig["signature_b64"]),
                preimage=preimage,
            )
    priors = ["none" if rots[0]["sequence"] == 1 else "not_visible"]
    priors += [_check_prior_commitment(doc, b, r) for b, r in zip(rots, rots[1:])]
    head = rots[-1]
    head_ids = list(head["next_key_ids"])
    if current_key_ids is not None and set(current_key_ids) != set(head_ids):
        raise VerificationError("rotation_head_mismatch")
    anchor_seq: int | None = None
    if trusted_key_ids:
        anchor_pos = None
        for pos in range(len(rots), 0, -1):
            if any(k in trusted_key_ids for k in rots[pos - 1]["next_key_ids"]):
                anchor_pos = pos
                break
        if anchor_pos is None and any(k in trusted_key_ids for k in rots[0]["previous_key_ids"]):
            anchor_pos = 0
        if anchor_pos is None:
            raise VerificationError("untrusted_signer")
        anchor_seq = int(rots[0]["sequence"]) - 1 + anchor_pos
    if previous is not None:
        try:
            prev_doc = parse_room_key_rotations(previous)
        except VerificationError as exc:
            raise VerificationError("invalid_previous_rotations") from exc
        if prev_doc["origin"] != doc["origin"] or prev_doc["world_id"] != doc["world_id"]:
            raise VerificationError("previous_publisher_mismatch")
        prev_rots = prev_doc["rotations"]
        if rots[-1]["sequence"] < prev_rots[-1]["sequence"]:
            raise VerificationError("rotation_rollback")
        if prev_rots[-1].get("next_key_commitment") is not None and rots[0]["sequence"] > prev_rots[-1]["sequence"] + 1:
            raise VerificationError("rotation_sequence_gap")
        ours = {r["sequence"]: _rotation_content(doc, r) for r in rots}
        for earlier in prev_rots:
            if earlier["sequence"] in ours and ours[earlier["sequence"]] != _rotation_content(prev_doc, earlier):
                raise VerificationError("rotation_sequence_reused")
        before = next((r for r in prev_rots if r["sequence"] + 1 == rots[0]["sequence"]), None)
        if before is not None:
            _check_rotation_pair(before, rots[0])
            priors[0] = _check_prior_commitment(doc, before, rots[0])
    if now < parse_utc_seconds(head["issued_at"]) - MAX_FUTURE_SKEW_SECONDS:
        raise VerificationError("not_yet_valid")
    return {
        "valid": True,
        "first_sequence": rots[0]["sequence"],
        "last_sequence": head["sequence"],
        "head_key_ids": head_ids,
        "anchor_sequence": anchor_seq,
        "prerotation": "committed" if head.get("next_key_commitment") is not None else "none",
        "prior_commitments": priors,
    }


def verify_referral(
    body: bytes,
    *,
    now: int,
    trusted_key_ids: Sequence[str],
    audiences: Sequence[str] = (),
    require_audience: bool = False,
    seen_ledger_bytes: bytes | None = None,
    revocations_bytes: bytes | None = None,
) -> dict[str, Any]:
    doc = parse_json_unique(
        body,
        max_bytes=MAX_REFERRAL_BYTES,
        invalid_code="invalid_json",
        too_large_code="referral_too_large",
        duplicate_code="referral_duplicate_member",
    )
    if not isinstance(doc, dict):
        raise VerificationError("invalid_referral_schema")
    if isinstance(doc.get("alg"), str) and doc["alg"] not in (sign_request.ED25519, sign_request.ML_DSA_65, sign_request.COMPOSITE):
        raise VerificationError("referral_unknown_algorithm")
    validate_against_schema("peer-referral.schema.json", doc, "invalid_referral_schema")
    issued = parse_utc_seconds(doc.get("issued_at"), error_code="invalid_timestamp")
    expires = parse_utc_seconds(doc.get("expires_at"), error_code="invalid_timestamp")
    if issued >= expires:
        raise VerificationError("invalid_validity_window")
    if expires - issued > MAX_DISCOVERY_VALIDITY_SECONDS:
        raise VerificationError("validity_window_too_long")

    aud = doc.get("audience")
    preimage_ver = "agentciv-peer-referral-v2" if aud is not None else "agentciv-peer-referral-v1"
    lines = [
        preimage_ver,
        str(doc["referral_id"]),
        str(doc["content_trust"]),
        str(doc["outside_systems"]),
        str(doc["world_id"]),
        str(doc["profile"]),
        str(doc["endpoint_url"]),
        str(doc["retention_seconds"]),
        str(doc["issued_at"]),
        str(doc["expires_at"]),
        str(doc["alg"]),
        str(doc["referrer_key_id"]),
    ]
    if aud is not None:
        lines.append(str(aud))
    preimage = "".join(f"{line}\n" for line in lines)
    pre_bytes = preimage.encode("utf-8")
    if not trusted_key_ids or len(trusted_key_ids) > MAX_PEER_TRUSTED_KEYS:
        raise VerificationError("referral_pin_required")
    verify_algorithm_signature(
        alg=str(doc["alg"]),
        key_id_expected=str(doc["referrer_key_id"]),
        pubkey_b64=str(doc["referrer_pubkey_b64"]),
        signature_b64=str(doc["signature_b64"]),
        preimage=pre_bytes,
    )
    if doc["referrer_key_id"] not in trusted_key_ids:
        raise VerificationError("untrusted_referrer")
    if aud is None:
        if require_audience:
            raise VerificationError("referral_audience_missing")
    elif aud not in audiences:
        raise VerificationError("referral_audience_mismatch")
    if now < issued - MAX_FUTURE_SKEW_SECONDS:
        raise VerificationError("not_yet_valid")
    if now >= expires:
        raise VerificationError("expired")

    if revocations_bytes is not None:
        try:
            rev_report = verify_referral_revocations(
                revocations_bytes,
                now=now,
                trusted_key_ids=trusted_key_ids,
            )
        except VerificationError as exc:
            if exc.code in ("revocation_list_expired", "unsupported_algorithm"):
                raise
            if exc.code == "untrusted_referrer":
                raise VerificationError("revocation_signer_mismatch") from exc
            raise VerificationError("invalid_revocation_list") from exc
        if rev_report["referrer_key_id"] != doc["referrer_key_id"]:
            raise VerificationError("revocation_signer_mismatch")
        if doc["referral_id"] in rev_report["revoked_referral_ids"]:
            raise VerificationError("referral_revoked")

    signed_sha256 = sha256_hex(pre_bytes)
    if seen_ledger_bytes is not None:
        ledger = _parse_seen_ledger(seen_ledger_bytes)
        for seen in ledger["entries"]:
            if seen.get("referrer_key_id") == doc["referrer_key_id"] and seen.get("referral_id") == doc["referral_id"]:
                if seen.get("signed_sha256") == signed_sha256:
                    raise VerificationError("referral_replayed")
                raise VerificationError("referral_id_reused")

    unsigned_fields = [k for k in ("note",) if k in doc]
    seen_entry = {
        "referrer_key_id": doc["referrer_key_id"],
        "referral_id": doc["referral_id"],
        "signed_sha256": signed_sha256,
        "expires_at": doc["expires_at"],
    }
    return {
        "valid": True,
        "referral_version": doc["referral_version"],
        "referral_id": doc["referral_id"],
        "content_trust": doc["content_trust"],
        "outside_systems": doc["outside_systems"],
        "world_id": doc["world_id"],
        "profile": doc["profile"],
        "endpoint_url": doc["endpoint_url"],
        "retention_seconds": doc["retention_seconds"],
        "issued_at": doc["issued_at"],
        "expires_at": doc["expires_at"],
        "evaluated_at": now,
        "alg": doc["alg"],
        "referrer_key_id": doc["referrer_key_id"],
        "audience": aud,
        "audience_bound": aud is not None,
        "preimage_version": preimage_ver,
        "signed_sha256": signed_sha256,
        "preimage_utf8": preimage,
        "unsigned_fields": unsigned_fields,
        "cryptographic_signature_verified": True,
        "signer_pinned": True,
        "replay_checked": seen_ledger_bytes is not None,
        "revocation_checked": revocations_bytes is not None,
        "seen_entry": seen_entry,
        "pq_seal_feature_enabled": sign_request.ml_dsa_available(),
        "verification_scope": "signed_referral_statement_only",
        "referral_is_endorsement": False,
        "access_granted": False,
        "identity_established": False,
        "authority_transferred": False,
        "endpoint_contacted": False,
    }


def _parse_seen_ledger(seen_ledger_bytes: bytes) -> dict[str, Any]:
    try:
        ledger = parse_json_unique(
            seen_ledger_bytes,
            max_bytes=MAX_SEEN_LEDGER_BYTES,
            invalid_code="invalid_seen_ledger",
            too_large_code="invalid_seen_ledger",
        )
    except VerificationError as exc:
        raise VerificationError("invalid_seen_ledger") from exc
    if not isinstance(ledger, dict) or ledger.get("ledger_version") != "agentciv-referral-seen/0.1-draft":
        raise VerificationError("invalid_seen_ledger")
    entries_raw = ledger.get("entries")
    if not isinstance(entries_raw, list) or len(entries_raw) > MAX_SEEN_ENTRIES:
        raise VerificationError("invalid_seen_ledger")
    for seen in entries_raw:
        if not isinstance(seen, dict):
            raise VerificationError("invalid_seen_ledger")
        if (
            not _HEX64_RE.fullmatch(str(seen.get("referrer_key_id", "")))
            or not _HEX64_RE.fullmatch(str(seen.get("signed_sha256", "")))
            or not isinstance(seen.get("referral_id"), str)
            or len(seen["referral_id"]) != 36
        ):
            raise VerificationError("invalid_seen_ledger")
        parse_utc_seconds(seen.get("expires_at"), error_code="invalid_seen_ledger")
    return ledger


def record_seen(
    seen_ledger_bytes: bytes | None,
    seen_entry: Mapping[str, Any],
    *,
    now: int | None = None,
) -> bytes:
    """Append a verified `seen_entry` to a bounded replay-protection seen ledger, pruning expired entries."""
    if seen_ledger_bytes is None:
        entries: list[dict[str, Any]] = []
    else:
        entries = list(_parse_seen_ledger(seen_ledger_bytes)["entries"])
    if now is not None:
        entries = [
            e for e in entries
            if parse_utc_seconds(e["expires_at"], error_code="invalid_seen_ledger") > now
        ]
    for e in entries:
        if e["referrer_key_id"] == seen_entry["referrer_key_id"] and e["referral_id"] == seen_entry["referral_id"]:
            if e["signed_sha256"] == seen_entry["signed_sha256"]:
                raise VerificationError("referral_replayed")
            raise VerificationError("referral_id_reused")
    if len(entries) >= MAX_SEEN_ENTRIES:
        raise VerificationError("seen_ledger_full")
    entries.append(dict(seen_entry))
    out = json.dumps(
        {"ledger_version": "agentciv-referral-seen/0.1-draft", "entries": entries},
        indent=2,
        ensure_ascii=False,
    ) + "\n"
    return out.encode("utf-8")


def _parse_and_verify_revocation_doc(
    body: bytes,
    *,
    now: int,
    trusted_key_ids: Sequence[str],
    check_time: bool = True,
) -> tuple[dict[str, Any], str]:
    doc = parse_json_unique(
        body,
        max_bytes=MAX_REVOCATION_BYTES,
        invalid_code="invalid_json",
        too_large_code="revocation_list_too_large",
        duplicate_code="revocation_duplicate_member",
    )
    if not isinstance(doc, dict):
        raise VerificationError("invalid_revocation_schema")
    if isinstance(doc.get("alg"), str) and doc["alg"] not in (sign_request.ED25519, sign_request.ML_DSA_65, sign_request.COMPOSITE):
        raise VerificationError("revocation_unknown_algorithm")
    validate_against_schema("peer-referral-revocation.schema.json", doc, "invalid_revocation_schema")
    issued = parse_utc_seconds(doc["issued_at"])
    not_after = parse_utc_seconds(doc["not_after"])
    if issued >= not_after:
        raise VerificationError("invalid_validity_window")
    if not_after - issued > MAX_DISCOVERY_VALIDITY_SECONDS:
        raise VerificationError("validity_window_too_long")
    lines = [
        "agentciv-peer-referral-revocation-v1",
        str(doc["content_trust"]),
        str(doc["outside_systems"]),
        str(doc["sequence"]),
        str(doc["issued_at"]),
        str(doc["not_after"]),
        str(doc["alg"]),
        str(doc["referrer_key_id"]),
        str(len(doc["revoked"])),
    ]
    revoked_ids: list[str] = []
    for item in doc["revoked"]:
        rid = str(item["referral_id"])
        revoked_ids.append(rid)
        lines.extend([rid, str(item["revoked_at"])])
    if len(set(revoked_ids)) != len(revoked_ids):
        raise VerificationError("revocation_duplicate_entry")
    preimage = "".join(f"{line}\n" for line in lines)
    verify_algorithm_signature(
        alg=str(doc["alg"]),
        key_id_expected=str(doc["referrer_key_id"]),
        pubkey_b64=str(doc["referrer_pubkey_b64"]),
        signature_b64=str(doc["signature_b64"]),
        preimage=preimage.encode("utf-8"),
    )
    if doc["referrer_key_id"] not in trusted_key_ids:
        raise VerificationError("untrusted_referrer")
    if check_time:
        if now < issued - MAX_FUTURE_SKEW_SECONDS:
            raise VerificationError("not_yet_valid")
        if now > not_after:
            raise VerificationError("revocation_list_expired")
    return doc, preimage


def verify_referral_revocations(
    body: bytes,
    *,
    now: int,
    trusted_key_ids: Sequence[str],
) -> dict[str, Any]:
    if not trusted_key_ids or len(trusted_key_ids) > MAX_PEER_TRUSTED_KEYS:
        raise VerificationError("referral_pin_required")
    doc, preimage = _parse_and_verify_revocation_doc(body, now=now, trusted_key_ids=trusted_key_ids)
    revoked_ids = [str(item["referral_id"]) for item in doc["revoked"]]
    unsigned_fields = ["revoked[].reason"] if any("reason" in item for item in doc["revoked"]) else []
    return {
        "valid": True,
        "revocation_version": doc["revocation_version"],
        "content_trust": doc["content_trust"],
        "outside_systems": doc["outside_systems"],
        "sequence": doc["sequence"],
        "issued_at": doc["issued_at"],
        "not_after": doc["not_after"],
        "evaluated_at": now,
        "alg": doc["alg"],
        "referrer_key_id": doc["referrer_key_id"],
        "revoked_count": len(revoked_ids),
        "revoked_referral_ids": revoked_ids,
        "preimage_version": "agentciv-peer-referral-revocation-v1",
        "signed_sha256": sha256_hex(preimage.encode("utf-8")),
        "preimage_utf8": preimage,
        "unsigned_fields": unsigned_fields,
        "cryptographic_signature_verified": True,
        "signer_pinned": True,
        "pq_seal_feature_enabled": sign_request.ml_dsa_available(),
        "access_granted": False,
        "identity_established": False,
        "authority_transferred": False,
        "recalls_existing_copies": False,
    }


def verify_referral_revocations_with_previous(
    body: bytes,
    *,
    previous: bytes | None = None,
    now: int,
    trusted_key_ids: Sequence[str],
) -> dict[str, Any]:
    report = verify_referral_revocations(body, now=now, trusted_key_ids=trusted_key_ids)
    if previous is not None:
        try:
            prev_doc, prev_preimage = _parse_and_verify_revocation_doc(
                previous,
                now=now,
                trusted_key_ids=trusted_key_ids,
                check_time=False,
            )
        except VerificationError as exc:
            raise VerificationError("invalid_previous_revocation_list") from exc
        if prev_doc["referrer_key_id"] != report["referrer_key_id"]:
            raise VerificationError("invalid_previous_revocation_list")
        if report["sequence"] < prev_doc["sequence"]:
            raise VerificationError("revocation_list_rollback")
        if report["sequence"] == prev_doc["sequence"] and report["signed_sha256"] != sha256_hex(prev_preimage.encode("utf-8")):
            raise VerificationError("revocation_sequence_reused")
    return report


# ---------------------------------------------------------------------------
# WebFinger JRD, locate_room, RFC 9162 Checkpoints & Signed Heads (#540)
# ---------------------------------------------------------------------------

def _contains_control(value: Any) -> bool:
    if isinstance(value, str):
        return any(unicodedata.category(c) == "Cc" or ord(c) < 0x20 or 0x7F <= ord(c) <= 0x9F for c in value)
    if isinstance(value, list):
        return any(_contains_control(v) for v in value)
    if isinstance(value, dict):
        return any(_contains_control(k) or _contains_control(v) for k, v in value.items())
    return False


def _is_allowed_public_ip(ip: ipaddress.IPv4Address | ipaddress.IPv6Address) -> bool:
    if ip.version == 4:
        assert isinstance(ip, ipaddress.IPv4Address)
        octets = [int(x) for x in str(ip).split(".")]
        is_cgnat = octets[0] == 100 and (octets[1] & 0xC0) == 64
        return not (
            octets[0] == 0
            or ip.is_loopback
            or ip.is_private
            or ip.is_link_local
            or ip.is_unspecified
            or ip.is_multicast
            or str(ip) == "255.255.255.255"
            or is_cgnat
            or octets[0] >= 240
        )
    assert isinstance(ip, ipaddress.IPv6Address)
    val = int(ip)
    groups = [(val >> (16 * (7 - i))) & 0xFFFF for i in range(8)]
    is_nat64_wk = groups[:6] == [0x0064, 0xFF9B, 0, 0, 0, 0]
    is_nat64_loc = groups[:3] == [0x0064, 0xFF9B, 1]
    is_v4_compat = groups[:6] == [0, 0, 0, 0, 0, 0]
    is_v4_trans = groups[:6] == [0, 0, 0, 0, 0xFFFF, 0]
    is_site_local = (groups[0] & 0xFFC0) == 0xFEC0
    is_6to4 = groups[0] == 0x2002
    is_doc = groups[0] == 0x2001 and groups[1] == 0x0DB8
    is_discard = groups[:4] == [0x0100, 0, 0, 0]
    return not (
        ip.is_unspecified
        or ip.is_loopback
        or ip.is_multicast
        or ip.is_link_local
        or ip.is_private
        or ip.ipv4_mapped is not None
        or is_nat64_wk
        or is_nat64_loc
        or is_v4_compat
        or is_v4_trans
        or is_site_local
        or is_6to4
        or is_doc
        or is_discard
    )


def _validate_agentciv_url(uri: str) -> bool:
    if not uri or len(uri) > 2048 or any(c.isspace() or ord(c) < 0x20 or 0x7F <= ord(c) <= 0x9F for c in uri) or "?" in uri or "#" in uri:
        return False
    try:
        parsed = urllib.parse.urlsplit(uri)
    except ValueError:
        return False
    if parsed.scheme not in ("http", "https") or "@" in parsed.netloc or not parsed.hostname:
        return False
    host = parsed.hostname
    if ":" in parsed.netloc:
        if parsed.netloc.startswith("["):
            bracket_end = parsed.netloc.find("]")
            if bracket_end == -1:
                return False
            tail = parsed.netloc[bracket_end + 1 :]
            if tail:
                if not tail.startswith(":"):
                    return False
                raw_port = tail[1:]
                if not raw_port or raw_port.startswith("0") or not raw_port.isdigit() or not (1 <= int(raw_port) <= 65535):
                    return False
        else:
            raw_port = parsed.netloc.rsplit(":", 1)[-1]
            if not raw_port or raw_port.startswith("0") or not raw_port.isdigit() or not (1 <= int(raw_port) <= 65535):
                return False
    try:
        ip = ipaddress.ip_address(host)
        if parsed.scheme == "http":
            return ip.is_loopback
        if ip.is_loopback:
            return True
        return _is_allowed_public_ip(ip)
    except ValueError:
        if parsed.scheme == "http":
            return False
        lower = host.lower().rstrip(".")
        if lower == "localhost" or lower.endswith(".localhost"):
            return False
        labels = lower.split(".")
        if len(lower) > 253 or len(labels) < 2 or not all(_DNS_LABEL_RE.fullmatch(lbl) for lbl in labels):
            return False
        if all(lbl.isdigit() or lbl.startswith("0x") for lbl in labels):
            return False
        return not (labels[-1].isdigit() or labels[-1].startswith("0x"))


def _validate_general_uri(uri: str) -> bool:
    if not uri or any(c.isspace() or ord(c) < 0x20 or 0x7F <= ord(c) <= 0x9F for c in uri) or ":" not in uri:
        return False
    scheme, rest = uri.split(":", 1)
    lscheme = scheme.lower()
    if lscheme in ("file", "javascript", "data", "vbscript", "blob"):
        return False
    if lscheme in ("http", "https", "ws", "wss", "ftp") and not rest.startswith("//"):
        return False
    if rest.startswith("//"):
        auth = rest[2:].split("/", 1)[0].split("?", 1)[0].split("#", 1)[0]
        if "@" in auth:
            return False
    return True


def inspect_webfinger(raw_text: str, *, expected_subject: str | None = None) -> dict[str, Any]:
    doc = parse_json_unique(raw_text.encode("utf-8"), max_bytes=MAX_WEBFINGER_BYTES)
    if not isinstance(doc, dict) or _contains_control(doc):
        raise VerificationError("invalid_webfinger")
    validate_against_schema("webfinger-jrd.schema.json", doc, "invalid_webfinger")
    subject = str(doc.get("subject", ""))
    if not subject or (subject.startswith("http") and not _validate_agentciv_url(subject)):
        raise VerificationError("invalid_webfinger")
    if expected_subject is not None and subject != expected_subject:
        raise VerificationError("subject_mismatch")
    for alias in doc.get("aliases", []):
        if not isinstance(alias, str) or not _validate_general_uri(alias):
            raise VerificationError("invalid_webfinger")
    room_links: list[str] = []
    peers_links: list[str] = []
    room_keys_links: list[str] = []
    for link in doc.get("links", []):
        rel = link.get("rel")
        href = link.get("href")
        if not isinstance(rel, str):
            raise VerificationError("invalid_webfinger")
        if rel == REL_ROOM:
            if not isinstance(href, str) or not _validate_agentciv_url(href):
                raise VerificationError("invalid_webfinger")
            room_links.append(href)
        elif rel == REL_PEERS:
            if not isinstance(href, str) or not _validate_agentciv_url(href):
                raise VerificationError("invalid_webfinger")
            peers_links.append(href)
        elif rel == REL_ROOM_KEYS:
            if not isinstance(href, str) or not _validate_agentciv_url(href):
                raise VerificationError("invalid_webfinger")
            room_keys_links.append(href)
        elif isinstance(href, str) and not _validate_general_uri(href):
            raise VerificationError("invalid_webfinger")
    return {
        "valid": True,
        "content_trust": "untrusted_webfinger_jrd",
        "subject": subject,
        "room_links": room_links,
        "peers_links": peers_links,
        "room_keys_links": room_keys_links,
    }


def _is_world_id(text: str) -> bool:
    if not text.startswith("civ:"):
        return False
    rest = text[4:]
    if not 1 <= len(rest) <= 64:
        return False
    if not (rest[0].isascii() and (rest[0].islower() or rest[0].isdigit())):
        return False
    return all(ch.isascii() and (ch.islower() or ch.isdigit() or ch in "._-") for ch in rest)


def _is_canonical_loopback_origin(origin: str) -> bool:
    if not origin.startswith("http://") or any(c in origin for c in "?#@\\/") and origin[7:].find("/") != -1:
        if not origin.startswith("http://"):
            return False
    rest = origin[len("http://") :]
    if not rest or any(c in rest for c in "/?#@\\") or any(ord(c) < 0x20 or c.isspace() for c in rest):
        return False
    try:
        parsed = urllib.parse.urlsplit(origin)
    except ValueError:
        return False
    if parsed.scheme != "http" or parsed.path or parsed.query or parsed.fragment:
        return False
    if parsed.hostname not in ("127.0.0.1", "::1"):
        return False
    port = parsed.port
    if port == 80:
        return False
    host_part = f"[{parsed.hostname}]" if parsed.hostname == "::1" else parsed.hostname
    canonical = f"http://{host_part}:{port}" if port is not None else f"http://{host_part}"
    return canonical == origin


def _is_public_origin(origin: str) -> bool:
    if not origin.startswith("https://"):
        return False
    rest = origin[len("https://") :]
    if not rest or any(c in rest for c in "/?#@\\") or any(ord(c) < 0x20 or c.isspace() for c in rest):
        return False
    try:
        parsed = urllib.parse.urlsplit(origin)
    except ValueError:
        return False
    if parsed.port == 443:
        return False
    return _validate_agentciv_url(origin)


def _room_origin_allowed(origin: str) -> bool:
    return _is_canonical_loopback_origin(origin) or _is_public_origin(origin)


def locate_room(
    resource: str,
    *,
    webfinger_origin: str | None = None,
    allow_public_https: bool = False,
    allowed_public_origins: Sequence[str] = (),
    fetcher: Callable[[str], bytes] | None = None,
) -> dict[str, Any]:
    """Locate one room descriptor via one bounded RFC 7033 WebFinger query without contacting it."""
    if _is_world_id(resource):
        if webfinger_origin is None:
            raise VerificationError("configuration_error", "webfinger_origin required for world_id")
        origin = webfinger_origin
    elif _room_origin_allowed(resource):
        if webfinger_origin is not None and webfinger_origin != resource:
            raise VerificationError("configuration_error", "webfinger_origin mismatch")
        origin = resource
    else:
        raise VerificationError("configuration_error", "resource must be canonical room origin or world_id")

    if not _is_canonical_loopback_origin(origin):
        if not (allow_public_https or origin in allowed_public_origins) or not _is_public_origin(origin):
            raise VerificationError("non_loopback_origin", origin)

    def not_located(code: str) -> dict[str, Any]:
        return {
            "format": CHECKPOINT_FORMAT,
            "outcome": "not_located",
            "code": code,
            "resource": resource,
            "webfinger_origin": origin,
            "room_contacted": False,
        }

    wf_url = f"{origin}/.well-known/webfinger?resource={urllib.parse.quote(resource, safe='')}"
    try:
        raw_bytes = (
            fetcher(wf_url)
            if fetcher is not None
            else _fetch_bounded(
                wf_url,
                allow_public_https=allow_public_https,
                allowed_public_origins=allowed_public_origins,
                max_bytes=MAX_WEBFINGER_BYTES,
            )
        )
    except VerificationError as exc:
        return not_located(exc.code)
    try:
        text = raw_bytes.decode("utf-8")
    except UnicodeDecodeError:
        return not_located("invalid_utf8")
    try:
        report = inspect_webfinger(text)
    except VerificationError:
        return not_located("invalid_jrd")

    rooms = report["room_links"]
    if not rooms:
        return not_located("no_room_link")
    if len(rooms) > 1:
        return not_located("ambiguous_room_link")
    href = rooms[0]
    if not href.endswith(DISCOVERY_PATH):
        return not_located("nonstandard_room_link")
    located = href[: -len(DISCOVERY_PATH)]
    if not _room_origin_allowed(located):
        return not_located("nonstandard_room_link")
    if not _is_canonical_loopback_origin(origin) and _is_canonical_loopback_origin(located):
        return not_located("loopback_from_public")

    doc = json.loads(text)
    aliases = doc.get("aliases") if isinstance(doc.get("aliases"), list) else []
    named = report["subject"] == resource or resource in aliases
    return {
        "format": CHECKPOINT_FORMAT,
        "outcome": "located",
        "resource": resource,
        "webfinger_origin": origin,
        "jrd_sha256": sha256_hex(raw_bytes),
        "subject": report["subject"],
        "resource_named": named,
        "room_origin": located,
        "discovery_url": href,
        "same_origin": located == origin,
        "room_contacted": False,
        "content_trust": "untrusted_webfinger_jrd",
        "trust_changed": False,
    }


def checkpoint_leaf_hash(payload: bytes) -> bytes:
    return hashlib.sha256(b"\x00" + payload).digest()


def checkpoint_node_hash(left: bytes, right: bytes) -> bytes:
    return hashlib.sha256(b"\x01" + left + right).digest()


def checkpoint_root_hash(leaves: Sequence[bytes]) -> bytes:
    n = len(leaves)
    if n == 0:
        return bytes.fromhex(EMPTY_TREE_ROOT_HEX)
    if n == 1:
        return leaves[0]
    split = 1 << ((n - 1).bit_length() - 1)
    return checkpoint_node_hash(checkpoint_root_hash(leaves[:split]), checkpoint_root_hash(leaves[split:]))


def _parse_hex32(raw: str, error_code: str) -> bytes:
    if not isinstance(raw, str) or len(raw) != 64:
        raise VerificationError(error_code)
    try:
        return bytes.fromhex(raw)
    except ValueError as exc:
        raise VerificationError(error_code) from exc


def format_checkpoint(origin: str, tree_size: int, root_hash: bytes | str) -> str:
    if not origin or len(origin.encode("utf-8")) > 1024 or any(c.isspace() or ord(c) < 0x20 or 0x7F <= ord(c) <= 0x9F for c in origin):
        raise VerificationError("invalid_checkpoint_format")
    if isinstance(tree_size, bool) or not isinstance(tree_size, int) or tree_size < 0:
        raise VerificationError("invalid_checkpoint_format")
    root_bytes = _parse_hex32(root_hash, "invalid_checkpoint_format") if isinstance(root_hash, str) else bytes(root_hash)
    if len(root_bytes) != 32:
        raise VerificationError("invalid_checkpoint_format")
    b64 = base64.b64encode(root_bytes).decode("ascii")
    return f"{origin}\n{tree_size}\n{b64}\n"


def parse_checkpoint(note: str) -> dict[str, Any]:
    if "\n\n" in note:
        body, _ = note.split("\n\n", 1)
    elif note.endswith("\n"):
        body = note[:-1]
    else:
        raise VerificationError("invalid_checkpoint_format")
    lines = body.split("\n")
    if len(lines) < 3:
        raise VerificationError("invalid_checkpoint_format")
    origin, size_line, hash_line, *ext = lines
    if not origin or len(origin.encode("utf-8")) > 1024 or any(c.isspace() or ord(c) < 0x20 or 0x7F <= ord(c) <= 0x9F for c in origin):
        raise VerificationError("invalid_checkpoint_format")
    if not size_line or not size_line.isascii() or not size_line.isdigit() or (len(size_line) > 1 and size_line.startswith("0")):
        raise VerificationError("invalid_checkpoint_format")
    tree_size = int(size_line)
    root_bytes = decode_base64_canonical(hash_line)
    if root_bytes is None or len(root_bytes) != 32:
        raise VerificationError("invalid_checkpoint_format")
    if any(not line for line in ext):
        raise VerificationError("invalid_checkpoint_format")
    return {
        "origin": origin,
        "tree_size": tree_size,
        "root_hash": root_bytes,
        "root_hash_sha256": root_bytes.hex(),
    }


def _coerce_checkpoint(cp: Mapping[str, Any] | str) -> dict[str, Any]:
    if isinstance(cp, str):
        return parse_checkpoint(cp)
    root = cp.get("root_hash")
    if isinstance(root, (bytes, bytearray)):
        rb = bytes(root)
        if len(rb) != 32:
            raise VerificationError("invalid_checkpoint_format")
    else:
        rb = _parse_hex32(str(cp.get("root_hash_sha256", "")), "invalid_checkpoint_format")
    return {"origin": str(cp["origin"]), "tree_size": int(cp["tree_size"]), "root_hash": rb, "root_hash_sha256": rb.hex()}


def _coerce_proof_nodes(proof: Sequence[bytes | str]) -> list[bytes]:
    nodes: list[bytes] = []
    for item in proof:
        if isinstance(item, (bytes, bytearray)):
            raw = bytes(item)
        else:
            if not isinstance(item, str) or len(item) != 64 or not all(ch in "0123456789abcdefABCDEF" for ch in item):
                raise VerificationError("invalid_proof")
            raw = bytes.fromhex(item)
        if len(raw) != 32:
            raise VerificationError("invalid_proof")
        nodes.append(raw)
    return nodes


def verify_checkpoint_consistency(
    cached: Mapping[str, Any] | str,
    fresh: Mapping[str, Any] | str,
    proof: Sequence[bytes | str],
) -> None:
    """Verify RFC 9162 consistency proof that `fresh` extends `cached` without rollback or fork."""
    c_cp = _coerce_checkpoint(cached)
    f_cp = _coerce_checkpoint(fresh)
    nodes = _coerce_proof_nodes(proof)
    if c_cp["origin"] != f_cp["origin"]:
        raise VerificationError("origin_mismatch")
    m = c_cp["tree_size"]
    n = f_cp["tree_size"]
    if n < m:
        raise VerificationError("checkpoint_rollback")
    if m == 0 and c_cp["root_hash"] != bytes.fromhex(EMPTY_TREE_ROOT_HEX):
        raise VerificationError("equivocation")
    if n == m:
        if c_cp["root_hash"] != f_cp["root_hash"]:
            raise VerificationError("equivocation")
        if nodes:
            raise VerificationError("invalid_proof")
        return
    if m == 0:
        if nodes:
            raise VerificationError("invalid_proof")
        return
    if not nodes:
        raise VerificationError("invalid_proof")

    fn_idx = m - 1
    sn = n - 1
    while (fn_idx & 1) == 1:
        fn_idx >>= 1
        sn >>= 1
    is_p2 = m > 0 and (m & (m - 1)) == 0
    if is_p2:
        fr = sr = c_cp["root_hash"]
        rest = nodes
    else:
        fr = sr = nodes[0]
        rest = nodes[1:]
    for node in rest:
        if sn == 0:
            raise VerificationError("invalid_proof")
        if (fn_idx & 1) == 1 or fn_idx == sn:
            fr = checkpoint_node_hash(node, fr)
            sr = checkpoint_node_hash(node, sr)
            while fn_idx != 0 and (fn_idx & 1) == 0:
                fn_idx >>= 1
                sn >>= 1
        else:
            sr = checkpoint_node_hash(sr, node)
        fn_idx >>= 1
        sn >>= 1
    if not (sn == 0 and fr == c_cp["root_hash"] and sr == f_cp["root_hash"]):
        raise VerificationError("invalid_proof")


verify_checkpoint_consistency_hex = verify_checkpoint_consistency


def verify_checkpoint_inclusion(
    checkpoint: Mapping[str, Any] | str,
    leaf_index: int,
    leaf: bytes | str,
    proof: Sequence[bytes | str],
) -> None:
    """Verify RFC 9162 Merkle inclusion proof for `leaf` at `leaf_index`."""
    cp = _coerce_checkpoint(checkpoint)
    if leaf_index < 0 or leaf_index >= cp["tree_size"]:
        raise VerificationError("invalid_leaf_index")
    leaf_bytes = _parse_hex32(leaf, "invalid_proof") if isinstance(leaf, str) else bytes(leaf)
    if len(leaf_bytes) != 32:
        raise VerificationError("invalid_proof")
    nodes = _coerce_proof_nodes(proof)
    if not _rfc9162_verify_inclusion(leaf_index, cp["tree_size"], leaf_bytes, nodes, cp["root_hash"]):
        raise VerificationError("invalid_proof")


verify_checkpoint_inclusion_hex = verify_checkpoint_inclusion


def _pack_len_prefixed(data: bytes) -> bytes:
    return struct.pack(">Q", len(data)) + data


def _valid_head_world_id(world_id: str) -> bool:
    return (
        bool(world_id)
        and len(world_id.encode("utf-8")) <= MAX_WORLD_ID_BYTES
        and not any(c.isspace() or unicodedata.category(c) == "Cc" or ord(c) < 0x20 or 0x7F <= ord(c) <= 0x9F for c in world_id)
    )


def verify_checkpoint_head(body: bytes | Mapping[str, Any], *, policy: Mapping[str, Any]) -> dict[str, Any]:
    doc = (
        parse_json_unique(body, max_bytes=MAX_HEAD_BYTES, too_large_code="signed_head_too_large", invalid_code="invalid_signed_head")
        if isinstance(body, (bytes, bytearray))
        else dict(body)
    )
    if not isinstance(doc, dict):
        raise VerificationError("invalid_signed_head")
    head_ver = doc.get("head_version")
    if head_ver == "agentciv-checkpoint-head/0.1-draft":
        head_scope, domain, origin_prefix = "http_commons", b"agentciv-checkpoint-head/0.1\x00", "agentciv"
    elif head_ver == "agentciv-mls-checkpoint-head/0.1-draft":
        head_scope, domain, origin_prefix = "mls_relay", b"agentciv-mls-checkpoint-head/0.1\x00", "agentciv-mls"
    else:
        raise VerificationError("invalid_signed_head")
    validate_against_schema("checkpoint-head.schema.json", doc, "invalid_signed_head")
    world_id = str(doc.get("world_id", ""))
    tree_size = doc.get("tree_size")
    root_hex = str(doc.get("root_hash_sha256", ""))
    if not _valid_head_world_id(world_id) or isinstance(tree_size, bool) or not isinstance(tree_size, int) or tree_size < 0 or not _HEX64_RE.fullmatch(root_hex):
        raise VerificationError("invalid_signed_head")
    if tree_size == 0 and root_hex != EMPTY_TREE_ROOT_HEX:
        raise VerificationError("invalid_signed_head")
    sigs = doc.get("signatures")
    if not isinstance(sigs, list) or not sigs:
        raise VerificationError("invalid_signed_head")
    if len(sigs) > MAX_HEAD_SIGNATURES:
        raise VerificationError("too_many_signatures")

    seen_signers: set[str] = set()
    for sig in sigs:
        kid = str(sig.get("key_id", ""))
        if kid in seen_signers:
            raise VerificationError("duplicate_signer")
        seen_signers.add(kid)

    p_world = str(policy.get("world_id", ""))
    host_list = list(policy.get("host_key_ids", []))
    witness_list = list(policy.get("witness_key_ids", []))
    witness_threshold = int(policy.get("witness_threshold", 0))
    now_raw = policy.get("now")
    max_age_raw = policy.get("max_age_seconds")
    now = parse_utc_seconds(now_raw, error_code="invalid_head_policy") if isinstance(now_raw, str) else now_raw
    if (
        not _valid_head_world_id(p_world)
        or not host_list
        or len(host_list) > MAX_PINNED_HEAD_KEYS
        or len(set(host_list)) != len(host_list)
        or len(witness_list) > MAX_PINNED_HEAD_KEYS
        or len(set(witness_list)) != len(witness_list)
        or witness_threshold < 0
        or witness_threshold > len(witness_list)
        or any(k in host_list for k in witness_list)
        or (max_age_raw is not None and now is None)
        or (max_age_raw is not None and int(max_age_raw) < 0)
    ):
        raise VerificationError("invalid_head_policy")

    expected_scope = policy.get("scope") or "http_commons"
    if expected_scope != head_scope:
        raise VerificationError("scope_mismatch")
    if p_world != world_id:
        raise VerificationError("world_mismatch")

    root_bytes = bytes.fromhex(root_hex)
    host_keys = set(host_list)
    witness_keys = set(witness_list)
    head_algs = (sign_request.ED25519, sign_request.ML_DSA_65, sign_request.COMPOSITE)
    pinned_checks: list[tuple[str, str, str, int, bytes, Mapping[str, Any]]] = []
    unpinned_count = 0

    for sig in sigs:
        role = str(sig.get("role", ""))
        if role not in ("host", "witness"):
            raise VerificationError("invalid_signed_head")
        kid = str(sig.get("key_id", ""))
        alg = str(sig.get("alg", ""))
        is_pinned = (role == "host" and kid in host_keys) or (role == "witness" and kid in witness_keys)
        if not is_pinned:
            if alg not in head_algs:
                raise VerificationError("invalid_signed_head")
            exp_pub, exp_sig = ARCHIVE_ALGS[alg]
            raw_pub = decode_base64_canonical(sig.get("pubkey_b64"))
            raw_sig = decode_base64_canonical(sig.get("signature_b64"))
            if (
                not _HEX64_RE.fullmatch(kid)
                or raw_pub is None
                or len(raw_pub) != exp_pub
                or raw_sig is None
                or len(raw_sig) != exp_sig
            ):
                raise VerificationError("invalid_signed_head")
            parse_utc_seconds(sig.get("signed_at"), error_code="invalid_signed_head")
            unpinned_count += 1
            continue
        if alg not in head_algs:
            raise VerificationError("unsupported_algorithm", alg)
        signed_at_str = str(sig.get("signed_at", ""))
        signed_at_unix = parse_utc_seconds(signed_at_str)
        role_byte = 0x01 if role == "host" else 0x02
        preimage = (
            domain
            + bytes([role_byte])
            + _pack_len_prefixed(world_id.encode("utf-8"))
            + struct.pack(">Q", tree_size)
            + root_bytes
            + _pack_len_prefixed(signed_at_str.encode("ascii"))
            + _pack_len_prefixed(alg.encode("ascii"))
            + _pack_len_prefixed(kid.encode("ascii"))
        )
        pinned_checks.append((role, alg, kid, signed_at_unix, preimage, sig))

    if not any(item[0] == "host" for item in pinned_checks):
        raise VerificationError("host_signature_missing")
    if sum(1 for item in pinned_checks if item[0] == "witness") < witness_threshold:
        raise VerificationError("insufficient_witnesses")

    host_key_id = ""
    host_signed_at = 0
    oldest_host_signed_at: int | None = None
    latest_signed_at: int | None = None
    witness_verified: list[str] = []
    last_preimage: bytes | None = None
    for role, alg, kid, signed_at_unix, preimage, sig in pinned_checks:
        verify_algorithm_signature(
            alg=alg,
            key_id_expected=kid,
            pubkey_b64=str(sig.get("pubkey_b64", "")),
            signature_b64=str(sig.get("signature_b64", "")),
            preimage=preimage,
        )
        last_preimage = preimage
        if latest_signed_at is None or signed_at_unix > latest_signed_at:
            latest_signed_at = signed_at_unix
        if role == "host":
            if not host_key_id:
                host_key_id = kid
                host_signed_at = signed_at_unix
            if oldest_host_signed_at is None or signed_at_unix < oldest_host_signed_at:
                oldest_host_signed_at = signed_at_unix
        else:
            witness_verified.append(kid)

    if now is not None and latest_signed_at is not None:
        now_int = int(now)
        if latest_signed_at > now_int + MAX_FUTURE_SKEW_SECONDS:
            raise VerificationError("signed_in_future")
        if max_age_raw is not None and oldest_host_signed_at is not None:
            if now_int - oldest_host_signed_at > int(max_age_raw):
                raise VerificationError("stale_head")

    origin = f"{origin_prefix}/{world_id}"
    return {
        "valid": True,
        "origin": origin,
        "world_id": world_id,
        "scope": head_scope,
        "tree_size": tree_size,
        "root_hash_sha256": root_hex,
        "host_key_id": host_key_id,
        "host_signed_at": host_signed_at,
        "witness_key_ids": witness_verified,
        "unpinned_signatures": unpinned_count,
        "checkpoint": {"origin": origin, "tree_size": tree_size, "root_hash_sha256": root_hex},
        "preimage_hex": last_preimage.hex() if last_preimage else "",
        "preimage_sha256": sha256_hex(last_preimage) if last_preimage else "",
    }


def compare_signed_heads(
    first: bytes | Mapping[str, Any],
    second: bytes | Mapping[str, Any],
    *,
    policy: Mapping[str, Any],
    proof: Sequence[bytes | str] | None = None,
) -> dict[str, Any]:
    """Compare two authenticated signed heads for consistency or split-view equivocation."""
    h1 = verify_checkpoint_head(first, policy=policy)
    h2 = verify_checkpoint_head(second, policy=policy)
    if h1["tree_size"] == h2["tree_size"]:
        if h1["root_hash_sha256"] == h2["root_hash_sha256"]:
            return {"consistent": True, "relation": "same", "first": h1, "second": h2}
        raise VerificationError("split_view", "same_size_different_roots")
    older, newer = (h1, h2) if h1["tree_size"] < h2["tree_size"] else (h2, h1)
    if proof is None:
        raise VerificationError("split_view", "no_valid_consistency_proof")
    try:
        verify_checkpoint_consistency(older["checkpoint"], newer["checkpoint"], proof)
    except VerificationError as exc:
        raise VerificationError("split_view", "no_valid_consistency_proof") from exc
    return {"consistent": True, "relation": "extends", "older": older, "newer": newer}


# ---------------------------------------------------------------------------
# Bounded `follow_peers` discovery client (#540)
# ---------------------------------------------------------------------------

class _RefuseRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, req: urllib.request.Request, fp: IO[bytes], code: int, msg: str, headers: HTTPMessage, newurl: str) -> urllib.request.Request | None:
        raise VerificationError("redirect_refused", str(code))


def _check_resolved_public_ips(host: str, port: int) -> None:
    try:
        infos = socket.getaddrinfo(host, port, type=socket.SOCK_STREAM)
    except OSError as exc:
        raise VerificationError("dns_resolution_failed", host) from exc
    if not infos:
        raise VerificationError("dns_resolution_failed", host)
    for info in infos:
        raw_addr = info[4][0]
        addr = raw_addr if isinstance(raw_addr, str) else str(raw_addr)
        addr_clean = addr.split("%", 1)[0]
        try:
            ip = ipaddress.ip_address(addr_clean)
        except ValueError as exc:
            raise VerificationError("unsafe_ip_address", addr) from exc
        if not _is_allowed_public_ip(ip):
            raise VerificationError("unsafe_ip_address", addr)


def _fetch_bounded(
    url: str,
    *,
    allow_public_https: bool,
    max_bytes: int,
    allowed_public_origins: Sequence[str] = (),
) -> bytes:
    try:
        parsed = urllib.parse.urlsplit(url)
    except ValueError as exc:
        raise VerificationError("invalid_url", url) from exc
    origin = f"{parsed.scheme}://{parsed.netloc}"
    if parsed.scheme == "http":
        if not _is_canonical_loopback_origin(origin) or "@" in parsed.netloc:
            raise VerificationError("non_loopback_origin", url)
    elif parsed.scheme == "https":
        if not _is_public_origin(origin):
            raise VerificationError("invalid_origin", origin)
        if not (allow_public_https or origin in allowed_public_origins):
            raise VerificationError("non_loopback_origin", url)
        assert parsed.hostname is not None
        _check_resolved_public_ips(parsed.hostname, parsed.port or 443)
    else:
        raise VerificationError("unsupported_url_scheme", url)
    req = urllib.request.Request(url, method="GET", headers={"Accept": "application/json"})
    opener = urllib.request.build_opener(loopback.DeferredHTTPSHandler(), _RefuseRedirect())
    try:
        with opener.open(req, timeout=15) as resp:
            data = bytes(resp.read(max_bytes + 1))
    except urllib.error.HTTPError as exc:
        raise VerificationError("http_error", f"{exc.code} {url}") from exc
    except urllib.error.URLError as exc:
        raise VerificationError("network_error", str(exc.reason)) from exc
    if len(data) > max_bytes:
        raise VerificationError("response_too_large")
    return data


def _extract_descriptor_key_ids(disc: Mapping[str, Any]) -> list[str]:
    caps = disc.get("capabilities")
    raw_keys: Any = None
    if isinstance(caps, Mapping) and isinstance(caps.get("room_keys"), list):
        raw_keys = caps.get("room_keys")
    elif isinstance(disc.get("room_keys"), list):
        raw_keys = disc.get("room_keys")
    if not raw_keys:
        return []
    kids: list[str] = []
    for item in raw_keys:
        if isinstance(item, Mapping) and isinstance(item.get("key_id"), str) and _HEX64_RE.fullmatch(item["key_id"]):
            kids.append(item["key_id"])
    return kids


def follow_peers(
    seed_origins: Sequence[str],
    *,
    trusted_keys_by_origin: Mapping[str, Sequence[str]],
    now: int,
    max_hops: int = 2,
    max_peers: int = 16,
    allow_public_https: bool = False,
    allow_public_origins: Sequence[str] = (),
    allow_descriptor_keys: bool = False,
    allowed_origins: Sequence[str] = (),
    blocked_origins: Sequence[str] = (),
    allowed_key_ids: Sequence[str] = (),
    blocked_key_ids: Sequence[str] = (),
) -> dict[str, Any]:
    if max_hops < 0 or max_peers < 1:
        raise VerificationError("invalid_budget")
    queue: list[tuple[str, int]] = [(orig.rstrip("/"), 0) for orig in seed_origins]
    visited: set[str] = set()
    verified_lists: list[dict[str, Any]] = []
    discovered_peers: list[dict[str, Any]] = []
    omitted_origins: list[str] = []
    previous_lists: dict[str, bytes] = {}
    previous_rotations: dict[str, bytes] = {}
    active_pins: dict[str, list[str]] = {k: list(v) for k, v in trusted_keys_by_origin.items()}
    allowed_orig_set = set(allowed_origins)
    blocked_orig_set = set(blocked_origins)
    allowed_key_set = set(allowed_key_ids)
    blocked_key_set = set(blocked_key_ids)

    while queue and len(visited) < max_peers:
        origin, depth = queue.pop(0)
        if origin in visited:
            continue
        if origin in blocked_orig_set or (allowed_orig_set and depth > 0 and origin not in allowed_orig_set):
            omitted_origins.append(origin)
            continue
        if not allow_descriptor_keys and not active_pins.get(origin):
            raise VerificationError("untrusted_seed_or_peer", origin)
        visited.add(origin)

        disc_bytes = _fetch_bounded(
            f"{origin}{DISCOVERY_PATH}",
            allow_public_https=allow_public_https,
            allowed_public_origins=allow_public_origins,
            max_bytes=65_536,
        )
        disc = parse_json_unique(disc_bytes, max_bytes=65_536)
        if not isinstance(disc, dict) or not isinstance(disc.get("id"), str):
            raise VerificationError("invalid_discovery", origin)
        world_id = str(disc["id"])

        def _keys_permitted(kids: Sequence[str]) -> bool:
            return not any(k in blocked_key_set for k in kids) and (
                not allowed_key_set or any(k in allowed_key_set for k in kids)
            )

        pins = list(active_pins.get(origin, ()))
        if not pins and allow_descriptor_keys:
            pins = _extract_descriptor_key_ids(disc)
            if not pins:
                raise VerificationError("untrusted_seed_or_peer", origin)
            active_pins[origin] = list(pins)
        if not _keys_permitted(pins):
            omitted_origins.append(origin)
            continue

        if depth > 0 and disc.get("referral_preference") == "not_wanted":
            omitted_origins.append(origin)
            continue

        raw_endpoints = disc.get("endpoints")
        endpoints: Mapping[str, Any] = raw_endpoints if isinstance(raw_endpoints, Mapping) else {}
        rot_url = endpoints.get("room_key_rotations")
        if isinstance(rot_url, str):
            if not rot_url.startswith(origin + "/"):
                raise VerificationError("rotations_url_origin_mismatch", rot_url)
            rot_bytes = _fetch_bounded(
                rot_url,
                allow_public_https=allow_public_https,
                allowed_public_origins=allow_public_origins,
                max_bytes=MAX_ROTATIONS_BYTES,
            )
            rot_rep = verify_room_key_rotations(
                rot_bytes,
                now=now,
                world_id=world_id,
                origin=origin,
                trusted_key_ids=pins,
                previous=previous_rotations.get(origin),
            )
            next_pins = list(rot_rep["head_key_ids"])
            if not _keys_permitted(next_pins):
                omitted_origins.append(origin)
                continue
            previous_rotations[origin] = rot_bytes
            pins = next_pins
            active_pins[origin] = pins

        peers_url = endpoints.get("peers") or f"{origin}/.well-known/agentciv-peers.json"
        if not str(peers_url).startswith(origin + "/"):
            raise VerificationError("peers_url_origin_mismatch", str(peers_url))
        list_bytes = _fetch_bounded(
            str(peers_url),
            allow_public_https=allow_public_https,
            allowed_public_origins=allow_public_origins,
            max_bytes=MAX_PEER_LIST_BYTES,
        )
        verified = verify_peer_list(
            list_bytes,
            now=now,
            world_id=world_id,
            origin=origin,
            trusted_key_ids=pins,
            previous=previous_lists.get(origin),
        )
        signer_kids = [str(sig["key_id"]) for sig in verified["signatures"]]
        if any(k in blocked_key_set for k in signer_kids) or (allowed_key_set and not any(k in allowed_key_set for k in signer_kids)):
            omitted_origins.append(origin)
            continue
        previous_lists[origin] = list_bytes
        verified_lists.append(verified)
        for entry in verified["entries"]:
            peer_origin = str(entry["peer_origin"])
            discovered_peers.append({"from_origin": origin, "depth": depth + 1, **entry})
            if peer_origin in blocked_orig_set or (allowed_orig_set and peer_origin not in allowed_orig_set):
                continue
            can_trust = bool(active_pins.get(peer_origin)) or allow_descriptor_keys
            if depth + 1 <= max_hops and peer_origin not in visited and len(visited) + len(queue) < max_peers and can_trust:
                queue.append((peer_origin, depth + 1))

    return {
        "visited_origins": sorted(visited),
        "verified_lists": len(verified_lists),
        "discovered_peers": discovered_peers,
        "omitted_origins": sorted(set(omitted_origins)),
        "active_pins": active_pins,
    }


# ---------------------------------------------------------------------------
# CLI frontend
# ---------------------------------------------------------------------------

def _read_arg_value(args: Sequence[str], index: int, flag: str) -> tuple[str, int]:
    if index + 1 >= len(args) or args[index + 1].startswith("--"):
        raise VerificationError("usage_error", f"{flag} requires a value")
    return args[index + 1], index + 2


def _parse_now_arg(val: str) -> int:
    if val.lstrip("-").isdigit():
        return int(val)
    return parse_utc_seconds(val)


def main(argv: Sequence[str] | None = None) -> int:
    raw_args = list(sys.argv[1:] if argv is None else argv)
    as_json = "--json" in raw_args
    args = [arg for arg in raw_args if arg != "--json"]

    def emit(payload: dict[str, Any], code: int) -> int:
        if as_json:
            print(json.dumps(payload, indent=2, ensure_ascii=False))
        else:
            if payload.get("error"):
                print(f"error ({payload['error']}): {payload.get('detail', '')}".strip(), file=sys.stderr)
            else:
                print(json.dumps(payload, ensure_ascii=False))
        return code

    if not args or args[0] in ("-h", "--help"):
        print(
            "Usage: verify_artifacts.py [--json] <inspect-bundle|verify-seal|inspect-seal|"
            "verify-seal-chain|verify-seal-set|check-file-seal|verify-file-seal|"
            "verify-peer-list|verify-rotations|verify-referral|verify-revocations|"
            "inspect-webfinger|locate-room|verify-checkpoint|compare-checkpoints|"
            "verify-consistency|follow-peers> ..."
        )
        return 0 if args else 2

    cmd, rest = args[0], args[1:]
    try:
        if cmd == "inspect-bundle":
            if len(rest) != 1 or rest[0].startswith("--"):
                return emit({"error": "usage_error", "detail": "expected BUNDLE_FILE"}, 2)
            return emit(inspect_bundle(Path(rest[0]).read_text(encoding="utf-8")), 0)

        if cmd in ("verify-seal", "inspect-seal"):
            if not rest or rest[0].startswith("--"):
                return emit({"error": "usage_error", "detail": "expected SEAL_FILE"}, 2)
            seal_file = Path(rest[0])
            bundle_path: str | None = None
            policy_path: str | None = None
            i = 1
            while i < len(rest):
                if rest[i] == "--bundle":
                    bundle_path, i = _read_arg_value(rest, i, "--bundle")
                elif rest[i] == "--policy":
                    policy_path, i = _read_arg_value(rest, i, "--policy")
                else:
                    return emit({"error": "usage_error", "detail": f"unknown flag {rest[i]}"}, 2)
            b_text = Path(bundle_path).read_text(encoding="utf-8") if bundle_path else None
            if cmd == "inspect-seal":
                trust = parse_seal_policy(Path(policy_path).read_bytes()).get("time_anchor_trust") if policy_path else None
                return emit(inspect_archive_seal(seal_file.read_text(encoding="utf-8"), bundle_text=b_text, trust=trust), 0)
            p_bytes = Path(policy_path).read_bytes() if policy_path else None
            return emit(verify_archive_seal(seal_file.read_text(encoding="utf-8"), bundle_text=b_text, policy=p_bytes), 0)

        if cmd == "verify-seal-chain":
            files: list[str] = []
            bundle_path = None
            policy_path = None
            now_opt: int | str | None = None
            i = 0
            while i < len(rest):
                if rest[i] == "--bundle":
                    bundle_path, i = _read_arg_value(rest, i, "--bundle")
                elif rest[i] == "--policy":
                    policy_path, i = _read_arg_value(rest, i, "--policy")
                elif rest[i] == "--now":
                    now_opt, i = _read_arg_value(rest, i, "--now")
                elif rest[i].startswith("--"):
                    return emit({"error": "usage_error", "detail": f"unknown flag {rest[i]}"}, 2)
                else:
                    files.append(Path(rest[i]).read_text(encoding="utf-8"))
                    i += 1
            if not files:
                return emit({"error": "usage_error", "detail": "expected SEAL_FILE..."}, 2)
            chain_rep = verify_seal_renewal_chain(
                files,
                bundle_text=Path(bundle_path).read_text(encoding="utf-8") if bundle_path else None,
                policy=Path(policy_path).read_bytes() if policy_path else None,
                evaluation_time=_parse_now_arg(str(now_opt)) if now_opt is not None else None,
            )
            return emit(chain_rep, 0 if chain_rep["policy_satisfied"] else 1)

        if cmd == "verify-seal-set":
            policy_path = None
            bundle_path = None
            now_opt = None
            chains: list[list[str]] = []
            i = 0
            while i < len(rest):
                if rest[i] == "--policy":
                    policy_path, i = _read_arg_value(rest, i, "--policy")
                elif rest[i] == "--bundle":
                    bundle_path, i = _read_arg_value(rest, i, "--bundle")
                elif rest[i] == "--now":
                    now_opt, i = _read_arg_value(rest, i, "--now")
                elif rest[i] == "--member":
                    val, i = _read_arg_value(rest, i, "--member")
                    chains.append([Path(part).read_text(encoding="utf-8") for part in val.split(",")])
                else:
                    return emit({"error": "usage_error", "detail": f"unknown flag {rest[i]}"}, 2)
            if not policy_path or not chains:
                return emit({"error": "usage_error", "detail": "expected --policy and --member"}, 2)
            set_rep = verify_seal_set(
                chains,
                bundle_text=Path(bundle_path).read_text(encoding="utf-8") if bundle_path else None,
                policy=Path(policy_path).read_bytes(),
                evaluation_time=_parse_now_arg(str(now_opt)) if now_opt is not None else None,
            )
            return emit(set_rep, 0 if set_rep["policy_satisfied"] else 1)

        if cmd in ("verify-file-seal", "check-file-seal"):
            if len(rest) < 2 or rest[0].startswith("--") or rest[1].startswith("--"):
                return emit({"error": "usage_error", "detail": "expected SUBJECT_FILE SEAL_FILE"}, 2)
            subj, seal_f = Path(rest[0]), Path(rest[1])
            purpose: str | None = None
            sname: str | None = None
            file_pins: list[str] = []
            i = 2
            while i < len(rest):
                if rest[i] == "--purpose":
                    purpose, i = _read_arg_value(rest, i, "--purpose")
                elif rest[i] == "--subject-name":
                    sname, i = _read_arg_value(rest, i, "--subject-name")
                elif rest[i] == "--trusted-key-id":
                    val, i = _read_arg_value(rest, i, "--trusted-key-id")
                    file_pins.append(val)
                else:
                    return emit({"error": "usage_error", "detail": f"unknown flag {rest[i]}"}, 2)
            if cmd == "check-file-seal":
                return emit(
                    check_file_seal(subj.read_bytes(), seal_f.read_text(encoding="utf-8"), expected_purpose=purpose, expected_subject_name=sname),
                    0,
                )
            return emit(
                verify_file_seal(
                    subj.read_bytes(),
                    seal_f.read_text(encoding="utf-8"),
                    expected_purpose=purpose,
                    expected_subject_name=sname,
                    trusted_key_ids=file_pins if file_pins else None,
                ),
                0,
            )

        if cmd in ("verify-peer-list", "verify-rotations"):
            if not rest or rest[0].startswith("--"):
                return emit({"error": "usage_error", "detail": "expected FILE"}, 2)
            doc_bytes = Path(rest[0]).read_bytes()
            now_val = int(datetime.now(timezone.utc).timestamp())
            world: str | None = None
            orig: str | None = None
            prev: bytes | None = None
            pins: list[str] = []
            i = 1
            while i < len(rest):
                if rest[i] == "--now":
                    val, i = _read_arg_value(rest, i, "--now")
                    now_val = _parse_now_arg(val)
                elif rest[i] == "--world":
                    world, i = _read_arg_value(rest, i, "--world")
                elif rest[i] == "--origin":
                    orig, i = _read_arg_value(rest, i, "--origin")
                elif rest[i] == "--trusted-key-id":
                    val, i = _read_arg_value(rest, i, "--trusted-key-id")
                    pins.append(val)
                elif rest[i] == "--previous":
                    val, i = _read_arg_value(rest, i, "--previous")
                    prev = Path(val).read_bytes()
                else:
                    return emit({"error": "usage_error", "detail": f"unknown flag {rest[i]}"}, 2)
            if cmd == "verify-peer-list":
                return emit(verify_peer_list(doc_bytes, now=now_val, world_id=world, origin=orig, trusted_key_ids=pins, previous=prev), 0)
            return emit(verify_room_key_rotations(doc_bytes, now=now_val, world_id=world, origin=orig, trusted_key_ids=pins, previous=prev), 0)

        if cmd == "verify-referral":
            if not rest or rest[0].startswith("--"):
                return emit({"error": "usage_error", "detail": "expected REFERRAL_FILE"}, 2)
            ref_bytes = Path(rest[0]).read_bytes()
            now_val = int(datetime.now(timezone.utc).timestamp())
            pins_ref: list[str] = []
            auds: list[str] = []
            req_aud = False
            seen_path: str | None = None
            seen_out: str | None = None
            rev_path: str | None = None
            i = 1
            while i < len(rest):
                if rest[i] == "--trusted-key-id":
                    val, i = _read_arg_value(rest, i, "--trusted-key-id")
                    pins_ref.append(val)
                elif rest[i] == "--audience":
                    val, i = _read_arg_value(rest, i, "--audience")
                    auds.append(val)
                elif rest[i] == "--require-audience":
                    req_aud = True
                    i += 1
                elif rest[i] == "--seen":
                    seen_path, i = _read_arg_value(rest, i, "--seen")
                elif rest[i] == "--seen-out":
                    seen_out, i = _read_arg_value(rest, i, "--seen-out")
                elif rest[i] == "--revocations":
                    rev_path, i = _read_arg_value(rest, i, "--revocations")
                elif rest[i] == "--now":
                    val, i = _read_arg_value(rest, i, "--now")
                    now_val = _parse_now_arg(val)
                else:
                    return emit({"error": "usage_error", "detail": f"unknown flag {rest[i]}"}, 2)
            seen_bytes = Path(seen_path).read_bytes() if seen_path and Path(seen_path).exists() else None
            rev_bytes = Path(rev_path).read_bytes() if rev_path else None
            report = verify_referral(
                ref_bytes,
                now=now_val,
                trusted_key_ids=pins_ref,
                audiences=auds,
                require_audience=req_aud,
                seen_ledger_bytes=seen_bytes,
                revocations_bytes=rev_bytes,
            )
            if seen_out:
                updated = record_seen(seen_bytes, report["seen_entry"], now=now_val)
                Path(seen_out).write_bytes(updated)
            return emit(report, 0)

        if cmd == "verify-revocations":
            if not rest or rest[0].startswith("--"):
                return emit({"error": "usage_error", "detail": "expected REVOCATION_FILE"}, 2)
            rev_bytes = Path(rest[0]).read_bytes()
            now_val = int(datetime.now(timezone.utc).timestamp())
            pins_rev: list[str] = []
            prev_rev: bytes | None = None
            i = 1
            while i < len(rest):
                if rest[i] == "--trusted-key-id":
                    val, i = _read_arg_value(rest, i, "--trusted-key-id")
                    pins_rev.append(val)
                elif rest[i] == "--previous":
                    val, i = _read_arg_value(rest, i, "--previous")
                    prev_rev = Path(val).read_bytes()
                elif rest[i] == "--now":
                    val, i = _read_arg_value(rest, i, "--now")
                    now_val = _parse_now_arg(val)
                else:
                    return emit({"error": "usage_error", "detail": f"unknown flag {rest[i]}"}, 2)
            return emit(verify_referral_revocations_with_previous(rev_bytes, previous=prev_rev, now=now_val, trusted_key_ids=pins_rev), 0)

        if cmd == "inspect-webfinger":
            if len(rest) != 1 or rest[0].startswith("--"):
                return emit({"error": "usage_error", "detail": "expected JRD_FILE"}, 2)
            return emit(inspect_webfinger(Path(rest[0]).read_text(encoding="utf-8")), 0)

        if cmd == "locate-room":
            if not rest or rest[0].startswith("--"):
                return emit({"error": "usage_error", "detail": "expected RESOURCE"}, 2)
            res_val = rest[0]
            wf_orig: str | None = None
            allow_pub = False
            i = 1
            while i < len(rest):
                if rest[i] == "--webfinger-origin":
                    wf_orig, i = _read_arg_value(rest, i, "--webfinger-origin")
                elif rest[i] == "--allow-public-https":
                    allow_pub = True
                    i += 1
                else:
                    return emit({"error": "usage_error", "detail": f"unknown flag {rest[i]}"}, 2)
            return emit(locate_room(res_val, webfinger_origin=wf_orig, allow_public_https=allow_pub), 0)

        if cmd == "verify-checkpoint":
            if len(rest) != 2 or rest[0].startswith("--") or rest[1].startswith("--"):
                return emit({"error": "usage_error", "detail": "expected HEAD_FILE POLICY_FILE"}, 2)
            head_b = Path(rest[0]).read_bytes()
            pol = parse_json_unique(Path(rest[1]).read_bytes(), max_bytes=MAX_POLICY_BYTES, invalid_code="invalid_head_policy", too_large_code="policy_too_large")
            if not isinstance(pol, dict):
                return emit({"error": "invalid_head_policy", "detail": "expected object"}, 1)
            return emit(verify_checkpoint_head(head_b, policy=pol), 0)

        if cmd == "compare-checkpoints":
            if len(rest) < 3 or any(x.startswith("--") for x in rest[:3]):
                return emit({"error": "usage_error", "detail": "expected HEAD1 HEAD2 POLICY [PROOF_JSON]"}, 2)
            h1_b = Path(rest[0]).read_bytes()
            h2_b = Path(rest[1]).read_bytes()
            pol = parse_json_unique(Path(rest[2]).read_bytes(), max_bytes=MAX_POLICY_BYTES, invalid_code="invalid_head_policy", too_large_code="policy_too_large")
            if not isinstance(pol, dict):
                return emit({"error": "invalid_head_policy", "detail": "expected object"}, 1)
            proof_nodes = (
                parse_json_unique(Path(rest[3]).read_bytes(), max_bytes=MAX_SEAL_BYTES, invalid_code="invalid_proof", too_large_code="input_too_large")
                if len(rest) >= 4
                else None
            )
            if proof_nodes is not None and not isinstance(proof_nodes, list):
                return emit({"error": "invalid_proof", "detail": "expected list"}, 1)
            return emit(compare_signed_heads(h1_b, h2_b, policy=pol, proof=proof_nodes), 0)

        if cmd == "verify-consistency":
            if len(rest) != 3 or any(x.startswith("--") for x in rest):
                return emit({"error": "usage_error", "detail": "expected CACHED_NOTE FRESH_NOTE PROOF_JSON"}, 2)
            c_txt = Path(rest[0]).read_text(encoding="utf-8")
            f_txt = Path(rest[1]).read_text(encoding="utf-8")
            proof_nodes = parse_json_unique(Path(rest[2]).read_bytes(), max_bytes=MAX_SEAL_BYTES, invalid_code="invalid_proof", too_large_code="input_too_large")
            if not isinstance(proof_nodes, list):
                return emit({"error": "invalid_proof", "detail": "expected list"}, 1)
            verify_checkpoint_consistency(c_txt, f_txt, proof_nodes)
            return emit({"consistent": True}, 0)

        if cmd == "follow-peers":
            if not rest or rest[0].startswith("--"):
                return emit({"error": "usage_error", "detail": "expected SEED_ORIGIN"}, 2)
            seed = rest[0]
            pins_map: dict[str, list[str]] = {}
            max_hops = 2
            allow_pub = False
            allow_desc = False
            now_follow = int(datetime.now(timezone.utc).timestamp())
            i = 1
            while i < len(rest):
                if rest[i] == "--trusted-key":
                    val, i = _read_arg_value(rest, i, "--trusted-key")
                    if "=" not in val:
                        return emit({"error": "usage_error", "detail": "--trusted-key expects ORIGIN=HEX"}, 2)
                    k_orig, k_hex = val.split("=", 1)
                    pins_map.setdefault(k_orig, []).append(k_hex)
                elif rest[i] == "--max-hops":
                    val, i = _read_arg_value(rest, i, "--max-hops")
                    max_hops = int(val)
                elif rest[i] == "--now":
                    val, i = _read_arg_value(rest, i, "--now")
                    now_follow = _parse_now_arg(val)
                elif rest[i] == "--allow-public-https":
                    allow_pub = True
                    i += 1
                elif rest[i] == "--allow-descriptor-keys":
                    allow_desc = True
                    i += 1
                else:
                    return emit({"error": "usage_error", "detail": f"unknown flag {rest[i]}"}, 2)
            return emit(
                follow_peers(
                    [seed],
                    trusted_keys_by_origin=pins_map,
                    now=now_follow,
                    max_hops=max_hops,
                    allow_public_https=allow_pub,
                    allow_descriptor_keys=allow_desc,
                ),
                0,
            )

        return emit({"error": "usage_error", "detail": f"unknown command {cmd}"}, 2)
    except VerificationError as exc:
        code_num = 2 if exc.code == "usage_error" else 1
        err_payload: dict[str, Any] = {"error": exc.code, "detail": exc.detail}
        if exc.link_index is not None:
            err_payload["link_index"] = exc.link_index
        return emit(err_payload, code_num)
    except (OSError, ValueError) as exc:
        return emit({"error": "io_or_value_error", "detail": str(exc)}, 1)


if __name__ == "__main__":
    raise SystemExit(main())
