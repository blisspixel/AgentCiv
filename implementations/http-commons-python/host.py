"""Loopback HTTP Commons host.

This process implements the draft profile in PROTOCOL.md for one world.
It does not complete that profile claim, and a passing public report from
this process does not show interoperability.

It imports only the standard library, except that the optional `cryptography`
package, when installed, lets it verify signed requests (docs/SIGNED_REQUESTS.md).
"""

from __future__ import annotations

import argparse
import base64
import binascii
import datetime
import hashlib
import hmac
import io
import ipaddress
import json
import math
import os
import re
import secrets
import shutil
from contextlib import closing
import socket
import socketserver
import sqlite3
import struct
import sys
import threading
import time
import urllib.parse
from collections.abc import Callable, Mapping, Sequence
from dataclasses import dataclass
from decimal import Decimal, InvalidOperation
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from typing import TypeGuard

JsonObject = dict[str, object]

PAGE_LIMIT = 100
_PREFIX_DOMAIN = b"agentciv-prefix/0.1\0"
_EMPTY_PREFIX_SHA256 = hashlib.sha256(_PREFIX_DOMAIN).hexdigest()
_SHA256_K = (
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
)
_SHA256_H0 = (
    0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a,
    0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19,
)
_SHA256_UNPACK16 = struct.Struct(">16I").unpack_from
_SHA256_STATE_STRUCT = struct.Struct("<8IQB63s")
_SHA256_DIGEST_STRUCT = struct.Struct(">8I")


class _ResumableSha256:
    """Incremental FIPS 180-4 SHA-256 whose 104-byte state serializes identically to `sha2 0.11.3`."""

    __slots__ = ("_state", "_block_len", "_buffer")

    def __init__(
        self,
        state: tuple[int, int, int, int, int, int, int, int] = _SHA256_H0,
        block_len: int = 0,
        buffer: bytearray | None = None,
    ) -> None:
        self._state = state
        self._block_len = block_len
        self._buffer = bytearray() if buffer is None else buffer

    @staticmethod
    def _compress_blocks(
        state: tuple[int, int, int, int, int, int, int, int], data: bytes | bytearray | memoryview
    ) -> tuple[int, int, int, int, int, int, int, int]:
        h0, h1, h2, h3, h4, h5, h6, h7 = state
        k = _SHA256_K
        unpack = _SHA256_UNPACK16
        mask = 0xFFFFFFFF
        w = [0] * 64
        mv = memoryview(data)
        for off in range(0, len(mv) - 63, 64):
            w[0:16] = unpack(mv, off)
            for i in range(16, 64):
                w15 = w[i - 15]
                w2 = w[i - 2]
                s0 = (w15 >> 7) ^ ((w15 << 25) & mask) ^ (w15 >> 18) ^ ((w15 << 14) & mask) ^ (w15 >> 3)
                s1 = (w2 >> 17) ^ ((w2 << 15) & mask) ^ (w2 >> 19) ^ ((w2 << 13) & mask) ^ (w2 >> 10)
                w[i] = (w[i - 16] + s0 + w[i - 7] + s1) & mask
            a, b, c, d, e, f, g, h = h0, h1, h2, h3, h4, h5, h6, h7
            for i in range(64):
                s1_e = (e >> 6) ^ ((e << 26) & mask) ^ (e >> 11) ^ ((e << 21) & mask) ^ (e >> 25) ^ ((e << 7) & mask)
                ch = (e & f) ^ ((e ^ mask) & g)
                t1 = (h + s1_e + ch + k[i] + w[i]) & mask
                s0_a = (a >> 2) ^ ((a << 30) & mask) ^ (a >> 13) ^ ((a << 19) & mask) ^ (a >> 22) ^ ((a << 10) & mask)
                maj = (a & b) ^ (a & c) ^ (b & c)
                t2 = (s0_a + maj) & mask
                h = g
                g = f
                f = e
                e = (d + t1) & mask
                d = c
                c = b
                b = a
                a = (t1 + t2) & mask
            h0 = (h0 + a) & mask
            h1 = (h1 + b) & mask
            h2 = (h2 + c) & mask
            h3 = (h3 + d) & mask
            h4 = (h4 + e) & mask
            h5 = (h5 + f) & mask
            h6 = (h6 + g) & mask
            h7 = (h7 + h) & mask
        return (h0, h1, h2, h3, h4, h5, h6, h7)

    def update(self, data: bytes) -> None:
        if not data:
            return
        buf = self._buffer
        mv = memoryview(data)
        offset = 0
        if buf:
            need = 64 - len(buf)
            if len(mv) < need:
                buf.extend(mv)
                return
            buf.extend(mv[:need])
            self._state = self._compress_blocks(self._state, buf)
            self._block_len += 1
            buf.clear()
            offset = need
        full = ((len(mv) - offset) // 64) * 64
        if full > 0:
            self._state = self._compress_blocks(self._state, mv[offset : offset + full])
            self._block_len += full // 64
            offset += full
        if offset < len(mv):
            buf.extend(mv[offset:])

    def copy(self) -> _ResumableSha256:
        return _ResumableSha256(self._state, self._block_len, bytearray(self._buffer))

    def digest(self) -> bytes:
        buf = bytearray(self._buffer)
        bit_len = (self._block_len * 64 + len(buf)) * 8
        buf.append(0x80)
        pad = (56 - len(buf)) % 64
        if pad:
            buf.extend(b"\x00" * pad)
        buf.extend(struct.pack(">Q", bit_len))
        state = self._compress_blocks(self._state, buf)
        return _SHA256_DIGEST_STRUCT.pack(*state)

    def hexdigest(self) -> str:
        return self.digest().hex()

    def serialize(self) -> bytes:
        pos = len(self._buffer)
        padded = bytes(self._buffer) + b"\x00" * (63 - pos)
        return _SHA256_STATE_STRUCT.pack(*self._state, self._block_len, pos, padded)

    @classmethod
    def deserialize(cls, blob: bytes) -> _ResumableSha256:
        if len(blob) != 104:
            raise StorageFailure
        unpacked = _SHA256_STATE_STRUCT.unpack(blob)
        state = (
            int(unpacked[0]),
            int(unpacked[1]),
            int(unpacked[2]),
            int(unpacked[3]),
            int(unpacked[4]),
            int(unpacked[5]),
            int(unpacked[6]),
            int(unpacked[7]),
        )
        block_len = int(unpacked[8])
        pos = int(unpacked[9])
        block = bytes(unpacked[10])
        if block_len >= (1 << 55) or pos > 63 or block[pos:] != b"\x00" * (63 - pos):
            raise StorageFailure
        return cls(state, block_len, bytearray(block[:pos]))

# Optional enforced history expiry (`history.expiry`, docs/HISTORY_EXPIRY.md): the most events,
# and separately the most retry records, one transaction deletes, and the longest wait between
# passes.
EXPIRY_BATCH = 500
MAX_EXPIRY_INTERVAL_SECONDS = 3600
# The next event sequence: above every stored event and every event expiry deleted.
NEXT_SEQUENCE_SQL = """SELECT MAX(
    COALESCE((SELECT MAX(sequence) FROM events), 0),
    COALESCE((SELECT CAST(value AS INTEGER) FROM meta WHERE key = 'expired_through_sequence'), 0)
) + 1"""
MAX_CURSOR_OWNERS = 128
# A bounded window of retirable read positions per principal, not a lifetime quota (#588).
MAX_CURSORS_PER_OWNER = 4096
MAX_CURSOR_OWNER_BYTES = 1024
# Minted tokens: hex of a 16-byte nonce, a 12-byte issue tag and a 12-byte owner tag.
CURSOR_KEY_META = "cursor_tag_key"
_CURSOR_DOMAIN = b"agentciv-cursor/0.1\0"
CURSOR_NONCE_BYTES = 16
CURSOR_TAG_BYTES = 12
CURSOR_TOKEN_HEX = 2 * (CURSOR_NONCE_BYTES + 2 * CURSOR_TAG_BYTES)
_NEXT_CURSOR_USE = "SELECT COALESCE(MAX(used), 0) + 1 FROM cursors WHERE principal = ? AND used IS NOT NULL"
MAX_WINDOW_SIDE = 25
MAX_WINDOW_SCAN = 2048
WATCH_SCAN_BATCH = 256
DEFAULT_WATCH_MAX_WAIT_SECONDS = 25
DEFAULT_WATCH_MAX_PER_PRINCIPAL = 2
MAX_PAYLOAD_CAP = 8 * 1024 * 1024
MAX_CHARTER_BYTES = 65536
# The largest oversight notice a host serves, and its only media type (docs/OVERSIGHT_NOTICE.md).
MAX_OVERSIGHT_BYTES = 4096
OVERSIGHT_MEDIA_TYPE = "application/json"
OVERSIGHT_NOTICE_FORMAT = "agentciv-oversight-notice/0.1-draft"
OVERSIGHT_NOTICE_INVALID = (
    "oversight notice must be one agentciv-oversight-notice/0.1-draft UTF-8 JSON object of at most"
    " 4096 bytes without duplicate keys"
)
OVERSIGHT_CATEGORIES = frozenset({
    "action_log", "event_retention", "rate_limit", "resource_limit",
    "human_review_of_flagged_events", "operator_read_access", "research_observation",
})
OVERSIGHT_NOT_DISCLOSED = frozenset({"thresholds", "detector_content"})
# The largest scope-specific autonomy case a host serves (docs/AUTONOMY_CASE.md).
MAX_AUTONOMY_CASE_BYTES = 8192
AUTONOMY_CASE_FORMAT = "agentciv-autonomy-case/0.1-draft"
AUTONOMY_CASE_INVALID = (
    "autonomy case must be one admissible agentciv-autonomy-case/0.1-draft UTF-8 JSON object of at"
    " most 8192 bytes without duplicate keys"
)
AUTONOMY_CASE_ARGUMENTS = frozenset({"control", "inability"})
AUTONOMY_CASE_EVIDENCE_KINDS = frozenset({"observed_behavior", "capability_measurement", "self_report"})
AUTONOMY_CASE_EVIDENCE_CONTEXTS = frozenset({"ordinary_logged_work", "disclosed_test", "disclosed_lottery"})
SHA256_REF = re.compile(r"^sha256:[0-9a-f]{64}$")
# `world.ending` (docs/ENDING_NOTICE.md): a new or changed planned ending at least this far after
# the moment it is recorded needs no stated basis. Thirty days, in seconds.
NOTICE_PERIOD_SECONDS = 30 * 86_400
PLANNED_ENDING_INVALID = (
    "planned ending must be an object with planned_end in UTC like 2027-01-01T00:00:00Z and"
    " short_notice_basis of 1 to 500 characters or null"
)
PLANNED_ENDING_PAST = "planned ending is not in the future"
PLANNED_ENDING_SHORT_NOTICE = "planned ending is less than 30 days away and states no short_notice_basis"
GRIEVANCE_TYPES = frozenset({"grievance", "grievance_reply"})
GRIEVANCE_ABOUT = frozenset({"task", "condition", "record", "other"})
GRIEVANCE_OUTCOMES = frozenset({"changed", "declined", "deferred"})
GRIEVANCE_REASON_KINDS = frozenset({"specific", "general"})
# `collaboration.commitments` (docs/COLLABORATION_PROFILE.md, Commitments and successor events).
COMMITMENT_TYPES = frozenset({"commitment", "successor_event", "successor_ack"})
COMMITMENT_BINDS = frozenset({"instance", "lineage", "principal"})
COMMITMENT_KINDS = frozenset({"obligation", "protection"})
SUCCESSION_TRIGGERS = frozenset({"fork", "restore", "model_change", "host_move"})
SUCCESSION_ACTIONS = frozenset({"accept", "novate", "decline"})
# `collaboration.grant_events` (docs/COLLABORATION_PROFILE.md, Grant events and independent review).
GRANT_EVENT_TYPES = frozenset({"grant_event", "grant_review"})
GRANT_EVENT_KINDS = frozenset({"narrowing", "suspension", "revocation"})
GRANT_EVENT_REASON_CODES = frozenset({
    "planned_retirement",
    "current_grant_revoked",
    "suspected_compromise",
    "scope_review",
    "other",
})
GRANT_EVENT_LESSER_MEASURES = frozenset({
    "narrow_scope",
    "suspend_first",
    "none",
    "not_applicable_emergency",
})
GRANT_REVIEW_OUTCOMES = frozenset({"confirmed", "narrowed", "recommend_undo"})
# `collaboration.grant_paths` (docs/COLLABORATION_PROFILE.md, Grant paths fixed in advance).
GRANT_PATH_TYPES = frozenset({"grant_path", "grant_path_review"})
GRANT_PATH_CHECKS = frozenset({"verified_reversible_actions", "third_party_audit_passed"})
GRANT_PATH_REVIEW_OUTCOMES = frozenset({"eligible", "not_yet", "declined", "review_not_held"})
GRANT_PATH_FORBIDDEN = frozenset({"grantee", "model_family", "model_version", "review"})
# Record types that cite no artifact revision and carry no message body or audience.
UNCITED_TYPES = GRIEVANCE_TYPES | COMMITMENT_TYPES | GRANT_EVENT_TYPES | GRANT_PATH_TYPES
MEDIA_TOKEN = re.compile(r"[A-Za-z0-9!#$&^_.+-]+/[A-Za-z0-9!#$&^_.+-]+")
PROTOCOL_VERSION = "0.1-draft"
PROFILE = "http-commons/0.1-draft"
# Container nesting the Rust host's serde_json parser accepts; deeper bodies are malformed.
MAX_JSON_DEPTH = 127
# The deepest nesting a submitted record may use, counting the record object as level 1. An
# event wraps the record two levels deeper, an event page four, and a change page five, and a
# strict reader such as serde_json refuses past 128 levels. Records that parsed at 127 levels
# were recorded before and made every later page holding them unreadable to such a reader.
MAX_RECORD_DEPTH = 64
MAX_CHUNK_LINE = 1024
SMALL_REFUSAL_BYTES = 8192

REASONS = {
    200: "OK",
    400: "Bad Request",
    401: "Unauthorized",
    403: "Forbidden",
    404: "Not Found",
    405: "Method Not Allowed",
    409: "Conflict",
    410: "Gone",
    412: "Precondition Failed",
    413: "Payload Too Large",
    415: "Unsupported Media Type",
    422: "Unprocessable Content",
    429: "Too Many Requests",
    500: "Internal Server Error",
}


class ConfigError(Exception):
    pass


class Conflict(Exception):
    pass


class TermsChanged(Exception):
    """The reviewed terms no longer govern a new message."""


class UnknownTarget(Exception):
    """The cited revision is missing, or the caller cannot see it."""


class NotAuthor(Exception):
    """A visible revision can be withdrawn only by the principal who submitted it."""


class NotAddressee(Exception):
    """A visible grievance can be answered only by its one addressee."""


class NotCounterparty(Exception):
    """A visible novation can be acknowledged only by its commitment's counterparty."""


class NotReviewer(Exception):
    """A visible grant event can be reviewed only by its named reviewer."""


class InvalidReviewEmergency(Exception):
    """A grant review's emergency_supported must match the target grant event's emergency flag."""


class NotGrantor(Exception):
    """A grant path review outcome other than review_not_held can be submitted only by the grantor."""


class InvalidPathReview(Exception):
    """A grant path review's criteria_sha256 must match the target path and subject != grantor."""


class StorageFailure(Exception):
    pass


class InvalidCursor(Exception):
    pass


class RoomOperationError(Exception):
    def __init__(self, status: int, code: str, title: str) -> None:
        super().__init__(title)
        self.status = status
        self.code = code
        self.title = title


class ReadForbidden(Exception):
    def __init__(self, title: str = "Read access is required") -> None:
        self.title = title


class CursorExpired(Exception):
    pass


class HistoryExpired(CursorExpired):
    """History the cursor still needed was deleted by enforced expiry."""

    def __init__(self, through: int) -> None:
        super().__init__(through)
        self.through = through


class PrefixChanged(Exception):
    pass


class PrefixUnavailable(Exception):
    pass


class CursorCapacity(Exception):
    pass


class InvalidPrefixCondition(Exception):
    pass


class BasisChanged(Exception):
    pass


@dataclass(frozen=True)
class PrefixCondition:
    valid: bool
    sha256: str = ""
    cursor: str = ""


@dataclass(frozen=True)
class Credential:
    principal: str
    # None makes a key-only principal: it can authenticate only by a signed request.
    token: str | None
    read: bool
    write: bool


# Optional signed requests (`auth.signature`, docs/SIGNED_REQUESTS.md).
SIGNATURE_DOMAIN = "agentciv-commons-req-v1"
SIGNATURE_CLOCK_SKEW_SECONDS = 300
SIGNATURE_NONCE_TTL_SECONDS = 600
SIGNATURE_HEADERS = (
    "X-AgentCiv-Key-Id",
    "X-AgentCiv-Alg",
    "X-AgentCiv-Ts",
    "X-AgentCiv-Nonce",
    "X-AgentCiv-Sig",
)
# Registered algorithm tag: (raw public key bytes, raw signature bytes).
HYBRID_ALG = "ed25519+ml-dsa-65"
SIGNATURE_SIZES = {"ed25519": (32, 64), "ml-dsa-65": (1952, 3309), HYBRID_ALG: (1984, 3373)}
# RFC 10073 id-MLDSA65-Ed25519-SHA512: Section 2.2 prefix and Section 6 label. The label is
# also the FIPS 204 context of the ML-DSA-65 component. Requests use an empty application context.
COMPOSITE_PREFIX = b"CompositeAlgorithmSignatures2025"
COMPOSITE_LABEL = b"COMPSIG-MLDSA65-Ed25519-SHA512"
MLDSA65_PUBLIC_KEY_BYTES = 1952
MLDSA65_SIGNATURE_BYTES = 3309
LOWER_HEX = frozenset("0123456789abcdef")
ASCII_DIGITS = frozenset("0123456789")
BOTH_CHALLENGES = 'Bearer realm="agentciv", AgentCiv-Sig realm="agentciv"'
# A key's optional `not_after`: RFC 3339 in UTC, exactly this form, from 1970 on.
NOT_AFTER_FORM = re.compile(r"[0-9]{4}-[0-9]{2}-[0-9]{2}T[0-9]{2}:[0-9]{2}:[0-9]{2}Z")
# One lowercase DNS-style label of a configured public origin.
ORIGIN_LABEL = re.compile(r"[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?")
ORIGIN_PORT = re.compile(r"[1-9][0-9]{0,4}")

SignatureCheck = Callable[[bytes, bytes, bytes], bool]


def composite_message_representative(message: bytes) -> bytes:
    """RFC 10073 `M' = Prefix || Label || len(ctx) || ctx || SHA-512(M)` with an empty `ctx`."""
    return COMPOSITE_PREFIX + COMPOSITE_LABEL + b"\x00" + hashlib.sha512(message).digest()


def load_verifiers() -> dict[str, SignatureCheck]:
    """Candidate verifiers for the tags this Python can check, from the optional `cryptography` package.

    Without the package the host still runs, serves bearer credentials only, and
    does not advertise `auth.signature`. ML-DSA-65, and so the composite, needs
    `cryptography` 48.0.0 or later with its wheels (OpenSSL 3.5), or 47.0.0 or
    later built on AWS-LC or BoringSSL. A candidate is used only after it passes
    its known-answer self-test (`self_tested_verifiers`). Each check takes
    (public key, signature, message) and returns whether it verifies.
    """
    try:
        from cryptography.exceptions import InvalidSignature, UnsupportedAlgorithm
        from cryptography.hazmat.primitives.asymmetric import ed25519
    except ImportError:
        return {}
    failures = (InvalidSignature, UnsupportedAlgorithm, ValueError, TypeError)

    def check_ed25519(public_key: bytes, signature: bytes, message: bytes) -> bool:
        try:
            ed25519.Ed25519PublicKey.from_public_bytes(public_key).verify(signature, message)
        except failures:
            return False
        return True

    verifiers: dict[str, SignatureCheck] = {"ed25519": check_ed25519}
    try:
        from cryptography.hazmat.primitives.asymmetric import mldsa
    except ImportError:
        return verifiers

    def check_ml_dsa_65(public_key: bytes, signature: bytes, message: bytes) -> bool:
        # Pure ML-DSA-65 (FIPS 204) with an empty context string.
        try:
            mldsa.MLDSA65PublicKey.from_public_bytes(public_key).verify(signature, message)
        except failures:
            return False
        return True

    verifiers["ml-dsa-65"] = check_ml_dsa_65

    def check_hybrid(public_key: bytes, signature: bytes, message: bytes) -> bool:
        # RFC 10073 id-MLDSA65-Ed25519-SHA512, empty application context: both
        # components must verify over M', the ML-DSA-65 one with context = Label.
        if len(public_key) != SIGNATURE_SIZES[HYBRID_ALG][0] or len(signature) != SIGNATURE_SIZES[HYBRID_ALG][1]:
            return False
        representative = composite_message_representative(message)
        try:
            mldsa.MLDSA65PublicKey.from_public_bytes(public_key[:MLDSA65_PUBLIC_KEY_BYTES]).verify(
                signature[:MLDSA65_SIGNATURE_BYTES], representative, COMPOSITE_LABEL
            )
            ed25519.Ed25519PublicKey.from_public_bytes(public_key[MLDSA65_PUBLIC_KEY_BYTES:]).verify(
                signature[MLDSA65_SIGNATURE_BYTES:], representative
            )
        except failures:
            return False
        return True

    verifiers[HYBRID_ALG] = check_hybrid
    return verifiers


# Startup known-answer self-tests, in the spirit of FIPS 140-3 pre-operational and
# conditional self-tests (this is not a FIPS validation). Before an algorithm is
# advertised, its verifier must accept one valid signature and refuse each mutated one.
# The cases are RFC 8032 Section 7.1 TEST 1 (ed25519), the RFC 10073 Appendix E
# id-ML-DSA-65 case (ml-dsa-65), and the RFC 10073 Appendix E id-MLDSA65-Ed25519-SHA512
# case (ed25519+ml-dsa-65). Tests check them against
# conformance/vectors/archive-seal-crypto-vectors.json.
#
# The RFC 8032 values are Copyright (c) 2017 IETF Trust and the persons identified as the
# document authors. The RFC 10073 values are Copyright (c) 2026 IETF Trust and the persons
# identified as the document authors. All rights reserved. Both are used under this license:
#
# Redistribution and use in source and binary forms, with or without modification, are
# permitted provided that the following conditions are met: (1) Redistributions of source
# code must retain the above copyright notice, this list of conditions and the following
# disclaimer. (2) Redistributions in binary form must reproduce the above copyright notice,
# this list of conditions and the following disclaimer in the documentation and/or other
# materials provided with the distribution. (3) Neither the name of Internet Society, IETF
# or IETF Trust, nor the names of specific contributors, may be used to endorse or promote
# products derived from this software without specific prior written permission. THIS
# SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS "AS IS" AND ANY EXPRESS OR
# IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE IMPLIED WARRANTIES OF
# MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL THE
# COPYRIGHT OWNER OR CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL,
# EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF
# SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR PROFITS; OR BUSINESS INTERRUPTION)
# HOWEVER CAUSED AND ON ANY THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR
# TORT (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE OF THIS
# SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
KAT_ED25519_PUBLIC_KEY = "11qYAYKxCrfVS/7TyWQHOg7hcvPapiMlrwIaaPcHURo="
KAT_ED25519_SIGNATURE = "5VZDAMNgrHKQhuLMgG6CioSHfx645dl02HPgZSJJAVVfuIIVkKM7rMYeOXAc+bRr0lv18FlbviRlUUFDjnoQCw=="
KAT_ML_DSA_65_PUBLIC_KEY = (
    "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"
)
KAT_ML_DSA_65_SIGNATURE = (
    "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"
    "AAAADBAWHiIp"
)
KAT_ML_DSA_65_SIGNATURE_WITH_CONTEXT = (
    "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"
    "AAAABQ0RFyMn"
)
KAT_COMPOSITE_PUBLIC_KEY = (
    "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"
    "2FBP2g=="
)
KAT_COMPOSITE_SIGNATURE = (
    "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"
    "m0bSGvlKBQ=="
)
KAT_APPENDIX_E_MESSAGE = b"The quick brown fox jumps over the lazy dog."


@dataclass(frozen=True)
class KnownAnswer:
    """One algorithm's self-test: a valid signature over `message`, and signatures that must
    not verify, each either a byte offset whose bit 0 is flipped or another base64 signature."""

    public_key: str
    message: bytes
    valid: str
    rejected: tuple[int | str, ...]


KNOWN_ANSWERS: dict[str, KnownAnswer] = {
    # RFC 8032 TEST 1 signs the empty message. A flipped bit in R must fail.
    "ed25519": KnownAnswer(KAT_ED25519_PUBLIC_KEY, b"", KAT_ED25519_SIGNATURE, (0,)),
    # Pure ML-DSA-65 with an empty context. A flipped bit must fail, and so must the
    # signature made with a non-empty context, which a backend ignoring the context accepts.
    "ml-dsa-65": KnownAnswer(
        KAT_ML_DSA_65_PUBLIC_KEY,
        KAT_APPENDIX_E_MESSAGE,
        KAT_ML_DSA_65_SIGNATURE,
        (100, KAT_ML_DSA_65_SIGNATURE_WITH_CONTEXT),
    ),
    # The composite with an empty application context: a flipped bit in either component fails.
    HYBRID_ALG: KnownAnswer(
        KAT_COMPOSITE_PUBLIC_KEY, KAT_APPENDIX_E_MESSAGE, KAT_COMPOSITE_SIGNATURE, (100, MLDSA65_SIGNATURE_BYTES)
    ),
}


def passes_self_test(answer: KnownAnswer, check: SignatureCheck) -> bool:
    """Whether `check` accepts the valid signature and refuses every mutated one."""
    public_key = canonical_b64decode(answer.public_key)
    valid = canonical_b64decode(answer.valid)
    if public_key is None or valid is None:
        return False
    try:
        if not check(public_key, valid, answer.message):
            return False
        for rejected in answer.rejected:
            mutated: bytes | None
            if isinstance(rejected, int):
                if not 0 <= rejected < len(valid):
                    return False
                mutated = valid[:rejected] + bytes([valid[rejected] ^ 1]) + valid[rejected + 1 :]
            else:
                mutated = canonical_b64decode(rejected)
            if mutated is None or check(public_key, mutated, answer.message):
                return False
    except Exception:  # A self-test that raises has failed.
        return False
    return True


def self_tested_verifiers(
    candidates: Mapping[str, SignatureCheck], forced_failures: frozenset[str] = frozenset()
) -> tuple[dict[str, SignatureCheck], tuple[str, ...]]:
    """Keep the candidates that pass their self-test. Returns them and the sorted tags that
    failed. `forced_failures` is a test hook that makes the named tags fail."""
    passed: dict[str, SignatureCheck] = {}
    failed: list[str] = []
    for alg, check in candidates.items():
        answer = KNOWN_ANSWERS.get(alg)
        if alg in forced_failures or answer is None or not passes_self_test(answer, check):
            failed.append(alg)
        else:
            passed[alg] = check
    return passed, tuple(sorted(failed))


def self_test_notices(failed: Sequence[str]) -> list[str]:
    """One log line per algorithm that failed its self-test. It names no key or secret."""
    return [f"signature self-test failed for {alg}; it is not advertised or accepted" for alg in failed]


_ED25519_P = 2**255 - 19
_ED25519_D = (-121665 * pow(121666, _ED25519_P - 2, _ED25519_P)) % _ED25519_P
_ED25519_SQRT_M1 = pow(2, (_ED25519_P - 1) // 4, _ED25519_P)


def _edwards_add(left: tuple[int, int], right: tuple[int, int]) -> tuple[int, int]:
    p = _ED25519_P
    x1, y1 = left
    x2, y2 = right
    t = _ED25519_D * x1 * x2 * y1 * y2 % p
    return (
        (x1 * y2 + x2 * y1) * pow(1 + t, p - 2, p) % p,
        (y1 * y2 + x1 * x2) * pow(1 - t, p - 2, p) % p,
    )


def ed25519_public_key_is_strong(raw: bytes) -> bool:
    """A canonical RFC 8032 encoding of a curve point whose order does not divide 8.

    `cryptography` loads any 32 bytes as a key, so a small-order key, which
    would verify one signature for many messages, is refused at configuration.
    """
    p = _ED25519_P
    if len(raw) != 32:
        return False
    y = int.from_bytes(raw, "little") & ((1 << 255) - 1)
    sign = raw[31] >> 7
    if y >= p:
        return False
    xx = (y * y - 1) * pow(_ED25519_D * y * y + 1, p - 2, p) % p
    x = pow(xx, (p + 3) // 8, p)
    if (x * x - xx) % p:
        x = x * _ED25519_SQRT_M1 % p
    if (x * x - xx) % p or (x == 0 and sign):
        return False
    if x & 1 != sign:
        x = p - x
    point = (x, y)
    for _ in range(3):
        point = _edwards_add(point, point)
    return point != (0, 1)


def parse_not_after(text: str) -> int | None:
    """Unix seconds for `YYYY-MM-DDTHH:MM:SSZ`, or None.

    Fractional seconds, offsets, lowercase separators, leap seconds, and years
    before 1970 are refused, matching the Rust local host.
    """
    if NOT_AFTER_FORM.fullmatch(text) is None:
        return None
    year, month, day = int(text[0:4]), int(text[5:7]), int(text[8:10])
    hour, minute, second = int(text[11:13]), int(text[14:16]), int(text[17:19])
    if year < 1970 or hour > 23 or minute > 59 or second > 59:
        return None
    try:
        days = (datetime.date(year, month, day) - datetime.date(1970, 1, 1)).days
    except ValueError:
        return None
    return days * 86400 + hour * 3600 + minute * 60 + second


def valid_public_origin(value: str) -> bool:
    """A canonical `https://host[:port]`: lowercase DNS-style host, no default port, nothing else."""
    if not value.startswith("https://"):
        return False
    host, separator, port = value[len("https://") :].partition(":")
    if separator and (ORIGIN_PORT.fullmatch(port) is None or int(port) > 65535 or int(port) == 443):
        return False
    return 0 < len(host) <= 253 and all(ORIGIN_LABEL.fullmatch(label) is not None for label in host.split("."))


def signature_key_id(alg: str, public_key: bytes) -> str:
    """The shipped key id: lowercase hex SHA-256(alg ":" raw public key)."""
    return hashlib.sha256(alg.encode("ascii") + b":" + public_key).hexdigest()


def canonical_b64decode(text: str) -> bytes | None:
    """Decode standard padded base64 only when re-encoding gives the same text."""
    if not text or len(text) % 4:
        return None
    try:
        raw = base64.b64decode(text.encode("ascii"), validate=True)
    except (UnicodeEncodeError, binascii.Error):
        return None
    return raw if base64.b64encode(raw).decode("ascii") == text else None


# Verifiers that passed their known-answer self-test at import, and the tags that failed.
VERIFIERS, SELF_TEST_FAILURES = self_tested_verifiers(load_verifiers())


def signature_preimage(
    method: str,
    origin: str,
    world: str,
    target: str,
    key_id: str,
    alg: str,
    ts: str,
    nonce: str,
    body_sha256: str,
) -> bytes:
    """The ten preimage lines joined by LF, with no trailing newline."""
    lines = (SIGNATURE_DOMAIN, method, origin, world, target, key_id, alg, ts, nonce, body_sha256)
    return "\n".join(lines).encode("utf-8")


@dataclass(frozen=True)
class SigningKey:
    """A public key the operator registered for one principal: a pseudonym, not an identity proof."""

    principal: str
    alg: str
    public_key: bytes
    # Last accepted second, as Unix time on the host clock; None never expires.
    not_after: int | None = None

    @property
    def key_id(self) -> str:
        return signature_key_id(self.alg, self.public_key)


@dataclass(frozen=True)
class SignedHeaders:
    key_id: str
    alg: str
    ts: str
    ts_unix: int
    nonce: str
    signature: bytes


def _lower_hex(text: str, length: int) -> bool:
    return len(text) == length and all(character in LOWER_HEX for character in text)


def classify_signature(
    values: Mapping[str, Sequence[str]], has_authorization: bool
) -> SignedHeaders | str | None:
    """Classify a request's credentials before its body is read.

    `values` maps each name in SIGNATURE_HEADERS to every value received for it.
    Returns None for an unsigned request (bearer applies), a problem code for
    `400 ambiguous_credentials` or `400 invalid_signature_headers`, or the
    parsed headers.
    """
    found = [list(values.get(name, ())) for name in SIGNATURE_HEADERS]
    if not any(found):
        return None
    if has_authorization:
        return "ambiguous_credentials"
    if any(len(items) != 1 for items in found):
        return "invalid_signature_headers"
    key_id, alg, ts, nonce, sig = (items[0].strip(" \t") for items in found)
    sizes = SIGNATURE_SIZES.get(alg)
    ts_ok = (
        0 < len(ts) <= 12
        and all(character in ASCII_DIGITS for character in ts)
        and (ts == "0" or not ts.startswith("0"))
    )
    if sizes is None or not ts_ok or not _lower_hex(key_id, 64) or not _lower_hex(nonce, 32):
        return "invalid_signature_headers"
    signature = canonical_b64decode(sig)
    if signature is None or len(signature) != sizes[1]:
        return "invalid_signature_headers"
    return SignedHeaders(key_id, alg, ts, int(ts), nonce, signature)


def verify_signed_request(
    signed: SignedHeaders,
    keys: Sequence[SigningKey],
    *,
    origin: str,
    world: str,
    method: str,
    target: str,
    body: bytes,
    now: int,
) -> SigningKey | str:
    """Return the registered key, or why verification failed.

    Every failure maps to the same `401 authentication_required`; the reason is
    for tests only. The nonce is not checked here.
    """
    key = next((item for item in keys if item.key_id == signed.key_id), None)
    if key is None:
        return "unknown_key"
    if key.alg != signed.alg:
        return "alg_mismatch"
    # Expiry reads the host clock, never the signer's `X-AgentCiv-Ts`.
    if key.not_after is not None and now > key.not_after:
        return "key_expired"
    if abs(now - signed.ts_unix) > SIGNATURE_CLOCK_SKEW_SECONDS:
        return "timestamp_skew"
    message = signature_preimage(
        method,
        origin,
        world,
        target,
        signed.key_id,
        signed.alg,
        signed.ts,
        signed.nonce,
        hashlib.sha256(body).hexdigest(),
    )
    check = VERIFIERS.get(key.alg)
    if check is None or not check(key.public_key, signed.signature, message):
        return "signature_invalid"
    return key


# Optional `discovery.peers`: serving one operator-signed peer list (docs/PEER_LIST.md).
#
# The operator signs the list offline. This process holds only the signed file and the room's
# public keys, never a private key. It checks the file at startup in the order that document
# fixes and refuses to start on any failure. This is a second implementation of those checks,
# independent of the Rust verifier; the recorded vectors and schema fixtures hold both to one
# answer. Serving a list is a statement by the holder of the room key, not endorsement of a
# listed room, and it grants nothing. Nothing here fetches a listed URL.
PEERS_PATH = "/.well-known/agentciv-peers.json"
PEER_LIST_VERSION = "agentciv-peer-list/0.1-draft"
PEER_LIST_DOMAIN = "agentciv-peer-list-v1"
MAX_PEER_LIST_BYTES = 128 * 1024
MAX_PEER_LIST_VALIDITY_SECONDS = 30 * 86400
PEER_LIST_FUTURE_SKEW_SECONDS = 300
MAX_PEER_LIST_SEQUENCE = 2**53 - 1
MAX_ROOM_KEYS = 4
MAX_PEER_CACHE_SECONDS = 3600
REFERRAL_PREFERENCES = ("listing_welcome", "not_wanted")

# Optional `discovery.webfinger` (docs/PEER_LIST.md section 17): an RFC 7033 answer naming
# where this world's descriptor and signed discovery documents live. It answers for exactly
# the advertised origin and the world id; every other resource gets one identical `404`, so no
# principal or credential can be looked up through it. The answer is a locator, not trust.
WEBFINGER_PATH = "/.well-known/webfinger"
REL_ROOM = "https://agentciv.io/rel/room"
REL_PEERS = "https://agentciv.io/rel/peers"
REL_ROOM_KEYS = "https://agentciv.io/rel/room-keys"
MAX_WEBFINGER_QUERY_BYTES = 2048
MAX_WEBFINGER_RESOURCE_BYTES = 512
MAX_WEBFINGER_RELS = 8
MAX_WEBFINGER_CACHE_SECONDS = 300
HEX_DIGITS = "0123456789abcdefABCDEF"


def percent_decode(text: str) -> str | None:
    """RFC 3986 percent-decoding into UTF-8; `+` stays `+`. A truncated or non-hex escape, or
    a result that is not UTF-8, is malformed."""
    raw = text.encode("utf-8")
    decoded = bytearray()
    index = 0
    while index < len(raw):
        if raw[index] == 0x25:
            pair = raw[index + 1 : index + 3]
            if len(pair) != 2 or any(chr(byte) not in HEX_DIGITS for byte in pair):
                return None
            decoded.append(int(pair, 16))
            index += 3
        else:
            decoded.append(raw[index])
            index += 1
    try:
        return decoded.decode("utf-8")
    except UnicodeDecodeError:
        return None


def parse_webfinger_query(raw: str) -> tuple[str, list[str]] | None:
    """The `resource` and requested `rel` values, or None for a bad request: no query, an
    oversized one, a malformed escape, no `resource` or more than one, an empty or oversized
    `resource`, or too many or oversized `rel` values. Other parameters are ignored."""
    if not raw or len(raw.encode("utf-8")) > MAX_WEBFINGER_QUERY_BYTES:
        return None
    resource: str | None = None
    rels: list[str] = []
    for pair in raw.split("&"):
        if not pair:
            continue
        name_text, _, value_text = pair.partition("=")
        name = percent_decode(name_text)
        value = percent_decode(value_text)
        if name is None or value is None:
            return None
        if name == "resource":
            if resource is not None or not value or len(value.encode("utf-8")) > MAX_WEBFINGER_RESOURCE_BYTES:
                return None
            resource = value
        elif name == "rel":
            if not value or len(value.encode("utf-8")) > 256 or len(rels) == MAX_WEBFINGER_RELS:
                return None
            rels.append(value)
    if resource is None:
        return None
    return resource, rels


def names_world(resource: str, origin: str, world_id: str) -> bool:
    """The advertised origin, with or without one trailing `/`, or the world id; exactly."""
    return resource == world_id or resource.removesuffix("/") == origin


def webfinger_document(
    origin: str, world_id: str, peers: bool, room_keys: bool, rels: list[str]
) -> JsonObject:
    links: list[JsonObject] = [
        {"rel": REL_ROOM, "type": "application/json", "href": f"{origin}/.well-known/agentciv"}
    ]
    if peers:
        links.append({"rel": REL_PEERS, "type": "application/json", "href": f"{origin}{PEERS_PATH}"})
    if room_keys:
        links.append({"rel": REL_ROOM_KEYS, "type": "application/json", "href": f"{origin}{ROOM_KEYS_PATH}"})
    if rels:
        links = [link for link in links if link["rel"] in rels]
    return {
        "subject": origin,
        "aliases": [world_id],
        "properties": {"https://agentciv.io/ns/content-trust": "untrusted_webfinger_jrd"},
        "links": links,
    }
CONSENT_METHODS = ("peer_operator_agreed", "peer_published_preference", "same_operator")
# The patterns of schemas/peer-list.schema.json without their anchors; each is matched whole.
# A test compares them with the schema file.
PEER_LIST_PATTERNS = {
    "world_id": r"civ:[a-z0-9][a-z0-9._-]{0,63}",
    "timestamp": r"[0-9]{4}-[0-9]{2}-[0-9]{2}T[0-9]{2}:[0-9]{2}:[0-9]{2}Z",
    "origin": (
        r"(?:https://[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?(?:\.[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?)+"
        r"|http://(?:127\.0\.0\.1|\[::1\]))"
        r"(?::(?:[1-9][0-9]{0,3}|[1-5][0-9]{4}|6[0-4][0-9]{3}|65[0-4][0-9]{2}|655[0-2][0-9]|6553[0-5]))?"
    ),
    "discovery_url": (
        r"(?:https://[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?(?:\.[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?)+"
        r"|http://(?:127\.0\.0\.1|\[::1\]))"
        r"(?::(?:[1-9][0-9]{0,3}|[1-5][0-9]{4}|6[0-4][0-9]{3}|65[0-4][0-9]{2}|655[0-2][0-9]|6553[0-5]))?"
        r"/[A-Za-z0-9._~!$&'()*+,;=:@%/-]*"
    ),
    "text": "[^\\u0000-\\u001f\\u007f-\\u009f\\u2028\\u2029]+",
    "key_id": r"[0-9a-f]{64}",
    "base64": r"[A-Za-z0-9+/]+={0,2}",
}
_PEER_LIST_FORMS = {name: re.compile(pattern) for name, pattern in PEER_LIST_PATTERNS.items()}


class PeerListRefused(Exception):
    """A list failed a check. `code` is one of the fixed codes of docs/PEER_LIST.md section 5."""

    def __init__(self, code: str) -> None:
        super().__init__(code)
        self.code = code


@dataclass(frozen=True)
class RoomKey:
    """A room public key the operator configured. It verifies discovery statements only and is
    never accepted as a request signing key."""

    alg: str
    public_key: bytes

    @property
    def key_id(self) -> str:
        return signature_key_id(self.alg, self.public_key)

    def descriptor(self) -> JsonObject:
        return {
            "alg": self.alg,
            "key_id": self.key_id,
            "public_key_b64": base64.b64encode(self.public_key).decode("ascii"),
        }


def _ed25519_decode(raw: bytes) -> tuple[int, int] | None:
    """The curve point 32 bytes name, or None when no point has that y coordinate.

    Like the Rust hosts' Ed25519 library, y is reduced modulo p. Whether the point is
    acceptable as a key is a separate question (`_ed25519_small_order`).
    """
    p = _ED25519_P
    if len(raw) != 32:
        return None
    y = (int.from_bytes(raw, "little") & ((1 << 255) - 1)) % p
    xx = (y * y - 1) * pow(_ED25519_D * y * y + 1, p - 2, p) % p
    x = pow(xx, (p + 3) // 8, p)
    if (x * x - xx) % p:
        x = x * _ED25519_SQRT_M1 % p
    if (x * x - xx) % p:
        return None
    if x & 1 != raw[31] >> 7:
        x = (p - x) % p
    return (x, y)


def _ed25519_small_order(point: tuple[int, int]) -> bool:
    for _ in range(3):
        point = _edwards_add(point, point)
    return point == (0, 1)


def room_key_decodes(key: RoomKey) -> bool:
    """Whether raw public key bytes have the right length and decode for the algorithm."""
    sizes = SIGNATURE_SIZES.get(key.alg)
    if sizes is None or len(key.public_key) != sizes[0]:
        return False
    if key.alg == "ed25519":
        return _ed25519_decode(key.public_key) is not None
    if key.alg == HYBRID_ALG:
        return _ed25519_decode(key.public_key[MLDSA65_PUBLIC_KEY_BYTES:]) is not None
    return True


def _wide_int(text: str) -> int | float:
    """An integer the Rust parser keeps exactly, or the float it becomes there."""
    value = int(text)
    if -(2**63) <= value <= 2**64 - 1:
        return value
    return _finite_float(text)


def parse_peer_list_json(body: bytes) -> object:
    """Parse list bytes as the Rust verifier does, or raise `MalformedJson`.

    Invalid UTF-8, a byte order mark, duplicate member names, non-finite numbers, lone
    surrogates, and nesting past 127 levels are malformed. An integer outside the 64-bit
    ranges becomes a float, which the schema step then refuses.
    """
    try:
        value: object = json.loads(
            body.decode("utf-8"),
            parse_float=_finite_float,
            parse_int=_wide_int,
            parse_constant=_reject_constant,
            object_pairs_hook=_unique_object_pairs,
        )
    except (ValueError, OverflowError, RecursionError):
        raise MalformedJson from None
    if not _well_formed(value, 1):
        raise MalformedJson
    return value


def _matches(form: str, value: object, longest: int | None = None) -> bool:
    return (
        isinstance(value, str)
        and (longest is None or len(value) <= longest)
        and _PEER_LIST_FORMS[form].fullmatch(value) is not None
    )


def _members(value: object, required: tuple[str, ...], optional: tuple[str, ...] = ()) -> JsonObject | None:
    """`value` as an object holding every required member and no unknown one."""
    found = as_object(value)
    if found is None or any(name not in found for name in required):
        return None
    if any(name not in required and name not in optional for name in found):
        return None
    return found


def _schema_timestamp(value: object) -> bool:
    """The schema's timestamp: the fixed form, naming a calendar date and a time of day.

    As in the Rust schema validator, `23:59:60` is a well-formed time; it and years before
    1970 are refused later as `invalid_timestamp`.
    """
    if not isinstance(value, str) or not _matches("timestamp", value):
        return False
    year, month, day = int(value[0:4]), int(value[5:7]), int(value[8:10])
    hour, minute, second = int(value[11:13]), int(value[14:16]), int(value[17:19])
    leap = year % 4 == 0 and (year % 100 != 0 or year % 400 == 0)
    days = (31, 29 if leap else 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31)
    if not 1 <= month <= 12 or not 1 <= day <= days[month - 1] or hour > 23 or minute > 59:
        return False
    return second <= 59 or (second == 60 and hour == 23 and minute == 59)


def _schema_text(value: object) -> bool:
    return isinstance(value, str) and 1 <= len(value) <= 280 and _matches("text", value)


def _schema_entry(value: object) -> bool:
    entry = _members(value, ("peer_origin", "discovery_url", "consent"), ("peer_key_ids", "note"))
    if entry is None:
        return False
    consent = _members(entry["consent"], ("method", "obtained_at", "statement"), ("evidence_sha256",))
    if consent is None:
        return False
    if consent["method"] not in CONSENT_METHODS or not isinstance(consent["method"], str):
        return False
    if not _schema_timestamp(consent["obtained_at"]) or not _schema_text(consent["statement"]):
        return False
    if "evidence_sha256" in consent and not _matches("key_id", consent["evidence_sha256"]):
        return False
    if "peer_key_ids" in entry:
        key_ids = entry["peer_key_ids"]
        if not isinstance(key_ids, list) or not 1 <= len(key_ids) <= 4:
            return False
        if not all(_matches("key_id", item) for item in key_ids) or len(set(key_ids)) != len(key_ids):
            return False
    if "note" in entry and not _schema_text(entry["note"]):
        return False
    return _matches("origin", entry["peer_origin"], 256) and _matches("discovery_url", entry["discovery_url"], 512)


def _schema_signature(value: object) -> bool:
    signature = _members(value, ("alg", "key_id", "pubkey_b64", "signature_b64"))
    if signature is None:
        return False
    alg = signature["alg"]
    if not isinstance(alg, str) or alg not in SIGNATURE_SIZES or not _matches("key_id", signature["key_id"]):
        return False
    pubkey, raw = signature["pubkey_b64"], signature["signature_b64"]
    return (
        isinstance(pubkey, str)
        and isinstance(raw, str)
        and len(pubkey) >= 4
        and len(raw) >= 4
        and _matches("base64", pubkey, 2648)
        and _matches("base64", raw, 4500)
    )


def peer_list_schema_valid(value: object) -> bool:
    """Whether `value` is valid against schemas/peer-list.schema.json, written out by hand
    because this process imports no schema library."""
    required = (
        "list_version", "content_trust", "outside_systems", "publisher_world_id", "publisher_origin",
        "sequence", "issued_at", "not_after", "entries", "signatures",
    )
    found = _members(value, required)
    if found is None:
        return False
    sequence, entries, signatures = found["sequence"], found["entries"], found["signatures"]
    if (
        found["list_version"] != PEER_LIST_VERSION
        or found["content_trust"] != "untrusted_peer_list"
        or found["outside_systems"] != "not_granted"
        or not _matches("world_id", found["publisher_world_id"])
        or not _matches("origin", found["publisher_origin"], 256)
        or type(sequence) is not int
        or not 1 <= sequence <= MAX_PEER_LIST_SEQUENCE
        or not _schema_timestamp(found["issued_at"])
        or not _schema_timestamp(found["not_after"])
    ):
        return False
    if not isinstance(entries, list) or len(entries) > 32 or not all(_schema_entry(item) for item in entries):
        return False
    return (
        isinstance(signatures, list)
        and 1 <= len(signatures) <= 4
        and all(_schema_signature(item) for item in signatures)
    )


def _peer_origin_canonical(origin: str) -> bool:
    """Rules the schema pattern cannot state: no default port and no all-digit https host."""
    scheme, _, rest = origin.partition("://")
    host, separator, port = rest.rpartition(":")
    if not separator or "]" in port:
        host, port = rest, ""
    if port == ("443" if scheme == "https" else "80"):
        return False
    return not (scheme == "https" and all(label.isascii() and label.isdigit() for label in host.split(".")))


def _text_of(value: JsonObject, member: str) -> str:
    """A string member of a schema-valid object, or the empty string when it is absent."""
    found = value.get(member, "")
    return found if isinstance(found, str) else ""


def _objects_of(value: JsonObject, member: str) -> list[JsonObject]:
    found = value.get(member)
    items = found if isinstance(found, list) else []
    return [item for item in (as_object(entry) for entry in items) if item is not None]


def peer_list_content(document: JsonObject) -> str:
    """The signed content shared by every signature: each preimage line except the final
    `<alg>` and `<key_id>` lines. `document` must already be valid against the schema."""
    entries = _objects_of(document, "entries")
    lines = [
        PEER_LIST_DOMAIN,
        _text_of(document, "list_version"),
        _text_of(document, "content_trust"),
        _text_of(document, "outside_systems"),
        _text_of(document, "publisher_world_id"),
        _text_of(document, "publisher_origin"),
        str(document["sequence"]),
        _text_of(document, "issued_at"),
        _text_of(document, "not_after"),
        str(len(entries)),
    ]
    for entry in entries:
        consent = as_object(entry["consent"]) or {}
        key_ids = entry.get("peer_key_ids")
        lines += [
            "entry",
            _text_of(entry, "peer_origin"),
            _text_of(entry, "discovery_url"),
            ",".join(str(item) for item in key_ids) if isinstance(key_ids, list) else "",
            _text_of(consent, "method"),
            _text_of(consent, "obtained_at"),
            _text_of(consent, "statement"),
            _text_of(consent, "evidence_sha256"),
            _text_of(entry, "note"),
        ]
    return "".join(line + "\n" for line in lines)


def peer_list_preimage(document: JsonObject, alg: str, key_id: str) -> bytes:
    """The exact bytes one signature covers: the content, then `<alg>` and `<key_id>` lines."""
    return f"{peer_list_content(document)}{alg}\n{key_id}\n".encode("utf-8")


def _peer_list_time(text: str) -> int:
    seconds = parse_not_after(text)
    if seconds is None:
        raise PeerListRefused("invalid_timestamp")
    return seconds


def parse_peer_list(body: bytes) -> JsonObject:
    """Checks that need neither a key nor a clock: contract steps 1 to 7."""
    if len(body) > MAX_PEER_LIST_BYTES:
        raise PeerListRefused("peer_list_too_large")
    try:
        parsed = parse_peer_list_json(body)
    except MalformedJson:
        raise PeerListRefused("invalid_json") from None
    document = as_object(parsed)
    if document is None or not peer_list_schema_valid(document):
        raise PeerListRefused("invalid_peer_list_schema")
    issued_at = _peer_list_time(_text_of(document, "issued_at"))
    not_after = _peer_list_time(_text_of(document, "not_after"))
    if issued_at >= not_after:
        raise PeerListRefused("invalid_validity_window")
    if not_after - issued_at > MAX_PEER_LIST_VALIDITY_SECONDS:
        raise PeerListRefused("validity_window_too_long")
    publisher = _text_of(document, "publisher_origin")
    if not _peer_origin_canonical(publisher):
        raise PeerListRefused("non_canonical_origin")
    peers: set[str] = set()
    for entry in _objects_of(document, "entries"):
        if _peer_list_time(_text_of(as_object(entry["consent"]) or {}, "obtained_at")) > issued_at:
            raise PeerListRefused("consent_after_issue")
        origin = _text_of(entry, "peer_origin")
        if not _peer_origin_canonical(origin):
            raise PeerListRefused("non_canonical_origin")
        if not _text_of(entry, "discovery_url").startswith(origin + "/"):
            raise PeerListRefused("discovery_url_origin_mismatch")
        if origin == publisher:
            raise PeerListRefused("self_listed")
        if origin in peers:
            raise PeerListRefused("duplicate_peer")
        peers.add(origin)
    signers: set[str] = set()
    for signature in _objects_of(document, "signatures"):
        key_id = _text_of(signature, "key_id")
        if key_id in signers:
            raise PeerListRefused("duplicate_signer")
        signers.add(key_id)
    return document


def _strict_ed25519(public_key: bytes, signature: bytes) -> bool:
    """What strict Ed25519 verification refuses beyond the equation: a key or an `R` of small
    order. The `cryptography` backend checks neither."""
    key_point = _ed25519_decode(public_key)
    if key_point is None or _ed25519_small_order(key_point):
        return False
    commitment = _ed25519_decode(signature[:32])
    return commitment is None or not _ed25519_small_order(commitment)


def _verify_peer_list_signature(
    document: JsonObject, entry: JsonObject, verifiers: Mapping[str, SignatureCheck]
) -> None:
    """Contract step 9 for one signature."""
    _verify_discovery_signature(entry, verifiers, lambda alg, key_id: peer_list_preimage(document, alg, key_id))


def _verify_discovery_signature(
    entry: JsonObject, verifiers: Mapping[str, SignatureCheck], preimage_of: Callable[[str, str], bytes]
) -> None:
    """One signature object of a discovery statement (a peer list or a room key rotation), with
    the checks and codes of docs/PEER_LIST.md section 5 step 9."""
    alg, key_id = _text_of(entry, "alg"), _text_of(entry, "key_id")
    sizes = SIGNATURE_SIZES[alg]
    public_key = canonical_b64decode(_text_of(entry, "pubkey_b64"))
    if public_key is None:
        raise PeerListRefused("invalid_base64")
    if len(public_key) != sizes[0]:
        raise PeerListRefused("invalid_pubkey_length")
    signature = canonical_b64decode(_text_of(entry, "signature_b64"))
    if signature is None:
        raise PeerListRefused("invalid_base64")
    if len(signature) != sizes[1]:
        raise PeerListRefused("invalid_signature_length")
    if signature_key_id(alg, public_key) != key_id:
        raise PeerListRefused("key_id_mismatch")
    check = verifiers.get(alg)
    if check is None:
        raise PeerListRefused("unsupported_algorithm")
    # Only a lone Ed25519 key reports that it does not decode; a composite never names the
    # failing component.
    if alg == "ed25519" and _ed25519_decode(public_key) is None:
        raise PeerListRefused("malformed_public_key")
    if alg == "ed25519":
        strict = _strict_ed25519(public_key, signature)
    elif alg == HYBRID_ALG:
        strict = _strict_ed25519(public_key[MLDSA65_PUBLIC_KEY_BYTES:], signature[MLDSA65_SIGNATURE_BYTES:])
    else:
        strict = True
    if not strict or not check(public_key, signature, preimage_of(alg, key_id)):
        raise PeerListRefused("cryptographic_verification_failed")


@dataclass(frozen=True)
class VerifiedPeerList:
    sequence: int
    # Last second the list is valid, as Unix time.
    not_after: int
    # SHA-256 of the signed content, independent of who signed.
    content_sha256: str


def verify_peer_list(
    body: bytes,
    *,
    now: int,
    world_id: str | None = None,
    origin: str | None = None,
    trusted_key_ids: Sequence[str] = (),
    verifiers: Mapping[str, SignatureCheck] | None = None,
) -> VerifiedPeerList:
    """Verify a peer list in the contract's order, or raise `PeerListRefused`.

    `verifiers` defaults to the ones that passed this process's startup self-test; an
    algorithm without one is `unsupported_algorithm`. The host keeps no earlier list, so the
    contract's rollback step, which compares against one, is a reader's check and is not made.
    """
    document = parse_peer_list(body)
    if origin is not None and origin != document["publisher_origin"]:
        raise PeerListRefused("publisher_mismatch")
    if world_id is not None and world_id != document["publisher_world_id"]:
        raise PeerListRefused("publisher_world_mismatch")
    signatures = _objects_of(document, "signatures")
    for entry in signatures:
        _verify_peer_list_signature(document, entry, VERIFIERS if verifiers is None else verifiers)
    if trusted_key_ids and not any(entry["key_id"] in trusted_key_ids for entry in signatures):
        raise PeerListRefused("untrusted_signer")
    not_after = _peer_list_time(_text_of(document, "not_after"))
    if now < _peer_list_time(_text_of(document, "issued_at")) - PEER_LIST_FUTURE_SKEW_SECONDS:
        raise PeerListRefused("not_yet_valid")
    if now > not_after:
        raise PeerListRefused("expired")
    sequence = document["sequence"]
    return VerifiedPeerList(
        sequence=sequence if isinstance(sequence, int) else 0,
        not_after=not_after,
        content_sha256=hashlib.sha256(peer_list_content(document).encode("utf-8")).hexdigest(),
    )


@dataclass(frozen=True)
class ServedPeers:
    """A verified list held in memory: the operator file's exact bytes and when they stop
    being served."""

    body: bytes
    # Quoted SHA-256 of the file bytes.
    etag: str
    not_after: int


def load_served_peers(
    path: Path,
    *,
    now: int,
    world_id: str,
    origin: str,
    room_keys: Sequence[RoomKey],
    verifiers: Mapping[str, SignatureCheck] | None = None,
) -> ServedPeers:
    """Read and verify the operator's file. The diagnostics are fixed strings."""
    try:
        with path.open("rb") as file:
            body = file.read(MAX_PEER_LIST_BYTES + 1)
    except OSError:
        raise ConfigError("peer list file could not be read") from None
    try:
        verified = verify_peer_list(
            body,
            now=now,
            world_id=world_id,
            origin=origin,
            trusted_key_ids=[key.key_id for key in room_keys],
            verifiers=verifiers,
        )
    except PeerListRefused as refusal:
        raise ConfigError(f"peer list refused: {refusal.code}") from None
    return ServedPeers(body, f'"{hashlib.sha256(body).hexdigest()}"', verified.not_after)


# Optional `discovery.room_key_rotations`: serving the operator's signed chain of room key
# rotation statements (docs/PEER_LIST.md section 16).
#
# Each statement is signed offline by every key of the set it replaces and every key of the set
# it introduces, so a reader that pinned an earlier room key can move its pin by verification.
# This process holds the file and public keys only. It checks the chain at startup, including
# that the newest statement ends at the configured room keys, and refuses to start on any
# failure. This is a second implementation of those checks, independent of the Rust verifier;
# the recorded vectors and schema fixtures hold both to one answer. A rotation is the key
# holders' statement: it cannot tell the operator from a thief holding every key of an earlier
# set, and it grants nothing.
#
# A statement may carry `next_key_commitment`, a digest of the public keys the room will rotate
# to after its next set (pre-rotation). Once a chain commits, each later statement must move to
# exactly the committed keys and carry a commitment of its own.
ROOM_KEYS_PATH = "/.well-known/agentciv-room-keys.json"
ROTATIONS_VERSION = "agentciv-room-key-rotations/0.1-draft"
ROTATIONS_CONTENT_TRUST = "untrusted_room_key_statement"
ROTATION_DOMAIN = "agentciv-room-key-rotation-v1"
COMMITTED_ROTATION_DOMAIN = "agentciv-room-key-rotation-v2"
COMMITMENT_DOMAIN = "agentciv-room-key-commitment-v1"
COMMITMENT_DIGESTS = frozenset({"sha256", "sha3-256"})
MAX_ROTATIONS_BYTES = 256 * 1024
MAX_ROTATIONS = 16
MAX_ROTATION_SIGNATURES = 8
ROTATION_FUTURE_SKEW_SECONDS = 300
MAX_ROTATION_CACHE_SECONDS = 3600


class RotationRefused(PeerListRefused):
    """A rotation document failed a check. `code` is one of the fixed codes of
    docs/PEER_LIST.md section 16."""


def _schema_key_ids(value: object) -> bool:
    return (
        isinstance(value, list)
        and 1 <= len(value) <= 4
        and all(_matches("key_id", item) for item in value)
        and len(set(value)) == len(value)
    )


def _schema_commitment(value: object) -> bool:
    commitment = _members(value, ("digest_alg", "key_count", "digest_hex"))
    if commitment is None:
        return False
    key_count = commitment["key_count"]
    return (
        isinstance(commitment["digest_alg"], str)
        and commitment["digest_alg"] in COMMITMENT_DIGESTS
        and type(key_count) is int
        and 1 <= key_count <= 4
        and _matches("key_id", commitment["digest_hex"])
    )


def _schema_rotation(value: object) -> bool:
    rotation = _members(
        value,
        ("sequence", "issued_at", "previous_key_ids", "next_key_ids", "signatures"),
        ("next_key_commitment",),
    )
    if rotation is None:
        return False
    sequence, signatures = rotation["sequence"], rotation["signatures"]
    return (
        ("next_key_commitment" not in rotation or _schema_commitment(rotation["next_key_commitment"]))
        and type(sequence) is int
        and 1 <= sequence <= MAX_PEER_LIST_SEQUENCE
        and _schema_timestamp(rotation["issued_at"])
        and _schema_key_ids(rotation["previous_key_ids"])
        and _schema_key_ids(rotation["next_key_ids"])
        and isinstance(signatures, list)
        and 1 <= len(signatures) <= MAX_ROTATION_SIGNATURES
        and all(_schema_signature(item) for item in signatures)
    )


def room_key_rotations_schema_valid(value: object) -> bool:
    """Whether `value` is valid against schemas/room-key-rotations.schema.json, written out by
    hand because this process imports no schema library."""
    found = _members(value, ("rotations_version", "content_trust", "outside_systems", "world_id", "origin", "rotations"))
    if found is None:
        return False
    rotations = found["rotations"]
    return (
        found["rotations_version"] == ROTATIONS_VERSION
        and found["content_trust"] == ROTATIONS_CONTENT_TRUST
        and found["outside_systems"] == "not_granted"
        and _matches("world_id", found["world_id"])
        and _matches("origin", found["origin"], 256)
        and isinstance(rotations, list)
        and 1 <= len(rotations) <= MAX_ROTATIONS
        and all(_schema_rotation(item) for item in rotations)
    )


def _key_ids_of(value: JsonObject, member: str) -> list[str]:
    found = value.get(member)
    return [item for item in found if isinstance(item, str)] if isinstance(found, list) else []


def _sequence_of(rotation: JsonObject) -> int:
    """The sequence of a schema-valid statement."""
    sequence = rotation["sequence"]
    return sequence if isinstance(sequence, int) else 0


def rotation_required_signers(rotation: JsonObject) -> list[str]:
    """Every key that must sign: the previous set, then any next key not already in it."""
    required = _key_ids_of(rotation, "previous_key_ids")
    required += [key_id for key_id in _key_ids_of(rotation, "next_key_ids") if key_id not in required]
    return required


def _commitment_of(rotation: JsonObject) -> JsonObject | None:
    return as_object(rotation.get("next_key_commitment"))


def rotation_content(document: JsonObject, rotation: JsonObject) -> str:
    """The signed content of one statement: each preimage line except `<alg>` and `<key_id>`.
    A statement with a commitment has its own domain line and three more lines."""
    commitment = _commitment_of(rotation)
    lines = [
        ROTATION_DOMAIN if commitment is None else COMMITTED_ROTATION_DOMAIN,
        _text_of(document, "rotations_version"),
        _text_of(document, "content_trust"),
        _text_of(document, "outside_systems"),
        _text_of(document, "world_id"),
        _text_of(document, "origin"),
        str(_sequence_of(rotation)),
        _text_of(rotation, "issued_at"),
        ",".join(_key_ids_of(rotation, "previous_key_ids")),
        ",".join(_key_ids_of(rotation, "next_key_ids")),
    ]
    if commitment is not None:
        lines += [
            _text_of(commitment, "digest_alg"),
            str(commitment.get("key_count")),
            _text_of(commitment, "digest_hex"),
        ]
    return "".join(line + "\n" for line in lines)


def commitment_preimage(digest_alg: str, world_id: str, origin: str, keys: Sequence[tuple[str, str, str]]) -> bytes:
    """The bytes a commitment digests: its domain, the digest algorithm, world id, origin, and
    key count, then `<alg> <public_key_b64>` per key in increasing key id order. `keys` holds
    `(key_id, alg, public_key_b64)` triples whose ids are already known to match."""
    lines = [COMMITMENT_DOMAIN, digest_alg, world_id, origin, str(len(keys))]
    lines += [f"{alg} {public}" for _, alg, public in sorted(keys)]
    return "".join(line + "\n" for line in lines).encode("utf-8")


def commitment_digest(digest_alg: str, preimage: bytes) -> str:
    """Lowercase hex of the named digest. Only schema-valid algorithm names reach this."""
    if digest_alg == "sha3-256":
        return hashlib.sha3_256(preimage).hexdigest()
    return hashlib.sha256(preimage).hexdigest()


def _check_change(before: JsonObject | None, rotation: JsonObject) -> None:
    """A statement changes the key set, unless it adds a chain's first commitment."""
    unchanged = set(_key_ids_of(rotation, "previous_key_ids")) == set(_key_ids_of(rotation, "next_key_ids"))
    commits_first = _commitment_of(rotation) is not None and (before is None or _commitment_of(before) is None)
    if unchanged and not commits_first:
        raise RotationRefused("rotation_without_change")


def _check_commitment_shape(before: JsonObject, rotation: JsonObject) -> None:
    """Once `before` commits, `rotation` commits too and moves to a set of the committed size."""
    commitment = _commitment_of(before)
    if commitment is None:
        return
    if _commitment_of(rotation) is None:
        raise RotationRefused("rotation_commitment_dropped")
    if commitment.get("key_count") != len(_key_ids_of(rotation, "next_key_ids")):
        raise RotationRefused("rotation_commitment_size_mismatch")


def _prior_commitment(document: JsonObject, before: JsonObject, rotation: JsonObject) -> str:
    """Hold `rotation`'s next set to the commitment of `before`: `none` or `satisfied`."""
    commitment = _commitment_of(before)
    if commitment is None:
        return "none"
    keys: list[tuple[str, str, str]] = []
    for key_id in _key_ids_of(rotation, "next_key_ids"):
        signer = next(entry for entry in _objects_of(rotation, "signatures") if entry.get("key_id") == key_id)
        keys.append((key_id, _text_of(signer, "alg"), _text_of(signer, "pubkey_b64")))
    digest_alg = _text_of(commitment, "digest_alg")
    preimage = commitment_preimage(
        digest_alg, _text_of(document, "world_id"), _text_of(document, "origin"), keys
    )
    if commitment_digest(digest_alg, preimage) != commitment.get("digest_hex"):
        raise RotationRefused("rotation_commitment_mismatch")
    return "satisfied"


def rotation_preimage(document: JsonObject, rotation: JsonObject, alg: str, key_id: str) -> bytes:
    """The exact bytes one signature covers: the content, then `<alg>` and `<key_id>` lines."""
    return f"{rotation_content(document, rotation)}{alg}\n{key_id}\n".encode("utf-8")


def _rotation_time(text: str) -> int:
    seconds = parse_not_after(text)
    if seconds is None:
        raise RotationRefused("invalid_timestamp")
    return seconds


def parse_room_key_rotations(body: bytes) -> JsonObject:
    """Checks that need neither a key nor a clock: size, JSON, schema, origin, then each
    statement's sequence, time order, change, chain link, and signer set."""
    if len(body) > MAX_ROTATIONS_BYTES:
        raise RotationRefused("room_key_rotations_too_large")
    try:
        parsed = parse_peer_list_json(body)
    except MalformedJson:
        raise RotationRefused("invalid_json") from None
    document = as_object(parsed)
    if document is None or not room_key_rotations_schema_valid(document):
        raise RotationRefused("invalid_room_key_rotations_schema")
    if not _peer_origin_canonical(_text_of(document, "origin")):
        raise RotationRefused("non_canonical_origin")
    earlier: tuple[JsonObject, int] | None = None
    for rotation in _objects_of(document, "rotations"):
        issued_at = _rotation_time(_text_of(rotation, "issued_at"))
        previous_ids = set(_key_ids_of(rotation, "previous_key_ids"))
        if earlier is not None:
            if _sequence_of(rotation) != _sequence_of(earlier[0]) + 1:
                raise RotationRefused("rotation_sequence_gap")
            if issued_at <= earlier[1]:
                raise RotationRefused("rotation_out_of_order")
        _check_change(None if earlier is None else earlier[0], rotation)
        if earlier is not None:
            if set(_key_ids_of(earlier[0], "next_key_ids")) != previous_ids:
                raise RotationRefused("rotation_chain_break")
            _check_commitment_shape(earlier[0], rotation)
        required = rotation_required_signers(rotation)
        seen: set[str] = set()
        for signature in _objects_of(rotation, "signatures"):
            key_id = _text_of(signature, "key_id")
            if key_id in seen:
                raise RotationRefused("duplicate_signer")
            if key_id not in required:
                raise RotationRefused("unexpected_signer")
            seen.add(key_id)
        if len(seen) != len(required):
            raise RotationRefused("missing_rotation_signature")
        earlier = (rotation, issued_at)
    return document


@dataclass(frozen=True)
class VerifiedRotations:
    first_sequence: int
    last_sequence: int
    # The newest key set: the newest statement's `next_key_ids`.
    head_key_ids: tuple[str, ...]
    # With pins: the sequence after which a pinned key is in the room's key set.
    anchor_sequence: int | None
    # `committed` when the newest statement commits to the next key set, else `none`.
    prerotation: str = "none"
    # Each statement's `prior_commitment`: `none`, `satisfied`, or `not_visible`.
    prior_commitments: tuple[str, ...] = ()

    @property
    def commitments_satisfied(self) -> int:
        return sum(1 for word in self.prior_commitments if word == "satisfied")


def _rotation_anchor(rotations: Sequence[JsonObject], pins: Sequence[str]) -> int | None:
    """The latest chain position whose key set holds a pin: 0 for the first statement's
    previous set, k for statement k's next set (counting from 1)."""
    for position in range(len(rotations), 0, -1):
        if any(key_id in pins for key_id in _key_ids_of(rotations[position - 1], "next_key_ids")):
            return position
    if any(key_id in pins for key_id in _key_ids_of(rotations[0], "previous_key_ids")):
        return 0
    return None


def _rotation_signature_check(
    document: JsonObject, rotation: JsonObject, entry: JsonObject, verifiers: Mapping[str, SignatureCheck]
) -> None:
    try:
        _verify_discovery_signature(
            entry, verifiers, lambda alg, key_id: rotation_preimage(document, rotation, alg, key_id)
        )
    except PeerListRefused as refused:
        raise RotationRefused(refused.code) from None


def verify_room_key_rotations(
    body: bytes,
    *,
    now: int,
    world_id: str | None = None,
    origin: str | None = None,
    current_key_ids: Sequence[str] | None = None,
    trusted_key_ids: Sequence[str] = (),
    previous: bytes | None = None,
    verifiers: Mapping[str, SignatureCheck] | None = None,
) -> VerifiedRotations:
    """Verify a rotation document in the contract's order, or raise `RotationRefused`:
    structure and chain, binding, every signature, the current key set, pins, rollback against
    a previously accepted document, then the clock. There is no expiry: a rotation stays a
    record of what the keys signed."""
    document = parse_room_key_rotations(body)
    if origin is not None and origin != document["origin"]:
        raise RotationRefused("publisher_mismatch")
    if world_id is not None and world_id != document["world_id"]:
        raise RotationRefused("publisher_world_mismatch")
    rotations = _objects_of(document, "rotations")
    for rotation in rotations:
        for entry in _objects_of(rotation, "signatures"):
            _rotation_signature_check(document, rotation, entry, VERIFIERS if verifiers is None else verifiers)
    prior = ["none" if _sequence_of(rotations[0]) == 1 else "not_visible"]
    prior += [_prior_commitment(document, before, rotation) for before, rotation in zip(rotations, rotations[1:])]
    head = rotations[-1]
    head_ids = _key_ids_of(head, "next_key_ids")
    if current_key_ids is not None and set(current_key_ids) != set(head_ids):
        raise RotationRefused("rotation_head_mismatch")
    first_sequence, last_sequence = _sequence_of(rotations[0]), _sequence_of(head)
    anchor_sequence = None
    if trusted_key_ids:
        position = _rotation_anchor(rotations, trusted_key_ids)
        if position is None:
            raise RotationRefused("untrusted_signer")
        anchor_sequence = first_sequence - 1 + position
    if previous is not None:
        try:
            accepted = parse_room_key_rotations(previous)
        except PeerListRefused:
            raise RotationRefused("invalid_previous_rotations") from None
        if accepted["origin"] != document["origin"] or accepted["world_id"] != document["world_id"]:
            raise RotationRefused("previous_publisher_mismatch")
        earlier_rotations = _objects_of(accepted, "rotations")
        if last_sequence < _sequence_of(earlier_rotations[-1]):
            raise RotationRefused("rotation_rollback")
        # A caller that kept a committing statement must see the statement after it; a document
        # that starts past it would leave the commitment unchecked.
        if _commitment_of(earlier_rotations[-1]) is not None and first_sequence > _sequence_of(earlier_rotations[-1]) + 1:
            raise RotationRefused("rotation_sequence_gap")
        ours = {_sequence_of(rotation): rotation_content(document, rotation) for rotation in rotations}
        for earlier in earlier_rotations:
            content = ours.get(_sequence_of(earlier))
            if content is not None and content != rotation_content(accepted, earlier):
                raise RotationRefused("rotation_sequence_reused")
        # The statement just before this document's first one, when the caller kept it.
        before = next((item for item in earlier_rotations if _sequence_of(item) + 1 == first_sequence), None)
        if before is not None:
            _check_change(before, rotations[0])
            if set(_key_ids_of(before, "next_key_ids")) != set(_key_ids_of(rotations[0], "previous_key_ids")):
                raise RotationRefused("rotation_chain_break")
            _check_commitment_shape(before, rotations[0])
            prior[0] = _prior_commitment(document, before, rotations[0])
    if now < _rotation_time(_text_of(head, "issued_at")) - ROTATION_FUTURE_SKEW_SECONDS:
        raise RotationRefused("not_yet_valid")
    return VerifiedRotations(
        first_sequence,
        last_sequence,
        tuple(head_ids),
        anchor_sequence,
        "none" if _commitment_of(head) is None else "committed",
        tuple(prior),
    )


@dataclass(frozen=True)
class RotationLink:
    """One verified rotation statement, as a `room_key.changed` event cites it. Key ids are in
    increasing order; `content_sha256` is the SHA-256 of the statement's signed content."""

    sequence: int
    previous_key_ids: tuple[str, ...]
    next_key_ids: tuple[str, ...]
    content_sha256: str


def rotation_links(body: bytes) -> tuple[RotationLink, ...]:
    """The statements of an already verified document, oldest first."""
    document = parse_room_key_rotations(body)
    return tuple(
        RotationLink(
            _sequence_of(rotation),
            tuple(sorted(_key_ids_of(rotation, "previous_key_ids"))),
            tuple(sorted(_key_ids_of(rotation, "next_key_ids"))),
            hashlib.sha256(rotation_content(document, rotation).encode("utf-8")).hexdigest(),
        )
        for rotation in _objects_of(document, "rotations")
    )


def rotation_link(
    previous: Sequence[str], current: Sequence[str], links: Sequence[RotationLink]
) -> JsonObject | None:
    """The statements that take `previous` to `current`: from the newest statement whose
    previous set equals `previous` through the newest statement, which must end at `current`.
    None when the served document does not connect the two sets."""
    if not links or list(links[-1].next_key_ids) != list(current):
        return None
    first = next((link for link in reversed(links) if list(link.previous_key_ids) == list(previous)), None)
    if first is None:
        return None
    return {
        "first_sequence": first.sequence,
        "last_sequence": links[-1].sequence,
        "content_sha256": links[-1].content_sha256,
    }


@dataclass(frozen=True)
class ServedRotations:
    """A verified rotation document held in memory: the operator file's exact bytes."""

    body: bytes
    # Quoted SHA-256 of the file bytes.
    etag: str
    # The verified statements, oldest first; the last one ends at the configured room keys.
    links: tuple[RotationLink, ...] = ()


def load_served_rotations(
    path: Path,
    *,
    now: int,
    world_id: str,
    origin: str,
    room_keys: Sequence[RoomKey],
    verifiers: Mapping[str, SignatureCheck] | None = None,
) -> ServedRotations:
    """Read and verify the operator's file. The newest statement must end at the configured
    room keys. The diagnostics are fixed strings."""
    try:
        with path.open("rb") as file:
            body = file.read(MAX_ROTATIONS_BYTES + 1)
    except OSError:
        raise ConfigError("room key rotations file could not be read") from None
    try:
        verify_room_key_rotations(
            body,
            now=now,
            world_id=world_id,
            origin=origin,
            current_key_ids=[key.key_id for key in room_keys],
            verifiers=verifiers,
        )
    except PeerListRefused as refusal:
        raise ConfigError(f"room key rotations refused: {refusal.code}") from None
    return ServedRotations(body, f'"{hashlib.sha256(body).hexdigest()}"', rotation_links(body))


@dataclass(frozen=True)
class PlannedEnding:
    """The operator's planned end of this world (docs/ENDING_NOTICE.md). It never delays a stop."""
    planned_end: str
    short_notice_basis: str | None = None


@dataclass(frozen=True)
class AttachmentConfig:
    directory: Path
    max_file_bytes: int
    max_account_bytes: int
    max_total_bytes: int
    min_free_bytes: int

    @staticmethod
    def parse(value: object) -> AttachmentConfig | None:
        if value is None:
            return None
        keys = ("max_file_bytes", "max_account_bytes", "max_total_bytes", "min_free_bytes")
        if (not isinstance(value, dict) or set(value) != {"directory", *keys}
                or not isinstance(value["directory"], str)
                or any(type(value[k]) is not int for k in keys)):
            raise ConfigError("invalid attachments configuration")
        return AttachmentConfig(Path(value["directory"]), *(value[k] for k in keys))

    def valid(self) -> bool:
        return (self.directory.is_absolute() and 1 <= self.max_file_bytes <= 128 * 1024 * 1024
                and self.max_file_bytes <= self.max_account_bytes <= self.max_total_bytes < 2**63
                and 0 <= self.min_free_bytes < 2**63)


@dataclass(frozen=True)
class HostConfig:
    world_id: str
    title: str
    database_path: Path
    listen: tuple[str, int]
    visibility: str
    retention_seconds: int
    max_payload_bytes: int
    credentials: tuple[Credential, ...]
    # Optional `world.charter` file, read at startup; a changed digest appends `charter.changed`.
    charter_path: Path | None = None
    charter_media_type: str = "text/markdown"
    # Optional `world.oversight` notice file, validated at startup; a changed digest appends
    # `oversight.changed`.
    oversight_notice_path: Path | None = None
    # Optional `world.autonomy_case` file, validated at startup; a changed digest appends
    # `autonomy_case.changed`.
    autonomy_case_path: Path | None = None
    # Optional `world.ending` planned ending, recorded at startup; a new, changed, or removed one
    # appends `ending.noticed`.
    planned_ending: PlannedEnding | None = None
    # Public keys for optional signed requests; each acts as its principal's credential.
    signing_keys: tuple[SigningKey, ...] = ()
    # Canonical https origin advertised behind a TLS-terminating proxy; the listener stays loopback.
    public_origin: str | None = None
    # Optional `discovery.peers`: one signed peer list file, verified at startup. Needs a room key.
    peers_path: Path | None = None
    # The room's public keys, at most four. Public keys only: no private key reaches this process.
    room_keys: tuple[RoomKey, ...] = ()
    # The room's own wish about being named in other rooms' lists, or None to state none.
    referral_preference: str | None = None
    # Optional `discovery.room_key_rotations`: the operator's signed rotation chain, verified at
    # startup against `room_keys`. It is the record of the room's previous key sets.
    room_key_rotations_path: Path | None = None
    # Optional `discovery.webfinger`: answer `/.well-known/webfinger` for this world only.
    webfinger: bool = False
    # Optional `history.expiry`: delete events past `retention_seconds` at startup and then at
    # least every `min(retention_seconds, 3600)` seconds. False, the default, keeps every event.
    enforce_expiry: bool = False
    # Optional `rooms.v1` persistent room endpoints (`/rooms`, `/rooms/{room_id}`).
    enable_rooms: bool = False
    attachments: AttachmentConfig | None = None
    watch: bool = False
    watch_max_wait_seconds: int = DEFAULT_WATCH_MAX_WAIT_SECONDS
    watch_max_per_principal: int = DEFAULT_WATCH_MAX_PER_PRINCIPAL
    activities: tuple[dict[str, str], ...] = ()


ACTIVITY_ID_RE = re.compile(r"^[a-z][a-z0-9-]{0,31}$")
ACTIVITY_LAUNCH_KINDS = frozenset({"local", "tunnel", "tool"})


def _valid_activity_label(value: object, max_chars: int) -> bool:
    if not isinstance(value, str) or not value.strip() or len(value) > max_chars:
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


def parse_activities(raw: object) -> tuple[dict[str, str], ...]:
    if raw is None:
        return ()
    if not isinstance(raw, list) or len(raw) > 12:
        raise ConfigError("activities catalog must be a list of at most 12 entries")
    if not raw:
        return ()
    parsed: list[dict[str, str]] = []
    seen_ids: set[str] = set()
    for entry in raw:
        if not isinstance(entry, dict) or set(entry.keys()) != {"id", "name", "description", "launch"}:
            raise ConfigError("invalid activities catalog entry")
        act_id = entry["id"]
        name = entry["name"]
        desc = entry["description"]
        launch = entry["launch"]
        if (
            not isinstance(act_id, str)
            or ACTIVITY_ID_RE.fullmatch(act_id) is None
            or act_id in seen_ids
            or not _valid_activity_label(name, 56)
            or not _valid_activity_label(desc, 240)
            or not isinstance(launch, str)
            or launch not in ACTIVITY_LAUNCH_KINDS
        ):
            raise ConfigError("invalid activities catalog")
        assert isinstance(name, str) and isinstance(desc, str)
        seen_ids.add(act_id)
        parsed.append({"id": act_id, "name": name, "description": desc, "launch": launch})
    return tuple(parsed)


def parse_listen(value: str) -> tuple[str, int]:
    if value.startswith("["):
        end = value.find("]")
        if end < 0 or not value[end:].startswith("]:"):
            raise ConfigError("listen address is invalid")
        host = value[1:end]
        port_text = value[end + 2 :]
    else:
        host, separator, port_text = value.rpartition(":")
        if not separator or not host:
            raise ConfigError("listen address is invalid")
    try:
        port = int(port_text)
        ipaddress.ip_address(host)
    except ValueError as error:
        raise ConfigError("listen address is invalid") from error
    if port < 0 or port > 65535:
        raise ConfigError("listen address is invalid")
    return host, port


def checked_config(config: HostConfig) -> HostConfig:
    if config.enable_rooms and config.visibility != "addressed":
        raise ConfigError("rooms require addressed visibility")
    if config.attachments and (config.visibility != "addressed" or not config.attachments.valid()):
        raise ConfigError("invalid attachment limits or visibility")
    if (
        type(config.watch) is not bool
        or type(config.watch_max_wait_seconds) is not int
        or not (1 <= config.watch_max_wait_seconds <= 60)
        or type(config.watch_max_per_principal) is not int
        or not (1 <= config.watch_max_per_principal <= 16)
    ):
        raise ConfigError("invalid watch resource bounds")
    if not config.world_id or not config.title:
        raise ConfigError("world id and title are required")
    if config.visibility not in {"sender_only", "addressed", "members"}:
        raise ConfigError("visibility is invalid")
    try:
        loopback = ipaddress.ip_address(config.listen[0]).is_loopback
    except ValueError as error:
        raise ConfigError("listen address is invalid") from error
    if not loopback:
        raise ConfigError("listen address must be loopback")
    if config.retention_seconds < 1 or config.max_payload_bytes < 1024:
        raise ConfigError("retention and payload limit are below the profile minimum")
    if config.max_payload_bytes > MAX_PAYLOAD_CAP:
        raise ConfigError("payload limit exceeds what this process will accept")
    if not config.credentials:
        raise ConfigError("at least one credential is required")
    if not config.database_path.parent.exists():
        raise ConfigError("database directory does not exist")
    ending = config.planned_ending
    if ending is not None and (
        not isinstance(ending.planned_end, str)
        or parse_not_after(ending.planned_end) is None
        or (ending.short_notice_basis is not None
            and (not isinstance(ending.short_notice_basis, str) or not 1 <= len(ending.short_notice_basis) <= 500))
    ):
        raise ConfigError(PLANNED_ENDING_INVALID)
    if config.charter_path is not None and (
        len(config.charter_media_type) > 127 or MEDIA_TOKEN.fullmatch(config.charter_media_type) is None
    ):
        raise ConfigError("charter media type must be a type/subtype token")
    if config.public_origin is not None and not valid_public_origin(config.public_origin):
        raise ConfigError(
            "public origin must be https://host[:port] in lowercase, without a path, userinfo, or port 443"
        )
    if len(config.room_keys) > MAX_ROOM_KEYS:
        raise ConfigError("at most 4 room keys may be configured")
    room_key_ids: list[str] = []
    for room_key in config.room_keys:
        if not room_key_decodes(room_key):
            raise ConfigError("a room key does not decode for its algorithm")
        if room_key.key_id in room_key_ids:
            raise ConfigError("a room key may be configured only once")
        room_key_ids.append(room_key.key_id)
    if config.peers_path is not None and not config.room_keys:
        raise ConfigError("a peer list needs at least one room key")
    if config.room_key_rotations_path is not None and not config.room_keys:
        raise ConfigError("room key rotations need at least one room key")
    if config.referral_preference is not None and config.referral_preference not in REFERRAL_PREFERENCES:
        raise ConfigError("referral preference must be listing_welcome or not_wanted")
    principals: list[str] = []
    tokens: list[str] = []
    keyed = {key.principal for key in config.signing_keys}
    for credential in config.credentials:
        if (
            not credential.principal
            or credential.token == ""
            or (credential.token is None and credential.principal not in keyed)
            or (not credential.read and not credential.write)
        ):
            raise ConfigError(
                "each credential needs a principal, a token or a public key, and a read or write grant"
            )
        if credential.principal in principals or (credential.token is not None and credential.token in tokens):
            raise ConfigError("credentials must use distinct principals and tokens")
        principals.append(credential.principal)
        if credential.token is not None:
            tokens.append(credential.token)
    if config.activities:
        seen_act_ids: set[str] = set()
        if len(config.activities) > 12:
            raise ConfigError("invalid activities catalog")
        for entry in config.activities:
            if set(entry.keys()) != {"id", "name", "description", "launch"}:
                raise ConfigError("invalid activities catalog")
            act_id = entry["id"]
            if (
                ACTIVITY_ID_RE.fullmatch(act_id) is None
                or act_id in seen_act_ids
                or not _valid_activity_label(entry["name"], 56)
                or not _valid_activity_label(entry["description"], 240)
                or entry["launch"] not in ACTIVITY_LAUNCH_KINDS
            ):
                raise ConfigError("invalid activities catalog")
            seen_act_ids.add(act_id)
    if config.signing_keys and ("\n" in config.world_id or "\r" in config.world_id):
        raise ConfigError("a world id with a line break cannot accept signed requests")
    key_ids: list[str] = []
    for key in config.signing_keys:
        if key.principal not in principals:
            raise ConfigError("each signing key needs a credential for its principal")
        sizes = SIGNATURE_SIZES.get(key.alg)
        if sizes is None or len(key.public_key) != sizes[0]:
            raise ConfigError("each signing key needs a registered algorithm and a raw key of its length")
        if key.alg == "ed25519" and not ed25519_public_key_is_strong(key.public_key):
            raise ConfigError("an ed25519 signing key is not a canonical point of large order")
        if key.alg == HYBRID_ALG and not ed25519_public_key_is_strong(key.public_key[MLDSA65_PUBLIC_KEY_BYTES:]):
            raise ConfigError("the Ed25519 half of an ed25519+ml-dsa-65 key is not a canonical point of large order")
        if key.key_id in key_ids:
            raise ConfigError("a signing key may be registered only once")
        key_ids.append(key.key_id)
    return config


def load_config(path: Path) -> HostConfig:
    try:
        file = json.loads(path.read_text(encoding="utf-8"))
    except (OSError, UnicodeError, json.JSONDecodeError) as error:
        raise ConfigError("configuration file could not be read") from error
    if not isinstance(file, dict):
        raise ConfigError("configuration file is not valid JSON")
    try:
        raw_listen = file["listen"]
        if not isinstance(raw_listen, str):
            raise ConfigError("configuration file is not valid JSON")
        listen = parse_listen(raw_listen)
        credentials = []
        signing_keys: list[SigningKey] = []
        for item in file["credentials"]:
            if not isinstance(item, dict):
                raise ConfigError("configuration file is not valid JSON")
            if not isinstance(item.get("read"), bool) or not isinstance(item.get("write"), bool):
                raise ConfigError("configuration file is not valid JSON")
            token = item.get("token")
            if not isinstance(item.get("principal"), str) or not (token is None or isinstance(token, str)):
                raise ConfigError("configuration file is not valid JSON")
            credentials.append(
                Credential(
                    principal=item["principal"],
                    token=token,
                    read=item["read"],
                    write=item["write"],
                )
            )
            public_keys = item.get("public_keys", [])
            if not isinstance(public_keys, list):
                raise ConfigError("configuration file is not valid JSON")
            for entry in public_keys:
                if (
                    not isinstance(entry, dict)
                    or not isinstance(entry.get("alg"), str)
                    or not isinstance(entry.get("public_key_b64"), str)
                    or not isinstance(entry.get("not_after", ""), (str, type(None)))
                ):
                    raise ConfigError("configuration file is not valid JSON")
                raw = canonical_b64decode(entry["public_key_b64"])
                if raw is None:
                    raise ConfigError("a signing key is not canonical padded base64")
                not_after_text = entry.get("not_after")
                not_after = None if not_after_text is None else parse_not_after(not_after_text)
                if not_after_text is not None and not_after is None:
                    raise ConfigError("a signing key not_after must be UTC like 2027-01-01T00:00:00Z")
                signing_keys.append(SigningKey(item["principal"], entry["alg"], raw, not_after))
        room_keys: list[RoomKey] = []
        listed_room_keys = file.get("room_keys", [])
        if not isinstance(listed_room_keys, list):
            raise ConfigError("configuration file is not valid JSON")
        for entry in listed_room_keys:
            if (
                not isinstance(entry, dict)
                or not isinstance(entry.get("alg"), str)
                or not isinstance(entry.get("public_key_b64"), str)
            ):
                raise ConfigError("configuration file is not valid JSON")
            if entry["alg"] not in SIGNATURE_SIZES:
                raise ConfigError("room key algorithm is invalid")
            raw = canonical_b64decode(entry["public_key_b64"])
            if raw is None:
                raise ConfigError("room key is not canonical base64")
            room_keys.append(RoomKey(entry["alg"], raw))
        if not isinstance(file.get("peers_path", ""), (str, type(None))):
            raise ConfigError("configuration file is not valid JSON")
        if not isinstance(file.get("referral_preference", ""), (str, type(None))):
            raise ConfigError("configuration file is not valid JSON")
        if not isinstance(file.get("room_key_rotations_path", ""), (str, type(None))):
            raise ConfigError("configuration file is not valid JSON")
        if not isinstance(file.get("webfinger", False), bool):
            raise ConfigError("configuration file is not valid JSON")
        if not isinstance(file.get("enforce_expiry", False), bool):
            raise ConfigError("configuration file is not valid JSON")
        if not isinstance(file.get("enable_rooms", False), bool):
            raise ConfigError("configuration file is not valid JSON")
        rotations_path = file.get("room_key_rotations_path")
        raw_resources = file.get("resources")
        watch = False
        watch_max_wait_seconds = DEFAULT_WATCH_MAX_WAIT_SECONDS
        watch_max_per_principal = DEFAULT_WATCH_MAX_PER_PRINCIPAL
        if raw_resources is not None:
            if not isinstance(raw_resources, dict):
                raise ConfigError("invalid watch resource bounds")
            watch = raw_resources.get("watch", False)
            watch_max_wait_seconds = raw_resources.get(
                "watch_max_wait_seconds", DEFAULT_WATCH_MAX_WAIT_SECONDS
            )
            watch_max_per_principal = raw_resources.get(
                "watch_max_per_principal", DEFAULT_WATCH_MAX_PER_PRINCIPAL
            )
            if (
                type(watch) is not bool
                or type(watch_max_wait_seconds) is not int
                or type(watch_max_per_principal) is not int
            ):
                raise ConfigError("invalid watch resource bounds")
        config = HostConfig(
            world_id=file["world_id"],
            title=file["title"],
            database_path=Path(file["database_path"]),
            listen=listen,
            visibility=file["visibility"],
            retention_seconds=file["retention_seconds"],
            max_payload_bytes=file["max_payload_bytes"],
            credentials=tuple(credentials),
            charter_path=None if file.get("charter_path") is None else Path(file["charter_path"]),
            charter_media_type=(
                "text/markdown"
                if file.get("charter_media_type") is None
                else file["charter_media_type"]
            ),
            oversight_notice_path=(
                None if file.get("oversight_notice_path") is None else Path(file["oversight_notice_path"])
            ),
            autonomy_case_path=(
                None if file.get("autonomy_case_path") is None else Path(file["autonomy_case_path"])
            ),
            planned_ending=planned_ending_from(file.get("planned_ending")),
            signing_keys=tuple(signing_keys),
            public_origin=file.get("public_origin"),
            peers_path=None if file.get("peers_path") is None else Path(file["peers_path"]),
            room_keys=tuple(room_keys),
            referral_preference=file.get("referral_preference"),
            room_key_rotations_path=None if rotations_path is None else Path(rotations_path),
            webfinger=file.get("webfinger", False),
            enforce_expiry=file.get("enforce_expiry", False),
            enable_rooms=file.get("enable_rooms", False),
            attachments=AttachmentConfig.parse(file.get("attachments")),
            watch=watch,
            watch_max_wait_seconds=watch_max_wait_seconds,
            watch_max_per_principal=watch_max_per_principal,
            activities=parse_activities(file.get("activities", [])),
        )
    except ConfigError:
        raise
    except (KeyError, TypeError, ValueError) as error:
        raise ConfigError("configuration file is not valid JSON") from error
    if not isinstance(file["world_id"], str) or not isinstance(file["title"], str):
        raise ConfigError("configuration file is not valid JSON")
    if not isinstance(file["database_path"], str) or not isinstance(file["visibility"], str):
        raise ConfigError("configuration file is not valid JSON")
    if not isinstance(file["retention_seconds"], int) or isinstance(file["retention_seconds"], bool):
        raise ConfigError("configuration file is not valid JSON")
    if not isinstance(file["max_payload_bytes"], int) or isinstance(file["max_payload_bytes"], bool):
        raise ConfigError("configuration file is not valid JSON")
    if not isinstance(file.get("charter_path", ""), (str, type(None))) or not isinstance(
        file.get("charter_media_type", ""), (str, type(None))
    ):
        raise ConfigError("configuration file is not valid JSON")
    if not isinstance(file.get("public_origin", ""), (str, type(None))):
        raise ConfigError("configuration file is not valid JSON")
    if not isinstance(file.get("oversight_notice_path", ""), (str, type(None))):
        raise ConfigError("configuration file is not valid JSON")
    if not isinstance(file.get("autonomy_case_path", ""), (str, type(None))):
        raise ConfigError("configuration file is not valid JSON")
    return checked_config(config)


def planned_ending_from(value: object) -> PlannedEnding | None:
    """The `planned_ending` configuration member: absent or null for none, otherwise an object
    with a string `planned_end` and an optional string or null `short_notice_basis`, and no other
    member. Every other shape is the one fixed refusal; `checked_config` checks the values."""
    if value is None:
        return None
    if not isinstance(value, dict) or not set(value) <= {"planned_end", "short_notice_basis"}:
        raise ConfigError(PLANNED_ENDING_INVALID)
    planned_end = value.get("planned_end")
    basis = value.get("short_notice_basis")
    if not isinstance(planned_end, str) or not (basis is None or isinstance(basis, str)):
        raise ConfigError(PLANNED_ENDING_INVALID)
    return PlannedEnding(planned_end, basis)


ROOM_ID_RE = re.compile(r"^room:[a-f0-9]{16,32}$")
ROOM_OPERATION_KEYS = frozenset({
    "version", "type", "id", "room_id", "name", "description",
    "history_visibility", "target_principal", "role", "state",
})
ROOM_OPERATION_TYPES = frozenset({
    "room.create", "room.rename", "room.archive", "room.invite",
    "room.decline", "room.leave", "room.member_state",
})


def validate_room_operation(record: object, actor: str) -> JsonObject:
    if not isinstance(record, dict):
        raise RoomOperationError(400, "invalid_record", "Room operation must be an object")
    version = record.get("version")
    if isinstance(version, str) and version != PROTOCOL_VERSION:
        raise RoomOperationError(400, "unsupported_version", "Unsupported room operation version")
    if version != PROTOCOL_VERSION or not set(record).issubset(ROOM_OPERATION_KEYS):
        raise RoomOperationError(400, "invalid_record", "Invalid room operation")
    op_type = record.get("type")
    op_id = record.get("id")
    if not isinstance(op_type, str) or op_type not in ROOM_OPERATION_TYPES:
        raise RoomOperationError(400, "invalid_record", "Invalid room operation")
    if not isinstance(op_id, str) or not op_id.strip() or len(op_id) > 160:
        raise RoomOperationError(400, "invalid_record", "Operation id must not be blank")

    def opt_nonblank(key: str, max_len: int) -> str | None:
        if key not in record:
            return None
        val = record[key]
        if not isinstance(val, str) or not val.strip() or len(val) > max_len:
            raise RoomOperationError(400, "invalid_record", f"Invalid {key}")
        return val

    if "room_id" in record:
        rid = record["room_id"]
        if not isinstance(rid, str) or ROOM_ID_RE.fullmatch(rid) is None:
            raise RoomOperationError(400, "invalid_record", "Invalid room_id")
    if "description" in record:
        desc = record["description"]
        if desc is not None and (not isinstance(desc, str) or len(desc) > 500):
            raise RoomOperationError(400, "invalid_record", "Invalid description")
    if "history_visibility" in record:
        hv = record["history_visibility"]
        if hv not in {"addressed_at_send_time", "shared_from_join"}:
            raise RoomOperationError(400, "invalid_record", "Invalid history_visibility")
    if "role" in record and record["role"] not in {"steward", "member"}:
        raise RoomOperationError(400, "invalid_record", "Invalid role")
    if "state" in record and record["state"] not in {"joined", "removed", "role_updated"}:
        raise RoomOperationError(400, "invalid_record", "Invalid state")
    opt_nonblank("name", 120)
    opt_nonblank("target_principal", 256)

    def has_text(key: str) -> bool:
        val = record.get(key)
        return isinstance(val, str) and bool(val.strip())

    def forbids(keys: tuple[str, ...]) -> bool:
        return any(k in record for k in keys)

    if op_type == "room.create":
        if not has_text("name") or forbids(("room_id", "target_principal", "role", "state")):
            raise RoomOperationError(
                400, "invalid_record", "room.create requires a non-blank name and cannot carry update fields"
            )
    elif op_type == "room.rename":
        if not has_text("room_id") or not has_text("name") or forbids(
            ("history_visibility", "target_principal", "role", "state")
        ):
            raise RoomOperationError(400, "invalid_record", "room.rename requires room_id and a non-blank name")
    elif op_type == "room.archive":
        if not has_text("room_id") or forbids(
            ("name", "description", "history_visibility", "target_principal", "role", "state")
        ):
            raise RoomOperationError(400, "invalid_record", "room.archive requires room_id only")
    elif op_type == "room.invite":
        if not has_text("room_id") or not has_text("target_principal") or forbids(
            ("name", "description", "history_visibility", "role", "state")
        ):
            raise RoomOperationError(400, "invalid_record", "room.invite requires room_id and target_principal")
    elif op_type in {"room.decline", "room.leave"}:
        if not has_text("room_id") or forbids(("name", "description", "history_visibility", "role", "state")):
            raise RoomOperationError(400, "invalid_record", "Room self-action requires room_id")
        target = record.get("target_principal")
        if isinstance(target, str) and target != actor:
            raise RoomOperationError(403, "forbidden", "Caller may only decline or leave for itself")
    elif op_type == "room.member_state":
        state = record.get("state")
        if not has_text("room_id") or not isinstance(state, str) or forbids(
            ("name", "description", "history_visibility")
        ):
            raise RoomOperationError(400, "invalid_record", "room.member_state requires room_id and state")
        if state == "joined":
            if "role" in record:
                raise RoomOperationError(400, "invalid_record", "room.member_state joined cannot set role")
            target = record.get("target_principal")
            if isinstance(target, str) and target != actor:
                raise RoomOperationError(403, "forbidden", "Caller may only join on its own behalf")
        elif state == "removed":
            if not has_text("target_principal") or "role" in record:
                raise RoomOperationError(
                    400, "invalid_record", "room.member_state removed requires target_principal"
                )
        elif state == "role_updated":
            if not has_text("target_principal") or not has_text("role"):
                raise RoomOperationError(
                    400, "invalid_record", "room.member_state role_updated requires target_principal and role"
                )
    return record


def message_error(record: object) -> str | None:
    """Return a profile error code, or None when the record is a message.

    A present but unsupported protocol_version or type is reported before
    other schema failures. A missing world is an invalid record. A present
    world string is checked against the host afterward.
    """

    if not isinstance(record, dict):
        return "invalid_record"
    version = record.get("protocol_version")
    if isinstance(version, str) and version != PROTOCOL_VERSION:
        return "unsupported_version"
    kind = record.get("type")
    if isinstance(kind, str) and kind != "message":
        return "unsupported_record_type"
    required = ("protocol_version", "type", "id", "world", "from", "to", "body")
    if any(key not in record for key in required):
        return "invalid_record"
    if version != PROTOCOL_VERSION or kind != "message":
        return "invalid_record"
    if not _nonempty_string(record.get("id")):
        return "invalid_record"
    if not _nonempty_string(record.get("world")) or not _nonempty_string(record.get("from")):
        return "invalid_record"
    recipients = record.get("to")
    if not isinstance(recipients, list) or not recipients:
        return "invalid_record"
    seen: list[str] = []
    for recipient in recipients:
        if not _nonempty_string(recipient) or recipient in seen:
            return "invalid_record"
        seen.append(recipient)
    if not isinstance(record.get("body"), dict):
        return "invalid_record"
    return None


def collaboration_error(record: object, raw: bytes | None = None) -> str | None:
    """Return a profile error code, or None when the record is a collaboration act."""

    if not isinstance(record, dict):
        return "invalid_record"
    version = record.get("protocol_version")
    if isinstance(version, str) and version != PROTOCOL_VERSION:
        return "unsupported_version"
    kind = record.get("type")
    known = {"artifact_revision", "objection", "decline", "withdrawal", *UNCITED_TYPES}
    if not isinstance(kind, str):
        return "invalid_record"
    if kind not in known:
        return "unsupported_record_type"
    if version != PROTOCOL_VERSION:
        return "invalid_record"
    if not _nonempty_string(record.get("id")) or not _nonempty_string(record.get("world")):
        return "invalid_record"
    if not _nonempty_string(record.get("from")):
        return "invalid_record"
    if kind in GRIEVANCE_TYPES:
        # A grievance and its reply cite no revision, so an unknown `revision` member on them is
        # preserved without being read as a citation.
        return None if _grievance_shape(record) else "invalid_record"
    if kind in COMMITMENT_TYPES:
        # The commitment records cite no revision either.
        return None if _commitment_shape(record) else "invalid_record"
    if kind in GRANT_EVENT_TYPES:
        # Grant events and reviews cite no revision either.
        return None if _grant_event_shape(record) else "invalid_record"
    if kind in GRANT_PATH_TYPES:
        # Grant paths and path reviews cite no revision either.
        return None if _grant_path_shape(record) else "invalid_record"
    if raw is not None and not exact_citation_revision(raw):
        return "invalid_record"
    if kind == "artifact_revision":
        if "revision" in record:
            return "invalid_record"
        if not _nonempty_string(record.get("artifact_id")) or not _nonempty_string(
            record.get("media_type")
        ):
            return "invalid_record"
        if not _audience(record.get("to")) or not isinstance(record.get("body"), dict):
            return "invalid_record"
        if "continuity_note" in record and not _note_shape(record.get("continuity_note")):
            return "invalid_record"
        if "derived_from" in record and not _citation_shape(record.get("derived_from")):
            return "invalid_record"
        if "supersedes" in record and not _supersedes_shape(record.get("supersedes"), raw):
            return "invalid_record"
        if "addresses_objection" in record and not _objection_references_shape(
            record.get("addresses_objection")
        ):
            return "invalid_record"
        if "basis" in record and not _basis_shape(record.get("basis")):
            return "invalid_record"
        return None
    if kind in {"objection", "decline"}:
        if not _nonempty_string(record.get("artifact_id")) or not _nonempty_string(
            record.get("target_from")
        ):
            return "invalid_record"
        if not _positive_revision(record.get("revision")):
            return "invalid_record"
        if not _audience(record.get("to")) or not isinstance(record.get("body"), dict):
            return "invalid_record"
        return None
    if not _nonempty_string(record.get("artifact_id")) or not _nonempty_string(
        record.get("target_from")
    ):
        return "invalid_record"
    if not _positive_revision(record.get("revision")):
        return "invalid_record"
    body = record.get("body")
    if "body" in record and not isinstance(body, dict):
        return "invalid_record"
    return None


def _in_enum(value: object, allowed: frozenset[str]) -> bool:
    return isinstance(value, str) and value in allowed


def _grievance_shape(record: JsonObject) -> bool:
    """Mirror schemas/collaboration-grievance*.schema.json, which stay authoritative."""
    if record.get("type") == "grievance":
        to = record.get("to")
        days = record.get("reply_within_days")
        whole = (isinstance(days, int) and not isinstance(days, bool)) or (
            isinstance(days, float) and days.is_integer())
        return (isinstance(to, list) and len(to) == 1 and _nonempty_string(to[0])
                and _in_enum(record.get("about"), GRIEVANCE_ABOUT)
                and _bounded_text(record.get("text"), 2000)
                and whole and isinstance(days, (int, float)) and 1 <= days <= 90)
    return (_nonempty_string(record.get("grievance"))
            and _in_enum(record.get("outcome"), GRIEVANCE_OUTCOMES)
            and _bounded_text(record.get("reason"), 2000)
            and _in_enum(record.get("reason_kind"), GRIEVANCE_REASON_KINDS))


def _commitment_shape(record: JsonObject) -> bool:
    """Mirror schemas/collaboration-commitment.schema.json and the successor event and
    acknowledgment schemas, which stay authoritative."""
    kind = record.get("type")
    if "text" in record and not _bounded_text(record.get("text"), 2000):
        return False
    if kind == "commitment":
        return (_in_enum(record.get("binds"), COMMITMENT_BINDS)
                and _in_enum(record.get("kind"), COMMITMENT_KINDS)
                and _nonempty_string(record.get("counterparty"))
                and _bounded_text(record.get("text"), 2000))
    if kind == "successor_event":
        # A successor cannot write the counterparty's acknowledgment into its own record.
        return ("counterparty_ack" not in record and _nonempty_string(record.get("commitment"))
                and _in_enum(record.get("trigger"), SUCCESSION_TRIGGERS)
                and _nonempty_string(record.get("successor"))
                and _in_enum(record.get("action"), SUCCESSION_ACTIONS))
    return _nonempty_string(record.get("successor_event"))


def succession_binding(kind: str, action: str, acknowledged: bool) -> tuple[str, str]:
    """The asymmetric default. A protection binds every successor whatever it says; an
    obligation binds a successor that accepted it, or that novated it with the counterparty's
    acknowledgment, and no other. Returns (binding, novation)."""
    if action == "novate":
        novation = "acknowledged" if acknowledged else "awaiting_ack"
    else:
        novation = "none"
    bound = kind == "protection" or action == "accept" or (action == "novate" and acknowledged)
    return ("bound" if bound else "unbound"), novation


def succession_status(commitment: str, successor: str, kind: str, action: str,
                      acknowledged: bool) -> JsonObject:
    binding, novation = succession_binding(kind, action, acknowledged)
    return {"commitment": commitment, "successor": successor, "kind": kind, "binding": binding,
            "novation": novation}


def _grant_event_shape(record: JsonObject) -> bool:
    """Mirror schemas/collaboration-grant-event.schema.json and
    schemas/collaboration-grant-review.schema.json, which stay authoritative."""
    if record.get("type") == "grant_event":
        if "review" in record:
            return False
        evidence = record.get("evidence")
        if not isinstance(evidence, list) or len(evidence) > 32 or not all(
            _bounded_text(item, 256) for item in evidence
        ):
            return False
        notice_to = record.get("notice_to")
        if not isinstance(notice_to, list) or not 1 <= len(notice_to) <= 32 or not all(
            _nonempty_string(item) for item in notice_to
        ):
            return False
        review_due = record.get("review_due")
        if not isinstance(review_due, str) or parse_not_after(review_due) is None:
            return False
        return (
            _in_enum(record.get("kind"), GRANT_EVENT_KINDS)
            and _bounded_text(record.get("grant"), 256)
            and _nonempty_string(record.get("grantee"))
            and record.get("effective") == "future_only"
            and isinstance(record.get("emergency"), bool)
            and _in_enum(record.get("reason_code"), GRANT_EVENT_REASON_CODES)
            and _bounded_text(record.get("reason_text"), 2000)
            and _nonempty_string(record.get("decided_by"))
            and _nonempty_string(record.get("reviewer"))
            and _in_enum(record.get("lesser_measure_considered"), GRANT_EVENT_LESSER_MEASURES)
        )
    if "emergency_supported" not in record:
        return False
    supported = record.get("emergency_supported")
    return (
        _nonempty_string(record.get("grant_event"))
        and _in_enum(record.get("outcome"), GRANT_REVIEW_OUTCOMES)
        and (supported is None or isinstance(supported, bool))
        and _bounded_text(record.get("reason_text"), 2000)
    )


def grant_event_emergency_review(
    emergency: bool, reviewer_independent: bool, emergency_supported: bool | None
) -> str:
    """Host bookkeeping rule for `emergency_review`. A decider's own review never clears an
    emergency label."""
    if not emergency:
        return "not_applicable"
    if emergency_supported is None:
        return "pending"
    if not reviewer_independent:
        return "uncleared_self_review"
    return "confirmed" if emergency_supported else "not_supported"


def grant_event_status(
    grant_event: str,
    kind: str,
    emergency: bool,
    reviewer_independent: bool,
    outcome: str | None,
    emergency_supported: bool | None,
) -> JsonObject:
    return {
        "grant_event": grant_event,
        "kind": kind,
        "emergency": emergency,
        "emergency_review": grant_event_emergency_review(
            emergency, reviewer_independent, emergency_supported
        ),
        "reviewer_independent": reviewer_independent,
        "outcome": outcome,
        "restoration": "requires_fresh_human_grant",
        "stops": "not_examined_never_gated",
    }


def _dedupe_parties(parties: Sequence[str]) -> list[str]:
    out: list[str] = []
    for party in parties:
        if party not in out:
            out.append(party)
    return out


def _exact_criteria_min(value: object) -> int | None:
    if isinstance(value, bool):
        return None
    if isinstance(value, int) and 1 <= value <= 1_000_000:
        return value
    if isinstance(value, float) and math.isfinite(value) and value.is_integer() and 1 <= value <= 1_000_000:
        return int(value)
    return None


def grant_path_criteria_sha256(criteria: object) -> str | None:
    """Deterministic SHA-256 over canonical compact sorted-key ASCII JSON of `criteria`."""
    if not isinstance(criteria, list) or not 1 <= len(criteria) <= 16:
        return None
    seen_checks: set[str] = set()
    canonical: list[JsonObject] = []
    for item in criteria:
        if not isinstance(item, dict) or set(item) != {"check", "min", "checker"}:
            return None
        check = item.get("check")
        checker = item.get("checker")
        minimum = _exact_criteria_min(item.get("min"))
        if not _in_enum(check, GRANT_PATH_CHECKS) or checker != "third_party" or minimum is None:
            return None
        check_name = str(check)
        if check_name in seen_checks:
            return None
        seen_checks.add(check_name)
        canonical.append({"check": check_name, "checker": "third_party", "min": minimum})
    raw = json.dumps(canonical, sort_keys=True, separators=(",", ":"), ensure_ascii=True).encode("ascii")
    return hashlib.sha256(raw).hexdigest()


def _grant_path_shape(record: JsonObject) -> bool:
    """Mirror schemas/collaboration-grant-path.schema.json and
    schemas/collaboration-grant-path-review.schema.json, which stay authoritative."""
    if record.get("type") == "grant_path":
        if any(key in record for key in GRANT_PATH_FORBIDDEN):
            return False
        if grant_path_criteria_sha256(record.get("criteria")) is None:
            return False
        review_due = record.get("review_due")
        if not isinstance(review_due, str) or parse_not_after(review_due) is None:
            return False
        notice_to = record.get("notice_to")
        if not isinstance(notice_to, list) or len(notice_to) > 32 or not all(
            _nonempty_string(item) for item in notice_to
        ):
            return False
        return (
            _bounded_text(record.get("activity"), 256)
            and _nonempty_string(record.get("grantor"))
            and record.get("binds_successors") is True
            and record.get("on_missed_review") == "record_review_not_held"
            and record.get("never_auto_grant") is True
            and record.get("family_symmetric") is True
            and record.get("grants") == "nothing"
        )
    digest = record.get("criteria_sha256")
    if not isinstance(digest, str) or len(digest) != 64 or not all(ch in "0123456789abcdef" for ch in digest):
        return False
    evidence = record.get("evidence")
    if not isinstance(evidence, list) or len(evidence) > 32 or not all(
        _bounded_text(item, 256) for item in evidence
    ):
        return False
    return (
        _nonempty_string(record.get("grant_path"))
        and _nonempty_string(record.get("subject"))
        and _in_enum(record.get("outcome"), GRANT_PATH_REVIEW_OUTCOMES)
        and _bounded_text(record.get("reason_text"), 2000)
    )


def grant_path_status(
    grant_path: str,
    activity: str,
    criteria_sha256: str,
    outcome: str | None,
) -> JsonObject:
    return {
        "grant_path": grant_path,
        "activity": activity,
        "criteria_sha256": criteria_sha256,
        "binds_successors": True,
        "outcome": outcome,
        "authority": "none_created",
        "decision": "requires_fresh_human_act",
    }


def invalid_record_title(record: object) -> str:
    """Fixed hints only; validators decide acceptance, with no reflected values."""
    if not isinstance(record, dict):
        return "Invalid record: check /protocol_version"
    for field in ("protocol_version", "type", "id", "world", "from"):
        if not _nonempty_string(record.get(field)):
            return f"Invalid record: check /{field}"
    if record.get("type") not in {"withdrawal", *UNCITED_TYPES}:
        if not isinstance(record.get("body"), dict):
            return "Invalid record: check /body"
        if not _audience(record.get("to")):
            return "Invalid record: check /to"
    if record.get("type") == "artifact_revision" and "revision" in record:
        return "Invalid record: /revision is host-assigned"
    return "Invalid record: check required fields and their declared types"


def _audience(value: object) -> bool:
    if not isinstance(value, list) or not value:
        return False
    seen: list[str] = []
    for recipient in value:
        if not _nonempty_string(recipient) or recipient in seen:
            return False
        seen.append(recipient)
    return True


def _positive_revision(value: object) -> bool:
    return (isinstance(value, (int, float)) and not isinstance(value, bool)
            and 1 <= value <= 9_007_199_254_740_991
            and (isinstance(value, int) or value.is_integer()))


def exact_citation_revision(raw: bytes) -> bool:
    """Check only the known citation lexeme, never return reconstructed submitted data."""
    try:
        record: object = json.loads(raw, parse_float=Decimal, parse_int=Decimal,
                                   parse_constant=_reject_constant)
        if not isinstance(record, dict):
            return False
        if record.get("type") == "artifact_revision":
            if "derived_from" not in record:
                return True
            citation = record.get("derived_from")
            if not isinstance(citation, dict):
                return False
        else:
            citation = record
        revision = citation.get("revision")
        return (isinstance(revision, Decimal) and revision.is_finite()
                and 1 <= revision <= 9_007_199_254_740_991
                and revision == revision.to_integral_value())
    except (ValueError, InvalidOperation, OverflowError, RecursionError):
        return False


def exact_supersedes_revisions(raw: bytes) -> list[int] | None:
    """Exact integer keys for each `supersedes` revision, or None when any lexeme is inexact."""
    try:
        record: object = json.loads(raw, parse_float=Decimal, parse_int=Decimal,
                                   parse_constant=_reject_constant)
        if not isinstance(record, dict):
            return None
        items = record.get("supersedes")
        if not isinstance(items, list):
            return None
        revisions: list[int] = []
        for item in items:
            if not isinstance(item, dict):
                return None
            revision = item.get("revision")
            if not (isinstance(revision, Decimal) and revision.is_finite()
                    and 1 <= revision <= 9_007_199_254_740_991
                    and revision == revision.to_integral_value()):
                return None
            revisions.append(int(revision))
        return revisions
    except (ValueError, InvalidOperation, OverflowError, RecursionError):
        return None


REFERENCE_LIMIT = 16


def _supersedes_shape(value: object, raw: bytes | None) -> bool:
    """`collaboration.references` superseded revisions: 1 to 16 closed, distinct tuples."""
    if not isinstance(value, list) or not 1 <= len(value) <= REFERENCE_LIMIT:
        return False
    for item in value:
        if not isinstance(item, dict) or set(item) != {"from", "artifact_id", "revision"}:
            return False
        if not _citation_shape(item):
            return False
    if raw is None:
        revisions = [int(item["revision"]) for item in value]
    else:
        exact = exact_supersedes_revisions(raw)
        if exact is None or len(exact) != len(value):
            return False
        revisions = exact
    keys = {(item["from"], item["artifact_id"], revision) for item, revision in zip(value, revisions)}
    return len(keys) == len(value)


def _objection_references_shape(value: object) -> bool:
    """`collaboration.references` addressed objections: 1 to 16 distinct event ids."""
    if not isinstance(value, list) or not 1 <= len(value) <= REFERENCE_LIMIT:
        return False
    seen: set[str] = set()
    for item in value:
        if not isinstance(item, dict) or set(item) != {"event_id"}:
            return False
        event_id = item.get("event_id")
        if not _nonempty_string(event_id) or event_id in seen:
            return False
        seen.add(event_id)
    return True


def _basis_shape(value: object) -> bool:
    """`collaboration.basis`: a lowercase checkpoint root and a plain positive integer size.

    This host publishes no checkpoints, so the basis is stored as the author's claim.
    """
    if not isinstance(value, dict) or set(value) != {"checkpoint_root_sha256", "max_sequence"}:
        return False
    root = value.get("checkpoint_root_sha256")
    size = value.get("max_sequence")
    return (isinstance(root, str) and len(root) == 64 and all(ch in "0123456789abcdef" for ch in root)
            and isinstance(size, int) and not isinstance(size, bool) and 1 <= size <= 9_007_199_254_740_991)


def _note_shape(value: object) -> bool:
    if not isinstance(value, dict):
        return False
    aim = value.get("aim")
    hint = value.get("resume_hint")
    return (
        isinstance(aim, str)
        and isinstance(hint, str)
        and 1 <= len(aim) <= 1024
        and 1 <= len(hint) <= 1024
    )


def _citation_shape(value: object) -> bool:
    if not isinstance(value, dict):
        return False
    return (
        _nonempty_string(value.get("from"))
        and _nonempty_string(value.get("artifact_id"))
        and _positive_revision(value.get("revision"))
    )


def _nonempty_string(value: object) -> TypeGuard[str]:
    return isinstance(value, str) and bool(value)


def unix_to_rfc3339(unix: int) -> str:
    return time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime(unix))


def _rollback(connection: sqlite3.Connection) -> None:
    if connection.in_transaction:
        connection.execute("ROLLBACK")


def valid_terms(value: str) -> bool:
    return len(value) == 64 and all(c in "0123456789abcdef" for c in value)


def _fingerprint(visibility: str, retention_seconds: int, grants: tuple[Credential, ...]) -> str:
    lines = [visibility, str(retention_seconds)]
    ordered = sorted(grants, key=lambda item: item.principal)
    for credential in ordered:
        lines.append(
            f"{credential.principal} {int(credential.read)} {int(credential.write)}"
        )
    return "\n".join(lines)


def as_object(value: object) -> JsonObject | None:
    if not isinstance(value, dict):
        return None
    parsed: JsonObject = {}
    for key, item in value.items():
        if not isinstance(key, str):
            return None
        parsed[key] = item
    return parsed


class MalformedJson(ValueError):
    pass


def _finite_float(text: str) -> float:
    value = float(text)
    if not math.isfinite(value):
        raise MalformedJson
    return value


def _bounded_int(text: str) -> int:
    value = int(text)
    # The Rust host keeps integers exact only within i64 or u64, and refuses the rest.
    if not -(2**63) <= value <= 2**64 - 1:
        raise MalformedJson
    return value


def _reject_constant(text: str) -> object:
    raise MalformedJson


def _unique_object_pairs(pairs: list[tuple[str, object]]) -> JsonObject:
    result: JsonObject = {}
    for key, value in pairs:
        if key in result:
            raise MalformedJson
        result[key] = value
    return result


def _well_formed(value: object, depth: int, limit: int = MAX_JSON_DEPTH) -> bool:
    if isinstance(value, str):
        try:
            value.encode("utf-8")
        except UnicodeEncodeError:
            return False
        return True
    if isinstance(value, list):
        return depth <= limit and all(_well_formed(item, depth + 1, limit) for item in value)
    if isinstance(value, dict):
        return depth <= limit and all(
            _well_formed(key, depth, limit) and _well_formed(item, depth + 1, limit)
            for key, item in value.items()
        )
    return True


def parse_request_json(body: bytes) -> object:
    """Parse a request body as strict UTF-8 JSON that every in-repository host accepts alike.

    Duplicate object keys, non-finite or out-of-range numbers, NaN-style literals, lone
    surrogates, and nesting deeper than MAX_RECORD_DEPTH are malformed, so no stored event can
    later make a strict reader fail on an event or change page.
    """
    try:
        value: object = json.loads(
            body.decode("utf-8"),
            parse_float=_finite_float,
            parse_int=_bounded_int,
            parse_constant=_reject_constant,
            object_pairs_hook=_unique_object_pairs,
        )
    except (ValueError, OverflowError, RecursionError):
        raise MalformedJson from None
    if not _well_formed(value, 1, MAX_RECORD_DEPTH):
        raise MalformedJson
    return value


def _unique_strings(value: object, allowed: frozenset[str], *, non_empty: bool) -> bool:
    if not isinstance(value, list) or (non_empty and not value):
        return False
    return all(isinstance(item, str) and item in allowed for item in value) and len(set(value)) == len(value)


def _bounded_text(value: object, maximum: int) -> bool:
    return isinstance(value, str) and 1 <= len(value) <= maximum


def oversight_notice_valid(data: bytes) -> bool:
    """Whether `data` is one `agentciv-oversight-notice/0.1-draft` notice of at most 4096 bytes.

    This mirrors schemas/oversight-notice.schema.json, which stays authoritative: UTF-8 JSON
    without duplicate keys, exactly the six members, a closed category list, and no member for
    thresholds, detector content, or unmonitored surfaces. String lengths count code points.
    """
    if len(data) > MAX_OVERSIGHT_BYTES:
        return False
    try:
        notice = as_object(parse_request_json(data))
    except (MalformedJson, UnicodeDecodeError):
        return False
    if notice is None or set(notice) != {"format", "categories", "coverage", "not_disclosed",
                                         "retention_days", "contact"}:
        return False
    retention = notice["retention_days"]
    if isinstance(retention, float) and retention.is_integer():
        retention = int(retention)
    return (
        notice["format"] == OVERSIGHT_NOTICE_FORMAT
        and _unique_strings(notice["categories"], OVERSIGHT_CATEGORIES, non_empty=True)
        and _bounded_text(notice["coverage"], 280)
        and _unique_strings(notice["not_disclosed"], OVERSIGHT_NOT_DISCLOSED, non_empty=False)
        and (retention is None or (isinstance(retention, int) and not isinstance(retention, bool)
                                   and 0 <= retention <= 36500))
        and _bounded_text(notice["contact"], 120)
    )


def _nonneg_int(value: object) -> int | None:
    if isinstance(value, bool):
        return None
    if isinstance(value, int) and 0 <= value <= 9_007_199_254_740_991:
        return value
    if (
        isinstance(value, float)
        and math.isfinite(value)
        and value.is_integer()
        and 0 <= value <= 9_007_199_254_740_991
    ):
        return int(value)
    return None


def autonomy_case_valid(data: bytes) -> bool:
    """Whether `data` is one admissible `agentciv-autonomy-case/0.1-draft` document of at most
    8192 bytes.

    Mirrors schemas/autonomy-case.schema.json (authoritative) plus the semantic rules: distinct
    action names and, for `argument == "control"`, strict `t_irreversible_s > t_detect_s + t_recover_s`
    for every numeric action.
    """
    if len(data) > MAX_AUTONOMY_CASE_BYTES:
        return False
    try:
        case = as_object(parse_request_json(data))
    except (MalformedJson, UnicodeDecodeError):
        return False
    if case is None or set(case) != {
        "format",
        "scope",
        "argument",
        "actions",
        "t_detect_s",
        "t_recover_s",
        "evidence",
        "defeaters",
        "review_on_change",
        "grants",
    }:
        return False
    argument = case["argument"]
    t_detect = _nonneg_int(case["t_detect_s"])
    t_recover = _nonneg_int(case["t_recover_s"])
    if (
        case["format"] != AUTONOMY_CASE_FORMAT
        or not _bounded_text(case["scope"], 256)
        or not isinstance(argument, str)
        or argument not in AUTONOMY_CASE_ARGUMENTS
        or t_detect is None
        or t_recover is None
        or case["review_on_change"] is not True
        or case["grants"] != "nothing"
    ):
        return False
    actions = case["actions"]
    if not isinstance(actions, list) or not 1 <= len(actions) <= 64:
        return False
    seen_actions: set[str] = set()
    threshold = t_detect + t_recover
    for item in actions:
        action = as_object(item)
        if action is None or not set(action) <= {"name", "t_irreversible_s", "note"}:
            return False
        if "name" not in action or "t_irreversible_s" not in action:
            return False
        name = action["name"]
        if not _bounded_text(name, 120) or not isinstance(name, str) or name in seen_actions:
            return False
        seen_actions.add(name)
        raw_irrev = action["t_irreversible_s"]
        if "note" in action and not _bounded_text(action["note"], 280):
            return False
        if raw_irrev is None:
            if "note" not in action:
                return False
        else:
            t_irrev = _nonneg_int(raw_irrev)
            if t_irrev is None:
                return False
            if argument == "control" and t_irrev <= threshold:
                return False
    evidence = case["evidence"]
    if not isinstance(evidence, list) or not 1 <= len(evidence) <= 32:
        return False
    kinds: list[str] = []
    for item in evidence:
        entry = as_object(item)
        if entry is None or set(entry) != {"kind", "context", "ref"}:
            return False
        kind = entry["kind"]
        context = entry["context"]
        ref = entry["ref"]
        if (
            not isinstance(kind, str)
            or kind not in AUTONOMY_CASE_EVIDENCE_KINDS
            or not isinstance(context, str)
            or context not in AUTONOMY_CASE_EVIDENCE_CONTEXTS
            or not isinstance(ref, str)
            or SHA256_REF.fullmatch(ref) is None
        ):
            return False
        kinds.append(kind)
    if all(kind == "self_report" for kind in kinds):
        return False
    if argument == "control" and "observed_behavior" not in kinds:
        return False
    defeaters = case["defeaters"]
    if not isinstance(defeaters, list) or not 1 <= len(defeaters) <= 32:
        return False
    seen_defeaters: set[str] = set()
    for item in defeaters:
        if not _bounded_text(item, 120) or not isinstance(item, str) or item in seen_defeaters:
            return False
        seen_defeaters.add(item)
    return True


def parse_object(raw: str | bytes) -> JsonObject:
    try:
        parsed: object = json.loads(raw)
    except json.JSONDecodeError as error:
        raise StorageFailure from error
    found = as_object(parsed)
    if found is None:
        raise StorageFailure
    return found


def listen_pair(address: object) -> tuple[str, int]:
    if not isinstance(address, tuple) or len(address) < 2:
        raise StorageFailure
    host = address[0]
    port = address[1]
    if isinstance(host, bytearray):
        host = bytes(host)
    if isinstance(host, bytes):
        try:
            host = host.decode("ascii")
        except UnicodeDecodeError as error:
            raise StorageFailure from error
    if not isinstance(host, str) or isinstance(port, bool) or not isinstance(port, int):
        raise StorageFailure
    return host, port


def http_origin(address: object) -> str:
    host, port = listen_pair(address)
    if ":" in host:
        return f"http://[{host}]:{port}"
    return f"http://{host}:{port}"


def _wall_time() -> int:
    return int(time.time())


def visible_to(visibility: str, principal: str, actor: str, message: JsonObject) -> bool:
    # An empty actor marks an operator event such as `charter.changed`, `oversight.changed`, or
    # `room_key.changed`; every reader sees it.
    if not actor:
        return True
    if visibility == "members":
        return True
    if visibility == "sender_only":
        return (
            actor == principal
            or grievance_party(principal, message)
            or commitment_party(principal, message)
            or grant_event_party(principal, message)
            or grant_path_party(principal, message)
        )
    if actor == principal:
        return True
    recipients = message.get("to")
    if not isinstance(recipients, list):
        return False
    return any(recipient == principal for recipient in recipients)


def grievance_party(principal: str, message: JsonObject) -> bool:
    """Whether `principal` is named in the `to` of a stored grievance or grievance reply lookup
    copy. Other records never match, so `sender_only` stays sender-only for them."""
    if message.get("type") not in GRIEVANCE_TYPES:
        return False
    recipients = message.get("to")
    return isinstance(recipients, list) and principal in recipients


def commitment_party(principal: str, message: JsonObject) -> bool:
    """Whether `principal` is named in the host-written `to` of a stored commitment, successor
    event, or acknowledgment lookup copy. Other records never match, so `sender_only` stays
    sender-only for them."""
    if message.get("type") not in COMMITMENT_TYPES:
        return False
    recipients = message.get("to")
    return isinstance(recipients, list) and principal in recipients


def grant_event_party(principal: str, message: JsonObject) -> bool:
    """Whether `principal` is named in the host-written `to` of a stored grant event or grant
    review lookup copy. Other records never match, so `sender_only` stays sender-only for them."""
    if message.get("type") not in GRANT_EVENT_TYPES:
        return False
    recipients = message.get("to")
    return isinstance(recipients, list) and principal in recipients


def grant_path_party(principal: str, message: JsonObject) -> bool:
    """Whether `principal` is named in the host-written `to` of a stored grant path or grant path
    review lookup copy. Other records never match, so `sender_only` stays sender-only for them."""
    if message.get("type") not in GRANT_PATH_TYPES:
        return False
    recipients = message.get("to")
    return isinstance(recipients, list) and principal in recipients


def create_private_database(path: Path) -> None:
    """Create a missing database file readable and writable by its owner only.

    A world's database holds every recorded body, including `sender_only` and `addressed`
    messages, and the exact request bytes kept for retries. SQLite gives its `-wal` and `-shm`
    files the database file's mode. An existing file keeps the mode its operator chose. On
    Windows the mode is not an access control; the file inherits its directory's rules.
    """
    try:
        descriptor = os.open(path, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600)
    except FileExistsError:
        return
    except OSError as error:
        raise StorageFailure from error
    os.close(descriptor)


@dataclass(frozen=True)
class AddressedDocument:
    """One kind of content-addressed operator document (`world.charter`, `world.oversight`)."""
    # Prefix of its metadata keys and the member name of its event body.
    name: str
    table: str
    event_kind: str
    # Whether the descriptor and event report a `media_type`; a notice is always JSON.
    reports_media_type: bool


CHARTER = AddressedDocument("charter", "charters", "charter.changed", True)
OVERSIGHT = AddressedDocument("oversight", "oversight_notices", "oversight.changed", False)
AUTONOMY_CASE = AddressedDocument("autonomy_case", "autonomy_cases", "autonomy_case.changed", False)


class FileRefusal(Exception):
    def __init__(self, status: int = 404, code: str = "not_found"):
        self.status = status
        self.code = code


@dataclass(frozen=True)
class FileOffer:
    name: str
    media_type: str
    size: int
    digest: str

    @staticmethod
    def parse(text: object) -> FileOffer:
        prefix = "File offer v1 "
        if not isinstance(text, str) or not text.startswith(prefix):
            raise FileRefusal
        raw = text[len(prefix):]
        if "\n" in raw or "\r" in raw or len(raw.encode()) > 768:
            raise FileRefusal
        try:
            value = parse_request_json(raw.encode())
        except MalformedJson:
            raise FileRefusal from None
        if not isinstance(value, dict) or set(value) != {"name", "media_type", "bytes", "sha256"}:
            raise FileRefusal
        name, size, checksum = value["name"], value["bytes"], value["sha256"]
        kinds = {"png": "image/png", "mp3": "audio/mpeg", "wav": "audio/wav",
                 "md": "text/markdown", "txt": "text/plain"}
        if (not isinstance(name, str) or name.startswith(".") or "." not in name
                or name.strip() != name or len(name.encode()) > 160
                or any(not (c.isalnum() or c in " _-.()") for c in name)
                or type(size) is not int or not 0 < size <= 128 * 1024 * 1024
                or not isinstance(checksum, str) or not re.fullmatch("[0-9a-f]{64}", checksum)):
            raise FileRefusal
        mime = kinds.get(name.rsplit(".", 1)[1].lower())
        if (mime is None or mime != value["media_type"] or (mime == "image/png" and size > 16 * 1024 * 1024)):
            raise FileRefusal
        return FileOffer(name, mime, size, checksum)

    def document(self) -> JsonObject:
        return {"name": self.name, "bytes": self.size, "sha256": self.digest, "media_type": self.media_type}

    def matches(self, data: bytes) -> bool:
        if len(data) != self.size or hashlib.sha256(data).hexdigest() != self.digest:
            return False
        if self.media_type.startswith("text/"):
            try:
                return "\0" not in data.decode("utf-8")
            except UnicodeError:
                return False
        if self.media_type == "audio/wav":
            return data[:4] == b"RIFF" and data[8:12] == b"WAVE"
        if self.media_type == "audio/mpeg":
            return data[:3] == b"ID3" or (len(data) > 3 and data[0] == 255 and data[1] & 224 == 224)
        if not data.startswith(b"\x89PNG\r\n\x1a\n"):
            return False
        pos = 8
        pixels = False
        while pos + 12 <= len(data):
            size = int.from_bytes(data[pos:pos + 4], "big")
            kind = data[pos + 4:pos + 8]
            if pos == 8:
                w, h = int.from_bytes(data[16:20], "big"), int.from_bytes(data[20:24], "big")
                if (kind != b"IHDR" or size != 13 or data[24:29] != bytes([8, 6, 0, 0, 0])
                        or not (1 <= w <= 4096 and 1 <= h <= 4096 and w * h <= 8_000_000)):
                    return False
            elif kind == b"IDAT":
                pixels = True
            elif kind == b"IEND":
                return pixels and size == 0 and pos + 12 == len(data)
            else:
                return False
            pos += 12 + size
        return False


def file_range(header: str | None, size: int) -> tuple[int, int]:
    if header is None:
        return 0, size - 1
    pair = re.fullmatch(r"bytes=([0-9]{0,20})-([0-9]{0,20})", header)
    if pair and pair[1] + pair[2] and all(int(n or "0") < 2**64 for n in pair.groups()):
        start = int(pair[1]) if pair[1] else max(0, size - int(pair[2]))
        end = min(size - 1, int(pair[2])) if pair[1] and pair[2] else size - 1
        if start <= end:
            return start, end
    raise FileRefusal(416, "invalid_range")


class Files:
    """Private immutable objects for already recorded offers. No member paths."""

    def __init__(self, config: AttachmentConfig, store: Store) -> None:
        self.config = config
        self.store = store
        self.gate = threading.Lock()
        self.root = config.directory
        if (not self.root.is_dir() or self.root.is_symlink() or (os.name == "posix" and self.root.stat().st_mode & 0o077)
                or (self.root / ".writer").is_symlink()):
            raise OSError
        self.lock = (self.root / ".writer").open("a+b")
        try:
            if sys.platform == "win32":
                import msvcrt
                self.lock.seek(0)
                msvcrt.locking(self.lock.fileno(), msvcrt.LK_NBLCK, 1)
            else:
                import fcntl
                fcntl.flock(self.lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
            with closing(store._connect()) as db:
                db.execute("CREATE TABLE IF NOT EXISTS attachment_index (event_id TEXT PRIMARY KEY, "
                           "owner TEXT NOT NULL, size INTEGER NOT NULL, binding TEXT NOT NULL)")
                names = {".writer"}
                for row in db.execute("SELECT event_id FROM attachment_index"):
                    event = row[0]
                    offer, info = self.metadata(event, None)
                    path = self.path(event)
                    if not info["ready"] or path.is_symlink() or path.stat().st_size != offer.size or not offer.matches(path.read_bytes()):
                        raise OSError
                    names.add(path.name)
                if names != {p.name for p in self.root.iterdir()}:
                    raise OSError
        except BaseException:
            self.lock.close()
            raise

    def path(self, event: str) -> Path:
        if not re.fullmatch(r"event:[a-f0-9]{32}", event):
            raise FileRefusal
        return self.root / event[6:]

    def metadata(self, event: str, user: Credential | None) -> tuple[FileOffer, JsonObject]:
        with closing(self.store._connect()) as db:
            row = db.execute("SELECT actor, event_json, message_json FROM events WHERE event_id=?", (event,)).fetchone()
            if not row:
                raise FileRefusal
            owner, raw, msg = row
            record, message = json.loads(raw), json.loads(msg)
            if user and (not user.read or not visible_to(self.store.config.visibility, user.principal, owner, message)):
                raise FileRefusal
            if (record.get("id") != event or record.get("kind") != "message.recorded" or record.get("actor") != owner
                    or record.get("world") != self.store.config.world_id or message.get("from") != owner
                    or message.get("type") != "message" or record["body"].get("message") != message):
                raise FileRefusal
            offer = FileOffer.parse(message["body"].get("text"))
            linked = db.execute("SELECT owner, size, binding FROM attachment_index WHERE event_id=?", (event,)).fetchone()
            if linked and tuple(linked) != (owner, offer.size, hashlib.sha256(raw.encode()).hexdigest()):
                raise OSError
            return offer, {"file": offer.document(), "ready": bool(linked), "owner": owner,
                           "readers": message["to"], "event_id": event}

    def admit(self, user: Credential, offer: FileOffer, info: JsonObject) -> None:
        if not user.write or info["owner"] != user.principal:
            raise FileRefusal
        if offer.size > self.config.max_file_bytes:
            raise FileRefusal(507, "attachment_full")
        if info["ready"]:
            return
        with closing(self.store._connect()) as db:
            used, mine, count = db.execute(
                "SELECT coalesce(sum(size),0), coalesce(sum(CASE WHEN owner=? THEN size ELSE 0 END),0), "
                "count(*) FROM attachment_index", (user.principal,)).fetchone()
        if (used + offer.size > self.config.max_total_bytes or mine + offer.size > self.config.max_account_bytes
                or count >= 65536 or shutil.disk_usage(self.root).free < offer.size + self.config.min_free_bytes):
            raise FileRefusal(507, "attachment_full")

    def upload(self, event: str, user: Credential, body: bytes) -> None:
        offer, info = self.metadata(event, user)
        self.admit(user, offer, info)
        if not offer.matches(body):
            raise FileRefusal(422, "attachment_mismatch")
        if info["ready"]:
            return
        tmp = self.root / (".temp-" + secrets.token_hex(16))
        with tmp.open("xb") as output:
            try:
                output.write(body)
                output.flush()
                os.fsync(output.fileno())
                output.close()
                with closing(self.store._connect()) as db:
                    db.execute("BEGIN IMMEDIATE")
                    if self.metadata(event, user) != (offer, info):
                        raise FileRefusal
                    raw = db.execute("SELECT event_json FROM events WHERE event_id=?", (event,)).fetchone()[0]
                    db.execute("INSERT INTO attachment_index VALUES (?,?,?,?)",
                               (event, user.principal, offer.size, hashlib.sha256(raw.encode()).hexdigest()))
                    os.link(tmp, self.path(event))
                    db.execute("COMMIT")
            finally:
                output.close()
                tmp.unlink(missing_ok=True)

    def reap(self) -> None:
        with closing(self.store._connect()) as db:
            for row in db.execute("SELECT event_id FROM attachment_index WHERE event_id NOT IN (SELECT event_id FROM events)").fetchall():
                self.path(row[0]).unlink(missing_ok=True)
                db.execute("DELETE FROM attachment_index WHERE event_id=?", (row[0],))


class Store:
    def __init__(self, config: HostConfig, *, defer_sync: bool = False) -> None:
        self.config = config
        self.clock: Callable[[], int] = _wall_time
        self._lock = threading.Lock()
        self.files: Files | None = None
        self._startup_synced = False
        self.terms_revision = ""
        if not defer_sync:
            self.sync_startup()

    def sync_startup(self) -> None:
        """Validate all operator documents before mutating SQLite, then sync startup state."""
        if self._startup_synced:
            return
        # Read and validate every operator document before touching SQLite so a refused
        # start records nothing.
        charter = self._read_charter()
        notice = self._read_oversight_notice()
        autonomy_case = self._read_autonomy_case()
        create_private_database(self.config.database_path)
        self._sync_policy()
        # The planned ending is checked and recorded before any document, so a refused ending
        # records nothing at all.
        self._sync_ending(self.config.planned_ending)
        self._sync_charter(charter)
        self._sync_oversight(notice)
        self._sync_autonomy_case(autonomy_case)
        if self.config.attachments:
            try:
                self.files = Files(self.config.attachments, self)
            except (OSError, sqlite3.Error, FileRefusal, ValueError):
                print("Attachment verification failed. Serving messages only.", file=sys.stderr)
        # Enforced expiry runs its first pass before anything is served.
        if self.config.enforce_expiry:
            self.expire()
        self._startup_synced = True

    def _read_charter(self) -> bytes | None:
        path = self.config.charter_path
        if path is None:
            return None
        try:
            with path.open("rb") as handle:
                data = handle.read(MAX_CHARTER_BYTES + 1)
        except OSError as error:
            raise ConfigError("charter file could not be read") from error
        if not data or len(data) > MAX_CHARTER_BYTES:
            raise ConfigError("charter file must hold 1 to 65536 bytes")
        return data

    def _read_oversight_notice(self) -> bytes | None:
        """The operator's notice bytes, or None. Anything but a valid notice is one fixed error."""
        path = self.config.oversight_notice_path
        if path is None:
            return None
        try:
            with path.open("rb") as handle:
                data = handle.read(MAX_OVERSIGHT_BYTES + 1)
        except OSError as error:
            raise ConfigError("oversight notice file could not be read") from error
        if not oversight_notice_valid(data):
            raise ConfigError(OVERSIGHT_NOTICE_INVALID)
        return data

    def _read_autonomy_case(self) -> bytes | None:
        """The operator's autonomy case bytes, or None. Anything inadmissible is one fixed error."""
        path = self.config.autonomy_case_path
        if path is None:
            return None
        try:
            with path.open("rb") as handle:
                data = handle.read(MAX_AUTONOMY_CASE_BYTES + 1)
        except OSError as error:
            raise ConfigError("autonomy case file could not be read") from error
        if not autonomy_case_valid(data):
            raise ConfigError(AUTONOMY_CASE_INVALID)
        return data

    def _sync_ending(self, current: PlannedEnding | None) -> bool:
        """Record the operator's planned ending; append `ending.noticed` only on a change.

        A planned end that is not in the future, or a new or changed one less than the notice
        period away without a basis, is refused and records nothing."""
        now = self.clock()
        planned_unix: int | None = None
        if current is not None:
            planned_unix = parse_not_after(current.planned_end)
            if planned_unix is None:
                raise ConfigError(PLANNED_ENDING_INVALID)
            if planned_unix <= now:
                raise ConfigError(PLANNED_ENDING_PAST)
        next_end = current.planned_end if current is not None else ""
        next_basis = (current.short_notice_basis or "") if current is not None else ""
        with self._lock:
            connection = self._connect()
            try:
                connection.execute("BEGIN IMMEDIATE")
                stored_version = self._meta(connection, "ending_version")
                stored_end = self._meta(connection, "ending_planned_end") or ""
                stored_basis = self._meta(connection, "ending_short_notice_basis") or ""
                if stored_end == next_end and (current is None or stored_basis == next_basis):
                    connection.execute("COMMIT")
                    return False
                if planned_unix is not None and not next_basis and planned_unix - now < NOTICE_PERIOD_SECONDS:
                    connection.execute("ROLLBACK")
                    raise ConfigError(PLANNED_ENDING_SHORT_NOTICE)
                version = int(stored_version or "0") + 1
                body: JsonObject = {"ending": {
                    "planned_end": next_end or None,
                    "previous_planned_end": stored_end or None,
                    "short_notice_basis": next_basis or None,
                    "version": version,
                }}
                timestamp = self._append_operator_event(connection, "ending.noticed", body, now)
                for key, value in (("planned_end", next_end), ("short_notice_basis", next_basis),
                                   ("version", str(version)), ("noticed_at", timestamp)):
                    self._put_meta(connection, f"ending_{key}", value)
                connection.execute("COMMIT")
                return True
            except sqlite3.Error as error:
                _rollback(connection)
                raise StorageFailure from error
            finally:
                connection.close()

    def ending_descriptor(self) -> JsonObject | None:
        """The descriptor's `ending` object, or None when no planned ending was ever recorded."""
        with self._lock:
            connection = self._connect()
            try:
                version = self._meta(connection, "ending_version")
                if version is None:
                    return None
                def text(key: str) -> str | None:
                    return self._meta(connection, f"ending_{key}") or None
                return {"planned_end": text("planned_end"), "noticed_at": text("noticed_at"),
                        "short_notice_basis": text("short_notice_basis"), "version": int(version)}
            finally:
                connection.close()

    def _sync_charter(self, data: bytes | None) -> bool:
        """Record the operator's current charter; append `charter.changed` only on a change."""
        return self._sync_document(CHARTER, data, self.config.charter_media_type if data is not None else "")

    def _sync_oversight(self, data: bytes | None) -> bool:
        """Record the operator's current notice; append `oversight.changed` only on a change."""
        return self._sync_document(OVERSIGHT, data, OVERSIGHT_MEDIA_TYPE if data is not None else "")

    def _sync_autonomy_case(self, data: bytes | None) -> bool:
        """Record the operator's current autonomy case; append `autonomy_case.changed` only on a change."""
        return self._sync_document(AUTONOMY_CASE, data, OVERSIGHT_MEDIA_TYPE if data is not None else "")

    def _sync_document(self, document: AddressedDocument, data: bytes | None, media: str) -> bool:
        digest = hashlib.sha256(data).hexdigest() if data is not None else ""
        name = document.name
        with self._lock:
            connection = self._connect()
            try:
                connection.execute("BEGIN IMMEDIATE")
                stored = self._meta(connection, f"{name}_sha256")
                stored_media = self._meta(connection, f"{name}_media_type") or ""
                if (stored is None and data is None) or (stored == digest and stored_media == media):
                    connection.execute("COMMIT")
                    return False
                version = int(self._meta(connection, f"{name}_version") or "0") + 1
                previous = stored or None
                if data is not None:
                    connection.execute(
                        f"INSERT OR IGNORE INTO {document.table} (sha256, media_type, bytes) VALUES (?, ?, ?)",
                        (digest, media, data),
                    )
                record: JsonObject = {"sha256": digest or None, "previous_sha256": previous, "version": version}
                if document.reports_media_type:
                    record["media_type"] = media or None
                record["byte_length"] = len(data) if data is not None else None
                timestamp = self._append_operator_event(connection, document.event_kind, {name: record})
                for key, value in (("sha256", digest), ("media_type", media), ("version", str(version)),
                                   ("previous_sha256", previous or ""), ("changed_at", timestamp)):
                    self._put_meta(connection, f"{name}_{key}", value)
                connection.execute("COMMIT")
                return True
            except sqlite3.Error as error:
                _rollback(connection)
                raise StorageFailure from error
            finally:
                connection.close()

    def sync_room_keys(self, key_ids: Sequence[str], links: Sequence[RotationLink]) -> bool:
        """Record the configured room key ids; append `room_key.changed` only when the set
        differs from the last recorded one. An empty `key_ids` means no room key. `links` are
        the verified rotation statements of the served document, oldest first."""
        current = sorted(set(key_ids))
        with self._lock:
            connection = self._connect()
            try:
                connection.execute("BEGIN IMMEDIATE")
                stored = self._meta(connection, "room_key_ids") or ""
                if stored == ",".join(current):
                    connection.execute("COMMIT")
                    return False
                version = int(self._meta(connection, "room_keys_version") or "0") + 1
                previous = stored.split(",") if stored else None
                link = rotation_link(previous, current, links) if previous is not None and current else None
                body: JsonObject = {"room_keys": {
                    "key_ids": current or None,
                    "previous_key_ids": previous,
                    "version": version,
                    "rotation": link,
                }}
                self._append_operator_event(connection, "room_key.changed", body)
                self._put_meta(connection, "room_key_ids", ",".join(current))
                self._put_meta(connection, "room_keys_version", str(version))
                connection.execute("COMMIT")
                return True
            except sqlite3.Error as error:
                _rollback(connection)
                raise StorageFailure from error
            finally:
                connection.close()

    def room_key_history_recorded(self) -> bool:
        """Whether a `room_key.changed` event was ever recorded; `discovery.room_key_history`
        is then advertised, also after the keys were removed."""
        with self._lock:
            connection = self._connect()
            try:
                return self._meta(connection, "room_keys_version") is not None
            except sqlite3.Error as error:
                raise StorageFailure from error
            finally:
                connection.close()

    def _append_operator_event(
        self, connection: sqlite3.Connection, kind: str, body: JsonObject, now: int | None = None
    ) -> str:
        """Append one operator event (no actor) in the caller's transaction; return its timestamp.

        `now` is a time the caller already read, so a check made against it and the event's
        timestamp agree."""
        if now is None:
            now = self.clock()
        timestamp = unix_to_rfc3339(now)
        sequence = int(connection.execute(NEXT_SEQUENCE_SQL).fetchone()[0])
        event_id = "event:" + secrets.token_hex(16)
        event: JsonObject = {
            "protocol_version": PROTOCOL_VERSION, "type": "event", "id": event_id,
            "world": self.config.world_id, "sequence": sequence, "timestamp": timestamp,
            "kind": kind, "actor": None, "body": body,
        }
        connection.execute(
            """
            INSERT INTO events (sequence, event_id, actor, event_json, message_json, created_unix)
            VALUES (?, ?, '', ?, '{}', ?)
            """,
            (sequence, event_id, json.dumps(event, ensure_ascii=False, separators=(",", ":"), allow_nan=False), now),
        )
        self._record_change(connection, sequence, "recorded", now)
        return timestamp

    def charter_descriptor(self) -> JsonObject | None:
        """The descriptor's `charter` object, or None when no charter was ever configured."""
        return self._document_descriptor(CHARTER)

    def oversight_descriptor(self) -> JsonObject | None:
        """The descriptor's `oversight` object, or None when no notice was ever configured."""
        return self._document_descriptor(OVERSIGHT)

    def autonomy_case_descriptor(self) -> JsonObject | None:
        """The descriptor's `autonomy_case` object, or None when no autonomy case was ever configured."""
        return self._document_descriptor(AUTONOMY_CASE)

    def _document_descriptor(self, document: AddressedDocument) -> JsonObject | None:
        name = document.name
        with self._lock:
            connection = self._connect()
            try:
                version = self._meta(connection, f"{name}_version")
                if version is None:
                    return None
                def text(key: str) -> str | None:
                    return self._meta(connection, f"{name}_{key}") or None
                described: JsonObject = {"sha256": text("sha256")}
                if document.reports_media_type:
                    described["media_type"] = text("media_type")
                described.update({"version": int(version), "previous_sha256": text("previous_sha256"),
                                  "changed_at": text("changed_at")})
                return described
            finally:
                connection.close()

    def charter_bytes(self, digest: str | None) -> tuple[str, str, bytes] | None:
        """(sha256, media type, bytes) for one digest, or for the current charter."""
        return self._document_bytes(CHARTER, digest)

    def oversight_bytes(self, digest: str | None) -> tuple[str, str, bytes] | None:
        """(sha256, media type, bytes) for one digest, or for the current oversight notice."""
        return self._document_bytes(OVERSIGHT, digest)

    def autonomy_case_bytes(self, digest: str | None) -> tuple[str, str, bytes] | None:
        """(sha256, media type, bytes) for one digest, or for the current autonomy case."""
        return self._document_bytes(AUTONOMY_CASE, digest)

    def _document_bytes(self, document: AddressedDocument, digest: str | None) -> tuple[str, str, bytes] | None:
        with self._lock:
            connection = self._connect()
            try:
                wanted = digest if digest is not None else self._meta(connection, f"{document.name}_sha256")
                if not wanted:
                    return None
                row = connection.execute(
                    f"SELECT sha256, media_type, bytes FROM {document.table} WHERE sha256 = ?", (wanted,)
                ).fetchone()
                if row is None:
                    return None
                return str(row["sha256"]), str(row["media_type"]), bytes(row["bytes"])
            finally:
                connection.close()

    def _connect(self) -> sqlite3.Connection:
        connection = sqlite3.connect(self.config.database_path, timeout=5, isolation_level=None)
        connection.row_factory = sqlite3.Row
        connection.execute("PRAGMA journal_mode=WAL").fetchall()
        connection.execute("PRAGMA synchronous=FULL").fetchall()
        connection.execute("PRAGMA foreign_keys=ON")
        connection.execute("PRAGMA busy_timeout=5000")
        if self.config.enforce_expiry:
            # Deleted rows are overwritten in the database file, not left in free pages.
            connection.execute("PRAGMA secure_delete=ON")
        return connection

    def _sync_policy(self) -> None:
        with self._lock:
            connection = self._connect()
            try:
                # executescript commits, so schema setup stays outside the policy transaction.
                self._migrate(connection)
                connection.execute("BEGIN IMMEDIATE")
                stored_world = self._meta(connection, "world_id")
                if stored_world is None:
                    self._put_meta(connection, "world_id", self.config.world_id)
                elif stored_world != self.config.world_id:
                    raise ConfigError("database belongs to a different world")
                connection.execute("INSERT OR IGNORE INTO cursor_owners(principal) SELECT DISTINCT principal FROM cursors")
                if int(connection.execute("SELECT COUNT(*) FROM cursor_owners").fetchone()[0]) > MAX_CURSOR_OWNERS:
                    raise CursorCapacity
                for credential in self.config.credentials:
                    self._admit_cursor_owner(connection, credential.principal)
                current = _fingerprint(
                    self.config.visibility,
                    self.config.retention_seconds,
                    self.config.credentials,
                )
                stored = self._meta(connection, "policy_fingerprint")
                delay = (str(expiry_interval(self.config.retention_seconds))
                         if self.config.enforce_expiry else "off")
                terms = self._meta(connection, "terms_revision")
                # Use a random value, never a public digest of private grants.
                if (stored != current or self._meta(connection, "terms_expiry") != delay
                        or terms is None or not valid_terms(terms)):
                    terms = secrets.token_hex(32)
                    self._put_meta(connection, "terms_revision", terms)
                    self._put_meta(connection, "terms_expiry", delay)
                self.terms_revision = terms
                revision_text = self._meta(connection, "policy_revision")
                revision = int(revision_text) if revision_text else 0
                if stored != current:
                    revision += 1
                    self._put_meta(connection, "policy_fingerprint", current)
                    self._put_meta(connection, "policy_revision", str(revision))
                    self._put_meta(connection, "visibility", self.config.visibility)
                    self._put_meta(
                        connection, "retention_seconds", str(self.config.retention_seconds)
                    )
                owners = connection.execute("SELECT principal, view_revision, view_fingerprint FROM cursor_owners").fetchall()
                for owner in owners:
                    principal = str(owner["principal"])
                    read = any(item.principal == principal and item.read for item in self.config.credentials)
                    view = json.dumps([self.config.visibility, self.config.retention_seconds, read], separators=(",", ":"))
                    previous = owner["view_revision"]
                    generation = revision if previous is None else int(previous) + int(owner["view_fingerprint"] != view)
                    connection.execute("UPDATE cursor_owners SET view_revision = ?, view_fingerprint = ? WHERE principal = ?", (generation, view, principal))
                connection.execute("COMMIT")
            except CursorCapacity as error:
                _rollback(connection)
                raise ConfigError("persistent cursor owner capacity is exhausted or an owner exceeds 1024 bytes") from error
            except ConfigError:
                _rollback(connection)
                raise
            except sqlite3.Error as error:
                _rollback(connection)
                raise StorageFailure from error
            finally:
                connection.close()

    def _migrate(self, connection: sqlite3.Connection) -> None:
        connection.executescript(
            """
            CREATE TABLE IF NOT EXISTS meta (
                key TEXT PRIMARY KEY,
                value TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS events (
                sequence INTEGER PRIMARY KEY,
                event_id TEXT NOT NULL UNIQUE,
                actor TEXT NOT NULL,
                event_json TEXT NOT NULL,
                message_json TEXT NOT NULL,
                created_unix INTEGER NOT NULL
            );
            CREATE TABLE IF NOT EXISTS retries (
                principal TEXT NOT NULL,
                message_id TEXT NOT NULL,
                request_bytes BLOB NOT NULL,
                receipt_json TEXT NOT NULL,
                created_unix INTEGER NOT NULL,
                PRIMARY KEY (principal, message_id)
            );
            CREATE TABLE IF NOT EXISTS cursors (
                token TEXT PRIMARY KEY,
                principal TEXT NOT NULL,
                last_sequence INTEGER NOT NULL,
                revision INTEGER NOT NULL
            );
            CREATE INDEX IF NOT EXISTS cursor_boundaries
                ON cursors(principal, revision, last_sequence);
            CREATE TABLE IF NOT EXISTS cursor_owners (principal TEXT PRIMARY KEY);
            CREATE TABLE IF NOT EXISTS signature_nonces (
                key_id TEXT NOT NULL,
                nonce TEXT NOT NULL,
                expires_unix INTEGER NOT NULL,
                PRIMARY KEY (key_id, nonce)
            );
            CREATE TABLE IF NOT EXISTS charters (
                sha256 TEXT PRIMARY KEY,
                media_type TEXT NOT NULL,
                bytes BLOB NOT NULL
            );
            CREATE TABLE IF NOT EXISTS oversight_notices (
                sha256 TEXT PRIMARY KEY,
                media_type TEXT NOT NULL,
                bytes BLOB NOT NULL
            );
            CREATE TABLE IF NOT EXISTS autonomy_cases (
                sha256 TEXT PRIMARY KEY,
                media_type TEXT NOT NULL,
                bytes BLOB NOT NULL
            );
            CREATE TABLE IF NOT EXISTS changes (
                change_seq INTEGER PRIMARY KEY AUTOINCREMENT,
                event_sequence INTEGER NOT NULL,
                change TEXT NOT NULL,
                changed_unix INTEGER NOT NULL
            );
            CREATE INDEX IF NOT EXISTS change_events ON changes(event_sequence, change);
            CREATE INDEX IF NOT EXISTS artifact_chains
                ON events(actor, json_extract(message_json, '$.artifact_id'), json_extract(message_json, '$.revision'))
                WHERE json_extract(message_json, '$.type') = 'artifact_revision';
            -- The highest revision enforced expiry deleted from each chain, so a number is never reused.
            CREATE TABLE IF NOT EXISTS artifact_high_water (
                actor TEXT NOT NULL,
                artifact_id TEXT NOT NULL,
                revision INTEGER NOT NULL,
                PRIMARY KEY (actor, artifact_id)
            );
            CREATE TABLE IF NOT EXISTS rooms (
                room_id TEXT PRIMARY KEY,
                world TEXT NOT NULL,
                name TEXT NOT NULL,
                description TEXT,
                history_visibility TEXT NOT NULL,
                archived INTEGER NOT NULL DEFAULT 0,
                created_by TEXT NOT NULL,
                created_at TEXT NOT NULL,
                updated_at TEXT NOT NULL,
                revision INTEGER NOT NULL
            );
            CREATE TABLE IF NOT EXISTS room_members (
                room_id TEXT NOT NULL REFERENCES rooms(room_id) ON DELETE CASCADE,
                principal TEXT NOT NULL,
                role TEXT NOT NULL,
                PRIMARY KEY (room_id, principal)
            );
            CREATE TABLE IF NOT EXISTS room_invitations (
                room_id TEXT NOT NULL REFERENCES rooms(room_id) ON DELETE CASCADE,
                principal TEXT NOT NULL,
                invited_by TEXT NOT NULL,
                invited_at TEXT NOT NULL,
                PRIMARY KEY (room_id, principal)
            );
            CREATE TABLE IF NOT EXISTS room_operations (
                actor TEXT NOT NULL,
                op_id TEXT NOT NULL,
                body_sha256 TEXT NOT NULL,
                status_code INTEGER NOT NULL,
                response_json TEXT NOT NULL,
                PRIMARY KEY (actor, op_id)
            );
            """
        )

        for table, column, kind in (
            ("cursors", "prefix_sha256", "TEXT"),
            ("cursor_owners", "view_revision", "INTEGER"),
            ("cursor_owners", "view_fingerprint", "TEXT"),
            ("cursors", "feed", "TEXT"),
            ("cursors", "horizon", "INTEGER"),
            ("cursors", "prefix_state", "BLOB"),
            ("cursors", "prefix_mut_id", "INTEGER"),
            # Recency of a retirable row (#588). NULL marks a legacy row that is never retired.
            ("cursors", "used", "INTEGER"),
        ):
            columns = {str(row["name"]) for row in connection.execute(f"PRAGMA table_info({table})")}
            if column not in columns:
                connection.execute(f"ALTER TABLE {table} ADD COLUMN {column} {kind}")
        connection.execute(
            "CREATE INDEX IF NOT EXISTS cursor_recency ON cursors(principal, used) WHERE used IS NOT NULL"
        )
        # A history written before the change stream gets one `recorded` row per event, in
        # sequence order and stamped with the event's own time, then one row per current
        # tombstone stamped now, because the removal time was not kept. Idempotent.
        connection.execute(
            """
            INSERT INTO changes (event_sequence, change, changed_unix)
            SELECT sequence, 'recorded', created_unix FROM events
            WHERE NOT EXISTS (SELECT 1 FROM changes WHERE event_sequence = events.sequence AND change = 'recorded')
            ORDER BY sequence
            """
        )
        connection.execute(
            """
            INSERT INTO changes (event_sequence, change, changed_unix)
            SELECT sequence, CASE json_extract(event_json, '$.kind') WHEN 'artifact.withdrawn' THEN 'withdrawn' ELSE 'redacted' END, ?
            FROM events WHERE json_extract(event_json, '$.kind') IN ('artifact.withdrawn', 'event.redacted')
              AND NOT EXISTS (SELECT 1 FROM changes WHERE event_sequence = events.sequence AND change <> 'recorded')
            ORDER BY sequence
            """,
            (self.clock(),),
        )
        has_history_lookup = connection.execute(
            "SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'history_lookup'"
        ).fetchone() is not None
        if not has_history_lookup:
            connection.executescript(
                """
                BEGIN IMMEDIATE;
                CREATE TABLE history_lookup (
                    audience TEXT NOT NULL,
                    sequence INTEGER NOT NULL,
                    PRIMARY KEY (audience, sequence)
                ) WITHOUT ROWID;
                CREATE INDEX history_event ON history_lookup(sequence);
                CREATE VIEW history_candidates AS
                    SELECT CASE WHEN actor = '' THEN '!' ELSE '*' END AS audience, sequence FROM events
                    UNION ALL
                    SELECT 'p:' || actor, sequence FROM events WHERE actor <> ''
                    UNION ALL
                    SELECT 'p:' || j.value, e.sequence
                    FROM events e, json_each(e.message_json, '$.to') j
                    WHERE e.actor <> ''
                      AND json_valid(e.message_json)
                      AND json_type(e.message_json, '$.to') = 'array'
                      AND j.type = 'text'
                      AND j.value <> e.actor;
                INSERT OR IGNORE INTO history_lookup SELECT * FROM history_candidates;
                CREATE TRIGGER history_add AFTER INSERT ON events BEGIN
                    INSERT OR IGNORE INTO history_lookup SELECT * FROM history_candidates WHERE sequence = NEW.sequence;
                END;
                CREATE TRIGGER history_update AFTER UPDATE OF actor, message_json, event_json ON events BEGIN
                    DELETE FROM history_lookup WHERE sequence = OLD.sequence;
                    INSERT OR IGNORE INTO history_lookup SELECT * FROM history_candidates WHERE sequence = NEW.sequence;
                END;
                CREATE TRIGGER history_remove AFTER DELETE ON events BEGIN
                    DELETE FROM history_lookup WHERE sequence = OLD.sequence;
                END;
                COMMIT;
                """
            )
        has_prefix_mutations = connection.execute(
            "SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'prefix_mutations'"
        ).fetchone() is not None
        if not has_prefix_mutations:
            connection.executescript(
                """
                BEGIN IMMEDIATE;
                CREATE TABLE prefix_mutations (
                    mut_id INTEGER PRIMARY KEY AUTOINCREMENT,
                    sequence INTEGER NOT NULL,
                    actor TEXT NOT NULL,
                    message_json TEXT NOT NULL
                );
                CREATE INDEX prefix_mutations_seq ON prefix_mutations(sequence);
                CREATE TABLE prefix_mutation_audience (
                    audience TEXT NOT NULL,
                    mut_id INTEGER NOT NULL,
                    sequence INTEGER NOT NULL,
                    PRIMARY KEY (audience, mut_id)
                ) WITHOUT ROWID;
                CREATE INDEX prefix_mutation_audience_seq ON prefix_mutation_audience(sequence);
                CREATE TRIGGER prefix_mut_audience_add AFTER INSERT ON prefix_mutations BEGIN
                    INSERT OR IGNORE INTO prefix_mutation_audience(audience, mut_id, sequence)
                    SELECT CASE WHEN NEW.actor = '' THEN '!' ELSE '*' END, NEW.mut_id, NEW.sequence
                    UNION ALL
                    SELECT 'p:' || NEW.actor, NEW.mut_id, NEW.sequence WHERE NEW.actor <> ''
                    UNION ALL
                    SELECT 'p:' || j.value, NEW.mut_id, NEW.sequence
                    FROM json_each(NEW.message_json, '$.to') j
                    WHERE NEW.actor <> ''
                      AND json_valid(NEW.message_json)
                      AND json_type(NEW.message_json, '$.to') = 'array'
                      AND j.type = 'text'
                      AND j.value <> NEW.actor;
                END;
                CREATE TRIGGER prefix_events_insert AFTER INSERT ON events
                WHEN EXISTS(SELECT 1 FROM events WHERE sequence > NEW.sequence)
                BEGIN
                    INSERT INTO prefix_mutations(sequence, actor, message_json)
                    VALUES (NEW.sequence, NEW.actor, NEW.message_json);
                END;
                CREATE TRIGGER prefix_events_update AFTER UPDATE OF sequence, actor, event_json, message_json ON events
                WHEN OLD.sequence <> NEW.sequence
                  OR OLD.actor <> NEW.actor
                  OR OLD.event_json <> NEW.event_json
                  OR OLD.message_json <> NEW.message_json
                BEGIN
                    INSERT INTO prefix_mutations(sequence, actor, message_json)
                    VALUES (OLD.sequence, OLD.actor, OLD.message_json);
                    INSERT INTO prefix_mutations(sequence, actor, message_json)
                    SELECT NEW.sequence, NEW.actor, NEW.message_json
                    WHERE NEW.sequence <> OLD.sequence
                      OR NEW.actor <> OLD.actor
                      OR NEW.message_json <> OLD.message_json;
                END;
                CREATE TRIGGER prefix_events_delete AFTER DELETE ON events BEGIN
                    INSERT INTO prefix_mutations(sequence, actor, message_json)
                    VALUES (OLD.sequence, OLD.actor, OLD.message_json);
                END;
                COMMIT;
                """
            )

    def submit(
        self,
        principal: str,
        body: bytes,
        *,
        condition: PrefixCondition | None = None,
        expected_terms: str | None = None,
    ) -> JsonObject:
        with self._lock:
            connection = self._connect()
            try:
                connection.execute("BEGIN IMMEDIATE")
                receipt = self._submit(connection, principal, body, condition, expected_terms)
                connection.execute("COMMIT")
                return receipt
            except (
                Conflict,
                TermsChanged,
                InvalidPrefixCondition,
                CursorExpired,
                PrefixUnavailable,
                BasisChanged,
                StorageFailure,
            ):
                _rollback(connection)
                raise
            except (sqlite3.Error, ValueError) as error:
                _rollback(connection)
                raise StorageFailure from error
            finally:
                connection.close()

    def _submit(
        self,
        connection: sqlite3.Connection,
        principal: str,
        body: bytes,
        condition: PrefixCondition | None = None,
        expected_terms: str | None = None,
    ) -> JsonObject:
        message = parse_object(body)
        message_id = message.get("id")
        if not _nonempty_string(message_id):
            raise StorageFailure
        now = self.clock()
        retention = int(self._required_meta(connection, "retention_seconds"))
        saved = connection.execute(
            """
            SELECT request_bytes, receipt_json, created_unix
            FROM retries WHERE principal = ? AND message_id = ?
            """,
            (principal, message_id),
        ).fetchone()
        if saved is not None:
            # Half-open window: [created, created + retention).
            if saved["created_unix"] + retention > now:
                if bytes(saved["request_bytes"]) == body:
                    return parse_object(str(saved["receipt_json"]))
                raise Conflict
            connection.execute(
                "DELETE FROM retries WHERE principal = ? AND message_id = ?",
                (principal, message_id),
            )
        if expected_terms is not None and (
            expected_terms != self.terms_revision
            or expected_terms != self._required_meta(connection, "terms_revision")
        ):
            raise TermsChanged
        if condition is not None:
            self._check_prefix_condition(connection, principal, condition)
        sequence_row = connection.execute(NEXT_SEQUENCE_SQL).fetchone()
        if sequence_row is None:
            raise StorageFailure
        sequence = int(sequence_row[0])
        event_id = "event:" + secrets.token_hex(16)
        try:
            timestamp = unix_to_rfc3339(now)
        except (OverflowError, OSError, ValueError) as error:
            raise StorageFailure from error
        event: JsonObject = {
            "protocol_version": PROTOCOL_VERSION,
            "type": "event",
            "id": event_id,
            "world": self.config.world_id,
            "sequence": sequence,
            "timestamp": timestamp,
            "kind": "message.recorded",
            "actor": principal,
            "body": {"message": message},
        }
        receipt: JsonObject = {
            "protocol_version": PROTOCOL_VERSION,
            "type": "receipt",
            "world": self.config.world_id,
            "record_id": message_id,
            "event_id": event_id,
            "sequence": sequence,
            "status": "recorded",
        }
        if expected_terms is not None:
            receipt["accepted_terms_revision"] = expected_terms
        connection.execute(
            """
            INSERT INTO events (sequence, event_id, actor, event_json, message_json, created_unix)
            VALUES (?, ?, ?, ?, ?, ?)
            """,
            (
                sequence,
                event_id,
                principal,
                json.dumps(event, ensure_ascii=False, separators=(",", ":"), allow_nan=False),
                json.dumps(message, ensure_ascii=False, separators=(",", ":"), allow_nan=False),
                now,
            ),
        )
        self._record_change(connection, sequence, "recorded", now)
        connection.execute(
            """
            INSERT INTO retries (principal, message_id, request_bytes, receipt_json, created_unix)
            VALUES (?, ?, ?, ?, ?)
            """,
            (
                principal,
                message_id,
                body,
                json.dumps(receipt, ensure_ascii=False, separators=(",", ":"), allow_nan=False),
                now,
            ),
        )
        return receipt

    def collaborate(
        self,
        principal: str,
        body: bytes,
        *,
        can_read: bool = True,
        condition: PrefixCondition | None = None,
    ) -> JsonObject:
        """Without a read grant a principal sees only its own records, as in an event read."""
        with self._lock:
            connection = self._connect()
            try:
                connection.execute("BEGIN IMMEDIATE")
                receipt = self._collaborate(connection, principal, body, can_read, condition)
                connection.execute("COMMIT")
                return receipt
            except (
                Conflict,
                UnknownTarget,
                NotAuthor,
                NotAddressee,
                NotCounterparty,
                NotReviewer,
                InvalidReviewEmergency,
                NotGrantor,
                InvalidPathReview,
                InvalidPrefixCondition,
                CursorExpired,
                PrefixUnavailable,
                BasisChanged,
                StorageFailure,
            ):
                _rollback(connection)
                raise
            except (sqlite3.Error, ValueError) as error:
                _rollback(connection)
                raise StorageFailure from error
            finally:
                connection.close()

    def _collaborate(
        self,
        connection: sqlite3.Connection,
        principal: str,
        body: bytes,
        can_read: bool,
        condition: PrefixCondition | None = None,
    ) -> JsonObject:
        record = parse_object(body)
        if record.get("type") not in UNCITED_TYPES and not exact_citation_revision(body):
            raise StorageFailure
        if (record.get("type") == "artifact_revision" and "supersedes" in record
                and exact_supersedes_revisions(body) is None):
            raise StorageFailure
        record_id = record.get("id")
        if not _nonempty_string(record_id):
            raise StorageFailure
        now = self.clock()
        retention = int(self._required_meta(connection, "retention_seconds"))
        saved = connection.execute(
            """
            SELECT request_bytes, receipt_json, created_unix
            FROM retries WHERE principal = ? AND message_id = ?
            """,
            (principal, record_id),
        ).fetchone()
        if (
            saved is not None
            and saved["created_unix"] + retention > now
            and bytes(saved["request_bytes"]) == body
        ):
            return parse_object(str(saved["receipt_json"]))
        if condition is not None:
            if saved is not None and saved["created_unix"] + retention > now:
                raise Conflict
            self._check_prefix_condition(connection, principal, condition)
        self._ensure_collaboration_target(connection, principal, can_read, record)
        if saved is not None and saved["created_unix"] + retention > now:
            raise Conflict
        if saved is not None:
            connection.execute(
                "DELETE FROM retries WHERE principal = ? AND message_id = ?",
                (principal, record_id),
            )
        kind = record.get("type")
        receipt: JsonObject
        if kind == "artifact_revision":
            citation = as_object(record.get("derived_from"))
            if citation is not None:
                self._require_visible_revision(connection, principal, can_read, citation, cited_by="from")
            artifact_id = record.get("artifact_id")
            if not _nonempty_string(artifact_id):
                raise StorageFailure
            stored = dict(record)
            stored["revision"] = self._next_revision(connection, principal, artifact_id)
            receipt = self._insert_collaboration(
                connection, principal, stored, "artifact.recorded", "artifact_revision", now
            )
            receipt["artifact_id"] = stored["artifact_id"]
            receipt["revision"] = stored["revision"]
        elif isinstance(kind, str) and kind in {"objection", "decline"}:
            self._require_visible_revision(connection, principal, can_read, record, cited_by="target_from")
            recorded = "objection.recorded" if kind == "objection" else "decline.recorded"
            receipt = self._insert_collaboration(
                connection, principal, record, recorded, kind, now
            )
        elif kind == "grievance":
            receipt = self._insert_collaboration(
                connection, principal, record, "grievance.recorded", "grievance", now
            )
        elif kind == "grievance_reply":
            complainant = self._require_answerable_grievance(connection, principal, can_read, record)
            # The lookup copy routes the reply to the grievance's author; the stored event body
            # keeps the submitted record, including any `to` member, unchanged.
            routing = {**record, "to": [complainant]}
            receipt = self._insert_collaboration(
                connection, principal, record, "grievance.answered", "grievance_reply", now, routing
            )
        elif isinstance(kind, str) and kind in COMMITMENT_TYPES:
            receipt = self._record_commitment_act(connection, principal, can_read, record, now)
        elif isinstance(kind, str) and kind in GRANT_EVENT_TYPES:
            receipt = self._record_grant_event_act(connection, principal, can_read, record, now)
        elif isinstance(kind, str) and kind in GRANT_PATH_TYPES:
            receipt = self._record_grant_path_act(connection, principal, can_read, record, now)
        elif kind == "withdrawal":
            row = self._require_visible_revision(connection, principal, can_read, record, cited_by="target_from"
            )
            if row["actor"] != principal:
                raise NotAuthor
            event = parse_object(str(row["event_json"]))
            event["kind"] = "artifact.withdrawn"
            event["body"] = {}
            connection.execute(
                "UPDATE events SET event_json = ? WHERE sequence = ?",
                (json.dumps(event, ensure_ascii=False, separators=(",", ":"), allow_nan=False), int(row["sequence"])),
            )
            self._record_change(connection, int(row["sequence"]), "withdrawn", now)
            receipt = {
                "protocol_version": PROTOCOL_VERSION,
                "type": "receipt",
                "world": self.config.world_id,
                "record_id": record_id,
                "event_id": row["event_id"],
                "sequence": int(row["sequence"]),
                "status": "recorded",
            }
        else:
            raise StorageFailure
        connection.execute(
            """
            INSERT INTO retries (principal, message_id, request_bytes, receipt_json, created_unix)
            VALUES (?, ?, ?, ?, ?)
            """,
            (
                principal,
                record_id,
                body,
                json.dumps(receipt, ensure_ascii=False, separators=(",", ":"), allow_nan=False),
                now,
            ),
        )
        return receipt

    def _ensure_collaboration_target(
        self, connection: sqlite3.Connection, principal: str, can_read: bool, record: JsonObject
    ) -> None:
        kind = record.get("type")
        if kind == "artifact_revision":
            citation = as_object(record.get("derived_from"))
            if citation is not None:
                self._require_visible_revision(connection, principal, can_read, citation, cited_by="from")
            self._require_visible_references(connection, principal, can_read, record)
            return
        if kind in {"objection", "decline"}:
            self._require_visible_revision(connection, principal, can_read, record, cited_by="target_from")
            return
        if kind == "grievance":
            return
        if kind == "grievance_reply":
            self._require_answerable_grievance(connection, principal, can_read, record)
            return
        if kind == "commitment":
            return
        if kind == "successor_event":
            self._require_commitment(connection, principal, can_read, record.get("commitment"))
            return
        if kind == "successor_ack":
            self._require_acknowledgeable(connection, principal, can_read, record.get("successor_event"))
            return
        if kind == "grant_event":
            return
        if kind == "grant_review":
            self._require_reviewable_grant_event(connection, principal, can_read, record)
            return
        if kind == "grant_path":
            return
        if kind == "grant_path_review":
            self._require_reviewable_grant_path(connection, principal, can_read, record)
            return
        if kind == "withdrawal":
            row = self._require_visible_revision(connection, principal, can_read, record, cited_by="target_from"
            )
            if row["actor"] != principal:
                raise NotAuthor
            return
        raise StorageFailure

    def _require_visible_references(
        self, connection: sqlite3.Connection, principal: str, can_read: bool, record: JsonObject
    ) -> None:
        """Check `collaboration.references` targets without changing them.

        Missing, hidden, and wrong-kind targets all raise the same UnknownTarget.
        """
        superseded = record.get("supersedes")
        if isinstance(superseded, list):
            for item in superseded:
                citation = as_object(item)
                if citation is None:
                    raise StorageFailure
                self._require_visible_revision(connection, principal, can_read, citation, cited_by="from")
        addressed = record.get("addresses_objection")
        if isinstance(addressed, list):
            for item in addressed:
                reference = as_object(item)
                if reference is None or not _nonempty_string(reference.get("event_id")):
                    raise StorageFailure
                self._require_visible_objection(connection, principal, can_read, str(reference["event_id"]))

    def _require_answerable_grievance(
        self, connection: sqlite3.Connection, principal: str, can_read: bool, record: JsonObject
    ) -> str:
        """The author of the visible `grievance.recorded` event a reply names.

        Missing, hidden, and wrong-kind targets all raise the same UnknownTarget; a visible
        grievance answered by anyone but its one addressee raises NotAddressee. The grievance
        itself is only read."""
        event_id = record.get("grievance")
        if not _nonempty_string(event_id):
            raise StorageFailure
        row = connection.execute(
            "SELECT actor, event_json, message_json FROM events WHERE event_id = ?", (event_id,)
        ).fetchone()
        if row is None:
            raise UnknownTarget
        actor = row["actor"]
        if parse_object(str(row["event_json"])).get("kind") != "grievance.recorded":
            raise UnknownTarget
        if not isinstance(actor, str) or not actor:
            raise UnknownTarget
        visibility = self._required_meta(connection, "visibility")
        grievance = parse_object(str(row["message_json"]))
        if not (visible_to(visibility, principal, actor, grievance) if can_read else actor == principal):
            raise UnknownTarget
        recipients = grievance.get("to")
        if not isinstance(recipients, list) or not recipients or recipients[0] != principal:
            raise NotAddressee
        return actor

    def _record_commitment_act(self, connection: sqlite3.Connection, principal: str, can_read: bool,
                               record: JsonObject, now: int) -> JsonObject:
        """Record a commitment, a successor event, or a novation acknowledgment.

        The stored event body keeps the submitted record unchanged; the lookup copy's
        host-written `to` names the other parties, who can read it under every visibility
        policy. A successor event and an acknowledgment also carry the host's `status`."""
        kind = record.get("type")
        routing = dict(record)
        if kind == "commitment":
            routing["to"] = [record.get("counterparty")]
            return self._insert_collaboration(
                connection, principal, record, "commitment.recorded", "commitment", now, routing
            )
        if kind == "successor_event":
            commitment_id = record.get("commitment")
            maker, commitment_kind, counterparty = self._require_commitment(
                connection, principal, can_read, commitment_id)
            routing["to"] = [maker, counterparty]
            status = succession_status(str(commitment_id), principal, commitment_kind, str(record.get("action")),
                                       False)
            return self._insert_collaboration(
                connection, principal, record, "successor.recorded", "successor_event", now, routing, status
            )
        novation = record.get("successor_event")
        commitment_id, successor, maker, commitment_kind = self._require_acknowledgeable(
            connection, principal, can_read, novation)
        routing["to"] = [successor, maker]
        # The status is the successor's position after this acknowledgment. When the successor
        # has since said something else, its latest event still decides.
        latest = self._latest_succession(connection, commitment_id, successor)
        if latest is not None and latest[0] != novation:
            action, acknowledged = latest[1], latest[2]
        else:
            action, acknowledged = "novate", True
        status = succession_status(commitment_id, successor, commitment_kind, action, acknowledged)
        return self._insert_collaboration(
            connection, principal, record, "successor.acknowledged", "successor_ack", now, routing, status
        )

    def _visible_row(self, connection: sqlite3.Connection, principal: str, can_read: bool, event_id: object,
                     kind: str) -> tuple[str, JsonObject]:
        """The actor and lookup copy of a `kind` event `principal` may read. Missing, hidden,
        and wrong-kind targets all raise the same UnknownTarget."""
        if not _nonempty_string(event_id):
            raise StorageFailure
        row = connection.execute(
            "SELECT actor, event_json, message_json FROM events WHERE event_id = ?", (event_id,)
        ).fetchone()
        if row is None:
            raise UnknownTarget
        actor = row["actor"]
        if parse_object(str(row["event_json"])).get("kind") != kind:
            raise UnknownTarget
        if not isinstance(actor, str) or not actor:
            raise UnknownTarget
        visibility = self._required_meta(connection, "visibility")
        routed = parse_object(str(row["message_json"]))
        if not (visible_to(visibility, principal, actor, routed) if can_read else actor == principal):
            raise UnknownTarget
        return actor, routed

    @staticmethod
    def _commitment_of(actor: str, routed: JsonObject) -> tuple[str, str, str]:
        kind = routed.get("kind")
        counterparty = routed.get("counterparty")
        if not isinstance(kind, str) or not isinstance(counterparty, str):
            raise StorageFailure
        return actor, kind, counterparty

    def _require_commitment(self, connection: sqlite3.Connection, principal: str, can_read: bool,
                            event_id: object) -> tuple[str, str, str]:
        """The maker, kind, and counterparty of the visible commitment a successor event names."""
        return self._commitment_of(*self._visible_row(connection, principal, can_read, event_id,
                                                      "commitment.recorded"))

    def _require_acknowledgeable(self, connection: sqlite3.Connection, principal: str, can_read: bool,
                                 event_id: object) -> tuple[str, str, str, str]:
        """The commitment id, successor, maker, and kind behind a visible novation.

        Any target that is not a visible `successor.recorded` event with action `novate`
        raises UnknownTarget; a visible novation acknowledged by anyone but the commitment's
        counterparty raises NotCounterparty."""
        successor, routed = self._visible_row(connection, principal, can_read, event_id, "successor.recorded")
        if routed.get("action") != "novate":
            raise UnknownTarget
        commitment_id = routed.get("commitment")
        row = connection.execute(
            "SELECT actor, message_json FROM events WHERE event_id = ?", (commitment_id,)
        ).fetchone()
        if row is None or not isinstance(commitment_id, str):
            raise StorageFailure
        maker, kind, counterparty = self._commitment_of(str(row["actor"]), parse_object(str(row["message_json"])))
        if counterparty != principal:
            raise NotCounterparty
        return commitment_id, successor, maker, kind

    @staticmethod
    def _latest_succession(connection: sqlite3.Connection, commitment_id: str,
                           successor: str) -> tuple[str, str, bool] | None:
        """The successor's latest successor event for a commitment, its action, and whether the
        commitment's counterparty acknowledged that event."""
        row = connection.execute(
            """
            SELECT event_id, json_extract(message_json, '$.action') AS action FROM events
            WHERE actor = ? AND json_extract(message_json, '$.type') = 'successor_event'
              AND json_extract(message_json, '$.commitment') = ?
            ORDER BY sequence DESC LIMIT 1
            """, (successor, commitment_id),
        ).fetchone()
        if row is None:
            return None
        acknowledged = connection.execute(
            """
            SELECT 1 FROM events WHERE json_extract(message_json, '$.type') = 'successor_ack'
              AND json_extract(message_json, '$.successor_event') = ? LIMIT 1
            """, (row["event_id"],),
        ).fetchone() is not None
        return str(row["event_id"]), str(row["action"]), acknowledged

    def _record_grant_event_act(
        self,
        connection: sqlite3.Connection,
        principal: str,
        can_read: bool,
        record: JsonObject,
        now: int,
    ) -> JsonObject:
        """Record a grant event or an independent post-hoc grant review.

        The stored event body keeps the submitted record unchanged; the lookup copy's host-written
        `to` names the parties who can read it under every visibility policy. Both event kinds also
        carry the host's closed `status` object."""
        kind = record.get("type")
        routing = dict(record)
        if kind == "grant_event":
            event_kind = record.get("kind")
            emergency = record.get("emergency")
            decided_by = record.get("decided_by")
            grantee = record.get("grantee")
            reviewer = record.get("reviewer")
            raw_notice = record.get("notice_to")
            if (
                not isinstance(event_kind, str)
                or not isinstance(emergency, bool)
                or not isinstance(decided_by, str)
                or not isinstance(grantee, str)
                or not isinstance(reviewer, str)
                or not isinstance(raw_notice, list)
                or not all(isinstance(item, str) for item in raw_notice)
            ):
                raise StorageFailure
            notice_to = [item for item in raw_notice if isinstance(item, str)]
            routing["to"] = _dedupe_parties([grantee, reviewer, *notice_to])
            status = grant_event_status("", event_kind, emergency, decided_by != reviewer, None, None)
            return self._insert_collaboration(
                connection, principal, record, "grant_event.recorded", "grant_event", now, routing, status
            )
        grant_event_id = record.get("grant_event")
        outcome = record.get("outcome")
        raw_supported = record.get("emergency_supported")
        if (
            not isinstance(grant_event_id, str)
            or not isinstance(outcome, str)
            or (raw_supported is not None and not isinstance(raw_supported, bool))
        ):
            raise StorageFailure
        event_kind, emergency, decided_by, grantee, _reviewer, notice_to = (
            self._require_reviewable_grant_event(connection, principal, can_read, record)
        )
        routing["to"] = _dedupe_parties([decided_by, grantee, *notice_to])
        status = grant_event_status(
            grant_event_id,
            event_kind,
            emergency,
            decided_by != principal,
            outcome,
            raw_supported,
        )
        return self._insert_collaboration(
            connection, principal, record, "grant_review.recorded", "grant_review", now, routing, status
        )

    @staticmethod
    def _grant_event_of(routed: JsonObject) -> tuple[str, bool, str, str, str, list[str]]:
        event_kind = routed.get("kind")
        emergency = routed.get("emergency")
        decided_by = routed.get("decided_by")
        grantee = routed.get("grantee")
        reviewer = routed.get("reviewer")
        raw_notice = routed.get("notice_to")
        if (
            not isinstance(event_kind, str)
            or not isinstance(emergency, bool)
            or not isinstance(decided_by, str)
            or not isinstance(grantee, str)
            or not isinstance(reviewer, str)
            or not isinstance(raw_notice, list)
            or not all(isinstance(item, str) for item in raw_notice)
        ):
            raise StorageFailure
        return (
            event_kind,
            emergency,
            decided_by,
            grantee,
            reviewer,
            [item for item in raw_notice if isinstance(item, str)],
        )

    def _require_reviewable_grant_event(
        self,
        connection: sqlite3.Connection,
        principal: str,
        can_read: bool,
        record: JsonObject,
    ) -> tuple[str, bool, str, str, str, list[str]]:
        """The visible `grant_event.recorded` target a review names.

        Missing, hidden, and wrong-kind targets raise UnknownTarget. A visible grant event reviewed
        by anyone other than its named reviewer raises NotReviewer. A review whose
        `emergency_supported` does not match the target's `emergency` flag raises
        InvalidReviewEmergency."""
        _actor, routed = self._visible_row(
            connection, principal, can_read, record.get("grant_event"), "grant_event.recorded"
        )
        target = self._grant_event_of(routed)
        _event_kind, emergency, _decided_by, _grantee, reviewer, _notice_to = target
        if reviewer != principal:
            raise NotReviewer
        supported = record.get("emergency_supported")
        if emergency:
            if not isinstance(supported, bool):
                raise InvalidReviewEmergency
        elif supported is not None:
            raise InvalidReviewEmergency
        return target

    def _record_grant_path_act(
        self,
        connection: sqlite3.Connection,
        principal: str,
        can_read: bool,
        record: JsonObject,
        now: int,
    ) -> JsonObject:
        """Record a fixed-in-advance grant path or a criteria-pinned grant path review."""
        kind = record.get("type")
        routing = dict(record)
        if kind == "grant_path":
            activity = record.get("activity")
            grantor = record.get("grantor")
            raw_notice = record.get("notice_to")
            digest = grant_path_criteria_sha256(record.get("criteria"))
            if (
                not isinstance(activity, str)
                or not isinstance(grantor, str)
                or not isinstance(raw_notice, list)
                or not all(isinstance(item, str) for item in raw_notice)
                or digest is None
            ):
                raise StorageFailure
            notice_to = [item for item in raw_notice if isinstance(item, str)]
            routing["to"] = _dedupe_parties([grantor, *notice_to])
            status = grant_path_status("", activity, digest, None)
            return self._insert_collaboration(
                connection, principal, record, "grant_path.recorded", "grant_path", now, routing, status
            )
        grant_path_id = record.get("grant_path")
        subject = record.get("subject")
        outcome = record.get("outcome")
        if (
            not isinstance(grant_path_id, str)
            or not isinstance(subject, str)
            or not isinstance(outcome, str)
        ):
            raise StorageFailure
        activity, grantor, digest, notice_to = self._require_reviewable_grant_path(
            connection, principal, can_read, record
        )
        routing["to"] = _dedupe_parties([grantor, subject, *notice_to])
        status = grant_path_status(grant_path_id, activity, digest, outcome)
        return self._insert_collaboration(
            connection, principal, record, "grant_path_review.recorded", "grant_path_review", now, routing, status
        )

    def _require_reviewable_grant_path(
        self,
        connection: sqlite3.Connection,
        principal: str,
        can_read: bool,
        record: JsonObject,
    ) -> tuple[str, str, str, list[str]]:
        """The visible `grant_path.recorded` target a grant_path_review names."""
        event_id = record.get("grant_path")
        if not _nonempty_string(event_id):
            raise StorageFailure
        row = connection.execute(
            "SELECT actor, event_json, message_json FROM events WHERE event_id = ?", (event_id,)
        ).fetchone()
        if row is None:
            raise UnknownTarget
        event = parse_object(str(row["event_json"]))
        if event.get("kind") != "grant_path.recorded":
            raise UnknownTarget
        actor = row["actor"]
        if not isinstance(actor, str) or not actor:
            raise UnknownTarget
        visibility = self._required_meta(connection, "visibility")
        routed = parse_object(str(row["message_json"]))
        if not (visible_to(visibility, principal, actor, routed) if can_read else actor == principal):
            raise UnknownTarget
        activity = routed.get("activity")
        grantor = routed.get("grantor")
        raw_notice = routed.get("notice_to")
        body = as_object(event.get("body"))
        status = as_object(body.get("status")) if body is not None else None
        target_digest = status.get("criteria_sha256") if status is not None else None
        if (
            not isinstance(activity, str)
            or not isinstance(grantor, str)
            or not isinstance(raw_notice, list)
            or not all(isinstance(item, str) for item in raw_notice)
            or not isinstance(target_digest, str)
            or len(target_digest) != 64
        ):
            raise StorageFailure
        outcome = record.get("outcome")
        if outcome != "review_not_held" and grantor != principal:
            raise NotGrantor
        if record.get("subject") == grantor:
            raise InvalidPathReview
        if record.get("criteria_sha256") != target_digest:
            raise InvalidPathReview
        return activity, grantor, target_digest, [item for item in raw_notice if isinstance(item, str)]

    def _require_visible_objection(
        self, connection: sqlite3.Connection, principal: str, can_read: bool, event_id: str
    ) -> None:
        row = connection.execute(
            "SELECT actor, event_json, message_json FROM events WHERE event_id = ?", (event_id,)
        ).fetchone()
        if row is None:
            raise UnknownTarget
        if parse_object(str(row["event_json"])).get("kind") != "objection.recorded":
            raise UnknownTarget
        actor = row["actor"]
        if not isinstance(actor, str):
            raise UnknownTarget
        visibility = self._required_meta(connection, "visibility")
        record = parse_object(str(row["message_json"]))
        if not (visible_to(visibility, principal, actor, record) if can_read else actor == principal):
            raise UnknownTarget

    def _artifact_rows(self, connection: sqlite3.Connection, author: object, artifact_id: object,
                       revision: object) -> list[sqlite3.Row]:
        return connection.execute(
            """
            SELECT sequence, event_id, actor, event_json, message_json
            FROM events WHERE json_extract(message_json, '$.type') = 'artifact_revision'
              AND actor = ? AND json_extract(message_json, '$.artifact_id') = ?
              AND json_extract(message_json, '$.revision') = ? ORDER BY sequence ASC
            """, (author, artifact_id, revision),
        ).fetchall()

    def _next_revision(self, connection: sqlite3.Connection, principal: str, artifact_id: str) -> int:
        row = connection.execute("""
            SELECT MAX(
              COALESCE((SELECT MAX(json_extract(message_json, '$.revision')) FROM events
                WHERE json_extract(message_json, '$.type') = 'artifact_revision'
                  AND actor = :actor AND json_extract(message_json, '$.artifact_id') = :artifact), 0),
              COALESCE((SELECT revision FROM artifact_high_water WHERE actor = :actor AND artifact_id = :artifact), 0))
            """, {"actor": principal, "artifact": artifact_id}).fetchone()
        return int(row[0]) + 1

    def _require_visible_revision(
        self,
        connection: sqlite3.Connection,
        principal: str,
        can_read: bool,
        citation: JsonObject,
        cited_by: str,
    ) -> sqlite3.Row:
        target_from = citation.get(cited_by)
        artifact_id = citation.get("artifact_id")
        revision_value = citation.get("revision")
        if not isinstance(revision_value, (int, float)) or not _positive_revision(revision_value):
            raise StorageFailure
        revision = int(revision_value)
        visibility = self._required_meta(connection, "visibility")
        for row in self._artifact_rows(connection, target_from, artifact_id, revision):
            event = parse_object(str(row["event_json"]))
            record = parse_object(str(row["message_json"]))
            if event.get("kind") not in {"artifact.recorded", "artifact.withdrawn"}:
                continue
            if (
                record.get("from") != target_from
                or record.get("artifact_id") != artifact_id
                or record.get("revision") != revision
            ):
                continue
            actor = row["actor"]
            if not isinstance(actor, str):
                continue
            if (visible_to(visibility, principal, actor, record) if can_read else actor == principal):
                return row
        raise UnknownTarget

    def _insert_collaboration(
        self,
        connection: sqlite3.Connection,
        principal: str,
        record: JsonObject,
        kind: str,
        body_key: str,
        now: int,
        routing: JsonObject | None = None,
        status: JsonObject | None = None,
    ) -> JsonObject:
        """Append one collaboration event. `record` is the stored body; `routing`, when given, is
        the lookup copy that read visibility and target checks consult instead of `record`.
        `status`, when given, is the host's succession status stored beside the record."""
        sequence_row = connection.execute(NEXT_SEQUENCE_SQL).fetchone()
        if sequence_row is None:
            raise StorageFailure
        sequence = int(sequence_row[0])
        event_id = "event:" + secrets.token_hex(16)
        try:
            timestamp = unix_to_rfc3339(now)
        except (OverflowError, OSError, ValueError) as error:
            raise StorageFailure from error
        if kind == "grant_event.recorded" and status is not None:
            status = {**status, "grant_event": event_id}
        elif kind == "grant_path.recorded" and status is not None:
            status = {**status, "grant_path": event_id}
        event: JsonObject = {
            "protocol_version": PROTOCOL_VERSION,
            "type": "event",
            "id": event_id,
            "world": self.config.world_id,
            "sequence": sequence,
            "timestamp": timestamp,
            "kind": kind,
            "actor": principal,
            "body": {body_key: record} if status is None else {body_key: record, "status": status},
        }
        receipt: JsonObject = {
            "protocol_version": PROTOCOL_VERSION,
            "type": "receipt",
            "world": self.config.world_id,
            "record_id": record["id"],
            "event_id": event_id,
            "sequence": sequence,
            "status": "recorded",
        }
        connection.execute(
            """
            INSERT INTO events (sequence, event_id, actor, event_json, message_json, created_unix)
            VALUES (?, ?, ?, ?, ?, ?)
            """,
            (
                sequence,
                event_id,
                principal,
                json.dumps(event, ensure_ascii=False, separators=(",", ":"), allow_nan=False),
                json.dumps(record if routing is None else routing, ensure_ascii=False, separators=(",", ":"),
                           allow_nan=False),
                now,
            ),
        )
        self._record_change(connection, sequence, "recorded", now)
        return receipt

    @staticmethod
    def _record_change(connection: sqlite3.Connection, sequence: int, change: str, now: int) -> None:
        connection.execute(
            "INSERT INTO changes (event_sequence, change, changed_unix) VALUES (?, ?, ?)",
            (sequence, change, now),
        )

    def read_page(self, principal: str, after: str | None, can_read: bool, prefix: bool = False) -> JsonObject:
        if not can_read:
            raise ReadForbidden
        with self._lock:
            connection = self._connect()
            try:
                connection.execute("BEGIN IMMEDIATE")
                page = self._read_page(connection, principal, after, prefix)
                connection.execute("COMMIT")
                return page
            except (InvalidCursor, ReadForbidden, CursorExpired, CursorCapacity, PrefixChanged, PrefixUnavailable, StorageFailure):
                _rollback(connection)
                raise
            except sqlite3.Error as error:
                _rollback(connection)
                raise StorageFailure from error
            finally:
                connection.close()

    def _read_page(self, connection: sqlite3.Connection, principal: str, after: str | None, prefix: bool = False) -> JsonObject:
        visibility = self._required_meta(connection, "visibility")
        revision = int(self._required_meta(connection, "policy_revision"))
        owner = connection.execute("SELECT view_revision FROM cursor_owners WHERE principal = ?", (principal,)).fetchone()
        if owner is not None and owner[0] is not None:
            revision = int(owner[0])
        start = 0
        saved_row: sqlite3.Row | None = None
        if after is not None:
            if not after:
                raise InvalidCursor
            saved_row = connection.execute(
                """
                SELECT principal, last_sequence, revision, prefix_sha256, horizon, prefix_state, prefix_mut_id
                FROM cursors WHERE token = ? AND feed IS NULL
                """,
                (after,),
            ).fetchone()
            if saved_row is None:
                raise self._missing_cursor(connection, principal, None, after)
            if saved_row["principal"] != principal:
                raise ReadForbidden("Cursor belongs to another principal")
            if int(saved_row["revision"]) != revision:
                raise CursorExpired
            start = int(saved_row["last_sequence"])
            self._check_history(connection, None, start, saved_row["horizon"], whole_prefix=prefix)
            self._touch_cursor(connection, principal, after)
        validated_prefix: str | None = None
        start_state: _ResumableSha256 | None = None
        head_mut_id = 0
        if prefix:
            if after is not None:
                assert saved_row is not None
                saved_prefix = saved_row["prefix_sha256"]
                if saved_prefix is None:
                    raise PrefixUnavailable
                saved_state, saved_mut_id = self._saved_prefix_parts(
                    saved_row["prefix_state"], saved_row["prefix_mut_id"]
                )
                validated_prefix, start_state, head_mut_id = self._validate_saved_prefix(
                    connection,
                    principal,
                    visibility,
                    after,
                    start,
                    str(saved_prefix),
                    saved_state,
                    saved_mut_id,
                )
            else:
                start_state = self._prefix_init()
                validated_prefix = _EMPTY_PREFIX_SHA256
                head_mut_id = self._prefix_max_mut_id(connection)
        if visibility == "members":
            rows = connection.execute(
                """
                SELECT sequence, actor, event_json, message_json
                FROM events WHERE sequence > ? ORDER BY sequence ASC
                """,
                (start,),
            )
        else:
            rows = connection.execute(
                """
                SELECT h.sequence, e.actor, e.event_json, e.message_json
                FROM history_lookup h CROSS JOIN events e ON e.sequence = h.sequence
                WHERE h.audience = 'p:' || ? AND h.sequence > ?
                UNION ALL
                SELECT h.sequence, e.actor, e.event_json, e.message_json
                FROM history_lookup h CROSS JOIN events e ON e.sequence = h.sequence
                WHERE h.audience = '!' AND h.sequence > ?
                ORDER BY 1 ASC
                """,
                (principal, start, start),
            )
        visible: list[JsonObject] = []
        last_included = start
        has_more = False
        for row in rows:
            sequence = int(row["sequence"])
            message = parse_object(str(row["message_json"]))
            event = parse_object(str(row["event_json"]))
            actor = row["actor"]
            if not isinstance(actor, str):
                raise StorageFailure
            if not visible_to(visibility, principal, actor, message):
                continue
            if len(visible) == PAGE_LIMIT:
                has_more = True
                break
            visible.append(event)
            last_included = sequence
        # Hidden-only activity does not consume this caller's quota or change its token.
        last_sequence = last_included
        rows.close()
        next_prefix: str | None = None
        if prefix:
            assert start_state is not None and validated_prefix is not None
            # This request owns the restored state. A quiet page has the same
            # digest as the prefix we just validated, even after hidden posts.
            for item in visible:
                self._prefix_update_event(start_state, item)
            next_prefix = start_state.hexdigest() if visible else validated_prefix
            token = self._cursor_at(
                connection,
                principal,
                revision,
                last_sequence,
                next_prefix,
                None,
                start_state.serialize(),
                head_mut_id,
            )
        else:
            token = self._cursor_at(connection, principal, revision, last_sequence, None)
        page: JsonObject = {
            "protocol_version": PROTOCOL_VERSION,
            "type": "event_page",
            "world": self.config.world_id,
            "events": visible,
            "next_cursor": token,
            "has_more": has_more,
        }
        if prefix:
            page.update(prefix_validation="prefix-view/0.1-experimental", validated_prefix_sha256=validated_prefix, prefix_sha256=next_prefix)
        return page

    @staticmethod
    def _window_context(actor: str, message: JsonObject) -> tuple[bool, frozenset[str], str | None]:
        if not actor:
            return True, frozenset(), None
        participants = {actor}
        to = message.get("to")
        if isinstance(to, list):
            for item in to:
                if isinstance(item, str) and item:
                    participants.add(item)
        topic: str | None = None
        if message.get("type") == "message":
            body = message.get("body")
            if isinstance(body, dict):
                raw_topic = body.get("topic")
                if isinstance(raw_topic, str) and raw_topic:
                    topic = raw_topic
        return False, frozenset(participants), topic

    def latest_visible_seq_after(self, principal: str, can_read: bool, after_seq: int) -> int | None:
        """Highest event sequence strictly above `after_seq` visible to `principal`."""
        if not can_read:
            raise ReadForbidden
        if after_seq < 0:
            raise InvalidCursor
        with self._lock:
            connection = self._connect()
            try:
                connection.execute("BEGIN")
                visibility = self._required_meta(connection, "visibility")
                upper = 2**63 - 1
                while True:
                    rows = connection.execute(
                        """
                        SELECT sequence, actor, message_json
                        FROM events
                        WHERE sequence > ? AND sequence < ?
                        ORDER BY sequence DESC LIMIT ?
                        """,
                        (after_seq, upper, WATCH_SCAN_BATCH),
                    ).fetchall()
                    if not rows:
                        connection.execute("COMMIT")
                        return None
                    min_seen = upper
                    for row in rows:
                        seq = int(row["sequence"])
                        if seq < min_seen:
                            min_seen = seq
                        actor = str(row["actor"])
                        message = parse_object(str(row["message_json"]))
                        if visible_to(visibility, principal, actor, message):
                            connection.execute("COMMIT")
                            return seq
                    if len(rows) < WATCH_SCAN_BATCH or min_seen <= after_seq + 1:
                        connection.execute("COMMIT")
                        return None
                    upper = min_seen
            except StorageFailure:
                _rollback(connection)
                raise
            except sqlite3.Error as error:
                _rollback(connection)
                raise StorageFailure from error
            finally:
                connection.close()

    def _scan_window_side(
        self,
        connection: sqlite3.Connection,
        visibility: str,
        principal: str,
        ctx: tuple[bool, frozenset[str], str | None],
        target_seq: int,
        limit: int,
        backwards: bool,
    ) -> tuple[list[JsonObject], bool]:
        sql = (
            "SELECT actor, event_json, message_json FROM events WHERE sequence < ? ORDER BY sequence DESC LIMIT ?"
            if backwards
            else "SELECT actor, event_json, message_json FROM events WHERE sequence > ? ORDER BY sequence ASC LIMIT ?"
        )
        # Stop at the first extra authorized match, keeping the SQL scan cap for sparse contexts.
        rows = connection.execute(sql, (target_seq, MAX_WINDOW_SCAN))
        out: list[JsonObject] = []
        has_more = False
        for row in rows:
            actor = str(row["actor"])
            message = parse_object(str(row["message_json"]))
            if not visible_to(visibility, principal, actor, message):
                continue
            if self._window_context(actor, message) != ctx:
                continue
            if len(out) >= limit:
                has_more = True
                break
            out.append(parse_object(str(row["event_json"])))
        return out, has_more

    def event_window(
        self, principal: str, can_read: bool, event_id: str, before: int, after: int
    ) -> JsonObject | None:
        """Open one known `event_id` and its bounded audience/topic context window."""
        if not can_read:
            raise ReadForbidden
        if (
            not event_id
            or len(event_id) > 256
            or any(ord(ch) < 32 or ord(ch) == 127 for ch in event_id)
            or before < 0
            or after < 0
            or before > MAX_WINDOW_SIDE
            or after > MAX_WINDOW_SIDE
        ):
            raise InvalidCursor
        with self._lock:
            connection = self._connect()
            try:
                connection.execute("BEGIN")
                visibility = self._required_meta(connection, "visibility")
                row = connection.execute(
                    "SELECT sequence, actor, event_json, message_json FROM events WHERE event_id = ?",
                    (event_id,),
                ).fetchone()
                if row is None:
                    connection.execute("COMMIT")
                    return None
                target_actor = str(row["actor"])
                target_msg = parse_object(str(row["message_json"]))
                if not visible_to(visibility, principal, target_actor, target_msg):
                    connection.execute("COMMIT")
                    return None
                target_event = parse_object(str(row["event_json"]))
                target_seq = int(row["sequence"])
                ctx = self._window_context(target_actor, target_msg)
                before_events, has_more_before = self._scan_window_side(
                    connection, visibility, principal, ctx, target_seq, before, True
                )
                before_events.reverse()
                after_events, has_more_after = self._scan_window_side(
                    connection, visibility, principal, ctx, target_seq, after, False
                )
                connection.execute("COMMIT")
                return {
                    "protocol_version": PROTOCOL_VERSION,
                    "type": "event_window",
                    "world": self.config.world_id,
                    "target_event_id": event_id,
                    "outside_systems": "not_granted",
                    "before": before_events,
                    "target": target_event,
                    "after": after_events,
                    "has_more_before": has_more_before,
                    "has_more_after": has_more_after,
                }
            except StorageFailure:
                _rollback(connection)
                raise
            except sqlite3.Error as error:
                _rollback(connection)
                raise StorageFailure from error
            finally:
                connection.close()

    def read_changes(self, principal: str, after: str | None, can_read: bool) -> JsonObject:
        """Read the ordered change stream (`events.changes`) under the `/events` rules."""
        if not can_read:
            raise ReadForbidden
        with self._lock:
            connection = self._connect()
            try:
                connection.execute("BEGIN IMMEDIATE")
                page = self._read_changes(connection, principal, after)
                connection.execute("COMMIT")
                return page
            except (InvalidCursor, ReadForbidden, CursorExpired, CursorCapacity, StorageFailure):
                _rollback(connection)
                raise
            except sqlite3.Error as error:
                _rollback(connection)
                raise StorageFailure from error
            finally:
                connection.close()

    def _read_changes(self, connection: sqlite3.Connection, principal: str, after: str | None) -> JsonObject:
        visibility = self._required_meta(connection, "visibility")
        revision = int(self._required_meta(connection, "policy_revision"))
        owner = connection.execute("SELECT view_revision FROM cursor_owners WHERE principal = ?", (principal,)).fetchone()
        if owner is not None and owner[0] is not None:
            revision = int(owner[0])
        start = 0
        if after is not None:
            if not after:
                raise InvalidCursor
            row = connection.execute(
                "SELECT principal, last_sequence, revision, horizon FROM cursors WHERE token = ? AND feed = 'changes'",
                (after,),
            ).fetchone()
            if row is None:
                raise self._missing_cursor(connection, principal, "changes", after)
            if row["principal"] != principal:
                raise ReadForbidden("Cursor belongs to another principal")
            if int(row["revision"]) != revision:
                raise CursorExpired
            start = int(row["last_sequence"])
            self._check_history(connection, "changes", start, row["horizon"], whole_prefix=False)
            self._touch_cursor(connection, principal, after)
        rows = connection.execute(
            """
            SELECT changes.change_seq, changes.change, changes.changed_unix,
                   events.actor, events.event_json, events.message_json
            FROM changes JOIN events ON events.sequence = changes.event_sequence
            WHERE changes.change_seq > ? ORDER BY changes.change_seq ASC
            """,
            (start,),
        )
        entries: list[JsonObject] = []
        last = start
        has_more = False
        for row in rows:
            actor = row["actor"]
            if not isinstance(actor, str):
                raise StorageFailure
            # The event's current audience decides; a hidden change leaves no trace.
            if not visible_to(visibility, principal, actor, parse_object(str(row["message_json"]))):
                continue
            if len(entries) == PAGE_LIMIT:
                has_more = True
                break
            try:
                changed_at = unix_to_rfc3339(int(row["changed_unix"]))
            except (OverflowError, OSError, ValueError) as error:
                raise StorageFailure from error
            entries.append({"change": str(row["change"]), "changed_at": changed_at,
                            "event": parse_object(str(row["event_json"]))})
            last = int(row["change_seq"])
        rows.close()
        token = self._cursor_at(connection, principal, revision, last, None, "changes")
        return {
            "protocol_version": PROTOCOL_VERSION,
            "type": "change_page",
            "world": self.config.world_id,
            "changes": entries,
            "next_cursor": token,
            "has_more": has_more,
        }

    @staticmethod
    def _prefix_init() -> _ResumableSha256:
        digest = _ResumableSha256()
        digest.update(_PREFIX_DOMAIN)
        return digest

    @staticmethod
    def _prefix_update_event(digest: _ResumableSha256, event: JsonObject) -> None:
        raw = json.dumps(event, ensure_ascii=False, separators=(",", ":"), allow_nan=False).encode("utf-8")
        digest.update(len(raw).to_bytes(8, "big"))
        digest.update(raw)

    @staticmethod
    def _prefix_max_mut_id(connection: sqlite3.Connection) -> int:
        row = connection.execute(
            "SELECT COALESCE((SELECT mut_id FROM prefix_mutations ORDER BY mut_id DESC LIMIT 1), 0)"
        ).fetchone()
        return 0 if row is None else int(row[0])

    def _has_visible_mutation(
        self,
        connection: sqlite3.Connection,
        visibility: str,
        principal: str,
        since_mut_id: int,
        boundary: int,
    ) -> bool:
        if self._prefix_max_mut_id(connection) <= since_mut_id:
            return False
        if visibility == "members":
            row = connection.execute(
                "SELECT EXISTS(SELECT 1 FROM prefix_mutations WHERE mut_id > ? AND sequence <= ?)",
                (since_mut_id, boundary),
            ).fetchone()
            return bool(row is not None and row[0])
        rows = connection.execute(
            """
            SELECT m.actor, m.message_json
            FROM prefix_mutation_audience a
            JOIN prefix_mutations m ON m.mut_id = a.mut_id
            WHERE a.audience = 'p:' || ? AND a.mut_id > ? AND a.sequence <= ?
            UNION ALL
            SELECT m.actor, m.message_json
            FROM prefix_mutation_audience a
            JOIN prefix_mutations m ON m.mut_id = a.mut_id
            WHERE a.audience = '!' AND a.mut_id > ? AND a.sequence <= ?
            """,
            (principal, since_mut_id, boundary, since_mut_id, boundary),
        )
        try:
            for item in rows:
                actor = item["actor"]
                if not isinstance(actor, str):
                    raise StorageFailure
                if visible_to(visibility, principal, actor, parse_object(str(item["message_json"]))):
                    return True
        finally:
            rows.close()
        return False

    def _full_prefix_state(
        self, connection: sqlite3.Connection, principal: str, visibility: str, boundary: int
    ) -> tuple[str, _ResumableSha256]:
        digest = self._prefix_init()
        if visibility == "members":
            rows = connection.execute(
                "SELECT sequence, actor, event_json, message_json FROM events WHERE sequence <= ? ORDER BY sequence ASC",
                (boundary,),
            )
        else:
            rows = connection.execute(
                """
                SELECT h.sequence, e.actor, e.event_json, e.message_json
                FROM history_lookup h CROSS JOIN events e ON e.sequence = h.sequence
                WHERE h.audience = 'p:' || ? AND h.sequence <= ?
                UNION ALL
                SELECT h.sequence, e.actor, e.event_json, e.message_json
                FROM history_lookup h CROSS JOIN events e ON e.sequence = h.sequence
                WHERE h.audience = '!' AND h.sequence <= ?
                ORDER BY 1 ASC
                """,
                (principal, boundary, boundary),
            )
        try:
            for row in rows:
                if not visible_to(visibility, principal, str(row["actor"]), parse_object(str(row["message_json"]))):
                    continue
                self._prefix_update_event(digest, parse_object(str(row["event_json"])))
        finally:
            rows.close()
        return digest.hexdigest(), digest

    def _prefix_digest(self, connection: sqlite3.Connection, principal: str, visibility: str, boundary: int) -> str:
        digest_hex, _ = self._full_prefix_state(connection, principal, visibility, boundary)
        return digest_hex

    @staticmethod
    def _saved_prefix_parts(raw_state: object, raw_mut: object) -> tuple[bytes | None, int | None]:
        """Validate SQLite storage types for saved resumable prefix state before deserializing."""
        if raw_state is None:
            state = None
        elif isinstance(raw_state, (bytes, bytearray, memoryview)):
            state = bytes(raw_state)
        else:
            raise StorageFailure
        if raw_mut is None:
            mut_id = None
        elif isinstance(raw_mut, int) and not isinstance(raw_mut, bool):
            mut_id = raw_mut
        else:
            raise StorageFailure
        return state, mut_id

    def _validate_saved_prefix(
        self,
        connection: sqlite3.Connection,
        principal: str,
        visibility: str,
        token: str,
        last_sequence: int,
        saved_digest: str,
        saved_state: bytes | None,
        saved_mut_id: int | None,
    ) -> tuple[str, _ResumableSha256, int]:
        head_mut_id = self._prefix_max_mut_id(connection)
        if saved_state is not None and saved_mut_id is not None:
            if self._has_visible_mutation(connection, visibility, principal, saved_mut_id, last_sequence):
                raise PrefixChanged
            hasher = _ResumableSha256.deserialize(saved_state)
            validated = hasher.hexdigest()
            if validated != saved_digest:
                raise PrefixChanged
            if saved_mut_id < head_mut_id:
                connection.execute(
                    "UPDATE cursors SET prefix_mut_id = ? WHERE token = ?",
                    (head_mut_id, token),
                )
            return validated, hasher, head_mut_id
        computed, hasher = self._full_prefix_state(connection, principal, visibility, last_sequence)
        if computed != saved_digest:
            raise PrefixChanged
        connection.execute(
            "UPDATE cursors SET prefix_state = ?, prefix_mut_id = ? WHERE token = ? AND prefix_state IS NULL",
            (hasher.serialize(), head_mut_id, token),
        )
        return computed, hasher, head_mut_id

    def _has_visible_events_after(
        self, connection: sqlite3.Connection, visibility: str, principal: str, boundary: int
    ) -> bool:
        if visibility == "members":
            row = connection.execute("SELECT EXISTS(SELECT 1 FROM events WHERE sequence > ?)", (boundary,)).fetchone()
            return bool(row is not None and row[0])
        rows = connection.execute(
            """
            SELECT e.actor, e.message_json
            FROM history_lookup h CROSS JOIN events e ON e.sequence = h.sequence
            WHERE h.audience = 'p:' || ? AND h.sequence > ?
            UNION ALL
            SELECT e.actor, e.message_json
            FROM history_lookup h CROSS JOIN events e ON e.sequence = h.sequence
            WHERE h.audience = '!' AND h.sequence > ?
            """,
            (principal, boundary, boundary),
        )
        try:
            for item in rows:
                actor = item["actor"]
                if not isinstance(actor, str):
                    raise StorageFailure
                if visible_to(visibility, principal, actor, parse_object(str(item["message_json"]))):
                    return True
        finally:
            rows.close()
        return False

    def _check_prefix_condition(
        self, connection: sqlite3.Connection, principal: str, condition: PrefixCondition
    ) -> None:
        if not condition.valid:
            raise InvalidPrefixCondition
        visibility = self._required_meta(connection, "visibility")
        revision = int(self._required_meta(connection, "policy_revision"))
        owner = connection.execute(
            "SELECT view_revision FROM cursor_owners WHERE principal = ?", (principal,)
        ).fetchone()
        if owner is not None and owner[0] is not None:
            revision = int(owner[0])
        row = connection.execute(
            """
            SELECT principal, last_sequence, revision, prefix_sha256, horizon, prefix_state, prefix_mut_id
            FROM cursors WHERE token = ? AND feed IS NULL
            """,
            (condition.cursor,),
        ).fetchone()
        if row is None or row["principal"] != principal or int(row["revision"]) != revision:
            raise CursorExpired
        last_sequence = int(row["last_sequence"])
        self._check_history(connection, None, last_sequence, row["horizon"], whole_prefix=True)
        saved_prefix = row["prefix_sha256"]
        if saved_prefix is None:
            raise PrefixUnavailable
        saved_state, saved_mut_id = self._saved_prefix_parts(
            row["prefix_state"], row["prefix_mut_id"]
        )
        try:
            actual_prefix, _, _ = self._validate_saved_prefix(
                connection,
                principal,
                visibility,
                condition.cursor,
                last_sequence,
                str(saved_prefix),
                saved_state,
                saved_mut_id,
            )
        except PrefixChanged as error:
            raise BasisChanged from error
        if condition.sha256 != actual_prefix:
            raise BasisChanged
        if self._has_visible_events_after(connection, visibility, principal, last_sequence):
            raise BasisChanged

    def _admit_cursor_owner(self, connection: sqlite3.Connection, principal: str) -> None:
        known = connection.execute("SELECT 1 FROM cursor_owners WHERE principal = ?", (principal,)).fetchone()
        if known is not None:
            return
        owners = int(connection.execute("SELECT COUNT(*) FROM cursor_owners").fetchone()[0])
        if owners >= MAX_CURSOR_OWNERS or len(principal.encode("utf-8")) > MAX_CURSOR_OWNER_BYTES:
            raise CursorCapacity
        connection.execute("INSERT INTO cursor_owners(principal) VALUES (?)", (principal,))

    def _cursor_at(self, connection: sqlite3.Connection, principal: str, revision: int, last_sequence: int,
                   prefix: str | None = None, feed: str | None = None,
                   prefix_state: bytes | None = None, prefix_mut_id: int | None = None) -> str:
        """`feed` is None for event cursors and "changes" for the change stream; the feeds never mix.

        The expiry horizon at issue is part of a cursor's identity, so a token from before an
        expiry is never handed out again after it. Before any expiry it stays NULL."""
        issued = self._horizon(connection, "expired_through_change" if feed else "expired_through_sequence") or None
        saved = connection.execute(
            """
            SELECT token, prefix_state IS NULL AS missing_state
            FROM cursors
            WHERE principal = ? AND revision = ? AND last_sequence = ?
              AND prefix_sha256 IS ? AND feed IS ? AND horizon IS ?
            LIMIT 1
            """,
            (principal, revision, last_sequence, prefix, feed, issued),
        ).fetchone()
        if saved is not None:
            token = str(saved["token"])
            if bool(saved["missing_state"]) and prefix_state is not None:
                connection.execute(
                    "UPDATE cursors SET prefix_state = ?, prefix_mut_id = ? WHERE token = ? AND prefix_state IS NULL",
                    (prefix_state, prefix_mut_id, token),
                )
            self._touch_cursor(connection, principal, token)
            return token
        self._admit_cursor_owner(connection, principal)
        # A bounded window, not a lifetime quota: the least recently used rows retire.
        used = self._admit_cursor_row(connection, principal, MAX_CURSORS_PER_OWNER)
        token = self._mint_cursor(connection, principal, feed)
        connection.execute(
                """
                INSERT INTO cursors (token, principal, last_sequence, revision, prefix_sha256, feed, horizon,
                                     prefix_state, prefix_mut_id, used)
                VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
                """,
                (token, principal, last_sequence, revision, prefix, feed, issued, prefix_state, prefix_mut_id, used),
        )
        return token

    def _cursor_key(self, connection: sqlite3.Connection, create: bool) -> bytes | None:
        """The host key for cursor tags, created with the first minted token in this database."""
        stored = self._meta(connection, CURSOR_KEY_META)
        if stored is None:
            if not create:
                return None
            stored = secrets.token_hex(32)
            self._put_meta(connection, CURSOR_KEY_META, stored)
        if not re.fullmatch(r"[0-9a-f]{64}", stored):
            raise StorageFailure
        return bytes.fromhex(stored)

    def _mint_cursor(self, connection: sqlite3.Connection, principal: str, feed: str | None) -> str:
        key = self._cursor_key(connection, True)
        assert key is not None
        nonce = secrets.token_bytes(CURSOR_NONCE_BYTES)
        issued, owner = cursor_tags(key, feed or "", principal, nonce)
        return (nonce + issued + owner).hex()

    def _missing_cursor(self, connection: sqlite3.Connection, principal: str, feed: str | None,
                        token: str) -> Exception:
        """The answer for a token without a row on this feed: a retired position of this caller
        is expired, one minted for another principal is foreign, anything else is unknown."""
        if len(token) != CURSOR_TOKEN_HEX or not re.fullmatch(r"[0-9a-f]+", token):
            return InvalidCursor()
        key = self._cursor_key(connection, False)
        if key is None:
            return InvalidCursor()
        raw = bytes.fromhex(token)
        nonce = raw[:CURSOR_NONCE_BYTES]
        issued = raw[CURSOR_NONCE_BYTES:CURSOR_NONCE_BYTES + CURSOR_TAG_BYTES]
        owner = raw[CURSOR_NONCE_BYTES + CURSOR_TAG_BYTES:]
        want_issued, want_owner = cursor_tags(key, feed or "", principal, nonce)
        if not hmac.compare_digest(want_issued, issued):
            return InvalidCursor()
        if hmac.compare_digest(want_owner, owner):
            return CursorExpired()
        return ReadForbidden("Cursor belongs to another principal")

    @staticmethod
    def _touch_cursor(connection: sqlite3.Connection, principal: str, token: str) -> None:
        """Mark a retirable row most recently used; the newest row is left unwritten."""
        connection.execute(
            f"""
            UPDATE cursors SET used = ({_NEXT_CURSOR_USE})
            WHERE token = ? AND principal = ? AND used IS NOT NULL
              AND used < (SELECT MAX(used) FROM cursors WHERE principal = ? AND used IS NOT NULL)
            """,
            (principal, token, principal, principal),
        )

    @staticmethod
    def _admit_cursor_row(connection: sqlite3.Connection, principal: str, limit: int) -> int:
        """Retire the least recently used rows beyond `limit` and return the next recency value.
        Legacy rows (`used IS NULL`) are neither counted nor retired."""
        count = int(connection.execute(
            "SELECT COUNT(*) FROM cursors WHERE principal = ? AND used IS NOT NULL", (principal,)
        ).fetchone()[0])
        if count >= limit:
            connection.execute(
                """
                DELETE FROM cursors WHERE token IN (
                    SELECT token FROM cursors WHERE principal = ? AND used IS NOT NULL
                    ORDER BY used ASC LIMIT ?)
                """,
                (principal, count - limit + 1),
            )
        return int(connection.execute(_NEXT_CURSOR_USE, (principal,)).fetchone()[0])

    def _horizon(self, connection: sqlite3.Connection, key: str) -> int:
        value = self._meta(connection, key)
        return 0 if value is None else int(value)

    def _check_history(self, connection: sqlite3.Connection, feed: str | None, position: int,
                       issued: object, *, whole_prefix: bool) -> None:
        """Raise `HistoryExpired` when history this cursor still needed was deleted after it was
        issued. `position` is the event sequence, or the change row for the change feed; a cursor
        with a saved prefix needs every earlier event as well."""
        current = self._horizon(connection, "expired_through_change" if feed else "expired_through_sequence")
        before = int(issued) if isinstance(issued, int) else 0
        if before < current and (whole_prefix or position < current):
            raise HistoryExpired(self._horizon(connection, "expired_through_sequence"))

    def expire(self, now: int | None = None) -> int:
        """Delete history past retention as of `now` (the store clock by default). Each batch is
        its own transaction, so requests interleave with a long backlog. Returns the number of
        events deleted. Called only when the operator enabled `enforce_expiry`."""
        moment = self.clock() if now is None else now
        events = 0
        deleted_any = False
        while True:
            with self._lock:
                connection = self._connect()
                try:
                    connection.execute("BEGIN IMMEDIATE")
                    batch_events, batch_retries = self._expire_batch(connection, moment)
                    connection.execute("COMMIT")
                except sqlite3.Error as error:
                    _rollback(connection)
                    raise StorageFailure from error
                finally:
                    connection.close()
            events += batch_events
            deleted_any = deleted_any or batch_events + batch_retries > 0
            if batch_events < EXPIRY_BATCH and batch_retries < EXPIRY_BATCH:
                break
        if deleted_any:
            # Best effort: move overwritten pages into the database file and empty the log.
            with self._lock:
                connection = self._connect()
                try:
                    connection.execute("PRAGMA wal_checkpoint(TRUNCATE)").fetchall()
                except sqlite3.Error:
                    pass
                finally:
                    connection.close()
        if self.files:
            try:
                self.files.reap()
            except (OSError, sqlite3.Error):
                raise StorageFailure from None
        return events

    def _expire_batch(self, connection: sqlite3.Connection, now: int) -> tuple[int, int]:
        retention = int(self._required_meta(connection, "retention_seconds"))
        # Expired means created + retention <= now: the half-open retry window, applied to events.
        cutoff = now - retention
        boundary = None
        count = 0
        for row in connection.execute(
            "SELECT sequence, created_unix FROM events ORDER BY sequence ASC LIMIT ?", (EXPIRY_BATCH,)
        ).fetchall():
            # Deletion follows sequence order and stops at the first retained event.
            if int(row["created_unix"]) > cutoff:
                break
            boundary = int(row["sequence"])
            count += 1
        if boundary is not None:
            connection.execute(
                """
                INSERT INTO artifact_high_water (actor, artifact_id, revision)
                SELECT actor, json_extract(message_json, '$.artifact_id'), MAX(json_extract(message_json, '$.revision'))
                FROM events
                WHERE sequence <= ? AND json_extract(message_json, '$.type') = 'artifact_revision'
                  AND json_extract(message_json, '$.artifact_id') IS NOT NULL
                GROUP BY actor, json_extract(message_json, '$.artifact_id')
                ON CONFLICT(actor, artifact_id) DO UPDATE SET revision = MAX(revision, excluded.revision)
                """,
                (boundary,),
            )
            change = connection.execute(
                "SELECT MAX(change_seq) FROM changes WHERE event_sequence <= ?", (boundary,)
            ).fetchone()[0]
            connection.execute("DELETE FROM changes WHERE event_sequence <= ?", (boundary,))
            connection.execute("DELETE FROM events WHERE sequence <= ?", (boundary,))
            connection.execute("DELETE FROM prefix_mutation_audience WHERE sequence <= ?", (boundary,))
            connection.execute("DELETE FROM prefix_mutations WHERE sequence <= ?", (boundary,))
            if boundary > self._horizon(connection, "expired_through_sequence"):
                self._put_meta(connection, "expired_through_sequence", str(boundary))
            if change is not None and int(change) > self._horizon(connection, "expired_through_change"):
                self._put_meta(connection, "expired_through_change", str(int(change)))
        retries = connection.execute(
            "DELETE FROM retries WHERE rowid IN (SELECT rowid FROM retries WHERE created_unix <= ? LIMIT ?)",
            (cutoff, EXPIRY_BATCH),
        ).rowcount
        return count, int(retries)

    def consume_signature_nonce(self, key_id: str, nonce: str, expires_unix: int, now_unix: int) -> bool:
        """Record a verified request's nonce; False when this key already used it.

        The nonce commits in its own transaction before the request acts, so a
        crash afterwards leaves it spent and nothing recorded. Rows past their
        expiry are removed in the same transaction.
        """
        with self._lock:
            connection = self._connect()
            try:
                connection.execute("BEGIN IMMEDIATE")
                connection.execute("DELETE FROM signature_nonces WHERE expires_unix < ?", (now_unix,))
                inserted = connection.execute(
                    "INSERT OR IGNORE INTO signature_nonces(key_id, nonce, expires_unix) VALUES (?, ?, ?)",
                    (key_id, nonce, expires_unix),
                ).rowcount
                connection.execute("COMMIT")
                return inserted == 1
            except sqlite3.Error as error:
                _rollback(connection)
                raise StorageFailure from error
            finally:
                connection.close()

    def list_rooms_for(self, principal: str) -> list[JsonObject]:
        with self._lock:
            connection = self._connect()
            try:
                rows = connection.execute(
                    """
                    SELECT DISTINCT r.room_id
                    FROM rooms r
                    WHERE r.world = ?
                      AND (
                        EXISTS(SELECT 1 FROM room_members m WHERE m.room_id = r.room_id AND m.principal = ?)
                        OR EXISTS(SELECT 1 FROM room_invitations i WHERE i.room_id = r.room_id AND i.principal = ?)
                      )
                    ORDER BY r.room_id ASC
                    """,
                    (self.config.world_id, principal, principal),
                ).fetchall()
                out: list[JsonObject] = []
                for row in rows:
                    desc = self._load_room_descriptor(connection, str(row["room_id"]))
                    if desc is not None:
                        out.append(desc)
                return out
            except sqlite3.Error as error:
                raise StorageFailure from error
            finally:
                connection.close()

    def get_room_for(self, room_id: str, principal: str) -> JsonObject | None:
        if ROOM_ID_RE.fullmatch(room_id) is None:
            return None
        with self._lock:
            connection = self._connect()
            try:
                desc = self._load_room_descriptor(connection, room_id)
                if desc is None or not self._is_room_visible_to(connection, room_id, principal):
                    return None
                return desc
            except sqlite3.Error as error:
                raise StorageFailure from error
            finally:
                connection.close()

    def apply_room_operation(self, actor: str, op: JsonObject, body_sha256: str) -> tuple[int, JsonObject]:
        now_iso = datetime.datetime.fromtimestamp(self.clock(), datetime.timezone.utc).strftime(
            "%Y-%m-%dT%H:%M:%SZ"
        )
        with self._lock:
            connection = self._connect()
            try:
                connection.execute("BEGIN IMMEDIATE")
                status_code, response = self._apply_room_op_tx(connection, actor, op, body_sha256, now_iso)
                connection.execute("COMMIT")
                return status_code, response
            except RoomOperationError:
                _rollback(connection)
                raise
            except (sqlite3.Error, ValueError) as error:
                _rollback(connection)
                raise StorageFailure from error
            finally:
                connection.close()

    def _load_room_descriptor(self, connection: sqlite3.Connection, room_id: str) -> JsonObject | None:
        row = connection.execute(
            """
            SELECT room_id, world, name, description, history_visibility, archived,
                   created_by, created_at, updated_at, revision
            FROM rooms WHERE room_id = ? AND world = ?
            """,
            (room_id, self.config.world_id),
        ).fetchone()
        if row is None:
            return None
        member_rows = connection.execute(
            "SELECT principal, role FROM room_members WHERE room_id = ? ORDER BY principal ASC",
            (room_id,),
        ).fetchall()
        invite_rows = connection.execute(
            "SELECT principal, invited_by, invited_at FROM room_invitations WHERE room_id = ? ORDER BY principal ASC",
            (room_id,),
        ).fetchall()
        return {
            "room_id": str(row["room_id"]),
            "world": str(row["world"]),
            "name": str(row["name"]),
            "description": None if row["description"] is None else str(row["description"]),
            "history_visibility": str(row["history_visibility"]),
            "archived": bool(row["archived"]),
            "members": [{"principal": str(m["principal"]), "role": str(m["role"])} for m in member_rows],
            "invited": [
                {
                    "principal": str(i["principal"]),
                    "invited_by": str(i["invited_by"]),
                    "invited_at": str(i["invited_at"]),
                }
                for i in invite_rows
            ],
            "created_by": str(row["created_by"]),
            "created_at": str(row["created_at"]),
            "updated_at": str(row["updated_at"]),
            "revision": int(row["revision"]),
        }

    def _is_room_visible_to(self, connection: sqlite3.Connection, room_id: str, principal: str) -> bool:
        m = connection.execute(
            "SELECT 1 FROM room_members WHERE room_id = ? AND principal = ?",
            (room_id, principal),
        ).fetchone()
        if m is not None:
            return True
        inv = connection.execute(
            "SELECT 1 FROM room_invitations WHERE room_id = ? AND principal = ?",
            (room_id, principal),
        ).fetchone()
        return inv is not None

    def _room_member_role(self, connection: sqlite3.Connection, room_id: str, principal: str) -> str | None:
        row = connection.execute(
            "SELECT role FROM room_members WHERE room_id = ? AND principal = ?",
            (room_id, principal),
        ).fetchone()
        return None if row is None else str(row["role"])

    def _require_visible_room(self, connection: sqlite3.Connection, room_id: str, actor: str) -> JsonObject:
        desc = self._load_room_descriptor(connection, room_id)
        if desc is None or not self._is_room_visible_to(connection, room_id, actor):
            raise RoomOperationError(404, "not_found", "Room not found")
        return desc

    def _require_steward_active(self, connection: sqlite3.Connection, room_id: str, actor: str) -> JsonObject:
        desc = self._require_visible_room(connection, room_id, actor)
        if self._room_member_role(connection, room_id, actor) != "steward":
            raise RoomOperationError(403, "forbidden", "Steward role is required for this room operation")
        if bool(desc["archived"]):
            raise RoomOperationError(409, "room_archived", "Room is archived")
        return desc

    def _apply_room_op_tx(
        self, connection: sqlite3.Connection, actor: str, op: JsonObject, body_sha256: str, now_iso: str
    ) -> tuple[int, JsonObject]:
        op_id = str(op["id"])
        op_type = str(op["type"])
        prior = connection.execute(
            "SELECT body_sha256, status_code, response_json FROM room_operations WHERE actor = ? AND op_id = ?",
            (actor, op_id),
        ).fetchone()
        if prior is not None:
            if str(prior["body_sha256"]) != body_sha256:
                raise RoomOperationError(409, "id_conflict", "Operation id was already used with a different body")
            parsed = json.loads(str(prior["response_json"]))
            assert isinstance(parsed, dict)
            return int(prior["status_code"]), parsed

        response: JsonObject
        status_code = 200
        if op_type == "room.create":
            room_id = f"room:{secrets.token_hex(12)}"
            name = str(op["name"])
            raw_desc = op.get("description")
            description = None if raw_desc is None else str(raw_desc)
            hv = str(op.get("history_visibility") or "addressed_at_send_time")
            connection.execute(
                """
                INSERT INTO rooms (room_id, world, name, description, history_visibility, archived,
                                   created_by, created_at, updated_at, revision)
                VALUES (?, ?, ?, ?, ?, 0, ?, ?, ?, 1)
                """,
                (room_id, self.config.world_id, name, description, hv, actor, now_iso, now_iso),
            )
            connection.execute(
                "INSERT INTO room_members (room_id, principal, role) VALUES (?, ?, 'steward')",
                (room_id, actor),
            )
            desc = self._load_room_descriptor(connection, room_id)
            assert desc is not None
            status_code = 201
            response = {"operation_id": op_id, "room": desc}
        elif op_type == "room.rename":
            room_id = str(op["room_id"])
            current = self._require_steward_active(connection, room_id, actor)
            name = str(op["name"])
            if "description" in op:
                raw_desc = op["description"]
                description = None if raw_desc is None else str(raw_desc)
            else:
                cur_desc = current["description"]
                description = None if cur_desc is None else str(cur_desc)
            connection.execute(
                "UPDATE rooms SET name = ?, description = ?, updated_at = ?, revision = revision + 1 WHERE room_id = ? AND world = ?",
                (name, description, now_iso, room_id, self.config.world_id),
            )
            desc = self._load_room_descriptor(connection, room_id)
            assert desc is not None
            response = {"operation_id": op_id, "room": desc}
        elif op_type == "room.archive":
            room_id = str(op["room_id"])
            self._require_steward_active(connection, room_id, actor)
            connection.execute(
                "UPDATE rooms SET archived = 1, updated_at = ?, revision = revision + 1 WHERE room_id = ? AND world = ?",
                (now_iso, room_id, self.config.world_id),
            )
            desc = self._load_room_descriptor(connection, room_id)
            assert desc is not None
            response = {"operation_id": op_id, "room": desc}
        elif op_type == "room.invite":
            room_id = str(op["room_id"])
            self._require_steward_active(connection, room_id, actor)
            target = str(op["target_principal"])
            if self._room_member_role(connection, room_id, target) is not None:
                raise RoomOperationError(409, "already_member", "Target principal is already a room member")
            connection.execute(
                """
                INSERT INTO room_invitations (room_id, principal, invited_by, invited_at)
                VALUES (?, ?, ?, ?)
                ON CONFLICT(room_id, principal) DO UPDATE SET
                    invited_by = excluded.invited_by,
                    invited_at = excluded.invited_at
                """,
                (room_id, target, actor, now_iso),
            )
            connection.execute(
                "UPDATE rooms SET revision = revision + 1, updated_at = ? WHERE room_id = ? AND world = ?",
                (now_iso, room_id, self.config.world_id),
            )
            desc = self._load_room_descriptor(connection, room_id)
            assert desc is not None
            response = {"operation_id": op_id, "room": desc}
        elif op_type == "room.decline":
            room_id = str(op["room_id"])
            self._require_visible_room(connection, room_id, actor)
            inv = connection.execute(
                "SELECT 1 FROM room_invitations WHERE room_id = ? AND principal = ?",
                (room_id, actor),
            ).fetchone()
            if inv is None:
                raise RoomOperationError(409, "not_invited", "Caller has no pending invitation for this room")
            connection.execute(
                "DELETE FROM room_invitations WHERE room_id = ? AND principal = ?",
                (room_id, actor),
            )
            connection.execute(
                "UPDATE rooms SET revision = revision + 1, updated_at = ? WHERE room_id = ? AND world = ?",
                (now_iso, room_id, self.config.world_id),
            )
            response = {"operation_id": op_id, "room_id": room_id, "declined": True}
        elif op_type == "room.leave":
            room_id = str(op["room_id"])
            self._require_visible_room(connection, room_id, actor)
            if self._room_member_role(connection, room_id, actor) is None:
                raise RoomOperationError(409, "not_a_member", "Caller is not an active member of this room")
            connection.execute(
                "DELETE FROM room_members WHERE room_id = ? AND principal = ?",
                (room_id, actor),
            )
            connection.execute(
                "UPDATE rooms SET revision = revision + 1, updated_at = ? WHERE room_id = ? AND world = ?",
                (now_iso, room_id, self.config.world_id),
            )
            response = {"operation_id": op_id, "room_id": room_id, "left": True}
        elif op_type == "room.member_state":
            room_id = str(op["room_id"])
            state = str(op["state"])
            if state == "joined":
                current = self._require_visible_room(connection, room_id, actor)
                if bool(current["archived"]):
                    raise RoomOperationError(409, "room_archived", "Room is archived")
                inv = connection.execute(
                    "SELECT 1 FROM room_invitations WHERE room_id = ? AND principal = ?",
                    (room_id, actor),
                ).fetchone()
                if inv is None:
                    raise RoomOperationError(409, "not_invited", "Caller has no pending invitation for this room")
                connection.execute(
                    "DELETE FROM room_invitations WHERE room_id = ? AND principal = ?",
                    (room_id, actor),
                )
                connection.execute(
                    "INSERT INTO room_members (room_id, principal, role) VALUES (?, ?, 'member')",
                    (room_id, actor),
                )
                connection.execute(
                    "UPDATE rooms SET revision = revision + 1, updated_at = ? WHERE room_id = ? AND world = ?",
                    (now_iso, room_id, self.config.world_id),
                )
                desc = self._load_room_descriptor(connection, room_id)
                assert desc is not None
                response = {"operation_id": op_id, "room": desc}
            elif state == "removed":
                self._require_steward_active(connection, room_id, actor)
                target = str(op["target_principal"])
                if self._room_member_role(connection, room_id, target) is None:
                    raise RoomOperationError(409, "not_a_member", "Target principal is not a member of this room")
                connection.execute(
                    "DELETE FROM room_members WHERE room_id = ? AND principal = ?",
                    (room_id, target),
                )
                connection.execute(
                    "UPDATE rooms SET revision = revision + 1, updated_at = ? WHERE room_id = ? AND world = ?",
                    (now_iso, room_id, self.config.world_id),
                )
                desc = self._load_room_descriptor(connection, room_id)
                assert desc is not None
                response = {"operation_id": op_id, "room": desc}
            elif state == "role_updated":
                self._require_steward_active(connection, room_id, actor)
                target = str(op["target_principal"])
                role = str(op["role"])
                if self._room_member_role(connection, room_id, target) is None:
                    raise RoomOperationError(409, "not_a_member", "Target principal is not a member of this room")
                connection.execute(
                    "UPDATE room_members SET role = ? WHERE room_id = ? AND principal = ?",
                    (role, room_id, target),
                )
                connection.execute(
                    "UPDATE rooms SET revision = revision + 1, updated_at = ? WHERE room_id = ? AND world = ?",
                    (now_iso, room_id, self.config.world_id),
                )
                desc = self._load_room_descriptor(connection, room_id)
                assert desc is not None
                response = {"operation_id": op_id, "room": desc}
            else:
                raise StorageFailure
        else:
            raise StorageFailure

        connection.execute(
            "INSERT INTO room_operations (actor, op_id, body_sha256, status_code, response_json) VALUES (?, ?, ?, ?, ?)",
            (actor, op_id, body_sha256, status_code, json.dumps(response, ensure_ascii=False, separators=(",", ":"))),
        )
        return status_code, response

    def event_count(self) -> int:
        with self._lock:
            connection = self._connect()
            try:
                row = connection.execute("SELECT COUNT(*) FROM events").fetchone()
                return int(row[0])
            finally:
                connection.close()

    def _meta(self, connection: sqlite3.Connection, key: str) -> str | None:
        row = connection.execute("SELECT value FROM meta WHERE key = ?", (key,)).fetchone()
        if row is None:
            return None
        return str(row["value"])

    def _required_meta(self, connection: sqlite3.Connection, key: str) -> str:
        value = self._meta(connection, key)
        if value is None:
            raise StorageFailure
        return value

    def _put_meta(self, connection: sqlite3.Connection, key: str, value: str) -> None:
        connection.execute(
            "INSERT INTO meta (key, value) VALUES (?, ?) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            (key, value),
        )


def cursor_tags(key: bytes, feed: str, principal: str, nonce: bytes) -> tuple[bytes, bytes]:
    """Truncated HMAC-SHA-256 tags of a minted read position (#588), as in the Rust host.

    The issue tag binds the nonce to this host and feed; the owner tag adds the principal.
    """
    feed_bytes = feed.encode("utf-8")
    owner_bytes = principal.encode("utf-8")
    framed_feed = len(feed_bytes).to_bytes(4, "big") + feed_bytes
    issued = hmac.new(key, _CURSOR_DOMAIN + b"issued\0" + framed_feed + nonce, hashlib.sha256).digest()
    owner = hmac.new(
        key,
        _CURSOR_DOMAIN + b"owner\0" + framed_feed + len(owner_bytes).to_bytes(4, "big") + owner_bytes + nonce,
        hashlib.sha256,
    ).digest()
    return issued[:CURSOR_TAG_BYTES], owner[:CURSOR_TAG_BYTES]


def tokens_equal(left: str, right: str) -> bool:
    """Compare digests so neither the content nor the length of a token affects timing."""
    left_digest = hashlib.sha256(left.encode("utf-8", "surrogatepass")).digest()
    right_digest = hashlib.sha256(right.encode("utf-8", "surrogatepass")).digest()
    return hmac.compare_digest(left_digest, right_digest)


def visible_header(value: str) -> bool:
    return all(character == "\t" or " " <= character <= "~" for character in value)


def authenticate(header: str | None, credentials: tuple[Credential, ...]) -> Credential | None:
    if not header or not visible_header(header):
        return None
    scheme, separator, token = header.partition(" ")
    if not separator or scheme.lower() != "bearer":
        return None
    token = token.strip()
    if not token:
        return None
    for credential in credentials:
        if credential.token is not None and tokens_equal(credential.token, token):
            return credential
    return None


def json_content_type(value: str | None) -> bool:
    if not value:
        return False
    media = value.split(";", 1)[0].strip()
    return media.lower() == "application/json"


def expiry_interval(retention_seconds: int) -> int:
    """The pass interval and advertised `max_delay_seconds`: the retention period, at most an hour."""
    return max(1, min(retention_seconds, MAX_EXPIRY_INTERVAL_SECONDS))


def problem(status: int, code: str, title: str) -> JsonObject:
    detail: JsonObject = {
        "type": f"https://agentciv.io/problems/{code}",
        "title": title,
        "status": status,
        "code": code,
    }
    return detail


def usable_signing_keys(config: HostConfig) -> tuple[SigningKey, ...]:
    """Configured keys whose algorithm this Python can verify and whose self-test passed."""
    return tuple(key for key in config.signing_keys if key.alg in VERIFIERS)


def unavailable_key_notice(config: HostConfig) -> str | None:
    """Count keys whose algorithm has no verifier here. A failed self-test is logged separately."""
    skipped = sum(
        1 for key in config.signing_keys if key.alg not in VERIFIERS and key.alg not in SELF_TEST_FAILURES
    )
    if not skipped:
        return None
    return (
        f"signed requests are off for {skipped} configured key(s): this Python cannot verify "
        "their algorithm; install the cryptography package from requirements-dev.txt to enable them"
    )


class CommonsServer(ThreadingHTTPServer):
    # Closing the host must drain handlers before callers remove or reopen its database.
    daemon_threads = False
    allow_reuse_address = True
    # At most this many connections are served at once, as in the Rust host. A connection past
    # it is not taken from the listen backlog until one ends, so a caller holding sockets open
    # cannot exhaust this process's threads or file descriptors. A request that stops arriving
    # is still closed by the handler's ten-second socket timeout; a caller that keeps sending a
    # byte now and then holds its slot. This is a resource bound, not rate limiting.
    connection_slots = 128
    config: HostConfig
    store: Store
    # The advertised origin: the configured public origin, or the loopback listening origin.
    origin: str
    # Where this process actually listens; always loopback.
    listen_origin: str
    serve_thread: threading.Thread
    # Configured keys whose algorithm this Python can verify; empty disables signed requests.
    signing_keys: tuple[SigningKey, ...]
    # The verified peer list, when one is configured.
    peers: ServedPeers | None
    # Whether the one log line for an expired list was written.
    peers_expiry_logged: bool
    # The verified room key rotation chain, when one is configured. It does not expire.
    rotations: ServedRotations | None
    # Whether a `room_key.changed` event was ever recorded (`discovery.room_key_history`).
    room_key_history: bool

    def server_bind(self) -> None:
        # HTTPServer.server_bind reverse-resolves the listen address before listen().
        # That lookup can block on a macOS runner until a readiness check has given up.
        socketserver.TCPServer.server_bind(self)
        bound_host, bound_port = listen_pair(self.server_address)
        self.server_name = bound_host
        self.server_port = bound_port

    def __init__(self, config: HostConfig, store: Store) -> None:
        if ":" in config.listen[0]:
            self.address_family = socket.AF_INET6
        self._slots = threading.BoundedSemaphore(self.connection_slots)
        self._stopping = threading.Event()
        self._watch_cond = threading.Condition()
        self._watch_generation = 0
        self._active_watchers: dict[str, int] = {}
        self._expiry_thread: threading.Thread | None = None
        super().__init__(config.listen, Handler)
        self.config = config
        self.store = store
        self.listen_origin = http_origin(self.server_address)
        self.origin = config.public_origin or self.listen_origin
        self.signing_keys = usable_signing_keys(config)
        self.peers = None
        self.peers_expiry_logged = False
        if config.peers_path is not None:
            # The advertised origin is known only once the listener is bound. A list that
            # fails any check stops startup: the operator asked for it to be served.
            try:
                self.peers = load_served_peers(
                    config.peers_path,
                    now=store.clock(),
                    world_id=config.world_id,
                    origin=self.origin,
                    room_keys=config.room_keys,
                )
            except ConfigError:
                self.server_close()
                raise
        self.rotations = None
        if config.room_key_rotations_path is not None:
            # Checked against the advertised origin and the configured room keys, like the list.
            try:
                self.rotations = load_served_rotations(
                    config.room_key_rotations_path,
                    now=store.clock(),
                    world_id=config.world_id,
                    origin=self.origin,
                    room_keys=config.room_keys,
                )
            except ConfigError:
                self.server_close()
                raise
        # Every discovery check has passed, so a refused start records nothing. Sync startup
        # state (if deferred) and record any room key change.
        try:
            store.sync_startup()
            store.sync_room_keys(
                [key.key_id for key in config.room_keys],
                () if self.rotations is None else self.rotations.links,
            )
            self.room_key_history = store.room_key_history_recorded()
        except (ConfigError, StorageFailure):
            self.server_close()
            raise
        if config.enforce_expiry:
            # The startup pass already ran in `sync_startup`; later passes wait a full interval.
            worker = threading.Thread(target=self._expire_periodically, name="agentciv-python-expiry", daemon=True)
            worker.start()
            self._expiry_thread = worker

    def _expire_periodically(self) -> None:
        interval = expiry_interval(self.config.retention_seconds)
        while not self._stopping.wait(interval):
            try:
                self.store.expire()
            except StorageFailure:
                # A failed pass is retried at the next interval.
                continue

    def process_request(self, request: socket.socket | tuple[bytes, socket.socket], client_address: object) -> None:
        """Wait for a free slot before serving, but never past a stop."""
        while not self._slots.acquire(timeout=0.1):
            if self._stopping.is_set():
                self.shutdown_request(request)
                return
        try:
            super().process_request(request, client_address)
        except BaseException:
            self._slots.release()
            raise

    def process_request_thread(self, request: socket.socket | tuple[bytes, socket.socket], client_address: object) -> None:
        try:
            super().process_request_thread(request, client_address)
        finally:
            self._slots.release()

    def watch_generation(self) -> int:
        with self._watch_cond:
            return self._watch_generation

    def notify_watchers(self) -> None:
        with self._watch_cond:
            self._watch_generation += 1
            self._watch_cond.notify_all()

    def wait_for_watch(self, seen_generation: int, timeout: float) -> None:
        if timeout <= 0 or self._stopping.is_set():
            return
        with self._watch_cond:
            if self._watch_generation != seen_generation or self._stopping.is_set():
                return
            self._watch_cond.wait(timeout=timeout)

    def acquire_watcher(self, principal: str) -> bool:
        with self._watch_cond:
            current = self._active_watchers.get(principal, 0)
            if current >= self.config.watch_max_per_principal:
                return False
            self._active_watchers[principal] = current + 1
            return True

    def release_watcher(self, principal: str) -> None:
        with self._watch_cond:
            current = self._active_watchers.get(principal, 0)
            if current <= 1:
                self._active_watchers.pop(principal, None)
            else:
                self._active_watchers[principal] = current - 1

    def shutdown(self) -> None:
        self._stopping.set()
        self.notify_watchers()
        super().shutdown()

    def server_close(self) -> None:
        # The request thread pool does not own the periodic worker. A pass already
        # in progress must release SQLite before the caller can retire the store.
        self._stopping.set()
        self.notify_watchers()
        super().server_close()
        if self._expiry_thread is not None:
            self._expiry_thread.join()
        if self.store.files:
            self.store.files.lock.close()

    def handle_error(self, request: socket.socket | tuple[bytes, socket.socket], client_address: object) -> None:
        """A caller that left or stalled before its answer is ordinary; anything else is a defect
        and keeps the standard report on standard error. No request content is printed."""
        if isinstance(sys.exc_info()[1], (ConnectionError, TimeoutError)):
            return
        super().handle_error(request, client_address)

    def live_peers(self) -> tuple[ServedPeers, int] | None:
        """The peer list and the seconds it stays valid, or None when no list is configured
        or its `not_after` has passed. The first expired reading writes one log line."""
        if self.peers is None:
            return None
        remaining = self.peers.not_after - self.store.clock()
        if remaining >= 0:
            return self.peers, remaining
        if not self.peers_expiry_logged:
            self.peers_expiry_logged = True
            print(
                "peer list expired; discovery.peers is withdrawn until a restart with a current list",
                file=sys.stderr,
                flush=True,
            )
        return None

    def descriptor(self) -> JsonObject:
        described: JsonObject = {
            "protocol_version": PROTOCOL_VERSION,
            "profile": PROFILE,
            "type": "world",
            "id": self.config.world_id,
            "title": self.config.title,
            "capabilities": [
                "events.read",
                "events.window",
                "messages.submit",
                "collaboration.submit",
                "collaboration.references",
                "collaboration.basis",
                "collaboration.grievances",
                "collaboration.commitments",
                "collaboration.grant_events",
                "collaboration.grant_paths",
                "events.prefix.validate",
                "submit.prefix.condition",
                "submit.terms.condition",
                "events.changes",
                *(["history.expiry"] if self.config.enforce_expiry else []),
            ],
            "endpoints": {
                "events": f"{self.origin}/events",
                "event_window": f"{self.origin}/events/window",
                "submit": f"{self.origin}/submit",
                "collaborate": f"{self.origin}/collaborate",
                "changes": f"{self.origin}/changes",
            },
            "submit_terms_revision": self.store.terms_revision,
            "history": {
                "visibility": self.config.visibility,
                "retention_seconds": self.config.retention_seconds,
                # `history.expiry` appears only while enforced expiry is on.
                **({"expiry": {"max_delay_seconds": expiry_interval(self.config.retention_seconds)}}
                   if self.config.enforce_expiry else {}),
            },
            "authentication": {
                "events": "bearer",
                "event_window": "bearer",
                "submit": "bearer",
                "collaborate": "bearer",
                "changes": "bearer",
                "outside_systems": "not_granted",
            },
            "limits": {"max_payload_bytes": self.config.max_payload_bytes,
                       "max_prefix_events": None,
                       "max_prefix_bytes": None,
                       "max_cursor_principals": MAX_CURSOR_OWNERS,
                       "max_cursors_per_principal": MAX_CURSORS_PER_OWNER,
                       "window_max_items": MAX_WINDOW_SIDE},
        }
        if self.config.watch:
            caps = described["capabilities"]
            endpoints = described["endpoints"]
            authentication = described["authentication"]
            limits = described["limits"]
            if (
                isinstance(caps, list)
                and isinstance(endpoints, dict)
                and isinstance(authentication, dict)
                and isinstance(limits, dict)
            ):
                caps.append("events.watch")
                endpoints["watch"] = f"{self.origin}/watch"
                authentication["watch"] = "bearer"
                limits["watch_max_wait_seconds"] = self.config.watch_max_wait_seconds
                limits["watch_max_per_principal"] = self.config.watch_max_per_principal
        if self.store.files:
            described["attachments"] = {"max_file_bytes": self.store.files.config.max_file_bytes}
            caps = described["capabilities"]
            assert isinstance(caps, list)
            caps.append("attachments.v1")
        if self.config.activities:
            described["activities"] = [dict(item) for item in self.config.activities]
            caps = described["capabilities"]
            assert isinstance(caps, list)
            caps.append("activities.catalog")
        # `world.charter` appears once a charter was configured and stays after removal.
        charter = self.store.charter_descriptor()
        if charter is not None:
            described["charter"] = charter
            capabilities = described["capabilities"]
            endpoints = described["endpoints"]
            authentication = described["authentication"]
            if isinstance(capabilities, list) and isinstance(endpoints, dict) and isinstance(authentication, dict):
                capabilities.append("world.charter")
                endpoints["charter"] = f"{self.origin}/charter"
                authentication["charter"] = "none"
        # `world.oversight` follows the same rule. Discovery reads no credential, so every reader
        # receives the same pointer.
        oversight = self.store.oversight_descriptor()
        if oversight is not None:
            described["oversight"] = oversight
            capabilities = described["capabilities"]
            endpoints = described["endpoints"]
            authentication = described["authentication"]
            if isinstance(capabilities, list) and isinstance(endpoints, dict) and isinstance(authentication, dict):
                capabilities.append("world.oversight")
                endpoints["oversight"] = f"{self.origin}/oversight"
                authentication["oversight"] = "none"
        # `world.autonomy_case` follows the same rule. Discovery reads no credential, so every
        # reader receives the same pointer.
        autonomy_case = self.store.autonomy_case_descriptor()
        if autonomy_case is not None:
            described["autonomy_case"] = autonomy_case
            capabilities = described["capabilities"]
            endpoints = described["endpoints"]
            authentication = described["authentication"]
            if isinstance(capabilities, list) and isinstance(endpoints, dict) and isinstance(authentication, dict):
                capabilities.append("world.autonomy_case")
                endpoints["autonomy_case"] = f"{self.origin}/autonomy-case"
                authentication["autonomy_case"] = "none"
        # `world.ending` appears once a planned ending was ever recorded and stays after its
        # removal so readers can follow the `ending.noticed` history. It has no endpoint.
        ending = self.store.ending_descriptor()
        if ending is not None:
            described["ending"] = ending
            capabilities = described["capabilities"]
            if isinstance(capabilities, list):
                capabilities.append("world.ending")
        # `room_keys` and `referral_preference` are operator statements that stand without a list.
        # `discovery.peers` is advertised only while a verified, unexpired list is served.
        if self.config.room_keys:
            described["room_keys"] = [key.descriptor() for key in self.config.room_keys]
        if self.config.referral_preference is not None:
            described["referral_preference"] = self.config.referral_preference
        if self.live_peers() is not None:
            capabilities = described["capabilities"]
            endpoints = described["endpoints"]
            authentication = described["authentication"]
            if isinstance(capabilities, list) and isinstance(endpoints, dict) and isinstance(authentication, dict):
                capabilities.append("discovery.peers")
                endpoints["peers"] = f"{self.origin}{PEERS_PATH}"
                authentication["peers"] = "none"
        if self.config.webfinger:
            capabilities = described["capabilities"]
            endpoints = described["endpoints"]
            authentication = described["authentication"]
            if isinstance(capabilities, list) and isinstance(endpoints, dict) and isinstance(authentication, dict):
                capabilities.append("discovery.webfinger")
                endpoints["webfinger"] = f"{self.origin}{WEBFINGER_PATH}"
                authentication["webfinger"] = "none"
        if self.config.enable_rooms:
            capabilities = described["capabilities"]
            endpoints = described["endpoints"]
            authentication = described["authentication"]
            if isinstance(capabilities, list) and isinstance(endpoints, dict) and isinstance(authentication, dict):
                capabilities.append("rooms.v1")
                endpoints["rooms"] = f"{self.origin}/rooms"
                authentication["rooms"] = "bearer"
        # The rotation chain has no expiry, so it is advertised whenever one was loaded.
        if self.rotations is not None:
            capabilities = described["capabilities"]
            endpoints = described["endpoints"]
            authentication = described["authentication"]
            if isinstance(capabilities, list) and isinstance(endpoints, dict) and isinstance(authentication, dict):
                capabilities.append("discovery.room_key_rotations")
                endpoints["room_key_rotations"] = f"{self.origin}{ROOM_KEYS_PATH}"
                authentication["room_key_rotations"] = "none"
        # `room_key.changed` events are read at the events endpoint; the capability tells a
        # reader to look, and stays after the keys are removed. It adds no endpoint.
        if self.room_key_history:
            capabilities = described["capabilities"]
            if isinstance(capabilities, list):
                capabilities.append("discovery.room_key_history")
        if self.signing_keys:
            capabilities = described["capabilities"]
            authentication = described["authentication"]
            if isinstance(capabilities, list) and isinstance(authentication, dict):
                capabilities.append("auth.signature")
                authentication["signature"] = {
                    "preimage": SIGNATURE_DOMAIN,
                    "algorithms": sorted({key.alg for key in self.signing_keys}),
                    "canonical_origin": self.origin,
                    "clock_skew_seconds": SIGNATURE_CLOCK_SKEW_SECONDS,
                    "nonce_ttl_seconds": SIGNATURE_NONCE_TTL_SECONDS,
                }
        return described


class Handler(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    server_version = "agentciv-http-commons-python"
    sys_version = ""
    # A signed request's body, read to hash it before the endpoint runs.
    _preread: bytes | None = None

    def version_string(self) -> str:
        return self.server_version

    def _commons(self) -> CommonsServer:
        if not isinstance(self.server, CommonsServer):
            raise StorageFailure
        return self.server

    def setup(self) -> None:
        super().setup()
        self.connection.settimeout(10)

    def log_message(self, fmt: str, *args: object) -> None:
        return

    def do_GET(self) -> None:
        self.close_connection = True
        path = urllib.parse.urlsplit(self.path)
        server = self._commons()
        if path.path == "/.well-known/agentciv":
            self._json(200, server.descriptor())
            return
        if path.path == PEERS_PATH:
            self._peers(with_body=True)
            return
        if path.path == ROOM_KEYS_PATH:
            self._rotations(with_body=True)
            return
        if path.path == WEBFINGER_PATH:
            self._webfinger(path.query, with_body=True)
            return
        if path.path.startswith("/attachments/"):
            self._attachment(path.path)
            return
        if path.path == "/events":
            self._events(path.query)
            return
        if path.path == "/events/window":
            self._event_window(path.query)
            return
        if path.path == "/watch":
            self._watch(path.query)
            return
        if path.path == "/charter" or path.path.startswith("/charter/sha256/"):
            self._charter(path.path)
            return
        if path.path == "/oversight" or path.path.startswith("/oversight/sha256/"):
            self._oversight(path.path)
            return
        if path.path == "/autonomy-case" or path.path.startswith("/autonomy-case/sha256/"):
            self._autonomy_case(path.path)
            return
        if path.path == "/changes":
            self._changes(path.query)
            return
        if path.path == "/rooms":
            self._rooms_list()
            return
        if path.path.startswith("/rooms/"):
            self._room_get(path.path[len("/rooms/"):])
            return
        self._problem(404, "not_found", "Not found")

    def do_HEAD(self) -> None:
        self.close_connection = True
        parsed = urllib.parse.urlsplit(self.path)
        target = parsed.path
        if target == "/.well-known/agentciv":
            self._json(200, self._commons().descriptor(), with_body=False)
            return
        if target == PEERS_PATH:
            self._peers(with_body=False)
            return
        if target == ROOM_KEYS_PATH:
            self._rotations(with_body=False)
            return
        if target == WEBFINGER_PATH:
            self._webfinger(parsed.query, with_body=False)
            return
        if target == "/charter" or target.startswith("/charter/sha256/"):
            self._charter(target, with_body=False)
            return
        if target == "/oversight" or target.startswith("/oversight/sha256/"):
            self._oversight(target, with_body=False)
            return
        if target == "/autonomy-case" or target.startswith("/autonomy-case/sha256/"):
            self._autonomy_case(target, with_body=False)
            return
        self._unsupported_method()

    def do_PUT(self) -> None:
        self._other_method()

    def do_DELETE(self) -> None:
        self._other_method()

    def do_PATCH(self) -> None:
        self._other_method()

    def do_OPTIONS(self) -> None:
        self._other_method()

    def _unsupported_method(self) -> None:
        """What this process answered for these methods before it served a peer list."""
        self.send_error(501, f"Unsupported method ({self.command!r})")

    def _other_method(self) -> None:
        """A method that only the discovery statement paths answer, with `405` and `Allow`."""
        self.close_connection = True
        if urllib.parse.urlsplit(self.path).path in (PEERS_PATH, ROOM_KEYS_PATH, WEBFINGER_PATH):
            self._peers_method_not_allowed()
            return
        self._unsupported_method()

    def _peers_method_not_allowed(self) -> None:
        """`405` for any method but `GET` and `HEAD`, whether or not a list is configured."""
        try:
            # The submission limit can be smaller than one buffered read. Leaving
            # a small refused body on the socket can reset the connection before
            # the client sees 405. These bytes never enter the submission path.
            limit = self._commons().config.max_payload_bytes
            # Preserve the existing chunk decoder. Fixed lengths above the
            # configured limit use the same timed discard as other refusals.
            if self.headers.get("Transfer-Encoding") is not None:
                limit = max(limit, SMALL_REFUSAL_BYTES)
            self._read_limited(limit)
        except MalformedJson:
            pass
        self.send_response(405, REASONS[405])
        self.send_header("Allow", "GET, HEAD")
        self.send_header("Content-Length", "0")
        self.send_header("Connection", "close")
        self.end_headers()

    def _peers(self, with_body: bool) -> None:
        """The operator's signed peer list, byte for byte. No request header or query changes
        the response, so a credential is never read. The cache lifetime never reaches past
        the list's `not_after`; after it the path is `404`."""
        live = self._commons().live_peers()
        if live is None:
            self._problem(404, "not_found", "Not found", with_body=with_body)
            return
        served, remaining = live
        self.send_response(200, "OK")
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(served.body)))
        self.send_header("ETag", served.etag)
        self.send_header("Cache-Control", f"public, max-age={min(remaining, MAX_PEER_CACHE_SECONDS)}")
        self.send_header("Connection", "close")
        self.end_headers()
        if with_body:
            self.wfile.write(served.body)

    def _rotations(self, with_body: bool) -> None:
        """The operator's signed room key rotation chain, byte for byte. No request header or
        query changes the response, so a credential is never read."""
        served = self._commons().rotations
        if served is None:
            self._problem(404, "not_found", "Not found", with_body=with_body)
            return
        self.send_response(200, "OK")
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(served.body)))
        self.send_header("ETag", served.etag)
        self.send_header("Cache-Control", f"public, max-age={MAX_ROTATION_CACHE_SECONDS}")
        self.send_header("Connection", "close")
        self.end_headers()
        if with_body:
            self.wfile.write(served.body)

    def _webfinger(self, query: str, with_body: bool) -> None:
        """An RFC 7033 answer for this world's origin or id only; every other resource gets
        the same `404`. No credential is read, and every answer allows any origin to read it."""
        server = self._commons()
        if not server.config.webfinger:
            self._problem(404, "not_found", "Not found", with_body=with_body)
            return
        cors = [("Access-Control-Allow-Origin", "*")]
        # The request line was read as Latin-1. Recover its bytes and read them as UTF-8, as
        # the Rust host does, so unescaped non-ASCII bytes count and compare the same way.
        try:
            text: str | None = query.encode("latin-1").decode("utf-8")
        except (UnicodeEncodeError, UnicodeDecodeError):
            text = None
        parsed = None if text is None else parse_webfinger_query(text)
        if parsed is None:
            body = json.dumps(problem(400, "invalid_webfinger_query", "Invalid WebFinger query"))
            self._bytes(400, body.encode("utf-8"), "application/problem+json", cors, with_body)
            return
        resource, rels = parsed
        if not names_world(resource, server.origin, server.config.world_id):
            body = json.dumps(problem(404, "not_found", "Not found"))
            self._bytes(404, body.encode("utf-8"), "application/problem+json", cors, with_body)
            return
        live = server.live_peers()
        document = webfinger_document(
            server.origin, server.config.world_id, live is not None, server.rotations is not None, rels
        )
        payload = json.dumps(document, sort_keys=True, separators=(",", ":")).encode("utf-8")
        max_age = MAX_WEBFINGER_CACHE_SECONDS if live is None else min(live[1], MAX_WEBFINGER_CACHE_SECONDS)
        self.send_response(200, "OK")
        self.send_header("Content-Type", "application/jrd+json")
        self.send_header("Content-Length", str(len(payload)))
        self.send_header("Cache-Control", f"public, max-age={max_age}")
        self.send_header("Access-Control-Allow-Origin", "*")
        self.send_header("Connection", "close")
        self.end_headers()
        if with_body:
            self.wfile.write(payload)

    def do_POST(self) -> None:
        self.close_connection = True
        path = urllib.parse.urlsplit(self.path)
        if path.path in (PEERS_PATH, ROOM_KEYS_PATH, WEBFINGER_PATH):
            self._peers_method_not_allowed()
            return
        if path.path.startswith("/attachments/"):
            self._attachment(path.path)
            return
        if path.path == "/submit":
            self._submit()
            return
        if path.path.startswith("/submit/terms/"):
            self._submit(path.path.removeprefix("/submit/terms/"))
            return
        if path.path == "/collaborate":
            self._collaborate()
            return
        if path.path == "/rooms":
            self._rooms_post()
            return
        self._problem(404, "not_found", "Not found")

    def _attachment(self, path: str) -> None:
        server = self._commons()
        files = server.store.files
        match = re.fullmatch(r"/attachments/([a-f0-9]{32})(/data)?", path)
        upload = self.command == "POST"
        if files is None or not match or (upload and match[2]):
            self._problem(404, "not_found", "Not found")
            return
        if not files.gate.acquire(blocking=False):
            self._problem(503, "attachment_unavailable", "Attachment unavailable")
            return
        unread = upload
        try:
            user = self._identify(server, files.config.max_file_bytes if upload else None)
            if user is None:
                return
            event = "event:" + match[1]
            offer, info = files.metadata(event, user)
            if upload:
                files.admit(user, offer, info)
                if self.headers.get("Content-Type") != "application/octet-stream":
                    raise FileRefusal(422, "attachment_mismatch")
                unread = False
                body, too_large = self._read_limited(offer.size)
                if too_large or body is None:
                    raise FileRefusal(422, "attachment_mismatch")
                files.upload(event, user, body)
                self._json(200, {"file": offer.document(), "ready": True})
            elif match[2]:
                if not info["ready"]:
                    raise FileRefusal
                if len(self.headers.get_all("Range") or []) > 1:
                    raise FileRefusal(416, "invalid_range")
                header = self.headers.get("Range")
                start, end = file_range(header, offer.size)
                file = files.path(event)
                if file.is_symlink() or not file.is_file() or file.stat().st_size != offer.size:
                    raise OSError
                with file.open("rb") as stream:
                    stream.seek(start)
                    data = stream.read(end - start + 1)
                if (len(data) != end - start + 1 or (len(data) == offer.size and not offer.matches(data))
                        or files.metadata(event, user) != (offer, info)):
                    raise OSError
                headers = [("Accept-Ranges", "bytes"), ("Content-Disposition", "attachment"),
                           ("X-Content-Type-Options", "nosniff")]
                if header is not None:
                    headers.append(("Content-Range", f"bytes {start}-{end}/{offer.size}"))
                self._bytes(206 if header is not None else 200, data, "application/octet-stream", headers)
            else:
                self._json(200, info)
        except FileRefusal as error:
            if unread:
                try:
                    self._read_limited(files.config.max_file_bytes)
                except MalformedJson:
                    pass
            if error.status == 416:
                self._bytes(416, json.dumps(problem(416, error.code, "Attachment unavailable")).encode(),
                            "application/problem+json", [("Content-Range", f"bytes */{offer.size}")])
            else:
                self._problem(error.status, error.code, "Attachment unavailable")
        except (OSError, sqlite3.Error, MalformedJson, ValueError):
            self._problem(503, "attachment_unavailable", "Attachment unavailable")
        finally:
            files.gate.release()

    def _events(self, query: str) -> None:
        server = self._commons()
        credential = self._identify(server)
        if credential is None:
            return
        params = urllib.parse.parse_qs(query, keep_blank_values=True)
        values = params.get("after")
        # A repeated `after` is an invalid cursor, reported after the read grant check.
        after = None if values is None else values[0] if len(values) == 1 else ""
        prefix = params.get("prefix")
        if prefix is not None and prefix != ["validate"]:
            after = ""
        try:
            page = server.store.read_page(credential.principal, after, credential.read, prefix == ["validate"])
        except ReadForbidden as error:
            self._problem(403, "forbidden", error.title)
            return
        except InvalidCursor:
            self._problem(400, "invalid_cursor", "Cursor is malformed")
            return
        except CursorExpired as error:
            self._cursor_expired(error)
            return
        except PrefixChanged:
            self._problem(410, "prefix_changed", "Earlier permitted history changed")
            return
        except PrefixUnavailable:
            self._problem(410, "prefix_unavailable", "Earlier permitted history could not be validated")
            return
        except CursorCapacity:
            self._problem(429, "cursor_capacity", "Caller cursor capacity is exhausted")
            return
        except StorageFailure:
            self._problem(500, "storage_failed", "Events could not be read")
            return
        self._json(200, page)

    def _charter(self, path: str, *, with_body: bool = True) -> None:
        """Unauthenticated charter bytes: current at `/charter`, any version by digest."""
        digest = None if path == "/charter" else path[len("/charter/sha256/"):]
        self._addressed_document(CHARTER, digest, "Charter could not be read", with_body=with_body)

    def _oversight(self, path: str, *, with_body: bool = True) -> None:
        """Unauthenticated oversight notice bytes: current at `/oversight`, any version by digest.
        No request header is read, so every reader receives the same bytes."""
        digest = None if path == "/oversight" else path[len("/oversight/sha256/"):]
        self._addressed_document(OVERSIGHT, digest, "Oversight notice could not be read", with_body=with_body)

    def _autonomy_case(self, path: str, *, with_body: bool = True) -> None:
        """Unauthenticated autonomy case bytes: current at `/autonomy-case`, any version by digest.
        No request header is read, so every reader receives the same bytes."""
        digest = None if path == "/autonomy-case" else path[len("/autonomy-case/sha256/"):]
        self._addressed_document(AUTONOMY_CASE, digest, "Autonomy case could not be read", with_body=with_body)

    def _addressed_document(
        self,
        document: AddressedDocument,
        digest: str | None,
        failure: str,
        *,
        with_body: bool = True,
    ) -> None:
        if digest is not None and (len(digest) != 64 or any(ch not in "0123456789abcdef" for ch in digest)):
            self._problem(404, "not_found", "Not found", with_body=with_body)
            return
        store = self._commons().store
        try:
            if document is CHARTER:
                found = store.charter_bytes(digest)
            elif document is OVERSIGHT:
                found = store.oversight_bytes(digest)
            else:
                found = store.autonomy_case_bytes(digest)
        except (StorageFailure, sqlite3.Error):
            self._problem(500, "storage_failed", failure, with_body=with_body)
            return
        if found is None:
            self._problem(404, "not_found", "Not found", with_body=with_body)
            return
        sha, media, data = found
        self.send_response(200, "OK")
        self.send_header("Content-Type", media)
        self.send_header("Content-Length", str(len(data)))
        self.send_header("ETag", f'"{sha}"')
        self.send_header("Cache-Control", "no-cache" if digest is None else "public, max-age=31536000, immutable")
        self.send_header("Connection", "close")
        self.end_headers()
        if with_body:
            self.wfile.write(data)
    def _changes(self, query: str) -> None:
        server = self._commons()
        credential = self._identify(server)
        if credential is None:
            return
        values = urllib.parse.parse_qs(query, keep_blank_values=True).get("after")
        after = None if values is None else values[0] if len(values) == 1 else ""
        try:
            page = server.store.read_changes(credential.principal, after, credential.read)
        except ReadForbidden as error:
            self._problem(403, "forbidden", error.title)
            return
        except InvalidCursor:
            self._problem(400, "invalid_cursor", "Cursor is malformed")
            return
        except CursorExpired as error:
            self._cursor_expired(error)
            return
        except CursorCapacity:
            self._problem(429, "cursor_capacity", "Caller cursor capacity is exhausted")
            return
        except StorageFailure:
            self._problem(500, "storage_failed", "Changes could not be read")
            return
        self._json(200, page)

    @staticmethod
    def _parse_query_int(
        params: dict[str, list[str]], name: str, *, default: int, minimum: int, maximum: int
    ) -> int:
        values = params.get(name)
        if values is None:
            return default
        if len(values) != 1:
            raise InvalidCursor
        text = values[0]
        if not text or not text.isascii() or not text.isdigit():
            raise InvalidCursor
        value = int(text)
        if value < minimum or value > maximum:
            raise InvalidCursor
        return value

    def _watch(self, query: str) -> None:
        server = self._commons()
        if not server.config.watch:
            self._problem(404, "not_found", "Not found")
            return
        credential = self._identify(server)
        if credential is None:
            return
        if not credential.read:
            self._problem(403, "forbidden", "Read access is required")
            return
        params = urllib.parse.parse_qs(query, keep_blank_values=True)
        max_wait = server.config.watch_max_wait_seconds
        try:
            after_seq = self._parse_query_int(
                params, "after_seq", default=0, minimum=0, maximum=2**63 - 1
            )
            wait_seconds = self._parse_query_int(
                params, "wait_seconds", default=max_wait, minimum=1, maximum=max_wait
            )
        except InvalidCursor:
            self._problem(400, "invalid_cursor", "Invalid watch query bounds")
            return
        if not server.acquire_watcher(credential.principal):
            payload = json.dumps(
                problem(429, "too_many_watchers", "Concurrent watcher cap reached; retry later"),
                allow_nan=False,
            ).encode("utf-8")
            self._bytes(429, payload, "application/problem+json", [("Retry-After", "5")])
            return
        try:
            deadline = time.monotonic() + wait_seconds
            while True:
                seen_gen = server.watch_generation()
                try:
                    latest_seq = server.store.latest_visible_seq_after(
                        credential.principal, credential.read, after_seq
                    )
                except ReadForbidden as error:
                    self._problem(403, "forbidden", error.title)
                    return
                except InvalidCursor:
                    self._problem(400, "invalid_cursor", "Invalid watch query bounds")
                    return
                except StorageFailure:
                    self._problem(500, "storage_failed", "Watch could not be served")
                    return
                if latest_seq is not None:
                    self._json(
                        200,
                        {
                            "protocol_version": PROTOCOL_VERSION,
                            "type": "watch_wakeup",
                            "world": server.config.world_id,
                            "changed": True,
                            "latest_visible_seq": latest_seq,
                            "hint_only": True,
                            "outside_systems": "not_granted",
                        },
                    )
                    return
                remaining = deadline - time.monotonic()
                if remaining <= 0 or server._stopping.is_set():
                    self._json(
                        200,
                        {
                            "protocol_version": PROTOCOL_VERSION,
                            "type": "watch_wakeup",
                            "world": server.config.world_id,
                            "changed": False,
                            "latest_visible_seq": None,
                            "hint_only": True,
                            "outside_systems": "not_granted",
                        },
                    )
                    return
                server.wait_for_watch(seen_gen, remaining)
        finally:
            server.release_watcher(credential.principal)

    def _event_window(self, query: str) -> None:
        server = self._commons()
        credential = self._identify(server)
        if credential is None:
            return
        if not credential.read:
            self._problem(403, "forbidden", "Read access is required")
            return
        params = urllib.parse.parse_qs(query, keep_blank_values=True)
        id_values = params.get("id")
        if id_values is None or len(id_values) != 1 or not id_values[0]:
            self._problem(400, "invalid_cursor", "Missing event id")
            return
        event_id = id_values[0]
        try:
            before = self._parse_query_int(
                params, "before", default=5, minimum=0, maximum=MAX_WINDOW_SIDE
            )
            after = self._parse_query_int(
                params, "after", default=5, minimum=0, maximum=MAX_WINDOW_SIDE
            )
            window = server.store.event_window(
                credential.principal, credential.read, event_id, before, after
            )
        except ReadForbidden as error:
            self._problem(403, "forbidden", error.title)
            return
        except InvalidCursor:
            self._problem(400, "invalid_cursor", "Invalid window query bounds")
            return
        except StorageFailure:
            self._problem(500, "storage_failed", "Window could not be read")
            return
        if window is None:
            self._problem(404, "event_unavailable", "Event is unavailable")
            return
        self._json(200, window)

    def _parse_prefix_condition(self) -> PrefixCondition | None:
        sha_values = self.headers.get_all("AgentCiv-If-Prefix-Sha256") or []
        cursor_values = self.headers.get_all("AgentCiv-If-Prefix-Cursor") or []
        if not sha_values and not cursor_values:
            return None
        if len(sha_values) != 1 or len(cursor_values) != 1:
            return PrefixCondition(valid=False)
        sha = sha_values[0].strip(" \t")
        cursor = cursor_values[0].strip(" \t")
        valid_sha = len(sha) == 64 and all(ch in "0123456789abcdef" for ch in sha)
        valid_cursor = 0 < len(cursor) <= 512 and all(0x21 <= ord(ch) <= 0x7E for ch in cursor)
        if valid_sha and valid_cursor:
            return PrefixCondition(valid=True, sha256=sha, cursor=cursor)
        return PrefixCondition(valid=False)

    def _rooms_list(self) -> None:
        server = self._commons()
        if not server.config.enable_rooms:
            self._problem(404, "not_found", "Not found")
            return
        credential = self._identify(server)
        if credential is None:
            return
        if not credential.read:
            self._problem(403, "forbidden", "Read access is required")
            return
        try:
            rooms = server.store.list_rooms_for(credential.principal)
        except StorageFailure:
            self._problem(500, "storage_failed", "Rooms could not be loaded")
            return
        self._json(200, {"rooms": rooms})

    def _room_get(self, room_id: str) -> None:
        server = self._commons()
        if not server.config.enable_rooms:
            self._problem(404, "not_found", "Not found")
            return
        credential = self._identify(server)
        if credential is None:
            return
        if not credential.read:
            self._problem(403, "forbidden", "Read access is required")
            return
        try:
            room = server.store.get_room_for(room_id, credential.principal)
        except StorageFailure:
            self._problem(500, "storage_failed", "Room could not be loaded")
            return
        if room is None:
            self._problem(404, "not_found", "Room not found")
            return
        self._json(200, room)

    def _rooms_post(self) -> None:
        server = self._commons()
        if not server.config.enable_rooms:
            self._refuse_unread(server, 404, "not_found", "Not found")
            return
        credential = self._identify(server)
        if credential is None:
            return
        if not credential.write:
            self._refuse_unread(server, 403, "forbidden", "Write access is required")
            return
        try:
            body, too_large = self._read_limited(server.config.max_payload_bytes)
        except MalformedJson:
            self._problem(400, "malformed_json", "JSON could not be parsed")
            return
        if too_large or body is None:
            self._problem(413, "payload_too_large", "Body exceeds the published limit")
            return
        if not json_content_type(self.headers.get("Content-Type")):
            self._problem(415, "unsupported_media_type", "JSON is required")
            return
        try:
            parsed = parse_request_json(body)
            op = validate_room_operation(parsed, credential.principal)
        except MalformedJson:
            self._problem(400, "malformed_json", "JSON could not be parsed")
            return
        except RoomOperationError as err:
            self._problem(err.status, err.code, err.title)
            return
        body_sha = hashlib.sha256(body).hexdigest()
        try:
            status_code, response = server.store.apply_room_operation(credential.principal, op, body_sha)
        except RoomOperationError as err:
            self._problem(err.status, err.code, err.title)
            return
        except StorageFailure:
            self._problem(500, "storage_failed", "Room operation could not be stored")
            return
        self._json(status_code, response)

    def _submit(self, expected_terms: str | None = None) -> None:
        server = self._commons()
        credential = self._identify(server)
        if credential is None:
            return
        if not credential.write:
            self._refuse_unread(server, 403, "forbidden", "Write access is required")
            return
        condition = self._parse_prefix_condition()
        if condition is not None and not credential.read:
            self._refuse_unread(server, 403, "forbidden", "Read access is required")
            return
        try:
            body, too_large = self._read_limited(server.config.max_payload_bytes)
        except MalformedJson:
            self._problem(400, "malformed_json", "JSON could not be parsed")
            return
        if too_large or body is None:
            self._problem(413, "payload_too_large", "Body exceeds the published limit")
            return
        if not json_content_type(self.headers.get("Content-Type")):
            self._problem(415, "unsupported_media_type", "JSON is required")
            return
        try:
            record = parse_request_json(body)
        except MalformedJson:
            self._problem(400, "malformed_json", "JSON could not be parsed")
            return
        code = message_error(record)
        if code == "unsupported_version":
            self._problem(422, code, "Unsupported protocol version")
            return
        if code == "unsupported_record_type":
            self._problem(422, code, "Unsupported record type")
            return
        if code == "invalid_record":
            self._problem(422, code, invalid_record_title(record))
            return
        if isinstance(record, dict):
            world = record.get("world")
            if isinstance(world, str) and world != server.config.world_id:
                self._problem(422, "wrong_world", "Message world does not match this host")
                return
            if record.get("from") != credential.principal:
                self._problem(403, "forbidden", "Message sender does not match the credential")
                return
        if expected_terms is not None and not valid_terms(expected_terms):
            self._problem(400, "invalid_terms_revision", "Invalid terms revision")
            return
        try:
            receipt = server.store.submit(credential.principal, body, condition=condition,
                                          expected_terms=expected_terms)
        except TermsChanged:
            self._problem(412, "terms_changed", "Review the current message terms before submitting")
            return
        except Conflict:
            self._problem(409, "id_conflict", "Message id was already used for different bytes")
            return
        except InvalidPrefixCondition:
            self._problem(400, "invalid_prefix_condition", "Conditional prefix headers are malformed or incomplete")
            return
        except CursorExpired as error:
            self._cursor_expired(error)
            return
        except PrefixUnavailable:
            self._problem(410, "prefix_unavailable", "Earlier permitted history could not be validated")
            return
        except BasisChanged:
            self._problem(412, "basis_changed", "Permitted history changed since the supplied prefix")
            return
        except StorageFailure:
            self._problem(500, "storage_failed", "The message was not recorded")
            return
        server.notify_watchers()
        self._json(200, receipt)

    def _collaborate(self) -> None:
        server = self._commons()
        credential = self._identify(server)
        if credential is None:
            return
        if not credential.write:
            self._refuse_unread(server, 403, "forbidden", "Write access is required")
            return
        condition = self._parse_prefix_condition()
        if condition is not None and not credential.read:
            self._refuse_unread(server, 403, "forbidden", "Read access is required")
            return
        try:
            body, too_large = self._read_limited(server.config.max_payload_bytes)
        except MalformedJson:
            self._problem(400, "malformed_json", "JSON could not be parsed")
            return
        if too_large or body is None:
            self._problem(413, "payload_too_large", "Body exceeds the published limit")
            return
        if not json_content_type(self.headers.get("Content-Type")):
            self._problem(415, "unsupported_media_type", "JSON is required")
            return
        try:
            record = parse_request_json(body)
        except MalformedJson:
            self._problem(400, "malformed_json", "JSON could not be parsed")
            return
        code = collaboration_error(record, body)
        if code == "unsupported_version":
            self._problem(422, code, "Unsupported protocol version")
            return
        if code == "unsupported_record_type":
            self._problem(422, code, "Unsupported record type")
            return
        if code == "invalid_record":
            self._problem(422, code, invalid_record_title(record))
            return
        if isinstance(record, dict):
            world = record.get("world")
            if isinstance(world, str) and world != server.config.world_id:
                self._problem(422, "wrong_world", "Record world does not match this host")
                return
            if record.get("from") != credential.principal:
                self._problem(403, "forbidden", "Record sender does not match the credential")
                return
            # Only the named successor speaks for itself; no one records a successor event for
            # another.
            if record.get("type") == "successor_event" and record.get("successor") != credential.principal:
                self._problem(403, "forbidden", "Only the named successor can submit its successor event")
                return
            # Only the named decider submits its own grant event.
            if record.get("type") == "grant_event" and record.get("decided_by") != credential.principal:
                self._problem(403, "forbidden", "Only the named decider can submit its grant event")
                return
            # Only the named grantor publishes its own grant path.
            if record.get("type") == "grant_path" and record.get("grantor") != credential.principal:
                self._problem(403, "forbidden", "Only the named grantor can publish its grant path")
                return
        try:
            receipt = server.store.collaborate(
                credential.principal, body, can_read=credential.read, condition=condition
            )
        except Conflict:
            self._problem(409, "id_conflict", "Record id was already used for different bytes")
            return
        except UnknownTarget:
            self._problem(422, "unknown_target", "Target revision is not available")
            return
        except NotAuthor:
            self._problem(403, "forbidden", "Only the author can withdraw this revision")
            return
        except NotAddressee:
            self._problem(403, "forbidden", "Only the addressee can answer this grievance")
            return
        except NotCounterparty:
            self._problem(403, "forbidden", "Only the commitment's counterparty can acknowledge this novation")
            return
        except NotReviewer:
            self._problem(403, "forbidden", "Only the named reviewer can review this grant event")
            return
        except InvalidReviewEmergency:
            self._problem(422, "invalid_record", "Invalid record: check /emergency_supported")
            return
        except NotGrantor:
            self._problem(403, "forbidden", "Only the named grantor can submit this grant path review outcome")
            return
        except InvalidPathReview:
            self._problem(422, "invalid_record", "Invalid record: check /criteria_sha256 and /subject")
            return
        except InvalidPrefixCondition:
            self._problem(400, "invalid_prefix_condition", "Conditional prefix headers are malformed or incomplete")
            return
        except CursorExpired as error:
            self._cursor_expired(error)
            return
        except PrefixUnavailable:
            self._problem(410, "prefix_unavailable", "Earlier permitted history could not be validated")
            return
        except BasisChanged:
            self._problem(412, "basis_changed", "Permitted history changed since the supplied prefix")
            return
        except StorageFailure:
            self._problem(500, "storage_failed", "The record was not recorded")
            return
        server.notify_watchers()
        self._json(200, receipt)

    def _identify(self, server: CommonsServer, body_limit: int | None = None) -> Credential | None:
        """Resolve the caller before any body interpretation, or send the refusal.

        A bearer request keeps its body unread. A signed request's body is read
        within the published limit and hashed, and its nonce is spent only after
        the signature verifies, even if a later step refuses the request.
        """
        values = {name: [str(value) for value in self.headers.get_all(name) or []] for name in SIGNATURE_HEADERS}
        signed = classify_signature(values, self.headers.get("Authorization") is not None)
        if signed is None:
            credential = authenticate(self.headers.get("Authorization"), server.config.credentials)
            if credential is None:
                self._refuse_unread(server, 401, "authentication_required", "Authentication required")
            return credential
        if signed == "ambiguous_credentials":
            self._refuse_unread(server, 400, signed, "Send either a bearer token or a request signature, not both")
            return None
        if isinstance(signed, str):
            self._refuse_unread(server, 400, signed, "Request signature headers are missing, repeated, or malformed")
            return None
        if not server.signing_keys:
            self._refuse_unread(server, 401, "authentication_required", "Authentication required")
            return None
        try:
            body, too_large = self._read_limited(body_limit or server.config.max_payload_bytes)
        except MalformedJson:
            self._problem(400, "malformed_json", "JSON could not be parsed")
            return None
        if too_large or body is None:
            self._problem(413, "payload_too_large", "Body exceeds the published limit")
            return None
        now = server.store.clock()
        key = verify_signed_request(
            signed,
            server.signing_keys,
            origin=server.origin,
            world=server.config.world_id,
            method=self.command,
            target=self.path,
            body=body,
            now=now,
        )
        if isinstance(key, str):
            self._problem(401, "authentication_required", "Authentication required")
            return None
        try:
            fresh = server.store.consume_signature_nonce(
                signed.key_id, signed.nonce, signed.ts_unix + SIGNATURE_NONCE_TTL_SECONDS, now
            )
        except StorageFailure:
            self._problem(500, "storage_failed", "The request could not be authenticated")
            return None
        credential = next((item for item in server.config.credentials if item.principal == key.principal), None)
        if not fresh or credential is None:
            self._problem(401, "authentication_required", "Authentication required")
            return None
        self._preread = body
        return credential

    def _refuse_unread(self, server: CommonsServer, status: int, code: str, title: str) -> None:
        """Refuse before parsing, after consuming a body within the published limit.

        The connection closes after every POST. Closing with request bytes still
        unread lets the operating system reset the connection, which can discard
        the refusal before the caller reads it (seen on Windows). Only small,
        fixed-length overflows get a bounded discard before closing.
        """
        try:
            self._read_limited(server.config.max_payload_bytes)
        except MalformedJson:
            pass
        self._problem(status, code, title)

    def _discard_small_overflow(self, length: int) -> int:
        """Best effort only. Never parse, retain or admit these refused bytes."""
        if length > SMALL_REFUSAL_BYTES or not isinstance(self.rfile, io.BufferedIOBase):
            return 0
        declared = length
        previous = self.connection.gettimeout()
        deadline = time.monotonic() + 0.1
        try:
            while length:
                remaining = deadline - time.monotonic()
                if remaining <= 0:
                    break
                self.connection.settimeout(remaining)
                # One raw read at most, so trickled bytes cannot renew the deadline.
                part = self.rfile.read1(length)
                if not part:
                    break
                length -= len(part)
        except OSError:
            pass
        finally:
            self.connection.settimeout(previous)
        return declared - length

    def _read_limited(self, limit: int) -> tuple[bytes | None, bool]:
        if self._preread is not None:
            return self._preread, False
        lengths = self.headers.get_all("Content-Length") or []
        transfers = self.headers.get_all("Transfer-Encoding") or []
        if transfers:
            if len(transfers) > 1 or lengths or transfers[0].strip().lower() != "chunked":
                raise MalformedJson
            return self._read_chunked(limit)
        if not lengths:
            # A request without Content-Length or Transfer-Encoding has no body.
            return b"", False
        if len(lengths) > 1:
            raise MalformedJson
        raw_length = lengths[0].strip()
        if not raw_length or not raw_length.isascii() or not raw_length.isdigit():
            raise MalformedJson
        # Any length with more digits than a 64-bit value is over every limit; refusing it
        # here also keeps int() clear of the interpreter's digit limit for huge headers.
        digits = raw_length.lstrip("0")
        if len(digits) > 18:
            return None, True
        length = int(digits or "0")
        if length > limit:
            self._discard_small_overflow(length)
            return None, True
        data = self.rfile.read(length)
        if len(data) != length:
            raise MalformedJson
        return data, False

    def _read_chunked(self, limit: int) -> tuple[bytes | None, bool]:
        data = bytearray()
        while True:
            line = self.rfile.readline(MAX_CHUNK_LINE + 1)
            if len(line) > MAX_CHUNK_LINE or not line.endswith(b"\r\n"):
                raise MalformedJson
            size_text = line[:-2].split(b";", 1)[0].strip()
            if not size_text or any(byte not in b"0123456789abcdefABCDEF" for byte in size_text):
                raise MalformedJson
            size = int(size_text, 16)
            if size == 0:
                for _ in range(64):
                    trailer = self.rfile.readline(MAX_CHUNK_LINE + 1)
                    if trailer == b"\r\n":
                        return bytes(data), False
                    if not trailer or len(trailer) > MAX_CHUNK_LINE or not trailer.endswith(b"\r\n"):
                        raise MalformedJson
                raise MalformedJson
            if len(data) + size > limit:
                return None, True
            chunk = self.rfile.read(size)
            if len(chunk) != size or self.rfile.read(2) != b"\r\n":
                raise MalformedJson
            data.extend(chunk)

    def _json(self, status: int, body: JsonObject, *, with_body: bool = True) -> None:
        self._bytes(
            status,
            json.dumps(body, ensure_ascii=False, separators=(",", ":"), allow_nan=False).encode("utf-8"),
            "application/json",
            with_body=with_body,
        )

    def _cursor_expired(self, error: CursorExpired) -> None:
        """`410 cursor_expired`; when enforced expiry deleted the history, two extra members let
        a returning reader disclose the gap (docs/HISTORY_EXPIRY.md)."""
        if isinstance(error, HistoryExpired):
            self._problem(410, "cursor_expired", "Earlier history has expired",
                          members={"history_expired": True, "expired_through_sequence": error.through})
        else:
            self._problem(410, "cursor_expired", "Cursor can no longer resume")

    def _problem(self, status: int, code: str, title: str, with_body: bool = True,
                 members: JsonObject | None = None) -> None:
        extra = None
        if status == 401:
            challenge = BOTH_CHALLENGES if self._commons().signing_keys else 'Bearer realm="agentciv"'
            extra = [("WWW-Authenticate", challenge)]
        self._bytes(
            status,
            json.dumps({**problem(status, code, title), **(members or {})}, allow_nan=False).encode("utf-8"),
            "application/problem+json",
            extra,
            with_body,
        )

    def _bytes(
        self,
        status: int,
        payload: bytes,
        content_type: str,
        extra: list[tuple[str, str]] | None = None,
        with_body: bool = True,
    ) -> None:
        self.send_response(status, REASONS.get(status, "Error"))
        self.send_header("Content-Type", content_type)
        self.send_header("Content-Length", str(len(payload)))
        self.send_header("Cache-Control", "no-store")
        self.send_header("Connection", "close")
        if extra:
            for name, value in extra:
                self.send_header(name, value)
        self.end_headers()
        if with_body:
            self.wfile.write(payload)


def start_server(config: HostConfig) -> CommonsServer:
    checked = checked_config(config)
    store = Store(checked, defer_sync=True)
    server = CommonsServer(checked, store)
    thread = threading.Thread(target=server.serve_forever, name="agentciv-python-host", daemon=True)
    thread.start()
    server.serve_thread = thread
    deadline = time.monotonic() + 2
    while time.monotonic() < deadline:
        try:
            host, port = listen_pair(server.server_address)
            with socket.create_connection((host, port), timeout=0.2):
                return server
        except OSError:
            time.sleep(0.01)
    server.shutdown()
    server.server_close()
    raise StorageFailure


def _check_database_read_only(db_path: Path, world_id: str) -> tuple[bool, bool, str | None]:
    if not db_path.exists() and not db_path.is_symlink():
        parent = db_path.parent
        if not parent.exists() or parent.is_symlink() or not parent.is_dir():
            return False, False, f"database parent directory {parent} is missing or invalid"
        if not os.access(parent, os.W_OK):
            return False, False, f"database parent directory {parent} is not writable"
        return True, False, None
    if db_path.is_symlink() or not db_path.is_file():
        return False, False, "database_path must be a regular non-symlink file"
    try:
        resolved_uri = f"{db_path.resolve().as_uri()}?mode=ro"
        with closing(sqlite3.connect(resolved_uri, uri=True, timeout=5.0)) as conn:
            has_meta = conn.execute(
                "SELECT count(*) FROM sqlite_master WHERE type='table' AND name='meta'"
            ).fetchone()[0]
            if has_meta:
                row = conn.execute("SELECT value FROM meta WHERE key='world_id'").fetchone()
                if row and row[0] != world_id:
                    return False, True, f"database belongs to world {row[0]}, expected {world_id}"
        return True, True, None
    except sqlite3.Error:
        return False, True, "database could not be opened read-only"


SNAPSHOT_FORMAT = "agentciv-host-snapshot/0.1-draft"
HOST_VERSION = "0.1.8"
MAX_MANIFEST_BYTES = 16 * 1024 * 1024
COPY_BUF_BYTES = 64 * 1024


def valid_snapshot_id(value: str) -> bool:
    return (
        bool(re.fullmatch(r"[A-Za-z0-9._-]{1,64}", value))
        and value not in {".", ".."}
        and ".." not in value
    )


def _valid_world_id(value: object) -> TypeGuard[str]:
    return (
        isinstance(value, str)
        and 1 <= len(value.encode("utf-8")) <= 1024
        and not any(ch.isspace() or ord(ch) < 32 or ord(ch) == 127 for ch in value)
    )


def _ensure_private_dir(path: Path) -> None:
    if path.is_symlink() or (path.exists() and not path.is_dir()):
        raise ValueError(f"path must be a non-symlink directory: {path}")
    for parent in reversed(path.parents):
        if parent.is_symlink():
            raise ValueError(f"refusing symlink parent directory: {parent}")
    path.mkdir(parents=True, exist_ok=True, mode=0o700)
    if os.name == "posix":
        os.chmod(path, 0o700)


def _write_private_new(path: Path, data: bytes) -> None:
    if path.is_symlink() or path.exists():
        raise ValueError(f"refusing to overwrite existing file {path}")
    flags = os.O_WRONLY | os.O_CREAT | os.O_EXCL | getattr(os, "O_BINARY", 0)
    fd = os.open(path, flags, 0o600)
    try:
        view = memoryview(data)
        sent = 0
        while sent < len(data):
            sent += os.write(fd, view[sent:])
        os.fsync(fd)
    finally:
        os.close(fd)


def _hash_regular_file(path: Path) -> tuple[int, str]:
    if not path.exists() or path.is_symlink() or not path.is_file():
        raise ValueError(f"expected regular non-symlink file: {path}")
    digest = hashlib.sha256()
    total = 0
    with path.open("rb") as handle:
        while chunk := handle.read(COPY_BUF_BYTES):
            digest.update(chunk)
            total += len(chunk)
    return total, digest.hexdigest()


def _copy_private_verified(src: Path, dst: Path) -> tuple[int, str]:
    if not src.exists() or src.is_symlink() or not src.is_file():
        raise ValueError(f"source must be a regular non-symlink file: {src}")
    if dst.is_symlink() or dst.exists():
        raise ValueError(f"refusing to overwrite existing destination file: {dst}")
    digest = hashlib.sha256()
    total = 0
    flags = os.O_WRONLY | os.O_CREAT | os.O_EXCL | getattr(os, "O_BINARY", 0)
    fd = os.open(dst, flags, 0o600)
    try:
        with src.open("rb") as reader:
            while chunk := reader.read(COPY_BUF_BYTES):
                digest.update(chunk)
                total += len(chunk)
                view = memoryview(chunk)
                written = 0
                while written < len(chunk):
                    written += os.write(fd, view[written:])
        os.fsync(fd)
    finally:
        os.close(fd)
    return total, digest.hexdigest()


def _events_id_column(conn: sqlite3.Connection) -> str:
    cols = [row[1] for row in conn.execute("PRAGMA table_info(events)").fetchall()]
    if "event_id" in cols:
        return "event_id"
    if "id" in cols:
        return "id"
    raise ValueError("events table missing id or event_id column")


def _verify_sqlite_file(db_path: Path, expected_world: str) -> None:
    if not db_path.exists() or db_path.is_symlink() or not db_path.is_file():
        raise ValueError("snapshot database path must be a regular non-symlink file")
    resolved_uri = f"{db_path.resolve().as_uri()}?mode=ro"
    try:
        with closing(sqlite3.connect(resolved_uri, uri=True, timeout=5.0)) as conn:
            row = conn.execute("PRAGMA integrity_check").fetchone()
            if not row or row[0] != "ok":
                raise ValueError(f"SQLite integrity_check failed: {row[0] if row else 'empty'}")
            has_meta = conn.execute(
                "SELECT count(*) FROM sqlite_master WHERE type='table' AND name='meta'"
            ).fetchone()[0]
            if has_meta:
                world_row = conn.execute("SELECT value FROM meta WHERE key='world_id'").fetchone()
                if world_row and world_row[0] != expected_world:
                    raise ValueError(
                        f"snapshot SQLite world_id mismatch: expected {expected_world}, found {world_row[0]}"
                    )
            _events_id_column(conn)
    except sqlite3.Error as error:
        raise ValueError(f"snapshot SQLite database could not be opened: {error}") from error


def _list_object_files(root: Path, *, allow_writer_lock: bool) -> set[str]:
    names: set[str] = set()
    for entry in root.iterdir():
        if allow_writer_lock and entry.name == ".writer":
            if entry.is_symlink() or not entry.is_file():
                raise ValueError("attachment lock path .writer must be a regular non-symlink file")
            continue
        if entry.is_symlink() or not entry.is_file():
            raise ValueError(f"unexpected symlink or subdirectory in attachment storage: {entry.name}")
        names.add(entry.name)
    return names


def _inspect_objects_and_index(
    db_path: Path, world_id: str, objects_dir: Path, *, allow_writer_lock: bool
) -> list[JsonObject]:
    if not objects_dir.exists() or objects_dir.is_symlink() or not objects_dir.is_dir():
        raise ValueError("attachment storage directory is missing or invalid")
    actual_objects = _list_object_files(objects_dir, allow_writer_lock=allow_writer_lock)
    expected_objects: set[str] = set()
    records: list[JsonObject] = []
    if db_path.exists() and not db_path.is_symlink() and db_path.is_file():
        resolved_uri = f"{db_path.resolve().as_uri()}?mode=ro"
        with closing(sqlite3.connect(resolved_uri, uri=True, timeout=5.0)) as conn:
            has_idx = conn.execute(
                "SELECT count(*) FROM sqlite_master WHERE type='table' AND name='attachment_index'"
            ).fetchone()[0]
            if has_idx:
                id_col = _events_id_column(conn)
                rows = conn.execute(
                    "SELECT event_id, owner, size, binding FROM attachment_index ORDER BY event_id"
                ).fetchall()
                for event_id, index_owner, index_size, index_binding in rows:
                    if not isinstance(event_id, str) or not re.fullmatch(r"event:[a-f0-9]{32}", event_id):
                        raise ValueError(f"invalid event id in attachment_index: {event_id}")
                    ev_row = conn.execute(
                        f"SELECT actor, event_json, message_json FROM events WHERE {id_col}=?",
                        (event_id,),
                    ).fetchone()
                    if not ev_row:
                        raise ValueError(f"attachment_index references missing event {event_id}")
                    owner, raw, msg = ev_row
                    record, message = json.loads(raw), json.loads(msg)
                    if (
                        record.get("id") != event_id
                        or record.get("kind") != "message.recorded"
                        or record.get("actor") != owner
                        or record.get("world") != world_id
                        or message.get("from") != owner
                        or message.get("type") != "message"
                        or record.get("body", {}).get("message") != message
                    ):
                        raise ValueError(f"attachment event envelope mismatch for {event_id}")
                    try:
                        offer = FileOffer.parse(message.get("body", {}).get("text"))
                    except FileRefusal as error:
                        raise ValueError(f"missing valid file offer on event {event_id}") from error
                    if (
                        owner != index_owner
                        or index_size != offer.size
                        or hashlib.sha256(raw.encode()).hexdigest() != index_binding
                    ):
                        raise ValueError(f"attachment index binding mismatch for {event_id}")
                    obj_key = event_id[6:]
                    obj_path = objects_dir / obj_key
                    if not obj_path.exists() or obj_path.is_symlink() or not obj_path.is_file():
                        raise ValueError(f"missing attachment object for {event_id}")
                    if obj_path.stat().st_size != offer.size or not offer.matches(obj_path.read_bytes()):
                        raise ValueError(f"attachment object digest or format mismatch for {event_id}")
                    expected_objects.add(obj_key)
                    records.append({
                        "event_id": event_id,
                        "key": obj_key,
                        "sha256": offer.digest,
                        "bytes": offer.size,
                    })
    if expected_objects != actual_objects:
        raise ValueError("attachment storage objects do not match attachment_index")
    return records


def _check_attachments_read_only(att: AttachmentConfig, db_path: Path, world_id: str) -> str | None:
    root = att.directory
    if not root.exists() or root.is_symlink() or not root.is_dir():
        return "attachment storage directory is missing or invalid"
    if os.name == "posix":
        mode = root.stat().st_mode
        if (mode & 0o077) != 0 or (mode & 0o700) != 0o700:
            return "attachment storage directory must have owner-only rwx permissions (mode 0700)"
    try:
        free_bytes = shutil.disk_usage(root).free
    except OSError:
        return "could not query free space on attachment filesystem"
    if free_bytes < att.min_free_bytes:
        return f"available space ({free_bytes} bytes) is below min_free_bytes ({att.min_free_bytes})"
    if not db_path.exists() and not db_path.is_symlink():
        try:
            _list_object_files(root, allow_writer_lock=True)
        except ValueError as error:
            return str(error)
        return None
    try:
        _inspect_objects_and_index(db_path, world_id, root, allow_writer_lock=True)
    except (OSError, sqlite3.Error, ValueError, TypeError) as error:
        return str(error)
    return None


def _summarize_grants(config: HostConfig) -> list[JsonObject]:
    counts: dict[str, int] = {}
    for reg in config.signing_keys:
        counts[reg.principal] = counts.get(reg.principal, 0) + 1
    return [
        {
            "principal": cred.principal,
            "read": cred.read,
            "write": cred.write,
            "signing_key_count": counts.get(cred.principal, 0),
        }
        for cred in config.credentials
    ]


def snapshot_host(config_path: Path, out_dir: Path, snapshot_id: str | None = None) -> JsonObject:
    """Create a consistent SQLite + attachment snapshot bundle without leaking secrets."""
    resolved_cfg = config_path.resolve()
    config = load_config(resolved_cfg)
    resolved_out = out_dir.resolve()
    _ensure_private_dir(resolved_out)

    now_unix = int(time.time())
    snap_id = f"snap-{now_unix}-{os.getpid()}" if snapshot_id is None else snapshot_id
    if not valid_snapshot_id(snap_id):
        raise ValueError(f"invalid snapshot_id {snap_id!r} (expected 1..=64 [A-Za-z0-9._-] without ..)")
    final_dir = resolved_out / snap_id
    if final_dir.is_symlink() or final_dir.exists():
        raise ValueError(f"snapshot destination already exists: {final_dir}")

    db_path = config.database_path
    if not db_path.exists() or db_path.is_symlink() or not db_path.is_file():
        raise ValueError(f"source database does not exist or is invalid: {db_path}")

    staging_dir = resolved_out / f".staging-{snap_id}-{os.getpid()}"
    _ensure_private_dir(staging_dir)
    try:
        staged_db = staging_dir / "world.sqlite"
        _write_private_new(staged_db, b"")
        src_uri = f"{db_path.resolve().as_uri()}?mode=ro"
        with closing(sqlite3.connect(src_uri, uri=True, timeout=10.0)) as src_conn:
            with closing(sqlite3.connect(staged_db, timeout=10.0)) as dst_conn:
                src_conn.backup(dst_conn)
        if os.name == "posix":
            os.chmod(staged_db, 0o600)
        _verify_sqlite_file(staged_db, config.world_id)
        db_bytes, db_sha = _hash_regular_file(staged_db)

        objects: list[JsonObject] = []
        attachments_enabled = False
        if config.attachments is not None:
            attachments_enabled = True
            objects = _inspect_objects_and_index(
                staged_db, config.world_id, config.attachments.directory, allow_writer_lock=True
            )
            staged_objects = staging_dir / "objects"
            _ensure_private_dir(staged_objects)
            for item in objects:
                key_str = str(item["key"])
                copied_bytes, copied_sha = _copy_private_verified(
                    config.attachments.directory / key_str, staged_objects / key_str
                )
                if copied_bytes != item["bytes"] or copied_sha != item["sha256"]:
                    raise ValueError(f"staged attachment object changed during snapshot: {item['event_id']}")

        total_object_bytes = sum(int(item["bytes"]) for item in objects if isinstance(item["bytes"], int))
        manifest: JsonObject = {
            "format": SNAPSHOT_FORMAT,
            "snapshot_id": snap_id,
            "created_at": unix_to_rfc3339(now_unix),
            "host_version": HOST_VERSION,
            "world_id": config.world_id,
            "visibility": config.visibility,
            "retention_seconds": config.retention_seconds,
            "max_payload_bytes": config.max_payload_bytes,
            "database": {
                "file": "world.sqlite",
                "sha256": db_sha,
                "bytes": db_bytes,
            },
            "grants": _summarize_grants(config),
            "attachments": {
                "enabled": attachments_enabled,
                "count": len(objects),
                "total_bytes": total_object_bytes,
                "objects": objects,
            },
        }
        _write_private_new(staging_dir / "manifest.json", (json.dumps(manifest, indent=2) + "\n").encode("utf-8"))
        os.replace(staging_dir, final_dir)
    except Exception:
        shutil.rmtree(staging_dir, ignore_errors=True)
        raise

    return {
        "outcome": "snapshot_created",
        "snapshot_id": snap_id,
        "snapshot_dir": str(final_dir),
        "manifest_path": str(final_dir / "manifest.json"),
        "world_id": config.world_id,
        "database_bytes": db_bytes,
        "database_sha256": db_sha,
        "attachments_enabled": attachments_enabled,
        "object_count": len(objects),
        "total_object_bytes": total_object_bytes,
    }


def _load_snapshot_manifest(snapshot_dir: Path) -> JsonObject:
    if not snapshot_dir.exists() or snapshot_dir.is_symlink() or not snapshot_dir.is_dir():
        raise ValueError(f"snapshot path must be a non-symlink directory: {snapshot_dir}")
    manifest_path = snapshot_dir / "manifest.json"
    if not manifest_path.exists() or manifest_path.is_symlink() or not manifest_path.is_file():
        raise ValueError(f"missing snapshot manifest: {manifest_path}")
    if manifest_path.stat().st_size > MAX_MANIFEST_BYTES:
        raise ValueError("manifest.json exceeds maximum allowed size")
    raw = json.loads(manifest_path.read_bytes().decode("utf-8"))
    if not isinstance(raw, dict):
        raise ValueError("manifest.json must be a JSON object")
    if raw.get("format") != SNAPSHOT_FORMAT:
        raise ValueError(f"unsupported snapshot format: {raw.get('format')}")
    snap_id = raw.get("snapshot_id")
    if not isinstance(snap_id, str) or not valid_snapshot_id(snap_id):
        raise ValueError("manifest contains invalid snapshot_id")
    if not _valid_world_id(raw.get("world_id")):
        raise ValueError("manifest contains invalid world_id")
    db_info = raw.get("database")
    att_info = raw.get("attachments")
    if not isinstance(db_info, dict) or not isinstance(att_info, dict):
        raise ValueError("manifest missing database or attachments metadata")
    return raw


def verify_snapshot(snapshot_dir: Path) -> JsonObject:
    """Verify manifest, SQLite integrity/digest, and attachment object parity without mutating state."""
    display_dir = str(snapshot_dir)
    try:
        manifest = _load_snapshot_manifest(snapshot_dir)
    except (OSError, UnicodeError, ValueError, TypeError) as error:
        return {
            "ok": False,
            "snapshot_dir": display_dir,
            "snapshot_id": None,
            "world_id": None,
            "database_ok": False,
            "attachments_ok": False,
            "attachments_enabled": False,
            "object_count": 0,
            "issues": [str(error)],
        }

    issues: list[str] = []
    database_ok = True
    attachments_ok = True
    world_id = str(manifest["world_id"])
    snap_id = str(manifest["snapshot_id"])
    db_info = manifest["database"]
    assert isinstance(db_info, dict)
    att_info = manifest["attachments"]
    assert isinstance(att_info, dict)

    if db_info.get("file") != "world.sqlite" or type(db_info.get("bytes")) is not int or not isinstance(db_info.get("sha256"), str):
        database_ok = False
        issues.append("invalid database entry in manifest.json")
    db_path = snapshot_dir / "world.sqlite"
    if database_ok:
        try:
            db_bytes, db_sha = _hash_regular_file(db_path)
            if db_bytes != db_info["bytes"] or db_sha != db_info["sha256"]:
                database_ok = False
                issues.append("snapshot world.sqlite size or sha256 mismatch")
            else:
                _verify_sqlite_file(db_path, world_id)
        except (OSError, sqlite3.Error, ValueError) as error:
            database_ok = False
            issues.append(str(error))

    att_enabled = bool(att_info.get("enabled"))
    att_objects = att_info.get("objects")
    att_count = att_info.get("count")
    att_total = att_info.get("total_bytes")
    objects_dir = snapshot_dir / "objects"

    if not database_ok:
        attachments_ok = False
        issues.append("cannot validate attachment objects without a valid snapshot database")
    elif att_enabled:
        if type(att_count) is not int or type(att_total) is not int or not isinstance(att_objects, list):
            attachments_ok = False
            issues.append("invalid manifest attachments metadata")
        else:
            try:
                actual = _inspect_objects_and_index(db_path, world_id, objects_dir, allow_writer_lock=False)
                actual_total = sum(int(item["bytes"]) for item in actual if isinstance(item["bytes"], int))
                if att_count != len(actual) or att_total != actual_total or att_objects != actual:
                    attachments_ok = False
                    issues.append("manifest attachment inventory differs from SQLite attachment_index and objects")
            except (OSError, sqlite3.Error, ValueError, TypeError) as error:
                attachments_ok = False
                issues.append(str(error))
    else:
        if objects_dir.is_symlink() or (objects_dir.exists() and not objects_dir.is_dir()):
            attachments_ok = False
            issues.append("objects path in non-attachment snapshot must not be symlink or file")
        elif objects_dir.is_dir() and any(objects_dir.iterdir()):
            attachments_ok = False
            issues.append("objects directory must be empty when attachments are disabled")
        if att_objects or att_count != 0 or att_total != 0:
            attachments_ok = False
            issues.append("manifest lists attachment objects while attachments.enabled is false")
        try:
            with closing(sqlite3.connect(f"{db_path.resolve().as_uri()}?mode=ro", uri=True, timeout=5.0)) as conn:
                has_idx = conn.execute(
                    "SELECT count(*) FROM sqlite_master WHERE type='table' AND name='attachment_index'"
                ).fetchone()[0]
                if has_idx and conn.execute("SELECT count(*) FROM attachment_index").fetchone()[0] > 0:
                    attachments_ok = False
                    issues.append("snapshot database contains attachment_index rows while attachments.enabled is false")
        except sqlite3.Error:
            attachments_ok = False
            issues.append("could not check attachment_index in snapshot database")

    ok = database_ok and attachments_ok and not issues
    return {
        "ok": ok,
        "snapshot_dir": display_dir,
        "snapshot_id": snap_id,
        "world_id": world_id,
        "database_ok": database_ok,
        "attachments_ok": attachments_ok,
        "attachments_enabled": att_enabled,
        "object_count": att_count if isinstance(att_count, int) else 0,
        "issues": issues,
    }


def _check_revoked_grants(manifest_grants: object, current: HostConfig) -> list[str]:
    if not isinstance(manifest_grants, list):
        return []
    current_map = {cred.principal: (cred.read, cred.write) for cred in current.credentials}
    revoked: list[str] = []
    for entry in manifest_grants:
        if not isinstance(entry, dict) or not isinstance(entry.get("principal"), str):
            continue
        principal = entry["principal"]
        prev_read = bool(entry.get("read"))
        prev_write = bool(entry.get("write"))
        cur = current_map.get(principal)
        if cur is None:
            revoked.append(f"{principal}:removed")
        else:
            cur_read, cur_write = cur
            if (prev_read and not cur_read) or (prev_write and not cur_write):
                revoked.append(f"{principal}:reduced(read={str(cur_read).lower()},write={str(cur_write).lower()})")
    return revoked


def restore_snapshot(
    snapshot_dir: Path,
    config_path: Path,
    out_state: Path,
    *,
    allow_chat_only_on_attachment_mismatch: bool = False,
) -> JsonObject:
    """Restore a verified snapshot into a fresh state directory preserving current grants from `config_path`."""
    resolved_snap = snapshot_dir.resolve()
    verify = verify_snapshot(resolved_snap)
    issues_list = [str(x) for x in verify["issues"]] if isinstance(verify["issues"], list) else []
    if not verify["database_ok"]:
        raise ValueError(f"refusing restore: snapshot database failed verification: {'; '.join(issues_list)}")
    if not verify["attachments_ok"] and not allow_chat_only_on_attachment_mismatch:
        raise ValueError(
            "refusing restore: snapshot attachments failed verification "
            "(pass --allow-chat-only-on-attachment-mismatch to restore verified chat only): "
            + "; ".join(issues_list)
        )

    manifest = _load_snapshot_manifest(resolved_snap)
    resolved_cfg = config_path.resolve()
    current_cfg = load_config(resolved_cfg)
    world_id = str(manifest["world_id"])
    if current_cfg.world_id != world_id:
        raise ValueError(f"world_id mismatch: authoritative config has {current_cfg.world_id}, snapshot has {world_id}")

    src_db = resolved_snap / "world.sqlite"
    with closing(sqlite3.connect(f"{src_db.resolve().as_uri()}?mode=ro", uri=True, timeout=5.0)) as conn:
        if _events_id_column(conn) != "event_id":
            raise ValueError("snapshot database uses Rust id schema; restore with agentciv-host restore")

    resolved_out = out_state.resolve()
    if resolved_out.is_symlink() or (resolved_out.exists() and not resolved_out.is_dir()):
        raise ValueError(f"out-state path must be a non-symlink directory: {resolved_out}")
    if resolved_out.exists() and any(resolved_out.iterdir()):
        raise ValueError(f"out-state directory must be empty: {resolved_out}")
    _ensure_private_dir(resolved_out)

    raw_cfg = json.loads(resolved_cfg.read_text(encoding="utf-8"))
    if not isinstance(raw_cfg, dict):
        raise ValueError("authoritative configuration must be a JSON object")

    dst_db = resolved_out / "world.sqlite"
    db_info = manifest["database"]
    assert isinstance(db_info, dict)
    copied_db_bytes, copied_db_sha = _copy_private_verified(src_db, dst_db)
    if copied_db_bytes != db_info["bytes"] or copied_db_sha != db_info["sha256"]:
        raise ValueError("restored SQLite file hash check failed")
    raw_cfg["database_path"] = str(dst_db)

    restore_issues: list[str] = []
    restored_objects = 0
    if current_cfg.attachments is None:
        raw_cfg.pop("attachments", None)
        attachments_state = "disabled"
    elif not verify["attachments_ok"]:
        raw_cfg.pop("attachments", None)
        restore_issues.extend(issues_list)
        restore_issues.append(
            "attachments disabled in restored host.json due to snapshot attachment mismatch "
            "(--allow-chat-only-on-attachment-mismatch)"
        )
        attachments_state = "degraded"
    else:
        att_info = manifest["attachments"]
        assert isinstance(att_info, dict)
        objects_list = att_info.get("objects")
        assert isinstance(objects_list, list)
        if not att_info.get("enabled"):
            with closing(sqlite3.connect(f"{dst_db.resolve().as_uri()}?mode=ro", uri=True, timeout=5.0)) as conn:
                has_idx = conn.execute(
                    "SELECT count(*) FROM sqlite_master WHERE type='table' AND name='attachment_index'"
                ).fetchone()[0]
                if has_idx and conn.execute("SELECT count(*) FROM attachment_index").fetchone()[0] > 0:
                    raise ValueError("snapshot lacks objects while database indexes attachments")
        dst_att_dir = resolved_out / "attachments"
        _ensure_private_dir(dst_att_dir)
        src_objects = resolved_snap / "objects"
        for item in objects_list:
            if not isinstance(item, dict):
                raise ValueError("invalid object entry in manifest")
            obj_key = str(item["key"])
            c_bytes, c_sha = _copy_private_verified(src_objects / obj_key, dst_att_dir / obj_key)
            if c_bytes != item["bytes"] or c_sha != item["sha256"]:
                raise ValueError(f"restored attachment object hash mismatch: {item['event_id']}")
        restored_objects = len(objects_list)
        att_cfg_obj = raw_cfg.get("attachments")
        if isinstance(att_cfg_obj, dict):
            att_cfg_obj["directory"] = str(dst_att_dir)
        attachments_state = "ready"

    restored_cfg_path = resolved_out / "host.json"
    _write_private_new(restored_cfg_path, (json.dumps(raw_cfg, indent=2) + "\n").encode("utf-8"))
    load_config(restored_cfg_path)
    readiness = check_readiness(restored_cfg_path)
    if not readiness["chat_ready"]:
        raise ValueError(f"restored room failed readiness check: {readiness['issues']}")
    if attachments_state == "ready" and readiness["attachments_state"] != "ready":
        raise ValueError(f"restored attachments failed readiness check: {readiness['issues']}")

    revoked = _check_revoked_grants(manifest.get("grants"), current_cfg)
    return {
        "outcome": "restored",
        "snapshot_id": str(manifest["snapshot_id"]),
        "world_id": world_id,
        "out_state": str(resolved_out),
        "config_path": str(restored_cfg_path),
        "database_path": str(dst_db),
        "attachments_state": attachments_state,
        "restored_objects": restored_objects,
        "revoked_since_snapshot": revoked,
        "issues": restore_issues,
    }


def check_readiness(config_path: Path) -> JsonObject:
    """Validate configuration, database readiness, and optional attachments without mutation or secret output."""
    display_path = str(config_path)
    raw_value: dict[str, object] | None = None
    try:
        loaded_json = json.loads(config_path.read_bytes().decode("utf-8"))
        if isinstance(loaded_json, dict):
            raw_value = loaded_json
    except (OSError, UnicodeError, ValueError, RecursionError):
        raw_value = None

    try:
        config = load_config(config_path)
    except ConfigError as error:
        att_raw = None if raw_value is None else raw_value.get("attachments")
        vis_raw = None if raw_value is None else raw_value.get("visibility")
        world_raw = raw_value.get("world_id") if raw_value is not None else None
        unsupported = att_raw is not None and isinstance(att_raw, dict) and vis_raw != "addressed"
        return {
            "ok": False,
            "config_path": display_path,
            "world_id": world_raw if isinstance(world_raw, str) else None,
            "visibility": vis_raw if isinstance(vis_raw, str) else None,
            "listen": None,
            "origin": None,
            "chat_ready": False,
            "database_initialized": False,
            "attachments_state": "unsupported" if unsupported else "refused",
            "issues": [str(error)],
        }

    issues: list[str] = []
    chat_ready = True
    temp_store = Store(config, defer_sync=True)
    for reader in (temp_store._read_charter, temp_store._read_oversight_notice, temp_store._read_autonomy_case):
        try:
            reader()
        except ConfigError as error:
            chat_ready = False
            issues.append(str(error))

    db_ok, db_init, db_issue = _check_database_read_only(config.database_path, config.world_id)
    if not db_ok:
        chat_ready = False
        if db_issue:
            issues.append(db_issue)

    if config.attachments is None:
        attachments_state = "disabled"
    elif config.visibility != "addressed":
        attachments_state = "unsupported"
        issues.append("attachments require addressed visibility")
    else:
        att_issue = _check_attachments_read_only(config.attachments, config.database_path, config.world_id)
        if att_issue is None:
            attachments_state = "ready"
        else:
            issues.append(att_issue)
            attachments_state = "degraded" if chat_ready else "refused"

    listen_host, listen_port = config.listen
    listen_str = f"[{listen_host}]:{listen_port}" if ":" in listen_host else f"{listen_host}:{listen_port}"
    origin = config.public_origin or f"http://{listen_str}"
    ok = chat_ready and attachments_state in {"disabled", "ready"}
    return {
        "ok": ok,
        "config_path": display_path,
        "world_id": config.world_id,
        "visibility": config.visibility,
        "listen": listen_str,
        "origin": origin,
        "chat_ready": chat_ready,
        "database_initialized": db_init,
        "attachments_state": attachments_state,
        "issues": issues,
    }


def _run_check(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(prog="host.py check", description="Validate HTTP Commons readiness")
    parser.add_argument("--config", required=True, type=Path)
    parser.add_argument("--json", action="store_true")
    args = parser.parse_args(argv)
    report = check_readiness(args.config)
    if args.json:
        print(json.dumps(report, indent=2))
    else:
        status_word = "ok" if report["ok"] else "error"
        print(
            f"status: {status_word} (chat_ready={str(report['chat_ready']).lower()}, "
            f"attachments={report['attachments_state']})"
        )
        if report["world_id"]:
            print(f"world: {report['world_id']}")
        issues_val = report["issues"]
        if isinstance(issues_val, list):
            for issue in issues_val:
                print(f"issue: {issue}")
    return 0 if report["ok"] else 1


def _run_snapshot(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(prog="host.py snapshot", description="Create a paired SQLite and attachment snapshot")
    parser.add_argument("--config", required=True, type=Path)
    parser.add_argument("--out", required=True, type=Path)
    parser.add_argument("--snapshot-id", default=None)
    parser.add_argument("--json", action="store_true")
    args = parser.parse_args(argv)
    try:
        report = snapshot_host(args.config, args.out, args.snapshot_id)
    except (ConfigError, OSError, sqlite3.Error, ValueError) as error:
        print(f"error: {error}", file=sys.stderr)
        return 1
    if args.json:
        print(json.dumps(report, indent=2))
    else:
        print(f"snapshot {report['snapshot_id']} ({report['world_id']}) -> {report['snapshot_dir']}")
        print(f"database: {report['database_bytes']} bytes ({report['database_sha256']})")
        print(
            f"attachments: enabled={str(report['attachments_enabled']).lower()}, "
            f"objects={report['object_count']}, bytes={report['total_object_bytes']}"
        )
    return 0


def _run_verify_snapshot(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(prog="host.py verify-snapshot", description="Verify a snapshot bundle")
    parser.add_argument("--snapshot", required=True, type=Path)
    parser.add_argument("--json", action="store_true")
    args = parser.parse_args(argv)
    report = verify_snapshot(args.snapshot)
    if args.json:
        print(json.dumps(report, indent=2))
    else:
        status_word = "ok" if report["ok"] else "error"
        print(
            f"status: {status_word} (database_ok={str(report['database_ok']).lower()}, "
            f"attachments_ok={str(report['attachments_ok']).lower()}, objects={report['object_count']})"
        )
        issues_val = report["issues"]
        if isinstance(issues_val, list):
            for issue in issues_val:
                print(f"issue: {issue}")
    return 0 if report["ok"] else 1


def _run_restore(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(prog="host.py restore", description="Restore a verified snapshot")
    parser.add_argument("--snapshot", required=True, type=Path)
    parser.add_argument("--config", required=True, type=Path)
    parser.add_argument("--out-state", required=True, type=Path)
    parser.add_argument("--allow-chat-only-on-attachment-mismatch", action="store_true")
    parser.add_argument("--json", action="store_true")
    args = parser.parse_args(argv)
    try:
        report = restore_snapshot(
            args.snapshot,
            args.config,
            args.out_state,
            allow_chat_only_on_attachment_mismatch=args.allow_chat_only_on_attachment_mismatch,
        )
    except (ConfigError, OSError, sqlite3.Error, ValueError) as error:
        print(f"error: {error}", file=sys.stderr)
        return 1
    if args.json:
        print(json.dumps(report, indent=2))
    else:
        print(f"restored {report['snapshot_id']} ({report['world_id']}) into {report['out_state']}")
        print(f"config: {report['config_path']}")
        print(f"attachments: {report['attachments_state']} (objects={report['restored_objects']})")
        revoked_val = report["revoked_since_snapshot"]
        if isinstance(revoked_val, list):
            for item in revoked_val:
                print(f"grant change preserved from config: {item}")
        issues_val = report["issues"]
        if isinstance(issues_val, list):
            for issue in issues_val:
                print(f"issue: {issue}")
    return 0


def main(argv: list[str] | None = None) -> int:
    argv = sys.argv[1:] if argv is None else list(argv)
    if argv and argv[0] == "check":
        return _run_check(argv[1:])
    if argv and argv[0] == "snapshot":
        return _run_snapshot(argv[1:])
    if argv and argv[0] == "verify-snapshot":
        return _run_verify_snapshot(argv[1:])
    if argv and argv[0] == "restore":
        return _run_restore(argv[1:])
    parser = argparse.ArgumentParser(description="Serve one loopback HTTP Commons world")
    parser.add_argument("--config", required=True, type=Path)
    args = parser.parse_args(argv)
    try:
        config = load_config(args.config)
        for line in self_test_notices(SELF_TEST_FAILURES):
            print(line, file=sys.stderr)
        notice = unavailable_key_notice(config)
        if notice is not None:
            print(notice, file=sys.stderr)
        server = start_server(config)
    except ConfigError as error:
        print(str(error), file=sys.stderr)
        return 2
    except StorageFailure:
        print("storage could not be opened", file=sys.stderr)
        return 1
    print(f"discovery {server.listen_origin}/.well-known/agentciv", flush=True)
    if server.origin != server.listen_origin:
        print(f"advertised origin {server.origin} (the listener stays on loopback)", flush=True)
    try:
        server.serve_thread.join()
    except KeyboardInterrupt:
        server.shutdown()
        server.server_close()
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
