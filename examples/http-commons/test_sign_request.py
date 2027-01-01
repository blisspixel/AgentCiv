"""Tests for the reference request signer and the `agentciv-archive sign-request` command.

The vector tests rebuild every case in conformance/vectors/signed-request-vectors.json. The
round trip builds `agentciv-host` and `agentciv-archive` (with `pq-seal`) and signs real
requests to both loopback hosts with keys from `agentciv-archive keygen`, the composite by
default: a fresh request is accepted, and a replay, a changed body, an unregistered key, an
expired key, and a stale timestamp are refused.
"""

from __future__ import annotations

import base64
import json
import os
import secrets
import shutil
import ssl
import subprocess
import sys
import tempfile
import threading
import time
import unittest
import urllib.error
import urllib.request
from http.client import HTTPConnection
from http.server import BaseHTTPRequestHandler, HTTPServer
from pathlib import Path
from typing import Any
from unittest import mock
from urllib.parse import urlsplit

sys.path.insert(0, str(Path(__file__).resolve().parent))

import keygen  # noqa: E402
import sign_request as signer  # noqa: E402
import walk  # noqa: E402

ROOT = Path(__file__).resolve().parents[2]
VECTORS = ROOT / "conformance" / "vectors" / "signed-request-vectors.json"
WORLD = "civ:signing-helper"
TIMEOUT_SECONDS = 30
HAS_CRYPTO = True
try:
    import cryptography  # noqa: F401
except ImportError:
    HAS_CRYPTO = False
needs_crypto = unittest.skipUnless(HAS_CRYPTO, "the cryptography package is not installed")
needs_ml_dsa = unittest.skipUnless(HAS_CRYPTO and signer.ml_dsa_available(), "cryptography without ML-DSA")
NONCE = "00112233445566778899aabbccddeeff"


def vectors() -> dict[str, Any]:
    document: dict[str, Any] = json.loads(VECTORS.read_text(encoding="utf-8"))
    return document


def vector_key(document: dict[str, Any], name: str) -> dict[str, Any]:
    for key in document["keys"]:
        if key["name"] == name:
            found: dict[str, Any] = key
            return found
    raise AssertionError(name)


def request_key(key: dict[str, Any]) -> signer.RequestKey:
    return signer.RequestKey(
        key["alg"], key["key_id"], base64.b64decode(key["public_key_b64"]), bytes.fromhex(key["seed_hex"])
    )


def key_file_text(key: signer.RequestKey) -> str:
    return json.dumps({
        "key_file_version": signer.KEY_FILE_VERSION,
        "alg": key.alg,
        "key_id": key.key_id,
        "created_at": "2026-12-01T00:00:00Z",
        "pubkey_b64": base64.b64encode(key.public_key).decode("ascii"),
        "private_key_b64": base64.b64encode(key.private_key).decode("ascii"),
    })


def ed25519_key(seed: bytes) -> signer.RequestKey:
    from cryptography.hazmat.primitives.asymmetric import ed25519

    public = ed25519.Ed25519PrivateKey.from_private_bytes(seed).public_key().public_bytes_raw()
    return signer.RequestKey(signer.ED25519, signer.key_id(signer.ED25519, public), public, seed)


class VectorTests(unittest.TestCase):
    def test_every_preimage_is_reproduced_byte_for_byte(self) -> None:
        document = vectors()
        origin = document["host"]["canonical_origin"]
        for case in document["cases"]:
            used = case["signer"]
            body = used["body_utf8"].encode("utf-8")
            built = signer.preimage(
                used["method"], origin, used["world"], used["target"], used["key_id"], used["alg"],
                used["ts"], used["nonce"], body,
            )
            self.assertEqual(built, used["signed_preimage_utf8"].encode("utf-8"), case["id"])
            key = vector_key(document, used["key"])
            self.assertEqual(signer.key_id(key["alg"], base64.b64decode(key["public_key_b64"])), key["key_id"])

    @needs_crypto
    def test_every_honest_vector_request_is_signed_again(self) -> None:
        document = vectors()
        origin = document["host"]["canonical_origin"]
        reproduced = verified = 0
        for case in document["cases"]:
            used = case["signer"]
            key = vector_key(document, used["key"])
            if used["alg"] != key["alg"] or used["key_id"] != key["key_id"]:
                continue
            if key["alg"] != signer.ED25519 and not signer.ml_dsa_available():
                continue
            headers = signer.sign_request(
                request_key(key), used["method"], origin + used["target"], used["world"],
                used["body_utf8"].encode("utf-8"), ts=int(used["ts"]), nonce=used["nonce"],
            )
            self.assertEqual([name for name, _ in headers], list(signer.HEADER_NAMES))
            self.assertEqual(
                [value for _, value in headers[:4]], [used["key_id"], used["alg"], used["ts"], used["nonce"]]
            )
            if key["alg"] == signer.ED25519:
                # Ed25519 is deterministic, so the signature itself must match.
                self.assertEqual(headers[4][1], used["signature_b64"], case["id"])
                reproduced += 1
            else:
                # ML-DSA-65 signing is hedged; the key's own check verified the new signature.
                self.assertEqual(len(base64.b64decode(headers[4][1])), signer.SIGNATURE_BYTES[key["alg"]])
                verified += 1
        self.assertGreaterEqual(reproduced, 10)
        if signer.ml_dsa_available():
            self.assertGreaterEqual(verified, 10)


class KeyGenerationTests(unittest.TestCase):
    @needs_ml_dsa
    def test_cli_creates_only_new_keys_and_reports_only_public_values(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            for alg in signer.REQUEST_ALGS:
                out = Path(directory) / alg
                argv = [sys.executable, str(Path(keygen.__file__)), "--out", str(out)]
                if alg != signer.RECOMMENDED_ALG:
                    argv.extend(["--alg", alg])
                result = subprocess.run(argv, capture_output=True, text=True, timeout=30, check=True)
                self.assertEqual(result.stderr, "")
                key = signer.load_key(out)
                self.assertEqual(key.alg, alg)
                if os.name == "posix":
                    self.assertEqual(out.stat().st_mode & 0o777, 0o600)
                report = json.loads(result.stdout)
                self.assertFalse(report["private_key_printed"])
                self.assertNotIn("private_key_b64", report)
                self.assertNotIn(base64.b64encode(key.private_key).decode(), result.stdout)
                self.assertEqual(report["key_id"], key.key_id)
                self.assertEqual(report["pubkey_b64"], key.registration()["public_key_b64"])
                self.assertEqual(len(key.sign(b"test")), signer.SIGNATURE_BYTES[alg])
                retry = subprocess.run(argv, capture_output=True, text=True, timeout=30)
                self.assertEqual((retry.returncode, retry.stdout, retry.stderr), (1, "", "output_exists\n"))
                self.assertEqual(signer.load_key(out), key)

    @needs_ml_dsa
    def test_published_seeds_reproduce_request_and_grant_keys(self) -> None:
        for item in vectors()["keys"]:
            expected = request_key(item)
            with mock.patch.object(secrets, "token_bytes", return_value=expected.private_key) as rng:
                self.assertEqual(signer.generate_key(expected.alg), expected)
                rng.assert_called_once_with(len(expected.private_key))

        fixtures = json.loads((VECTORS.parent / "archive-seal-crypto-vectors.json").read_bytes())["keys"]
        cases = json.loads((VECTORS.parent / "grant-credential-vectors.json").read_bytes())["cases"]
        grants = {case["id"]: case for case in cases}
        for name, field, case_id, index in (
            ("ed25519_a", "ed25519_secret_hex", "ed25519-root-accepted", 0),
            ("composite_a", "rfc10073_private_key_hex", "composite-root-mldsa65-child-accepted", 0),
            ("ml_dsa_65_a", "ml_dsa_65_seed_hex", "composite-root-mldsa65-child-accepted", 1),
        ):
            seed = bytes.fromhex(fixtures[name][field])
            case = grants[case_id]
            record = case["chain"]["grants"][index]
            with mock.patch.object(secrets, "token_bytes", return_value=seed):
                key = signer.generate_key(record["alg"])
            self.assertEqual(key.key_id, record["grantor_key_id"])
            self.assertEqual(key.public_key, base64.b64decode(record["grantor_pubkey_b64"]))
            signature = key.sign(case["preimages_utf8"][index].encode("ascii"))
            if key.alg == signer.ED25519:
                self.assertEqual(signature, base64.b64decode(record["signature_b64"]))

    @needs_crypto
    def test_failures_leave_no_key_or_staging_file(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "key"
            with self.assertRaisesRegex(signer.SigningError, "unsupported_algorithm"):
                keygen.keygen(path, "unknown")
            with mock.patch.object(signer, "ml_dsa_available", return_value=False):
                with self.assertRaisesRegex(signer.SigningError, "ml_dsa_unavailable"):
                    keygen.keygen(path)
            with mock.patch.object(secrets, "token_bytes", side_effect=OSError):
                with self.assertRaisesRegex(signer.SigningError, "randomness_unavailable"):
                    keygen.keygen(path, signer.ED25519)
            for operation, failure, code in (
                ("fsync", OSError, "output_unwritable"),
                ("link", OSError, "output_unwritable"),
                ("link", FileExistsError, "output_exists"),
            ):
                with mock.patch.object(os, operation, side_effect=failure):
                    with self.assertRaisesRegex(signer.SigningError, code):
                        keygen.keygen(path, signer.ED25519)
                self.assertEqual(list(path.parent.iterdir()), [])


class UrlTests(unittest.TestCase):
    def test_urls_split_into_origin_and_target_as_sent(self) -> None:
        cases = {
            "http://127.0.0.1:8080/submit": ("http://127.0.0.1:8080", "/submit"),
            "HTTPS://Commons.Example.ORG:443/events?after=a%2Fb&limit=10": (
                "https://commons.example.org", "/events?after=a%2Fb&limit=10"
            ),
            "http://example.org:80": ("http://example.org", "/"),
            "http://example.org?x=1": ("http://example.org", "/?x=1"),
            "http://[::1]:9000/events": ("http://[::1]:9000", "/events"),
            "http://[::1]/events": ("http://[::1]", "/events"),
        }
        for url, expected in cases.items():
            self.assertEqual(signer.split_url(url), expected, url)

    def test_ambiguous_urls_are_refused(self) -> None:
        for url in (
            "example.org/submit", "ftp://example.org/", "http:///submit", "http://user@example.org/",
            "http://example.org/#frag", "http://example.org/events?", "http://example.org/a b",
            "http://exa_mple.org/", "http://example.org:0/", "http://example.org:080/",
            "http://example.org:65536/", "http://example.org:/", "http://example.org./",
            "http://[::1/", "http://[]/", "http://[::1]x/", "http://[g::1]/", "http://example.org/café",
            "http://[::1::2]/", "http://example.org:80:80/", "http://\u212a.example.org/",
        ):
            with self.assertRaises(signer.SigningError, msg=url) as raised:
                signer.split_url(url)
            self.assertEqual(raised.exception.code, "invalid_url")

    def test_origin_and_target_predicates(self) -> None:
        self.assertTrue(signer.is_canonical_origin("https://commons.example.org"))
        self.assertTrue(signer.is_canonical_origin("http://[::1]:8080"))
        self.assertFalse(signer.is_canonical_origin("http://example.org:80"))
        self.assertFalse(signer.is_canonical_origin("http://Example.org"))
        self.assertFalse(signer.is_canonical_origin("https://commons.example.org/"))
        self.assertTrue(signer.is_request_target("/events?after=a&limit=10"))
        self.assertFalse(signer.is_request_target("/" + "a" * signer.MAX_TARGET_BYTES))


class KeyFileTests(unittest.TestCase):
    def sample(self) -> signer.RequestKey:
        public = bytes(range(32))
        return signer.RequestKey(signer.ED25519, signer.key_id(signer.ED25519, public), public, bytes(32))

    def refused(self, text: str, code: str) -> None:
        with self.assertRaises(signer.SigningError) as raised:
            signer.parse_key_file(text)
        self.assertEqual(raised.exception.code, code)

    def test_a_key_file_round_trips(self) -> None:
        key = self.sample()
        parsed = signer.parse_key_file(key_file_text(key))
        self.assertEqual(parsed, key)
        self.assertNotIn("private_key", repr(parsed).replace("private_key=", ""))
        self.assertEqual(
            parsed.registration(), {"alg": "ed25519", "public_key_b64": base64.b64encode(key.public_key).decode()}
        )

    def test_malformed_key_files_are_refused(self) -> None:
        document = json.loads(key_file_text(self.sample()))
        self.refused("x" * (signer.MAX_KEY_FILE_BYTES + 1), "key_file_too_large")
        self.refused("{", "invalid_key_file")
        self.refused("[]", "invalid_key_file")
        self.refused(json.dumps({**document, "extra": 1}), "invalid_key_file")
        self.refused(json.dumps({**document, "key_file_version": "other"}), "invalid_key_file")
        self.refused(json.dumps({**document, "alg": "slh-dsa-sha2-128s"}), "unsupported_algorithm")
        self.refused(json.dumps({**document, "pubkey_b64": 7}), "invalid_key_file")
        self.refused(json.dumps({**document, "pubkey_b64": "AAE"}), "invalid_key_file")
        self.refused(json.dumps({**document, "pubkey_b64": "AAE*"}), "invalid_key_file")
        self.refused(json.dumps({**document, "private_key_b64": "AAAA"}), "invalid_key_file")
        self.refused(json.dumps({**document, "key_id": "0" * 64}), "key_material_mismatch")
        self.refused(json.dumps({**document, "created_at": ""}), "invalid_key_file")
        self.refused(json.dumps({**document, "created_at": 123}), "invalid_key_file")
        # A repeated member is refused, as the Rust key file reader refuses it, instead of the
        # last value silently winning.
        text = key_file_text(self.sample())
        self.refused(text[:-1] + ', "alg": "ed25519"}', "invalid_key_file")
        self.refused(text[:-1] + ', "private_key_b64": "' + base64.b64encode(bytes(32)).decode() + '"}', "invalid_key_file")

    def test_key_files_must_be_private_regular_files(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "key.json"
            path.write_text(key_file_text(self.sample()), encoding="utf-8")
            os.chmod(path, 0o600)
            self.assertEqual(signer.load_key(path), self.sample())
            for name, code in (("missing.json", "key_file_unreadable"), ("", "key_file_unreadable")):
                with self.assertRaises(signer.SigningError) as raised:
                    signer.load_key(Path(directory) / name)
                self.assertEqual(raised.exception.code, code)
            big = Path(directory) / "big.json"
            big.write_bytes(b" " * (signer.MAX_KEY_FILE_BYTES + 1))
            os.chmod(big, 0o600)
            with self.assertRaises(signer.SigningError) as raised:
                signer.load_key(big)
            self.assertEqual(raised.exception.code, "key_file_too_large")
            binary = Path(directory) / "binary.json"
            binary.write_bytes(b"\xff\xfe")
            os.chmod(binary, 0o600)
            with self.assertRaises(signer.SigningError) as raised:
                signer.load_key(binary)
            self.assertEqual(raised.exception.code, "invalid_key_file")
            if os.name == "posix":
                os.chmod(path, 0o644)
                with self.assertRaises(signer.SigningError) as raised:
                    signer.load_key(path)
                self.assertEqual(raised.exception.code, "key_file_permissions_too_open")


class SigningTests(unittest.TestCase):
    def sign(self, key: signer.RequestKey, **changes: Any) -> list[tuple[str, str]]:
        arguments: dict[str, Any] = {
            "method": "POST", "url": "http://127.0.0.1:8080/submit", "world": WORLD, "body": b"{}",
            "ts": 1795910400, "nonce": NONCE,
        }
        arguments.update(changes)
        return signer.sign_request(key, **arguments)

    def refused(self, code: str, **changes: Any) -> None:
        key = KeyFileTests().sample()
        with mock.patch.object(signer.RequestKey, "sign", return_value=bytes(64)):
            with self.assertRaises(signer.SigningError) as raised:
                self.sign(key, **changes)
        self.assertEqual(raised.exception.code, code, changes)

    def test_inputs_are_checked_before_signing(self) -> None:
        for method in ("", "get", "PO ST", "VERYLONGMETHODNAME", "GÉT"):
            self.refused("invalid_method", method=method)
        self.refused("invalid_origin", origin="https://example.org/")
        for world in ("", "civ:a\nb", "w" * 1025):
            self.refused("invalid_world", world=world)
        for ts in (-1, 1_000_000_000_000, True, 1.5):
            self.refused("invalid_timestamp", ts=ts)
        for nonce in ("", "abc", NONCE.upper()):
            self.refused("invalid_nonce", nonce=nonce)

    def test_defaults_use_the_clock_and_fresh_nonces(self) -> None:
        key = KeyFileTests().sample()
        with mock.patch.object(signer.RequestKey, "sign", return_value=bytes(64)):
            first = signer.sign_request(key, "GET", "http://127.0.0.1:8080/events", WORLD)
            second = signer.sign_request(key, "GET", "http://127.0.0.1:8080/events", WORLD)
        self.assertNotEqual(first[3], second[3])
        self.assertLessEqual(abs(int(first[2][1]) - int(time.time())), 5)
        self.assertEqual(first[4][1], base64.b64encode(bytes(64)).decode())

    def test_missing_backends_are_reported(self) -> None:
        key = KeyFileTests().sample()
        with mock.patch.object(signer, "_crypto", side_effect=signer.SigningError("signing_unavailable")):
            with self.assertRaises(signer.SigningError) as raised:
                key.sign(b"message")
            self.assertEqual(raised.exception.code, "signing_unavailable")
            self.assertFalse(signer.ml_dsa_available())
        composite = signer.RequestKey(signer.COMPOSITE, "0" * 64, bytes(1984), bytes(64))
        with mock.patch.object(signer, "ml_dsa_available", return_value=False):
            with self.assertRaises(signer.SigningError) as raised:
                composite.sign(b"message")
        self.assertEqual(raised.exception.code, "ml_dsa_unavailable")

    def test_import_failures_map_to_codes(self) -> None:
        real_import = __import__

        def no_crypto(name: str, *args: Any, **kwargs: Any) -> Any:
            if name.startswith("cryptography"):
                raise ImportError(name)
            return real_import(name, *args, **kwargs)

        with mock.patch("builtins.__import__", side_effect=no_crypto):
            with self.assertRaises(signer.SigningError) as raised:
                signer._crypto()
        self.assertEqual(raised.exception.code, "signing_unavailable")

    def test_bad_signer_results_are_refused(self) -> None:
        key = KeyFileTests().sample()

        def fake(signature: bytes, public: bytes, verify_ok: bool) -> Any:
            def verify(sig: bytes, message: bytes) -> None:
                if not verify_ok:
                    raise ValueError("bad")

            return lambda: (lambda message: signature, verify, public)

        cases = (
            (fake(bytes(64), bytes(32), True), "key_material_mismatch"),
            (fake(bytes(63), key.public_key, True), "signing_failed"),
            (fake(bytes(64), key.public_key, False), "self_verification_failed"),
        )
        for replacement, code in cases:
            with mock.patch.object(signer.RequestKey, "_signer", lambda self, r=replacement: r()):
                with self.assertRaises(signer.SigningError) as raised:
                    key.sign(b"message")
            self.assertEqual(raised.exception.code, code)

    @needs_crypto
    def test_a_wrong_private_key_is_caught(self) -> None:
        good = ed25519_key(bytes([3]) * 32)
        wrong = signer.RequestKey(good.alg, good.key_id, good.public_key, bytes([4]) * 32)
        with self.assertRaises(signer.SigningError) as raised:
            wrong.sign(b"message")
        self.assertEqual(raised.exception.code, "key_material_mismatch")

    @needs_ml_dsa
    def test_each_algorithm_signs_and_verifies(self) -> None:
        from cryptography.hazmat.primitives.asymmetric import ed25519, mldsa

        ml_seed, ed_secret = bytes([1]) * 32, bytes([2]) * 32
        ml_public = mldsa.MLDSA65PrivateKey.from_seed_bytes(ml_seed).public_key().public_bytes_raw()
        ed_public = ed25519.Ed25519PrivateKey.from_private_bytes(ed_secret).public_key().public_bytes_raw()
        keys = {
            signer.COMPOSITE: (ml_public + ed_public, ml_seed + ed_secret),
            signer.ML_DSA_65: (ml_public, ml_seed),
            signer.ED25519: (ed_public, ed_secret),
        }
        for alg, (public, private) in keys.items():
            key = signer.RequestKey(alg, signer.key_id(alg, public), public, private)
            headers = self.sign(key)
            self.assertEqual(headers[1], ("X-AgentCiv-Alg", alg))
            self.assertEqual(len(base64.b64decode(headers[4][1])), signer.SIGNATURE_BYTES[alg])
        self.assertEqual(signer.RECOMMENDED_ALG, "ed25519+ml-dsa-65")
        self.assertEqual(signer.REQUEST_ALGS[0], signer.RECOMMENDED_ALG)


class CliWrapperTests(unittest.TestCase):
    def run_with(self, completed: Any = None, error: BaseException | None = None) -> list[tuple[str, str]]:
        with mock.patch("sign_request.subprocess.run", return_value=completed, side_effect=error) as run:
            try:
                return signer.sign_request_with_cli(
                    Path("agentciv-archive"), Path("key.json"), "POST", "http://127.0.0.1:1/submit", WORLD, b"{}",
                    origin="http://127.0.0.1:1", ts=5, nonce=NONCE,
                )
            finally:
                argv = run.call_args.args[0]
                self.assertEqual(argv[1:3], ["sign-request", "key.json"])
                self.assertIn("--origin", argv)
                self.assertEqual(argv[argv.index("--ts") + 1], "5")

    def completed(self, code: int, stdout: str = "", stderr: str = "") -> subprocess.CompletedProcess[str]:
        return subprocess.CompletedProcess(["x"], code, stdout, stderr)

    def expect(self, code: str, **arguments: Any) -> None:
        with self.assertRaises(signer.SigningError) as raised:
            self.run_with(**arguments)
        self.assertEqual(raised.exception.code, code)

    def test_output_is_parsed_into_ordered_headers(self) -> None:
        headers = {name: f"value-{index}" for index, name in enumerate(reversed(signer.HEADER_NAMES))}
        pairs = self.run_with(self.completed(0, json.dumps({"signed": True, "headers": headers})))
        self.assertEqual([name for name, _ in pairs], list(signer.HEADER_NAMES))

    def test_failures_become_codes(self) -> None:
        self.expect("invalid_url", completed=self.completed(1, stderr="invalid_url\n"))
        self.expect("signing_failed", completed=self.completed(1))
        self.expect("signer_output_invalid", completed=self.completed(0, "not json"))
        self.expect("signer_output_invalid", completed=self.completed(0, json.dumps({"signed": True})))
        headers = dict.fromkeys(signer.HEADER_NAMES, "v")
        self.expect("signer_output_invalid", completed=self.completed(0, json.dumps({"signed": False, "headers": headers})))
        self.expect("signer_output_invalid", completed=self.completed(0, json.dumps({"signed": True, "headers": {**headers, "X-AgentCiv-Sig": 1}})))
        self.expect("signer_output_invalid", completed=self.completed(0, json.dumps({"signed": True, "headers": {**headers, "X-AgentCiv-Sig": "a\r\nb"}})))
        self.expect("signer_output_invalid", completed=self.completed(0, '{"signed":true,"signed":true,"headers":' + json.dumps(headers) + "}"))
        self.expect("signer_output_invalid", completed=self.completed(0, json.dumps({"signed": True, "headers": {**headers, "X-Extra": "1"}})))
        self.expect("signer_unavailable", error=FileNotFoundError("agentciv-archive"))
        self.expect("signer_unavailable", error=subprocess.TimeoutExpired("x", 1))


def http(method: str, url: str, headers: list[tuple[str, str]], body: bytes | None = None) -> tuple[int, dict[str, Any]]:
    request = urllib.request.Request(url, data=body, method=method)
    request.add_header("Accept", "application/json")
    if body is not None:
        request.add_header("Content-Type", "application/json")
    for name, value in headers:
        request.add_header(name, value)
    try:
        with urllib.request.urlopen(request, timeout=TIMEOUT_SECONDS) as response:
            status, payload = response.status, response.read()
    except urllib.error.HTTPError as error:
        with error:
            status, payload = error.code, error.read()
    document: dict[str, Any] = json.loads(payload) if payload else {}
    return status, document


def message(message_id: str, text: str) -> bytes:
    record = {
        "protocol_version": "0.1-draft", "type": "message", "id": message_id, "world": WORLD,
        "from": "agent:writer", "to": ["agent:reader"], "body": {"text": text},
    }
    return json.dumps(record, separators=(",", ":")).encode("utf-8")


@unittest.skipUnless(shutil.which("cargo"), "cargo is needed to build the hosts and the signing command")
class HostRoundTripTests(unittest.TestCase):
    archive: Path
    host: Path

    @classmethod
    def setUpClass(cls) -> None:
        cls.host = walk.build_rust_binaries("agentciv-host")["agentciv-host"]
        cls.archive = walk.build_rust_binaries("agentciv-archive", features=("pq-seal",))["agentciv-archive"]

    def keygen(self, directory: Path, name: str, alg: str | None = None) -> Path:
        path = directory / name
        argv = [str(self.archive), "keygen", "--out", str(path)] + (["--alg", alg] if alg else [])
        completed = subprocess.run(argv, capture_output=True, text=True, timeout=60, check=False)
        self.assertEqual(completed.returncode, 0, completed.stderr)
        self.assertFalse(json.loads(completed.stdout)["private_key_printed"])
        if os.name == "posix":
            self.assertEqual(path.stat().st_mode & 0o777, 0o600)
        return path

    @needs_ml_dsa
    def test_rust_signer_accepts_python_key_files(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            for alg in signer.REQUEST_ALGS:
                path = Path(directory) / alg
                report = keygen.keygen(path, alg)
                headers = signer.sign_request_with_cli(
                    self.archive, path, "GET", "http://127.0.0.1:8080/events", WORLD
                )
                self.assertEqual([value for _, value in headers[:2]], [report["key_id"], alg])

    def test_both_hosts_accept_the_helper_and_refuse_tampering(self) -> None:
        for label in ("rust", "python"):
            with self.subTest(host=label):
                self.round_trip(label)

    def round_trip(self, label: str) -> None:
        if label == "python" and not signer.ml_dsa_available():
            self.skipTest("the Python host verifies the composite only with cryptography ML-DSA")
        with tempfile.TemporaryDirectory() as temporary:
            directory = Path(temporary)
            writer = self.keygen(directory, "writer.key.json")
            expired = self.keygen(directory, "expired.key.json", "ed25519")
            stranger = self.keygen(directory, "stranger.key.json")
            self.assertEqual(signer.load_key(writer).alg, signer.RECOMMENDED_ALG)
            config = {
                "world_id": WORLD, "title": "Signing helper", "database_path": str(directory / "world.sqlite"),
                "listen": "127.0.0.1:0", "visibility": "members", "retention_seconds": 86400,
                "max_payload_bytes": 4096,
                "credentials": [
                    {
                        "principal": "agent:writer", "token": "writer-token", "read": True, "write": True,
                        "public_keys": [
                            signer.load_key(writer).registration(),
                            {**signer.load_key(expired).registration(), "not_after": "2000-01-01T00:00:00Z"},
                        ],
                    },
                    {"principal": "agent:reader", "token": "reader-token", "read": True, "write": False},
                ],
            }
            config_path = directory / "host.json"
            config_path.write_text(json.dumps(config), encoding="utf-8")
            argv = [str(self.host), "--config", str(config_path)] if label == "rust" else walk.python_argv(config_path)
            host = walk.start_host(argv)
            try:
                origin = walk.wait_until_ready(host)
                self.exercise(origin, writer, expired, stranger)
            finally:
                walk.stop_host(host)

    @needs_crypto
    def test_loopback_https_proxy_uses_the_configured_origin_on_both_hosts(self) -> None:
        tls = ROOT / "tools/agentciv-reader/fixtures/tls"
        server_context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
        writer = ed25519_key(bytes(range(32)))
        with tempfile.TemporaryDirectory() as temporary:
            directory = Path(temporary)
            cert = directory / "cert.pem"
            cert.write_text(ssl.DER_cert_to_PEM_cert((tls / "leaf-test.der").read_bytes()), encoding="ascii")
            from cryptography.hazmat.primitives import serialization

            key = serialization.load_der_private_key((tls / "leaf-test.key.der").read_bytes(), password=None)
            key_path = directory / "fixture-key.pem"
            key_path.write_bytes(key.private_bytes(
                serialization.Encoding.PEM, serialization.PrivateFormat.PKCS8, serialization.NoEncryption(),
            ))
            server_context.load_cert_chain(cert, key_path)
            ca = directory / "ca.pem"
            ca.write_text(ssl.DER_cert_to_PEM_cert((tls / "ca-test.der").read_bytes()), encoding="ascii")
            for label in ("rust", "python"):
                with self.subTest(host=label):
                    self.proxy_round_trip(directory, label, writer, ca, server_context)

    def proxy_round_trip(self, directory: Path, label: str, writer: signer.RequestKey,
                         ca: Path, server_context: ssl.SSLContext) -> None:
        class FixtureProxy(BaseHTTPRequestHandler):
            def log_message(self, format: str, *args: object) -> None:
                pass

            def forward(self) -> None:
                if self.path not in {"/.well-known/agentciv", "/submit", "/events?limit=10"}:
                    self.send_error(404)
                    return
                length = int(self.headers.get("Content-Length", "0"))
                if not 0 <= length <= 4096:
                    self.send_error(413)
                    return
                headers = {k: v for k, v in self.headers.items()
                           if k.lower().startswith("x-agentciv-") or k.lower() == "content-type"}
                upstream = HTTPConnection("127.0.0.1", backend_port, timeout=10)
                try:
                    upstream.request(self.command, self.path, self.rfile.read(length), headers)
                    response = upstream.getresponse()
                    payload = response.read()
                    self.send_response(response.status)
                    for header in ("Content-Type", "Cache-Control"):
                        value = response.getheader(header)
                        if value is not None:
                            self.send_header(header, value)
                    self.send_header("Content-Length", str(len(payload)))
                    self.end_headers()
                    self.wfile.write(payload)
                finally:
                    upstream.close()

            do_GET = do_POST = forward

        with HTTPServer(("127.0.0.1", 0), FixtureProxy) as proxy:
            proxy.socket = server_context.wrap_socket(proxy.socket, server_side=True)
            public = f"https://alpha.example:{proxy.server_port}"
            config_path = directory / "proxy-host.json"
            config_path.write_text(json.dumps({
                "world_id": WORLD, "title": "Private room rehearsal", "public_origin": public,
                "database_path": str(directory / f"{label}.sqlite"), "listen": "127.0.0.1:0",
                "visibility": "members", "retention_seconds": 86400, "max_payload_bytes": 4096,
                "credentials": [{"principal": "agent:writer", "read": True, "write": True,
                                 "public_keys": [writer.registration()]},
                                {"principal": "agent:reader", "token": "fixture-reader", "read": True, "write": False}],
            }), encoding="utf-8")
            command = [str(self.host), "--config", str(config_path)] if label == "rust" else walk.python_argv(config_path)
            host = walk.start_host(command)
            try:
                backend = walk.wait_until_ready(host)
                backend_port = urlsplit(backend).port
                thread = threading.Thread(target=proxy.serve_forever, daemon=True)
                thread.start()
                try:
                    curl = walk.curl_binary()
                    transport = ["--resolve", f"alpha.example:{proxy.server_port}:127.0.0.1", "--cacert", str(ca)]
                    status, _, raw = walk.curl(curl, directory, [*transport, public + "/.well-known/agentciv"])
                    descriptor = json.loads(raw)
                    self.assertEqual(status, 200)
                    self.assertEqual(descriptor["authentication"]["signature"]["canonical_origin"], public)
                    submit = descriptor["endpoints"]["submit"]
                    self.assertEqual(submit, public + "/submit")
                    body = message("msg:tls-rehearsal", "private room fixture")
                    request_file = directory / "message.json"
                    request_file.write_bytes(body)
                    for origin, expected in ((backend, 401), (public, 200)):
                        signed = signer.sign_request(writer, "POST", origin + "/submit", WORLD, body)
                        args = [part for k, v in signed for part in ("-H", f"{k}: {v}")]
                        status, headers, raw = walk.curl(curl, directory, [
                            *transport, *args, "-H", "Content-Type: application/json",
                            "--data-binary", f"@{request_file}", submit,
                        ])
                        self.assertEqual(status, expected, raw)
                        self.assertEqual(headers.get("cache-control"), "no-store")
                    self.assertEqual(descriptor["endpoints"]["events"], public + "/events")
                    events = public + "/events?limit=10"
                    signed = signer.sign_request(writer, "GET", events, WORLD, b"")
                    args = [part for k, v in signed for part in ("-H", f"{k}: {v}")]
                    status, headers, raw = walk.curl(curl, directory, [*transport, *args, events])
                    self.assertEqual(status, 200, raw)
                    records = json.loads(raw)["events"]
                    self.assertEqual([event["body"]["message"] for event in records], [json.loads(body)])
                    self.assertEqual(headers.get("cache-control"), "no-store")
                finally:
                    proxy.shutdown()
                    thread.join()
            finally:
                walk.stop_host(host)

    def exercise(self, origin: str, writer: Path, expired: Path, stranger: Path) -> None:
        status, descriptor = http("GET", f"{origin}/.well-known/agentciv", [])
        self.assertEqual(status, 200)
        signature = descriptor["authentication"]["signature"]
        self.assertIn(signer.RECOMMENDED_ALG, signature["algorithms"])
        self.assertEqual(signature["canonical_origin"], origin)
        submit = f"{origin}/submit"

        def cli(key: Path, body: bytes, url: str = submit, method: str = "POST", **extra: Any) -> list[tuple[str, str]]:
            return signer.sign_request_with_cli(self.archive, key, method, url, WORLD, body, **extra)

        body = message("msg:helper-1", "signed by the helper")
        headers = cli(writer, body)
        self.assertEqual(headers[1], ("X-AgentCiv-Alg", "ed25519+ml-dsa-65"))
        status, receipt = http("POST", submit, headers, body)
        self.assertEqual(status, 200, receipt)
        refusals = {
            "replayed nonce": (headers, body),
            "changed body": (cli(writer, body), message("msg:helper-1", "changed after signing")),
            "unregistered key": (cli(stranger, message("msg:helper-2", "x")), message("msg:helper-2", "x")),
            "expired key": (cli(expired, message("msg:helper-3", "x")), message("msg:helper-3", "x")),
            "stale timestamp": (
                cli(writer, message("msg:helper-4", "x"), ts=int(time.time()) - 900), message("msg:helper-4", "x")
            ),
        }
        for reason, (sent_headers, sent_body) in refusals.items():
            status, problem = http("POST", submit, sent_headers, sent_body)
            self.assertEqual((status, problem.get("code")), (401, "authentication_required"), reason)
        events = f"{origin}/events?limit=10"
        status, page = http("GET", events, cli(writer, b"", events, "GET"))
        self.assertEqual(status, 200, page)
        self.assertIn("msg:helper-1", json.dumps(page))
        in_process = message("msg:helper-5", "signed in process")
        status, receipt = http("POST", submit, signer.sign_request(signer.load_key(writer), "POST", submit, WORLD, in_process), in_process)
        self.assertEqual(status, 200, receipt)


if __name__ == "__main__":
    unittest.main()
