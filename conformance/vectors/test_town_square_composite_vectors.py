"""Check the committed Town Square composite vectors and the reference verifier's failure paths."""

from __future__ import annotations

import base64
import copy
import importlib.util
import io
import json
import re
import sys
import tempfile
import unittest
from contextlib import redirect_stderr, redirect_stdout
from pathlib import Path
from typing import Any

MODULE_PATH = Path(__file__).resolve().parent / "town_square_composite_vectors.py"
ARCHIVE_VECTORS = Path(__file__).resolve().parent / "archive-seal-crypto-vectors.json"
WORKER_SOURCE = Path(__file__).resolve().parents[2] / "services" / "bulletin" / "src" / "cloudflare.rs"
RUST_SOURCE = Path(__file__).resolve().parents[2] / "services" / "bulletin" / "src" / "town_square.rs"


def load_module() -> Any:
    spec = importlib.util.spec_from_file_location("agentciv_town_square_composite_vectors", MODULE_PATH)
    assert spec is not None and spec.loader is not None
    module = importlib.util.module_from_spec(spec)
    sys.modules[spec.name] = module
    spec.loader.exec_module(module)
    return module


vectors = load_module()


def committed() -> dict[str, Any]:
    loaded: dict[str, Any] = json.loads(vectors.VECTORS_PATH.read_text(encoding="utf-8"))
    return loaded


def run_main(*args: str) -> tuple[int, str, str]:
    out, err = io.StringIO(), io.StringIO()
    with redirect_stdout(out), redirect_stderr(err):
        code = vectors.main(list(args))
    return code, out.getvalue(), err.getvalue()


def case(document: dict[str, Any], case_id: str) -> dict[str, Any]:
    for item in document["cases"]:
        if item["id"] == case_id:
            found: dict[str, Any] = item
            return found
    raise KeyError(case_id)


class CommittedVectorTests(unittest.TestCase):
    def test_committed_file_matches_generator_and_verifies(self) -> None:
        code, out, err = run_main("--check")
        self.assertEqual(code, 0, err)
        self.assertIn("16 cases verified", out)

    def test_valid_cases_cover_every_signed_write_route(self) -> None:
        document = committed()
        valid = {item["id"]: item for item in document["cases"] if item["expected_valid"]}
        self.assertEqual(set(valid), {"register.valid", "post.valid", "delete.valid"})
        routes = {item["preimage_utf8"].split("\n")[3].split("/")[2] for item in valid.values()}
        self.assertEqual(routes, {"keys", "posts"})
        delete = valid["delete.valid"]["preimage_utf8"].split("\n")
        self.assertEqual(delete[1], "DELETE")
        self.assertEqual(delete[-1], vectors.EMPTY_BODY_SHA256)
        for item in valid.values():
            lines = item["preimage_utf8"].split("\n")
            self.assertEqual(len(lines), 9)
            self.assertEqual((lines[0], lines[2], lines[5]), ("agentciv-bbs-v1", vectors.CANONICAL_ORIGIN, "ed25519+ml-dsa-65"))
            representative = bytes.fromhex(item["message_representative_hex"])
            self.assertTrue(representative.startswith(b"CompositeAlgorithmSignatures2025COMPSIG-MLDSA65-Ed25519-SHA512\x00"))
            self.assertEqual(len(base64.b64decode(item["signature_b64"])), 3373)
            self.assertEqual(len(base64.b64decode(item["public_key_b64"])), 1984)

    def test_key_ids_and_short_fingerprints_use_the_shipped_formula(self) -> None:
        for key in committed()["keys"]:
            public_key = base64.b64decode(key["public_key_b64"])
            self.assertEqual(len(public_key), 1984)
            self.assertEqual(key["key_id"], vectors.key_id_for("ed25519+ml-dsa-65", public_key))
            self.assertEqual(len(key["short_fp"]), 12)

    def test_every_negative_fails_only_in_its_stated_way(self) -> None:
        document = committed()
        self.assertEqual(len([item for item in document["cases"] if not item["expected_valid"]]), 13)
        for item in document["cases"]:
            if "construction" in item["signer"]:
                construction = vectors.construction_from(item["signer"]["construction"])
                self.assertNotEqual(construction, vectors.STANDARD)
                public_key = base64.b64decode(item["public_key_b64"])
                signature = base64.b64decode(item["signature_b64"])
                preimage = item["preimage_utf8"].encode("ascii")
                self.assertTrue(vectors.verify_composite(public_key, signature, preimage, construction), item["id"])
                self.assertFalse(vectors.verify_composite(public_key, signature, preimage), item["id"])
        small = case(document, "register.ed25519_small_order_key")
        signature = base64.b64decode(small["signature_b64"])
        self.assertEqual(signature[3309:], vectors.ED25519_IDENTITY + bytes(32))
        noncanonical = case(document, "post.ed25519_noncanonical_s")
        self.assertGreaterEqual(int.from_bytes(base64.b64decode(noncanonical["signature_b64"])[-32:], "little"), vectors.ED25519_L)

    def test_worker_small_order_blocklist_matches_curve_arithmetic(self) -> None:
        source = WORKER_SOURCE.read_text(encoding="utf-8")
        block = re.search(r"const ED25519_SMALL_ORDER = \[(.*?)\]", source, re.DOTALL)
        assert block is not None
        listed = [bytes.fromhex(value) for value in re.findall(r'"([0-9a-f]{64})"', block.group(1))]
        self.assertEqual(len(listed), 7)
        # The Worker compares with the sign bit cleared, so each entry stands
        # for two encodings. Each names a small-order point, and together they
        # cover every encoding of each of the eight small-order points: both
        # signs, and y and y + p where y + p still fits in 255 bits.
        covered = set()
        for value in listed:
            self.assertEqual(value[31] & 0x80, 0)
            point = vectors.ed25519_decode(value)
            self.assertIsNotNone(point, value.hex())
            self.assertTrue(vectors.ed25519_small_order(point), value.hex())
            covered.add(point[1])
        torsion = set()
        for value in listed:
            x, y = vectors.ed25519_decode(value)
            torsion.update({(x, y), ((-x) % vectors.ED25519_P, y)})
        self.assertEqual(len(torsion), 8)
        for x, y in torsion:
            for raw_y in (y, y + vectors.ED25519_P):
                if raw_y >= 1 << 255:
                    continue
                masked = raw_y.to_bytes(32, "little")
                self.assertIn(masked, listed, (x, y))
        self.assertEqual(int.from_bytes(bytes.fromhex(re.search(r'ED25519_ORDER = fromHex\("([0-9a-f]{64})"\)', source).group(1)), "little"), vectors.ED25519_L)  # type: ignore[union-attr]

    def test_rust_strict_ed25519_constants_match_the_worker_list_and_curve_values(self) -> None:
        # The Rust precheck in town_square.rs runs on every Ed25519 key and
        # signature, plain or composite. Its blocklist must be the one checked
        # against curve arithmetic above, and its L and p must be exact.
        worker = WORKER_SOURCE.read_text(encoding="utf-8")
        rust = RUST_SOURCE.read_text(encoding="utf-8")
        js_block = re.search(r"const ED25519_SMALL_ORDER = \[(.*?)\]", worker, re.DOTALL)
        rust_block = re.search(r"pub const ED25519_SMALL_ORDER: \[\[u8; 32\]; 7\] = \[(.*?)\];", rust, re.DOTALL)
        assert js_block is not None and rust_block is not None
        self.assertEqual(
            re.findall(r'hex32\("([0-9a-f]{64})"\)', rust_block.group(1)),
            re.findall(r'"([0-9a-f]{64})"', js_block.group(1)),
        )
        order = re.search(r'ED25519_ORDER_LE: \[u8; 32\] =\s*hex32\("([0-9a-f]{64})"\)', rust)
        prime = re.search(r'ED25519_FIELD_PRIME_LE: \[u8; 32\] =\s*hex32\("([0-9a-f]{64})"\)', rust)
        assert order is not None and prime is not None
        self.assertEqual(int.from_bytes(bytes.fromhex(order.group(1)), "little"), vectors.ED25519_L)
        self.assertEqual(int.from_bytes(bytes.fromhex(prime.group(1)), "little"), vectors.ED25519_P)

    def test_rfc10073_appendix_e_verifies_through_the_generator_verifier(self) -> None:
        appendix = json.loads(ARCHIVE_VECTORS.read_text(encoding="utf-8"))["rfc10073_appendix_e"]
        test = next(item for item in appendix["tests"] if item["tcId"] == "id-MLDSA65-Ed25519-SHA512")
        public_key = base64.b64decode(test["pk"])
        message = base64.b64decode(appendix["m"])
        context = base64.b64decode(appendix["ctx"])
        with_context = vectors.Construction(application_context=context)
        self.assertTrue(vectors.verify_composite(public_key, base64.b64decode(test["s"]), message))
        self.assertTrue(vectors.verify_composite(public_key, base64.b64decode(test["sWithContext"]), message, with_context))
        self.assertFalse(vectors.verify_composite(public_key, base64.b64decode(test["sWithContext"]), message))


class FailurePathTests(unittest.TestCase):
    def test_write_then_check_in_a_fresh_location_and_missing_file(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            path = Path(temporary) / "vectors.json"
            self.assertEqual(run_main("--check", "--path", str(path))[0], 1)
            self.assertEqual(run_main("--write", "--path", str(path))[0], 0)
            code, out, err = run_main("--check", "--path", str(path))
            self.assertEqual(code, 0, err)
            first = path.read_text(encoding="utf-8")
            # Stored hedged ML-DSA-65 components are kept, so a rewrite is byte-identical.
            self.assertEqual(run_main("--write", "--path", str(path))[0], 0)
            self.assertEqual(path.read_text(encoding="utf-8"), first)

    def test_check_reports_a_flipped_expectation_a_bad_signature_and_drift(self) -> None:
        document = committed()
        broken = copy.deepcopy(document)
        case(broken, "post.valid")["expected_valid"] = False
        signer = case(broken, "delete.valid")["signer"]
        raw = bytearray(base64.b64decode(signer["signature_b64"]))
        raw[0] ^= 1
        signer["signature_b64"] = base64.b64encode(bytes(raw)).decode("ascii")
        case(broken, "register.valid")["signer"]["construction"] = vectors.STANDARD.describe()
        case(broken, "post.truncated")["signature_b64"] = "not base64"
        issues = vectors.check_document(broken)
        self.assertTrue(any("post.valid: reference verifier gave True" in issue for issue in issues), issues)
        self.assertTrue(any("delete.valid: the ML-DSA-65 component does not verify" in issue for issue in issues), issues)
        self.assertTrue(any("register.valid: a recorded construction must differ" in issue for issue in issues), issues)
        self.assertTrue(any("post.truncated: sent key or signature" in issue for issue in issues), issues)
        self.assertTrue(any("unexpected valid cases" in issue for issue in issues), issues)
        with tempfile.TemporaryDirectory() as temporary:
            path = Path(temporary) / "vectors.json"
            path.write_text(vectors.render(broken), encoding="utf-8")
            code, _, err = run_main("--check", "--path", str(path))
            self.assertEqual(code, 1)
            self.assertIn("differs from generator output", err)

    def test_strict_ed25519_refuses_small_order_noncanonical_and_undecodable_values(self) -> None:
        key = vectors.KEYS[0]
        ed_public = key.public_key()[1952:]
        signature = key.ed().sign(b"message")
        self.assertTrue(vectors.ed25519_strict(ed_public, signature))
        self.assertFalse(vectors.ed25519_strict(vectors.ED25519_IDENTITY, signature))
        self.assertFalse(vectors.ed25519_strict(ed_public, vectors.ED25519_IDENTITY + signature[32:]))
        s_plus_l = (int.from_bytes(signature[32:], "little") + vectors.ED25519_L).to_bytes(32, "little")
        self.assertFalse(vectors.ed25519_strict(ed_public, signature[:32] + s_plus_l))
        # y = 2 has no x on the curve.
        undecodable = (2).to_bytes(32, "little")
        self.assertIsNone(vectors.ed25519_decode(undecodable))
        self.assertFalse(vectors.ed25519_strict(undecodable, signature))
        self.assertIsNone(vectors.ed25519_decode(b"short"))
        # Non-canonical encodings (y >= p) are refused as the key and as R,
        # even where y reduced modulo p would name a usable point.
        for offset in range(19):
            noncanonical = (vectors.ED25519_P + offset).to_bytes(32, "little")
            self.assertFalse(vectors.ed25519_strict(noncanonical, signature), offset)
            self.assertFalse(vectors.ed25519_strict(ed_public, noncanonical + signature[32:]), offset)
        self.assertFalse(vectors.ed25519_strict(ed_public[:31], signature))

    def test_reference_verifier_refuses_wrong_lengths_and_unknown_algorithms(self) -> None:
        key = vectors.KEYS[0]
        message = b"agentciv-bbs-v1"
        signature = key.sign(message)
        self.assertTrue(vectors.reference_verify("ed25519+ml-dsa-65", key.public_key(), signature, message))
        self.assertFalse(vectors.reference_verify("ed25519+ml-dsa-65", key.public_key()[:-1], signature, message))
        self.assertFalse(vectors.reference_verify("ml-dsa-65", key.public_key(), signature, message))
        self.assertFalse(vectors.reference_verify("ed25519", key.public_key()[:31], signature[:64], message))
        self.assertFalse(vectors.reference_verify("rsa", key.public_key(), signature, message))
        with self.assertRaises(ValueError):
            vectors.Construction(application_context=bytes(256)).representative(message)
        spec = vectors.specs()[0]
        with self.assertRaises(ValueError):
            vectors.sent(vectors.Spec(**{**spec.__dict__, "transform": "unknown"}), signature, key.public_key())
        self.assertIsNone(vectors.canonical_b64decode("YQ"))
        self.assertIsNone(vectors.canonical_b64decode("é"))


if __name__ == "__main__":
    unittest.main()
