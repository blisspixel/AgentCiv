"""Generate and check the Town Square composite signature vectors.

This is a development tool, not part of any host or Worker. It needs the
`cryptography` package listed in requirements-dev.txt. The contract it
exercises is the `ed25519+ml-dsa-65` algorithm of `ephemeral-bbs/0.1-draft`
(docs/EPHEMERAL_PQ_TOWN_SQUARE_BBS_2026_11.md section 3.1).

Usage:
    python conformance/vectors/town_square_composite_vectors.py --check
    python conformance/vectors/town_square_composite_vectors.py --write

Every case is one signature check over a 9-line `agentciv-bbs-v1` preimage:
the algorithm the verifier is asked to use, the public key bytes, the
preimage, the signature, and whether the check must pass. These are the
inputs of the Worker's `ts_verify_composite` and `ts_verify_sig` functions,
so local `workerd` runs every case through the deployed JavaScript.

`ed25519+ml-dsa-65` is the RFC 10073 composite `id-MLDSA65-Ed25519-SHA512`
with an empty application context, exactly as in docs/SIGNED_REQUESTS.md:
both components sign `M' = Prefix || Label || 0x00 || SHA-512(preimage)`, the
ML-DSA-65 component with FIPS 204 `context = Label`. The composite public key
is the ML-DSA-65 key followed by the Ed25519 key, and the signature is the
ML-DSA-65 signature followed by the Ed25519 signature. Ed25519 is checked
strictly: small-order or non-canonical public keys and `R` values and non-canonical `S` fail.

Ed25519 signatures are deterministic and always recomputed. ML-DSA-65 signing
in `cryptography` is hedged, so `--write` keeps a stored signature while it
still verifies over the same preimage. `--check` regenerates the file in
memory, requires byte equality with the committed file, verifies every stored
signature under the construction that made it, and runs the reference
verifier over every case.
"""

from __future__ import annotations

import argparse
import base64
import binascii
import hashlib
import json
import sys
from dataclasses import dataclass
from pathlib import Path
from typing import Any, Mapping, Sequence

from cryptography.exceptions import InvalidSignature
from cryptography.hazmat.primitives.asymmetric import ed25519, mldsa

VECTORS_PATH = Path(__file__).resolve().parent / "town-square-composite-vectors.json"
FORMAT = "agentciv-town-square-composite-vectors/0.1"
CONTRACT = "ephemeral-bbs/0.1-draft"
PREIMAGE_DOMAIN = "agentciv-bbs-v1"
COMPOSITE = "ed25519+ml-dsa-65"
PUBLIC_KEY_LENGTHS = {"ed25519": 32, "ml-dsa-65": 1952, COMPOSITE: 1984}
SIGNATURE_LENGTHS = {"ed25519": 64, "ml-dsa-65": 3309, COMPOSITE: 3373}
MLDSA65_PUBLIC_KEY_BYTES = 1952
MLDSA65_SIGNATURE_BYTES = 3309
# RFC 10073 Section 2.2 prefix and the Section 6 label for id-MLDSA65-Ed25519-SHA512.
COMPOSITE_PREFIX = b"CompositeAlgorithmSignatures2025"
COMPOSITE_LABEL = b"COMPSIG-MLDSA65-Ed25519-SHA512"
# Another RFC 10073 label, used only to build a negative case.
OTHER_LABEL = b"COMPSIG-MLDSA87-Ed448-SHAKE256"
EMPTY_BODY_SHA256 = hashlib.sha256(b"").hexdigest()

CANONICAL_ORIGIN = "https://town-square.example.org"
SIGNED_TS = "1795910400"
POST_ID = "0190a5c4-7f1e-7c3a-9b2d-4e5f6a7b8c9d"

# Ed25519 curve constants (RFC 8032 Section 5.1).
ED25519_P = 2**255 - 19
ED25519_L = 2**252 + 27742317777372353535851937790883648493
ED25519_D = -121665 * pow(121666, ED25519_P - 2, ED25519_P) % ED25519_P
ED25519_SQRT_M1 = pow(2, (ED25519_P - 1) // 4, ED25519_P)
# The identity point's encoding: y = 1, x = 0. It has order 1.
ED25519_IDENTITY = (1).to_bytes(32, "little")


@dataclass(frozen=True)
class Construction:
    """How a composite signer built what it signed.

    `label` goes into `M'`, `ml_dsa_context` is the FIPS 204 context of the
    ML-DSA-65 component, `application_context` is the RFC 10073 `ctx`, and
    `raw_preimage` signs the preimage itself instead of `M'`. Requests use the
    standard construction; the others make negatives that differ only as stated.
    """

    label: bytes = COMPOSITE_LABEL
    ml_dsa_context: bytes = COMPOSITE_LABEL
    application_context: bytes = b""
    raw_preimage: bool = False

    def representative(self, message: bytes) -> bytes:
        if self.raw_preimage:
            return message
        if len(self.application_context) > 255:
            raise ValueError("an RFC 10073 application context is at most 255 bytes")
        return (
            COMPOSITE_PREFIX
            + self.label
            + bytes([len(self.application_context)])
            + self.application_context
            + hashlib.sha512(message).digest()
        )

    def describe(self) -> dict[str, Any]:
        return {
            "label_utf8": self.label.decode("ascii"),
            "ml_dsa_context_hex": self.ml_dsa_context.hex(),
            "application_context_hex": self.application_context.hex(),
            "raw_preimage": self.raw_preimage,
        }


STANDARD = Construction()


def construction_from(described: Mapping[str, Any]) -> Construction:
    return Construction(
        label=str(described["label_utf8"]).encode("ascii"),
        ml_dsa_context=bytes.fromhex(str(described["ml_dsa_context_hex"])),
        application_context=bytes.fromhex(str(described["application_context_hex"])),
        raw_preimage=bool(described["raw_preimage"]),
    )


def key_id_for(alg: str, public_key: bytes) -> str:
    return hashlib.sha256(alg.encode("ascii") + b":" + public_key).hexdigest()


def short_fp_for(alg: str, public_key: bytes) -> str:
    digest = hashlib.sha256(alg.encode("ascii") + b":" + public_key).digest()
    return base64.b32encode(digest).decode("ascii").rstrip("=").lower()[:12]


def b64(raw: bytes) -> str:
    return base64.b64encode(raw).decode("ascii")


def canonical_b64decode(value: str) -> bytes | None:
    try:
        decoded = base64.b64decode(value.encode("ascii"), validate=True)
    except (binascii.Error, UnicodeEncodeError):
        return None
    if b64(decoded) != value:
        return None
    return decoded


def build_preimage(method: str, path: str, key_id: str, alg: str, nonce: str, raw_body_sha256: str) -> bytes:
    """Join the nine `agentciv-bbs-v1` lines with LF and no trailing newline."""
    fields = [PREIMAGE_DOMAIN, method, CANONICAL_ORIGIN, path, key_id, alg, SIGNED_TS, nonce, raw_body_sha256]
    return "\n".join(fields).encode("ascii")


def _edwards_add(a: tuple[int, int], b: tuple[int, int]) -> tuple[int, int]:
    p = ED25519_P
    (x1, y1), (x2, y2) = a, b
    t = ED25519_D * x1 * x2 * y1 * y2 % p
    return (
        (x1 * y2 + x2 * y1) * pow(1 + t, p - 2, p) % p,
        (y1 * y2 + x1 * x2) * pow(1 - t, p - 2, p) % p,
    )


def ed25519_decode(raw: bytes) -> tuple[int, int] | None:
    """The point 32 bytes name with y reduced modulo p, or None when no point has that y."""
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


def ed25519_small_order(point: tuple[int, int]) -> bool:
    for _ in range(3):
        point = _edwards_add(point, point)
    return point == (0, 1)


def ed25519_canonical(encoding: bytes) -> bool:
    """Whether 32 bytes encode y below p (RFC 8032 section 5.1.3); the sign bit is not part of y."""
    return len(encoding) == 32 and int.from_bytes(encoding, "little") & ((1 << 255) - 1) < ED25519_P


def ed25519_strict(public_key: bytes, signature: bytes) -> bool:
    """What strict Ed25519 refuses beyond the equation: a non-canonical or small-order key or `R`, or `S >= L`."""
    if not (ed25519_canonical(public_key) and ed25519_canonical(signature[:32])):
        return False
    key_point = ed25519_decode(public_key)
    commitment = ed25519_decode(signature[:32])
    if key_point is None or ed25519_small_order(key_point):
        return False
    if commitment is not None and ed25519_small_order(commitment):
        return False
    return int.from_bytes(signature[32:], "little") < ED25519_L


def _ed25519_verify(public_key: bytes, signature: bytes, message: bytes) -> bool:
    if len(public_key) != 32 or len(signature) != 64 or not ed25519_strict(public_key, signature):
        return False
    try:
        ed25519.Ed25519PublicKey.from_public_bytes(public_key).verify(signature, message)
    except (InvalidSignature, ValueError):
        return False
    return True


def _ml_dsa_verify(public_key: bytes, signature: bytes, message: bytes, context: bytes) -> bool:
    if len(public_key) != MLDSA65_PUBLIC_KEY_BYTES or len(signature) != MLDSA65_SIGNATURE_BYTES:
        return False
    try:
        mldsa.MLDSA65PublicKey.from_public_bytes(public_key).verify(signature, message, context)
    except (InvalidSignature, ValueError):
        return False
    return True


def verify_composite(public_key: bytes, signature: bytes, message: bytes, construction: Construction = STANDARD) -> bool:
    """RFC 10073 id-MLDSA65-Ed25519-SHA512 with strict Ed25519: both components must verify."""
    if len(public_key) != PUBLIC_KEY_LENGTHS[COMPOSITE] or len(signature) != SIGNATURE_LENGTHS[COMPOSITE]:
        return False
    representative = construction.representative(message)
    ml_dsa_ok = _ml_dsa_verify(
        public_key[:MLDSA65_PUBLIC_KEY_BYTES], signature[:MLDSA65_SIGNATURE_BYTES], representative, construction.ml_dsa_context
    )
    ed_ok = _ed25519_verify(public_key[MLDSA65_PUBLIC_KEY_BYTES:], signature[MLDSA65_SIGNATURE_BYTES:], representative)
    return ml_dsa_ok and ed_ok


def reference_verify(alg: str, public_key: bytes, signature: bytes, message: bytes) -> bool:
    """The Worker's signature check: strict Ed25519, pure ML-DSA-65 with an empty context, or the composite.

    Like this reference, the Worker applies strict Ed25519 to a pure `ed25519` key and to the
    composite's Ed25519 component: a small-order or non-canonical key or `R`, or `S >= L`, fails
    before the runtime's WebCrypto check runs (`strict_signature_precheck` in
    services/bulletin/src/town_square.rs; docs/EPHEMERAL_PQ_TOWN_SQUARE_BBS_2026_11.md). The
    Worker also refuses a small-order or non-canonical key at registration."""
    if alg == COMPOSITE:
        return verify_composite(public_key, signature, message)
    if alg == "ml-dsa-65":
        return _ml_dsa_verify(public_key, signature, message, b"")
    if alg == "ed25519":
        return _ed25519_verify(public_key, signature, message)
    return False


@dataclass(frozen=True)
class Key:
    """A composite key from published test seeds. `ed25519_override` replaces the Ed25519 public key."""

    name: str
    ml_dsa_seed_hex: str
    ed25519_seed_hex: str
    ed25519_override: bytes | None = None

    def ml_dsa(self) -> mldsa.MLDSA65PrivateKey:
        return mldsa.MLDSA65PrivateKey.from_seed_bytes(bytes.fromhex(self.ml_dsa_seed_hex))

    def ed(self) -> ed25519.Ed25519PrivateKey:
        return ed25519.Ed25519PrivateKey.from_private_bytes(bytes.fromhex(self.ed25519_seed_hex))

    def public_key(self) -> bytes:
        ed_public = self.ed25519_override if self.ed25519_override is not None else self.ed().public_key().public_bytes_raw()
        return self.ml_dsa().public_key().public_bytes_raw() + ed_public

    def sign(self, message: bytes, construction: Construction = STANDARD) -> bytes:
        representative = construction.representative(message)
        ml_dsa_signature = self.ml_dsa().sign(representative, construction.ml_dsa_context)
        if self.ed25519_override is not None:
            # A small-order key with R = identity and S = 0 satisfies the
            # cofactorless equation for any message; only strict checks refuse it.
            return ml_dsa_signature + ED25519_IDENTITY + bytes(32)
        return ml_dsa_signature + self.ed().sign(representative)

    @property
    def key_id(self) -> str:
        return key_id_for(COMPOSITE, self.public_key())


# Published test values only, never real credentials. The composite key is the
# FIPS 204 ML-DSA-65 seed 0x40..0x5f followed by the RFC 8032 Section 7.1 TEST 3
# Ed25519 secret key. The small-order key reuses the ML-DSA-65 seed 0x60..0x7f
# with the Ed25519 identity point in place of a real Ed25519 key.
KEYS = (
    Key(
        "town-square-composite-seed-40-5f-rfc8032-test3",
        bytes(range(0x40, 0x60)).hex(),
        "c5aa8df43f9f837bedb7442f31dcb7b166d38535076f094b85ce3a2e0b4458f7",
    ),
    Key(
        "town-square-composite-small-order-ed25519",
        bytes(range(0x60, 0x80)).hex(),
        "00" * 32,
        ED25519_IDENTITY,
    ),
)


def register_body(key: Key) -> bytes:
    return json.dumps(
        {
            "alg": COMPOSITE,
            "pubkey_b64": b64(key.public_key()),
            "handle": "composite_vector",
            "challenge_token": "fixture-challenge",
            "pow_nonce": "0",
        },
        separators=(",", ":"),
    ).encode("utf-8")


POST_BODY = json.dumps(
    {
        "post_id": POST_ID,
        "body_text": "Composite signed hello.",
        "challenge_token": "fixture-challenge",
        "pow_nonce": "0",
    },
    separators=(",", ":"),
).encode("utf-8")
TAMPERED_POST_BODY = POST_BODY.replace(b"Composite signed hello.", b"Composite signed goodbye.")


def nonce_hex(index: int) -> str:
    return f"{index:032x}"


def flip(raw: bytes, index: int) -> bytes:
    changed = bytearray(raw)
    changed[index] ^= 0x01
    return bytes(changed)


def stored_signatures(previous: Mapping[str, Any] | None) -> dict[str, tuple[str, str]]:
    """Map case id to (signed preimage, signature the signer produced) from a prior file."""
    stored: dict[str, tuple[str, str]] = {}
    for case in (previous or {}).get("cases", []):
        signer = case.get("signer", {})
        if isinstance(signer.get("signed_preimage_utf8"), str) and isinstance(signer.get("signature_b64"), str):
            stored[str(case["id"])] = (signer["signed_preimage_utf8"], signer["signature_b64"])
    return stored


def reuse_or_sign(key: Key, preimage: bytes, prior: tuple[str, str] | None, construction: Construction) -> bytes:
    """Keep a stored hedged ML-DSA-65 component while it still verifies over the same preimage.

    The Ed25519 component is deterministic and always recomputed.
    """
    fresh = key.sign(preimage, construction)
    if prior is not None and prior[0] == preimage.decode("ascii"):
        raw = canonical_b64decode(prior[1])
        if (
            raw is not None
            and len(raw) == SIGNATURE_LENGTHS[COMPOSITE]
            and _ml_dsa_verify(
                key.public_key()[:MLDSA65_PUBLIC_KEY_BYTES],
                raw[:MLDSA65_SIGNATURE_BYTES],
                construction.representative(preimage),
                construction.ml_dsa_context,
            )
        ):
            return raw[:MLDSA65_SIGNATURE_BYTES] + fresh[MLDSA65_SIGNATURE_BYTES:]
    return fresh


@dataclass(frozen=True)
class Spec:
    case_id: str
    description: str
    key: Key
    method: str
    path: str
    body: bytes
    nonce: str
    construction: Construction = STANDARD
    # The preimage the verifier is given, when it differs from the signed one.
    verified_body: bytes | None = None
    # How the sent signature and key differ from what was signed.
    transform: str = "none"
    verify_alg: str = COMPOSITE


def specs() -> list[Spec]:
    good, small = KEYS
    delete_path = f"/v1/posts/{POST_ID}"
    return [
        Spec("register.valid", "Composite-signed POST /v1/keys registering the composite key.", good, "POST", "/v1/keys", register_body(good), nonce_hex(1)),
        Spec("post.valid", "Composite-signed POST /v1/posts.", good, "POST", "/v1/posts", POST_BODY, nonce_hex(2)),
        Spec("delete.valid", "Composite-signed author DELETE with the empty-body SHA-256.", good, "DELETE", delete_path, b"", nonce_hex(3)),
        Spec("post.body_tampered", "A valid signature for one body, checked against a preimage with another body's hash.", good, "POST", "/v1/posts", POST_BODY, nonce_hex(4), verified_body=TAMPERED_POST_BODY),
        Spec("post.ml_dsa_component_altered", "Bit 0 of the ML-DSA-65 component flipped; the Ed25519 component still verifies.", good, "POST", "/v1/posts", POST_BODY, nonce_hex(5), transform="flip_ml_dsa"),
        Spec("post.ed25519_component_altered", "Bit 0 of the Ed25519 component flipped; the ML-DSA-65 component still verifies.", good, "POST", "/v1/posts", POST_BODY, nonce_hex(6), transform="flip_ed25519"),
        Spec("post.components_swapped", "Both components valid but sent Ed25519 first.", good, "POST", "/v1/posts", POST_BODY, nonce_hex(7), transform="swap"),
        Spec("post.truncated", "The valid composite signature without its last byte.", good, "POST", "/v1/posts", POST_BODY, nonce_hex(8), transform="truncate"),
        Spec("post.ml_dsa_empty_context", "The ML-DSA-65 component signed M' with an empty FIPS 204 context instead of the label.", good, "POST", "/v1/posts", POST_BODY, nonce_hex(9), construction=Construction(ml_dsa_context=b"")),
        Spec("post.other_composite_label", "Both components valid for another composite's label in M' and the ML-DSA-65 context.", good, "POST", "/v1/posts", POST_BODY, nonce_hex(10), construction=Construction(label=OTHER_LABEL, ml_dsa_context=OTHER_LABEL)),
        Spec("post.nonempty_application_context", "Both components valid for M' built with a non-empty RFC 10073 application context.", good, "POST", "/v1/posts", POST_BODY, nonce_hex(11), construction=Construction(application_context=b"agentciv")),
        Spec("post.raw_preimage_components", "Both components signed the preimage itself instead of M'.", good, "POST", "/v1/posts", POST_BODY, nonce_hex(12), construction=Construction(raw_preimage=True)),
        Spec("post.ml_dsa_component_alone", "The ML-DSA-65 component and key checked alone as ml-dsa-65 over the preimage.", good, "POST", "/v1/posts", POST_BODY, nonce_hex(13), transform="ml_dsa_alone", verify_alg="ml-dsa-65"),
        Spec("post.ed25519_component_alone", "The Ed25519 component and key checked alone as ed25519 over the preimage.", good, "POST", "/v1/posts", POST_BODY, nonce_hex(14), transform="ed25519_alone", verify_alg="ed25519"),
        Spec("post.ed25519_noncanonical_s", "The Ed25519 component with the group order L added to S; strict Ed25519 refuses S >= L.", good, "POST", "/v1/posts", POST_BODY, nonce_hex(15), transform="ed25519_s_plus_l"),
        Spec("register.ed25519_small_order_key", "A composite key whose Ed25519 part is the identity point, with R = identity and S = 0, which a cofactorless non-strict check accepts for any message; the ML-DSA-65 component is valid.", small, "POST", "/v1/keys", register_body(small), nonce_hex(16)),
    ]


def sent(spec: Spec, signed: bytes, public_key: bytes) -> tuple[bytes, bytes]:
    """Return the (public key, signature) the verifier is given."""
    ml, ed = signed[:MLDSA65_SIGNATURE_BYTES], signed[MLDSA65_SIGNATURE_BYTES:]
    ml_pk, ed_pk = public_key[:MLDSA65_PUBLIC_KEY_BYTES], public_key[MLDSA65_PUBLIC_KEY_BYTES:]
    if spec.transform == "none":
        return public_key, signed
    if spec.transform == "flip_ml_dsa":
        return public_key, flip(signed, 0)
    if spec.transform == "flip_ed25519":
        return public_key, flip(signed, MLDSA65_SIGNATURE_BYTES)
    if spec.transform == "swap":
        return public_key, ed + ml
    if spec.transform == "truncate":
        return public_key, signed[:-1]
    if spec.transform == "ml_dsa_alone":
        return ml_pk, ml
    if spec.transform == "ed25519_alone":
        return ed_pk, ed
    if spec.transform == "ed25519_s_plus_l":
        s = int.from_bytes(ed[32:], "little") + ED25519_L
        return public_key, ml + ed[:32] + s.to_bytes(32, "little")
    raise ValueError(f"unknown transform {spec.transform}")


def build_case(spec: Spec, stored: Mapping[str, tuple[str, str]]) -> dict[str, Any]:
    public_key = spec.key.public_key()
    key_id = key_id_for(COMPOSITE, public_key)
    signed_preimage = build_preimage(spec.method, spec.path, key_id, COMPOSITE, spec.nonce, hashlib.sha256(spec.body).hexdigest())
    verified_body = spec.body if spec.verified_body is None else spec.verified_body
    verified_preimage = build_preimage(spec.method, spec.path, key_id, COMPOSITE, spec.nonce, hashlib.sha256(verified_body).hexdigest())
    signature = reuse_or_sign(spec.key, signed_preimage, stored.get(spec.case_id), spec.construction)
    sent_key, sent_signature = sent(spec, signature, public_key)
    case: dict[str, Any] = {
        "id": spec.case_id,
        "description": spec.description,
        "key": spec.key.name,
        "verify_alg": spec.verify_alg,
        "public_key_b64": b64(sent_key),
        "preimage_utf8": verified_preimage.decode("ascii"),
        "signature_b64": b64(sent_signature),
        "signer": {
            "signed_preimage_utf8": signed_preimage.decode("ascii"),
            "signature_b64": b64(signature),
        },
        "transform": spec.transform,
        "expected_valid": reference_verify(spec.verify_alg, sent_key, sent_signature, verified_preimage),
    }
    if spec.construction != STANDARD:
        case["signer"]["construction"] = spec.construction.describe()
    if spec.transform == "none" and spec.construction == STANDARD and spec.verified_body is None:
        case["message_representative_hex"] = STANDARD.representative(verified_preimage).hex()
    return case


def generate(previous: Mapping[str, Any] | None) -> dict[str, Any]:
    stored = stored_signatures(previous)
    return {
        "format": FORMAT,
        "notes": [
            "Signature checks for the ed25519+ml-dsa-65 algorithm of ephemeral-bbs/0.1-draft over 9-line agentciv-bbs-v1 preimages.",
            "Composite: RFC 10073 id-MLDSA65-Ed25519-SHA512 with an empty application context. M' = Prefix || Label || 0x00 || SHA-512(preimage); the ML-DSA-65 component signs M' with FIPS 204 context = Label; the Ed25519 component signs M'. Public key and signature are the ML-DSA-65 part followed by the Ed25519 part. Both must verify.",
            "Ed25519 is strict: a small-order public key or R, or S >= L, fails even when the equation holds.",
            "verify_alg, public_key_b64, preimage_utf8 and signature_b64 are the verifier's inputs; expected_valid is its answer. signer records what was signed and, for constructed negatives, the construction used.",
            "Keys are derived from published test seeds and are not credentials. Never register them on a reachable host.",
        ],
        "contract": CONTRACT,
        "alg": COMPOSITE,
        "composite": {
            "rfc10073_name": "id-MLDSA65-Ed25519-SHA512",
            "prefix_utf8": COMPOSITE_PREFIX.decode("ascii"),
            "label_utf8": COMPOSITE_LABEL.decode("ascii"),
            "application_context_hex": "",
            "ml_dsa_public_key_bytes": MLDSA65_PUBLIC_KEY_BYTES,
            "ml_dsa_signature_bytes": MLDSA65_SIGNATURE_BYTES,
            "public_key_bytes": PUBLIC_KEY_LENGTHS[COMPOSITE],
            "signature_bytes": SIGNATURE_LENGTHS[COMPOSITE],
        },
        "canonical_origin": CANONICAL_ORIGIN,
        "keys": [
            {
                "name": key.name,
                "alg": COMPOSITE,
                "ml_dsa_seed_hex": key.ml_dsa_seed_hex,
                "ed25519_seed_hex": None if key.ed25519_override is not None else key.ed25519_seed_hex,
                "public_key_b64": b64(key.public_key()),
                "key_id": key.key_id,
                "short_fp": short_fp_for(COMPOSITE, key.public_key()),
            }
            for key in KEYS
        ],
        "cases": [build_case(spec, stored) for spec in specs()],
    }


def render(document: Mapping[str, Any]) -> str:
    return json.dumps(document, indent=2, ensure_ascii=False) + "\n"


def check_document(document: Mapping[str, Any]) -> list[str]:
    """Verify stored signatures and expected answers independently of generation."""
    issues: list[str] = []
    keys = {str(key["name"]): key for key in document["keys"]}
    for case in document["cases"]:
        case_id = str(case["id"])
        key = keys[str(case["key"])]
        public_key = base64.b64decode(str(key["public_key_b64"]))
        if key_id_for(COMPOSITE, public_key) != key["key_id"]:
            issues.append(f"{case_id}: key_id does not match the public key")
        signer = case["signer"]
        signed = canonical_b64decode(str(signer["signature_b64"]))
        signed_preimage = str(signer["signed_preimage_utf8"]).encode("ascii")
        construction = construction_from(signer["construction"]) if "construction" in signer else STANDARD
        if "construction" in signer and construction == STANDARD:
            issues.append(f"{case_id}: a recorded construction must differ from the standard one")
        if signed is None:
            issues.append(f"{case_id}: signer signature is not canonical base64")
            continue
        representative = construction.representative(signed_preimage)
        if not _ml_dsa_verify(public_key[:MLDSA65_PUBLIC_KEY_BYTES], signed[:MLDSA65_SIGNATURE_BYTES], representative, construction.ml_dsa_context):
            issues.append(f"{case_id}: the ML-DSA-65 component does not verify under its construction")
        ed_public, ed_signature = public_key[MLDSA65_PUBLIC_KEY_BYTES:], signed[MLDSA65_SIGNATURE_BYTES:]
        if ed25519_strict(ed_public, ed_signature) and not _ed25519_verify(ed_public, ed_signature, representative):
            issues.append(f"{case_id}: the Ed25519 component does not verify under its construction")
        sent_key = canonical_b64decode(str(case["public_key_b64"]))
        sent_signature = canonical_b64decode(str(case["signature_b64"]))
        if sent_key is None or sent_signature is None:
            issues.append(f"{case_id}: sent key or signature is not canonical base64")
            continue
        actual = reference_verify(str(case["verify_alg"]), sent_key, sent_signature, str(case["preimage_utf8"]).encode("ascii"))
        if actual != case["expected_valid"]:
            issues.append(f"{case_id}: reference verifier gave {actual}, vectors expect {case['expected_valid']}")
    valid = [case["id"] for case in document["cases"] if case["expected_valid"]]
    if sorted(valid) != ["delete.valid", "post.valid", "register.valid"]:
        issues.append(f"unexpected valid cases: {valid}")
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
    issues = check_document(previous)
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
