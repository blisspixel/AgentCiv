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
from test_host import REQUEST_TIMEOUT_SECONDS, at, config, expect_dict, expect_list, json_body, message, request  # noqa: E402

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
