"""Generate and check the signed-request test vectors for HTTP Commons rooms.

This is a development tool, not part of any host. It needs the `cryptography`
package pinned in requirements-dev.txt. The contract it exercises is described
in docs/SIGNED_REQUESTS.md.

Usage:
    python conformance/vectors/signed_request_vectors.py --check
    python conformance/vectors/signed_request_vectors.py --write

`--write` regenerates conformance/vectors/signed-request-vectors.json. Ed25519
signatures are deterministic and are always recomputed. ML-DSA-65 signing in
`cryptography` is hedged (randomized), so `--write` keeps a stored ML-DSA-65 or
`ed25519+ml-dsa-65` signature when it still verifies over the same preimage
and signs afresh only when the preimage changed. `--check` regenerates the file
in memory, requires byte equality with the committed file, verifies every
stored signature, and runs the reference verifier over every case.

`ed25519+ml-dsa-65` is the RFC 10073 composite `id-MLDSA65-Ed25519-SHA512` with
an empty application context: both components sign the message representative
`M' = Prefix || Label || 0x00 || SHA-512(preimage)`, and the ML-DSA-65
component is called with `context = Label`. The composite public key is the
ML-DSA-65 public key followed by the Ed25519 public key, and the composite
signature is the ML-DSA-65 signature followed by the Ed25519 signature.
"""

from __future__ import annotations

import argparse
import base64
import binascii
import hashlib
import json
import re
import sys
from dataclasses import dataclass
from pathlib import Path
from typing import Any, Callable, Mapping, Sequence

from cryptography.exceptions import InvalidSignature
from cryptography.hazmat.primitives.asymmetric import ed25519, mldsa

VECTORS_PATH = Path(__file__).resolve().parent / "signed-request-vectors.json"
FORMAT = "agentciv-signed-request-vectors/0.1"
PREIMAGE_DOMAIN = "agentciv-commons-req-v1"
EMPTY_BODY_SHA256 = hashlib.sha256(b"").hexdigest()

SIGNATURE_HEADERS = (
    "X-AgentCiv-Key-Id",
    "X-AgentCiv-Alg",
    "X-AgentCiv-Ts",
    "X-AgentCiv-Nonce",
    "X-AgentCiv-Sig",
)
HYBRID = "ed25519+ml-dsa-65"
SIGNATURE_LENGTHS = {"ed25519": 64, "ml-dsa-65": 3309, HYBRID: 3373}
PUBLIC_KEY_LENGTHS = {"ed25519": 32, "ml-dsa-65": 1952, HYBRID: 1984}
MLDSA65_PUBLIC_KEY_BYTES = 1952
MLDSA65_SIGNATURE_BYTES = 3309
# RFC 10073 Section 2.2 prefix and the Section 6 label for id-MLDSA65-Ed25519-SHA512.
COMPOSITE_PREFIX = b"CompositeAlgorithmSignatures2025"
COMPOSITE_LABEL = b"COMPSIG-MLDSA65-Ed25519-SHA512"
# Signed requests use an empty RFC 10073 application context; the preimage carries its own domain line.
REQUEST_CONTEXT = b""
KEY_ID_PATTERN = re.compile(r"[0-9a-f]{64}")
NONCE_PATTERN = re.compile(r"[0-9a-f]{32}")
TS_PATTERN = re.compile(r"0|[1-9][0-9]{0,11}")

WORLD_ID = "civ:signed-request-vectors"
CANONICAL_ORIGIN = "https://commons.example.org"
NOW_UNIX = 1795910400
CLOCK_SKEW_SECONDS = 300
NONCE_TTL_SECONDS = 600

# RFC 8032 section 7.1, TEST 1 secret key (a published test key, never a real credential).
ED25519_SEED_HEX = "9d61b19deffd5a60ba844af492ec2cc44449c5697b326919703bac031cae7f60"
# FIPS 204 ML-DSA.KeyGen seed xi: the 32 bytes 0x00..0x1f (a published test seed).
MLDSA65_SEED_HEX = bytes(range(32)).hex()
# RFC 10073 composite private key: ML-DSA-65 seed 0x20..0x3f, then the RFC 8032 section 7.1
# TEST 2 Ed25519 secret key (published test values, never a real credential).
HYBRID_SEED_HEX = bytes(range(32, 64)).hex() + "4ccd089b28ff96da9db6c346ec114e0f5b8a319f35aba624da8cf6ed4fb8a6fb"

SUBMIT_BODY = (
    '{"protocol_version":"0.1-draft","type":"message","id":"msg:signed-1",'
    '"world":"civ:signed-request-vectors","from":"agent:abc123",'
    '"to":["agent:def456"],"body":{"text":"Signed hello."}}'
)
MLDSA_SUBMIT_BODY = (
    '{"protocol_version":"0.1-draft","type":"message","id":"msg:signed-2",'
    '"world":"civ:signed-request-vectors","from":"agent:def456",'
    '"to":["agent:abc123"],"body":{"text":"Post-quantum signed hello."}}'
)
TAMPERED_SUBMIT_BODY = SUBMIT_BODY.replace("Signed hello.", "Signed goodbye.")
HYBRID_SUBMIT_BODY = (
    '{"protocol_version":"0.1-draft","type":"message","id":"msg:signed-3",'
    '"world":"civ:signed-request-vectors","from":"agent:ghi789",'
    '"to":["agent:abc123"],"body":{"text":"Hybrid signed hello."}}'
)

Headers = list[list[str]]


def key_id_for(alg: str, public_key: bytes) -> str:
    """Return the shipped key identifier: lowercase hex SHA-256(alg ":" public key)."""
    return hashlib.sha256(alg.encode("ascii") + b":" + public_key).hexdigest()


def body_sha256(body: bytes) -> str:
    return hashlib.sha256(body).hexdigest()


def build_preimage(
    *,
    method: str,
    origin: str,
    world: str,
    target: str,
    key_id: str,
    alg: str,
    ts: str,
    nonce: str,
    raw_body_sha256: str,
) -> bytes:
    """Join the ten preimage lines with LF and no trailing newline."""
    fields = [PREIMAGE_DOMAIN, method, origin, world, target, key_id, alg, ts, nonce, raw_body_sha256]
    for field in fields:
        if "\n" in field or "\r" in field:
            raise ValueError("a preimage field contains a line break")
    return "\n".join(fields).encode("utf-8")


def canonical_b64decode(value: str) -> bytes | None:
    """Decode standard padded base64 only when re-encoding gives the same text."""
    try:
        decoded = base64.b64decode(value.encode("ascii"), validate=True)
    except (binascii.Error, UnicodeEncodeError):
        return None
    if base64.b64encode(decoded).decode("ascii") != value:
        return None
    return decoded


@dataclass(frozen=True)
class Key:
    name: str
    alg: str
    seed_hex: str
    principal: str

    def public_key(self) -> bytes:
        seed = bytes.fromhex(self.seed_hex)
        if self.alg == "ed25519":
            return ed25519.Ed25519PrivateKey.from_private_bytes(seed).public_key().public_bytes_raw()
        if self.alg == HYBRID:
            return (
                mldsa.MLDSA65PrivateKey.from_seed_bytes(seed[:32]).public_key().public_bytes_raw()
                + ed25519.Ed25519PrivateKey.from_private_bytes(seed[32:]).public_key().public_bytes_raw()
            )
        return mldsa.MLDSA65PrivateKey.from_seed_bytes(seed).public_key().public_bytes_raw()

    def sign(self, message: bytes, construction: Construction | None = None) -> bytes:
        seed = bytes.fromhex(self.seed_hex)
        if self.alg == "ed25519":
            return ed25519.Ed25519PrivateKey.from_private_bytes(seed).sign(message)
        if self.alg == HYBRID:
            used = STANDARD_CONSTRUCTION if construction is None else construction
            representative = used.representative(message)
            return mldsa.MLDSA65PrivateKey.from_seed_bytes(seed[:32]).sign(
                representative, used.ml_dsa_context
            ) + ed25519.Ed25519PrivateKey.from_private_bytes(seed[32:]).sign(representative)
        return mldsa.MLDSA65PrivateKey.from_seed_bytes(seed).sign(message)

    @property
    def key_id(self) -> str:
        return key_id_for(self.alg, self.public_key())


@dataclass(frozen=True)
class Construction:
    """How an RFC 10073 composite signer built its message representative.

    `label` goes into `M'`; `ml_dsa_context` is the FIPS 204 context passed to
    the ML-DSA-65 component; `application_context` is the RFC 10073 `ctx`.
    Requests use the standard construction. The others exist only to make
    negative vectors whose only difference is the stated one.
    """

    label: bytes = COMPOSITE_LABEL
    ml_dsa_context: bytes = COMPOSITE_LABEL
    application_context: bytes = REQUEST_CONTEXT

    def representative(self, message: bytes) -> bytes:
        if len(self.application_context) > 255:
            raise ValueError("an RFC 10073 application context is at most 255 bytes")
        return (
            COMPOSITE_PREFIX
            + self.label
            + bytes([len(self.application_context)])
            + self.application_context
            + hashlib.sha512(message).digest()
        )

    def describe(self) -> dict[str, str]:
        return {
            "label_utf8": self.label.decode("ascii"),
            "ml_dsa_context_hex": self.ml_dsa_context.hex(),
            "application_context_hex": self.application_context.hex(),
        }


STANDARD_CONSTRUCTION = Construction()


def composite_message_representative(message: bytes, context: bytes = REQUEST_CONTEXT) -> bytes:
    """RFC 10073 `M' = Prefix || Label || len(ctx) || ctx || SHA-512(M)` for id-MLDSA65-Ed25519-SHA512."""
    return Construction(application_context=context).representative(message)


def verify_composite(
    public_key: bytes, signature: bytes, message: bytes, construction: Construction = STANDARD_CONSTRUCTION
) -> bool:
    """Verify an RFC 10073 id-MLDSA65-Ed25519-SHA512 signature: both components must verify."""
    if len(public_key) != PUBLIC_KEY_LENGTHS[HYBRID] or len(signature) != SIGNATURE_LENGTHS[HYBRID]:
        return False
    representative = construction.representative(message)
    try:
        mldsa.MLDSA65PublicKey.from_public_bytes(public_key[:MLDSA65_PUBLIC_KEY_BYTES]).verify(
            signature[:MLDSA65_SIGNATURE_BYTES], representative, construction.ml_dsa_context
        )
        ed25519.Ed25519PublicKey.from_public_bytes(public_key[MLDSA65_PUBLIC_KEY_BYTES:]).verify(
            signature[MLDSA65_SIGNATURE_BYTES:], representative
        )
    except (InvalidSignature, ValueError):
        return False
    return True


def verify_signature(alg: str, public_key: bytes, signature: bytes, message: bytes) -> bool:
    """Verify pure Ed25519, pure ML-DSA-65 with an empty context, or the RFC 10073 composite."""
    try:
        if alg == "ed25519":
            ed25519.Ed25519PublicKey.from_public_bytes(public_key).verify(signature, message)
        elif alg == "ml-dsa-65":
            mldsa.MLDSA65PublicKey.from_public_bytes(public_key).verify(signature, message)
        elif alg == HYBRID:
            return verify_composite(public_key, signature, message)
        else:
            return False
    except (InvalidSignature, ValueError):
        return False
    return True


KEYS = (
    Key("ed25519-rfc8032-test1", "ed25519", ED25519_SEED_HEX, "agent:abc123"),
    Key("ml-dsa-65-seed-00-1f", "ml-dsa-65", MLDSA65_SEED_HEX, "agent:def456"),
    Key("ed25519+ml-dsa-65-seed-20-3f-rfc8032-test2", HYBRID, HYBRID_SEED_HEX, "agent:ghi789"),
    # The hybrid key's two components, each also registered on its own to the same
    # principal, so the vectors show that a stripped component cannot verify alone.
    Key("hybrid-ml-dsa-65-component", "ml-dsa-65", HYBRID_SEED_HEX[:64], "agent:ghi789"),
    Key("hybrid-ed25519-component", "ed25519", HYBRID_SEED_HEX[64:], "agent:ghi789"),
)


@dataclass(frozen=True)
class Registered:
    alg: str
    public_key: bytes
    principal: str


@dataclass(frozen=True)
class HostState:
    world: str
    origin: str
    algorithms: tuple[str, ...]
    now_unix: int
    clock_skew_seconds: int
    nonce_ttl_seconds: int
    keys: Mapping[str, Registered]
    seen_nonces: frozenset[tuple[str, str]]


@dataclass(frozen=True)
class Outcome:
    valid: bool
    status: int | None = None
    code: str | None = None
    reason: str | None = None
    principal: str | None = None


def header_values(headers: Sequence[Sequence[str]], name: str) -> list[str]:
    lowered = name.lower()
    return [value.strip(" \t") for header, value in headers if header.lower() == lowered]


def reference_verify(
    state: HostState, method: str, target: str, headers: Sequence[Sequence[str]], body: bytes
) -> Outcome:
    """Reference host-side check for one request. It does not record the nonce."""
    present = {name: header_values(headers, name) for name in SIGNATURE_HEADERS}
    signed = any(present.values())
    if not signed:
        return Outcome(False, 401, "authentication_required", "unsigned")
    if header_values(headers, "Authorization"):
        return Outcome(False, 400, "ambiguous_credentials", "both_schemes")
    if any(len(values) != 1 for values in present.values()):
        return Outcome(False, 400, "invalid_signature_headers", "missing_or_repeated")
    key_id = present["X-AgentCiv-Key-Id"][0]
    alg = present["X-AgentCiv-Alg"][0]
    ts = present["X-AgentCiv-Ts"][0]
    nonce = present["X-AgentCiv-Nonce"][0]
    sig_b64 = present["X-AgentCiv-Sig"][0]
    if (
        KEY_ID_PATTERN.fullmatch(key_id) is None
        or alg not in SIGNATURE_LENGTHS
        or TS_PATTERN.fullmatch(ts) is None
        or NONCE_PATTERN.fullmatch(nonce) is None
    ):
        return Outcome(False, 400, "invalid_signature_headers", "malformed_value")
    signature = canonical_b64decode(sig_b64)
    if signature is None or len(signature) != SIGNATURE_LENGTHS[alg]:
        return Outcome(False, 400, "invalid_signature_headers", "malformed_signature")
    registered = state.keys.get(key_id)
    if registered is None:
        return Outcome(False, 401, "authentication_required", "unknown_key")
    if alg not in state.algorithms or registered.alg != alg:
        return Outcome(False, 401, "authentication_required", "alg_mismatch")
    if abs(state.now_unix - int(ts)) > state.clock_skew_seconds:
        return Outcome(False, 401, "authentication_required", "timestamp_skew")
    preimage = build_preimage(
        method=method,
        origin=state.origin,
        world=state.world,
        target=target,
        key_id=key_id,
        alg=alg,
        ts=ts,
        nonce=nonce,
        raw_body_sha256=body_sha256(body),
    )
    if not verify_signature(alg, registered.public_key, signature, preimage):
        return Outcome(False, 401, "authentication_required", "signature_invalid")
    if (key_id, nonce) in state.seen_nonces:
        return Outcome(False, 401, "authentication_required", "nonce_replayed")
    return Outcome(True, principal=registered.principal)


@dataclass(frozen=True)
class CaseSpec:
    """One signer action plus what the host actually receives."""

    case_id: str
    description: str
    key: Key
    method: str
    target: str
    body: str
    ts: int
    nonce: str
    signed_world: str = WORLD_ID
    signed_target: str | None = None
    signed_body: str | None = None
    signed_alg: str | None = None
    signed_key_id: str | None = None
    sent_alg: str | None = None
    sent_key_id: str | None = None
    sent_construction: Construction | None = None
    extra_headers: tuple[tuple[str, str], ...] = ()
    drop_header: str | None = None
    duplicate_header: str | None = None
    replace_sig: Callable[[str], str] | None = None


def nonce_hex(index: int) -> str:
    return f"{index:032x}"


def case_specs() -> list[CaseSpec]:
    ed, pq, hybrid, hybrid_ml_dsa, hybrid_ed = KEYS
    return [
        CaseSpec(
            "ed25519.submit.valid",
            "Ed25519 signed POST /submit; the host binds the request to agent:abc123.",
            ed, "POST", "/submit", SUBMIT_BODY, NOW_UNIX, nonce_hex(1),
        ),
        CaseSpec(
            "ed25519.events.query.valid",
            "Ed25519 signed GET /events with a query; the empty body hashes to the SHA-256 of zero bytes.",
            ed, "GET", "/events?after=cursor-a&limit=10", "", NOW_UNIX - 120, nonce_hex(2),
        ),
        CaseSpec(
            "ml-dsa-65.submit.valid",
            "ML-DSA-65 signed POST /submit; the host binds the request to agent:def456.",
            pq, "POST", "/submit", MLDSA_SUBMIT_BODY, NOW_UNIX + 60, nonce_hex(3),
        ),
        CaseSpec(
            "ml-dsa-65.events.valid",
            "ML-DSA-65 signed GET /events without a query.",
            pq, "GET", "/events", "", NOW_UNIX, nonce_hex(4),
        ),
        CaseSpec(
            "ed25519.submit.wrong_world",
            "Signed for another world id at the same origin and path; the host rebuilds the preimage with its own world id.",
            ed, "POST", "/submit", SUBMIT_BODY, NOW_UNIX, nonce_hex(5), signed_world="civ:another-world",
        ),
        CaseSpec(
            "ed25519.submit.stale_timestamp",
            "Correct signature, but the timestamp is 900 seconds before the host clock, outside the 300 second window.",
            ed, "POST", "/submit", SUBMIT_BODY, NOW_UNIX - 900, nonce_hex(6),
        ),
        CaseSpec(
            "ed25519.submit.future_timestamp",
            "Correct signature, but the timestamp is 301 seconds after the host clock.",
            ed, "POST", "/submit", SUBMIT_BODY, NOW_UNIX + 301, nonce_hex(7),
        ),
        CaseSpec(
            "ed25519.submit.replayed_nonce",
            "Correct signature over a nonce this key already used inside the nonce retention window.",
            ed, "POST", "/submit", SUBMIT_BODY, NOW_UNIX, nonce_hex(8),
        ),
        CaseSpec(
            "ed25519.events.query_tampered",
            "Signed GET /events?after=cursor-a; an intermediary sent GET /events?after=cursor-b.",
            ed, "GET", "/events?after=cursor-b", "", NOW_UNIX, nonce_hex(9), signed_target="/events?after=cursor-a",
        ),
        CaseSpec(
            "ed25519.submit.path_tampered",
            "Signed POST /submit; the same headers and body were sent to POST /collaborate.",
            ed, "POST", "/collaborate", SUBMIT_BODY, NOW_UNIX, nonce_hex(10), signed_target="/submit",
        ),
        CaseSpec(
            "ed25519.submit.body_tampered",
            "Signed one body; a different body was sent with the same headers.",
            ed, "POST", "/submit", TAMPERED_SUBMIT_BODY, NOW_UNIX, nonce_hex(11), signed_body=SUBMIT_BODY,
        ),
        CaseSpec(
            "ml-dsa-65.submit.body_tampered",
            "ML-DSA-65 signature over one body; a different body was sent.",
            pq, "POST", "/submit", MLDSA_SUBMIT_BODY.replace("Post-quantum", "Classical"),
            NOW_UNIX, nonce_hex(12), signed_body=MLDSA_SUBMIT_BODY,
        ),
        CaseSpec(
            "ed25519.submit.signature_bit_flipped",
            "Valid Ed25519 request with the lowest bit of the first signature byte flipped.",
            ed, "POST", "/submit", SUBMIT_BODY, NOW_UNIX, nonce_hex(13), replace_sig=flip_first_bit,
        ),
        CaseSpec(
            "ml-dsa-65.submit.signature_bit_flipped",
            "Valid ML-DSA-65 request with the lowest bit of the first signature byte flipped.",
            pq, "POST", "/submit", MLDSA_SUBMIT_BODY, NOW_UNIX, nonce_hex(14), replace_sig=flip_first_bit,
        ),
        CaseSpec(
            "alg_confusion.ed25519_key_id_with_ml_dsa_65",
            "Names the registered Ed25519 key id with alg ml-dsa-65 and an ML-DSA-65 signature made by another key; "
            "the registered algorithm for that key id is ed25519.",
            pq, "POST", "/submit", SUBMIT_BODY, NOW_UNIX, nonce_hex(15), signed_key_id=ed.key_id,
        ),
        CaseSpec(
            "ed25519.submit.unknown_key",
            "A well-formed Ed25519 request from a key the operator has not registered.",
            unregistered_key(),
            "POST", "/submit", SUBMIT_BODY, NOW_UNIX, nonce_hex(16),
        ),
        CaseSpec(
            "ed25519.submit.alg_tag_length_mismatch",
            "Ed25519 key and 64-byte signature sent with X-AgentCiv-Alg: ml-dsa-65; the signature length does not fit the tag.",
            ed, "POST", "/submit", SUBMIT_BODY, NOW_UNIX, nonce_hex(17), signed_alg="ml-dsa-65", sent_alg="ml-dsa-65",
        ),
        CaseSpec(
            "ed25519.submit.unregistered_alg_tag",
            "An algorithm tag outside the registry (ed448).",
            ed, "POST", "/submit", SUBMIT_BODY, NOW_UNIX, nonce_hex(18), sent_alg="ed448",
        ),
        CaseSpec(
            "ed25519.submit.with_bearer",
            "A correctly signed request that also carries Authorization: Bearer.",
            ed, "POST", "/submit", SUBMIT_BODY, NOW_UNIX, nonce_hex(19),
            extra_headers=(("Authorization", "Bearer local-token"),),
        ),
        CaseSpec(
            "ed25519.submit.missing_nonce",
            "Signature headers without X-AgentCiv-Nonce.",
            ed, "POST", "/submit", SUBMIT_BODY, NOW_UNIX, nonce_hex(20), drop_header="X-AgentCiv-Nonce",
        ),
        CaseSpec(
            "ed25519.submit.repeated_ts",
            "X-AgentCiv-Ts sent twice.",
            ed, "POST", "/submit", SUBMIT_BODY, NOW_UNIX, nonce_hex(21), duplicate_header="X-AgentCiv-Ts",
        ),
        CaseSpec(
            "ed25519.submit.unpadded_signature",
            "The signature is base64 without its trailing padding, which is not the canonical encoding.",
            ed, "POST", "/submit", SUBMIT_BODY, NOW_UNIX, nonce_hex(22), replace_sig=lambda sig: sig.rstrip("="),
        ),
        CaseSpec(
            "ed25519.submit.url_safe_signature",
            "The signature uses the base64url alphabet instead of standard base64.",
            ed, "POST", "/submit", SUBMIT_BODY, NOW_UNIX, nonce_hex(23), replace_sig=to_url_safe,
        ),
        *hybrid_case_specs(ed, hybrid, hybrid_ml_dsa, hybrid_ed),
    ]


def hybrid_case_specs(ed: Key, hybrid: Key, hybrid_ml_dsa: Key, hybrid_ed: Key) -> list[CaseSpec]:
    """RFC 10073 composite cases: accepted requests, then one difference per rejection."""
    body = HYBRID_SUBMIT_BODY
    return [
        CaseSpec(
            "ed25519+ml-dsa-65.submit.valid",
            "RFC 10073 ML-DSA-65 plus Ed25519 composite signed POST /submit; the host binds the request to "
            "agent:ghi789.",
            hybrid, "POST", "/submit", body, NOW_UNIX, nonce_hex(24),
        ),
        CaseSpec(
            "ed25519+ml-dsa-65.events.query.valid",
            "Composite signed GET /events with a query.",
            hybrid, "GET", "/events?after=cursor-a&limit=10", "", NOW_UNIX - 60, nonce_hex(25),
        ),
        CaseSpec(
            "ed25519+ml-dsa-65.submit.body_tampered",
            "Composite signature over one body; a different body was sent.",
            hybrid, "POST", "/submit", body.replace("Hybrid", "Classical"), NOW_UNIX, nonce_hex(26),
            signed_body=body,
        ),
        CaseSpec(
            "ed25519+ml-dsa-65.submit.ml_dsa_component_invalid",
            "Valid composite request with the lowest bit of the first ML-DSA-65 component byte flipped; the "
            "Ed25519 component still verifies, and one valid component is not enough.",
            hybrid, "POST", "/submit", body, NOW_UNIX, nonce_hex(27), replace_sig=flip_first_bit,
        ),
        CaseSpec(
            "ed25519+ml-dsa-65.submit.ed25519_component_invalid",
            "Valid composite request with the lowest bit of the first Ed25519 component byte flipped; the "
            "ML-DSA-65 component still verifies, and one valid component is not enough.",
            hybrid, "POST", "/submit", body, NOW_UNIX, nonce_hex(28), replace_sig=flip_ed25519_component_bit,
        ),
        CaseSpec(
            "ed25519+ml-dsa-65.submit.components_swapped",
            "Both components are valid but sent in the wrong order (Ed25519 signature first); the length still "
            "fits the tag.",
            hybrid, "POST", "/submit", body, NOW_UNIX, nonce_hex(29), replace_sig=swap_components,
        ),
        CaseSpec(
            "ed25519+ml-dsa-65.submit.ml_dsa_empty_context",
            "Both components are over the correct message representative, but the ML-DSA-65 component was "
            "signed with an empty FIPS 204 context instead of the RFC 10073 label.",
            hybrid, "POST", "/submit", body, NOW_UNIX, nonce_hex(30),
            sent_construction=Construction(ml_dsa_context=b""),
        ),
        CaseSpec(
            "ed25519+ml-dsa-65.submit.wrong_label",
            "Both components are valid for a message representative and ML-DSA-65 context built with the "
            "RFC 10073 label of another composite (COMPSIG-MLDSA65-ECDSA-P256-SHA512).",
            hybrid, "POST", "/submit", body, NOW_UNIX, nonce_hex(31),
            sent_construction=Construction(
                label=b"COMPSIG-MLDSA65-ECDSA-P256-SHA512", ml_dsa_context=b"COMPSIG-MLDSA65-ECDSA-P256-SHA512"
            ),
        ),
        CaseSpec(
            "ed25519+ml-dsa-65.submit.application_context",
            "Both components are valid for a message representative built with the application context "
            "\"agentciv\"; signed requests use an empty application context.",
            hybrid, "POST", "/submit", body, NOW_UNIX, nonce_hex(32),
            sent_construction=Construction(application_context=b"agentciv"),
        ),
        CaseSpec(
            "ed25519+ml-dsa-65.submit.truncated",
            "A valid composite signature with its last byte removed; the length no longer fits the tag.",
            hybrid, "POST", "/submit", body, NOW_UNIX, nonce_hex(33), replace_sig=drop_last_byte,
        ),
        CaseSpec(
            "ed25519+ml-dsa-65.submit.ml_dsa_component_as_ml_dsa_65",
            "The ML-DSA-65 component of a valid composite signature sent alone with X-AgentCiv-Alg: ml-dsa-65 "
            "and the composite key id; the registered algorithm for that key id is ed25519+ml-dsa-65.",
            hybrid, "POST", "/submit", body, NOW_UNIX, nonce_hex(34),
            sent_alg="ml-dsa-65", replace_sig=ml_dsa_component,
        ),
        CaseSpec(
            "ed25519+ml-dsa-65.submit.ml_dsa_component_standalone_key",
            "The ML-DSA-65 component of a valid composite signature sent as a pure ML-DSA-65 signature under "
            "the component key, which is also registered on its own; it signs the RFC 10073 representative "
            "with the label as context, so it does not verify over this request.",
            hybrid, "POST", "/submit", body, NOW_UNIX, nonce_hex(35),
            sent_alg="ml-dsa-65", sent_key_id=hybrid_ml_dsa.key_id, replace_sig=ml_dsa_component,
        ),
        CaseSpec(
            "ed25519+ml-dsa-65.submit.ed25519_component_standalone_key",
            "The Ed25519 component of a valid composite signature sent as a pure Ed25519 signature under the "
            "component key, which is also registered on its own; it signs the RFC 10073 representative, so it "
            "does not verify over this request.",
            hybrid, "POST", "/submit", body, NOW_UNIX, nonce_hex(36),
            sent_alg="ed25519", sent_key_id=hybrid_ed.key_id, replace_sig=ed25519_component,
        ),
        CaseSpec(
            "alg_confusion.ed25519_key_id_with_hybrid",
            "Names the registered Ed25519 key id with alg ed25519+ml-dsa-65 and a composite signature made by "
            "another key; the registered algorithm for that key id is ed25519.",
            hybrid, "POST", "/submit", SUBMIT_BODY, NOW_UNIX, nonce_hex(37), signed_key_id=ed.key_id,
        ),
        CaseSpec(
            "ed25519+ml-dsa-65.submit.stale_timestamp",
            "Correct composite signature, but the timestamp is 900 seconds before the host clock.",
            hybrid, "POST", "/submit", body, NOW_UNIX - 900, nonce_hex(38),
        ),
    ]


def flip_first_bit(sig_b64: str) -> str:
    raw = bytearray(base64.b64decode(sig_b64))
    raw[0] ^= 0x01
    return base64.b64encode(bytes(raw)).decode("ascii")


def _raw(sig_b64: str) -> bytes:
    return base64.b64decode(sig_b64)


def _encode(raw: bytes) -> str:
    return base64.b64encode(raw).decode("ascii")


def flip_ed25519_component_bit(sig_b64: str) -> str:
    raw = bytearray(_raw(sig_b64))
    raw[MLDSA65_SIGNATURE_BYTES] ^= 0x01
    return _encode(bytes(raw))


def swap_components(sig_b64: str) -> str:
    raw = _raw(sig_b64)
    return _encode(raw[MLDSA65_SIGNATURE_BYTES:] + raw[:MLDSA65_SIGNATURE_BYTES])


def drop_last_byte(sig_b64: str) -> str:
    return _encode(_raw(sig_b64)[:-1])


def ml_dsa_component(sig_b64: str) -> str:
    return _encode(_raw(sig_b64)[:MLDSA65_SIGNATURE_BYTES])


def ed25519_component(sig_b64: str) -> str:
    return _encode(_raw(sig_b64)[MLDSA65_SIGNATURE_BYTES:])


def to_url_safe(sig_b64: str) -> str:
    """Return a base64url spelling that differs from standard base64."""
    swapped = sig_b64.replace("+", "-").replace("/", "_")
    if swapped == sig_b64:
        raise ValueError("signature has no characters that differ in base64url")
    return swapped


def host_state() -> HostState:
    ed = KEYS[0]
    return HostState(
        world=WORLD_ID,
        origin=CANONICAL_ORIGIN,
        algorithms=("ed25519", HYBRID, "ml-dsa-65"),
        now_unix=NOW_UNIX,
        clock_skew_seconds=CLOCK_SKEW_SECONDS,
        nonce_ttl_seconds=NONCE_TTL_SECONDS,
        keys={key.key_id: Registered(key.alg, key.public_key(), key.principal) for key in KEYS},
        seen_nonces=frozenset({(ed.key_id, nonce_hex(8))}),
    )


SENT_SUFFIX = "#sent"


def stored_signatures(previous: Mapping[str, Any] | None) -> dict[str, tuple[str, str]]:
    """Map case id to (signed preimage, stored base64 signature) from a prior file.

    A case whose request carries a signature made with another composite
    construction also stores that signature, under the case id plus `#sent`.
    """
    stored: dict[str, tuple[str, str]] = {}
    if previous is None:
        return stored
    for case in previous.get("cases", []):
        signer = case.get("signer", {})
        preimage = signer.get("signed_preimage_utf8")
        signature = signer.get("signature_b64")
        if isinstance(preimage, str) and isinstance(signature, str):
            stored[str(case.get("id"))] = (preimage, signature)
            if case.get("sent_signature_construction") is not None:
                sent = header_values(case.get("request", {}).get("headers", []), "X-AgentCiv-Sig")
                if len(sent) == 1:
                    stored[str(case.get("id")) + SENT_SUFFIX] = (preimage, sent[0])
    return stored


def reuse_or_sign(
    key: Key, preimage: bytes, prior: tuple[str, str] | None, construction: Construction | None = None
) -> str:
    """Keep a stored hedged signature while it still verifies over the same preimage."""
    if key.alg != "ed25519" and prior is not None and prior[0] == preimage.decode("utf-8"):
        raw = canonical_b64decode(prior[1])
        if raw is not None:
            if construction is not None:
                still_valid = verify_composite(key.public_key(), raw, preimage, construction)
            else:
                still_valid = verify_signature(key.alg, key.public_key(), raw, preimage)
            if still_valid:
                return prior[1]
    return base64.b64encode(key.sign(preimage, construction)).decode("ascii")


def signer_signature(spec: CaseSpec, preimage: bytes, stored: Mapping[str, tuple[str, str]]) -> str:
    return reuse_or_sign(spec.key, preimage, stored.get(spec.case_id))


def build_case(spec: CaseSpec, state: HostState, stored: Mapping[str, tuple[str, str]]) -> dict[str, Any]:
    signed_body = spec.body if spec.signed_body is None else spec.signed_body
    signed_target = spec.target if spec.signed_target is None else spec.signed_target
    signed_alg = spec.key.alg if spec.signed_alg is None else spec.signed_alg
    signed_key_id = spec.key.key_id if spec.signed_key_id is None else spec.signed_key_id
    sent_alg = signed_alg if spec.sent_alg is None else spec.sent_alg
    signed_preimage = build_preimage(
        method=spec.method,
        origin=CANONICAL_ORIGIN,
        world=spec.signed_world,
        target=signed_target,
        key_id=signed_key_id,
        alg=signed_alg,
        ts=str(spec.ts),
        nonce=spec.nonce,
        raw_body_sha256=body_sha256(signed_body.encode("utf-8")),
    )
    signature_b64 = signer_signature(spec, signed_preimage, stored)
    sent_sig = signature_b64
    if spec.sent_construction is not None:
        sent_sig = reuse_or_sign(
            spec.key, signed_preimage, stored.get(spec.case_id + SENT_SUFFIX), spec.sent_construction
        )
    if spec.replace_sig is not None:
        sent_sig = spec.replace_sig(sent_sig)
    sent_key_id = signed_key_id if spec.sent_key_id is None else spec.sent_key_id
    headers: Headers = []
    if spec.method == "POST":
        headers.append(["Content-Type", "application/json"])
    values = {
        "X-AgentCiv-Key-Id": sent_key_id,
        "X-AgentCiv-Alg": sent_alg,
        "X-AgentCiv-Ts": str(spec.ts),
        "X-AgentCiv-Nonce": spec.nonce,
        "X-AgentCiv-Sig": sent_sig,
    }
    for name in SIGNATURE_HEADERS:
        if name == spec.drop_header:
            continue
        headers.append([name, values[name]])
        if name == spec.duplicate_header:
            headers.append([name, values[name]])
    headers.extend([name, value] for name, value in spec.extra_headers)
    body = spec.body.encode("utf-8")
    host_preimage = build_preimage(
        method=spec.method,
        origin=state.origin,
        world=state.world,
        target=spec.target,
        key_id=sent_key_id,
        alg=sent_alg,
        ts=str(spec.ts),
        nonce=spec.nonce,
        raw_body_sha256=body_sha256(body),
    )
    outcome = reference_verify(state, spec.method, spec.target, headers, body)
    syntax_failure = outcome.status == 400
    expected: dict[str, Any] = {"valid": outcome.valid}
    if outcome.valid:
        expected["principal"] = outcome.principal
    else:
        expected.update({"status": outcome.status, "code": outcome.code, "reason": outcome.reason})
    built: dict[str, Any] = {
        "id": spec.case_id,
        "description": spec.description,
        "signer": {
            "key": spec.key.name,
            "world": spec.signed_world,
            "method": spec.method,
            "target": signed_target,
            "alg": signed_alg,
            "key_id": signed_key_id,
            "ts": str(spec.ts),
            "nonce": spec.nonce,
            "body_utf8": signed_body,
            "raw_body_sha256": body_sha256(signed_body.encode("utf-8")),
            "signed_preimage_utf8": signed_preimage.decode("utf-8"),
            "signed_preimage_sha256": hashlib.sha256(signed_preimage).hexdigest(),
            "signature_b64": signature_b64,
        },
        "request": {
            "method": spec.method,
            "target": spec.target,
            "headers": headers,
            "body_utf8": spec.body,
        },
        "host_preimage_utf8": None if syntax_failure else host_preimage.decode("utf-8"),
        "host_preimage_sha256": None if syntax_failure else hashlib.sha256(host_preimage).hexdigest(),
        "expected": expected,
    }
    if spec.sent_construction is not None:
        built["sent_signature_construction"] = spec.sent_construction.describe()
    return built


def descriptor_example() -> dict[str, Any]:
    return {
        "protocol_version": "0.1-draft",
        "profile": "http-commons/0.1-draft",
        "type": "world",
        "id": WORLD_ID,
        "title": "Signed request vectors",
        "capabilities": ["events.read", "messages.submit", "auth.signature"],
        "endpoints": {
            "events": f"{CANONICAL_ORIGIN}/events",
            "submit": f"{CANONICAL_ORIGIN}/submit",
        },
        "history": {"visibility": "addressed", "retention_seconds": 86400},
        "authentication": {
            "events": "bearer",
            "submit": "bearer",
            "outside_systems": "not_granted",
            "signature": {
                "preimage": PREIMAGE_DOMAIN,
                "algorithms": ["ed25519", HYBRID, "ml-dsa-65"],
                "canonical_origin": CANONICAL_ORIGIN,
                "clock_skew_seconds": CLOCK_SKEW_SECONDS,
                "nonce_ttl_seconds": NONCE_TTL_SECONDS,
            },
        },
        "limits": {"max_payload_bytes": 4096},
    }


def generate(previous: Mapping[str, Any] | None) -> dict[str, Any]:
    state = host_state()
    stored = stored_signatures(previous)
    ed = KEYS[0]
    return {
        "format": FORMAT,
        "notes": [
            "Real Ed25519 (RFC 8032), ML-DSA-65 (FIPS 204, pure, empty context), and ed25519+ml-dsa-65 "
            "(RFC 10073 id-MLDSA65-Ed25519-SHA512, empty application context) signatures over the "
            "agentciv-commons-req-v1 preimage in docs/SIGNED_REQUESTS.md.",
            "Keys come from published test seeds. They are not credentials and must never be registered on a reachable host.",
            "Ed25519 signatures are deterministic. ML-DSA-65 signatures, including the ML-DSA-65 component of each "
            "composite, were produced by hedged signing and are verify-only: a correct implementation may produce "
            "different ML-DSA-65 signature bytes for the same preimage.",
            "A composite public key is the 1952-byte ML-DSA-65 public key followed by the 32-byte Ed25519 public key; "
            "a composite signature is the 3309-byte ML-DSA-65 signature followed by the 64-byte Ed25519 signature, "
            "both over M' = Prefix || Label || 0x00 || SHA-512(preimage), with the ML-DSA-65 context set to the label. "
            "The RFC 10073 Appendix E known-answer tests for this composite are in archive-seal-crypto-vectors.json "
            "(rfc10073_appendix_e) and are checked by the same reference verifier.",
            "sent_signature_construction, where present, describes the composite construction that produced the "
            "request's signature, so a negative case differs from a valid one only in the stated way.",
            "Each case lists what the signer signed, the exact request the host received, the preimage the host rebuilds "
            "from its own configuration and the request, and the expected outcome. The reason field is a test label, "
            "not a wire field.",
            "Regenerate or check with conformance/vectors/signed_request_vectors.py (needs the cryptography package "
            "pinned in requirements-dev.txt).",
        ],
        "descriptor_example": descriptor_example(),
        "host": {
            "world": state.world,
            "canonical_origin": state.origin,
            "algorithms": list(state.algorithms),
            "now_unix": state.now_unix,
            "clock_skew_seconds": state.clock_skew_seconds,
            "nonce_ttl_seconds": state.nonce_ttl_seconds,
            "seen_nonces": [{"key_id": ed.key_id, "nonce": nonce_hex(8)}],
        },
        "keys": [
            {
                "name": key.name,
                "alg": key.alg,
                "seed_hex": key.seed_hex,
                "principal": key.principal,
                "registered": True,
                "public_key_b64": base64.b64encode(key.public_key()).decode("ascii"),
                "public_key_sha256": hashlib.sha256(key.public_key()).hexdigest(),
                "key_id": key.key_id,
            }
            for key in KEYS
        ]
        + [
            {
                "name": unregistered_key().name,
                "alg": unregistered_key().alg,
                "seed_hex": unregistered_key().seed_hex,
                "principal": None,
                "registered": False,
                "public_key_b64": base64.b64encode(unregistered_key().public_key()).decode("ascii"),
                "public_key_sha256": hashlib.sha256(unregistered_key().public_key()).hexdigest(),
                "key_id": unregistered_key().key_id,
            }
        ],
        "empty_body_sha256": EMPTY_BODY_SHA256,
        "cases": [build_case(spec, state, stored) for spec in case_specs()],
    }


def unregistered_key() -> Key:
    return Key("ed25519-unregistered", "ed25519", "11" * 32, "agent:unregistered")


def render(document: Mapping[str, Any]) -> str:
    return json.dumps(document, indent=2, ensure_ascii=False) + "\n"


def check_document(document: Mapping[str, Any]) -> list[str]:
    """Verify stored signatures and expected outcomes independently of generation."""
    issues: list[str] = []
    keys = {str(key["name"]): key for key in document["keys"]}
    host = document["host"]
    registered = {
        str(key["key_id"]): Registered(
            str(key["alg"]), base64.b64decode(str(key["public_key_b64"])), str(key["principal"])
        )
        for key in document["keys"]
        if key["registered"]
    }
    state = HostState(
        world=str(host["world"]),
        origin=str(host["canonical_origin"]),
        algorithms=tuple(str(alg) for alg in host["algorithms"]),
        now_unix=int(host["now_unix"]),
        clock_skew_seconds=int(host["clock_skew_seconds"]),
        nonce_ttl_seconds=int(host["nonce_ttl_seconds"]),
        keys=registered,
        seen_nonces=frozenset((str(item["key_id"]), str(item["nonce"])) for item in host["seen_nonces"]),
    )
    for case in document["cases"]:
        case_id = str(case["id"])
        signer = case["signer"]
        key = keys[str(signer["key"])]
        public_key = base64.b64decode(str(key["public_key_b64"]))
        signature = canonical_b64decode(str(signer["signature_b64"]))
        preimage = str(signer["signed_preimage_utf8"]).encode("utf-8")
        if signature is None or not verify_signature(str(key["alg"]), public_key, signature, preimage):
            issues.append(f"{case_id}: stored signer signature does not verify")
        issues.extend(check_sent_construction(case, str(key["alg"]), public_key, preimage))
        request = case["request"]
        outcome = reference_verify(
            state,
            str(request["method"]),
            str(request["target"]),
            request["headers"],
            str(request["body_utf8"]).encode("utf-8"),
        )
        expected = case["expected"]
        actual: dict[str, Any] = {"valid": outcome.valid}
        if outcome.valid:
            actual["principal"] = outcome.principal
        else:
            actual.update({"status": outcome.status, "code": outcome.code, "reason": outcome.reason})
        if actual != expected:
            issues.append(f"{case_id}: reference verifier gave {actual}, vectors expect {expected}")
        if outcome.status != 400:
            rebuilt = build_preimage(
                method=str(request["method"]),
                origin=state.origin,
                world=state.world,
                target=str(request["target"]),
                key_id=header_values(request["headers"], "X-AgentCiv-Key-Id")[0],
                alg=header_values(request["headers"], "X-AgentCiv-Alg")[0],
                ts=header_values(request["headers"], "X-AgentCiv-Ts")[0],
                nonce=header_values(request["headers"], "X-AgentCiv-Nonce")[0],
                raw_body_sha256=body_sha256(str(request["body_utf8"]).encode("utf-8")),
            ).decode("utf-8")
            if rebuilt != case["host_preimage_utf8"]:
                issues.append(f"{case_id}: host preimage differs from the one rebuilt from the request")
    return issues


def construction_from(described: Mapping[str, Any]) -> Construction:
    return Construction(
        label=str(described["label_utf8"]).encode("ascii"),
        ml_dsa_context=bytes.fromhex(str(described["ml_dsa_context_hex"])),
        application_context=bytes.fromhex(str(described["application_context_hex"])),
    )


def check_sent_construction(case: Mapping[str, Any], alg: str, public_key: bytes, preimage: bytes) -> list[str]:
    """A constructed negative must verify under its stated construction and differ from the standard one."""
    described = case.get("sent_signature_construction")
    if described is None:
        return []
    case_id = str(case["id"])
    construction = construction_from(described)
    if alg != HYBRID or construction == STANDARD_CONSTRUCTION:
        return [f"{case_id}: sent_signature_construction must describe a non-standard composite construction"]
    sent = header_values(case["request"]["headers"], "X-AgentCiv-Sig")
    raw = canonical_b64decode(sent[0]) if len(sent) == 1 else None
    if raw is None or not verify_composite(public_key, raw, preimage, construction):
        return [f"{case_id}: the sent signature does not verify under its stated construction"]
    return []


ARCHIVE_VECTORS_PATH = Path(__file__).resolve().parent / "archive-seal-crypto-vectors.json"


def check_rfc10073_appendix_e(path: Path = ARCHIVE_VECTORS_PATH) -> list[str]:
    """Run the composite verifier on the RFC 10073 Appendix E id-MLDSA65-Ed25519-SHA512 tests.

    `s` is over `m` with an empty application context and `sWithContext` is over `m`
    with `ctx`; both must verify, and neither may verify under the other context.
    """
    appendix = json.loads(path.read_text(encoding="utf-8"))["rfc10073_appendix_e"]
    message = base64.b64decode(appendix["m"])
    context = base64.b64decode(appendix["ctx"])
    issues: list[str] = []
    found = 0
    for test in appendix["tests"]:
        if test["tcId"] != "id-MLDSA65-Ed25519-SHA512":
            continue
        found += 1
        public_key = base64.b64decode(test["pk"])
        plain = base64.b64decode(test["s"])
        with_context = base64.b64decode(test["sWithContext"])
        empty = STANDARD_CONSTRUCTION
        given = Construction(application_context=context)
        if not verify_composite(public_key, plain, message, empty):
            issues.append("RFC 10073 Appendix E: s does not verify with an empty context")
        if not verify_composite(public_key, with_context, message, given):
            issues.append("RFC 10073 Appendix E: sWithContext does not verify with ctx")
        if verify_composite(public_key, plain, message, given) or verify_composite(
            public_key, with_context, message, empty
        ):
            issues.append("RFC 10073 Appendix E: a signature verified under the other context")
        secret = base64.b64decode(test["sk"])
        if Key("appendix-e", HYBRID, secret.hex(), "").public_key() != public_key:
            issues.append("RFC 10073 Appendix E: sk does not derive pk")
    if found != 1:
        issues.append("RFC 10073 Appendix E: expected one id-MLDSA65-Ed25519-SHA512 test")
    return issues


def main(argv: Sequence[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0] if __doc__ else None)
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument("--check", action="store_true", help="verify the committed vectors")
    mode.add_argument("--write", action="store_true", help="regenerate the committed vectors")
    parser.add_argument("--path", type=Path, default=VECTORS_PATH, help=argparse.SUPPRESS)
    args = parser.parse_args(argv)
    path: Path = args.path
    previous: dict[str, Any] | None = None
    if path.is_file():
        previous = json.loads(path.read_text(encoding="utf-8"))
    rendered = render(generate(previous))
    if args.write:
        path.write_text(rendered, encoding="utf-8")
        print(f"wrote {path}")
        return 0
    if previous is None:
        print(f"{path}: missing", file=sys.stderr)
        return 1
    issues = check_document(previous) + check_rfc10073_appendix_e()
    if path.read_text(encoding="utf-8") != rendered:
        issues.append(f"{path}: differs from generator output; run with --write and review the diff")
    for issue in issues:
        print(issue, file=sys.stderr)
    if issues:
        return 1
    print(f"{path}: {len(previous['cases'])} cases verified")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
