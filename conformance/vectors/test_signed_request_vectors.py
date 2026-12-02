"""Check the committed signed-request vectors and the reference verifier's failure paths."""

from __future__ import annotations

import base64
import copy
import importlib.util
import io
import json
import sys
import tempfile
import unittest
from contextlib import redirect_stderr, redirect_stdout
from dataclasses import replace
from pathlib import Path
from typing import Any

MODULE_PATH = Path(__file__).resolve().parent / "signed_request_vectors.py"


def load_module() -> Any:
    spec = importlib.util.spec_from_file_location("agentciv_signed_request_vectors", MODULE_PATH)
    assert spec is not None and spec.loader is not None
    module = importlib.util.module_from_spec(spec)
    sys.modules[spec.name] = module
    spec.loader.exec_module(module)
    return module


vectors = load_module()

# RFC 8032 section 7.1, TEST 1 public key.
RFC8032_TEST1_PUBLIC_KEY = "d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a"


def committed() -> dict[str, Any]:
    loaded: dict[str, Any] = json.loads(vectors.VECTORS_PATH.read_text(encoding="utf-8"))
    return loaded


def case(document: dict[str, Any], case_id: str) -> dict[str, Any]:
    for item in document["cases"]:
        if item["id"] == case_id:
            result: dict[str, Any] = item
            return result
    raise KeyError(case_id)


def run_main(*args: str) -> tuple[int, str, str]:
    out, err = io.StringIO(), io.StringIO()
    with redirect_stdout(out), redirect_stderr(err):
        code = vectors.main(list(args))
    return code, out.getvalue(), err.getvalue()


class CommittedVectorTests(unittest.TestCase):
    def test_committed_file_matches_generator_and_verifies(self) -> None:
        code, out, err = run_main("--check")
        self.assertEqual(code, 0, err)
        self.assertIn("cases verified", out)

    def test_ed25519_key_is_rfc8032_test_one(self) -> None:
        key = vectors.KEYS[0]
        self.assertEqual(key.public_key().hex(), RFC8032_TEST1_PUBLIC_KEY)

    def test_key_ids_use_the_shipped_formula(self) -> None:
        for key in committed()["keys"]:
            public_key = base64.b64decode(key["public_key_b64"])
            self.assertEqual(len(public_key), vectors.PUBLIC_KEY_LENGTHS[key["alg"]])
            self.assertEqual(key["key_id"], vectors.key_id_for(key["alg"], public_key))

    def test_every_required_negative_is_present(self) -> None:
        reasons = {item["expected"].get("reason") for item in committed()["cases"]}
        self.assertTrue(
            {
                "signature_invalid",
                "timestamp_skew",
                "nonce_replayed",
                "alg_mismatch",
                "unknown_key",
                "both_schemes",
                "malformed_signature",
                "malformed_value",
                "missing_or_repeated",
            }
            <= reasons
        )
        ids = {item["id"] for item in committed()["cases"]}
        for required in (
            "ed25519.submit.wrong_world",
            "ed25519.submit.stale_timestamp",
            "ed25519.submit.replayed_nonce",
            "ed25519.events.query_tampered",
            "ed25519.submit.body_tampered",
            "alg_confusion.ed25519_key_id_with_ml_dsa_65",
        ):
            self.assertIn(required, ids)

    def test_valid_cases_sign_exactly_what_the_host_rebuilds(self) -> None:
        for item in committed()["cases"]:
            if item["expected"]["valid"]:
                self.assertEqual(item["signer"]["signed_preimage_utf8"], item["host_preimage_utf8"])
                self.assertEqual(len(item["host_preimage_utf8"].split("\n")), 10)
                self.assertFalse(item["host_preimage_utf8"].endswith("\n"))

    def test_empty_get_body_hashes_to_zero_byte_digest(self) -> None:
        item = case(committed(), "ml-dsa-65.events.valid")
        self.assertEqual(item["signer"]["raw_body_sha256"], vectors.EMPTY_BODY_SHA256)
        self.assertEqual(
            vectors.EMPTY_BODY_SHA256, "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        )

    def test_mldsa_signature_is_reused_only_for_the_same_preimage(self) -> None:
        document = committed()
        stored = vectors.stored_signatures(document)
        first = vectors.generate(document)
        self.assertEqual(
            case(first, "ml-dsa-65.submit.valid")["signer"]["signature_b64"],
            stored["ml-dsa-65.submit.valid"][1],
        )
        changed = copy.deepcopy(document)
        case(changed, "ml-dsa-65.submit.valid")["signer"]["signed_preimage_utf8"] = "other"
        regenerated = vectors.generate(changed)
        fresh = case(regenerated, "ml-dsa-65.submit.valid")
        raw = vectors.canonical_b64decode(fresh["signer"]["signature_b64"])
        self.assertIsNotNone(raw)
        self.assertTrue(
            vectors.verify_signature(
                "ml-dsa-65",
                vectors.KEYS[1].public_key(),
                raw,
                fresh["signer"]["signed_preimage_utf8"].encode("utf-8"),
            )
        )


class FailurePathTests(unittest.TestCase):
    def test_check_reports_a_tampered_signature(self) -> None:
        document = committed()
        item = case(document, "ed25519.submit.valid")
        item["signer"]["signature_b64"] = vectors.flip_first_bit(item["signer"]["signature_b64"])
        issues = vectors.check_document(document)
        self.assertTrue(any("does not verify" in issue for issue in issues))

    def test_check_reports_a_wrong_expected_outcome(self) -> None:
        document = committed()
        case(document, "ed25519.submit.stale_timestamp")["expected"] = {"valid": True, "principal": "agent:abc123"}
        issues = vectors.check_document(document)
        self.assertTrue(any("reference verifier gave" in issue for issue in issues))

    def test_check_mode_rejects_drift_and_missing_file(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "vectors.json"
            code, _, err = run_main("--check", "--path", str(path))
            self.assertEqual(code, 1)
            self.assertIn("missing", err)
            document = committed()
            document["notes"].append("drift")
            path.write_text(json.dumps(document), encoding="utf-8")
            code, _, err = run_main("--check", "--path", str(path))
            self.assertEqual(code, 1)
            self.assertIn("differs from generator output", err)

    def test_write_mode_reproduces_committed_bytes(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "vectors.json"
            path.write_text(vectors.VECTORS_PATH.read_text(encoding="utf-8"), encoding="utf-8")
            code, out, _ = run_main("--write", "--path", str(path))
            self.assertEqual(code, 0)
            self.assertIn("wrote", out)
            self.assertEqual(path.read_text(encoding="utf-8"), vectors.VECTORS_PATH.read_text(encoding="utf-8"))

    def test_unsigned_request_is_left_to_bearer_authentication(self) -> None:
        outcome = vectors.reference_verify(vectors.host_state(), "GET", "/events", [], b"")
        self.assertEqual((outcome.status, outcome.reason), (401, "unsigned"))

    def test_preimage_rejects_line_breaks(self) -> None:
        with self.assertRaises(ValueError):
            vectors.build_preimage(
                method="POST",
                origin=vectors.CANONICAL_ORIGIN,
                world="civ:two\nlines",
                target="/submit",
                key_id="0" * 64,
                alg="ed25519",
                ts="1",
                nonce="0" * 32,
                raw_body_sha256=vectors.EMPTY_BODY_SHA256,
            )

    def test_noncanonical_base64_is_rejected(self) -> None:
        self.assertIsNone(vectors.canonical_b64decode("AA=="[:-1]))
        self.assertIsNone(vectors.canonical_b64decode("AB=="))
        self.assertIsNone(vectors.canonical_b64decode("Zm9v\n"))
        self.assertIsNone(vectors.canonical_b64decode("é"))
        self.assertEqual(vectors.canonical_b64decode("Zm9v"), b"foo")

    def test_unknown_algorithm_never_verifies(self) -> None:
        self.assertFalse(vectors.verify_signature("ed448", b"", b"", b""))
        self.assertFalse(vectors.verify_signature("ed25519", b"short", b"\x00" * 64, b""))

    def test_url_safe_helper_refuses_identical_spelling(self) -> None:
        with self.assertRaises(ValueError):
            vectors.to_url_safe("AAAA")

    def test_algorithm_not_advertised_by_host_is_rejected(self) -> None:
        document = committed()
        item = case(document, "ml-dsa-65.submit.valid")
        state = replace(vectors.host_state(), algorithms=("ed25519",))
        request = item["request"]
        outcome = vectors.reference_verify(
            state, request["method"], request["target"], request["headers"], request["body_utf8"].encode("utf-8")
        )
        self.assertEqual((outcome.status, outcome.reason), (401, "alg_mismatch"))

    def test_rfc10073_appendix_e_verifies_with_the_reference_composite(self) -> None:
        self.assertEqual(vectors.check_rfc10073_appendix_e(), [])
        archive = json.loads(vectors.ARCHIVE_VECTORS_PATH.read_text(encoding="utf-8"))
        test = next(
            item for item in archive["rfc10073_appendix_e"]["tests"] if item["tcId"] == "id-MLDSA65-Ed25519-SHA512"
        )
        test["s"] = test["sWithContext"]
        archive["rfc10073_appendix_e"]["tests"].append(dict(test, tcId="id-MLDSA65-Ed25519-SHA512"))
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "archive.json"
            path.write_text(json.dumps(archive), encoding="utf-8")
            issues = vectors.check_rfc10073_appendix_e(path)
        self.assertTrue(any("s does not verify" in issue for issue in issues))
        self.assertTrue(any("other context" in issue for issue in issues))
        self.assertTrue(any("expected one" in issue for issue in issues))

    def test_composite_cases_differ_from_valid_only_in_the_stated_way(self) -> None:
        document = committed()
        hybrid = vectors.KEYS[2]
        self.assertEqual(hybrid.alg, vectors.HYBRID)
        for case_id in (
            "ed25519+ml-dsa-65.submit.ml_dsa_empty_context",
            "ed25519+ml-dsa-65.submit.wrong_label",
            "ed25519+ml-dsa-65.submit.application_context",
        ):
            item = case(document, case_id)
            preimage = item["signer"]["signed_preimage_utf8"].encode("utf-8")
            sent = vectors.canonical_b64decode(vectors.header_values(item["request"]["headers"], "X-AgentCiv-Sig")[0])
            assert sent is not None
            construction = vectors.construction_from(item["sent_signature_construction"])
            self.assertTrue(vectors.verify_composite(hybrid.public_key(), sent, preimage, construction))
            self.assertFalse(vectors.verify_composite(hybrid.public_key(), sent, preimage))
            self.assertEqual(item["signer"]["signed_preimage_utf8"], item["host_preimage_utf8"])
        # The stripped components are each registered on their own and still fail.
        for case_id in (
            "ed25519+ml-dsa-65.submit.ml_dsa_component_standalone_key",
            "ed25519+ml-dsa-65.submit.ed25519_component_standalone_key",
        ):
            self.assertEqual(case(document, case_id)["expected"]["reason"], "signature_invalid")

    def test_check_reports_a_bad_sent_construction(self) -> None:
        document = committed()
        item = case(document, "ed25519+ml-dsa-65.submit.wrong_label")
        item["sent_signature_construction"] = vectors.STANDARD_CONSTRUCTION.describe()
        self.assertTrue(any("non-standard" in issue for issue in vectors.check_document(document)))
        document = committed()
        item = case(document, "ed25519+ml-dsa-65.submit.application_context")
        item["sent_signature_construction"]["application_context_hex"] = b"other".hex()
        self.assertTrue(any("stated construction" in issue for issue in vectors.check_document(document)))

    def test_composite_construction_limits_and_wrong_shapes(self) -> None:
        with self.assertRaises(ValueError):
            vectors.Construction(application_context=bytes(256)).representative(b"m")
        self.assertEqual(
            vectors.composite_message_representative(b"m")[:63],
            b"CompositeAlgorithmSignatures2025COMPSIG-MLDSA65-Ed25519-SHA512\x00",
        )
        self.assertFalse(vectors.verify_composite(b"short", bytes(3373), b"m"))
        self.assertFalse(vectors.verify_signature(vectors.HYBRID, bytes(1984), bytes(3373), b"m"))

    def test_hybrid_signature_is_reused_only_for_the_same_preimage(self) -> None:
        document = committed()
        stored = vectors.stored_signatures(document)
        regenerated = vectors.generate(document)
        case_id = "ed25519+ml-dsa-65.submit.wrong_label"
        self.assertEqual(
            vectors.header_values(case(regenerated, case_id)["request"]["headers"], "X-AgentCiv-Sig")[0],
            stored[case_id + vectors.SENT_SUFFIX][1],
        )
        changed = copy.deepcopy(document)
        case(changed, case_id)["signer"]["signed_preimage_utf8"] = "other"
        fresh = case(vectors.generate(changed), case_id)
        raw = vectors.canonical_b64decode(vectors.header_values(fresh["request"]["headers"], "X-AgentCiv-Sig")[0])
        assert raw is not None
        construction = vectors.construction_from(fresh["sent_signature_construction"])
        self.assertTrue(
            vectors.verify_composite(
                vectors.KEYS[2].public_key(), raw, fresh["signer"]["signed_preimage_utf8"].encode("utf-8"), construction
            )
        )

    def test_header_values_tolerate_case_and_optional_whitespace(self) -> None:
        item = case(committed(), "ed25519.submit.valid")
        request = item["request"]
        headers = [[name.lower(), f" {value}\t"] for name, value in request["headers"]]
        outcome = vectors.reference_verify(
            vectors.host_state(), request["method"], request["target"], headers, request["body_utf8"].encode("utf-8")
        )
        self.assertTrue(outcome.valid)


if __name__ == "__main__":
    unittest.main()
