"""Tests exercising all Python offline verifiers against repo vectors, fixtures, and loopback servers."""

from __future__ import annotations

from contextlib import redirect_stderr, redirect_stdout
from http.server import BaseHTTPRequestHandler, HTTPServer
import io
import json
from pathlib import Path
import sys
import tempfile
import threading
from typing import Any
import unittest

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(Path(__file__).resolve().parent))
import sign_request  # noqa: E402
import verify_artifacts as va  # noqa: E402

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


class OfflineVerifiersVectorTests(unittest.TestCase):
    def test_archive_bundle_valid_and_invalid_fixtures_plus_tamper(self) -> None:
        valid_raw = (FIXTURES / "valid" / "archive-bundle.json").read_text(encoding="utf-8")
        info = va.inspect_bundle(valid_raw)
        self.assertTrue(info["valid"])
        self.assertEqual(info["world"], "civ:archive-demo")
        self.assertGreaterEqual(info["entry_count"], 1)
        self.assertEqual(len(info["root_digest_sha256"]), 64)

        tampered_obj = json.loads(valid_raw)
        tampered_obj["entries"][0]["record_utf8"] += " "
        with self.assertRaises(va.VerificationError) as ctx:
            va.validate_bundle(json.dumps(tampered_obj))
        self.assertEqual(ctx.exception.code, "digest_mismatch")

        invalid_dir = FIXTURES / "invalid" / "archive-bundle"
        bad_files = sorted(invalid_dir.glob("*.json"))
        self.assertGreaterEqual(len(bad_files), 8)
        for path in bad_files:
            with self.subTest(fixture=path.name):
                with self.assertRaises(va.VerificationError):
                    va.validate_bundle(path.read_text(encoding="utf-8"))

    def test_archive_seal_crypto_vectors(self) -> None:
        data = _load_json(VECTORS / "archive-seal-crypto-vectors.json")
        has_mldsa = sign_request.ml_dsa_available()
        for case in data["positive"]:
            with self.subTest(case=case["id"]):
                seal_text = json.dumps(case["seal"])
                alg = case["alg"]
                if alg == va.SLH_DSA:
                    with self.assertRaises(va.VerificationError) as ctx:
                        va.verify_archive_seal(seal_text)
                    self.assertEqual(ctx.exception.code, "unsupported_algorithm")
                elif case.get("requires_feature") == "pq-seal" and not has_mldsa:
                    with self.assertRaises(va.VerificationError):
                        va.verify_archive_seal(seal_text)
                else:
                    report = va.verify_archive_seal(seal_text)
                    self.assertEqual(report["preimage_sha256"], case["preimage_sha256"])

        for case in data["negative"]:
            with self.subTest(case=case["id"]):
                seal_text = json.dumps(case["seal"])
                with self.assertRaises(va.VerificationError) as ctx:
                    va.verify_archive_seal(seal_text)
                if case["alg"] == va.SLH_DSA and case.get("expected_structural_error") is None:
                    self.assertEqual(ctx.exception.code, "unsupported_algorithm")

    def test_archive_seal_renewal_anchors_and_chains(self) -> None:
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
                    self.assertEqual(
                        [link["policy_status"] for link in rep["links"]],
                        [link["policy_status"] for link in exp["links"]],
                    )

    def test_archive_seal_set_vectors(self) -> None:
        data = _load_json(VECTORS / "archive-seal-set-vectors.json")
        for case in data["cases"]:
            with self.subTest(case=case["id"]):
                has_slh = any(va.SLH_DSA in f for chain in case["members"] for f in chain)
                if has_slh and case["expected"]["policy_satisfied"]:
                    with self.assertRaises(va.VerificationError) as ctx:
                        va.verify_seal_set(case["members"], policy=case["policy"])
                    self.assertEqual(ctx.exception.code, "unsupported_algorithm")
                elif has_slh:
                    with self.assertRaises(va.VerificationError):
                        va.verify_seal_set(case["members"], policy=case["policy"])
                else:
                    rep = va.verify_seal_set(case["members"], policy=case["policy"])
                    self.assertEqual(rep["policy_satisfied"], case["expected"]["policy_satisfied"])

    def test_file_seal_vectors(self) -> None:
        data = _load_json(VECTORS / "file-seal-vectors.json")
        subject_bytes = data["subject"]["utf8"].encode("utf-8")
        for item in data["seals"]:
            with self.subTest(seal=item["id"]):
                alg = item["alg"]
                if alg == va.SLH_DSA:
                    with self.assertRaises(va.VerificationError) as ctx:
                        va.verify_file_seal(
                            subject_bytes,
                            item["file_utf8"],
                            expected_purpose="agentciv-release-manifest",
                            expected_subject_name="SHA256SUMS",
                        )
                    self.assertEqual(ctx.exception.code, "unsupported_algorithm")
                else:
                    rep = va.verify_file_seal(
                        subject_bytes,
                        item["file_utf8"],
                        expected_purpose="agentciv-release-manifest",
                        expected_subject_name="SHA256SUMS",
                    )
                    self.assertTrue(rep["verified"])

        with self.assertRaises(va.VerificationError) as ctx:
            va.verify_file_seal(b"wrong bytes", data["seals"][0]["file_utf8"])
        self.assertEqual(ctx.exception.code, "subject_bytes_mismatch")

    def test_peer_list_vectors(self) -> None:
        data = _load_json(VECTORS / "peer-list-vectors.json")
        by_id = {c["id"]: c for c in data["cases"]}
        for case in data["cases"]:
            with self.subTest(case=case["id"]):
                opts = case["options"]
                now_unix = _as_unix(opts["now"])
                prev_id = opts.get("previous_case")
                prev_bytes = by_id[prev_id]["list_json"].encode("utf-8") if prev_id else None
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

    def test_room_key_rotation_vectors(self) -> None:
        data = _load_json(VECTORS / "room-key-rotation-vectors.json")
        by_id = {c["id"]: c for c in data["cases"]}
        for case in data["cases"]:
            with self.subTest(case=case["id"]):
                opts = case["options"]
                now_unix = _as_unix(opts["now"])
                prev_id = opts.get("previous_case")
                prev_bytes = by_id[prev_id]["document_json"].encode("utf-8") if prev_id else None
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

    def test_referral_and_revocation_vectors(self) -> None:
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

        rev_data = _load_json(VECTORS / "peer-referral-revocation-vectors.json")
        for case in rev_data["cases"]:
            with self.subTest(revocation=case["id"]):
                opts = case["options"]
                now_unix = _as_unix(opts["now"])
                exp = case["expected"]
                raw = case["revocation_json"].encode("utf-8")
                if exp["valid"]:
                    rep = va.verify_referral_revocations(
                        raw,
                        now=now_unix,
                        trusted_key_ids=opts["trusted_key_ids"],
                    )
                    if "signed_sha256" in exp:
                        self.assertEqual(rep["signed_sha256"], exp["signed_sha256"])
                    self.assertEqual(rep["revoked_referral_ids"], exp["revoked_referral_ids"])
                else:
                    with self.assertRaises(va.VerificationError) as ctx:
                        va.verify_referral_revocations(
                            raw,
                            now=now_unix,
                            trusted_key_ids=opts["trusted_key_ids"],
                        )
                    self.assertEqual(ctx.exception.code, exp["error"])

    def test_checkpoint_head_vectors(self) -> None:
        data = _load_json(VECTORS / "checkpoint-head-vectors.json")
        for case in data["cases"]:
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

    def test_webfinger_inspection_and_hostile_uris(self) -> None:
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
        self.assertEqual(len(rep["room_links"]), 1)

        for bad_href in (
            "http://commons.example.org/.well-known/agentciv",
            "https://10.0.0.5/.well-known/agentciv",
            "https://user:pass@commons.example.org/.well-known/agentciv",
            "javascript:alert(1)",
            "https://commons.example.org/.well-known/agentciv?foo=bar",
        ):
            bad_jrd = json.dumps({
                "subject": "https://commons.example.org",
                "links": [{"rel": va.REL_ROOM, "href": bad_href}],
            })
            with self.assertRaises(va.VerificationError):
                va.inspect_webfinger(bad_jrd)

    def test_follow_peers_loopback_walker_and_cli_exit_codes(self) -> None:
        from cryptography.hazmat.primitives.asymmetric import ed25519
        import base64

        seed_a = ed25519.Ed25519PrivateKey.generate()
        seed_b = ed25519.Ed25519PrivateKey.generate()
        pub_a = seed_a.public_key().public_bytes_raw()
        pub_b = seed_b.public_key().public_bytes_raw()
        kid_a = sign_request.key_id("ed25519", pub_a)
        kid_b = sign_request.key_id("ed25519", pub_b)

        payloads: dict[str, dict[str, bytes]] = {"a": {}, "b": {}}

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

        srv_a = HTTPServer(("127.0.0.1", 0), HandlerA)
        srv_b = HTTPServer(("127.0.0.1", 0), HandlerB)
        orig_a = f"http://127.0.0.1:{srv_a.server_port}"
        orig_b = f"http://127.0.0.1:{srv_b.server_port}"

        def sign_list(world: str, pub_orig: str, peer_orig: str, key: ed25519.Ed25519PrivateKey, kid: str, pub: bytes) -> bytes:
            doc: dict[str, Any] = {
                "list_version": "agentciv-peer-list/0.1-draft",
                "content_trust": "untrusted_peer_list",
                "outside_systems": "not_granted",
                "publisher_world_id": world,
                "publisher_origin": pub_orig,
                "sequence": 1,
                "issued_at": "2026-12-01T00:00:00Z",
                "not_after": "2026-12-15T00:00:00Z",
                "entries": [{
                    "peer_origin": peer_orig,
                    "discovery_url": f"{peer_orig}/.well-known/agentciv",
                    "consent": {
                        "method": "peer_operator_agreed",
                        "obtained_at": "2026-12-01T00:00:00Z",
                        "statement": "Loopback test peer agreement.",
                    },
                }],
                "signatures": [{"alg": "ed25519", "key_id": kid, "pubkey_b64": base64.b64encode(pub).decode("ascii"), "signature_b64": "AA=="}],
            }
            content = va._peer_list_content(doc)
            sig = key.sign(f"{content}ed25519\n{kid}\n".encode("utf-8"))
            doc["signatures"][0]["signature_b64"] = base64.b64encode(sig).decode("ascii")
            return json.dumps(doc).encode("utf-8")

        payloads["a"] = {
            "/.well-known/agentciv": json.dumps({"id": "civ:room-a", "endpoints": {"peers": f"{orig_a}/.well-known/agentciv-peers.json"}}).encode("utf-8"),
            "/.well-known/agentciv-peers.json": sign_list("civ:room-a", orig_a, orig_b, seed_a, kid_a, pub_a),
        }
        payloads["b"] = {
            "/.well-known/agentciv": json.dumps({"id": "civ:room-b", "endpoints": {"peers": f"{orig_b}/.well-known/agentciv-peers.json"}}).encode("utf-8"),
            "/.well-known/agentciv-peers.json": sign_list("civ:room-b", orig_b, orig_a, seed_b, kid_b, pub_b),
        }
        t_a = threading.Thread(target=srv_a.serve_forever, daemon=True)
        t_b = threading.Thread(target=srv_b.serve_forever, daemon=True)
        t_a.start()
        t_b.start()
        try:
            now_unix = va.parse_utc_seconds("2026-12-05T00:00:00Z")
            walked = va.follow_peers([orig_a], trusted_keys_by_origin={orig_a: [kid_a], orig_b: [kid_b]}, now=now_unix)
            self.assertEqual(walked["visited_origins"], sorted([orig_a, orig_b]))
            self.assertEqual(walked["verified_lists"], 2)

            with self.assertRaises(va.VerificationError) as ctx:
                va.follow_peers([orig_a], trusted_keys_by_origin={orig_a: [kid_a]}, now=va.parse_utc_seconds("2026-12-20T00:00:00Z"))
            self.assertEqual(ctx.exception.code, "expired")

            with self.assertRaises(va.VerificationError):
                va.follow_peers(["https://untrusted.example.org"], trusted_keys_by_origin={}, now=now_unix)

            with redirect_stdout(io.StringIO()):
                self.assertEqual(
                    va.main([
                        "follow-peers", orig_a,
                        "--trusted-key", f"{orig_a}={kid_a}",
                        "--trusted-key", f"{orig_b}={kid_b}",
                        "--max-hops", "1",
                        "--now", "2026-12-05T00:00:00Z",
                        "--json",
                    ]),
                    0,
                )
        finally:
            srv_a.shutdown()
            srv_b.shutdown()
            srv_a.server_close()
            srv_b.server_close()

        # CLI invocations across every subcommand: 0 valid, 1 failure, 2 usage error
        with tempfile.TemporaryDirectory() as tmp:
            tmp_dir = Path(tmp)
            bundle_path = FIXTURES / "valid" / "archive-bundle.json"
            out = io.StringIO()
            with redirect_stdout(out):
                self.assertEqual(va.main(["--help"]), 0)
                self.assertEqual(va.main(["--json", "inspect-bundle", str(bundle_path)]), 0)
            self.assertTrue(json.loads(out.getvalue()[out.getvalue().find("{"):])["valid"])

            crypto_vec = _load_json(VECTORS / "archive-seal-crypto-vectors.json")["positive"][0]
            seal_p = tmp_dir / "seal.json"
            seal_p.write_text(json.dumps(crypto_vec["seal"]), encoding="utf-8")
            with redirect_stdout(io.StringIO()):
                self.assertEqual(va.main(["verify-seal", str(seal_p)]), 0)

            fs_vec = _load_json(VECTORS / "file-seal-vectors.json")
            subj_p = tmp_dir / "SHA256SUMS"
            fseal_p = tmp_dir / "file.seal.json"
            subj_p.write_bytes(fs_vec["subject"]["utf8"].encode("utf-8"))
            fseal_p.write_text(fs_vec["seals"][0]["file_utf8"], encoding="utf-8")
            with redirect_stdout(io.StringIO()):
                self.assertEqual(
                    va.main(["verify-file-seal", str(subj_p), str(fseal_p), "--purpose", "agentciv-release-manifest", "--subject-name", "SHA256SUMS"]),
                    0,
                )

            pl_vec = next(c for c in _load_json(VECTORS / "peer-list-vectors.json")["cases"] if c["expected"]["valid"] and c["options"].get("trusted_key_ids"))
            pl_p = tmp_dir / "peers.json"
            pl_p.write_text(pl_vec["list_json"], encoding="utf-8")
            with redirect_stdout(io.StringIO()):
                self.assertEqual(
                    va.main(["verify-peer-list", str(pl_p), "--now", str(_as_unix(pl_vec["options"]["now"])), "--trusted-key-id", pl_vec["options"]["trusted_key_ids"][0]]),
                    0,
                )

            rot_vec = next(c for c in _load_json(VECTORS / "room-key-rotation-vectors.json")["cases"] if c["expected"]["valid"] and c["options"].get("trusted_key_ids"))
            rot_p = tmp_dir / "rot.json"
            rot_p.write_text(rot_vec["document_json"], encoding="utf-8")
            with redirect_stdout(io.StringIO()):
                self.assertEqual(
                    va.main(["verify-rotations", str(rot_p), "--now", str(_as_unix(rot_vec["options"]["now"])), "--trusted-key-id", rot_vec["options"]["trusted_key_ids"][0]]),
                    0,
                )

            ref_vec = _load_json(VECTORS / "peer-referral-vectors.json")["cases"][0]
            ref_p = tmp_dir / "ref.json"
            ref_p.write_text(ref_vec["referral_json"], encoding="utf-8")
            with redirect_stdout(io.StringIO()):
                self.assertEqual(
                    va.main(["verify-referral", str(ref_p), "--trusted-key-id", ref_vec["options"]["trusted_key_ids"][0], "--audience", ref_vec["options"]["audiences"][0], "--now", ref_vec["options"]["now"]]),
                    0,
                )

            rev_vec = _load_json(VECTORS / "peer-referral-revocation-vectors.json")["cases"][0]
            rev_p = tmp_dir / "rev.json"
            rev_p.write_text(rev_vec["revocation_json"], encoding="utf-8")
            with redirect_stdout(io.StringIO()):
                self.assertEqual(
                    va.main(["verify-revocations", str(rev_p), "--trusted-key-id", rev_vec["options"]["trusted_key_ids"][0], "--now", str(_as_unix(rev_vec["options"]["now"]))]),
                    0,
                )

            jrd_p = tmp_dir / "jrd.json"
            jrd_p.write_text(json.dumps({
                "subject": "https://commons.example.org",
                "links": [{"rel": va.REL_ROOM, "href": "https://commons.example.org/.well-known/agentciv"}],
            }), encoding="utf-8")
            with redirect_stdout(io.StringIO()):
                self.assertEqual(va.main(["inspect-webfinger", str(jrd_p)]), 0)

            cp_vec = _load_json(VECTORS / "checkpoint-head-vectors.json")["cases"][0]
            hd_p, pol_p = tmp_dir / "head.json", tmp_dir / "pol.json"
            hd_p.write_text(json.dumps(cp_vec["head"]), encoding="utf-8")
            pol_p.write_text(json.dumps(cp_vec["policy"]), encoding="utf-8")
            with redirect_stdout(io.StringIO()):
                self.assertEqual(va.main(["verify-checkpoint", str(hd_p), str(pol_p)]), 0)

            bad_json = tmp_dir / "bad.json"
            bad_json.write_text('{"protocol_version":"bad"}', encoding="utf-8")
            with redirect_stdout(io.StringIO()), redirect_stderr(io.StringIO()):
                self.assertEqual(va.main([]), 2)
                self.assertEqual(va.main(["inspect-bundle", str(bad_json), "--json"]), 1)
                self.assertEqual(va.main(["verify-seal", "--json"]), 2)
                self.assertEqual(va.main(["verify-peer-list", str(bad_json), "--now"]), 2)
                self.assertEqual(va.main(["unknown-cmd", "--json"]), 2)

    def test_stdlib_schema_fallback_when_jsonschema_unavailable(self) -> None:
        from unittest import mock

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
            self.assertTrue(va._matches_type(["integer", "string"], 7))
            self.assertFalse(va._matches_type("integer", True))
            self.assertFalse(va._stdlib_is_valid({"uniqueItems": True, "type": "array"}, {}, [1, 1]))
            self.assertTrue(va._stdlib_is_valid({"uniqueItems": True, "type": "array"}, {}, [1, True]))
            self.assertFalse(va._stdlib_is_valid({"if": {"type": "string"}, "then": {"minLength": 5}}, {}, "hi"))
