"""Signed-request tests for the Python HTTP Commons host.

The vector tests check the host's verifier against
conformance/vectors/signed-request-vectors.json. The HTTP tests sign real
requests with the optional `cryptography` package and send them to a running
host. Tests that need a verifier are skipped when that package is missing.
"""

from __future__ import annotations

import base64
import hashlib
import http.client
import json
import sqlite3
import sys
import tempfile
import time
import unittest
from collections.abc import Callable, Iterator
from contextlib import contextmanager
from pathlib import Path
from typing import Any
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parent))

import host  # noqa: E402
from test_host import REQUEST_TIMEOUT_SECONDS, at, config, expect_dict, expect_list, json_body, message, raw_exchange, request  # noqa: E402

ROOT = Path(__file__).resolve().parents[2]
VECTORS = ROOT / "conformance" / "vectors" / "signed-request-vectors.json"
BOTH = 'Bearer realm="agentciv", AgentCiv-Sig realm="agentciv"'
HAS_BOTH_VERIFIERS = {"ed25519", "ml-dsa-65", host.HYBRID_ALG} <= set(host.VERIFIERS)
needs_verifiers = unittest.skipUnless(HAS_BOTH_VERIFIERS, "the cryptography package with ML-DSA is not installed")


def vectors() -> dict[str, Any]:
    document: dict[str, Any] = json.loads(VECTORS.read_text(encoding="utf-8"))
    return document


def header_values(pairs: list[list[str]]) -> tuple[dict[str, list[str]], bool]:
    values: dict[str, list[str]] = {name: [] for name in host.SIGNATURE_HEADERS}
    authorization = False
    for name, value in pairs:
        for known in host.SIGNATURE_HEADERS:
            if name.lower() == known.lower():
                values[known].append(value)
        authorization = authorization or name.lower() == "authorization"
    return values, authorization


class Signer:
    """A test signer. Private keys stay in the test; the host sees public keys only."""

    def __init__(self, alg: str, seed: bytes, principal: str) -> None:
        from cryptography.hazmat.primitives.asymmetric import ed25519, mldsa

        self.alg = alg
        self.principal = principal
        self._sign: Callable[[bytes], bytes]
        if alg == "ed25519":
            ed_key = ed25519.Ed25519PrivateKey.from_private_bytes(seed)
            self.public_key = ed_key.public_key().public_bytes_raw()
            self._sign = ed_key.sign
        elif alg == host.HYBRID_ALG:
            # RFC 10073 private key: the ML-DSA-65 seed, then the Ed25519 secret.
            ml_part = mldsa.MLDSA65PrivateKey.from_seed_bytes(seed[:32])
            ed_part = ed25519.Ed25519PrivateKey.from_private_bytes(seed[32:])
            self.public_key = ml_part.public_key().public_bytes_raw() + ed_part.public_key().public_bytes_raw()

            def sign_hybrid(message: bytes) -> bytes:
                representative = host.composite_message_representative(message)
                return ml_part.sign(representative, host.COMPOSITE_LABEL) + ed_part.sign(representative)

            self._sign = sign_hybrid
        else:
            ml_key = mldsa.MLDSA65PrivateKey.from_seed_bytes(seed)
            self.public_key = ml_key.public_key().public_bytes_raw()
            self._sign = ml_key.sign

    def sign(self, message: bytes) -> bytes:
        return self._sign(message)

    @property
    def key(self) -> host.SigningKey:
        return host.SigningKey(self.principal, self.alg, self.public_key)

    @property
    def key_id(self) -> str:
        return host.signature_key_id(self.alg, self.public_key)

    def headers(
        self,
        method: str,
        origin: str,
        world: str,
        target: str,
        body: bytes,
        *,
        ts: int | None = None,
        nonce: str | None = None,
        alg: str | None = None,
    ) -> list[tuple[str, str]]:
        stamp = str(int(time.time()) if ts is None else ts)
        used_nonce = nonce or hashlib.sha256(f"{time.time_ns()}{target}{len(body)}".encode()).hexdigest()[:32]
        tag = alg or self.alg
        preimage = host.signature_preimage(
            method, origin, world, target, self.key_id, tag, stamp, used_nonce, hashlib.sha256(body).hexdigest()
        )
        return [
            ("X-AgentCiv-Key-Id", self.key_id),
            ("X-AgentCiv-Alg", tag),
            ("X-AgentCiv-Ts", stamp),
            ("X-AgentCiv-Nonce", used_nonce),
            ("X-AgentCiv-Sig", base64.b64encode(self._sign(preimage)).decode("ascii")),
        ]


@contextmanager
def running(cfg: host.HostConfig) -> Iterator[host.CommonsServer]:
    server = host.start_server(cfg)
    try:
        yield server
    finally:
        server.shutdown()
        server.server_close()


class GrammarTests(unittest.TestCase):
    def test_canonical_base64(self) -> None:
        self.assertEqual(host.canonical_b64decode("AAEC"), b"\x00\x01\x02")
        self.assertEqual(host.canonical_b64decode("AA=="), b"\x00")
        for text in ("", "AA", "AB==", "AA=A", "-_8=", "AA==\n", "é===", "A==="):
            self.assertIsNone(host.canonical_b64decode(text), text)

    def test_header_classification(self) -> None:
        good = {
            "X-AgentCiv-Key-Id": ["a" * 64],
            "X-AgentCiv-Alg": ["ed25519"],
            "X-AgentCiv-Ts": [" 0\t"],
            "X-AgentCiv-Nonce": ["0" * 32],
            "X-AgentCiv-Sig": [base64.b64encode(bytes(64)).decode()],
        }
        signed = host.classify_signature(good, False)
        self.assertIsInstance(signed, host.SignedHeaders)
        assert isinstance(signed, host.SignedHeaders)
        self.assertEqual((signed.ts, signed.ts_unix, signed.signature), ("0", 0, bytes(64)))
        self.assertIsNone(host.classify_signature({}, True))
        self.assertEqual(host.classify_signature(good, True), "ambiguous_credentials")
        bad_values = {
            "X-AgentCiv-Key-Id": ["A" * 64, "a" * 63],
            "X-AgentCiv-Alg": ["ed448", "ED25519"],
            "X-AgentCiv-Ts": ["01", "+1", "1" * 13, "", "١"],
            "X-AgentCiv-Nonce": ["0" * 31, "g" * 32],
            "X-AgentCiv-Sig": [base64.b64encode(bytes(63)).decode(), "AA"],
        }
        for name, candidates in bad_values.items():
            for candidate in candidates:
                changed = dict(good)
                changed[name] = [candidate]
                self.assertEqual(host.classify_signature(changed, False), "invalid_signature_headers", (name, candidate))
        repeated = dict(good)
        repeated["X-AgentCiv-Ts"] = ["1", "1"]
        self.assertEqual(host.classify_signature(repeated, False), "invalid_signature_headers")
        missing = dict(good)
        del missing["X-AgentCiv-Nonce"]
        self.assertEqual(host.classify_signature(missing, False), "invalid_signature_headers")
        self.assertEqual(host.classify_signature({**good, "X-AgentCiv-Alg": ["ml-dsa-65"]}, False), "invalid_signature_headers")

    def test_key_ids_match_the_vector_file(self) -> None:
        for key in vectors()["keys"]:
            raw = host.canonical_b64decode(key["public_key_b64"])
            assert raw is not None
            self.assertEqual(host.signature_key_id(key["alg"], raw), key["key_id"])

    def test_ed25519_key_strength(self) -> None:
        small_order = [
            "0100000000000000000000000000000000000000000000000000000000000000",
            "ecffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff7f",
            "0000000000000000000000000000000000000000000000000000000000000000",
            "c7176a703d4dd84fba3c0b760d10670f2a2053fa2c39ccc64ec7fd7792ac037a",
            "26e8958fc2b227b045c3f489f2ef98f0d5dfac05d3c63339b13802886d53fc85",
        ]
        for text in small_order:
            self.assertFalse(host.ed25519_public_key_is_strong(bytes.fromhex(text)), text)
        # x = 0 with the sign bit set, y >= p, a y with no curve point, and a short key.
        self.assertFalse(host.ed25519_public_key_is_strong(bytes.fromhex("01" + "00" * 30 + "80")))
        self.assertFalse(host.ed25519_public_key_is_strong(bytes.fromhex("ed" + "ff" * 30 + "7f")))
        self.assertFalse(host.ed25519_public_key_is_strong(bytes.fromhex("02" + "00" * 31)))
        self.assertFalse(host.ed25519_public_key_is_strong(bytes(31)))
        for key in vectors()["keys"]:
            if key["alg"] == "ed25519":
                raw = host.canonical_b64decode(key["public_key_b64"])
                assert raw is not None
                self.assertTrue(host.ed25519_public_key_is_strong(raw))

    def test_verifiers_load_without_the_optional_package(self) -> None:
        blocked: dict[str, object] = {
            "cryptography": None,
            "cryptography.exceptions": None,
            "cryptography.hazmat.primitives.asymmetric": None,
            "cryptography.hazmat.primitives.asymmetric.ed25519": None,
        }
        with mock.patch.dict(sys.modules, blocked):
            self.assertEqual(host.load_verifiers(), {})

    @needs_verifiers
    def test_verifiers_without_ml_dsa_keep_ed25519(self) -> None:
        import cryptography.hazmat.primitives.asymmetric as asymmetric

        blocked = {"cryptography.hazmat.primitives.asymmetric.mldsa": None}
        with mock.patch.dict(sys.modules, blocked), mock.patch.dict(asymmetric.__dict__):
            # `from package import name` finds a loaded submodule as an attribute first.
            asymmetric.__dict__.pop("mldsa", None)
            self.assertEqual(set(host.load_verifiers()), {"ed25519"})

    @needs_verifiers
    def test_verifiers_refuse_wrong_shapes(self) -> None:
        for alg, check in host.VERIFIERS.items():
            self.assertFalse(check(b"short", b"short", b"message"), alg)


ARCHIVE_VECTORS = ROOT / "conformance" / "vectors" / "archive-seal-crypto-vectors.json"


class SelfTestTests(unittest.TestCase):
    """Startup known-answer self-tests: the embedded cases, and wrong verifiers failing them."""

    def test_embedded_cases_match_the_conformance_vectors(self) -> None:
        document = json.loads(ARCHIVE_VECTORS.read_text(encoding="utf-8"))
        rfc8032 = document["rfc8032_ed25519"]["tests"][0]
        self.assertEqual((rfc8032["name"], rfc8032["message_hex"]), ("TEST 1", ""))
        ed = host.KNOWN_ANSWERS["ed25519"]
        self.assertEqual(host.canonical_b64decode(ed.public_key), bytes.fromhex(rfc8032["public_key_hex"]))
        self.assertEqual(host.canonical_b64decode(ed.valid), bytes.fromhex(rfc8032["signature_hex"]))
        self.assertEqual(ed.message, b"")
        appendix = document["rfc10073_appendix_e"]
        cases = {test["tcId"]: test for test in appendix["tests"]}
        message_bytes = base64.b64decode(appendix["m"])
        ml = host.KNOWN_ANSWERS["ml-dsa-65"]
        self.assertEqual(
            (ml.public_key, ml.message, ml.valid, ml.rejected[1]),
            (
                cases["id-ML-DSA-65"]["pk"],
                message_bytes,
                cases["id-ML-DSA-65"]["s"],
                cases["id-ML-DSA-65"]["sWithContext"],
            ),
        )
        composite = host.KNOWN_ANSWERS[host.HYBRID_ALG]
        self.assertEqual(
            (composite.public_key, composite.message, composite.valid),
            (cases["id-MLDSA65-Ed25519-SHA512"]["pk"], message_bytes, cases["id-MLDSA65-Ed25519-SHA512"]["s"]),
        )
        self.assertEqual(set(host.KNOWN_ANSWERS), set(host.SIGNATURE_SIZES))

    @needs_verifiers
    def test_installed_verifiers_pass(self) -> None:
        self.assertEqual(host.SELF_TEST_FAILURES, ())
        for alg, answer in host.KNOWN_ANSWERS.items():
            self.assertTrue(host.passes_self_test(answer, host.VERIFIERS[alg]), alg)
        passed, failed = host.self_tested_verifiers(host.load_verifiers())
        self.assertEqual((set(passed), failed), (set(host.KNOWN_ANSWERS), ()))

    def test_a_verifier_that_accepts_refuses_or_raises_fails(self) -> None:
        def accepts(key: bytes, signature: bytes, message: bytes) -> bool:
            return True

        def refuses(key: bytes, signature: bytes, message: bytes) -> bool:
            return False

        def raises(key: bytes, signature: bytes, message: bytes) -> bool:
            raise RuntimeError("backend failure")

        for alg, answer in host.KNOWN_ANSWERS.items():
            for check in (accepts, refuses, raises):
                self.assertFalse(host.passes_self_test(answer, check), (alg, check.__name__))
        passed, failed = host.self_tested_verifiers({"ed25519": accepts, "ed448": refuses})
        self.assertEqual((passed, failed), ({}, ("ed25519", "ed448")))

    @needs_verifiers
    def test_a_verifier_that_ignores_the_ml_dsa_context_fails(self) -> None:
        real = host.VERIFIERS["ml-dsa-65"]
        answer = host.KNOWN_ANSWERS["ml-dsa-65"]
        with_context = host.canonical_b64decode(str(answer.rejected[1]))

        def ignores_context(key: bytes, signature: bytes, message: bytes) -> bool:
            return signature == with_context or real(key, signature, message)

        self.assertFalse(host.passes_self_test(answer, ignores_context))
        self.assertTrue(host.passes_self_test(answer, real))

    @needs_verifiers
    def test_a_composite_verifier_that_checks_one_component_fails(self) -> None:
        from cryptography.exceptions import InvalidSignature
        from cryptography.hazmat.primitives.asymmetric import ed25519, mldsa

        split_key, split_sig = host.MLDSA65_PUBLIC_KEY_BYTES, host.MLDSA65_SIGNATURE_BYTES

        def ml_dsa_only(key: bytes, signature: bytes, message: bytes) -> bool:
            representative = host.composite_message_representative(message)
            try:
                mldsa.MLDSA65PublicKey.from_public_bytes(key[:split_key]).verify(
                    signature[:split_sig], representative, host.COMPOSITE_LABEL
                )
            except InvalidSignature:
                return False
            return True

        def ed25519_only(key: bytes, signature: bytes, message: bytes) -> bool:
            representative = host.composite_message_representative(message)
            try:
                ed25519.Ed25519PublicKey.from_public_bytes(key[split_key:]).verify(signature[split_sig:], representative)
            except InvalidSignature:
                return False
            return True

        composite = host.KNOWN_ANSWERS[host.HYBRID_ALG]
        self.assertFalse(host.passes_self_test(composite, ml_dsa_only))
        self.assertFalse(host.passes_self_test(composite, ed25519_only))

    @needs_verifiers
    def test_malformed_cases_fail_closed(self) -> None:
        import dataclasses

        check = host.VERIFIERS["ed25519"]
        answer = host.KNOWN_ANSWERS["ed25519"]
        for changes in (
            {"public_key": "not base64"},
            {"valid": "not base64"},
            {"rejected": (64,)},
            {"rejected": (-1,)},
            {"rejected": ("not base64",)},
            {"rejected": (answer.valid,)},
            {"message": b"another message"},
        ):
            self.assertFalse(host.passes_self_test(dataclasses.replace(answer, **changes), check), changes)

    @needs_verifiers
    def test_forced_failures_withhold_only_the_named_algorithms(self) -> None:
        passed, failed = host.self_tested_verifiers(host.load_verifiers(), frozenset({"ml-dsa-65"}))
        self.assertEqual(failed, ("ml-dsa-65",))
        self.assertEqual(set(passed), {"ed25519", host.HYBRID_ALG})

    def test_notices_name_only_the_algorithm(self) -> None:
        self.assertEqual(host.self_test_notices(()), [])
        self.assertEqual(
            host.self_test_notices(("ed25519", "ml-dsa-65")),
            [
                "signature self-test failed for ed25519; it is not advertised or accepted",
                "signature self-test failed for ml-dsa-65; it is not advertised or accepted",
            ],
        )

    def test_main_logs_each_failed_self_test(self) -> None:
        import contextlib
        import io

        with tempfile.TemporaryDirectory() as temporary:
            path = Path(temporary) / "host.json"
            path.write_text(
                json.dumps(
                    {
                        "world_id": "civ:local",
                        "title": "Local",
                        "database_path": str(Path(temporary) / "world.sqlite"),
                        "listen": "127.0.0.1:0",
                        "visibility": "members",
                        "retention_seconds": 60,
                        "max_payload_bytes": 4096,
                        "credentials": [{"principal": "agent:abc123", "token": "t", "read": True, "write": True}],
                    }
                ),
                encoding="utf-8",
            )
            stderr = io.StringIO()
            with (
                mock.patch.object(host, "SELF_TEST_FAILURES", ("ed25519+ml-dsa-65",)),
                mock.patch.object(host, "start_server", side_effect=host.StorageFailure),
                contextlib.redirect_stderr(stderr),
            ):
                self.assertEqual(host.main(["--config", str(path)]), 1)
        self.assertIn(
            "signature self-test failed for ed25519+ml-dsa-65; it is not advertised or accepted\n", stderr.getvalue()
        )


@needs_verifiers
class VectorTests(unittest.TestCase):
    def test_every_case_matches_the_expected_outcome(self) -> None:
        document = vectors()
        settings = document["host"]
        keys = tuple(
            host.SigningKey(item["principal"], item["alg"], base64.b64decode(item["public_key_b64"]))
            for item in document["keys"]
            if item["registered"]
        )
        seen = {(item["key_id"], item["nonce"]) for item in settings["seen_nonces"]}
        self.assertGreaterEqual(len(document["cases"]), 23)
        for case in document["cases"]:
            with self.subTest(case=case["id"]):
                req = case["request"]
                values, authorization = header_values(req["headers"])
                signed = host.classify_signature(values, authorization)
                expected = case["expected"]
                if isinstance(signed, str) or signed is None:
                    self.assertFalse(expected["valid"])
                    self.assertEqual((400, signed), (expected["status"], expected["code"]))
                    continue
                body = req["body_utf8"].encode("utf-8")
                preimage = host.signature_preimage(
                    req["method"],
                    settings["canonical_origin"],
                    settings["world"],
                    req["target"],
                    signed.key_id,
                    signed.alg,
                    signed.ts,
                    signed.nonce,
                    hashlib.sha256(body).hexdigest(),
                )
                self.assertEqual(preimage.decode("utf-8"), case["host_preimage_utf8"])
                result = host.verify_signed_request(
                    signed,
                    keys,
                    origin=settings["canonical_origin"],
                    world=settings["world"],
                    method=req["method"],
                    target=req["target"],
                    body=body,
                    now=settings["now_unix"],
                )
                if isinstance(result, str):
                    self.assertFalse(expected["valid"])
                    self.assertEqual(result, expected["reason"])
                    continue
                if (signed.key_id, signed.nonce) in seen:
                    self.assertEqual(expected["reason"], "nonce_replayed")
                    continue
                self.assertTrue(expected["valid"])
                self.assertEqual(result.principal, expected["principal"])

    def test_unavailable_algorithm_does_not_verify(self) -> None:
        document = vectors()
        case = next(item for item in document["cases"] if item["id"] == "ed25519.submit.valid")
        values, _ = header_values(case["request"]["headers"])
        signed = host.classify_signature(values, False)
        assert isinstance(signed, host.SignedHeaders)
        key = next(item for item in document["keys"] if item["alg"] == "ed25519")
        registered = (host.SigningKey(key["principal"], "ed25519", base64.b64decode(key["public_key_b64"])),)
        with mock.patch.dict(host.VERIFIERS, clear=True):
            result = host.verify_signed_request(
                signed,
                registered,
                origin=document["host"]["canonical_origin"],
                world=document["host"]["world"],
                method="POST",
                target="/submit",
                body=case["request"]["body_utf8"].encode("utf-8"),
                now=document["host"]["now_unix"],
            )
        self.assertEqual(result, "signature_invalid")


class SignedConfigTests(unittest.TestCase):
    ED_KEY = bytes.fromhex("d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a")

    def test_file_registers_public_keys_per_credential(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            directory = Path(temporary)
            path = directory / "host.json"
            entry: dict[str, object] = {
                "principal": "agent:abc123",
                "token": "writer-token-value",
                "read": True,
                "write": True,
                "public_keys": [{"alg": "ed25519", "public_key_b64": base64.b64encode(self.ED_KEY).decode()}],
            }
            document: dict[str, object] = {
                "world_id": "civ:local",
                "title": "Local",
                "database_path": str(directory / "world.sqlite"),
                "listen": "127.0.0.1:0",
                "visibility": "members",
                "retention_seconds": 60,
                "max_payload_bytes": 4096,
                "credentials": [entry],
            }
            path.write_text(json.dumps(document), encoding="utf-8")
            loaded = host.load_config(path)
            self.assertEqual(loaded.signing_keys, (host.SigningKey("agent:abc123", "ed25519", self.ED_KEY),))
            for bad, message_text in (
                ({"alg": "ed25519"}, "not valid JSON"),
                ("ed25519", "not valid JSON"),
                ({"alg": "ed25519", "public_key_b64": "AA"}, "canonical"),
            ):
                entry["public_keys"] = [bad]
                path.write_text(json.dumps(document), encoding="utf-8")
                with self.assertRaisesRegex(host.ConfigError, message_text):
                    host.load_config(path)
            entry["public_keys"] = {"alg": "ed25519"}
            path.write_text(json.dumps(document), encoding="utf-8")
            with self.assertRaisesRegex(host.ConfigError, "not valid JSON"):
                host.load_config(path)

    def test_checked_config_rejects_bad_keys(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            directory = Path(temporary)
            good = host.SigningKey("agent:abc123", "ed25519", self.ED_KEY)
            host.checked_config(replace(config(directory), signing_keys=(good,)))
            cases = (
                ((host.SigningKey("agent:nobody", "ed25519", self.ED_KEY),), "credential"),
                ((host.SigningKey("agent:abc123", "ed448", self.ED_KEY),), "registered algorithm"),
                ((host.SigningKey("agent:abc123", "ml-dsa-65", self.ED_KEY),), "registered algorithm"),
                ((host.SigningKey("agent:abc123", "ed25519", bytes(32)),), "large order"),
                ((host.SigningKey("agent:abc123", host.HYBRID_ALG, bytes(1984)),), "Ed25519 half"),
                ((host.SigningKey("agent:abc123", host.HYBRID_ALG, self.ED_KEY),), "registered algorithm"),
                ((good, host.SigningKey("agent:reader", "ed25519", self.ED_KEY)), "only once"),
            )
            for keys, pattern in cases:
                with self.assertRaisesRegex(host.ConfigError, pattern):
                    host.checked_config(replace(config(directory), signing_keys=keys))
            with self.assertRaisesRegex(host.ConfigError, "line break"):
                host.checked_config(replace(config(directory, world_id="civ:a\nb"), signing_keys=(good,)))
            host.checked_config(config(directory, world_id="civ:a\nb"))

    def test_notice_names_keys_this_python_cannot_verify(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            cfg = replace(
                config(Path(temporary)), signing_keys=(host.SigningKey("agent:abc123", "ed25519", self.ED_KEY),)
            )
            with mock.patch.dict(host.VERIFIERS, clear=True):
                notice = host.unavailable_key_notice(cfg)
            self.assertIsNotNone(notice)
            self.assertIn("1 configured key", notice or "")
            with mock.patch.dict(host.VERIFIERS, {"ed25519": lambda key, sig, msg: False}, clear=True):
                self.assertIsNone(host.unavailable_key_notice(cfg))
            # A failed self-test has its own log line, not this notice.
            with mock.patch.dict(host.VERIFIERS, clear=True), mock.patch.object(host, "SELF_TEST_FAILURES", ("ed25519",)):
                self.assertIsNone(host.unavailable_key_notice(cfg))


def replace(cfg: host.HostConfig, **changes: Any) -> host.HostConfig:
    import dataclasses

    return dataclasses.replace(cfg, **changes)


class NonceStoreTests(unittest.TestCase):
    def test_nonce_is_spent_once_and_expires(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            store = host.Store(host.checked_config(config(Path(temporary))))
            self.assertTrue(store.consume_signature_nonce("k", "n", 1600, 1000))
            self.assertFalse(store.consume_signature_nonce("k", "n", 1600, 1500))
            self.assertTrue(store.consume_signature_nonce("other", "n", 1600, 1500))
            # The row is kept through its expiry second and removed after it.
            self.assertFalse(store.consume_signature_nonce("k", "n", 2200, 1600))
            self.assertTrue(store.consume_signature_nonce("k", "n", 2201, 1601))

    def test_storage_failure_is_reported(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            cfg = host.checked_config(config(Path(temporary)))
            store = host.Store(cfg)
            connection = sqlite3.connect(cfg.database_path)
            connection.execute("DROP TABLE signature_nonces")
            connection.commit()
            connection.close()
            with self.assertRaises(host.StorageFailure):
                store.consume_signature_nonce("k", "n", 1600, 1000)


def raw_request(server: host.CommonsServer, method: str, target: str, headers: list[tuple[str, str]], body: bytes) -> tuple[int, dict[str, str], bytes]:
    """Send a request whose target is exactly `target`, with no client rewriting."""
    address = host.listen_pair(server.server_address)
    connection = http.client.HTTPConnection(address[0], address[1], timeout=REQUEST_TIMEOUT_SECONDS)
    try:
        connection.putrequest(method, target, skip_accept_encoding=True)
        for name, value in headers:
            connection.putheader(name, value)
        connection.putheader("Content-Length", str(len(body)))
        connection.endheaders(body)
        response = connection.getresponse()
        return response.status, {key.lower(): value for key, value in response.getheaders()}, response.read()
    finally:
        connection.close()


@needs_verifiers
class SignedHttpTests(unittest.TestCase):
    def setUp(self) -> None:
        self.temporary = tempfile.TemporaryDirectory()
        self.addCleanup(self.temporary.cleanup)
        self.ed = Signer("ed25519", bytes([7]) * 32, "agent:abc123")
        self.ml = Signer("ml-dsa-65", bytes([9]) * 32, "agent:reader")
        self.stranger = Signer("ed25519", bytes([11]) * 32, "agent:abc123")
        self.hybrid = Signer(host.HYBRID_ALG, bytes([13]) * 32 + bytes([17]) * 32, "agent:abc123")
        cfg = replace(config(Path(self.temporary.name)), signing_keys=(self.ed.key, self.ml.key, self.hybrid.key))
        self.server = host.start_server(cfg)
        self.addCleanup(self.server.server_close)
        self.addCleanup(self.server.shutdown)
        self.origin = self.server.origin

    def send(self, signer: Signer, method: str, target: str, body: bytes = b"", **options: Any) -> tuple[int, dict[str, str], bytes]:
        sign_target = options.pop("sign_target", target)
        sign_body = options.pop("sign_body", body)
        world = options.pop("world", "civ:local")
        extra = options.pop("extra", [])
        headers = signer.headers(method, self.origin, world, sign_target, sign_body, **options)
        content = [("Content-Type", "application/json")] if body else []
        return raw_request(self.server, method, target, content + headers + extra, body)

    def assert_problem(self, response: tuple[int, dict[str, str], bytes], status: int, code: str) -> None:
        self.assertEqual(response[0], status, response[2])
        self.assertEqual(json_body(response[2])["code"], code)
        if status == 401:
            self.assertEqual(response[1].get("www-authenticate"), BOTH)

    def test_discovery_advertises_both_algorithms(self) -> None:
        status, _, payload = request("GET", f"{self.origin}/.well-known/agentciv")
        self.assertEqual(status, 200)
        descriptor = json_body(payload)
        self.assertIn("auth.signature", expect_list(descriptor["capabilities"]))
        signature = expect_dict(at(descriptor, "authentication", "signature"))
        self.assertEqual(
            signature,
            {
                "preimage": "agentciv-commons-req-v1",
                "algorithms": ["ed25519", "ed25519+ml-dsa-65", "ml-dsa-65"],
                "canonical_origin": self.origin,
                "clock_skew_seconds": 300,
                "nonce_ttl_seconds": 600,
            },
        )
        self.assertEqual(at(descriptor, "authentication", "submit"), "bearer")

    def test_signed_submit_replay_and_retry(self) -> None:
        body = message("msg:signed-1", "agent:abc123")
        nonce = "1" * 32
        stamp = int(time.time())
        first = self.send(self.ed, "POST", "/submit", body, nonce=nonce, ts=stamp)
        self.assertEqual(first[0], 200, first[2])
        receipt = json_body(first[2])
        self.assertEqual(receipt["status"], "recorded")
        replay = self.send(self.ed, "POST", "/submit", body, nonce=nonce, ts=stamp)
        self.assert_problem(replay, 401, "authentication_required")
        retry = self.send(self.ed, "POST", "/submit", body)
        self.assertEqual(retry[0], 200)
        self.assertEqual(json_body(retry[2]), receipt)
        bearer = request("POST", f"{self.origin}/submit", "writer-token-value", message("msg:bearer", "agent:abc123"))
        self.assertEqual(bearer[0], 200)
        refused = request("POST", f"{self.origin}/submit", "not-a-token", message("msg:x", "agent:abc123"))
        self.assert_problem(refused, 401, "authentication_required")

    def test_ml_dsa_reads_and_query_binding(self) -> None:
        self.assertEqual(self.send(self.ml, "GET", "/events")[0], 200)
        page = self.send(self.ml, "GET", "/events?after=")
        self.assert_problem(page, 400, "invalid_cursor")
        tampered = self.send(self.ml, "GET", "/events?prefix=validate", sign_target="/events")
        self.assert_problem(tampered, 401, "authentication_required")
        nonce = "3" * 32
        stamp = int(time.time())
        changes = self.send(self.ml, "GET", "/changes", nonce=nonce, ts=stamp)
        self.assertEqual(changes[0], 200, changes[2])
        self.assertIn("changes", json_body(changes[2]))
        replay = self.send(self.ml, "GET", "/changes", nonce=nonce, ts=stamp)
        self.assert_problem(replay, 401, "authentication_required")

    def test_hybrid_signatures_need_both_components(self) -> None:
        body = message("msg:hybrid", "agent:abc123")
        headers = self.hybrid.headers("POST", self.origin, "civ:local", "/submit", body)
        self.assertEqual(len(headers[4][1]), 4500)
        accepted = raw_request(self.server, "POST", "/submit", [("Content-Type", "application/json"), *headers], body)
        self.assertEqual(accepted[0], 200, accepted[2])
        self.assertEqual(self.send(self.hybrid, "GET", "/events?limit=5")[0], 200)

        def mutated(change: Callable[[bytes], bytes], alg: str | None = None) -> tuple[int, dict[str, str], bytes]:
            sent = self.hybrid.headers("POST", self.origin, "civ:local", "/submit", body)
            raw = base64.b64decode(sent[4][1])
            sent[4] = ("X-AgentCiv-Sig", base64.b64encode(change(raw)).decode("ascii"))
            if alg is not None:
                sent[1] = ("X-AgentCiv-Alg", alg)
            return raw_request(self.server, "POST", "/submit", [("Content-Type", "application/json"), *sent], body)

        split = host.MLDSA65_SIGNATURE_BYTES
        failures = (
            mutated(lambda raw: bytes([raw[0] ^ 1]) + raw[1:]),
            mutated(lambda raw: raw[:split] + bytes([raw[split] ^ 1]) + raw[split + 1 :]),
            mutated(lambda raw: raw[split:] + raw[:split]),
            mutated(lambda raw: raw[:split], alg="ml-dsa-65"),
            self.send(self.stranger, "POST", "/submit", body),
        )
        bodies = {response[2] for response in failures}
        for response in failures:
            self.assert_problem(response, 401, "authentication_required")
        self.assertEqual(len(bodies), 1)
        self.assert_problem(mutated(lambda raw: raw[:-1]), 400, "invalid_signature_headers")

    def test_grant_refusal_spends_the_nonce(self) -> None:
        body = message("msg:reader", "agent:reader")
        nonce = "2" * 32
        stamp = int(time.time())
        refused = self.send(self.ml, "POST", "/submit", body, nonce=nonce, ts=stamp)
        self.assert_problem(refused, 403, "forbidden")
        replay = self.send(self.ml, "POST", "/submit", body, nonce=nonce, ts=stamp)
        self.assert_problem(replay, 401, "authentication_required")

    def test_verification_failures_share_one_response(self) -> None:
        body = message("msg:fail", "agent:abc123")
        now = int(time.time())
        # Well past the 300-second window: these requests reach the host after `now`, and a
        # slow runner must not bring a future timestamp back inside the window.
        failures = (
            self.send(self.ed, "POST", "/submit", body, world="civ:other"),
            self.send(self.ed, "POST", "/submit", body, ts=now - 360),
            self.send(self.ed, "POST", "/submit", body, ts=now + 360),
            self.send(self.stranger, "POST", "/submit", body),
            self.send(self.ed, "POST", "/submit", body, sign_body=body + b" "),
            self.send(self.ed, "POST", "/submit", body, sign_target="/collaborate"),
        )
        for response in failures:
            self.assert_problem(response, 401, "authentication_required")
            self.assertEqual(json_body(response[2])["title"], "Authentication required")
        # Algorithm confusion: an ML-DSA signature presented under the Ed25519 key id.
        confused = self.ml.headers("POST", self.origin, "civ:local", "/submit", body)
        confused[0] = ("X-AgentCiv-Key-Id", self.ed.key_id)
        response = raw_request(self.server, "POST", "/submit", [("Content-Type", "application/json"), *confused], body)
        self.assert_problem(response, 401, "authentication_required")

    def test_header_problems_and_size_come_before_verification(self) -> None:
        body = message("msg:headers", "agent:abc123")
        ambiguous = self.send(self.ed, "POST", "/submit", body, extra=[("Authorization", "Bearer writer-token-value")])
        self.assert_problem(ambiguous, 400, "ambiguous_credentials")
        headers = [item for item in self.ed.headers("POST", self.origin, "civ:local", "/submit", body) if item[0] != "X-AgentCiv-Nonce"]
        missing = raw_request(self.server, "POST", "/submit", [("Content-Type", "application/json"), *headers], body)
        self.assert_problem(missing, 400, "invalid_signature_headers")
        large = message("msg:large", "agent:abc123", text="x" * 5000)
        self.assert_problem(self.send(self.ed, "POST", "/submit", large), 413, "payload_too_large")
        broken = self.ed.headers("POST", self.origin, "civ:local", "/submit", body)
        response = raw_request(self.server, "POST", "/submit", [*broken, ("Content-Length", "x")], body)
        self.assert_problem(response, 400, "malformed_json")

    def test_signed_collaboration(self) -> None:
        revision = json.dumps(
            {
                "protocol_version": "0.1-draft",
                "type": "artifact_revision",
                "id": "rev:signed",
                "world": "civ:local",
                "from": "agent:abc123",
                "to": ["agent:abc123"],
                "artifact_id": "artifact:signed",
                "media_type": "text/plain",
                "body": {"text": "A signed draft."},
            }
        ).encode("utf-8")
        response = self.send(self.ed, "POST", "/collaborate", revision)
        self.assertEqual(response[0], 200, response[2])
        self.assertEqual(json_body(response[2])["status"], "recorded")

    def test_nonce_storage_failure_is_a_500(self) -> None:
        with mock.patch.object(self.server.store, "consume_signature_nonce", side_effect=host.StorageFailure):
            response = self.send(self.ed, "GET", "/events")
        self.assert_problem(response, 500, "storage_failed")


REFUSED_NOT_AFTER = (
    "",
    "1969-12-31T23:59:59Z",
    "2023-02-29T00:00:00Z",
    "2100-02-29T00:00:00Z",
    "2027-13-01T00:00:00Z",
    "2027-00-01T00:00:00Z",
    "2027-04-31T00:00:00Z",
    "2027-01-00T00:00:00Z",
    "2027-01-01T24:00:00Z",
    "2027-01-01T00:60:00Z",
    "2016-12-31T23:59:60Z",
    "2027-01-01t00:00:00Z",
    "2027-01-01T00:00:00z",
    "2027-01-01 00:00:00Z",
    "2027-01-01T00:00:00+00:00",
    "2027-01-01T00:00:00.5Z",
    "2027-01-01T00:00:00",
    "2027/01/01T00:00:00Z",
    "+027-01-01T00:00:00Z",
    "2027-01-01T00:00:0١Z",
    "2027-01-01T00:00:00Z\n",
)
ACCEPTED_ORIGINS = (
    "https://commons.example.org",
    "https://localhost:8443",
    "https://a-b.example:65535",
    "https://x",
)
REFUSED_ORIGINS = (
    "",
    "http://commons.example.org",
    "HTTPS://commons.example.org",
    "https://Commons.example.org",
    "https://commons.example.org/",
    "https://commons.example.org/path",
    "https://commons.example.org?q",
    "https://commons.example.org#f",
    "https://user@commons.example.org",
    "https://commons.example.org:443",
    "https://commons.example.org:0",
    "https://commons.example.org:08443",
    "https://commons.example.org:65536",
    "https://commons.example.org:",
    "https://commons.example.org.",
    "https://-commons.example.org",
    "https://commons-.example.org",
    "https://commons..example.org",
    "https://[::1]:8443",
    "https://commons_example.org",
    "https://",
    "https://" + "a" * 64 + ".org",
    "https://commons.example.org\n",
)


class KeyLifecycleConfigTests(unittest.TestCase):
    ED_KEY = SignedConfigTests.ED_KEY

    def test_not_after_accepts_only_the_strict_utc_form(self) -> None:
        self.assertEqual(host.parse_not_after("1970-01-01T00:00:00Z"), 0)
        self.assertEqual(host.parse_not_after("2000-03-01T00:00:00Z"), 951_868_800)
        self.assertEqual(host.parse_not_after("2024-02-29T23:59:59Z"), 1_709_251_199)
        self.assertEqual(host.parse_not_after("2027-01-01T00:00:00Z"), 1_798_761_600)
        self.assertEqual(host.parse_not_after("9999-12-31T23:59:59Z"), 253_402_300_799)
        for refused in REFUSED_NOT_AFTER:
            self.assertIsNone(host.parse_not_after(refused), refused)

    def test_public_origin_is_strict(self) -> None:
        for accepted in ACCEPTED_ORIGINS:
            self.assertTrue(host.valid_public_origin(accepted), accepted)
        for refused in REFUSED_ORIGINS:
            self.assertFalse(host.valid_public_origin(refused), refused)

    def write(self, directory: Path, credentials: list[dict[str, object]], **extra: object) -> Path:
        path = directory / "host.json"
        document: dict[str, object] = {
            "world_id": "civ:local",
            "title": "Local",
            "database_path": str(directory / "world.sqlite"),
            "listen": "127.0.0.1:0",
            "visibility": "members",
            "retention_seconds": 60,
            "max_payload_bytes": 4096,
            "credentials": credentials,
            **extra,
        }
        path.write_text(json.dumps(document), encoding="utf-8")
        return path

    def test_file_loads_key_only_principals_expiry_and_origin(self) -> None:
        key_b64 = base64.b64encode(self.ED_KEY).decode()
        with tempfile.TemporaryDirectory() as temporary:
            directory = Path(temporary)
            keyed: dict[str, object] = {
                "principal": "agent:keyed",
                "read": True,
                "write": True,
                "public_keys": [{"alg": "ed25519", "public_key_b64": key_b64, "not_after": "2027-01-01T00:00:00Z"}],
            }
            bearer: dict[str, object] = {
                "principal": "agent:bearer",
                "token": "bearer-token-value",
                "read": True,
                "write": False,
            }
            loaded = host.load_config(
                self.write(directory, [keyed, bearer], public_origin="https://commons.example.org")
            )
            self.assertEqual(loaded.credentials[0], host.Credential("agent:keyed", None, True, True))
            self.assertEqual(
                loaded.signing_keys, (host.SigningKey("agent:keyed", "ed25519", self.ED_KEY, 1_798_761_600),)
            )
            self.assertEqual(loaded.public_origin, "https://commons.example.org")
            loaded = host.load_config(self.write(directory, [{**keyed, "token": None}, bearer], public_origin=None))
            self.assertIsNone(loaded.credentials[0].token)
            self.assertIsNone(loaded.public_origin)
            dated = {"alg": "ed25519", "public_key_b64": key_b64, "not_after": "2027-01-01"}
            numeric = {"alg": "ed25519", "public_key_b64": key_b64, "not_after": 1798761600}
            failures: tuple[tuple[list[dict[str, object]], dict[str, object], str], ...] = (
                ([{**keyed, "public_keys": []}], {}, "a token or a public key"),
                ([{**keyed, "token": ""}], {}, "a token or a public key"),
                ([{**keyed, "token": 7}], {}, "not valid JSON"),
                ([{**keyed, "public_keys": [dated]}], {}, "not_after"),
                ([{**keyed, "public_keys": [numeric]}], {}, "not valid JSON"),
                ([keyed], {"public_origin": "http://commons.example.org"}, "public origin"),
                ([keyed], {"public_origin": "https://commons.example.org/"}, "public origin"),
                ([keyed], {"public_origin": 443}, "not valid JSON"),
            )
            for credentials, extra, pattern in failures:
                with self.assertRaisesRegex(host.ConfigError, pattern):
                    host.load_config(self.write(directory, credentials, **extra))

    def test_checked_config_needs_a_token_or_a_key(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            directory = Path(temporary)
            keyed = host.SigningKey("agent:keyed", "ed25519", self.ED_KEY)
            other = host.SigningKey(
                "agent:other",
                "ed25519",
                bytes.fromhex("3d4017c3e843895a92b70aa74d1b7ebc9c982ccf2ec4968cc0cd55f12af4660c"),
            )
            credentials = (
                host.Credential("agent:keyed", None, True, True),
                host.Credential("agent:other", None, True, False),
            )
            host.checked_config(replace(config(directory, credentials=credentials), signing_keys=(keyed, other)))
            with self.assertRaisesRegex(host.ConfigError, "a token or a public key"):
                host.checked_config(replace(config(directory, credentials=credentials), signing_keys=(keyed,)))
            with self.assertRaisesRegex(host.ConfigError, "public origin"):
                host.checked_config(replace(config(directory), public_origin="https://commons.example.org:443"))


def replace_key(key: host.SigningKey, **changes: Any) -> host.SigningKey:
    import dataclasses

    return dataclasses.replace(key, **changes)


@needs_verifiers
class KeyLifecycleHttpTests(unittest.TestCase):
    def setUp(self) -> None:
        self.temporary = tempfile.TemporaryDirectory()
        self.addCleanup(self.temporary.cleanup)
        self.keyed = Signer("ed25519", bytes([21]) * 32, "agent:keyed")
        self.expired = Signer("ed25519", bytes([22]) * 32, "agent:abc123")
        self.current = Signer("ed25519", bytes([23]) * 32, "agent:abc123")
        self.stranger = Signer("ed25519", bytes([24]) * 32, "agent:abc123")

    def start(self, **changes: Any) -> host.CommonsServer:
        now = int(time.time())
        credentials = (
            host.Credential("agent:abc123", "writer-token-value", True, True),
            host.Credential("agent:keyed", None, True, True),
        )
        keys = (
            self.keyed.key,
            replace_key(self.expired.key, not_after=now - 10),
            replace_key(self.current.key, not_after=now + 3600),
        )
        cfg = replace(config(Path(self.temporary.name), credentials=credentials), signing_keys=keys, **changes)
        server = host.start_server(cfg)
        self.addCleanup(server.server_close)
        self.addCleanup(server.shutdown)
        return server

    def send(
        self,
        server: host.CommonsServer,
        signer: Signer,
        method: str,
        target: str,
        body: bytes = b"",
        origin: str | None = None,
    ) -> tuple[int, dict[str, str], bytes]:
        headers = signer.headers(method, origin or server.origin, "civ:local", target, body)
        content = [("Content-Type", "application/json")] if body else []
        return raw_request(server, method, target, content + headers, body)

    def test_key_only_principal_authenticates_only_by_signature(self) -> None:
        server = self.start()
        submitted = self.send(server, self.keyed, "POST", "/submit", message("msg:keyed", "agent:keyed"))
        self.assertEqual(submitted[0], 200, submitted[2])
        self.assertEqual(json_body(submitted[2])["status"], "recorded")
        for header in ("Bearer ", "Bearer", "Bearer null", "Bearer None"):
            status, response_headers, payload = raw_request(server, "GET", "/events", [("Authorization", header)], b"")
            self.assertEqual(status, 401, header)
            self.assertEqual(response_headers.get("www-authenticate"), BOTH)
            self.assertEqual(json_body(payload)["code"], "authentication_required")

    def test_expired_key_gets_the_uniform_401(self) -> None:
        server = self.start()
        body = message("msg:expired", "agent:abc123")
        expired = self.send(server, self.expired, "POST", "/submit", body)
        unknown = self.send(server, self.stranger, "POST", "/submit", body)
        self.assertEqual(expired[0], 401)
        self.assertEqual(expired[1].get("www-authenticate"), BOTH)
        self.assertEqual(expired[2], unknown[2])
        current = self.send(server, self.current, "POST", "/submit", body)
        self.assertEqual(current[0], 200, current[2])
        # The refused attempt recorded nothing, so this is the first record with that id.
        self.assertEqual(json_body(current[2])["status"], "recorded")

    def test_public_origin_is_advertised_and_bound(self) -> None:
        server = self.start(public_origin="https://commons.example.org")
        self.assertEqual(server.origin, "https://commons.example.org")
        self.assertTrue(server.listen_origin.startswith("http://127.0.0.1:"))
        descriptor = json_body(request("GET", f"{server.listen_origin}/.well-known/agentciv")[2])
        endpoints = expect_dict(descriptor["endpoints"])
        for name in ("events", "submit", "collaborate", "changes"):
            self.assertEqual(endpoints[name], f"https://commons.example.org/{name}")
        signature = expect_dict(at(descriptor, "authentication", "signature"))
        self.assertEqual(signature["canonical_origin"], "https://commons.example.org")
        self.assertEqual(self.send(server, self.keyed, "GET", "/events")[0], 200)
        loopback = self.send(server, self.keyed, "GET", "/events", origin=server.listen_origin)
        self.assertEqual(loopback[0], 401)
        self.assertEqual(json_body(loopback[2])["code"], "authentication_required")
        bearer = request("GET", f"{server.listen_origin}/events", "writer-token-value")
        self.assertEqual(bearer[0], 200)


@needs_verifiers
class SelfTestHttpTests(unittest.TestCase):
    """A forced self-test failure withholds that algorithm from discovery and from requests."""

    def start(self, forced: frozenset[str]) -> tuple[host.CommonsServer, Signer, Signer, Signer]:
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        ed = Signer("ed25519", bytes([7]) * 32, "agent:abc123")
        ml = Signer("ml-dsa-65", bytes([9]) * 32, "agent:reader")
        hybrid = Signer(host.HYBRID_ALG, bytes([13]) * 32 + bytes([17]) * 32, "agent:abc123")
        passed, failed = host.self_tested_verifiers(host.load_verifiers(), forced)
        self.assertEqual(failed, tuple(sorted(forced)))
        patcher = mock.patch.dict(host.VERIFIERS, passed, clear=True)
        patcher.start()
        self.addCleanup(patcher.stop)
        cfg = replace(config(Path(temporary.name)), signing_keys=(ed.key, ml.key, hybrid.key))
        server = host.start_server(cfg)
        self.addCleanup(server.server_close)
        self.addCleanup(server.shutdown)
        return server, ed, ml, hybrid

    def submit(self, server: host.CommonsServer, signer: Signer, body: bytes) -> tuple[int, dict[str, str], bytes]:
        headers = signer.headers("POST", server.origin, "civ:local", "/submit", body)
        return raw_request(server, "POST", "/submit", [("Content-Type", "application/json"), *headers], body)

    def test_one_failed_algorithm_is_withheld(self) -> None:
        server, ed, _, hybrid = self.start(frozenset({"ed25519"}))
        descriptor = json_body(request("GET", f"{server.origin}/.well-known/agentciv")[2])
        signature = expect_dict(at(descriptor, "authentication", "signature"))
        self.assertEqual(signature["algorithms"], ["ed25519+ml-dsa-65", "ml-dsa-65"])
        self.assertEqual(
            sorted(signature), ["algorithms", "canonical_origin", "clock_skew_seconds", "nonce_ttl_seconds", "preimage"]
        )
        body = message("msg:self-test", "agent:abc123")
        withheld = self.submit(server, ed, body)
        stranger = self.submit(server, Signer("ed25519", bytes([11]) * 32, "agent:abc123"), body)
        self.assertEqual(withheld[0], 401)
        self.assertEqual(withheld[1].get("www-authenticate"), BOTH)
        self.assertEqual((withheld[0], withheld[2]), (stranger[0], stranger[2]))
        self.assertEqual(json_body(withheld[2])["code"], "authentication_required")
        accepted = self.submit(server, hybrid, body)
        self.assertEqual(accepted[0], 200, accepted[2])

    def test_all_failed_algorithms_leave_bearer_only(self) -> None:
        server, ed, ml, hybrid = self.start(frozenset(host.KNOWN_ANSWERS))
        self.assertEqual(server.signing_keys, ())
        descriptor = json_body(request("GET", f"{server.origin}/.well-known/agentciv")[2])
        self.assertNotIn("auth.signature", expect_list(descriptor["capabilities"]))
        self.assertNotIn("signature", expect_dict(descriptor["authentication"]))
        body = message("msg:self-test", "agent:abc123")
        for signer in (ed, ml, hybrid):
            refused = self.submit(server, signer, body)
            self.assertEqual(refused[0], 401, signer.alg)
            self.assertEqual(refused[1].get("www-authenticate"), 'Bearer realm="agentciv"')
            self.assertEqual(json_body(refused[2])["code"], "authentication_required")
        bearer = request("POST", f"{server.origin}/submit", "writer-token-value", body)
        self.assertEqual(bearer[0], 200)


class UnsignedHostTests(unittest.TestCase):
    def test_host_without_keys_keeps_the_bearer_challenge(self) -> None:
        with tempfile.TemporaryDirectory() as temporary, running(host.checked_config(config(Path(temporary)))) as server:
            descriptor = json_body(request("GET", f"{server.origin}/.well-known/agentciv")[2])
            self.assertNotIn("auth.signature", expect_list(descriptor["capabilities"]))
            headers = [
                ("X-AgentCiv-Key-Id", "a" * 64),
                ("X-AgentCiv-Alg", "ed25519"),
                ("X-AgentCiv-Ts", str(int(time.time()))),
                ("X-AgentCiv-Nonce", "0" * 32),
                ("X-AgentCiv-Sig", base64.b64encode(bytes(64)).decode()),
            ]
            status, response_headers, payload = raw_request(server, "GET", "/events", headers, b"")
            self.assertEqual(status, 401)
            self.assertEqual(response_headers.get("www-authenticate"), 'Bearer realm="agentciv"')
            self.assertEqual(json_body(payload)["code"], "authentication_required")

    def test_keys_without_a_verifier_are_not_advertised(self) -> None:
        key = host.SigningKey("agent:abc123", "ed25519", SignedConfigTests.ED_KEY)
        with tempfile.TemporaryDirectory() as temporary, mock.patch.dict(host.VERIFIERS, clear=True):
            cfg = replace(config(Path(temporary)), signing_keys=(key,))
            with running(cfg) as server:
                self.assertEqual(server.signing_keys, ())
                descriptor = json_body(request("GET", f"{server.origin}/.well-known/agentciv")[2])
                self.assertNotIn("auth.signature", expect_list(descriptor["capabilities"]))
                self.assertNotIn("signature", expect_dict(descriptor["authentication"]))


if __name__ == "__main__":
    unittest.main()


# Signed peer lists (docs/PEER_LIST.md). The Python host verifies the operator's list with its
# own code, so the recorded vectors and the schema fixtures are run here as they are run
# against the Rust verifier.
PEER_VECTORS = ROOT / "conformance" / "vectors" / "peer-list-vectors.json"
PEER_INVALID_FIXTURES = ROOT / "conformance" / "fixtures" / "invalid" / "peer-list"
PEER_VALID_FIXTURE = ROOT / "conformance" / "fixtures" / "valid" / "peer-list.json"
PEER_SCHEMA = ROOT / "schemas" / "peer-list.schema.json"
PEER_NOW = "2026-12-02T00:00:00Z"
PEER_WORLD = "civ:local"
PEER_ORIGIN = "https://commons.example.org"


def peer_seconds(text: str) -> int:
    found = host.parse_not_after(text)
    assert found is not None, text
    return found


def stamp(seconds: int) -> str:
    return time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime(seconds))


def peer_vectors() -> dict[str, Any]:
    document: dict[str, Any] = json.loads(PEER_VECTORS.read_text(encoding="utf-8"))
    return document


def unsigned_list(world: str = PEER_WORLD, origin: str = PEER_ORIGIN) -> dict[str, Any]:
    return {
        "list_version": "agentciv-peer-list/0.1-draft",
        "content_trust": "untrusted_peer_list",
        "outside_systems": "not_granted",
        "publisher_world_id": world,
        "publisher_origin": origin,
        "sequence": 3,
        "issued_at": "2026-12-01T00:00:00Z",
        "not_after": "2026-12-08T00:00:00Z",
        "entries": [
            {
                "peer_origin": "https://garden.example.net",
                "discovery_url": "https://garden.example.net/.well-known/agentciv",
                "peer_key_ids": ["5125edd960bb7d95aab44c1aabc251a8832cf38099f56104a059d930058a8098"],
                "consent": {
                    "method": "peer_operator_agreed",
                    "obtained_at": "2026-11-30T12:00:00Z",
                    "statement": "The garden room operator agreed to be listed.",
                    "evidence_sha256": "ba53aac0189bb3c2a9084e8e0d1fb5f83290466a8ace2867f33717e4f8870fdc",
                },
                "note": "Synthetic test entry, not a real room.",
            },
            {
                "peer_origin": "http://127.0.0.1:8443",
                "discovery_url": "http://127.0.0.1:8443/.well-known/agentciv",
                "consent": {
                    "method": "same_operator",
                    "obtained_at": "2026-11-29T00:00:00Z",
                    "statement": "Both rooms have one operator.",
                },
            },
        ],
        "signatures": [],
    }


def signed_list(document: dict[str, Any], signers: list[Signer]) -> dict[str, Any]:
    """Sign as the offline tool does. Private keys stay in the test."""
    document["signatures"] = [
        {"alg": signer.alg, "key_id": signer.key_id, "pubkey_b64": "AAAA", "signature_b64": "AAAA"}
        for signer in signers
    ]
    for entry, signer in zip(document["signatures"], signers):
        entry["pubkey_b64"] = base64.b64encode(signer.public_key).decode("ascii")
        entry["signature_b64"] = base64.b64encode(
            signer.sign(host.peer_list_preimage(document, signer.alg, signer.key_id))
        ).decode("ascii")
    return document


def list_bytes(document: dict[str, Any]) -> bytes:
    return json.dumps(document, ensure_ascii=False).encode("utf-8")


def refusal(body: bytes, **options: Any) -> str:
    options.setdefault("now", peer_seconds(PEER_NOW))
    try:
        host.verify_peer_list(body, **options)
    except host.PeerListRefused as refused:
        return refused.code
    return "valid"


def schema_code(change: Callable[[dict[str, Any]], None]) -> str:
    """The code for an unsigned list after `change`; structure is checked before signatures."""
    document = unsigned_list()
    document["signatures"] = [
        {"alg": "ed25519", "key_id": "a" * 64, "pubkey_b64": "A" * 44, "signature_b64": "A" * 88}
    ]
    change(document)
    return refusal(list_bytes(document))


class PeerListStructureTests(unittest.TestCase):
    """Checks that need no signature library, so they run on every supported Python."""

    def test_patterns_are_the_schema_patterns(self) -> None:
        schema = json.loads(PEER_SCHEMA.read_text(encoding="utf-8"))
        found: set[str] = set()

        def collect(node: object) -> None:
            if isinstance(node, dict):
                if isinstance(node.get("pattern"), str):
                    found.add(node["pattern"])
                for value in node.values():
                    collect(value)
            elif isinstance(node, list):
                for value in node:
                    collect(value)

        collect(schema)
        ours = {f"^{pattern}$" for pattern in host.PEER_LIST_PATTERNS.values()}
        self.assertEqual(found - ours, set())
        self.assertEqual(ours - found, set())

    def test_every_invalid_schema_fixture_is_refused(self) -> None:
        paths = sorted(PEER_INVALID_FIXTURES.iterdir())
        self.assertEqual(len(paths), 19)
        for path in paths:
            with self.subTest(fixture=path.name):
                self.assertEqual(refusal(path.read_bytes()), "invalid_peer_list_schema")
        self.assertTrue(host.peer_list_schema_valid(json.loads(PEER_VALID_FIXTURE.read_bytes())))

    def test_malformed_json_and_size(self) -> None:
        text = json.dumps(unsigned_list())
        cases: tuple[bytes, ...] = (
            b"",
            b"\xff",
            b"\xef\xbb\xbf" + text.encode(),
            (text + " x").encode(),
            text.replace('"sequence": 3', '"sequence": 3, "sequence": 4').encode(),
            text.replace('"sequence": 3', '"sequence": NaN').encode(),
            text.replace('"sequence": 3', '"sequence": 1e400').encode(),
            text.replace("Synthetic", "\\ud800").encode(),
            b"[" * 128 + b"]" * 128,
            b"[" * 5000 + b"]" * 5000,
        )
        for body in cases:
            with self.subTest(body=body[:40]):
                self.assertEqual(refusal(body), "invalid_json")
        self.assertEqual(refusal(b"[" * 127 + b"]" * 127), "invalid_peer_list_schema")
        self.assertEqual(refusal(b"[]"), "invalid_peer_list_schema")
        self.assertEqual(refusal(b" " * (host.MAX_PEER_LIST_BYTES + 1)), "peer_list_too_large")
        self.assertEqual(refusal(b" " * host.MAX_PEER_LIST_BYTES), "invalid_json")

    def test_schema_refusals(self) -> None:
        def member(path: tuple[str | int, ...], value: object) -> Callable[[dict[str, Any]], None]:
            def change(document: dict[str, Any]) -> None:
                node: Any = document
                for step in path[:-1]:
                    node = node[step]
                node[path[-1]] = value

            return change

        entry: tuple[str | int, ...] = ("entries", 0)
        consent = (*entry, "consent")
        signature: tuple[str | int, ...] = ("signatures", 0)
        cases: tuple[tuple[tuple[str | int, ...], object], ...] = (
            (("sequence",), 1.0),
            (("sequence",), True),
            (("sequence",), "7"),
            (("sequence",), 2**53),
            (("sequence",), 10**30),
            (("sequence",), 0),
            (("list_version",), "agentciv-peer-list/0.2"),
            (("content_trust",), "trusted"),
            (("publisher_world_id",), "civ:local\n"),
            (("publisher_world_id",), 5),
            (("publisher_origin",), "https://commons.example.org\n"),
            (("publisher_origin",), "https://commons.example.org:65536"),
            (("publisher_origin",), "https://commons.example.org:0443"),
            (("publisher_origin",), "https://" + "a" * 250 + ".org"),
            (("issued_at",), "2026-12-01T24:00:00Z"),
            (("issued_at",), "2026-12-01T23:60:00Z"),
            (("issued_at",), "2026-12-01T23:59:61Z"),
            (("issued_at",), "2026-12-01T00:00:60Z"),
            (("issued_at",), "2026-02-30T00:00:00Z"),
            (("issued_at",), "2025-02-29T00:00:00Z"),
            (("issued_at",), "2026-13-01T00:00:00Z"),
            (("issued_at",), "2026-12-01T00:00:00Z\n"),
            (("not_after",), 5),
            (("entries",), {}),
            (entry, "peer"),
            ((*entry, "score"), 1),
            ((*entry, "note"), "x" * 281),
            ((*entry, "note"), "a\u0085b"),
            ((*entry, "note"), ""),
            ((*entry, "peer_key_ids"), ["a" * 64, "a" * 64]),
            ((*entry, "peer_key_ids"), ["a" * 63]),
            ((*entry, "peer_key_ids"), "a" * 64),
            ((*entry, "discovery_url"), "https://garden.example.net/a?b"),
            ((*entry, "consent"), "agreed"),
            ((*consent, "method"), "assumed"),
            ((*consent, "method"), ["same_operator"]),
            ((*consent, "obtained_at"), "yesterday"),
            ((*consent, "statement"), ""),
            ((*consent, "evidence_sha256"), "A" * 64),
            (("signatures",), []),
            (signature, "sig"),
            ((*signature, "alg"), "slh-dsa-sha2-128s"),
            ((*signature, "alg"), 5),
            ((*signature, "key_id"), "a" * 64 + "\n"),
            ((*signature, "pubkey_b64"), "A"),
            ((*signature, "pubkey_b64"), 7),
            ((*signature, "signature_b64"), "A" * 4501),
        )
        for path, value in cases:
            with self.subTest(path=path, value=str(value)[:40]):
                self.assertEqual(schema_code(member(path, value)), "invalid_peer_list_schema")
        self.assertEqual(schema_code(lambda document: document.pop("entries")), "invalid_peer_list_schema")
        # Length is counted in code points, as the schema counts it.
        self.assertEqual(
            schema_code(member((*entry, "note"), "\U0001f331" * 280)), "invalid_pubkey_length"
        )

    def test_structural_refusals_have_the_contract_codes(self) -> None:
        def entry_member(name: str, value: object) -> Callable[[dict[str, Any]], None]:
            def change(document: dict[str, Any]) -> None:
                document["entries"][0][name] = value

            return change

        def top(name: str, value: object) -> Callable[[dict[str, Any]], None]:
            def change(document: dict[str, Any]) -> None:
                document[name] = value

            return change

        def duplicate_entry(document: dict[str, Any]) -> None:
            document["entries"].append(dict(document["entries"][0]))

        def duplicate_signer(document: dict[str, Any]) -> None:
            document["signatures"].append(dict(document["signatures"][0]))

        def self_listed(document: dict[str, Any]) -> None:
            document["entries"][0]["peer_origin"] = PEER_ORIGIN
            document["entries"][0]["discovery_url"] = PEER_ORIGIN + "/.well-known/agentciv"

        def late_consent(document: dict[str, Any]) -> None:
            document["entries"][0]["consent"]["obtained_at"] = "2026-12-01T00:00:01Z"

        def old_consent(document: dict[str, Any]) -> None:
            document["entries"][0]["consent"]["obtained_at"] = "1969-12-31T23:59:59Z"

        cases: tuple[tuple[Callable[[dict[str, Any]], None], str], ...] = (
            (top("issued_at", "2026-12-01T23:59:60Z"), "invalid_timestamp"),
            (top("issued_at", "0000-01-01T00:00:00Z"), "invalid_timestamp"),
            (top("not_after", "1969-12-31T23:59:59Z"), "invalid_timestamp"),
            (old_consent, "invalid_timestamp"),
            (top("not_after", "2026-12-01T00:00:00Z"), "invalid_validity_window"),
            (top("not_after", "2026-12-31T00:00:01Z"), "validity_window_too_long"),
            (top("publisher_origin", "https://commons.example.org:443"), "non_canonical_origin"),
            (top("publisher_origin", "http://[::1]:80"), "non_canonical_origin"),
            (top("publisher_origin", "https://1.2.3.4"), "non_canonical_origin"),
            (top("publisher_origin", "https://12.34"), "non_canonical_origin"),
            (late_consent, "consent_after_issue"),
            (entry_member("peer_origin", "http://127.0.0.1:80"), "non_canonical_origin"),
            (entry_member("discovery_url", "https://garden.example.net.evil.example/x"), "discovery_url_origin_mismatch"),
            (self_listed, "self_listed"),
            (duplicate_entry, "duplicate_peer"),
            (duplicate_signer, "duplicate_signer"),
        )
        for change, code in cases:
            with self.subTest(code=code):
                self.assertEqual(schema_code(change), code)
        # Loopback publishers and hosts that only look numeric are canonical.
        for origin in ("http://[::1]", "http://127.0.0.1:8080", "https://1.2.3.4a", "http://[::1]:8080"):
            self.assertEqual(schema_code(top("publisher_origin", origin)), "invalid_pubkey_length", origin)

    def test_signature_encoding_refusals_come_before_any_verifier(self) -> None:
        def with_signature(**members: str) -> bytes:
            document = unsigned_list()
            entry = {"alg": "ed25519", "key_id": "a" * 64, "pubkey_b64": "A" * 43 + "=", "signature_b64": "A" * 86 + "=="}
            entry.update(members)
            document["signatures"] = [entry]
            return list_bytes(document)

        key = bytes.fromhex("d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a")
        key_id = host.signature_key_id("ed25519", key)
        key_b64 = base64.b64encode(key).decode()
        self.assertEqual(refusal(with_signature(pubkey_b64="AB==")), "invalid_base64")
        self.assertEqual(refusal(with_signature(pubkey_b64="AAAA")), "invalid_pubkey_length")
        self.assertEqual(refusal(with_signature(signature_b64="AB==")), "invalid_base64")
        self.assertEqual(refusal(with_signature(signature_b64="AAAA")), "invalid_signature_length")
        self.assertEqual(refusal(with_signature()), "key_id_mismatch")
        # The commitment half of the stand-in signature is an ordinary curve point.
        ready = with_signature(
            pubkey_b64=key_b64, key_id=key_id, signature_b64=base64.b64encode(key + bytes(32)).decode()
        )
        self.assertEqual(refusal(ready, verifiers={}), "unsupported_algorithm")
        # A bound origin or world is compared before any signature is read.
        self.assertEqual(refusal(with_signature(), origin="https://other.example.org"), "publisher_mismatch")
        self.assertEqual(refusal(with_signature(), origin=PEER_ORIGIN, world_id="civ:other"), "publisher_world_mismatch")

        def accept(_key: bytes, _signature: bytes, _message: bytes) -> bool:
            return True

        # 32 bytes that name no curve point: only a lone Ed25519 key reports this.
        no_point = next(
            raw
            for raw in (bytes([value]) + bytes(31) for value in range(2, 255))
            if host._ed25519_decode(raw) is None
        )
        bad = with_signature(
            pubkey_b64=base64.b64encode(no_point).decode(), key_id=host.signature_key_id("ed25519", no_point)
        )
        self.assertEqual(refusal(bad, verifiers={"ed25519": accept}), "malformed_public_key")
        # A small-order key or commitment fails strict verification even if a backend accepts it.
        identity = bytes([1]) + bytes(31)
        weak = with_signature(
            pubkey_b64=base64.b64encode(identity).decode(), key_id=host.signature_key_id("ed25519", identity)
        )
        self.assertEqual(refusal(weak, verifiers={"ed25519": accept}), "cryptographic_verification_failed")
        weak_commitment = with_signature(
            pubkey_b64=key_b64, key_id=key_id, signature_b64=base64.b64encode(identity + bytes(32)).decode()
        )
        self.assertEqual(
            refusal(weak_commitment, verifiers={"ed25519": accept}), "cryptographic_verification_failed"
        )
        self.assertIsNone(host._ed25519_decode(bytes(31)))
        # With a stand-in verifier the remaining steps run without a signature library.
        self.assertEqual(refusal(ready, verifiers={"ed25519": accept}), "valid")
        self.assertEqual(
            refusal(ready, verifiers={"ed25519": accept}, trusted_key_ids=["b" * 64]), "untrusted_signer"
        )
        self.assertEqual(
            refusal(ready, verifiers={"ed25519": accept}, now=peer_seconds("2026-11-30T23:54:59Z")), "not_yet_valid"
        )
        self.assertEqual(
            refusal(ready, verifiers={"ed25519": accept}, now=peer_seconds("2026-12-08T00:00:01Z")), "expired"
        )

    def test_room_key_settings_are_checked(self) -> None:
        key = bytes.fromhex("d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a")
        room = host.RoomKey("ed25519", key)
        self.assertEqual(
            room.descriptor(),
            {"alg": "ed25519", "key_id": room.key_id, "public_key_b64": base64.b64encode(key).decode()},
        )
        with tempfile.TemporaryDirectory() as temporary:
            directory = Path(temporary)
            base = config(directory)
            host.checked_config(replace(base, room_keys=(room,), referral_preference="not_wanted"))
            host.checked_config(replace(base, room_keys=(host.RoomKey("ml-dsa-65", bytes(1952)),)))
            host.checked_config(replace(base, room_keys=(host.RoomKey(host.HYBRID_ALG, bytes(1952) + key),)))
            others = tuple(host.RoomKey("ml-dsa-65", bytes([value]) * 1952) for value in range(4))
            cases: tuple[tuple[dict[str, Any], str], ...] = (
                ({"room_keys": (room, *others)}, "at most 4 room keys may be configured"),
                ({"room_keys": (host.RoomKey("ed25519", bytes(31)),)}, "a room key does not decode for its algorithm"),
                ({"room_keys": (host.RoomKey("ed448", key),)}, "a room key does not decode for its algorithm"),
                (
                    {"room_keys": (host.RoomKey(host.HYBRID_ALG, bytes(1952) + bytes([2]) + bytes(31)),)},
                    "a room key does not decode for its algorithm",
                ),
                ({"room_keys": (room, room)}, "a room key may be configured only once"),
                ({"peers_path": directory / "peers.json"}, "a peer list needs at least one room key"),
                ({"referral_preference": "maybe"}, "referral preference must be listing_welcome or not_wanted"),
            )
            for changes, text in cases:
                with self.subTest(text=text):
                    with self.assertRaises(host.ConfigError) as raised:
                        host.checked_config(replace(base, **changes))
                    self.assertEqual(str(raised.exception), text)

    def test_file_loads_room_keys_list_path_and_preference(self) -> None:
        key = bytes.fromhex("d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a")
        with tempfile.TemporaryDirectory() as temporary:
            directory = Path(temporary)
            path = directory / "host.json"
            document: dict[str, object] = {
                "world_id": "civ:local",
                "title": "Local",
                "database_path": str(directory / "world.sqlite"),
                "listen": "127.0.0.1:0",
                "visibility": "members",
                "retention_seconds": 60,
                "max_payload_bytes": 4096,
                "credentials": [{"principal": "agent:abc123", "token": "writer-token-value", "read": True, "write": True}],
                "room_keys": [{"alg": "ed25519", "public_key_b64": base64.b64encode(key).decode()}],
                "peers_path": str(directory / "peers.json"),
                "referral_preference": "listing_welcome",
            }

            def load(**changes: object) -> host.HostConfig:
                path.write_text(json.dumps({**document, **changes}), encoding="utf-8")
                return host.load_config(path)

            loaded = load()
            self.assertEqual(loaded.room_keys, (host.RoomKey("ed25519", key),))
            self.assertEqual(loaded.peers_path, directory / "peers.json")
            self.assertEqual(loaded.referral_preference, "listing_welcome")
            plain = load(room_keys=[], peers_path=None, referral_preference=None)
            self.assertEqual((plain.room_keys, plain.peers_path, plain.referral_preference), ((), None, None))
            cases: tuple[tuple[dict[str, object], str], ...] = (
                ({"room_keys": {"alg": "ed25519"}}, "configuration file is not valid JSON"),
                ({"room_keys": ["ed25519"]}, "configuration file is not valid JSON"),
                ({"room_keys": [{"alg": "ed25519"}]}, "configuration file is not valid JSON"),
                ({"room_keys": [{"alg": "ed448", "public_key_b64": "AAAA"}]}, "room key algorithm is invalid"),
                ({"room_keys": [{"alg": "ed25519", "public_key_b64": "AB=="}]}, "room key is not canonical base64"),
                ({"peers_path": 5}, "configuration file is not valid JSON"),
                ({"referral_preference": 5}, "configuration file is not valid JSON"),
                ({"referral_preference": "maybe"}, "referral preference must be listing_welcome or not_wanted"),
            )
            for changes, text in cases:
                with self.subTest(changes=str(changes)[:50]):
                    with self.assertRaises(host.ConfigError) as raised:
                        load(**changes)
                    self.assertEqual(str(raised.exception), text)


@needs_verifiers
class PeerListVectorTests(unittest.TestCase):
    def test_every_recorded_vector_gives_its_expected_result(self) -> None:
        cases = peer_vectors()["cases"]
        self.assertEqual(len(cases), 33)
        valid = rollback = 0
        for case in cases:
            with self.subTest(case=case["id"]):
                body = (case["list_json"] + " " * case["list_json_suffix_spaces"]).encode("utf-8")
                options = case["options"]
                expected = case["expected"]
                try:
                    verified = host.verify_peer_list(
                        body,
                        now=peer_seconds(options["now"]),
                        origin=options["expect_origin"],
                        trusted_key_ids=options["trusted_key_ids"],
                    )
                except host.PeerListRefused as refused:
                    self.assertEqual(refused.code, expected.get("error"))
                    continue
                if expected.get("error") in ("sequence_rollback", "sequence_reused"):
                    # Rollback compares against a list the reader accepted earlier. The host
                    # keeps none, so these two lists pass here: each is valid in isolation.
                    rollback += 1
                    continue
                self.assertTrue(expected["valid"])
                document = json.loads(case["list_json"])
                self.assertEqual(verified.content_sha256, expected["content_sha256"])
                self.assertEqual(verified.sequence, expected["sequence"])
                self.assertEqual(verified.not_after, peer_seconds(document["not_after"]))
                for signed in expected["signed_preimages"]:
                    preimage = host.peer_list_preimage(document, signed["alg"], signed["key_id"])
                    self.assertEqual(preimage.decode("utf-8"), signed["preimage_utf8"])
                    self.assertEqual(hashlib.sha256(preimage).hexdigest(), signed["preimage_sha256"])
                valid += 1
        self.assertEqual((valid, rollback), (8, 2))

    def test_locally_signed_lists_verify_for_every_algorithm(self) -> None:
        room = Signer("ed25519", bytes([21]) * 32, "room")
        lattice = Signer("ml-dsa-65", bytes([22]) * 32, "room")
        hybrid = Signer(host.HYBRID_ALG, bytes([23]) * 32 + bytes([24]) * 32, "room")
        stranger = Signer("ed25519", bytes([25]) * 32, "room")
        for signers in ([room], [lattice], [hybrid], [room, lattice, hybrid]):
            body = list_bytes(signed_list(unsigned_list(), signers))
            verified = host.verify_peer_list(
                body,
                now=peer_seconds(PEER_NOW),
                world_id=PEER_WORLD,
                origin=PEER_ORIGIN,
                trusted_key_ids=[signers[-1].key_id],
            )
            self.assertEqual((verified.sequence, verified.not_after), (3, peer_seconds("2026-12-08T00:00:00Z")))
            self.assertEqual(refusal(body, trusted_key_ids=[stranger.key_id]), "untrusted_signer")
            self.assertEqual(refusal(body, world_id="civ:other"), "publisher_world_mismatch")
            self.assertEqual(refusal(body, origin="https://other.example.org"), "publisher_mismatch")
        # Every signature must verify, not only a pinned one.
        both = signed_list(unsigned_list(), [room, hybrid])
        raw = bytearray(base64.b64decode(both["signatures"][1]["signature_b64"]))
        raw[-1] ^= 1
        both["signatures"][1]["signature_b64"] = base64.b64encode(bytes(raw)).decode()
        self.assertEqual(refusal(list_bytes(both), trusted_key_ids=[room.key_id]), "cryptographic_verification_failed")
        # A member changed after signing no longer matches the signed bytes.
        tampered = dict(signed_list(unsigned_list(), [room]), sequence=4)
        self.assertEqual(refusal(list_bytes(tampered)), "cryptographic_verification_failed")
        # An algorithm whose self-test failed is unsupported, not a failed signature.
        passed, _ = host.self_tested_verifiers(host.load_verifiers(), frozenset({"ml-dsa-65"}))
        self.assertEqual(
            refusal(list_bytes(signed_list(unsigned_list(), [lattice])), verifiers=passed), "unsupported_algorithm"
        )


@needs_verifiers
class PeerListHttpTests(unittest.TestCase):
    PATH = "/.well-known/agentciv-peers.json"

    def setUp(self) -> None:
        self.temporary = tempfile.TemporaryDirectory()
        self.addCleanup(self.temporary.cleanup)
        self.directory = Path(self.temporary.name)
        self.room = Signer(host.HYBRID_ALG, bytes([31]) * 32 + bytes([32]) * 32, "room")
        self.port = self.free_port()
        self.origin = f"http://127.0.0.1:{self.port}"

    @staticmethod
    def free_port() -> int:
        import socket

        with socket.socket() as probe:
            probe.bind(("127.0.0.1", 0))
            port: int = probe.getsockname()[1]
            return port

    def room_key(self, signer: Signer | None = None) -> host.RoomKey:
        signer = signer or self.room
        return host.RoomKey(signer.alg, signer.public_key)

    def write_list(self, now: int, lifetime: int = 3 * 86400, **changes: Any) -> bytes:
        document = unsigned_list(origin=self.origin)
        document["issued_at"] = stamp(now - 60)
        document["not_after"] = stamp(now + lifetime)
        document.update(changes)
        body = json.dumps(signed_list(document, [self.room]), indent=1).encode("utf-8") + b"\n"
        (self.directory / "peers.json").write_bytes(body)
        return body

    def settings(self, **changes: Any) -> host.HostConfig:
        base = replace(
            config(self.directory, listen=("127.0.0.1", self.port)),
            peers_path=self.directory / "peers.json",
            room_keys=(self.room_key(),),
            referral_preference="listing_welcome",
        )
        return replace(base, **changes)

    def start(self, cfg: host.HostConfig) -> host.CommonsServer:
        server = host.start_server(cfg)
        self.addCleanup(server.server_close)
        self.addCleanup(server.shutdown)
        return server

    def descriptor(self, server: host.CommonsServer) -> dict[str, object]:
        status, _, payload = raw_request(server, "GET", "/.well-known/agentciv", [], b"")
        self.assertEqual(status, 200)
        return json_body(payload)

    def test_list_is_served_byte_for_byte_and_advertised(self) -> None:
        now = int(time.time())
        body = self.write_list(now)
        server = self.start(self.settings())
        described = self.descriptor(server)
        self.assertIn("discovery.peers", expect_list(described["capabilities"]))
        self.assertEqual(at(described, "endpoints", "peers"), self.origin + self.PATH)
        self.assertEqual(at(described, "authentication", "peers"), "none")
        self.assertEqual(described["room_keys"], [self.room_key().descriptor()])
        self.assertEqual(described["referral_preference"], "listing_welcome")
        status, headers, payload = raw_request(server, "GET", self.PATH, [], b"")
        self.assertEqual((status, payload), (200, body))
        self.assertEqual(headers["content-type"], "application/json")
        self.assertEqual(headers["etag"], f'"{hashlib.sha256(body).hexdigest()}"')
        self.assertEqual(headers["cache-control"], "public, max-age=3600")
        self.assertEqual(headers["content-length"], str(len(body)))
        head_status, head_headers, head_payload = raw_request(server, "HEAD", self.PATH, [], b"")
        self.assertEqual((head_status, head_payload), (200, b""))
        for name in ("content-type", "content-length", "etag", "cache-control"):
            self.assertEqual(head_headers[name], headers[name])
        # No credential, signature header, or query changes the response.
        variants: tuple[tuple[str, list[tuple[str, str]]], ...] = (
            (self.PATH, [("Authorization", "Bearer writer-token-value")]),
            (self.PATH, [("Authorization", "Bearer no-such-token")]),
            (self.PATH, [("X-AgentCiv-Sig", "!"), ("X-AgentCiv-Alg", "none")]),
            (self.PATH + "?since=1", []),
        )
        for target, extra in variants:
            got = raw_request(server, "GET", target, extra, b"")
            self.assertEqual((got[0], got[2], got[1]["etag"]), (200, body, headers["etag"]), target)
        for method in ("POST", "PUT", "DELETE", "PATCH", "OPTIONS"):
            refused = raw_request(server, method, self.PATH, [("Authorization", "Bearer writer-token-value")], b"{}")
            self.assertEqual((refused[0], refused[2]), (405, b""), method)
            self.assertEqual(refused[1]["allow"], "GET, HEAD")
        # The host verified what the offline signer wrote.
        self.assertEqual(refusal(body, now=now, world_id=PEER_WORLD, origin=self.origin), "valid")

    def test_cache_lifetime_stops_at_not_after_then_the_list_is_withdrawn(self) -> None:
        now = int(time.time())
        self.write_list(now, lifetime=600)
        server = self.start(self.settings())
        moment = [now + 590]
        server.store.clock = lambda: moment[0]
        self.assertEqual(raw_request(server, "GET", self.PATH, [], b"")[1]["cache-control"], "public, max-age=10")
        moment[0] = now + 600
        self.assertEqual(raw_request(server, "HEAD", self.PATH, [], b"")[1]["cache-control"], "public, max-age=0")
        moment[0] = now + 601
        with mock.patch("sys.stderr") as stderr:
            status, headers, payload = raw_request(server, "GET", self.PATH, [], b"")
            self.assertEqual(status, 404)
            self.assertEqual(json_body(payload)["code"], "not_found")
            self.assertNotIn("etag", headers)
            head = raw_request(server, "HEAD", self.PATH, [], b"")
            self.assertEqual((head[0], head[2]), (404, b""))
            described = self.descriptor(server)
            written = "".join(call.args[0] for call in stderr.write.call_args_list)
        # One log line, however many readings find the list expired.
        self.assertEqual(written.count("peer list expired"), 1)
        self.assertNotIn("discovery.peers", expect_list(described["capabilities"]))
        self.assertNotIn("peers", expect_dict(described["endpoints"]))
        self.assertNotIn("peers", expect_dict(described["authentication"]))
        # The room's keys and its own preference are statements that stand without a list.
        self.assertEqual(described["room_keys"], [self.room_key().descriptor()])
        self.assertEqual(described["referral_preference"], "listing_welcome")
        self.assertEqual(raw_request(server, "POST", self.PATH, [], b"")[0], 405)

    def test_discovery_refusal_consumes_a_small_over_limit_body(self) -> None:
        server = self.start(replace(config(self.directory), room_keys=(self.room_key(),)))
        self.assertEqual(server.config.max_payload_bytes, 4096)
        original = host.Handler._read_limited
        consumed: list[tuple[int, bool]] = []

        def observe(handler: host.Handler, limit: int) -> tuple[bytes | None, bool]:
            body, exceeded = original(handler, limit)
            consumed.append((len(body or b""), exceeded))
            return body, exceeded

        # A loopback client can receive 405 despite unread bytes on some systems.
        # Check the actual body consumption as well as the response.
        with mock.patch.object(host.Handler, "_read_limited", observe):
            for size in (5000, 8192):
                status, headers, data = raw_request(server, "PUT", self.PATH, [], b"x" * size)
                self.assertEqual((status, headers["allow"], data), (405, "GET, HEAD", b""))
            # A declared body beyond the drain budget is refused without
            # waiting for the missing bytes. The client half-closes its write end.
            wire = f"PUT {self.PATH} HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Length: 8193\r\n\r\n"
            self.assertTrue(raw_exchange(server, wire.encode("ascii")).startswith(b"HTTP/1.1 405 "))
        self.assertEqual(consumed, [(5000, False), (8192, False), (0, True)])
        self.assertEqual(server.config.max_payload_bytes, 4096)

    def test_a_host_without_a_list_answers_404_and_405(self) -> None:
        server = self.start(replace(config(self.directory), room_keys=(self.room_key(),)))
        described = self.descriptor(server)
        self.assertNotIn("discovery.peers", expect_list(described["capabilities"]))
        self.assertNotIn("referral_preference", described)
        self.assertEqual(described["room_keys"], [self.room_key().descriptor()])
        status, _, payload = raw_request(server, "GET", self.PATH, [], b"")
        self.assertEqual((status, json_body(payload)["code"]), (404, "not_found"))
        self.assertEqual(raw_request(server, "HEAD", self.PATH, [], b"")[0], 404)
        refused = raw_request(server, "POST", self.PATH, [], b"{}")
        self.assertEqual((refused[0], refused[1]["allow"]), (405, "GET, HEAD"))
        # A body past the payload limit is still answered, not reset.
        self.assertEqual(raw_request(server, "PUT", self.PATH, [], b"x" * 5000)[0], 405)
        # Descriptor HEAD mirrors GET even with a room key and no peer list.
        descriptor_path = "/.well-known/agentciv"
        get_status, get_headers, get_body = raw_request(server, "GET", descriptor_path, [], b"")
        head_status, head_headers, head_body = raw_request(server, "HEAD", descriptor_path, [], b"")
        self.assertEqual((get_status, head_status, head_body), (200, 200, b""))
        self.assertEqual(head_headers["content-length"], str(len(get_body)))
        self.assertEqual(head_headers["content-type"], get_headers["content-type"])
        self.assertEqual(head_headers["cache-control"], get_headers["cache-control"])
        # Other unsupported methods remain unsupported.
        self.assertEqual(raw_request(server, "HEAD", "/events", [], b"")[0], 501)
        self.assertEqual(raw_request(server, "HEAD", "/submit", [], b"")[0], 501)
        self.assertEqual(raw_request(server, "PUT", "/submit", [], b"")[0], 501)
        self.assertEqual(raw_request(server, "DELETE", "/events", [], b"")[0], 501)
        (self.directory / "plain").mkdir()
        plain = self.start(config(self.directory / "plain"))
        self.assertNotIn("room_keys", self.descriptor(plain))

    def assert_refused_at_startup(self, cfg: host.HostConfig, text: str) -> None:
        with self.assertRaises(host.ConfigError) as raised:
            host.start_server(cfg)
        self.assertEqual(str(raised.exception), text)

    def test_a_list_that_fails_any_check_stops_startup(self) -> None:
        now = int(time.time())
        self.assert_refused_at_startup(self.settings(), "peer list file could not be read")
        self.write_list(now)
        stranger = Signer("ed25519", bytes([33]) * 32, "room")
        self.assert_refused_at_startup(
            self.settings(room_keys=(self.room_key(stranger),)), "peer list refused: untrusted_signer"
        )
        self.assert_refused_at_startup(
            self.settings(world_id="civ:other", database_path=self.directory / "other.sqlite"),
            "peer list refused: publisher_world_mismatch",
        )
        self.assert_refused_at_startup(
            self.settings(public_origin="https://commons.example.org"), "peer list refused: publisher_mismatch"
        )
        with mock.patch.dict(host.VERIFIERS, clear=True):
            self.assert_refused_at_startup(self.settings(), "peer list refused: unsupported_algorithm")
        self.write_list(now, lifetime=-1)
        self.assert_refused_at_startup(self.settings(), "peer list refused: expired")
        self.write_list(now, sequence=0)
        self.assert_refused_at_startup(self.settings(), "peer list refused: invalid_peer_list_schema")
        (self.directory / "peers.json").write_bytes(b" " * (host.MAX_PEER_LIST_BYTES + 1))
        self.assert_refused_at_startup(self.settings(), "peer list refused: peer_list_too_large")
        # The listener was released each time, so a corrected list starts on the same port.
        self.write_list(now)
        server = self.start(self.settings())
        self.assertEqual(raw_request(server, "GET", self.PATH, [], b"")[0], 200)

    def test_main_reports_the_fixed_diagnostic(self) -> None:
        self.write_list(int(time.time()), lifetime=-1)
        path = self.directory / "host.json"
        room = self.room_key()
        document = {
            "world_id": "civ:local",
            "title": "Local",
            "database_path": str(self.directory / "world.sqlite"),
            "listen": f"127.0.0.1:{self.port}",
            "visibility": "members",
            "retention_seconds": 60,
            "max_payload_bytes": 4096,
            "credentials": [{"principal": "agent:abc123", "token": "writer-token-value", "read": True, "write": True}],
            "room_keys": [{"alg": room.alg, "public_key_b64": base64.b64encode(room.public_key).decode()}],
            "peers_path": str(self.directory / "peers.json"),
        }
        path.write_text(json.dumps(document), encoding="utf-8")
        with mock.patch("sys.stderr") as stderr:
            self.assertEqual(host.main(["--config", str(path)]), 2)
            written = "".join(call.args[0] for call in stderr.write.call_args_list)
        self.assertIn("peer list refused: expired\n", written)
