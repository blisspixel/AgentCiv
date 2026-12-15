#!/usr/bin/env python3
"""Zero-dependency Python 3.11+ loopback smoke client for AgentCiv's Tier 3
PQ-MLS Untrusted Relay (`mls-relay/0.1-draft`).

Uses only the Python standard library. Exercises the full HTTP relay lifecycle
against a running `agentciv-host mls-relay --writes-enabled` instance and
independently verifies RFC 9162 Merkle ciphertext root and consistency proofs.
"""
from __future__ import annotations

import argparse
import base64
from dataclasses import dataclass, field
import functools
import hashlib
import http.client
from http.client import HTTPException
import json
import math
import ssl
import sys
from typing import Any
from urllib.error import HTTPError, URLError
from urllib.parse import quote, urlsplit
import urllib.request
from urllib.request import HTTPRedirectHandler, ProxyHandler, Request, build_opener
import uuid

PROFILE_ID = "mls-relay/0.1-draft"
PQ_CIPHERSUITE = "MLS_256_X25519MLKEM768_CHACHA20POLY1305_SHA512_MLDSA65"
MAX_RESPONSE_BYTES = 1_048_576  # 1 MiB
DEFAULT_TIMEOUT_SECONDS = 15.0
LOOPBACK_HOSTS = ("127.0.0.1", "localhost", "::1")
USER_AGENT = "AgentCivMlsRelaySmokeClient/0.1 (+https://github.com/blisspixel/AgentCiv)"

RFC9162_LEAF_PREFIX = b"\x00"
RFC9162_NODE_PREFIX = b"\x01"
EMPTY_ROOT_HASH = hashlib.sha256(b"").digest()


class SmokeClientError(RuntimeError):
    """Structured error raised when a relay check or HTTP call fails."""

    def __init__(
        self,
        message: str,
        *,
        status: int | None = None,
        payload: Any = None,
    ) -> None:
        super().__init__(message)
        self.status = status
        self.payload = payload


class _RefuseRedirect(HTTPRedirectHandler):
    """Refuse all HTTP 3xx redirects rather than following them automatically."""

    def redirect_request(
        self,
        req: Request,
        fp: Any,
        code: int,
        msg: str,
        headers: Any,
        newurl: str,
    ) -> None:
        return None


@functools.cache
def _https_context() -> ssl.SSLContext:
    return ssl.create_default_context()


class DeferredHTTPSHandler(urllib.request.HTTPSHandler):
    """HTTPS handler that loads the system trust store only when an https URL is opened.

    Since Python 3.12, a default `build_opener()` builds an `HTTPSHandler`
    whose constructor loads the system trust store at once, even for an
    http-only opener. This client builds one opener per request, so it passes
    this handler instead: an http request never touches TLS, and an https
    request uses one default verifying context per process. This is a copy of
    `examples/participants/loopback.py` kept here so the client stays one
    standard-library file; the tests compare the two.
    """

    def __init__(self) -> None:
        urllib.request.AbstractHTTPHandler.__init__(self)

    def https_open(self, req: urllib.request.Request) -> http.client.HTTPResponse:
        return self.do_open(http.client.HTTPSConnection, req, context=_https_context())


@dataclass(frozen=True)
class HttpResult:
    status: int
    headers: dict[str, str]
    body: Any
    header_values: dict[str, tuple[str, ...]] = field(default_factory=dict)


def _validate_timeout(timeout: float) -> float:
    if isinstance(timeout, bool) or not isinstance(timeout, (int, float)) or not math.isfinite(timeout) or timeout <= 0:
        raise ValueError("timeout must be a finite positive number")
    return float(timeout)


def validate_loopback_origin(origin: str) -> str:
    """Validate and canonicalize a loopback-only `http://` relay origin."""
    if not origin or not origin.isascii():
        raise ValueError("origin must be a non-empty ASCII URL")
    if any(ord(ch) <= 0x20 or ord(ch) == 0x7F for ch in origin):
        raise ValueError("origin must not contain whitespace or control characters")
    if "?" in origin or "#" in origin or "|" in origin:
        raise ValueError("origin must not contain query, fragment, or pipe characters")

    parsed = urlsplit(origin)
    if parsed.scheme != "http":
        raise ValueError("mls-relay smoke client requires loopback http:// origin")
    if parsed.username is not None or parsed.password is not None or "@" in parsed.netloc:
        raise ValueError("origin must not contain userinfo credentials")
    if parsed.path not in ("", "/"):
        raise ValueError("origin must not contain a path")
    if parsed.query or parsed.fragment:
        raise ValueError("origin must not contain a query or fragment")
    if not parsed.hostname:
        raise ValueError("origin must include a hostname")

    netloc = parsed.netloc
    if netloc.startswith("["):
        _, closed, after = netloc[1:].partition("]")
        if not closed:
            raise ValueError("origin has unclosed IPv6 literal")
        if after:
            if not after.startswith(":") or len(after) == 1:
                raise ValueError("origin has malformed port")
            port_text = after[1:]
            if not port_text.isdigit() or port_text.startswith("0"):
                raise ValueError("origin port must be a canonical integer in 1..65535")
    elif ":" in netloc:
        _, _, port_text = netloc.partition(":")
        if not port_text or not port_text.isdigit() or port_text.startswith("0"):
            raise ValueError("origin port must be a canonical integer in 1..65535")

    port = parsed.port
    if port is not None and not 1 <= port <= 65535:
        raise ValueError("origin port must be in 1..65535")

    host = parsed.hostname.lower()
    if host not in LOOPBACK_HOSTS:
        raise ValueError(
            "non-loopback origin is rejected; only 127.0.0.1, localhost, or [::1] are allowed"
        )

    host_part = f"[{host}]" if ":" in host else host
    if port is None or port == 80:
        return f"http://{host_part}"
    return f"http://{host_part}:{port}"


class _DuplicateJsonKeyError(ValueError):
    """Raised when a JSON object repeats a key."""


def _unique_json_pairs(pairs: list[tuple[str, Any]]) -> dict[str, Any]:
    obj = dict(pairs)
    if len(obj) != len(pairs):
        raise _DuplicateJsonKeyError("duplicate JSON object key")
    return obj


def _reject_json_constant(token: str) -> Any:
    raise ValueError(f"non-standard JSON constant {token!r} is rejected")


def _collect_headers(raw_headers: Any) -> tuple[dict[str, str], dict[str, tuple[str, ...]]]:
    flat: dict[str, str] = {}
    multi: dict[str, list[str]] = {}
    for k, v in raw_headers.items():
        lk = k.lower()
        flat[lk] = v
        multi.setdefault(lk, []).append(v)
    return flat, {k: tuple(vs) for k, vs in multi.items()}


def _read_bounded_json(raw_stream: Any, max_bytes: int = MAX_RESPONSE_BYTES) -> Any:
    raw = raw_stream.read(max_bytes + 1)
    if len(raw) > max_bytes:
        raise SmokeClientError(f"response body exceeded {max_bytes} byte cap")
    if not raw:
        return None
    try:
        return json.loads(
            raw.decode("utf-8"),
            object_pairs_hook=_unique_json_pairs,
            parse_constant=_reject_json_constant,
        )
    except (UnicodeDecodeError, json.JSONDecodeError, ValueError) as exc:
        raise SmokeClientError(f"response body is not valid UTF-8 JSON: {exc}") from exc


def http_json_request(
    origin: str,
    method: str,
    path: str,
    *,
    payload: dict[str, Any] | None = None,
    timeout: float = DEFAULT_TIMEOUT_SECONDS,
    max_response_bytes: int = MAX_RESPONSE_BYTES,
) -> HttpResult:
    """Send a bounded, proxy-free, no-redirect JSON HTTP request to a loopback relay."""
    canonical_origin = validate_loopback_origin(origin)
    valid_timeout = _validate_timeout(timeout)
    if not path.startswith("/"):
        raise ValueError("request path must start with '/'")

    url = f"{canonical_origin}{path}"
    data: bytes | None = None
    headers: dict[str, str] = {
        "Accept": "application/json",
        "User-Agent": USER_AGENT,
    }
    if payload is not None:
        data = json.dumps(payload, separators=(",", ":")).encode("utf-8")
        headers["Content-Type"] = "application/json"

    req = Request(url, data=data, headers=headers, method=method)
    opener = build_opener(ProxyHandler({}), _RefuseRedirect(), DeferredHTTPSHandler)

    try:
        with opener.open(req, timeout=valid_timeout) as resp:
            status = int(resp.status)
            resp_headers, resp_multi = _collect_headers(resp.headers)
            body = _read_bounded_json(resp, max_bytes=max_response_bytes)
            return HttpResult(status=status, headers=resp_headers, body=body, header_values=resp_multi)
    except HTTPError as exc:
        try:
            status = int(exc.code)
            resp_headers, resp_multi = _collect_headers(exc.headers)
            body = _read_bounded_json(exc, max_bytes=max_response_bytes)
            return HttpResult(status=status, headers=resp_headers, body=body, header_values=resp_multi)
        finally:
            exc.close()
    except (URLError, HTTPException, TimeoutError, OSError) as exc:
        raise SmokeClientError(f"HTTP request failed for {method} {path}: {exc}") from exc


def _b64(data: bytes) -> str:
    return base64.b64encode(data).decode("ascii")


def _sha256_hex(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def _decode_hex_32(value: Any, label: str, result: HttpResult | None = None) -> bytes:
    _expect(
        isinstance(value, str)
        and len(value) == 64
        and all(ch in "0123456789abcdef" for ch in value),
        f"{label}: expected 64 lowercase hex characters",
        result,
    )
    return bytes.fromhex(value)


def _decode_canonical_b64(value: Any, label: str, result: HttpResult | None = None) -> bytes:
    _expect(isinstance(value, str) and bool(value), f"{label}: expected non-empty base64 string", result)
    try:
        decoded = base64.b64decode(value.encode("ascii"), validate=True)
    except (UnicodeEncodeError, ValueError) as exc:
        raise SmokeClientError(
            f"{label}: invalid base64 payload",
            status=result.status if result is not None else None,
            payload=result.body if result is not None else None,
        ) from exc
    _expect(
        base64.b64encode(decoded).decode("ascii") == value,
        f"{label}: base64 payload is not canonical",
        result,
    )
    return decoded


def ciphertext_leaf_hash(blob_sha256: bytes) -> bytes:
    """Compute RFC 9162 leaf hash `SHA-256(0x00 || blob_sha256)`."""
    if len(blob_sha256) != 32:
        raise ValueError("blob_sha256 must be 32 bytes")
    return hashlib.sha256(RFC9162_LEAF_PREFIX + blob_sha256).digest()


def _node_hash(left: bytes, right: bytes) -> bytes:
    if len(left) != 32 or len(right) != 32:
        raise ValueError("Merkle node inputs must be 32 bytes")
    return hashlib.sha256(RFC9162_NODE_PREFIX + left + right).digest()


def _largest_power_of_two_less_than(n: int) -> int:
    return 1 << ((n - 1).bit_length() - 1)


def merkle_root_hash(leaves: list[bytes]) -> bytes:
    """Compute RFC 9162 Merkle Tree Hash `MTH(leaves)`."""
    for leaf in leaves:
        if len(leaf) != 32:
            raise ValueError("Merkle leaves must be 32 bytes")
    n = len(leaves)
    if n == 0:
        return EMPTY_ROOT_HASH
    if n == 1:
        return leaves[0]
    k = _largest_power_of_two_less_than(n)
    return _node_hash(merkle_root_hash(leaves[:k]), merkle_root_hash(leaves[k:]))


def verify_consistency_proof(
    first_size: int,
    second_size: int,
    first_root: bytes,
    second_root: bytes,
    proof: list[bytes],
) -> bool:
    """Verify an RFC 9162 consistency proof between `(first_size, first_root)` and `(second_size, second_root)`."""
    if len(first_root) != 32 or len(second_root) != 32:
        return False
    if any(len(node) != 32 for node in proof):
        return False
    if first_size < 0 or second_size < 0 or first_size > second_size:
        return False
    if first_size == 0 and first_root != EMPTY_ROOT_HASH:
        return False
    if first_size == second_size:
        return len(proof) == 0 and first_root == second_root
    if first_size == 0:
        return len(proof) == 0
    if not proof:
        return False

    fn = first_size - 1
    sn = second_size - 1
    while (fn & 1) == 1:
        fn >>= 1
        sn >>= 1

    if (first_size & (first_size - 1)) == 0:
        fr = first_root
        sr = first_root
        rest = proof
    else:
        fr = proof[0]
        sr = proof[0]
        rest = proof[1:]

    for node in rest:
        if sn == 0:
            return False
        if (fn & 1) == 1 or fn == sn:
            fr = _node_hash(node, fr)
            sr = _node_hash(node, sr)
            while fn != 0 and (fn & 1) == 0:
                fn >>= 1
                sn >>= 1
        else:
            sr = _node_hash(sr, node)
        fn >>= 1
        sn >>= 1

    return sn == 0 and fr == first_root and sr == second_root


def _expect(condition: bool, message: str, result: HttpResult | None = None) -> None:
    if not condition:
        raise SmokeClientError(
            message,
            status=result.status if result is not None else None,
            payload=result.body if result is not None else None,
        )


def _header_list(result: HttpResult, name: str) -> tuple[str, ...]:
    if result.header_values:
        return result.header_values.get(name, ())
    val = result.headers.get(name)
    return (val,) if val is not None else ()


def _has_no_store(values: tuple[str, ...]) -> bool:
    for raw in values:
        quoted = False
        escaped = False
        start = 0
        for idx, ch in enumerate(raw):
            if escaped:
                escaped = False
                continue
            if ch == "\\" and quoted:
                escaped = True
            elif ch == '"':
                quoted = not quoted
            elif ch == "," and not quoted:
                if raw[start:idx].strip().lower() == "no-store":
                    return True
                start = idx + 1
        if not quoted and raw[start:].strip().lower() == "no-store":
            return True
    return False


def _assert_security_headers(result: HttpResult, label: str) -> None:
    cc_values = _header_list(result, "cache-control")
    _expect(
        _has_no_store(cc_values),
        f"{label}: expected Cache-Control: no-store",
        result,
    )
    cto_values = _header_list(result, "x-content-type-options")
    _expect(
        len(cto_values) == 1 and cto_values[0].strip().lower() == "nosniff",
        f"{label}: expected single X-Content-Type-Options: nosniff",
        result,
    )


def _assert_response_headers(result: HttpResult, expected_media_type: str, label: str) -> None:
    _assert_security_headers(result, label)
    ct_values = _header_list(result, "content-type")
    _expect(
        len(ct_values) == 1
        and ct_values[0].split(";", 1)[0].strip().lower() == expected_media_type.lower(),
        f"{label}: expected single Content-Type: {expected_media_type}",
        result,
    )


def _verify_envelope_blob(
    item: Any,
    expected_b64: str,
    expected_sha256: str,
    label: str,
    result: HttpResult,
) -> bytes:
    _expect(isinstance(item, dict), f"{label}: envelope must be a JSON object", result)
    blob_b64 = item.get("blob_b64")
    _expect(blob_b64 == expected_b64, f"{label}: returned blob_b64 does not match submitted payload", result)
    decoded = _decode_canonical_b64(blob_b64, label, result)
    computed_hex = _sha256_hex(decoded)
    digest_bytes = _decode_hex_32(item.get("blob_sha256"), f"{label}.blob_sha256", result)
    _expect(
        computed_hex == expected_sha256 and item.get("blob_sha256") == expected_sha256,
        f"{label}: blob_sha256 does not match decoded ciphertext",
        result,
    )
    return ciphertext_leaf_hash(digest_bytes)


def run_smoke(
    origin: str,
    *,
    timeout: float = DEFAULT_TIMEOUT_SECONDS,
    prefix: str | None = None,
) -> dict[str, Any]:
    """Run the full `mls-relay/0.1-draft` loopback lifecycle smoke test."""
    canonical_origin = validate_loopback_origin(origin)
    valid_timeout = _validate_timeout(timeout)
    run_id = prefix if prefix is not None else uuid.uuid4().hex[:10]
    kp_id = f"kp:{run_id}:bob-01"
    recipient_id = f"bob-{run_id}#02"
    group_id = f"grp:{run_id}:pq-room"

    kp_bytes = f"pq-keypackage-{run_id}".encode("utf-8")
    kp_blob_b64 = _b64(kp_bytes)
    kp_sha256 = _sha256_hex(kp_bytes)

    commit1_bytes = f"commit-0-to-1-{run_id}".encode("utf-8")
    commit1_blob_b64 = _b64(commit1_bytes)
    commit1_sha256 = _sha256_hex(commit1_bytes)

    welcome_bytes = f"welcome-bob-{run_id}".encode("utf-8")
    welcome_blob_b64 = _b64(welcome_bytes)
    welcome_sha256 = _sha256_hex(welcome_bytes)

    msg1_bytes = f"private-message-1-{run_id}".encode("utf-8")
    msg1_blob_b64 = _b64(msg1_bytes)
    msg1_sha256 = _sha256_hex(msg1_bytes)

    commit2_bytes = f"commit-1-to-2-{run_id}".encode("utf-8")
    commit2_blob_b64 = _b64(commit2_bytes)
    commit2_sha256 = _sha256_hex(commit2_bytes)

    # 1. GET /mls/v1/info
    info_res = http_json_request(canonical_origin, "GET", "/mls/v1/info", timeout=valid_timeout)
    _expect(info_res.status == 200, f"GET /mls/v1/info returned {info_res.status}", info_res)
    _assert_response_headers(info_res, "application/json", "GET /mls/v1/info")
    _expect(isinstance(info_res.body, dict), "info response must be a JSON object", info_res)
    _expect(info_res.body.get("profile") == PROFILE_ID, "unexpected relay profile", info_res)
    _expect(
        info_res.body.get("writes_enabled") is True,
        "relay writes_enabled must be true for smoke lifecycle",
        info_res,
    )
    suites = info_res.body.get("supported_ciphersuites")
    _expect(
        isinstance(suites, list) and PQ_CIPHERSUITE in suites,
        f"relay must advertise {PQ_CIPHERSUITE}",
        info_res,
    )

    # 2. POST /mls/v1/key-packages
    kp_res = http_json_request(
        canonical_origin,
        "POST",
        "/mls/v1/key-packages",
        payload={
            "kp_id": kp_id,
            "principal_id": recipient_id,
            "ciphersuite": PQ_CIPHERSUITE,
            "blob_b64": kp_blob_b64,
        },
        timeout=valid_timeout,
    )
    _expect(kp_res.status == 201, f"POST /mls/v1/key-packages returned {kp_res.status}", kp_res)
    _assert_response_headers(kp_res, "application/json", "POST /mls/v1/key-packages")
    _expect(
        isinstance(kp_res.body, dict)
        and kp_res.body.get("kp_id") == kp_id
        and kp_res.body.get("consumed") is False
        and kp_res.body.get("blob_b64") == kp_blob_b64
        and kp_res.body.get("blob_sha256") == kp_sha256,
        "key-package publish response mismatch",
        kp_res,
    )

    # 3. POST /mls/v1/key-packages/consume (first consume succeeds, second returns 404)
    consume1 = http_json_request(
        canonical_origin,
        "POST",
        "/mls/v1/key-packages/consume",
        payload={"principal_id": recipient_id},
        timeout=valid_timeout,
    )
    _expect(
        consume1.status == 200,
        f"first consume returned {consume1.status}",
        consume1,
    )
    _assert_response_headers(consume1, "application/json", "POST /mls/v1/key-packages/consume")
    _expect(
        isinstance(consume1.body, dict)
        and consume1.body.get("kp_id") == kp_id
        and consume1.body.get("consumed") is True
        and consume1.body.get("blob_b64") == kp_blob_b64
        and consume1.body.get("blob_sha256") == kp_sha256,
        "first consume did not return expected single-use KeyPackage",
        consume1,
    )
    _verify_envelope_blob(consume1.body, kp_blob_b64, kp_sha256, "consume1", consume1)

    consume2 = http_json_request(
        canonical_origin,
        "POST",
        "/mls/v1/key-packages/consume",
        payload={"principal_id": recipient_id},
        timeout=valid_timeout,
    )
    _expect(
        consume2.status == 404
        and isinstance(consume2.body, dict)
        and consume2.body.get("code") == "not_found",
        "second consume must fail with 404 not_found (single-use check)",
        consume2,
    )
    _assert_response_headers(consume2, "application/problem+json", "second consume")

    # 4. POST /mls/v1/groups
    grp_res = http_json_request(
        canonical_origin,
        "POST",
        "/mls/v1/groups",
        payload={"group_id": group_id, "ciphersuite": PQ_CIPHERSUITE},
        timeout=valid_timeout,
    )
    _expect(grp_res.status == 201, f"POST /mls/v1/groups returned {grp_res.status}", grp_res)
    _assert_response_headers(grp_res, "application/json", "POST /mls/v1/groups")
    _expect(
        isinstance(grp_res.body, dict)
        and grp_res.body.get("group_id") == group_id
        and grp_res.body.get("current_epoch") == 0,
        "create group response mismatch",
        grp_res,
    )

    # 5. POST /mls/v1/groups/{id}/commits (epoch 0 -> 1 with Welcome)
    commit1 = http_json_request(
        canonical_origin,
        "POST",
        f"/mls/v1/groups/{quote(group_id, safe='')}/commits",
        payload={
            "expected_epoch": 0,
            "commit_blob_b64": commit1_blob_b64,
            "welcomes": [
                {
                    "recipient_id": recipient_id,
                    "blob_b64": welcome_blob_b64,
                }
            ],
        },
        timeout=valid_timeout,
    )
    _expect(commit1.status == 201, f"commit 1 returned {commit1.status}", commit1)
    _assert_response_headers(commit1, "application/json", "POST commit 1")
    _expect(
        isinstance(commit1.body, dict)
        and commit1.body.get("previous_epoch") == 0
        and commit1.body.get("new_epoch") == 1
        and commit1.body.get("commit_sha256") == commit1_sha256
        and isinstance(commit1.body.get("commit_seq"), int)
        and isinstance(commit1.body.get("welcome_seqs"), list)
        and len(commit1.body["welcome_seqs"]) == 1,
        "commit 1 receipt mismatch",
        commit1,
    )
    commit1_seq = commit1.body["commit_seq"]
    welcome1_seq = commit1.body["welcome_seqs"][0]

    # Capture checkpoint at tree_size == 1
    cp1 = http_json_request(
        canonical_origin,
        "GET",
        f"/mls/v1/groups/{quote(group_id, safe='')}/checkpoint",
        timeout=valid_timeout,
    )
    _expect(cp1.status == 200, f"checkpoint 1 returned {cp1.status}", cp1)
    _assert_response_headers(cp1, "application/json", "GET checkpoint 1")
    _expect(
        isinstance(cp1.body, dict)
        and cp1.body.get("tree_size") == 1
        and isinstance(cp1.body.get("root_hash_hex"), str),
        "checkpoint 1 payload mismatch",
        cp1,
    )
    root1_bytes = _decode_hex_32(cp1.body["root_hash_hex"], "checkpoint 1 root_hash_hex", cp1)

    # 6. Competing Commit at stale epoch 0 -> 409 epoch_conflict
    conflict = http_json_request(
        canonical_origin,
        "POST",
        f"/mls/v1/groups/{quote(group_id, safe='')}/commits",
        payload={
            "expected_epoch": 0,
            "commit_blob_b64": _b64(f"competing-commit-{run_id}".encode("utf-8")),
        },
        timeout=valid_timeout,
    )
    _expect(
        conflict.status == 409
        and isinstance(conflict.body, dict)
        and conflict.body.get("code") == "epoch_conflict"
        and conflict.body.get("current_epoch") == 1,
        "competing commit must fail with 409 epoch_conflict (current_epoch=1)",
        conflict,
    )
    _assert_response_headers(conflict, "application/problem+json", "POST competing commit")

    # 7. POST /mls/v1/groups/{id}/messages at epoch 1
    msg1 = http_json_request(
        canonical_origin,
        "POST",
        f"/mls/v1/groups/{quote(group_id, safe='')}/messages",
        payload={
            "epoch": 1,
            "blob_b64": msg1_blob_b64,
        },
        timeout=valid_timeout,
    )
    _expect(msg1.status == 201, f"submit message returned {msg1.status}", msg1)
    _assert_response_headers(msg1, "application/json", "POST message")
    _expect(
        isinstance(msg1.body, dict)
        and msg1.body.get("kind") == "private_message"
        and msg1.body.get("epoch") == 1
        and isinstance(msg1.body.get("seq"), int),
        "private message response mismatch",
        msg1,
    )
    _verify_envelope_blob(msg1.body, msg1_blob_b64, msg1_sha256, "POST message", msg1)
    msg1_seq = msg1.body["seq"]

    # 8. Second Commit (epoch 1 -> 2) so consistency proof spans 1 -> 3 leaves
    commit2 = http_json_request(
        canonical_origin,
        "POST",
        f"/mls/v1/groups/{quote(group_id, safe='')}/commits",
        payload={
            "expected_epoch": 1,
            "commit_blob_b64": commit2_blob_b64,
        },
        timeout=valid_timeout,
    )
    _expect(commit2.status == 201, f"commit 2 returned {commit2.status}", commit2)
    _assert_response_headers(commit2, "application/json", "POST commit 2")
    _expect(
        isinstance(commit2.body, dict)
        and commit2.body.get("new_epoch") == 2
        and commit2.body.get("commit_sha256") == commit2_sha256
        and isinstance(commit2.body.get("commit_seq"), int),
        "commit 2 did not advance to epoch 2",
        commit2,
    )
    commit2_seq = commit2.body["commit_seq"]

    # 9. GET /mls/v1/groups/{id}/envelopes
    envs = http_json_request(
        canonical_origin,
        "GET",
        f"/mls/v1/groups/{quote(group_id, safe='')}/envelopes?after_seq=0&limit=50",
        timeout=valid_timeout,
    )
    _expect(envs.status == 200, f"fetch envelopes returned {envs.status}", envs)
    _assert_response_headers(envs, "application/json", "GET envelopes")
    _expect(
        isinstance(envs.body, dict)
        and isinstance(envs.body.get("envelopes"), list)
        and len(envs.body["envelopes"]) == 3,
        "expected 3 envelopes (commit, private_message, commit)",
        envs,
    )
    envelope_list = envs.body["envelopes"]
    expected_envelopes = [
        ("commit", 1, commit1_seq, commit1_blob_b64, commit1_sha256, "envelope 0 (commit 1)"),
        ("private_message", 1, msg1_seq, msg1_blob_b64, msg1_sha256, "envelope 1 (private_message)"),
        ("commit", 2, commit2_seq, commit2_blob_b64, commit2_sha256, "envelope 2 (commit 2)"),
    ]
    client_leaves: list[bytes] = []
    prev_seq = -1
    for item, (want_kind, want_epoch, want_seq, want_b64, want_sha, label) in zip(
        envelope_list, expected_envelopes, strict=True
    ):
        _expect(
            isinstance(item, dict)
            and item.get("group_id") == group_id
            and item.get("kind") == want_kind
            and item.get("epoch") == want_epoch
            and item.get("seq") == want_seq
            and want_seq > prev_seq,
            f"{label}: envelope metadata mismatch",
            envs,
        )
        prev_seq = want_seq
        client_leaves.append(_verify_envelope_blob(item, want_b64, want_sha, label, envs))
    _expect(
        root1_bytes == client_leaves[0],
        "checkpoint 1 root_hash_hex does not match commit 1 leaf hash",
        cp1,
    )
    recomputed_root3 = merkle_root_hash(client_leaves)

    # 10. GET /mls/v1/welcomes/{recipient}
    welcomes = http_json_request(
        canonical_origin,
        "GET",
        f"/mls/v1/welcomes/{quote(recipient_id, safe='')}?after_seq=0&limit=50",
        timeout=valid_timeout,
    )
    _expect(welcomes.status == 200, f"fetch welcomes returned {welcomes.status}", welcomes)
    _assert_response_headers(welcomes, "application/json", "GET welcomes")
    _expect(
        isinstance(welcomes.body, dict)
        and isinstance(welcomes.body.get("welcomes"), list)
        and len(welcomes.body["welcomes"]) == 1
        and welcomes.body["welcomes"][0].get("recipient_id") == recipient_id
        and welcomes.body["welcomes"][0].get("seq") == welcome1_seq
        and welcomes.body["welcomes"][0].get("group_id") == group_id
        and welcomes.body["welcomes"][0].get("kind") == "welcome",
        "expected 1 welcome for recipient",
        welcomes,
    )
    _verify_envelope_blob(
        welcomes.body["welcomes"][0], welcome_blob_b64, welcome_sha256, "welcome 0", welcomes
    )

    # 11. GET /mls/v1/groups/{id}/checkpoint?old_size=1 and verify RFC 9162 consistency proof
    cp3 = http_json_request(
        canonical_origin,
        "GET",
        f"/mls/v1/groups/{quote(group_id, safe='')}/checkpoint?old_size=1",
        timeout=valid_timeout,
    )
    _expect(cp3.status == 200, f"checkpoint 3 returned {cp3.status}", cp3)
    _assert_response_headers(cp3, "application/json", "GET checkpoint 3")
    _expect(
        isinstance(cp3.body, dict)
        and cp3.body.get("tree_size") == 3
        and cp3.body.get("consistency_from_size") == 1
        and isinstance(cp3.body.get("root_hash_hex"), str)
        and isinstance(cp3.body.get("consistency_proof_hex"), list),
        "checkpoint 3 payload mismatch",
        cp3,
    )
    root3_bytes = _decode_hex_32(cp3.body["root_hash_hex"], "checkpoint 3 root_hash_hex", cp3)
    _expect(
        root3_bytes == recomputed_root3,
        "relay root_hash_hex does not match client-recomputed RFC 9162 root",
        cp3,
    )
    proof_bytes = [
        _decode_hex_32(h, f"checkpoint 3 consistency_proof_hex[{idx}]", cp3)
        for idx, h in enumerate(cp3.body["consistency_proof_hex"])
    ]
    _expect(
        verify_consistency_proof(1, 3, root1_bytes, root3_bytes, proof_bytes),
        "RFC 9162 consistency proof failed verification",
        cp3,
    )

    return {
        "outcome": "ok",
        "profile": PROFILE_ID,
        "origin": canonical_origin,
        "group_id": group_id,
        "recipient_id": recipient_id,
        "tree_size": 3,
        "root_hash_hex": cp3.body["root_hash_hex"],
        "consistency_verified": True,
        "checks_passed": 11,
    }


def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(
        description="Zero-dependency loopback smoke client for AgentCiv mls-relay/0.1-draft."
    )
    parser.add_argument(
        "--origin",
        required=True,
        help="Loopback relay origin URL (for example http://127.0.0.1:8788)",
    )
    parser.add_argument(
        "--timeout",
        type=float,
        default=DEFAULT_TIMEOUT_SECONDS,
        help=f"Per-request timeout in seconds (default: {DEFAULT_TIMEOUT_SECONDS})",
    )
    parser.add_argument(
        "--prefix",
        default=None,
        help="Optional identifier prefix for deterministic runs",
    )
    return parser


def main(argv: list[str] | None = None) -> int:
    parser = build_parser()
    args = parser.parse_args(argv)
    try:
        summary = run_smoke(args.origin, timeout=args.timeout, prefix=args.prefix)
    except (ValueError, SmokeClientError) as exc:
        error_payload: dict[str, Any] = {"outcome": "error", "detail": str(exc)}
        if isinstance(exc, SmokeClientError) and exc.status is not None:
            error_payload["status"] = exc.status
        print(json.dumps(error_payload), file=sys.stderr)
        return 1

    print(json.dumps(summary, indent=2, sort_keys=True))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
