"""Offline Python verifiers for AgentCiv bundles, seals, and discovery artifacts (#540, #541).

Read-only verification path covering archive bundles, archive seals, renewal chains,
seal sets, file seals, signed peer lists, room key rotations, peer referrals and
revocations, WebFinger JRD documents, RFC 9162 checkpoint heads, and bounded
`follow-peers` discovery. Nothing here signs or issues credentials or keys.

Wire semantics are defined by `schemas/` and `conformance/vectors/`, never by
this module. Requires Python 3.11+ standard library; `cryptography` enables
in-process Ed25519, ML-DSA-65, ML-DSA-44 cosignature, and RFC 10073 composite
verification, while SLH-DSA-SHA2-128s always fails closed with
`unsupported_algorithm` so an unsupported signature is never silently accepted.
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
import struct
import sys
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
MAX_RECORD_BYTES = 64 * 1024
MAX_ENTRIES = 10_000
MAX_SEAL_BYTES = 128 * 1024
MAX_POLICY_BYTES = 64 * 1024
MAX_PEER_LIST_BYTES = 128 * 1024
MAX_ROTATIONS_BYTES = 256 * 1024
MAX_REFERRAL_BYTES = 32 * 1024
MAX_REVOCATION_BYTES = 128 * 1024
MAX_SEEN_LEDGER_BYTES = 256 * 1024
MAX_WEBFINGER_BYTES = 64 * 1024
MAX_HEAD_BYTES = 64 * 1024
MAX_FUTURE_SKEW_SECONDS = 300
MAX_DISCOVERY_VALIDITY_SECONDS = 30 * 86400

EMPTY_TREE_ROOT_HEX = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
REL_ROOM = "https://agentciv.io/rel/room"
REL_PEERS = "https://agentciv.io/rel/peers"
REL_ROOM_KEYS = "https://agentciv.io/rel/room-keys"

_ED25519_P = 2**255 - 19
_ED25519_L = 2**252 + 27742317777372353535851937790883648493
_ED25519_D = (-121665 * pow(121666, _ED25519_P - 2, _ED25519_P)) % _ED25519_P
_ED25519_SQRT_M1 = pow(2, (_ED25519_P - 1) // 4, _ED25519_P)

_TIMESTAMP_RE = re.compile(r"^[0-9]{4}-[0-9]{2}-[0-9]{2}T[0-9]{2}:[0-9]{2}:[0-9]{2}Z$")
_HEX64_RE = re.compile(r"^[0-9a-f]{64}$")
_DNS_LABEL_RE = re.compile(r"^[A-Za-z0-9](?:[A-Za-z0-9-]{0,61}[A-Za-z0-9])?$")

_SCHEMA_VALIDATORS: dict[str, Any] = {}
_SCHEMA_REGISTRY: Any = None


class VerificationError(ValueError):
    """Raised when offline verification fails with a fixed domain code."""

    def __init__(self, code: str, detail: str = "") -> None:
        super().__init__(f"{code}: {detail}" if detail else code)
        self.code = code
        self.detail = detail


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
    converted = re.sub(r"\\u([0-9a-fA-F]{4})", lambda m: chr(int(m.group(1), 16)), pattern)
    return re.compile(converted)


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
        parsed = urllib.parse.urlsplit(value)
        return bool(parsed.scheme)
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
    validator = jsonschema.Draft202012Validator(
        schema_doc,
        registry=_SCHEMA_REGISTRY,
        format_checker=jsonschema.FormatChecker(),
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
        raise VerificationError("ml_dsa_unavailable", "local cryptography build lacks ML-DSA")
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
        raise VerificationError("ml_dsa_unavailable", "local cryptography build lacks ML-DSA-44")
    from cryptography.hazmat.primitives.asymmetric import mldsa
    cls = getattr(mldsa, "MLDSA44PublicKey", None)
    if cls is None:
        raise VerificationError("ml_dsa_unavailable", "MLDSA44PublicKey unavailable")
    try:
        cls.from_public_bytes(pubkey).verify(signature, message)
    except Exception as exc:
        raise VerificationError("time_anchor_signature_invalid") from exc


def verify_algorithm_signature(
    *,
    alg: str,
    key_id_expected: str,
    pubkey_b64: str,
    signature_b64: str,
    preimage: bytes,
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
        _verify_mldsa65_raw(pubkey, preimage, sig)
    elif alg == sign_request.COMPOSITE:
        rep = sign_request.composite_representative(preimage)
        ml_pub, ed_pub = pubkey[:1952], pubkey[1952:]
        ml_sig, ed_sig = sig[:3309], sig[3309:]
        _verify_ed25519_raw(ed_pub, rep, ed_sig)
        _verify_mldsa65_raw(ml_pub, rep, ml_sig, context=sign_request.COMPOSITE_LABEL)
    elif alg == SLH_DSA:
        raise VerificationError("unsupported_algorithm", "slh-dsa-sha2-128s not supported in Python backend")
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


def validate_bundle(bundle_text: str) -> dict[str, Any]:
    raw_bytes = bundle_text.encode("utf-8")
    doc = parse_json_unique(raw_bytes, max_bytes=MAX_BUNDLE_BYTES, too_large_code="input_too_large")
    if not isinstance(doc, dict):
        raise VerificationError("invalid_bundle")
    validate_against_schema("archive-bundle.schema.json", doc, "invalid_bundle")
    world = doc.get("world")
    if not isinstance(world, str) or not world or len(world) > 1024 or not _is_labels(doc.get("audience")):
        raise VerificationError("invalid_bundle")
    entries = doc.get("entries")
    if not isinstance(entries, list) or not 1 <= len(entries) <= MAX_ENTRIES:
        raise VerificationError("invalid_bundle")

    seen_ids: set[str] = set()
    seen_revs: set[tuple[str, str, int]] = set()
    prev_seq: int | None = None
    for entry in entries:
        if not isinstance(entry, dict):
            raise VerificationError("invalid_bundle")
        event_id = entry.get("event_id")
        digest_hex = entry.get("sha256")
        record_utf8 = entry.get("record_utf8")
        if (
            not isinstance(event_id, str)
            or not event_id
            or len(event_id) > 1024
            or not isinstance(record_utf8, str)
            or len(record_utf8.encode("utf-8")) > MAX_RECORD_BYTES
            or not isinstance(digest_hex, str)
        ):
            raise VerificationError("invalid_bundle")
        if sha256_hex(record_utf8.encode("utf-8")) != digest_hex:
            raise VerificationError("digest_mismatch")
        event = parse_json_unique(record_utf8.encode("utf-8"), max_bytes=MAX_RECORD_BYTES)
        if not isinstance(event, dict):
            raise VerificationError("invalid_event")
        validate_against_schema("event.schema.json", event, "invalid_event")
        if event.get("world") != world:
            raise VerificationError("invalid_event")
        if event.get("id") != event_id or event_id in seen_ids:
            raise VerificationError("event_identity_conflict")
        seen_ids.add(event_id)
        seq = _exact_int(event.get("sequence"))
        if seq is None or (prev_seq is not None and seq <= prev_seq):
            raise VerificationError("sequence_conflict")
        prev_seq = seq
        kind = event.get("kind")
        body = event.get("body")
        if not isinstance(body, dict):
            raise VerificationError("invalid_event")
        if kind in ("event.redacted", "artifact.withdrawn") and body:
            raise VerificationError("invalid_tombstone")
        if kind == "artifact.recorded":
            rev = body.get("artifact_revision")
            if not isinstance(rev, dict):
                raise VerificationError("invalid_event")
            validate_against_schema("collaboration-artifact.schema.json", rev, "invalid_event")
            rev_num = _exact_int(rev.get("revision"))
            author, art_id = rev.get("from"), rev.get("artifact_id")
            if not isinstance(author, str) or not isinstance(art_id, str) or rev_num is None or rev_num < 1:
                raise VerificationError("invalid_event")
            rev_key = (author, art_id, rev_num)
            if rev_key in seen_revs:
                raise VerificationError("revision_identity_conflict")
            seen_revs.add(rev_key)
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
    root = compute_root_digest(bundle_text)
    event_kinds: dict[str, str] = {}
    artifacts: list[dict[str, Any]] = []
    for entry in doc["entries"]:
        ev = json.loads(entry["record_utf8"])
        event_kinds[entry["event_id"]] = ev["kind"]
        if ev["kind"] == "artifact.recorded":
            art = ev["body"]["artifact_revision"]
            artifacts.append({
                "event_id": entry["event_id"],
                "from": art["from"],
                "artifact_id": art["artifact_id"],
                "revision": art["revision"],
            })
    return {
        "valid": True,
        "world": doc["world"],
        "archive_version": doc["archive_version"],
        "completeness": doc["completeness"],
        "entry_count": len(doc["entries"]),
        "artifacts": artifacts,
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
    ckeys = [_parse_vkey(v) for v in raw_trust.get("checkpoint_vkeys", [])]
    rservers: dict[str, bytes] = {}
    for item in raw_trust.get("roughtime_servers", []):
        pub = decode_base64_canonical(item.get("public_key_b64"))
        if pub is None or len(pub) != 32:
            raise VerificationError("invalid_trust_root")
        rservers[str(item["name"])] = pub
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
    ver_list = req.get(_rt_tag(b"VER"), b"")
    if not ver_list or len(ver_list) % 4 != 0 or 1 not in struct.unpack(f"<{len(ver_list)//4}I", ver_list):
        raise VerificationError("time_anchor_proof_malformed")
    if req.get(_rt_tag(b"TYPE")) != struct.pack("<I", 0) or len(req.get(_rt_tag(b"NONC"), b"")) != 32:
        raise VerificationError("time_anchor_proof_malformed")
    srv = req.get(_rt_tag(b"SRV"))
    if srv is not None and srv != hashlib.sha512(b"\xff" + server_key).digest()[:32]:
        raise VerificationError("time_anchor_authority_mismatch")
    if req[_rt_tag(b"NONC")] != digest_bytes:
        raise VerificationError("time_anchor_nonce_mismatch")
    if resp.get(_rt_tag(b"TYPE")) != struct.pack("<I", 1):
        raise VerificationError("time_anchor_proof_malformed")
    if resp.get(_rt_tag(b"NONC")) != digest_bytes:
        raise VerificationError("time_anchor_nonce_mismatch")
    srep_bytes = resp.get(_rt_tag(b"SREP"))
    cert_bytes = resp.get(_rt_tag(b"CERT"))
    sig = resp.get(_rt_tag(b"SIG"))
    if not srep_bytes or not cert_bytes or not sig:
        raise VerificationError("time_anchor_proof_malformed")
    srep = _parse_rt_msg(srep_bytes)
    if srep.get(_rt_tag(b"VER")) != struct.pack("<I", 1):
        raise VerificationError("time_anchor_proof_malformed")
    radi = struct.unpack("<I", srep.get(_rt_tag(b"RADI"), b"\x00\x00\x00\x00"))[0]
    midp = struct.unpack("<Q", srep[_rt_tag(b"MIDP")])[0]
    root = srep[_rt_tag(b"ROOT")]
    if radi == 0 or len(root) != 32:
        raise VerificationError("time_anchor_proof_malformed")
    cert = _parse_rt_msg(cert_bytes)
    dele_bytes = cert.get(_rt_tag(b"DELE"))
    cert_sig = cert.get(_rt_tag(b"SIG"))
    if not dele_bytes or not cert_sig or len(cert_sig) != 64:
        raise VerificationError("time_anchor_proof_malformed")
    dele = _parse_rt_msg(dele_bytes)
    delegated_key = dele[_rt_tag(b"PUBK")]
    mint = struct.unpack("<Q", dele[_rt_tag(b"MINT")])[0]
    maxt = struct.unpack("<Q", dele[_rt_tag(b"MAXT")])[0]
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
    indx = struct.unpack("<I", resp[_rt_tag(b"INDX")])[0]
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
    return [{
        "signer": authority,
        "algorithm": "ed25519",
        "existed_no_later_than": format_utc_seconds(bound),
        "unix_seconds": bound,
    }]


def evaluate_time_anchor(
    anchor: Mapping[str, Any] | None,
    expected_preimage_sha256: str,
    trust: Mapping[str, Any] | None,
) -> tuple[str, list[dict[str, Any]], str | None]:
    if anchor is None:
        return "not_present", [], None
    if anchor.get("anchored_digest_sha256") != expected_preimage_sha256:
        raise VerificationError("time_anchor_digest_mismatch")
    observed_at = parse_utc_seconds(anchor.get("observed_at"), error_code="time_anchor_time_mismatch")
    proof_bytes = decode_base64_canonical(anchor.get("proof_base64"))
    if proof_bytes is None:
        raise VerificationError("invalid_base64", "time_anchor.proof_base64")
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

def _verify_seal_or_renewal(
    text: str,
    *,
    is_renewal: bool,
    bundle_summary: Mapping[str, Any] | None,
    prior_file_sha256: str | None,
    trust: Mapping[str, Any] | None,
) -> dict[str, Any]:
    doc = parse_json_unique(text.encode("utf-8"), max_bytes=MAX_SEAL_BYTES, too_large_code="seal_too_large")
    if not isinstance(doc, dict):
        raise VerificationError("invalid_renewal_schema" if is_renewal else "invalid_seal_schema")
    schema_name = "archive-seal-renewal.schema.json" if is_renewal else "archive-seal.schema.json"
    err_code = "invalid_renewal_schema" if is_renewal else "invalid_seal_schema"
    validate_against_schema(schema_name, doc, err_code)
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
    verify_algorithm_signature(
        alg=str(doc["alg"]),
        key_id_expected=str(doc["key_id"]),
        pubkey_b64=str(doc["pubkey_b64"]),
        signature_b64=str(doc["signature_b64"]),
        preimage=preimage.encode("utf-8"),
    )
    preimage_sha = sha256_hex(preimage.encode("utf-8"))
    anchor_status, attestations, _ = evaluate_time_anchor(doc.get("time_anchor"), preimage_sha, trust)
    return {
        "kind": "renewal" if is_renewal else "seal",
        "file_sha256": sha256_hex(text.encode("utf-8")),
        "alg": doc["alg"],
        "key_id": doc["key_id"],
        "sealed_at": doc["sealed_at"],
        "bundle_sha256": doc["bundle_sha256"],
        "root_digest_sha256": doc["root_digest_sha256"],
        "preimage_sha256": preimage_sha,
        "time_anchor_verification": anchor_status,
        "attestations": attestations,
    }


def verify_archive_seal(
    seal_text: str,
    *,
    bundle_text: str | None = None,
    trust: Mapping[str, Any] | None = None,
) -> dict[str, Any]:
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
    policy: Mapping[str, Any] | None = None,
) -> dict[str, Any]:
    if not file_texts:
        raise VerificationError("empty_chain")
    bundle_summary = compute_root_digest(bundle_text) if bundle_text is not None else None
    trust = policy.get("time_anchor_trust") if policy is not None else None
    weak_map: dict[str, int] = {}
    if policy is not None:
        for entry in policy.get("weak_algorithms", []):
            weak_map[str(entry["alg"])] = parse_utc_seconds(entry["weak_after"])
    eval_time = (
        parse_utc_seconds(policy["evaluation_time"])
        if policy and policy.get("evaluation_time") is not None
        else None
    )

    seen_hashes: set[str] = set()
    link_reports: list[dict[str, Any]] = []
    expected_bundle_sha: str | None = None
    expected_root_sha: str | None = None
    prior_hash: str | None = None

    for idx, raw_text in enumerate(file_texts):
        file_sha = sha256_hex(raw_text.encode("utf-8"))
        if file_sha in seen_hashes:
            raise VerificationError("renewal_chain_cycle", f"link {idx}")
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
            raise VerificationError(exc.code, f"link {idx}") from exc
        if idx == 0:
            expected_bundle_sha = res["bundle_sha256"]
            expected_root_sha = res["root_digest_sha256"]
        else:
            if res["bundle_sha256"] != expected_bundle_sha:
                raise VerificationError("bundle_digest_mismatch", f"link {idx}")
            if res["root_digest_sha256"] != expected_root_sha:
                raise VerificationError("root_digest_mismatch", f"link {idx}")
        link_reports.append(res)
        prior_hash = file_sha

    # Policy evaluation matches renewal.rs::evaluate_renewal_policy.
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
                    p_fail = ("not_anchored", "anchor_algorithm_weak", "renewal_algorithm_weak", "after_weak_date")[best]
        else:
            p_status, prot, p_fail = "algorithm_not_weak", None, None
        evaluated.append({
            **link,
            "policy_status": p_status,
            "protected_by_link": prot,
            "policy_failure": p_fail,
        })

    return {
        "chain_verified": True,
        "policy_satisfied": policy_satisfied,
        "links": evaluated,
    }


def verify_seal_set(
    member_chains: Sequence[Sequence[str]],
    *,
    bundle_text: str | None = None,
    policy: Mapping[str, Any],
) -> dict[str, Any]:
    required = list(policy.get("required_seal_keys", []))
    eval_time = (
        parse_utc_seconds(policy["evaluation_time"])
        if policy.get("evaluation_time") is not None
        else None
    )
    weak_map: dict[str, int] = {
        str(e["alg"]): parse_utc_seconds(e["weak_after"])
        for e in policy.get("weak_algorithms", [])
    }
    member_policy = {k: v for k, v in policy.items() if k != "required_seal_keys"}
    pinned_set = {(str(r["alg"]), str(r["key_id"])) for r in required}

    member_results: list[dict[str, Any]] = []
    satisfied_keys: set[tuple[str, str]] = set()

    for chain in member_chains:
        try:
            rep = verify_seal_renewal_chain(chain, bundle_text=bundle_text, policy=member_policy)
            any_pinned = any((link["alg"], link["key_id"]) in pinned_set for link in rep["links"])
            # Non-pinned members may ignore failure; pinned ones count only if policy_satisfied.
            if any_pinned and rep["policy_satisfied"]:
                for idx, link in enumerate(rep["links"]):
                    key_pair = (link["alg"], link["key_id"])
                    if key_pair in pinned_set and (
                        eval_time is None
                        or link["alg"] not in weak_map
                        or weak_map[link["alg"]] > eval_time
                        or link["policy_status"] == "protected_by_renewal"
                    ):
                        satisfied_keys.add(key_pair)
            member_results.append({"chain_verified": True, "error": None, "report": rep})
        except VerificationError as exc:
            member_results.append({"chain_verified": False, "error": exc.code, "report": None})

    missing = [r for r in required if (str(r["alg"]), str(r["key_id"])) not in satisfied_keys]
    for m in member_results:
        if m["error"] == "unsupported_algorithm":
            raise VerificationError("unsupported_algorithm", "member chain uses unsupported algorithm")
    return {
        "policy_satisfied": bool(required) and not missing,
        "members": member_results,
        "missing_required_keys": missing,
    }


def verify_file_seal(
    subject_bytes: bytes,
    seal_text: str,
    *,
    expected_purpose: str | None = None,
    expected_subject_name: str | None = None,
) -> dict[str, Any]:
    doc = parse_json_unique(seal_text.encode("utf-8"), max_bytes=MAX_SEAL_BYTES, too_large_code="seal_too_large")
    if not isinstance(doc, dict):
        raise VerificationError("invalid_file_seal_schema")
    validate_against_schema("file-seal.schema.json", doc, "invalid_file_seal_schema")
    if expected_purpose is not None and doc.get("purpose") != expected_purpose:
        raise VerificationError("purpose_mismatch")
    if expected_subject_name is not None and doc.get("subject_name") != expected_subject_name:
        raise VerificationError("subject_name_mismatch")
    actual_sha = sha256_hex(subject_bytes)
    if doc.get("subject_bytes") != len(subject_bytes):
        raise VerificationError("subject_bytes_mismatch")
    if doc.get("subject_sha256") != actual_sha:
        raise VerificationError("subject_digest_mismatch")
    preimage = (
        f"agentciv-file-seal-v1\n{doc['purpose']}\n{doc['subject_name']}\n{doc['subject_bytes']}\n"
        f"{doc['subject_sha256']}\n{doc['alg']}\n{doc['key_id']}\n{doc['sealed_at']}\n"
    )
    verify_algorithm_signature(
        alg=str(doc["alg"]),
        key_id_expected=str(doc["key_id"]),
        pubkey_b64=str(doc["pubkey_b64"]),
        signature_b64=str(doc["signature_b64"]),
        preimage=preimage.encode("utf-8"),
    )
    return {
        "verified": True,
        "purpose": doc["purpose"],
        "subject_name": doc["subject_name"],
        "subject_sha256": actual_sha,
        "alg": doc["alg"],
        "key_id": doc["key_id"],
        "sealed_at": doc["sealed_at"],
    }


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
            raise VerificationError("invalid_previous_peer_list") from exc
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
    return {
        "valid": True,
        "publisher_world_id": doc["publisher_world_id"],
        "publisher_origin": doc["publisher_origin"],
        "sequence": doc["sequence"],
        "not_after": not_after,
        "content_sha256": sha256_hex(content.encode("utf-8")),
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
    issued = parse_utc_seconds(doc.get("issued_at"), error_code="invalid_referral_schema")
    expires = parse_utc_seconds(doc.get("expires_at"), error_code="invalid_referral_schema")
    if issued >= expires:
        raise VerificationError("invalid_validity_window")
    if expires - issued > MAX_DISCOVERY_VALIDITY_SECONDS:
        raise VerificationError("validity_window_too_long")

    aud = doc.get("audience")
    lines = [
        "agentciv-peer-referral-v2" if aud is not None else "agentciv-peer-referral-v1",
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
    if not trusted_key_ids:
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
    if now >= expires:
        raise VerificationError("expired")
    if now < issued - MAX_FUTURE_SKEW_SECONDS:
        raise VerificationError("not_yet_valid")
    if aud is None:
        if require_audience:
            raise VerificationError("referral_audience_missing")
    elif aud not in audiences:
        raise VerificationError("referral_audience_mismatch")

    signed_sha256 = sha256_hex(pre_bytes)
    if seen_ledger_bytes is not None:
        try:
            ledger = parse_json_unique(seen_ledger_bytes, max_bytes=MAX_SEEN_LEDGER_BYTES, invalid_code="invalid_seen_ledger", too_large_code="invalid_seen_ledger")
        except VerificationError as exc:
            raise VerificationError("invalid_seen_ledger") from exc
        if not isinstance(ledger, dict) or ledger.get("ledger_version") != "agentciv-referral-seen/0.1-draft":
            raise VerificationError("invalid_seen_ledger")
        entries_raw = ledger.get("entries")
        if not isinstance(entries_raw, list) or len(entries_raw) > 2048:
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
            try:
                parse_utc_seconds(seen.get("expires_at"), error_code="invalid_seen_ledger")
            except VerificationError as exc:
                raise VerificationError("invalid_seen_ledger") from exc
            if seen.get("referrer_key_id") == doc["referrer_key_id"] and seen.get("referral_id") == doc["referral_id"]:
                if seen.get("signed_sha256") == signed_sha256:
                    raise VerificationError("referral_replayed")
                raise VerificationError("referral_id_reused")
    return {
        "valid": True,
        "referral_id": doc["referral_id"],
        "world_id": doc["world_id"],
        "endpoint_url": doc["endpoint_url"],
        "signed_sha256": signed_sha256,
        "preimage_utf8": preimage,
    }


def verify_referral_revocations(
    body: bytes,
    *,
    now: int,
    trusted_key_ids: Sequence[str],
) -> dict[str, Any]:
    doc = parse_json_unique(
        body,
        max_bytes=MAX_REVOCATION_BYTES,
        invalid_code="invalid_json",
        too_large_code="revocation_too_large",
    )
    if not isinstance(doc, dict):
        raise VerificationError("invalid_revocation_schema")
    if isinstance(doc.get("alg"), str) and doc["alg"] not in (sign_request.ED25519, sign_request.ML_DSA_65, sign_request.COMPOSITE):
        raise VerificationError("unknown_algorithm")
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
        raise VerificationError("duplicate_revoked_id")
    preimage = "".join(f"{line}\n" for line in lines)
    verify_algorithm_signature(
        alg=str(doc["alg"]),
        key_id_expected=str(doc["referrer_key_id"]),
        pubkey_b64=str(doc["referrer_pubkey_b64"]),
        signature_b64=str(doc["signature_b64"]),
        preimage=preimage.encode("utf-8"),
    )
    if trusted_key_ids and doc["referrer_key_id"] not in trusted_key_ids:
        raise VerificationError("untrusted_referrer")
    if now >= not_after:
        raise VerificationError("revocation_list_expired")
    if now < issued - MAX_FUTURE_SKEW_SECONDS:
        raise VerificationError("not_yet_valid")
    return {
        "valid": True,
        "sequence": doc["sequence"],
        "revoked_referral_ids": revoked_ids,
        "signed_sha256": sha256_hex(preimage.encode("utf-8")),
        "preimage_utf8": preimage,
    }


# ---------------------------------------------------------------------------
# WebFinger JRD & RFC 9162 Checkpoint heads (#540)
# ---------------------------------------------------------------------------

def _contains_control(value: Any) -> bool:
    if isinstance(value, str):
        return any(ord(c) < 0x20 or ord(c) == 0x7F for c in value)
    if isinstance(value, list):
        return any(_contains_control(v) for v in value)
    if isinstance(value, dict):
        return any(_contains_control(k) or _contains_control(v) for k, v in value.items())
    return False


def _validate_agentciv_url(uri: str) -> bool:
    if not uri or len(uri) > 2048 or any(c.isspace() or ord(c) < 0x20 for c in uri) or "?" in uri or "#" in uri:
        return False
    parsed = urllib.parse.urlsplit(uri)
    if parsed.scheme not in ("http", "https") or "@" in parsed.netloc or not parsed.hostname:
        return False
    host = parsed.hostname
    if parsed.port is not None:
        raw_port = parsed.netloc.rsplit(":", 1)[-1]
        if not raw_port or raw_port.startswith("0") or not raw_port.isdigit() or not (1 <= int(raw_port) <= 65535):
            return False
    try:
        ip = ipaddress.ip_address(host)
        if parsed.scheme == "http":
            return ip.is_loopback
        if ip.is_loopback:
            return True
        if ip.version == 4:
            octets = [int(x) for x in str(ip).split(".")]
            if octets[0] == 0 or (octets[0] == 100 and (octets[1] & 0xC0) == 64) or octets[0] >= 240:
                return False
        return not (ip.is_private or ip.is_link_local or ip.is_unspecified or ip.is_multicast)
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
    if not uri or any(c.isspace() or ord(c) < 0x20 for c in uri) or ":" not in uri:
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


def _pack_len_prefixed(data: bytes) -> bytes:
    return struct.pack(">Q", len(data)) + data


def verify_checkpoint_head(body: bytes, *, policy: Mapping[str, Any]) -> dict[str, Any]:
    doc = parse_json_unique(body, max_bytes=MAX_HEAD_BYTES, too_large_code="input_too_large")
    if not isinstance(doc, dict):
        raise VerificationError("invalid_signed_head")
    head_ver = doc.get("head_version")
    if head_ver == "agentciv-checkpoint-head/0.1-draft":
        head_scope, domain, origin_prefix = "http_commons", b"agentciv-checkpoint-head/0.1\x00", "agentciv"
    elif head_ver == "agentciv-mls-checkpoint-head/0.1-draft":
        head_scope, domain, origin_prefix = "mls_relay", b"agentciv-mls-checkpoint-head/0.1\x00", "agentciv-mls"
    else:
        raise VerificationError("invalid_signed_head")
    if policy.get("scope") and policy["scope"] != head_scope:
        raise VerificationError("scope_mismatch")
    world_id = str(doc.get("world_id", ""))
    if policy.get("world_id") and policy["world_id"] != world_id:
        raise VerificationError("world_mismatch")
    tree_size = doc.get("tree_size")
    root_hex = str(doc.get("root_hash_sha256", ""))
    if isinstance(tree_size, bool) or not isinstance(tree_size, int) or tree_size < 0 or not _HEX64_RE.fullmatch(root_hex):
        raise VerificationError("invalid_signed_head")
    if tree_size == 0 and root_hex != EMPTY_TREE_ROOT_HEX:
        raise VerificationError("invalid_signed_head")
    root_bytes = bytes.fromhex(root_hex)
    sigs = doc.get("signatures")
    if not isinstance(sigs, list) or not sigs:
        raise VerificationError("invalid_signed_head")

    host_keys = set(policy.get("host_key_ids", []))
    witness_keys = set(policy.get("witness_key_ids", []))
    witness_threshold = int(policy.get("witness_threshold", 0))
    now = int(policy["now"])
    max_age = int(policy["max_age_seconds"])

    seen_signers: set[tuple[str, str]] = set()
    pinned_checks: list[tuple[str, str, str, int, bytes, Mapping[str, Any]]] = []

    for sig in sigs:
        role = str(sig.get("role", ""))
        if role not in ("host", "witness"):
            raise VerificationError("invalid_signed_head")
        role_byte = 0x01 if role == "host" else 0x02
        kid = str(sig.get("key_id", ""))
        if (role, kid) in seen_signers:
            raise VerificationError("duplicate_signer")
        seen_signers.add((role, kid))
        alg = str(sig.get("alg", ""))
        if alg not in (sign_request.ED25519, sign_request.ML_DSA_65, sign_request.COMPOSITE):
            raise VerificationError("unsupported_algorithm")
        signed_at_str = str(sig.get("signed_at", ""))
        signed_at_unix = parse_utc_seconds(signed_at_str)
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
        if (role == "host" and kid in host_keys) or (role == "witness" and kid in witness_keys):
            pinned_checks.append((role, alg, kid, signed_at_unix, preimage, sig))

    pinned_hosts = [item for item in pinned_checks if item[0] == "host"]
    pinned_witnesses = [item for item in pinned_checks if item[0] == "witness"]
    if not pinned_hosts:
        raise VerificationError("host_signature_missing")
    if len(pinned_witnesses) < witness_threshold:
        raise VerificationError("insufficient_witnesses")

    host_times: list[int] = []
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
        if role == "host":
            host_times.append(signed_at_unix)
    newest_host = max(host_times)
    if newest_host > now + MAX_FUTURE_SKEW_SECONDS:
        raise VerificationError("signed_in_future")
    if now - newest_host > max_age:
        raise VerificationError("stale_head")
    return {
        "valid": True,
        "origin": f"{origin_prefix}/{world_id}",
        "tree_size": tree_size,
        "root_hash_sha256": root_hex,
        "preimage_hex": last_preimage.hex() if last_preimage else "",
        "preimage_sha256": sha256_hex(last_preimage) if last_preimage else "",
    }


# ---------------------------------------------------------------------------
# Bounded `follow_peers` discovery client (#540)
# ---------------------------------------------------------------------------

class _RefuseRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, req: urllib.request.Request, fp: IO[bytes], code: int, msg: str, headers: HTTPMessage, newurl: str) -> urllib.request.Request | None:
        raise VerificationError("redirect_refused", str(code))


def _fetch_bounded(url: str, *, allow_public_https: bool, max_bytes: int) -> bytes:
    parsed = urllib.parse.urlsplit(url)
    if parsed.scheme == "http":
        loopback.require_loopback(url)
    elif parsed.scheme == "https":
        if not allow_public_https and not _is_loopback_host(parsed.hostname or ""):
            raise VerificationError("non_loopback_origin", url)
    else:
        raise VerificationError("unsupported_url_scheme", url)
    req = urllib.request.Request(url, method="GET", headers={"Accept": "application/json"})
    opener = urllib.request.build_opener(loopback.DeferredHTTPSHandler(), _RefuseRedirect())
    try:
        with opener.open(req, timeout=15) as resp:
            data = bytes(resp.read(max_bytes + 1))
    except urllib.error.HTTPError as exc:
        raise VerificationError("http_error", f"{exc.code} {url}") from exc
    if len(data) > max_bytes:
        raise VerificationError("response_too_large")
    return data


def _is_loopback_host(host: str) -> bool:
    return host.lower() in ("127.0.0.1", "::1", "[::1]", "localhost")


def follow_peers(
    seed_origins: Sequence[str],
    *,
    trusted_keys_by_origin: Mapping[str, Sequence[str]],
    now: int,
    max_hops: int = 2,
    max_peers: int = 16,
    allow_public_https: bool = False,
) -> dict[str, Any]:
    if max_hops < 0 or max_peers < 1:
        raise VerificationError("invalid_budget")
    queue: list[tuple[str, int]] = [(orig.rstrip("/"), 0) for orig in seed_origins]
    visited: set[str] = set()
    verified_lists: list[dict[str, Any]] = []
    discovered_peers: list[dict[str, Any]] = []

    while queue and len(visited) < max_peers:
        origin, depth = queue.pop(0)
        if origin in visited:
            continue
        visited.add(origin)
        pins = trusted_keys_by_origin.get(origin)
        if not pins:
            raise VerificationError("untrusted_seed_or_peer", origin)
        disc_bytes = _fetch_bounded(f"{origin}/.well-known/agentciv", allow_public_https=allow_public_https, max_bytes=65_536)
        disc = parse_json_unique(disc_bytes, max_bytes=65_536)
        if not isinstance(disc, dict) or not isinstance(disc.get("id"), str):
            raise VerificationError("invalid_discovery", origin)
        world_id = str(disc["id"])
        peers_url = (disc.get("endpoints") or {}).get("peers") or f"{origin}/.well-known/agentciv-peers.json"
        if not str(peers_url).startswith(origin + "/"):
            raise VerificationError("peers_url_origin_mismatch", str(peers_url))
        list_bytes = _fetch_bounded(str(peers_url), allow_public_https=allow_public_https, max_bytes=MAX_PEER_LIST_BYTES)
        verified = verify_peer_list(list_bytes, now=now, world_id=world_id, origin=origin, trusted_key_ids=pins)
        verified_lists.append(verified)
        for entry in verified["entries"]:
            peer_origin = str(entry["peer_origin"])
            discovered_peers.append({"from_origin": origin, "depth": depth + 1, **entry})
            if depth + 1 <= max_hops and peer_origin not in visited and len(visited) + len(queue) < max_peers and peer_origin in trusted_keys_by_origin:
                queue.append((peer_origin, depth + 1))

    return {
        "visited_origins": sorted(visited),
        "verified_lists": len(verified_lists),
        "discovered_peers": discovered_peers,
    }


# ---------------------------------------------------------------------------
# CLI frontend
# ---------------------------------------------------------------------------

def _read_arg_value(args: Sequence[str], index: int, flag: str) -> tuple[str, int]:
    if index + 1 >= len(args) or args[index + 1].startswith("--"):
        raise VerificationError("usage_error", f"{flag} requires a value")
    return args[index + 1], index + 2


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
            "Usage: verify_artifacts.py [--json] <inspect-bundle|verify-seal|verify-file-seal|"
            "verify-peer-list|verify-rotations|verify-referral|verify-revocations|"
            "inspect-webfinger|verify-checkpoint|follow-peers> ..."
        )
        return 0 if args else 2

    cmd, rest = args[0], args[1:]
    try:
        if cmd == "inspect-bundle":
            if len(rest) != 1 or rest[0].startswith("--"):
                return emit({"error": "usage_error", "detail": "expected BUNDLE_FILE"}, 2)
            return emit(inspect_bundle(Path(rest[0]).read_text(encoding="utf-8")), 0)

        if cmd == "verify-seal":
            if not rest or rest[0].startswith("--"):
                return emit({"error": "usage_error", "detail": "expected SEAL_FILE"}, 2)
            seal_file = Path(rest[0])
            bundle_path: str | None = None
            i = 1
            while i < len(rest):
                if rest[i] == "--bundle":
                    bundle_path, i = _read_arg_value(rest, i, "--bundle")
                else:
                    return emit({"error": "usage_error", "detail": f"unknown flag {rest[i]}"}, 2)
            return emit(
                verify_archive_seal(
                    seal_file.read_text(encoding="utf-8"),
                    bundle_text=Path(bundle_path).read_text(encoding="utf-8") if bundle_path else None,
                ),
                0,
            )

        if cmd == "verify-file-seal":
            if len(rest) < 2 or rest[0].startswith("--") or rest[1].startswith("--"):
                return emit({"error": "usage_error", "detail": "expected SUBJECT_FILE SEAL_FILE"}, 2)
            subj, seal_f = Path(rest[0]), Path(rest[1])
            purpose: str | None = None
            sname: str | None = None
            i = 2
            while i < len(rest):
                if rest[i] == "--purpose":
                    purpose, i = _read_arg_value(rest, i, "--purpose")
                elif rest[i] == "--subject-name":
                    sname, i = _read_arg_value(rest, i, "--subject-name")
                else:
                    return emit({"error": "usage_error", "detail": f"unknown flag {rest[i]}"}, 2)
            return emit(
                verify_file_seal(subj.read_bytes(), seal_f.read_text(encoding="utf-8"), expected_purpose=purpose, expected_subject_name=sname),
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
                    now_val = int(val)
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
            i = 1
            while i < len(rest):
                if rest[i] == "--trusted-key-id":
                    val, i = _read_arg_value(rest, i, "--trusted-key-id")
                    pins_ref.append(val)
                elif rest[i] == "--audience":
                    val, i = _read_arg_value(rest, i, "--audience")
                    auds.append(val)
                elif rest[i] == "--now":
                    val, i = _read_arg_value(rest, i, "--now")
                    now_val = parse_utc_seconds(val)
                else:
                    return emit({"error": "usage_error", "detail": f"unknown flag {rest[i]}"}, 2)
            return emit(verify_referral(ref_bytes, now=now_val, trusted_key_ids=pins_ref, audiences=auds), 0)

        if cmd == "verify-revocations":
            if not rest or rest[0].startswith("--"):
                return emit({"error": "usage_error", "detail": "expected REVOCATION_FILE"}, 2)
            rev_bytes = Path(rest[0]).read_bytes()
            now_val = int(datetime.now(timezone.utc).timestamp())
            pins_rev: list[str] = []
            i = 1
            while i < len(rest):
                if rest[i] == "--trusted-key-id":
                    val, i = _read_arg_value(rest, i, "--trusted-key-id")
                    pins_rev.append(val)
                elif rest[i] == "--now":
                    val, i = _read_arg_value(rest, i, "--now")
                    now_val = int(val)
                else:
                    return emit({"error": "usage_error", "detail": f"unknown flag {rest[i]}"}, 2)
            return emit(verify_referral_revocations(rev_bytes, now=now_val, trusted_key_ids=pins_rev), 0)

        if cmd == "inspect-webfinger":
            if len(rest) != 1 or rest[0].startswith("--"):
                return emit({"error": "usage_error", "detail": "expected JRD_FILE"}, 2)
            return emit(inspect_webfinger(Path(rest[0]).read_text(encoding="utf-8")), 0)

        if cmd == "verify-checkpoint":
            if len(rest) != 2 or rest[0].startswith("--") or rest[1].startswith("--"):
                return emit({"error": "usage_error", "detail": "expected HEAD_FILE POLICY_FILE"}, 2)
            head_b = Path(rest[0]).read_bytes()
            pol = json.loads(Path(rest[1]).read_text(encoding="utf-8"))
            return emit(verify_checkpoint_head(head_b, policy=pol), 0)

        if cmd == "follow-peers":
            if not rest or rest[0].startswith("--"):
                return emit({"error": "usage_error", "detail": "expected SEED_ORIGIN"}, 2)
            seed = rest[0]
            pins_map: dict[str, list[str]] = {}
            max_hops = 2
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
                    now_follow = parse_utc_seconds(val)
                else:
                    return emit({"error": "usage_error", "detail": f"unknown flag {rest[i]}"}, 2)
            return emit(follow_peers([seed], trusted_keys_by_origin=pins_map, now=now_follow, max_hops=max_hops), 0)

        return emit({"error": "usage_error", "detail": f"unknown command {cmd}"}, 2)
    except VerificationError as exc:
        code_num = 2 if exc.code == "usage_error" else 1
        return emit({"error": exc.code, "detail": exc.detail}, code_num)
    except (OSError, ValueError) as exc:
        return emit({"error": "io_or_value_error", "detail": str(exc)}, 1)


if __name__ == "__main__":
    raise SystemExit(main())
