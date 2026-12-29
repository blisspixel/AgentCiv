"""Tests exercising all Python offline verifiers against repo vectors, fixtures, loopback hosts, and Rust CLIs."""

from __future__ import annotations

import base64
from contextlib import redirect_stderr, redirect_stdout
from datetime import datetime, timedelta, timezone
import hashlib
from http.server import BaseHTTPRequestHandler, HTTPServer
import io
import json
from pathlib import Path
import shutil
import socket
import subprocess
import sys
import tempfile
import threading
import time
from typing import Any, Callable, Mapping
import unittest
from unittest import mock
import urllib.request

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(Path(__file__).resolve().parent))
import sign_request  # noqa: E402
import verify_artifacts as va  # noqa: E402
import walk  # noqa: E402

VECTORS = ROOT / "conformance" / "vectors"
FIXTURES = ROOT / "conformance" / "fixtures"


def _load_json(path: Path) -> Any:
    return json.loads(path.read_text(encoding="utf-8"))


def _as_unix(value: int | str) -> int:
    return value if isinstance(value, int) else va.parse_utc_seconds(value)


def _with_suffix_spaces(text: str, spaces: object) -> bytes:
    if isinstance(spaces, int) and spaces > 0:
        text = text + (" " * spaces)
    return text.encode("utf-8")


def _reserve_loopback_port() -> int:
    with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as sock:
        sock.bind(("127.0.0.1", 0))
        return int(sock.getsockname()[1])


def _run_cli(exe: Path, args: list[str], cwd: Path | None = None) -> subprocess.CompletedProcess[str]:
    return subprocess.run(
        [str(exe), *args],
        cwd=cwd or ROOT,
        capture_output=True,
        text=True,
        check=False,
    )


def _http_get_json(url: str, headers: Mapping[str, str] | None = None) -> Any:
    req = urllib.request.Request(url, headers=dict(headers or {}))
    with urllib.request.urlopen(req, timeout=10) as resp:
        return json.loads(resp.read().decode("utf-8"))


class OfflineVerifiersVectorTests(unittest.TestCase):
    def test_archive_bundle_valid_invalid_exact_int_and_inspect(self) -> None:
        valid_raw = (FIXTURES / "valid" / "archive-bundle.json").read_text(encoding="utf-8")
        info = va.inspect_bundle(valid_raw)
        self.assertTrue(info["valid"])
        self.assertEqual(info["world"], "civ:archive-demo")
        self.assertEqual(info["copy_integrity"], "matched")
        self.assertEqual(info["source_authenticity"], "unverified")
        self.assertFalse(info["authority_transferred"])
        self.assertGreaterEqual(info["entry_count"], 1)
        self.assertEqual(len(info["events"]), info["entry_count"])
        self.assertIsInstance(info["relations"], list)
        self.assertEqual(len(info["root_digest_sha256"]), 64)

        tampered_obj = json.loads(valid_raw)
        tampered_obj["entries"][0]["record_utf8"] += " "
        with self.assertRaises(va.VerificationError) as ctx:
            va.validate_bundle(json.dumps(tampered_obj))
        self.assertEqual(ctx.exception.code, "digest_mismatch")

        # Verify fractional JSON integer lexemes and > 2^53 - 1 integers fail closed.
        clean_obj = json.loads(valid_raw)
        rec_template = json.loads(clean_obj["entries"][0]["record_utf8"])
        for bad_seq_val in (1.5, 9007199254740992):
            mut_rec = dict(rec_template, sequence=bad_seq_val)
            raw_mut = json.dumps(mut_rec)
            mut_bundle = dict(clean_obj)
            mut_bundle["entries"] = [{
                "event_id": rec_template["id"],
                "sha256": va.sha256_hex(raw_mut.encode("utf-8")),
                "record_utf8": raw_mut,
            }]
            with self.assertRaises(va.VerificationError):
                va.validate_bundle(json.dumps(mut_bundle))

        # Verify record UTF-8 limit (MAX_RECORD_BYTES = 16_000) and entry limit (MAX_ENTRIES = 256).
        huge_rec = json.dumps({"padding": "\U0001f600" * 5000}, ensure_ascii=False)
        over_rec_bundle = json.loads(valid_raw)
        over_rec_bundle["entries"] = [{
            "event_id": "ev:huge",
            "sha256": va.sha256_hex(huge_rec.encode("utf-8")),
            "record_utf8": huge_rec,
        }]
        with self.assertRaises(va.VerificationError) as ctx:
            va.validate_bundle(json.dumps(over_rec_bundle))
        self.assertEqual(ctx.exception.code, "record_too_large")

        many_entries = [dict(clean_obj["entries"][0]) for _ in range(va.MAX_ENTRIES + 1)]
        over_entries_bundle = json.loads(valid_raw)
        over_entries_bundle["entries"] = many_entries
        with self.assertRaises(va.VerificationError) as ctx:
            va.validate_bundle(json.dumps(over_entries_bundle))
        self.assertIn(ctx.exception.code, ("invalid_bundle", "entry_limit"))

        invalid_dir = FIXTURES / "invalid" / "archive-bundle"
        bad_files = sorted(invalid_dir.glob("*.json"))
        self.assertGreaterEqual(len(bad_files), 8)
        for path in bad_files:
            with self.subTest(fixture=path.name):
                with self.assertRaises(va.VerificationError):
                    va.validate_bundle(path.read_text(encoding="utf-8"))

    def test_archive_seal_crypto_vectors_rfc_and_acvp(self) -> None:
        data = _load_json(VECTORS / "archive-seal-crypto-vectors.json")
        for case in data["positive"]:
            with self.subTest(case=case["id"]):
                seal_text = json.dumps(case["seal"])
                report = va.verify_archive_seal(seal_text)
                self.assertEqual(report["preimage_sha256"], case["preimage_sha256"])
                inspected = va.inspect_archive_seal(seal_text)
                self.assertTrue(inspected["cryptographic_signature_verified"])
                self.assertEqual(inspected["cryptographic_verification"], "verified")

        for case in data["negative"]:
            with self.subTest(case=case["id"]):
                expected = case.get("expected_structural_error") or case.get("expected_cryptographic_error")
                seal_text = json.dumps(case["seal"])
                with self.assertRaises(va.VerificationError) as ctx:
                    va.verify_archive_seal(seal_text)
                self.assertEqual(ctx.exception.code, expected)
                if case.get("expected_structural_error") is None:
                    inspected = va.inspect_archive_seal(seal_text)
                    self.assertFalse(inspected["cryptographic_signature_verified"])
                    self.assertEqual(inspected["cryptographic_verification"], "failed")
                    self.assertEqual(inspected["cryptographic_verification_error"], expected)

        for t in data["rfc8032_ed25519"]["tests"]:
            with self.subTest(rfc8032=t["name"]):
                va._verify_ed25519_raw(
                    bytes.fromhex(t["public_key_hex"]),
                    bytes.fromhex(t["message_hex"]),
                    bytes.fromhex(t["signature_hex"]),
                )

        r10073 = data["rfc10073_appendix_e"]
        ctx_bytes = base64.b64decode(r10073["ctx"])
        msg_bytes = base64.b64decode(r10073["m"])
        for t in r10073["tests"]:
            with self.subTest(rfc10073=t["tcId"]):
                pk = base64.b64decode(t["pk"])
                for sig_key, ctx_arg in (("s", b""), ("sWithContext", ctx_bytes)):
                    sig = base64.b64decode(t[sig_key])
                    if t["tcId"] == "id-MLDSA65-Ed25519-SHA512":
                        rep = va._composite_representative(msg_bytes, ctx_arg)
                        va._verify_ed25519_raw(pk[1952:], rep, sig[3309:])
                        va._verify_mldsa65_raw(pk[:1952], rep, sig[:3309], context=sign_request.COMPOSITE_LABEL)
                    else:
                        va._verify_mldsa65_raw(pk, msg_bytes, sig, context=ctx_arg)

        acvp = _load_json(VECTORS / "slh-dsa-sha2-128s-acvp-subset.json")
        for group in acvp["sigGen"]["deterministic"] + acvp["sigGen"]["hedged"]:
            tests = group.get("tests", [group])
            for g in tests:
                pk_hex = g.get("pk") or group["pk"]
                va._verify_slh_dsa_sha2_128s_raw(
                    bytes.fromhex(pk_hex),
                    bytes.fromhex(g["message"]),
                    bytes.fromhex(g["signature"]),
                    context=bytes.fromhex(g.get("context", "")),
                )
        for group in ([acvp["sigVer"]] if isinstance(acvp["sigVer"], dict) else acvp["sigVer"]):
            for tv in group["tests"]:
                pk_hex = tv.get("pk") or group["pk"]
                args = (bytes.fromhex(pk_hex), bytes.fromhex(tv["message"]), bytes.fromhex(tv["signature"]))
                ctx_arg = bytes.fromhex(tv.get("context", ""))
                if tv["testPassed"]:
                    va._verify_slh_dsa_sha2_128s_raw(*args, context=ctx_arg)
                else:
                    with self.assertRaises(va.VerificationError):
                        va._verify_slh_dsa_sha2_128s_raw(*args, context=ctx_arg)

        # Fail-closed unsupported_algorithm when ML-DSA is unavailable or alg is unknown.
        mldsa_seal = next(c for c in data["positive"] if c["alg"] == sign_request.ML_DSA_65)
        with mock.patch.object(sign_request, "ml_dsa_available", return_value=False):
            with self.assertRaises(va.VerificationError) as ctx:
                va.verify_archive_seal(json.dumps(mldsa_seal["seal"]))
            self.assertEqual(ctx.exception.code, "unsupported_algorithm")
            insp = va.inspect_archive_seal(json.dumps(mldsa_seal["seal"]))
            self.assertEqual(insp["cryptographic_verification"], "unsupported_algorithm")

    def test_archive_seal_renewal_anchors_chains_and_policy_failures(self) -> None:
        data = _load_json(VECTORS / "archive-seal-renewal-vectors.json")
        trust = data["chain_cases"][0]["policy"]["time_anchor_trust"]
        for case in data["anchor_cases"]:
            with self.subTest(anchor=case["id"]):
                seal = json.loads(case["seal"]) if isinstance(case["seal"], str) else case["seal"]
                preimage = (
                    f"agentciv-archive-seal-v1\n{seal['bundle_sha256']}\n{seal['root_digest_sha256']}\n"
                    f"{seal['alg']}\n{seal['key_id']}\n{seal['sealed_at']}\n"
                )
                pre_sha = va.sha256_hex(preimage.encode("utf-8"))
                expected = case["expected_time_anchor_verification"]
                if expected == "verified":
                    status, atts, err = va.evaluate_time_anchor(seal.get("time_anchor"), pre_sha, trust)
                    self.assertEqual(status, "verified")
                    self.assertIsNone(err)
                    self.assertEqual(
                        [(a["signer"], a["existed_no_later_than"]) for a in atts],
                        [(e["signer"], e["existed_no_later_than"]) for e in case["expected_attestations"]],
                    )
                elif expected in ("authority_untrusted", "kind_unsupported"):
                    status, _, err = va.evaluate_time_anchor(seal.get("time_anchor"), pre_sha, trust)
                    self.assertEqual(status, expected)
                    self.assertEqual(err, case["expected_error"])
                else:
                    with self.assertRaises(va.VerificationError) as ctx:
                        va.evaluate_time_anchor(seal.get("time_anchor"), pre_sha, trust)
                    self.assertEqual(ctx.exception.code, case["expected_error"])

        # RFC 10049 Appendix B non-delegated/short-key refusals via raw concatenated req + resp packets.
        for item in data["rfc10049_appendix_b"]["responses"]:
            with self.subTest(rfc10049=item["id"]):
                req = base64.b64decode(item["request_b64"])
                req_payload = req[12:] if req.startswith(b"ROUGHTIM") else req
                nonce = va._parse_rt_msg(req_payload)[va._rt_tag(b"NONC")]
                resp = base64.b64decode(item["response_b64"])
                pub = base64.b64decode(item["public_key_b64"])
                with self.assertRaises(va.VerificationError) as ctx:
                    va._verify_roughtime_anchor(item["id"], nonce[:32], 0, req + resp, {item["id"]: pub})
                self.assertEqual(ctx.exception.code, item["expected_error"])

        # Roughtime parser must never raise KeyError/struct.error on missing/truncated tags or missing VERS.
        sample_rt = next(c for c in data["anchor_cases"] if c["id"] == "roughtime-anchor-verified")
        sample_seal = json.loads(sample_rt["seal"]) if isinstance(sample_rt["seal"], str) else sample_rt["seal"]
        sample_pre = (
            f"agentciv-archive-seal-v1\n{sample_seal['bundle_sha256']}\n{sample_seal['root_digest_sha256']}\n"
            f"{sample_seal['alg']}\n{sample_seal['key_id']}\n{sample_seal['sealed_at']}\n"
        )
        rt_pub_map = {s["name"]: base64.b64decode(s["public_key_b64"]) for s in trust["roughtime_servers"]}

        def _rt_pack(pairs: list[tuple[bytes, bytes]]) -> bytes:
            sorted_pairs = sorted((va._rt_tag(k), v) for k, v in pairs)
            msg = bytearray(len(sorted_pairs).to_bytes(4, "little"))
            off = 0
            for _, v in sorted_pairs[:-1]:
                off += len(v)
                msg.extend(off.to_bytes(4, "little"))
            for tag, _ in sorted_pairs:
                msg.extend(tag.to_bytes(4, "little"))
            for _, v in sorted_pairs:
                msg.extend(v)
            return b"ROUGHTIM" + len(msg).to_bytes(4, "little") + bytes(msg)

        req_ok = _rt_pack([(b"VER", (1).to_bytes(4, "little")), (b"TYPE", (0).to_bytes(4, "little")), (b"NONC", bytes.fromhex(va.sha256_hex(sample_pre.encode("utf-8"))))])
        bad_srep = _rt_pack([(b"VER", (1).to_bytes(4, "little")), (b"RADI", (1).to_bytes(4, "little")), (b"MIDP", (0).to_bytes(8, "little")), (b"ROOT", bytes(32))])[12:]
        bad_resp_missing_vers = _rt_pack([(b"TYPE", (1).to_bytes(4, "little")), (b"NONC", bytes.fromhex(va.sha256_hex(sample_pre.encode("utf-8")))), (b"SREP", bad_srep), (b"CERT", req_ok[12:]), (b"SIG", bytes(64))])
        with self.assertRaises(va.VerificationError) as ctx:
            va._verify_roughtime_anchor("roughtime.example", bytes.fromhex(va.sha256_hex(sample_pre.encode("utf-8"))), 0, req_ok + bad_resp_missing_vers, rt_pub_map)
        self.assertEqual(ctx.exception.code, "time_anchor_proof_malformed")

        for case in data["chain_cases"]:
            with self.subTest(chain=case["id"]):
                exp = case["expected"]
                if "error" in exp:
                    with self.assertRaises(va.VerificationError) as ctx:
                        va.verify_seal_renewal_chain(case["files"], policy=case["policy"])
                    self.assertEqual(ctx.exception.code, exp["error"])
                else:
                    rep = va.verify_seal_renewal_chain(case["files"], policy=case["policy"])
                    self.assertEqual(rep["policy_satisfied"], exp["policy_satisfied"])
                    for got_l, exp_l in zip(rep["links"], exp["links"]):
                        self.assertEqual(got_l["policy_status"], exp_l["policy_status"])
                        self.assertEqual(got_l["protected_by_link"], exp_l.get("protected_by_link"))
                        self.assertEqual(got_l["policy_failure"], exp_l.get("policy_failure"))

        # Refuse weak-algorithm or required-key policies on verify_archive_seal, and >16 renewals on chain.
        pos_seal = json.dumps(_load_json(VECTORS / "archive-seal-crypto-vectors.json")["positive"][0]["seal"])
        weak_pol = next(c["policy"] for c in data["chain_cases"] if c["policy"].get("weak_algorithms"))
        with self.assertRaises(va.VerificationError) as ctx:
            va.verify_archive_seal(pos_seal, policy=weak_pol)
        self.assertEqual(ctx.exception.code, "weak_algorithm_policy_requires_verify_seal_chain")

        with self.assertRaises(va.VerificationError) as ctx:
            va.verify_seal_renewal_chain([pos_seal] * (va.MAX_RENEWALS + 2))
        self.assertEqual(ctx.exception.code, "renewal_chain_too_long")

    def test_archive_seal_set_vectors_and_limits(self) -> None:
        data = _load_json(VECTORS / "archive-seal-set-vectors.json")
        for case in data["cases"]:
            with self.subTest(case=case["id"]):
                rep = va.verify_seal_set(case["members"], policy=case["policy"])
                exp = case["expected"]
                self.assertEqual(rep["policy_satisfied"], exp["policy_satisfied"])
                self.assertEqual(rep["failures"], exp["failures"])
                self.assertEqual(rep["strong_required_keys"], exp["strong_required_keys"])
                for gm, em in zip(rep["members"], exp["members"]):
                    self.assertEqual(gm["status"], em["status"])
                    self.assertEqual(gm["error"], em["error"])
                    self.assertEqual(gm["error_link"], em["error_link"])
                    self.assertEqual(gm["pinned"], em["pinned"])
                for gk, ek in zip(rep["required_keys"], exp["required_keys"]):
                    self.assertEqual(gk["status"], ek["status"])
                    self.assertEqual(gk["member"], ek["member"])
                    self.assertEqual(gk["link"], ek["link"])

        no_req_pol = {"policy_version": "agentciv-archive-seal-policy/0.1-draft"}
        with self.assertRaises(va.VerificationError) as ctx:
            va.verify_seal_set(data["cases"][0]["members"], policy=no_req_pol)
        self.assertEqual(ctx.exception.code, "seal_set_policy_without_required_keys")

        with self.assertRaises(va.VerificationError) as ctx:
            va.verify_seal_set([], policy=data["cases"][0]["policy"])
        self.assertEqual(ctx.exception.code, "seal_set_member_count")

        with self.assertRaises(va.VerificationError) as ctx:
            va.verify_seal_set(data["cases"][0]["members"] * 9, policy=data["cases"][0]["policy"])
        self.assertEqual(ctx.exception.code, "seal_set_member_count")

        # Cross-member bundle mismatch must fail closed even when bundle_text is omitted.
        from cryptography.hazmat.primitives.asymmetric import ed25519
        k1 = ed25519.Ed25519PrivateKey.generate()
        k2 = ed25519.Ed25519PrivateKey.generate()

        def _make_seal(priv: ed25519.Ed25519PrivateKey, bsha: str, rsha: str) -> str:
            pub = priv.public_key().public_bytes_raw()
            kid = sign_request.key_id("ed25519", pub)
            ts = "2026-12-01T00:00:00Z"
            pre = f"agentciv-archive-seal-v1\n{bsha}\n{rsha}\ned25519\n{kid}\n{ts}\n".encode("utf-8")
            return json.dumps({
                "seal_version": "agentciv-archive-seal/0.1-draft",
                "bundle_sha256": bsha,
                "root_digest_sha256": rsha,
                "preimage_version": "agentciv-archive-seal-v1",
                "alg": "ed25519",
                "key_id": kid,
                "pubkey_b64": base64.b64encode(pub).decode("ascii"),
                "signature_b64": base64.b64encode(priv.sign(pre)).decode("ascii"),
                "sealed_at": ts,
            })

        s_a = _make_seal(k1, "1" * 64, "2" * 64)
        s_b = _make_seal(k2, "3" * 64, "4" * 64)
        cross_pol = {
            "policy_version": "agentciv-archive-seal-policy/0.1-draft",
            "evaluation_time": "2026-12-02T00:00:00Z",
            "required_seal_keys": [
                {"alg": "ed25519", "key_id": sign_request.key_id("ed25519", k1.public_key().public_bytes_raw())},
                {"alg": "ed25519", "key_id": sign_request.key_id("ed25519", k2.public_key().public_bytes_raw())},
            ],
        }
        cross_rep = va.verify_seal_set([[s_a], [s_b]], bundle_text=None, policy=cross_pol)
        self.assertFalse(cross_rep["policy_satisfied"])
        self.assertEqual(cross_rep["failures"], ["seal_set_member_failed", "seal_set_incomplete"])
        self.assertEqual(cross_rep["members"][1]["error"], "bundle_digest_mismatch")

    def test_file_seal_vectors_and_pinning_failures(self) -> None:
        data = _load_json(VECTORS / "file-seal-vectors.json")
        subject_bytes = data["subject"]["utf8"].encode("utf-8")
        for item in data["seals"]:
            with self.subTest(seal=item["id"]):
                checked = va.check_file_seal(
                    subject_bytes,
                    item["file_utf8"],
                    expected_purpose="agentciv-release-manifest",
                    expected_subject_name="SHA256SUMS",
                )
                self.assertTrue(checked["verified"])
                self.assertFalse(checked["key_trusted"])

                verified = va.verify_file_seal(
                    subject_bytes,
                    item["file_utf8"],
                    expected_purpose="agentciv-release-manifest",
                    expected_subject_name="SHA256SUMS",
                    trusted_key_ids=[checked["key_id"]],
                )
                self.assertTrue(verified["key_trusted"])

        sample_seal = data["seals"][0]["file_utf8"]
        with self.assertRaises(va.VerificationError) as ctx:
            va.verify_file_seal(b"wrong bytes", sample_seal)
        self.assertEqual(ctx.exception.code, "subject_length_mismatch")

        with self.assertRaises(va.VerificationError) as ctx:
            va.verify_file_seal(subject_bytes, sample_seal, trusted_key_ids=[])
        self.assertEqual(ctx.exception.code, "no_trusted_key")

        with self.assertRaises(va.VerificationError) as ctx:
            va.verify_file_seal(subject_bytes, sample_seal, trusted_key_ids=["0" * 64])
        self.assertEqual(ctx.exception.code, "key_not_trusted")

        with self.assertRaises(va.VerificationError) as ctx:
            va.verify_file_seal(subject_bytes, sample_seal, expected_purpose="agentciv-release-key-statement")
        self.assertEqual(ctx.exception.code, "purpose_mismatch")

        with self.assertRaises(va.VerificationError) as ctx:
            va.verify_file_seal(subject_bytes, sample_seal, expected_subject_name="OTHER")
        self.assertEqual(ctx.exception.code, "subject_name_mismatch")

        long_note_seal = json.loads(sample_seal)
        long_note_seal["signer_note"] = "\U0001f600" * 100
        with self.assertRaises(va.VerificationError) as ctx:
            va.verify_file_seal(subject_bytes, json.dumps(long_note_seal))
        self.assertEqual(ctx.exception.code, "signer_note_too_large")

    def test_all_valid_and_invalid_conformance_fixtures(self) -> None:
        valid_checks: list[tuple[str, Callable[[bytes], Any]]] = [
            ("archive-bundle.json", lambda b: va.validate_bundle(b.decode("utf-8"))),
            ("archive-seal.json", lambda b: va.inspect_archive_seal(b.decode("utf-8"))),
            ("archive-seal-renewal.json", lambda b: va.validate_against_schema("archive-seal-renewal.schema.json", json.loads(b), "invalid_renewal_schema")),
            ("archive-seal-policy.json", lambda b: va.parse_seal_policy(b)),
            ("file-seal.json", lambda b: va.validate_against_schema("file-seal.schema.json", json.loads(b), "invalid_file_seal_schema")),
            ("peer-list.json", lambda b: va.parse_peer_list(b)),
            ("room-key-rotations.json", lambda b: va.parse_room_key_rotations(b)),
            ("peer-referral.json", lambda b: va.validate_against_schema("peer-referral.schema.json", json.loads(b), "invalid_referral_schema")),
            ("peer-referral-revocation.json", lambda b: va.validate_against_schema("peer-referral-revocation.schema.json", json.loads(b), "invalid_revocation_schema")),
            ("webfinger-jrd.json", lambda b: va.inspect_webfinger(b.decode("utf-8"))),
            ("checkpoint-head.json", lambda b: va.validate_against_schema("checkpoint-head.schema.json", json.loads(b), "invalid_signed_head")),
        ]
        for filename, checker in valid_checks:
            with self.subTest(valid_fixture=filename):
                checker((FIXTURES / "valid" / filename).read_bytes())

        dummy_policy: dict[str, Any] = {
            "world_id": "civ:invalid-test",
            "host_key_ids": ["0" * 64],
            "witness_key_ids": [],
            "witness_threshold": 0,
            "now": 0,
            "max_age_seconds": 3600,
        }
        invalid_checks: list[tuple[str, Callable[[bytes], Any]]] = [
            ("archive-bundle", lambda b: va.validate_bundle(b.decode("utf-8"))),
            ("archive-seal", lambda b: va.verify_archive_seal(b.decode("utf-8"))),
            ("archive-seal-policy", lambda b: va.parse_seal_policy(b)),
            ("archive-seal-renewal", lambda b: va.verify_seal_renewal_chain([b.decode("utf-8")])),
            ("file-seal", lambda b: va.verify_file_seal(b"x", b.decode("utf-8"))),
            ("peer-list", lambda b: va.verify_peer_list(b, now=0)),
            ("room-key-rotations", lambda b: va.verify_room_key_rotations(b, now=0)),
            ("peer-referral", lambda b: va.verify_referral(b, now=0, trusted_key_ids=["0" * 64])),
            ("peer-referral-revocation", lambda b: va.verify_referral_revocations(b, now=0, trusted_key_ids=["0" * 64])),
            ("webfinger-jrd", lambda b: va.inspect_webfinger(b.decode("utf-8"))),
            ("checkpoint-head", lambda b: va.verify_checkpoint_head(b, policy=dummy_policy)),
        ]
        for dirname, checker in invalid_checks:
            files = sorted((FIXTURES / "invalid" / dirname).glob("*.json"))
            self.assertGreaterEqual(len(files), 3)
            for path in files:
                with self.subTest(invalid_dir=dirname, fixture=path.name):
                    with self.assertRaises(va.VerificationError):
                        checker(path.read_bytes())

    def test_peer_list_and_room_key_rotation_vectors(self) -> None:
        pl_data = _load_json(VECTORS / "peer-list-vectors.json")
        pl_by_id = {c["id"]: c for c in pl_data["cases"]}
        for case in pl_data["cases"]:
            with self.subTest(peer_list=case["id"]):
                opts = case["options"]
                now_unix = _as_unix(opts["now"])
                prev_id = opts.get("previous_case")
                prev_bytes = pl_by_id[prev_id]["list_json"].encode("utf-8") if prev_id else None
                raw = _with_suffix_spaces(case["list_json"], case.get("list_json_suffix_spaces"))
                exp = case["expected"]
                if exp["valid"]:
                    rep = va.verify_peer_list(
                        raw,
                        now=now_unix,
                        origin=opts.get("expect_origin"),
                        trusted_key_ids=opts.get("trusted_key_ids") or (),
                        previous=prev_bytes,
                    )
                    self.assertEqual(rep["content_sha256"], exp["content_sha256"])
                    self.assertEqual(rep["sequence"], exp["sequence"])
                else:
                    with self.assertRaises(va.VerificationError) as ctx:
                        va.verify_peer_list(
                            raw,
                            now=now_unix,
                            origin=opts.get("expect_origin"),
                            trusted_key_ids=opts.get("trusted_key_ids") or (),
                            previous=prev_bytes,
                        )
                    self.assertEqual(ctx.exception.code, exp["error"])

        rot_data = _load_json(VECTORS / "room-key-rotation-vectors.json")
        rot_by_id = {c["id"]: c for c in rot_data["cases"]}
        for case in rot_data["cases"]:
            with self.subTest(rotation=case["id"]):
                opts = case["options"]
                now_unix = _as_unix(opts["now"])
                prev_id = opts.get("previous_case")
                prev_bytes = rot_by_id[prev_id]["document_json"].encode("utf-8") if prev_id else None
                raw = _with_suffix_spaces(case["document_json"], case.get("document_json_suffix_spaces"))
                exp = case["expected"]
                if exp["valid"]:
                    rep = va.verify_room_key_rotations(
                        raw,
                        now=now_unix,
                        world_id=opts.get("expect_world_id"),
                        origin=opts.get("expect_origin"),
                        current_key_ids=opts.get("current_key_ids"),
                        trusted_key_ids=opts.get("trusted_key_ids") or (),
                        previous=prev_bytes,
                    )
                    self.assertEqual(rep["head_key_ids"], exp["head_key_ids"])
                    self.assertEqual(rep["last_sequence"], exp["last_sequence"])
                    self.assertEqual(rep["anchor_sequence"], exp["anchor_sequence"])
                else:
                    with self.assertRaises(va.VerificationError) as ctx:
                        va.verify_room_key_rotations(
                            raw,
                            now=now_unix,
                            world_id=opts.get("expect_world_id"),
                            origin=opts.get("expect_origin"),
                            current_key_ids=opts.get("current_key_ids"),
                            trusted_key_ids=opts.get("trusted_key_ids") or (),
                            previous=prev_bytes,
                        )
                    self.assertEqual(ctx.exception.code, exp["error"])

    def test_referral_revocation_vectors_seen_ledger_and_rollback(self) -> None:
        ref_data = _load_json(VECTORS / "peer-referral-vectors.json")
        for case in ref_data["cases"]:
            with self.subTest(referral=case["id"]):
                opts = case["options"]
                now_unix = _as_unix(opts["now"])
                ledger_bytes = (
                    opts["seen_ledger_json"].encode("utf-8")
                    if opts.get("seen_ledger_json") is not None
                    else None
                )
                exp = case["expected"]
                raw = _with_suffix_spaces(case["referral_json"], case.get("referral_json_suffix_spaces"))
                if exp["valid"]:
                    rep = va.verify_referral(
                        raw,
                        now=now_unix,
                        trusted_key_ids=opts["trusted_key_ids"],
                        audiences=opts["audiences"],
                        require_audience=opts["require_audience"],
                        seen_ledger_bytes=ledger_bytes,
                    )
                    self.assertEqual(rep["signed_sha256"], exp["signed_sha256"])
                    self.assertFalse(rep["access_granted"])
                    self.assertFalse(rep["endpoint_contacted"])
                else:
                    with self.assertRaises(va.VerificationError) as ctx:
                        va.verify_referral(
                            raw,
                            now=now_unix,
                            trusted_key_ids=opts["trusted_key_ids"],
                            audiences=opts["audiences"],
                            require_audience=opts["require_audience"],
                            seen_ledger_bytes=ledger_bytes,
                        )
                    self.assertEqual(ctx.exception.code, exp["error"])

        # Seen-ledger update + replay rejection + expiry pruning.
        valid_case = ref_data["cases"][0]
        opts0 = valid_case["options"]
        now0 = _as_unix(opts0["now"])
        rep0 = va.verify_referral(
            valid_case["referral_json"].encode("utf-8"),
            now=now0,
            trusted_key_ids=opts0["trusted_key_ids"],
            audiences=opts0["audiences"],
            require_audience=opts0["require_audience"],
        )
        updated_ledger = va.record_seen(None, rep0["seen_entry"], now=now0)
        with self.assertRaises(va.VerificationError) as ctx:
            va.verify_referral(
                valid_case["referral_json"].encode("utf-8"),
                now=now0,
                trusted_key_ids=opts0["trusted_key_ids"],
                audiences=opts0["audiences"],
                require_audience=opts0["require_audience"],
                seen_ledger_bytes=updated_ledger,
            )
        self.assertEqual(ctx.exception.code, "referral_replayed")

        # Expired seen-entry is pruned on record_seen at later timestamp.
        pruned = va.record_seen(
            updated_ledger,
            {**rep0["seen_entry"], "referral_id": "11111111-1111-4111-8111-111111111111"},
            now=va.parse_utc_seconds(rep0["expires_at"]) + 1,
        )
        self.assertEqual(len(json.loads(pruned)["entries"]), 1)

        rev_data = _load_json(VECTORS / "peer-referral-revocation-vectors.json")
        for case in rev_data["cases"]:
            with self.subTest(revocation=case["id"]):
                opts = case["options"]
                now_unix = _as_unix(opts["now"])
                exp = case["expected"]
                raw = case["revocation_json"].encode("utf-8")
                if exp["valid"]:
                    rep = va.verify_referral_revocations_with_previous(
                        raw,
                        now=now_unix,
                        trusted_key_ids=opts["trusted_key_ids"],
                    )
                    if "signed_sha256" in exp:
                        self.assertEqual(rep["signed_sha256"], exp["signed_sha256"])
                    self.assertEqual(rep["revoked_referral_ids"], exp["revoked_referral_ids"])
                else:
                    with self.assertRaises(va.VerificationError) as ctx:
                        va.verify_referral_revocations_with_previous(
                            raw,
                            now=now_unix,
                            trusted_key_ids=opts["trusted_key_ids"],
                        )
                    self.assertEqual(ctx.exception.code, exp["error"])

        # Empty trusted_key_ids on revocations fails closed with referral_pin_required.
        with self.assertRaises(va.VerificationError) as ctx:
            va.verify_referral_revocations(
                rev_data["cases"][0]["revocation_json"].encode("utf-8"),
                now=_as_unix(rev_data["cases"][0]["options"]["now"]),
                trusted_key_ids=[],
            )
        self.assertEqual(ctx.exception.code, "referral_pin_required")

    def test_checkpoint_notes_consistency_inclusion_heads_and_split_view(self) -> None:
        cp_data = _load_json(VECTORS / "checkpoint-head-vectors.json")
        for case in cp_data["cases"]:
            with self.subTest(checkpoint=case["id"]):
                head_bytes = json.dumps(case["head"]).encode("utf-8")
                exp = case["expected"]
                if exp["valid"]:
                    rep = va.verify_checkpoint_head(head_bytes, policy=case["policy"])
                    self.assertEqual(rep["origin"], exp["origin"])
                    if "preimage_hex" in exp:
                        self.assertEqual(rep["preimage_hex"], exp["preimage_hex"])
                        self.assertEqual(rep["preimage_sha256"], exp["preimage_sha256"])
                else:
                    with self.assertRaises(va.VerificationError) as ctx:
                        va.verify_checkpoint_head(head_bytes, policy=case["policy"])
                    self.assertEqual(ctx.exception.code, exp["error"])

        # RFC 9162 tree hashing, c2sp note formatting/parsing, inclusion, and consistency proofs.
        leaves = [va.checkpoint_leaf_hash(f"leaf-{i}".encode("utf-8")) for i in range(6)]
        root3 = va.checkpoint_root_hash(leaves[:3])
        root6 = va.checkpoint_root_hash(leaves)
        note3 = va.format_checkpoint("agentciv/civ:tree-test", 3, root3)
        note6 = va.format_checkpoint("agentciv/civ:tree-test", 6, root6)
        parsed3 = va.parse_checkpoint(note3)
        self.assertEqual(parsed3["tree_size"], 3)
        self.assertEqual(parsed3["root_hash_sha256"], root3.hex())

        with self.assertRaises(va.VerificationError):
            va.parse_checkpoint("agentciv/civ:tree-test\n03\n" + base64.b64encode(root3).decode("ascii") + "\n")

        # Build consistency proof 3 -> 6 and inclusion proof for leaf 4 in tree of size 6.
        h01 = va.checkpoint_node_hash(leaves[0], leaves[1])
        h45 = va.checkpoint_node_hash(leaves[4], leaves[5])
        # Consistency(3, 6): [leaves[2], leaves[3], h01, h45]
        cons_proof = [leaves[2], leaves[3], h01, h45]
        va.verify_checkpoint_consistency(note3, note6, cons_proof)
        with self.assertRaises(va.VerificationError) as ctx:
            va.verify_checkpoint_consistency(note6, note3, [])
        self.assertEqual(ctx.exception.code, "checkpoint_rollback")

        with self.assertRaises(va.VerificationError) as ctx:
            va.verify_checkpoint_consistency(
                va.format_checkpoint("agentciv/civ:tree-test", 3, b"\x11" * 32),
                note3,
                [],
            )
        self.assertEqual(ctx.exception.code, "equivocation")

        # Inclusion proof for leaf 4 (in size 6, split=4): right subtree is [leaves[4], leaves[5]], sibling left root is h03.
        # In leaves[4..6]: sibling of leaf 4 is leaves[5], then parent is h45 whose left sibling is h03 + leaves[3]?
        # Wait: tree(6) = node(node(h01, node(leaves[2], leaves[3])), h45)!
        h23 = va.checkpoint_node_hash(leaves[2], leaves[3])
        h03_full = va.checkpoint_node_hash(h01, h23)
        va.verify_checkpoint_inclusion(note6, 4, leaves[4], [leaves[5], h03_full])
        with self.assertRaises(va.VerificationError):
            va.verify_checkpoint_inclusion(note6, 4, leaves[4], [leaves[3], h03_full])

        # compare_signed_heads: same, extends, self-proving split_view, unlinked split_view.
        from cryptography.hazmat.primitives.asymmetric import ed25519
        host_key = ed25519.Ed25519PrivateKey.generate()
        host_pub = host_key.public_key().public_bytes_raw()
        host_kid = sign_request.key_id("ed25519", host_pub)
        signed_at = "2026-12-01T00:00:00Z"
        wid = "civ:split-test"
        domain = b"agentciv-checkpoint-head/0.1\x00"

        def make_head(size: int, rhash: bytes) -> dict[str, Any]:
            pre = (
                domain
                + b"\x01"
                + va._pack_len_prefixed(wid.encode("utf-8"))
                + size.to_bytes(8, "big")
                + rhash
                + va._pack_len_prefixed(signed_at.encode("ascii"))
                + va._pack_len_prefixed(b"ed25519")
                + va._pack_len_prefixed(host_kid.encode("ascii"))
            )
            return {
                "head_version": "agentciv-checkpoint-head/0.1-draft",
                "world_id": wid,
                "tree_size": size,
                "root_hash_sha256": rhash.hex(),
                "signatures": [{
                    "role": "host",
                    "alg": "ed25519",
                    "key_id": host_kid,
                    "pubkey_b64": base64.b64encode(host_pub).decode("ascii"),
                    "signature_b64": base64.b64encode(host_key.sign(pre)).decode("ascii"),
                    "signed_at": signed_at,
                }],
            }

        pol = {
            "world_id": wid,
            "scope": "http_commons",
            "host_key_ids": [host_kid],
            "witness_key_ids": [],
            "witness_threshold": 0,
            "now": va.parse_utc_seconds("2026-12-01T00:01:00Z"),
            "max_age_seconds": 3600,
        }
        # Recompute tree root3 vs tree root6 with matching origin
        h_3 = make_head(3, root3)
        h_3_fork = make_head(3, b"\xaa" * 32)
        h_6 = make_head(6, root6)
        self.assertEqual(va.compare_signed_heads(h_3, h_3, policy=pol)["relation"], "same")
        self.assertEqual(va.compare_signed_heads(h_3, h_6, policy=pol, proof=cons_proof)["relation"], "extends")
        with self.assertRaises(va.VerificationError) as ctx:
            va.compare_signed_heads(h_3, h_3_fork, policy=pol)
        self.assertEqual((ctx.exception.code, ctx.exception.detail), ("split_view", "same_size_different_roots"))
        with self.assertRaises(va.VerificationError) as ctx:
            va.compare_signed_heads(h_3, h_6, policy=pol, proof=None)
        self.assertEqual((ctx.exception.code, ctx.exception.detail), ("split_view", "no_valid_consistency_proof"))

    def test_webfinger_hygiene_and_locate_room(self) -> None:
        valid_jrd = json.dumps({
            "subject": "https://commons.example.org",
            "aliases": ["civ:garden.01"],
            "properties": {"https://agentciv.io/ns/content-trust": "untrusted_webfinger_jrd"},
            "links": [
                {"rel": va.REL_ROOM, "type": "application/json", "href": "https://commons.example.org/.well-known/agentciv"},
                {"rel": va.REL_PEERS, "type": "application/json", "href": "https://commons.example.org/.well-known/agentciv-peers.json"},
                {"rel": va.REL_ROOM_KEYS, "type": "application/json", "href": "https://commons.example.org/.well-known/agentciv-room-keys.json"},
            ],
        })
        rep = va.inspect_webfinger(valid_jrd)
        self.assertTrue(rep["valid"])
        self.assertEqual(rep["content_trust"], "untrusted_webfinger_jrd")

        for bad_href in (
            "http://commons.example.org/.well-known/agentciv",
            "http://localhost:8080/.well-known/agentciv",
            "https://10.0.0.5/.well-known/agentciv",
            "https://[64:ff9b::1.2.3.4]/.well-known/agentciv",
            "https://user:pass@commons.example.org/.well-known/agentciv",
            "https://commons.example.org:99999/.well-known/agentciv",
            "javascript:alert(1)",
            "https://commons.example.org/.well-known/agentciv?foo=bar",
        ):
            bad_jrd = json.dumps({
                "subject": "https://commons.example.org",
                "links": [{"rel": va.REL_ROOM, "href": bad_href}],
            })
            with self.assertRaises(va.VerificationError):
                va.inspect_webfinger(bad_jrd)

        with self.assertRaises(va.VerificationError):
            va.inspect_webfinger(json.dumps({"subject": "civ:a\u0085b", "links": []}))

        # locate_room over loopback server + failure cases
        jrd_map: dict[str, bytes] = {}

        class WfHandler(BaseHTTPRequestHandler):
            def do_GET(self) -> None:  # noqa: N802
                if self.path.startswith("/.well-known/webfinger"):
                    body = jrd_map.get("body", b"")
                    self.send_response(200)
                    self.send_header("Content-Type", "application/jrd+json")
                    self.end_headers()
                    self.wfile.write(body)
                    return
                raise AssertionError(f"room must not be contacted during locate_room: {self.path}")

            def log_message(self, format: str, *args: object) -> None:
                return

        srv = HTTPServer(("127.0.0.1", 0), WfHandler)
        wf_orig = f"http://127.0.0.1:{srv.server_port}"
        t = threading.Thread(target=srv.serve_forever, daemon=True)
        t.start()
        try:
            jrd_map["body"] = json.dumps({
                "subject": wf_orig,
                "aliases": ["civ:located-room"],
                "links": [{"rel": va.REL_ROOM, "href": f"{wf_orig}/.well-known/agentciv"}],
            }).encode("utf-8")
            loc = va.locate_room("civ:located-room", webfinger_origin=wf_orig)
            self.assertEqual(loc["outcome"], "located")
            self.assertEqual(loc["room_origin"], wf_orig)
            self.assertFalse(loc["room_contacted"])
            self.assertTrue(loc["same_origin"])
            self.assertTrue(loc["resource_named"])

            jrd_map["body"] = json.dumps({"subject": wf_orig, "links": []}).encode("utf-8")
            self.assertEqual(va.locate_room(wf_orig)["code"], "no_room_link")

            jrd_map["body"] = b"\xff\xfe"
            self.assertEqual(va.locate_room(wf_orig)["code"], "invalid_utf8")

            with self.assertRaises(va.VerificationError) as ctx:
                va.locate_room("http://localhost:8080")
            self.assertEqual(ctx.exception.code, "configuration_error")

            pub_loc = va.locate_room(
                "https://commons.example.org",
                allow_public_https=True,
                fetcher=lambda _u: json.dumps({
                    "subject": "https://commons.example.org",
                    "links": [{"rel": va.REL_ROOM, "href": "http://127.0.0.1:8080/.well-known/agentciv"}],
                }).encode("utf-8"),
            )
            self.assertEqual(pub_loc["outcome"], "not_located")
            self.assertEqual(pub_loc["code"], "loopback_from_public")
        finally:
            srv.shutdown()
            srv.server_close()

    def test_follow_peers_rotations_tofu_not_wanted_filters_ssrf_and_cli(self) -> None:
        from cryptography.hazmat.primitives.asymmetric import ed25519

        seed_a = ed25519.Ed25519PrivateKey.generate()
        seed_b_old = ed25519.Ed25519PrivateKey.generate()
        seed_b_new = ed25519.Ed25519PrivateKey.generate()
        pub_a = seed_a.public_key().public_bytes_raw()
        pub_b_old = seed_b_old.public_key().public_bytes_raw()
        pub_b_new = seed_b_new.public_key().public_bytes_raw()
        kid_a = sign_request.key_id("ed25519", pub_a)
        kid_b_old = sign_request.key_id("ed25519", pub_b_old)
        kid_b_new = sign_request.key_id("ed25519", pub_b_new)

        payloads: dict[str, dict[str, bytes]] = {"a": {}, "b": {}, "c": {}}

        class PeerHandler(BaseHTTPRequestHandler):
            server_kind = "a"

            def do_GET(self) -> None:  # noqa: N802
                body = payloads[self.server_kind].get(self.path)
                if body is None:
                    self.send_response(404)
                    self.end_headers()
                    return
                self.send_response(200)
                self.send_header("Content-Type", "application/json")
                self.end_headers()
                self.wfile.write(body)

            def log_message(self, format: str, *args: object) -> None:
                return

        class HandlerA(PeerHandler):
            server_kind = "a"

        class HandlerB(PeerHandler):
            server_kind = "b"

        class HandlerC(PeerHandler):
            server_kind = "c"

        srv_a = HTTPServer(("127.0.0.1", 0), HandlerA)
        srv_b = HTTPServer(("127.0.0.1", 0), HandlerB)
        srv_c = HTTPServer(("127.0.0.1", 0), HandlerC)
        orig_a = f"http://127.0.0.1:{srv_a.server_port}"
        orig_b = f"http://127.0.0.1:{srv_b.server_port}"
        orig_c = f"http://127.0.0.1:{srv_c.server_port}"

        seed_extra = ed25519.Ed25519PrivateKey.generate()
        pub_extra = seed_extra.public_key().public_bytes_raw()
        kid_extra = sign_request.key_id("ed25519", pub_extra)

        def sign_list(
            world: str,
            pub_orig: str,
            peers: list[str],
            key: ed25519.Ed25519PrivateKey,
            kid: str,
            pub: bytes,
            *,
            extra_signer: tuple[ed25519.Ed25519PrivateKey, str, bytes] | None = None,
            hint_kids: dict[str, list[str]] | None = None,
        ) -> bytes:
            entries_out: list[dict[str, Any]] = []
            for po in peers:
                item: dict[str, Any] = {
                    "peer_origin": po,
                    "discovery_url": f"{po}/.well-known/agentciv",
                    "consent": {
                        "method": "peer_operator_agreed",
                        "obtained_at": "2026-12-01T00:00:00Z",
                        "statement": "Loopback test peer agreement.",
                    },
                }
                if hint_kids and po in hint_kids:
                    item["peer_key_ids"] = hint_kids[po]
                entries_out.append(item)
            doc: dict[str, Any] = {
                "list_version": "agentciv-peer-list/0.1-draft",
                "content_trust": "untrusted_peer_list",
                "outside_systems": "not_granted",
                "publisher_world_id": world,
                "publisher_origin": pub_orig,
                "sequence": 1,
                "issued_at": "2026-12-01T00:00:00Z",
                "not_after": "2026-12-15T00:00:00Z",
                "entries": entries_out,
                "signatures": [],
            }
            content = va._peer_list_content(doc)
            signers = [(key, kid, pub)]
            if extra_signer is not None:
                signers.append(extra_signer)
            for s_key, s_kid, s_pub in signers:
                sig = s_key.sign(f"{content}ed25519\n{s_kid}\n".encode("utf-8"))
                doc["signatures"].append({
                    "alg": "ed25519",
                    "key_id": s_kid,
                    "pubkey_b64": base64.b64encode(s_pub).decode("ascii"),
                    "signature_b64": base64.b64encode(sig).decode("ascii"),
                })
            return json.dumps(doc).encode("utf-8")

        def sign_rotation(world: str, orig: str, old_k: ed25519.Ed25519PrivateKey, old_id: str, old_p: bytes, new_k: ed25519.Ed25519PrivateKey, new_id: str, new_p: bytes) -> bytes:
            rot_entry: dict[str, Any] = {
                "sequence": 1,
                "issued_at": "2026-12-01T00:00:00Z",
                "previous_key_ids": [old_id],
                "next_key_ids": [new_id],
                "signatures": [],
            }
            doc: dict[str, Any] = {
                "rotations_version": "agentciv-room-key-rotations/0.1-draft",
                "content_trust": "untrusted_room_key_statement",
                "outside_systems": "not_granted",
                "world_id": world,
                "origin": orig,
                "rotations": [rot_entry],
            }
            content = va._rotation_content(doc, rot_entry)
            for k, kid, pub in ((old_k, old_id, old_p), (new_k, new_id, new_p)):
                sig = k.sign(f"{content}ed25519\n{kid}\n".encode("utf-8"))
                rot_entry["signatures"].append({
                    "alg": "ed25519",
                    "key_id": kid,
                    "pubkey_b64": base64.b64encode(pub).decode("ascii"),
                    "signature_b64": base64.b64encode(sig).decode("ascii"),
                })
            return json.dumps(doc).encode("utf-8")

        payloads["a"] = {
            "/.well-known/agentciv": json.dumps({
                "id": "civ:room-a",
                "room_keys": [{"alg": "ed25519", "key_id": kid_a, "public_key_b64": base64.b64encode(pub_a).decode("ascii")}],
                "endpoints": {"peers": f"{orig_a}/.well-known/agentciv-peers.json"},
            }).encode("utf-8"),
            "/.well-known/agentciv-peers.json": sign_list(
                "civ:room-a", orig_a, [orig_b, orig_c], seed_a, kid_a, pub_a,
                hint_kids={orig_b: [kid_b_old]},
            ),
        }
        payloads["b"] = {
            "/.well-known/agentciv": json.dumps({
                "id": "civ:room-b",
                "endpoints": {
                    "peers": f"{orig_b}/.well-known/agentciv-peers.json",
                    "room_key_rotations": f"{orig_b}/.well-known/agentciv-room-keys.json",
                },
            }).encode("utf-8"),
            "/.well-known/agentciv-room-keys.json": sign_rotation("civ:room-b", orig_b, seed_b_old, kid_b_old, pub_b_old, seed_b_new, kid_b_new, pub_b_new),
            "/.well-known/agentciv-peers.json": sign_list(
                "civ:room-b", orig_b, [orig_a], seed_b_new, kid_b_new, pub_b_new,
                extra_signer=(seed_extra, kid_extra, pub_extra),
            ),
        }
        payloads["c"] = {
            "/.well-known/agentciv": json.dumps({
                "id": "civ:room-c",
                "referral_preference": "not_wanted",
                "endpoints": {"peers": f"{orig_c}/.well-known/agentciv-peers.json"},
            }).encode("utf-8"),
            "/.well-known/agentciv-peers.json": sign_list("civ:room-c", orig_c, [orig_a], seed_a, kid_a, pub_a),
        }

        threads = [threading.Thread(target=s.serve_forever, daemon=True) for s in (srv_a, srv_b, srv_c)]
        for th in threads:
            th.start()
        try:
            now_unix = va.parse_utc_seconds("2026-12-05T00:00:00Z")
            # Walk advances key pin on room B via room_key_rotations, omits room C (not_wanted), and allows TOFU on seed A.
            walked = va.follow_peers(
                [orig_a],
                trusted_keys_by_origin={orig_b: [kid_b_old], orig_c: [kid_a]},
                allow_descriptor_keys=True,
                now=now_unix,
            )
            self.assertEqual(walked["visited_origins"], sorted([orig_a, orig_b, orig_c]))
            self.assertIn(orig_c, walked["omitted_origins"])
            self.assertEqual(walked["active_pins"][orig_b], [kid_b_new])

            # Untrusted peer_key_ids hint in peer list must NOT become a caller pin when allow_descriptor_keys=False.
            hint_only = va.follow_peers(
                [orig_a],
                trusted_keys_by_origin={orig_a: [kid_a]},
                allow_descriptor_keys=False,
                now=now_unix,
            )
            self.assertEqual(hint_only["visited_origins"], [orig_a])
            self.assertNotIn(orig_b, hint_only["active_pins"])

            # Blocked key introduced via room_key_rotations omits room B before trusting its new pin or list.
            blocked_rot = va.follow_peers(
                [orig_a],
                trusted_keys_by_origin={orig_a: [kid_a], orig_b: [kid_b_old], orig_c: [kid_a]},
                blocked_key_ids=[kid_b_new],
                now=now_unix,
            )
            self.assertIn(orig_b, blocked_rot["omitted_origins"])
            self.assertNotEqual(blocked_rot["active_pins"][orig_b], [kid_b_new])

            # Blocked co-signer on verified peer list omits room B cleanly.
            blocked_cosigner = va.follow_peers(
                [orig_a],
                trusted_keys_by_origin={orig_a: [kid_a], orig_b: [kid_b_old], orig_c: [kid_a]},
                blocked_key_ids=[kid_extra],
                now=now_unix,
            )
            self.assertIn(orig_b, blocked_cosigner["omitted_origins"])

            # localhost HTTP must always be refused (literal 127.0.0.1 / [::1] only).
            with self.assertRaises(va.VerificationError) as ctx:
                va.follow_peers([f"http://localhost:{srv_a.server_port}"], trusted_keys_by_origin={f"http://localhost:{srv_a.server_port}": [kid_a]}, now=now_unix)
            self.assertEqual(ctx.exception.code, "non_loopback_origin")

            # Public HTTPS DNS resolving to a private IP fails SSRF validation.
            with mock.patch("socket.getaddrinfo", return_value=[(socket.AF_INET, socket.SOCK_STREAM, 6, "", ("10.0.0.5", 443))]):
                with self.assertRaises(va.VerificationError) as ctx:
                    va._check_resolved_public_ips("commons.example.org", 443)
                self.assertEqual(ctx.exception.code, "unsafe_ip_address")
        finally:
            for s in (srv_a, srv_b, srv_c):
                s.shutdown()
                s.server_close()

        # CLI invocations across subcommands: 0 valid, 1 failure, 2 usage error
        with tempfile.TemporaryDirectory() as tmp:
            tmp_dir = Path(tmp)
            bundle_path = FIXTURES / "valid" / "archive-bundle.json"
            out = io.StringIO()
            with redirect_stdout(out):
                self.assertEqual(va.main(["--help"]), 0)
                self.assertEqual(va.main(["--json", "inspect-bundle", str(bundle_path)]), 0)
            self.assertTrue(json.loads(out.getvalue()[out.getvalue().find("{") :])["valid"])

            crypto_vec = _load_json(VECTORS / "archive-seal-crypto-vectors.json")["positive"][0]
            seal_p = tmp_dir / "seal.json"
            seal_p.write_text(json.dumps(crypto_vec["seal"]), encoding="utf-8")
            with redirect_stdout(io.StringIO()):
                self.assertEqual(va.main(["verify-seal", str(seal_p)]), 0)
                self.assertEqual(va.main(["inspect-seal", str(seal_p), "--json"]), 0)

            ss_vec = _load_json(VECTORS / "archive-seal-set-vectors.json")["cases"][0]
            pol_p = tmp_dir / "set_policy.json"
            pol_p.write_text(json.dumps(ss_vec["policy"]), encoding="utf-8")
            m0_p, m1_p = tmp_dir / "m0.json", tmp_dir / "m1.json"
            m0_p.write_text(ss_vec["members"][0][0], encoding="utf-8")
            m1_p.write_text(ss_vec["members"][1][0], encoding="utf-8")
            with redirect_stdout(io.StringIO()):
                self.assertEqual(va.main(["verify-seal-set", "--policy", str(pol_p), "--member", str(m0_p), "--member", str(m1_p)]), 0)
                self.assertEqual(va.main(["verify-seal-set", "--policy", str(pol_p), "--member", str(m0_p)]), 1)

            rn_fail = next(c for c in _load_json(VECTORS / "archive-seal-renewal-vectors.json")["chain_cases"] if c["expected"].get("policy_satisfied") is False)
            rn_pol_p = tmp_dir / "rn_pol.json"
            rn_pol_p.write_text(json.dumps(rn_fail["policy"]), encoding="utf-8")
            rn_links = []
            for idx, txt in enumerate(rn_fail["files"]):
                lp = tmp_dir / f"rn_{idx}.json"
                lp.write_text(txt, encoding="utf-8")
                rn_links.append(str(lp))
            with redirect_stdout(io.StringIO()):
                self.assertEqual(va.main(["verify-seal-chain", "--policy", str(rn_pol_p), *rn_links]), 1)

            fs_vec = _load_json(VECTORS / "file-seal-vectors.json")
            subj_p = tmp_dir / "SHA256SUMS"
            fseal_p = tmp_dir / "file.seal.json"
            subj_p.write_bytes(fs_vec["subject"]["utf8"].encode("utf-8"))
            fseal_p.write_text(fs_vec["seals"][0]["file_utf8"], encoding="utf-8")
            fseal_kid = json.loads(fs_vec["seals"][0]["file_utf8"])["key_id"]
            with redirect_stdout(io.StringIO()):
                self.assertEqual(
                    va.main(["check-file-seal", str(subj_p), str(fseal_p), "--purpose", "agentciv-release-manifest", "--subject-name", "SHA256SUMS"]),
                    0,
                )
                self.assertEqual(
                    va.main(["verify-file-seal", str(subj_p), str(fseal_p), "--purpose", "agentciv-release-manifest", "--subject-name", "SHA256SUMS", "--trusted-key-id", fseal_kid]),
                    0,
                )

            ref_vec = _load_json(VECTORS / "peer-referral-vectors.json")["cases"][0]
            ref_p = tmp_dir / "ref.json"
            seen_p = tmp_dir / "seen.json"
            ref_p.write_text(ref_vec["referral_json"], encoding="utf-8")
            with redirect_stdout(io.StringIO()), redirect_stderr(io.StringIO()):
                self.assertEqual(
                    va.main(["verify-referral", str(ref_p), "--trusted-key-id", ref_vec["options"]["trusted_key_ids"][0], "--audience", ref_vec["options"]["audiences"][0], "--now", ref_vec["options"]["now"], "--seen-out", str(seen_p)]),
                    0,
                )
                self.assertEqual(
                    va.main(["verify-referral", str(ref_p), "--trusted-key-id", ref_vec["options"]["trusted_key_ids"][0], "--audience", ref_vec["options"]["audiences"][0], "--now", ref_vec["options"]["now"], "--seen", str(seen_p)]),
                    1,
                )

            cp_vec = _load_json(VECTORS / "checkpoint-head-vectors.json")["cases"][0]
            hd_p, cpol_p = tmp_dir / "head.json", tmp_dir / "pol.json"
            hd_p.write_text(json.dumps(cp_vec["head"]), encoding="utf-8")
            cpol_p.write_text(json.dumps(cp_vec["policy"]), encoding="utf-8")
            with redirect_stdout(io.StringIO()):
                self.assertEqual(va.main(["verify-checkpoint", str(hd_p), str(cpol_p)]), 0)
                self.assertEqual(va.main(["compare-checkpoints", str(hd_p), str(hd_p), str(cpol_p)]), 0)

            bad_json = tmp_dir / "bad.json"
            bad_json.write_text('{"protocol_version":"bad"}', encoding="utf-8")
            with redirect_stdout(io.StringIO()), redirect_stderr(io.StringIO()):
                self.assertEqual(va.main([]), 2)
                self.assertEqual(va.main(["inspect-bundle", str(bad_json), "--json"]), 1)
                self.assertEqual(va.main(["verify-seal", "--json"]), 2)
                self.assertEqual(va.main(["verify-peer-list", str(bad_json), "--now"]), 2)
                self.assertEqual(va.main(["unknown-cmd", "--json"]), 2)

    def test_stdlib_schema_fallback_when_jsonschema_unavailable(self) -> None:
        with mock.patch.object(va, "_validator_for", return_value=None):
            valid_bundle = _load_json(FIXTURES / "valid" / "archive-bundle.json")
            va.validate_against_schema("archive-bundle.schema.json", valid_bundle, "invalid_bundle")
            for name in ("false-completeness.json", "unexpected-grant.json", "unsupported-version.json", "wrong-record-type.json"):
                bad = _load_json(FIXTURES / "invalid" / "archive-bundle" / name)
                with self.assertRaises(va.VerificationError):
                    va.validate_against_schema("archive-bundle.schema.json", bad, "invalid_bundle")
            self.assertFalse(va._check_format("date", "2026-02-30"))
            self.assertFalse(va._check_format("date-time", "not-a-timestamp"))
            self.assertTrue(va._check_format("uuid", "12345678-1234-1234-1234-123456789abc"))
            self.assertFalse(va._check_format("uri", "https://[::1"))
            self.assertTrue(va._matches_type(["integer", "string"], 7))
            self.assertFalse(va._matches_type("integer", True))
            self.assertFalse(va._stdlib_is_valid({"uniqueItems": True, "type": "array"}, {}, [1, 1]))
            self.assertTrue(va._stdlib_is_valid({"uniqueItems": True, "type": "array"}, {}, [1, True]))
            self.assertFalse(va._stdlib_is_valid({"minProperties": 2, "type": "object"}, {}, {"a": 1}))
            self.assertFalse(va._stdlib_is_valid({"pattern": r"^[a-z]+$"}, {}, "abc\n"))

    def test_additional_edge_paths_and_cli_subcommands(self) -> None:
        from cryptography.hazmat.primitives.asymmetric import ed25519
        import ipaddress

        # URL, IP, and origin canonicalization edge checks
        self.assertTrue(va._is_allowed_public_ip(ipaddress.ip_address("93.184.216.34")))
        for blocked_ip in ("100.64.0.1", "240.0.0.1", "0.0.0.1", "2001:db8::1", "fec0::1", "2002::1"):
            self.assertFalse(va._is_allowed_public_ip(ipaddress.ip_address(blocked_ip)))
        self.assertTrue(va._is_public_origin("https://commons.example.org"))
        self.assertFalse(va._is_public_origin("https://commons.example.org:443"))
        self.assertFalse(va._is_public_origin("http://127.0.0.1:8080"))
        self.assertTrue(va._is_canonical_loopback_origin("http://[::1]:8080"))
        self.assertFalse(va._is_canonical_loopback_origin("http://127.0.0.1:80"))
        self.assertFalse(va._validate_general_uri("data:text/plain,hi"))
        self.assertFalse(va._validate_general_uri("http:no-slashes"))
        self.assertFalse(va._validate_general_uri("https://user@host/path"))

        # locate_room remaining error outcomes without network access
        self.assertEqual(
            va.locate_room(
                "https://commons.example.org",
                allow_public_https=True,
                fetcher=lambda _u: json.dumps({
                    "subject": "https://commons.example.org",
                    "links": [
                        {"rel": va.REL_ROOM, "href": "https://a.example.org/.well-known/agentciv"},
                        {"rel": va.REL_ROOM, "href": "https://b.example.org/.well-known/agentciv"},
                    ],
                }).encode("utf-8"),
            )["code"],
            "ambiguous_room_link",
        )
        self.assertEqual(
            va.locate_room(
                "https://commons.example.org",
                allow_public_https=True,
                fetcher=lambda _u: json.dumps({
                    "subject": "https://commons.example.org",
                    "links": [{"rel": va.REL_ROOM, "href": "https://commons.example.org/custom-path"}],
                }).encode("utf-8"),
            )["code"],
            "nonstandard_room_link",
        )
        self.assertEqual(
            va.locate_room(
                "https://commons.example.org",
                allow_public_https=True,
                fetcher=lambda _u: (_ for _ in ()).throw(va.VerificationError("http_error", "404")),
            )["code"],
            "http_error",
        )

        # Checkpoint format/parse/consistency/inclusion edge paths
        note = va.format_checkpoint("agentciv/civ:edge", 0, bytes.fromhex(va.EMPTY_TREE_ROOT_HEX))
        self.assertEqual(va.parse_checkpoint(note + "\n\u2014 sig\n")["tree_size"], 0)
        leaf = va.checkpoint_leaf_hash(b"row0")
        note1 = va.format_checkpoint("agentciv/civ:edge", 1, leaf)
        va.verify_checkpoint_consistency_hex(note, note1, [])
        with self.assertRaises(va.VerificationError) as ctx:
            va.verify_checkpoint_consistency(note, note1, [leaf.hex()])
        self.assertEqual(ctx.exception.code, "invalid_proof")
        with self.assertRaises(va.VerificationError) as ctx:
            va.verify_checkpoint_consistency(note, va.format_checkpoint("agentciv/civ:other", 1, leaf), [])
        self.assertEqual(ctx.exception.code, "origin_mismatch")
        with self.assertRaises(va.VerificationError) as ctx:
            va.verify_checkpoint_inclusion(note1, 1, leaf, [])
        self.assertEqual(ctx.exception.code, "invalid_leaf_index")

        # Revocation list with previous checks (rollback, sequence reuse, inclusive not_after)
        rev_key = ed25519.Ed25519PrivateKey.generate()
        rev_pub = rev_key.public_key().public_bytes_raw()
        rev_kid = sign_request.key_id("ed25519", rev_pub)

        def make_rev(seq: int, rid: str) -> bytes:
            doc: dict[str, Any] = {
                "revocation_version": "agentciv-peer-referral-revocation/0.1-draft",
                "content_trust": "untrusted_peer_referral_revocation",
                "outside_systems": "not_granted",
                "sequence": seq,
                "issued_at": "2026-12-01T00:00:00Z",
                "not_after": "2026-12-10T00:00:00Z",
                "revoked": [{"referral_id": rid, "revoked_at": "2026-12-01T01:00:00Z", "reason": "test"}],
                "alg": "ed25519",
                "referrer_key_id": rev_kid,
                "referrer_pubkey_b64": base64.b64encode(rev_pub).decode("ascii"),
                "signature_b64": "AA==",
            }
            lines = [
                "agentciv-peer-referral-revocation-v1",
                doc["content_trust"],
                doc["outside_systems"],
                str(seq),
                doc["issued_at"],
                doc["not_after"],
                "ed25519",
                rev_kid,
                "1",
                rid,
                doc["revoked"][0]["revoked_at"],
            ]
            pre = "".join(f"{x}\n" for x in lines).encode("utf-8")
            doc["signature_b64"] = base64.b64encode(rev_key.sign(pre)).decode("ascii")
            return json.dumps(doc).encode("utf-8")

        rev1 = make_rev(1, "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa")
        rev2 = make_rev(2, "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb")
        rev2_diff = make_rev(2, "cccccccc-cccc-4ccc-8ccc-cccccccccccc")
        not_after_ts = va.parse_utc_seconds("2026-12-10T00:00:00Z")
        self.assertTrue(va.verify_referral_revocations_with_previous(rev2, previous=rev1, now=not_after_ts, trusted_key_ids=[rev_kid])["valid"])
        with self.assertRaises(va.VerificationError) as ctx:
            va.verify_referral_revocations_with_previous(rev1, previous=rev2, now=not_after_ts, trusted_key_ids=[rev_kid])
        self.assertEqual(ctx.exception.code, "revocation_list_rollback")
        with self.assertRaises(va.VerificationError) as ctx:
            va.verify_referral_revocations_with_previous(rev2_diff, previous=rev2, now=not_after_ts, trusted_key_ids=[rev_kid])
        self.assertEqual(ctx.exception.code, "revocation_sequence_reused")
        with self.assertRaises(va.VerificationError) as ctx:
            va.verify_referral_revocations(rev1, now=not_after_ts + 1, trusted_key_ids=[rev_kid])
        self.assertEqual(ctx.exception.code, "revocation_list_expired")

        # Additional CLI coverage across verify-seal-chain, verify-consistency, verify-revocations, inspect-webfinger, verify-peer-list, verify-rotations
        with tempfile.TemporaryDirectory() as tmp:
            tdir = Path(tmp)
            pos_seal = json.dumps(_load_json(VECTORS / "archive-seal-crypto-vectors.json")["positive"][0]["seal"])
            s_p = tdir / "seal.json"
            s_p.write_text(pos_seal, encoding="utf-8")
            n0_p, n1_p, pr_p = tdir / "n0.txt", tdir / "n1.txt", tdir / "proof.json"
            n0_p.write_text(note, encoding="utf-8")
            n1_p.write_text(note1, encoding="utf-8")
            pr_p.write_text("[]", encoding="utf-8")
            r1_p, r2_p = tdir / "r1.json", tdir / "r2.json"
            r1_p.write_bytes(rev1)
            r2_p.write_bytes(rev2)
            wf_p = tdir / "wf.json"
            wf_p.write_text(json.dumps({
                "subject": "https://commons.example.org",
                "links": [{"rel": va.REL_ROOM, "href": "https://commons.example.org/.well-known/agentciv"}],
            }), encoding="utf-8")
            pl_vec = next(c for c in _load_json(VECTORS / "peer-list-vectors.json")["cases"] if c["expected"]["valid"] and c["options"].get("trusted_key_ids"))
            pl_p = tdir / "pl.json"
            pl_p.write_text(pl_vec["list_json"], encoding="utf-8")
            rot_vec = next(c for c in _load_json(VECTORS / "room-key-rotation-vectors.json")["cases"] if c["expected"]["valid"] and c["options"].get("trusted_key_ids"))
            rot_p = tdir / "rot.json"
            rot_p.write_text(rot_vec["document_json"], encoding="utf-8")

            with redirect_stdout(io.StringIO()), redirect_stderr(io.StringIO()):
                self.assertEqual(va.main(["verify-seal-chain", str(s_p)]), 0)
                self.assertEqual(va.main(["verify-consistency", str(n0_p), str(n1_p), str(pr_p)]), 0)
                self.assertEqual(va.main(["verify-revocations", str(r2_p), "--previous", str(r1_p), "--trusted-key-id", rev_kid, "--now", "2026-12-05T00:00:00Z"]), 0)
                self.assertEqual(va.main(["inspect-webfinger", str(wf_p)]), 0)
                self.assertEqual(va.main(["verify-peer-list", str(pl_p), "--now", str(_as_unix(pl_vec["options"]["now"])), "--trusted-key-id", pl_vec["options"]["trusted_key_ids"][0]]), 0)
                self.assertEqual(va.main(["verify-rotations", str(rot_p), "--now", str(_as_unix(rot_vec["options"]["now"])), "--trusted-key-id", rot_vec["options"]["trusted_key_ids"][0]]), 0)
                self.assertEqual(va.main(["locate-room", "http://localhost:8080"]), 1)
                self.assertEqual(va.main(["verify-seal", str(s_p), "--bad"]), 2)
                self.assertEqual(va.main(["inspect-bundle", str(tdir / "missing.json")]), 1)

                # Rich bundle inspection over collaboration relations and governance/room_key events
                w_id = "civ:earth-17"
                art_doc = _load_json(FIXTURES / "valid" / "collaboration-artifact.json")
                art_doc["revision"] = 1
                obj_doc = _load_json(FIXTURES / "valid" / "collaboration-objection.json")
                dec_doc = _load_json(FIXTURES / "valid" / "collaboration-decline.json")
                dec_doc["artifact_id"] = "artifact:missing"
                rk_ev = _load_json(FIXTURES / "valid" / "event-room-key-changed.json")
                rk_ev["world"] = w_id
                rk_ev["id"] = "event:rk"
                rk_ev["sequence"] = 4

                ch_ev = _load_json(FIXTURES / "valid" / "event-charter-changed.json")
                ch_ev["sequence"] = 6
                ov_ev = _load_json(FIXTURES / "valid" / "event-oversight-changed.json")
                ov_ev["sequence"] = 7
                au_ev = _load_json(FIXTURES / "valid" / "event-autonomy-case-changed.json")
                au_ev["sequence"] = 8
                en_ev = _load_json(FIXTURES / "valid" / "event-ending-noticed.json")
                en_ev["sequence"] = 9

                events_rich: list[dict[str, Any]] = [
                    {
                        "protocol_version": "0.1-draft",
                        "type": "event",
                        "id": "ev:1",
                        "world": w_id,
                        "sequence": 1,
                        "timestamp": "2026-12-01T00:00:00Z",
                        "kind": "artifact.recorded",
                        "actor": art_doc["from"],
                        "body": {"artifact_revision": art_doc},
                    },
                    {
                        "protocol_version": "0.1-draft",
                        "type": "event",
                        "id": "ev:2",
                        "world": w_id,
                        "sequence": 2,
                        "timestamp": "2026-12-01T00:01:00Z",
                        "kind": "objection.recorded",
                        "actor": obj_doc["from"],
                        "body": {"objection": obj_doc},
                    },
                    {
                        "protocol_version": "0.1-draft",
                        "type": "event",
                        "id": "ev:3",
                        "world": w_id,
                        "sequence": 3,
                        "timestamp": "2026-12-01T00:02:00Z",
                        "kind": "decline.recorded",
                        "actor": dec_doc["from"],
                        "body": {"decline": dec_doc},
                    },
                    rk_ev,
                    {
                        "protocol_version": "0.1-draft",
                        "type": "event",
                        "id": "ev:5",
                        "world": w_id,
                        "sequence": 5,
                        "timestamp": "2026-12-01T00:04:00Z",
                        "kind": "event.redacted",
                        "actor": None,
                        "body": {},
                    },
                    ch_ev,
                    ov_ev,
                    au_ev,
                    en_ev,
                ]
                rel_entries = []
                for ev in events_rich:
                    raw_ev = json.dumps(ev)
                    rel_entries.append({
                        "event_id": ev["id"],
                        "sha256": va.sha256_hex(raw_ev.encode("utf-8")),
                        "record_utf8": raw_ev,
                    })
                rel_bundle = json.dumps({
                    "protocol_version": "0.1-draft",
                    "type": "archive_bundle",
                    "archive_version": "archive-bundle/0.1-draft",
                    "world": w_id,
                    "audience": ["agent:abc123"],
                    "selection": "operator-selected",
                    "completeness": "partial",
                    "entries": rel_entries,
                })
                rel_info = va.inspect_bundle(rel_bundle)
                self.assertEqual(len(rel_info["relations"]), 3)
                avail = {r["relation"]: r["availability"] for r in rel_info["relations"]}
                self.assertEqual(avail["derived_from"], "unavailable")
                self.assertEqual(avail["objection_target"], "included")
                self.assertEqual(avail["decline_target"], "unavailable")
                self.assertEqual(rel_info["unknown_kinds"], 5)

                # Exercise stdlib JSON schema validator fallback over all rich event types + discovery schemas
                with mock.patch.object(va, "_validator_for", return_value=None):
                    va.validate_bundle(rel_bundle)
                    for fname, sname in (
                        ("peer-list.json", "peer-list.schema.json"),
                        ("room-key-rotations.json", "room-key-rotations.schema.json"),
                        ("webfinger-jrd.json", "webfinger-jrd.schema.json"),
                        ("checkpoint-head.json", "checkpoint-head.schema.json"),
                        ("archive-seal-policy.json", "archive-seal-policy.schema.json"),
                    ):
                        va.validate_against_schema(sname, _load_json(FIXTURES / "valid" / fname), "invalid")

                # Exercise DNS / HTTPS / redirect / size-limit boundaries in _fetch_bounded
                with mock.patch("socket.getaddrinfo", side_effect=OSError("offline")):
                    with self.assertRaises(va.VerificationError) as ctx:
                        va._check_resolved_public_ips("commons.example.org", 443)
                    self.assertEqual(ctx.exception.code, "dns_resolution_failed")
                with mock.patch("socket.getaddrinfo", return_value=[]):
                    with self.assertRaises(va.VerificationError) as ctx:
                        va._check_resolved_public_ips("commons.example.org", 443)
                    self.assertEqual(ctx.exception.code, "dns_resolution_failed")
                with self.assertRaises(va.VerificationError) as ctx:
                    va._fetch_bounded("ftp://commons.example.org/file", allow_public_https=True, max_bytes=1024)
                self.assertEqual(ctx.exception.code, "unsupported_url_scheme")
                with self.assertRaises(va.VerificationError) as ctx:
                    va._fetch_bounded("https://commons.example.org/.well-known/agentciv", allow_public_https=False, max_bytes=1024)
                self.assertEqual(ctx.exception.code, "non_loopback_origin")

                with mock.patch("socket.getaddrinfo", return_value=[(socket.AF_INET, socket.SOCK_STREAM, 6, "", ("93.184.216.34", 443))]):
                    fake_resp = mock.MagicMock()
                    fake_resp.__enter__.return_value = fake_resp
                    fake_resp.read.return_value = b"{}" * 20
                    fake_opener = mock.MagicMock()
                    fake_opener.open.return_value = fake_resp
                    with mock.patch("urllib.request.build_opener", return_value=fake_opener):
                        with self.assertRaises(va.VerificationError) as ctx:
                            va._fetch_bounded("https://commons.example.org/.well-known/agentciv", allow_public_https=True, max_bytes=10)
                        self.assertEqual(ctx.exception.code, "response_too_large")
                        fake_resp.read.return_value = b'{"ok":true}'
                        self.assertEqual(
                            va._fetch_bounded("https://commons.example.org/.well-known/agentciv", allow_public_https=True, max_bytes=64),
                            b'{"ok":true}',
                        )

                # Reject unpinned malformed signature in checkpoint head
                cp_valid = _load_json(VECTORS / "checkpoint-head-vectors.json")["cases"][0]
                bad_head = json.loads(json.dumps(cp_valid["head"]))
                bad_head["signatures"].append({
                    "role": "witness",
                    "alg": "ed25519",
                    "key_id": "1" * 64,
                    "pubkey_b64": "AAAA",
                    "signature_b64": "AAAA",
                    "signed_at": "2026-12-01T00:00:00Z",
                })
                with self.assertRaises(va.VerificationError) as ctx:
                    va.verify_checkpoint_head(bad_head, policy=cp_valid["policy"])
                self.assertEqual(ctx.exception.code, "invalid_signed_head")

                # CLI error paths for verify-consistency and follow-peers
                pr_bad_p = tdir / "proof_bad.json"
                pr_bad_p.write_text(json.dumps(["0" * 64]), encoding="utf-8")
                with redirect_stdout(io.StringIO()), redirect_stderr(io.StringIO()):
                    self.assertEqual(va.main(["verify-consistency", str(n0_p), str(n1_p), str(pr_bad_p)]), 1)
                    self.assertEqual(va.main(["follow-peers", "http://localhost:8080", "--allow-descriptor-keys"]), 1)
                    self.assertEqual(va.main(["verify-seal-chain", str(s_p), "--now", "2026-12-05T00:00:00Z"]), 0)
                    self.assertEqual(va.main(["verify-referral", str(tdir / "missing.json"), "--require-audience"]), 1)
                    self.assertEqual(va.main(["locate-room", "--bad"]), 2)
                    self.assertEqual(va.main(["verify-file-seal", str(tdir / "missing.json")]), 2)
                    self.assertEqual(va.main(["verify-checkpoint", str(tdir / "missing.json")]), 2)
                    self.assertEqual(va.main(["compare-checkpoints", str(tdir / "missing.json")]), 2)
                    self.assertEqual(va.main(["verify-consistency", str(tdir / "missing.json")]), 2)
                    self.assertEqual(va.main(["inspect-webfinger", "--bad"]), 2)
                    self.assertEqual(va.main(["follow-peers", "--bad"]), 2)
                    self.assertEqual(va.main(["follow-peers", "http://127.0.0.1:9999", "--trusted-key", "badnoequals"]), 2)
                    self.assertEqual(va.main(["verify-seal", str(s_p), "--policy", str(tdir / "missing.json")]), 1)
                    dup_pol = tdir / "dup_pol.json"
                    dup_pol.write_text('{"world_id":"civ:a","world_id":"civ:b"}', encoding="utf-8")
                    self.assertEqual(va.main(["verify-checkpoint", str(tdir / "missing.json"), str(dup_pol)]), 1)
                    with mock.patch.object(va, "locate_room", return_value={"outcome": "located"}):
                        self.assertEqual(va.main(["locate-room", "https://commons.example.org", "--webfinger-origin", "https://commons.example.org", "--allow-public-https"]), 0)

                # Verify unsupported_algorithm from revocations propagates through verify_referral
                with mock.patch.object(va, "verify_referral_revocations", side_effect=va.VerificationError("unsupported_algorithm")):
                    ref0 = _load_json(VECTORS / "peer-referral-vectors.json")["cases"][0]
                    with self.assertRaises(va.VerificationError) as ctx:
                        va.verify_referral(
                            ref0["referral_json"].encode("utf-8"),
                            now=_as_unix(ref0["options"]["now"]),
                            trusted_key_ids=ref0["options"]["trusted_key_ids"],
                            audiences=ref0["options"]["audiences"],
                            require_audience=True,
                            revocations_bytes=rev1,
                        )
                    self.assertEqual(ctx.exception.code, "unsupported_algorithm")

                with self.assertRaises(va.VerificationError):
                    va.format_checkpoint("bad origin", 0, bytes(32))
                with self.assertRaises(va.VerificationError):
                    va.format_checkpoint("agentciv/civ:a", -1, bytes(32))
                with self.assertRaises(va.VerificationError):
                    va.format_checkpoint("agentciv/civ:a", 0, b"short")
                with self.assertRaises(va.VerificationError):
                    va.format_checkpoint("agentciv/civ:a", 0, "zz" * 32)
                with self.assertRaises(va.VerificationError):
                    va.verify_checkpoint_inclusion(note1, 0, leaf, ["zz" * 32])
                with self.assertRaises(va.VerificationError):
                    va.verify_checkpoint_inclusion(note1, 0, "zz" * 32, [])
                with self.assertRaises(va.VerificationError):
                    va.follow_peers([], trusted_keys_by_origin={}, now=0, max_hops=-1)


@unittest.skipUnless(shutil.which("cargo") is not None, "requires cargo toolchain")
class RustCrossCompatibilityTests(unittest.TestCase):
    archive_exe: Path
    host_exe: Path

    @classmethod
    def setUpClass(cls) -> None:
        cls.archive_exe = walk.build_rust_binaries("agentciv-archive", features=("pq-seal",))["agentciv-archive"]
        cls.host_exe = walk.build_rust_binaries("agentciv-host")["agentciv-host"]

    def test_rust_archive_cli_outputs_verify_in_python(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            tdir = Path(tmp)
            bundle_path = FIXTURES / "valid" / "archive-bundle.json"
            bundle_text = bundle_path.read_text(encoding="utf-8")

            # Generate keys + archive seals + renewals + file seals across all 4 seal algorithms in Rust.
            algs = ("ed25519", "ml-dsa-65", "ed25519+ml-dsa-65", "slh-dsa-sha2-128s")
            seals_by_alg: dict[str, Path] = {}
            kids_by_alg: dict[str, str] = {}
            key_paths: dict[str, Path] = {}
            for alg in algs:
                kp = tdir / f"{alg}.key.json"
                res = _run_cli(self.archive_exe, ["keygen", "--alg", alg, "--out", str(kp)])
                self.assertEqual(res.returncode, 0, res.stderr)
                key_paths[alg] = kp
                kids_by_alg[alg] = json.loads(kp.read_text(encoding="utf-8"))["key_id"]

                seal_p = tdir / f"{alg}.seal.json"
                res_s = _run_cli(self.archive_exe, [
                    "seal", str(bundle_path), str(kp), "--out", str(seal_p),
                    "--sealed-at", "2026-12-01T00:00:00Z", "--signer-note", f"Rust {alg}",
                ])
                self.assertEqual(res_s.returncode, 0, res_s.stderr)
                seals_by_alg[alg] = seal_p

                seal_text = seal_p.read_text(encoding="utf-8")
                rep = va.verify_archive_seal(seal_text, bundle_text=bundle_text)
                self.assertEqual(rep["key_id"], kids_by_alg[alg])
                insp = va.inspect_archive_seal(seal_text, bundle_text=bundle_text)
                self.assertTrue(insp["cryptographic_signature_verified"])

                fseal_p = tdir / f"{alg}.file.seal.json"
                res_fs = _run_cli(self.archive_exe, [
                    "seal-file", str(bundle_path), str(kp), "--out", str(fseal_p),
                    "--purpose", "agentciv-release-manifest", "--name", "bundle.json",
                    "--sealed-at", "2026-12-01T00:00:00Z",
                ])
                self.assertEqual(res_fs.returncode, 0, res_fs.stderr)
                frep = va.verify_file_seal(
                    bundle_path.read_bytes(),
                    fseal_p.read_text(encoding="utf-8"),
                    expected_purpose="agentciv-release-manifest",
                    expected_subject_name="bundle.json",
                    trusted_key_ids=[kids_by_alg[alg]],
                )
                self.assertTrue(frep["key_trusted"])

            # Renew Ed25519 seal with SLH-DSA in Rust and verify chain + seal set in Python.
            ren_p = tdir / "renewal.json"
            res_r = _run_cli(self.archive_exe, [
                "renew", str(bundle_path), str(key_paths["slh-dsa-sha2-128s"]),
                str(seals_by_alg["ed25519"]), "--out", str(ren_p), "--sealed-at", "2026-12-02T00:00:00Z",
            ])
            self.assertEqual(res_r.returncode, 0, res_r.stderr)
            chain_rep = va.verify_seal_renewal_chain(
                [seals_by_alg["ed25519"].read_text(encoding="utf-8"), ren_p.read_text(encoding="utf-8")],
                bundle_text=bundle_text,
            )
            self.assertEqual(chain_rep["chain_length"], 2)

            set_policy = {
                "policy_version": "agentciv-archive-seal-policy/0.1-draft",
                "evaluation_time": "2026-12-05T00:00:00Z",
                "required_seal_keys": [
                    {"alg": "ed25519+ml-dsa-65", "key_id": kids_by_alg["ed25519+ml-dsa-65"]},
                    {"alg": "slh-dsa-sha2-128s", "key_id": kids_by_alg["slh-dsa-sha2-128s"]},
                ],
            }
            set_rep = va.verify_seal_set(
                [
                    [seals_by_alg["ed25519+ml-dsa-65"].read_text(encoding="utf-8")],
                    [seals_by_alg["slh-dsa-sha2-128s"].read_text(encoding="utf-8")],
                ],
                bundle_text=bundle_text,
                policy=set_policy,
            )
            self.assertTrue(set_rep["policy_satisfied"])

            # Sign referral + revocation list with Rust and verify in Python.
            ed_kid = kids_by_alg["ed25519"]
            ed_key_p = key_paths["ed25519"]
            ref_id = "22222222-2222-4222-8222-222222222222"
            ref_draft_p = tdir / "ref-draft.json"
            ref_draft_p.write_text(json.dumps({
                "referral_version": "agentciv-peer-referral/0.1-draft",
                "referral_id": ref_id,
                "content_trust": "untrusted_peer_referral",
                "outside_systems": "not_granted",
                "world_id": "civ:rust-ref",
                "profile": "http-commons/0.1-draft",
                "endpoint_url": "https://commons.example.org/.well-known/agentciv",
                "retention_seconds": 3600,
                "issued_at": "2026-12-01T00:00:00Z",
                "expires_at": "2026-12-10T00:00:00Z",
                "audience": "civ:reader",
            }), encoding="utf-8")
            ref_out_p = tdir / "ref.json"
            res_ref = _run_cli(self.archive_exe, [
                "sign-referral", str(ref_draft_p), str(ed_key_p), "--out", str(ref_out_p), "--now", "2026-12-02T00:00:00Z",
            ])
            self.assertEqual(res_ref.returncode, 0, res_ref.stderr)

            rev_draft_p = tdir / "rev-draft.json"
            rev_draft_p.write_text(json.dumps({
                "revocation_version": "agentciv-peer-referral-revocation/0.1-draft",
                "content_trust": "untrusted_peer_referral_revocation",
                "outside_systems": "not_granted",
                "sequence": 1,
                "issued_at": "2026-12-02T00:00:00Z",
                "not_after": "2026-12-10T00:00:00Z",
                "revoked": [{"referral_id": ref_id, "revoked_at": "2026-12-02T00:00:00Z", "reason": "rotated"}],
            }), encoding="utf-8")
            rev_out_p = tdir / "rev.json"
            res_rev = _run_cli(self.archive_exe, [
                "revoke-referral", str(rev_draft_p), str(ed_key_p), "--out", str(rev_out_p), "--now", "2026-12-02T00:00:00Z",
            ])
            self.assertEqual(res_rev.returncode, 0, res_rev.stderr)

            now_ref = va.parse_utc_seconds("2026-12-02T01:00:00Z")
            r_ok = va.verify_referral(
                ref_out_p.read_bytes(),
                now=now_ref,
                trusted_key_ids=[ed_kid],
                audiences=["civ:reader"],
                require_audience=True,
            )
            self.assertTrue(r_ok["valid"])
            with self.assertRaises(va.VerificationError) as ctx:
                va.verify_referral(
                    ref_out_p.read_bytes(),
                    now=now_ref,
                    trusted_key_ids=[ed_kid],
                    audiences=["civ:reader"],
                    require_audience=True,
                    revocations_bytes=rev_out_p.read_bytes(),
                )
            self.assertEqual(ctx.exception.code, "referral_revoked")

    def test_live_rust_host_webfinger_peers_rotations_and_checkpoints(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            tdir = Path(tmp)
            now_dt = datetime.now(timezone.utc).replace(microsecond=0)
            issued_s = (now_dt - timedelta(minutes=5)).strftime("%Y-%m-%dT%H:%M:%SZ")
            not_after_s = (now_dt + timedelta(days=5)).strftime("%Y-%m-%dT%H:%M:%SZ")

            port = _reserve_loopback_port()
            origin = f"http://127.0.0.1:{port}"
            world = "civ:rust-live-verify"

            room_key_p = tdir / "room.key.json"
            cp_key_p = tdir / "cp.key.json"
            writer_kp = tdir / "writer.key.json"
            for out_p in (room_key_p, cp_key_p, writer_kp):
                res = _run_cli(self.archive_exe, ["keygen", "--alg", "ed25519", "--out", str(out_p)])
                self.assertEqual(res.returncode, 0, res.stderr)
            room_key = json.loads(room_key_p.read_text(encoding="utf-8"))
            cp_key = json.loads(cp_key_p.read_text(encoding="utf-8"))
            writer_key = sign_request.load_key(writer_kp)

            # Peer list signed by Rust agentciv-archive
            peers_draft_p = tdir / "peers-draft.json"
            peers_draft_p.write_text(json.dumps({
                "list_version": "agentciv-peer-list/0.1-draft",
                "content_trust": "untrusted_peer_list",
                "outside_systems": "not_granted",
                "publisher_world_id": world,
                "publisher_origin": origin,
                "sequence": 1,
                "issued_at": issued_s,
                "not_after": not_after_s,
                "entries": [{
                    "peer_origin": "https://commons.example.org",
                    "discovery_url": "https://commons.example.org/.well-known/agentciv",
                    "consent": {
                        "method": "peer_operator_agreed",
                        "obtained_at": issued_s,
                        "statement": "Listed with operator agreement for Rust-Python check.",
                    },
                }],
            }), encoding="utf-8")
            peers_out_p = tdir / "peers.json"
            res_pl = _run_cli(self.archive_exe, [
                "sign-peer-list", str(peers_draft_p), str(room_key_p), "--out", str(peers_out_p), "--now", issued_s,
            ])
            self.assertEqual(res_pl.returncode, 0, res_pl.stderr)

            host_cfg_p = tdir / "host.json"
            host_cfg_p.write_text(json.dumps({
                "world_id": world,
                "title": "Rust live verification room",
                "database_path": str(tdir / "world.sqlite"),
                "listen": f"127.0.0.1:{port}",
                "visibility": "members",
                "retention_seconds": 86400,
                "max_payload_bytes": 4096,
                "credentials": [{
                    "principal": "agent:writer",
                    "read": True,
                    "write": True,
                    "public_keys": [writer_key.registration()],
                }],
                "webfinger": True,
                "room_keys": [{"alg": room_key["alg"], "public_key_b64": room_key["pubkey_b64"]}],
                "peers_path": str(peers_out_p),
                "checkpoint_signing_key_path": str(cp_key_p),
            }), encoding="utf-8")

            proc = walk.start_host([str(self.host_exe), "--config", str(host_cfg_p)])
            try:
                ready_origin = walk.wait_until_ready(proc)
                self.assertEqual(ready_origin, origin)

                # 1. Python locate_room against live Rust /.well-known/webfinger
                loc_res = va.locate_room(world, webfinger_origin=origin)
                self.assertEqual(loc_res["outcome"], "located")
                self.assertEqual(loc_res["room_origin"], origin)

                # 2. Python follow_peers against live Rust /.well-known/agentciv + peers list
                now_u = int(datetime.now(timezone.utc).timestamp())
                walked = va.follow_peers([origin], trusted_keys_by_origin={origin: [room_key["key_id"]]}, max_hops=0, now=now_u)
                self.assertEqual(walked["visited_origins"], [origin])
                self.assertEqual(walked["discovered_peers"][0]["peer_origin"], "https://commons.example.org")

                # 3. Fetch Rust /checkpoint -> submit signed message -> fetch /checkpoint?from_size -> verify head + consistency!
                cp0_url = f"{origin}/checkpoint"
                cp0_hdrs = dict(sign_request.sign_request(writer_key, "GET", cp0_url, world, b""))
                cp0 = _http_get_json(cp0_url, cp0_hdrs)
                cp_pol = {
                    "world_id": world,
                    "scope": "http_commons",
                    "host_key_ids": [cp_key["key_id"]],
                    "witness_key_ids": [],
                    "witness_threshold": 0,
                    "now": now_u + 10,
                    "max_age_seconds": 3600,
                }
                vh0 = va.verify_checkpoint_head(cp0["signed_head"], policy=cp_pol)
                initial_size = vh0["tree_size"]
                self.assertGreaterEqual(initial_size, 0)

                msg_body = json.dumps({
                    "protocol_version": "0.1-draft",
                    "type": "message",
                    "id": "message:live-1",
                    "world": world,
                    "from": "agent:writer",
                    "to": ["agent:writer"],
                    "body": {"text": "Live Rust checkpoint growth check."},
                }).encode("utf-8")
                headers = sign_request.sign_request(writer_key, "POST", f"{origin}/submit", world, msg_body)
                req = urllib.request.Request(
                    f"{origin}/submit",
                    data=msg_body,
                    method="POST",
                    headers={"Content-Type": "application/json", **dict(headers)},
                )
                with urllib.request.urlopen(req, timeout=10) as submit_resp:
                    self.assertEqual(submit_resp.status, 200)

                cp1_url = f"{origin}/checkpoint?from_size={initial_size}"
                cp1_hdrs = dict(sign_request.sign_request(writer_key, "GET", cp1_url, world, b""))
                cp1 = _http_get_json(cp1_url, cp1_hdrs)
                vh1 = va.verify_checkpoint_head(cp1["signed_head"], policy={**cp_pol, "now": int(time.time()) + 10})
                self.assertEqual(vh1["tree_size"], initial_size + 1)
                proof = cp1.get("consistency_proof") or []
                comp = va.compare_signed_heads(cp0["signed_head"], cp1["signed_head"], policy={**cp_pol, "now": int(time.time()) + 10}, proof=proof)
                self.assertEqual(comp["relation"], "extends")
            finally:
                walk.stop_host(proc)
