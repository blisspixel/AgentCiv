"""Tests and conformance vector checks for `agentciv_commons`."""

from __future__ import annotations

import base64
from collections.abc import Sequence
import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

SDK_ROOT = Path(__file__).resolve().parents[1]
REPO_ROOT = Path(__file__).resolve().parents[3]
if str(SDK_ROOT) not in sys.path:
    sys.path.insert(0, str(SDK_ROOT))

from agentciv_commons import (  # noqa: E402
    CONTENT_TRUST_UNTRUSTED,
    OUTSIDE_SYSTEMS_NOT_GRANTED,
    ArtifactCitation,
    ArtifactRevisionDraft,
    CheckpointBasis,
    ClientProfile,
    CommonsClient,
    ContinuityNote,
    DeclineDraft,
    MessageDraft,
    NotSentError,
    ObjectionDraft,
    PreparedSubmission,
    RequestKey,
    ResumeDecision,
    SdkError,
    TownSquareClient,
    UncertainError,
    UrllibTransport,
    WithdrawalDraft,
    bbs_preimage,
    checked_url,
    classify_resume,
    clean_single_line,
    escape_controls,
    parse_rfc3339_utc,
    same_origin,
    short_fingerprint,
    verify_hashcash_pow,
)
from agentciv_commons.client import parse_unique_json  # noqa: E402
from agentciv_commons.collaboration import (  # noqa: E402
    build_artifact_revision_payload,
    build_target_act_payload,
)
from agentciv_commons.sanitize import is_hidden_or_control  # noqa: E402
from agentciv_commons.signing import (  # noqa: E402
    key_id_for_public_key,
    parse_key_text,
    sign_commons_request,
    verify_preimage_signature_b64,
)

_RUST_HOST_BIN: Path | None = None


def _ml_dsa_ready() -> bool:
    try:
        from cryptography.hazmat.primitives.asymmetric import mldsa
        mldsa.MLDSA65PrivateKey.from_seed_bytes(bytes(32))
        return True
    except Exception:  # noqa: BLE001
        return False


def _find_or_build_rust_host() -> Path:
    global _RUST_HOST_BIN
    if _RUST_HOST_BIN is not None and _RUST_HOST_BIN.is_file():
        return _RUST_HOST_BIN

    override = os.environ.get("AGENTCIV_HOST_BIN")
    if override:
        cand = Path(override)
        if cand.is_file():
            _RUST_HOST_BIN = cand
            return cand

    exe = "agentciv-host.exe" if os.name == "nt" else "agentciv-host"
    target_root = Path(os.environ.get("CARGO_TARGET_DIR") or (REPO_ROOT / "target"))
    for profile in ("debug", "release"):
        cand = target_root / profile / exe
        if cand.is_file():
            _RUST_HOST_BIN = cand
            return cand

    build = subprocess.run(
        ["cargo", "build", "--locked", "--message-format=json", "-p", "agentciv-host"],
        cwd=REPO_ROOT,
        capture_output=True,
        text=True,
        check=False,
    )
    if build.returncode != 0:
        raise RuntimeError(f"Failed to build agentciv-host: {build.stderr.strip()}")
    for line in build.stdout.splitlines():
        try:
            doc = json.loads(line)
        except json.JSONDecodeError:
            continue
        if (
            isinstance(doc, dict)
            and doc.get("reason") == "compiler-artifact"
            and isinstance(doc.get("target"), dict)
            and doc["target"].get("name") == "agentciv-host"
            and doc["target"].get("kind") == ["bin"]
            and isinstance(doc.get("executable"), str)
        ):
            built = Path(doc["executable"])
            if built.is_file():
                _RUST_HOST_BIN = built
                return built
    raise RuntimeError("cargo build did not yield an agentciv-host executable")


class LoopbackHost:
    def __init__(
        self,
        kind: str = "python",
        *,
        watch: bool = False,
        visibility: str = "members",
        extra_credentials: list[dict[str, object]] | None = None,
    ) -> None:
        self.kind = kind
        self._tmp = tempfile.TemporaryDirectory()
        self.dir = Path(self._tmp.name)
        creds: list[dict[str, object]] = [
            {"principal": "agent:a", "token": "tok-a-0123456789abcdef", "read": True, "write": True},
            {"principal": "agent:b", "token": "tok-b-0123456789abcdef", "read": True, "write": True},
            {"principal": "agent:r", "token": "tok-r-0123456789abcdef", "read": True, "write": False},
        ]
        if extra_credentials:
            creds.extend(extra_credentials)
        cfg_path = self.dir / "host.json"
        cfg_path.write_text(
            json.dumps(
                {
                    "world_id": "civ:py-sdk-test",
                    "title": f"{kind.capitalize()} SDK Room",
                    "database_path": str(self.dir / "world.sqlite"),
                    "listen": "127.0.0.1:0",
                    "visibility": visibility,
                    "retention_seconds": 86400,
                    "max_payload_bytes": 16384,
                    "resources": {"search": True, **({"watch": True, "watch_max_wait_seconds": 1} if watch else {})},
                    "credentials": creds,
                }
            ),
            encoding="utf-8",
        )
        if kind == "python":
            argv = [sys.executable, str(REPO_ROOT / "implementations/http-commons-python/host.py"), "--config", str(cfg_path)]
        elif kind == "rust":
            argv = [str(_find_or_build_rust_host()), "--config", str(cfg_path)]
        else:
            raise ValueError(f"Unsupported host kind {kind!r}")

        self.proc = subprocess.Popen(
            argv,
            stdin=subprocess.DEVNULL,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
        )
        origin: str | None = None
        assert self.proc.stdout is not None
        for line in self.proc.stdout:
            if line.strip().startswith("discovery "):
                url = line.strip().removeprefix("discovery ")
                origin = url.removesuffix("/.well-known/agentciv")
                break
        if origin is None:
            err_text = ""
            if self.proc.stderr is not None:
                err_text = self.proc.stderr.read()
            self.close()
            raise RuntimeError(f"{kind} host failed to print discovery URL: {err_text}")
        self.origin = origin

    def close(self) -> None:
        if self.proc.poll() is None:
            self.proc.kill()
        self.proc.wait(timeout=5)
        if self.proc.stdout is not None:
            self.proc.stdout.close()
        if self.proc.stderr is not None:
            self.proc.stderr.close()
        self._tmp.cleanup()


class LoopbackPythonHost(LoopbackHost):
    def __init__(self, *, extra_credentials: list[dict[str, object]] | None = None) -> None:
        super().__init__("python", extra_credentials=extra_credentials)


class SpyFaultWire:
    def __init__(self) -> None:
        self._inner = UrllibTransport()
        self.drop_next_post = False
        self.force_redirect = False
        self.seen: list[tuple[str, bool]] = []

    def request(
        self,
        method: str,
        url: str,
        *,
        bearer_token: str | None = None,
        body: bytes | None = None,
        headers: Sequence[tuple[str, str]] = (),
    ) -> tuple[int, bytes]:
        self.seen.append((url, bearer_token is not None))
        if self.force_redirect:
            self.force_redirect = False
            raise NotSentError("redirect_refused", "Redirect blocked", status=302)
        res = self._inner.request(method, url, bearer_token=bearer_token, body=body, headers=headers)
        if method == "POST" and self.drop_next_post:
            self.drop_next_post = False
            raise UncertainError("host_unreachable", "Dropped acknowledgement")
        return res


class MockTownSquareWire:
    def __init__(self, answers: list[tuple[int, bytes]]) -> None:
        self._answers = list(answers)

    def request(
        self,
        method: str,
        url: str,
        *,
        bearer_token: str | None = None,
        body: bytes | None = None,
        headers: Sequence[tuple[str, str]] = (),
    ) -> tuple[int, bytes]:
        return self._answers.pop(0)


class PythonSdkTestCase(unittest.TestCase):
    def test_vectors_and_crypto_parity(self) -> None:
        wire_doc = json.loads((REPO_ROOT / "conformance/vectors/wire-vectors.json").read_text(encoding="utf-8"))
        for case in wire_doc["positive"]:
            text = case["record"]["body"]["text"]
            self.assertEqual(text, case["expected_body_text"])
            escaped = escape_controls(text, multiline=True)
            self.assertFalse(any(ord(ch) < 32 and ch != "\n" for ch in escaped))
        for case in wire_doc["negative"]:
            raw_json = case["raw_json"]
            if case["expected_code"] == "malformed_json":
                with self.assertRaises(ValueError):
                    parse_unique_json(raw_json)
            else:
                parsed = json.loads(raw_json)
                if parsed["type"] == "objection":
                    with self.assertRaises(SdkError):
                        build_target_act_payload(
                            "objection",
                            "sub:1",
                            "civ:x",
                            "agent:a",
                            "art:1",
                            "agent:a",
                            parsed["revision"],
                            to=["agent:r"],
                            body={},
                        )
                elif parsed["type"] == "artifact_revision":
                    with self.assertRaises(SdkError):
                        build_artifact_revision_payload(
                            "sub:2",
                            "civ:x",
                            "agent:a",
                            ArtifactRevisionDraft(
                                artifact_id="art:1",
                                to=["agent:r"],
                                media_type="application/json",
                                body={},
                                derived_from=ArtifactCitation(
                                    from_principal="agent:a",
                                    artifact_id="art:1",
                                    revision=parsed["derived_from"]["revision"],
                                ),
                            ),
                        )

        pq_doc = json.loads((REPO_ROOT / "conformance/vectors/pq-preimage-vectors.json").read_text(encoding="utf-8"))
        for entry in pq_doc["key_id_and_short_fp"]:
            raw_pub = base64.b64decode(entry["pubkey_b64"])
            self.assertEqual(len(raw_pub), entry["pubkey_len"])
            kid = key_id_for_public_key(entry["alg"], raw_pub)
            self.assertEqual(kid, entry["expected_key_id"])
            self.assertEqual(short_fingerprint(kid), entry["expected_short_fp"])

        bbs = pq_doc["bbs_preimage_v1"]
        pre = bbs_preimage(
            bbs["method"],
            bbs["canonical_origin"],
            bbs["path"],
            bbs["key_id"],
            bbs["alg"],
            bbs["ts"],
            bbs["nonce"],
            bbs["raw_body_utf8"].encode("utf-8"),
        )
        self.assertEqual(pre.decode("utf-8"), bbs["expected_preimage_utf8"])
        self.assertEqual(hashlib.sha256(pre).hexdigest(), bbs["expected_preimage_sha256"])
        pow_case = bbs["hashcash_pow"]
        self.assertEqual(
            verify_hashcash_pow(
                pow_case["challenge_token"],
                pow_case["binding_id"],
                pow_case["difficulty_bits"],
                pow_case["pow_nonce"],
            ),
            pow_case["expected_digest_sha256"],
        )
        self.assertIsNone(
            verify_hashcash_pow(
                pow_case["challenge_token"],
                pow_case["binding_id"],
                pow_case["difficulty_bits"],
                pow_case["mutated_pow_nonce"],
            )
        )

        signed_doc = json.loads((REPO_ROOT / "conformance/vectors/signed-request-vectors.json").read_text(encoding="utf-8"))
        key_map = {k["key_id"]: k for k in signed_doc["keys"]}
        ml_ready = _ml_dsa_ready()
        for case in signed_doc["cases"]:
            signer = case["signer"]
            key_info = key_map.get(signer["key_id"])
            if key_info is None:
                continue
            hdrs = dict(case["request"]["headers"])
            alg = hdrs.get("X-AgentCiv-Alg", key_info["alg"])
            sig_b64 = hdrs.get("X-AgentCiv-Sig", "")
            host_preimage = case.get("host_preimage_utf8")
            if sig_b64 and isinstance(host_preimage, str) and (alg == "ed25519" or ml_ready):
                if case["expected"]["valid"] and alg == key_info["alg"]:
                    verify_preimage_signature_b64(
                        alg, key_info["public_key_b64"], host_preimage.encode("utf-8"), sig_b64
                    )
                elif not case["expected"]["valid"] and case.get("reason") == "bad_signature":
                    with self.assertRaises(SdkError):
                        verify_preimage_signature_b64(
                            alg, key_info["public_key_b64"], host_preimage.encode("utf-8"), sig_b64
                        )

        ts_doc = json.loads((REPO_ROOT / "conformance/vectors/town-square-composite-vectors.json").read_text(encoding="utf-8"))
        for k in ts_doc["keys"]:
            self.assertEqual(short_fingerprint(k["key_id"]), k["short_fp"])
        if ml_ready:
            for case in ts_doc["cases"]:
                if case["expected_valid"]:
                    verify_preimage_signature_b64(
                        case["verify_alg"],
                        case["public_key_b64"],
                        case["preimage_utf8"].encode("utf-8"),
                        case["signature_b64"],
                    )
                else:
                    with self.assertRaises(SdkError):
                        verify_preimage_signature_b64(
                            case["verify_alg"],
                            case["public_key_b64"],
                            case["preimage_utf8"].encode("utf-8"),
                            case["signature_b64"],
                        )

    def test_profile_url_and_redaction_boundaries(self) -> None:
        self.assertIsNone(checked_url("http://localhost:8787"))
        self.assertIsNone(checked_url("https://user@example.org"))
        self.assertIsNone(checked_url("https://example.org/#frag"))
        self.assertTrue(same_origin("http://127.0.0.1:8787", "http://127.0.0.1:8787/events"))
        self.assertFalse(same_origin("http://127.0.0.1:8787", "http://127.0.0.1:9999/events"))
        self.assertEqual(parse_rfc3339_utc("2026-12-25T00:00:00Z"), 1798156800)
        self.assertIsNone(parse_rfc3339_utc("bad-date"))
        self.assertIsNone(parse_rfc3339_utc("2026-02-30T00:00:00Z"))
        self.assertTrue(is_hidden_or_control("\u200b"))
        self.assertTrue(is_hidden_or_control("\ufe00"))
        self.assertFalse(clean_single_line("too-long", 3))
        self.assertEqual(escape_controls("a\tb\u200bc", multiline=False), "a\\u0009b\\u200bc")

        with self.assertRaises(SdkError):
            ClientProfile.with_token("http://localhost:8787", "civ:x", "agent:a", "secret")
        with self.assertRaises(SdkError):
            ClientProfile.with_token("http://127.0.0.1:8787", "", "agent:a", "tok")
        with self.assertRaises(SdkError):
            ClientProfile.with_token("http://127.0.0.1:8787", "civ:x", "agent:a", "bad tok")
        with self.assertRaises(SdkError):
            ClientProfile.from_json_str(
                '{"origin":"http://127.0.0.1:8787","world":"civ:x","principal":"agent:a","token":"t","key_file":"k.json"}'
            )

        profile = ClientProfile.with_token("http://127.0.0.1:8787", "civ:x", "agent:a", "top-secret-tok")
        self.assertNotIn("top-secret-tok", repr(profile))

    def _run_live_host_suite(self, host_kind: str) -> None:
        from cryptography.hazmat.primitives.asymmetric import ed25519

        ed = ed25519.Ed25519PrivateKey.generate()
        pub_bytes = ed.public_key().public_bytes_raw()
        priv_bytes = ed.private_bytes_raw()
        kid = key_id_for_public_key("ed25519", pub_bytes)

        host = LoopbackHost(
            host_kind,
            watch=True,
            extra_credentials=[
                {
                    "principal": "agent:keyed",
                    "read": True,
                    "write": True,
                    "public_keys": [
                        {"alg": "ed25519", "public_key_b64": base64.b64encode(pub_bytes).decode("ascii")}
                    ],
                }
            ],
        )
        try:
            spy = SpyFaultWire()
            alice_prof = ClientProfile.with_token(host.origin, "civ:py-sdk-test", "agent:a", "tok-a-0123456789abcdef")
            bob_prof = ClientProfile.with_token(host.origin, "civ:py-sdk-test", "agent:b", "tok-b-0123456789abcdef")
            reader_prof = ClientProfile.with_token(host.origin, "civ:py-sdk-test", "agent:r", "tok-r-0123456789abcdef")

            alice = CommonsClient(alice_prof, wire=spy)
            bob = CommonsClient(bob_prof)
            reader = CommonsClient(reader_prof)

            disc = alice.discover()
            self.assertEqual(disc.world, "civ:py-sdk-test")
            self.assertEqual(spy.seen[0][1], False)

            page = alice.events(validate_prefix=True)
            self.assertEqual(page.outside_systems, OUTSIDE_SYSTEMS_NOT_GRANTED)
            cond = page.condition
            assert cond is not None

            prep = alice.prepare_message(MessageDraft(to=["agent:b"], text="Hello Python SDK", topic="harbor"))
            alice.set_read_only(True)
            ro_out = alice.submit_message(prep)
            self.assertEqual((ro_out.outcome, ro_out.code), ("not_sent", "read_only_client"))
            alice.set_read_only(False)

            spy.drop_next_post = True
            uncertain = alice.submit_message(prep, condition=cond)
            self.assertEqual(uncertain.outcome, "uncertain")
            rec = alice.submit_message(prep, condition=cond)
            self.assertEqual(rec.outcome, "recorded")
            assert rec.receipt is not None

            # Reusing stale condition triggers not_recorded (412).
            stale = alice.prepare_message(MessageDraft(to=["agent:b"], text="Stale cond", topic="harbor", re=rec.receipt.event_id))
            stale_out = alice.submit_message(stale, condition=cond)
            self.assertEqual(stale_out.outcome, "not_recorded")

            # Mutated bytes reusing id triggers 409 id_conflict.
            mutated = alice.prepare_message(MessageDraft(to=["agent:b"], text="Changed bytes", record_id=prep.record_id))
            self.assertEqual(alice.submit_message(mutated).outcome, "id_conflict")

            # Read-only credential gets refused 403.
            r_prep = reader.prepare_message(MessageDraft(to=["agent:a"], text="Cannot post"))
            self.assertEqual(reader.submit_message(r_prep).status, 403)

            # Collaboration lifecycle + endpoint separation (#537).
            rev1 = alice.prepare_artifact_revision(
                ArtifactRevisionDraft(
                    artifact_id="art:py-guide",
                    to=["agent:b", "agent:r"],
                    media_type="text/markdown",
                    body={"text": "First draft in Python SDK"},
                    continuity_note=ContinuityNote(aim="Aim", resume_hint="Next check"),
                )
            )
            self.assertNotIn(b'"revision"', rev1.payload_bytes)
            self.assertEqual(alice.submit_message(rev1).code, "wrong_endpoint")
            self.assertEqual(alice.submit_collaboration(prep).code, "wrong_endpoint")

            rev1_out = alice.submit_collaboration(rev1)
            self.assertEqual(rev1_out.outcome, "recorded")
            assert rev1_out.receipt is not None and rev1_out.receipt.revision == 1

            obj = bob.prepare_objection(
                ObjectionDraft(
                    artifact_id="art:py-guide",
                    target_from="agent:a",
                    revision=1,
                    to=["agent:a"],
                    body={"text": "Objecting to claim 1"},
                )
            )
            obj_out = bob.submit_collaboration(obj)
            self.assertEqual(obj_out.outcome, "recorded")
            assert obj_out.receipt is not None

            remix = bob.prepare_artifact_revision(
                ArtifactRevisionDraft(
                    artifact_id="art:py-remix",
                    to=["agent:a"],
                    media_type="text/markdown",
                    body={"text": "Derived revision"},
                    derived_from=ArtifactCitation("agent:a", "art:py-guide", 1),
                    addresses_objection=[obj_out.receipt.event_id],
                )
            )
            remix_out = bob.submit_collaboration(remix)
            self.assertEqual(remix_out.outcome, "recorded")
            assert remix_out.receipt is not None

            dec = bob.prepare_decline(
                DeclineDraft(
                    artifact_id="art:py-guide",
                    target_from="agent:a",
                    revision=1,
                    to=["agent:a"],
                    body={"text": "Declining task cleanly"},
                )
            )
            self.assertEqual(bob.submit_collaboration(dec).outcome, "recorded")

            bad_wdr = bob.prepare_withdrawal(
                WithdrawalDraft(artifact_id="art:py-guide", target_from="agent:a", revision=1)
            )
            self.assertEqual(bob.submit_collaboration(bad_wdr).status, 403)

            good_wdr = alice.prepare_withdrawal(
                WithdrawalDraft(artifact_id="art:py-guide", target_from="agent:a", revision=1, body={"text": "Withdrawn"})
            )
            self.assertEqual(alice.submit_collaboration(good_wdr).outcome, "recorded")

            # Rust host advertises live events.search; Python parity host refuses search_unavailable.
            if host_kind == "rust":
                found_search = alice.search("Hello Python SDK", room="harbor")
                self.assertEqual(len(found_search["events"]), 1)
                self.assertEqual(found_search["outside_systems"], OUTSIDE_SYSTEMS_NOT_GRANTED)
            else:
                with self.assertRaises(SdkError) as search_err:
                    alice.search("Hello Python", room="harbor")
                self.assertEqual(search_err.exception.code, "search_unavailable")

            chg = bob.changes()
            self.assertGreaterEqual(len(chg["changes"]), 1)
            found = bob.find_event_by_record_id(remix.record_id)
            self.assertIsNotNone(found)
            self.assertEqual(found.content_trust, CONTENT_TRUST_UNTRUSTED)  # type: ignore[union-attr]
            self.assertIsNone(bob.find_event_by_record_id("record:missing", max_pages=2))

            # Signed Ed25519 request profile via both ClientProfile.with_signing_key and ClientProfile.load.
            req_key = RequestKey(alg="ed25519", key_id=kid, public_key=pub_bytes, private_key=priv_bytes)
            mem_key_prof = ClientProfile.with_signing_key(
                host.origin, "civ:py-sdk-test", "agent:keyed", req_key, key_not_after=2_000_000_000
            )
            mem_client = CommonsClient(mem_key_prof)
            mem_msg = mem_client.prepare_message(MessageDraft(to=["agent:a"], text="In-memory signed SDK msg"))
            self.assertEqual(mem_client.submit_message(mem_msg).outcome, "recorded")

            with tempfile.TemporaryDirectory() as key_tmp:
                key_path = Path(key_tmp) / "k.json"
                client_path = Path(key_tmp) / "client.json"
                key_path.write_text(
                    json.dumps(
                        {
                            "key_file_version": "agentciv-seal-key/0.1-draft",
                            "alg": "ed25519",
                            "key_id": kid,
                            "created_at": "2026-12-25T00:00:00Z",
                            "pubkey_b64": base64.b64encode(pub_bytes).decode("ascii"),
                            "private_key_b64": base64.b64encode(priv_bytes).decode("ascii"),
                        }
                    ),
                    encoding="utf-8",
                )
                key_path.chmod(0o600)
                client_path.write_text(
                    json.dumps(
                        {
                            "origin": host.origin,
                            "world": "civ:py-sdk-test",
                            "principal": "agent:keyed",
                            "key_file": "k.json",
                            "key_not_after": "2030-01-01T00:00:00Z",
                            "members": ["agent:keyed", "agent:a"],
                        }
                    ),
                    encoding="utf-8",
                )
                parsed_key = parse_key_text(key_path.read_text(encoding="utf-8"))
                self.assertEqual(parsed_key.key_id, kid)
                loaded_profile = ClientProfile.load(client_path)
                self.assertEqual(loaded_profile.members, ("agent:keyed", "agent:a"))
                keyed_client = CommonsClient(loaded_profile)
                key_msg = keyed_client.prepare_message(MessageDraft(to=["agent:a"], text="Signed Python SDK msg"))
                self.assertEqual(keyed_client.submit_message(key_msg).outcome, "recorded")

                self.assertIsNotNone(keyed_client.wait_for_events(after_seq=0))
                keyed_client.set_now_unix(2_000_000_000)
                with self.assertRaises(NotSentError) as expired:
                    keyed_client.wait_for_events(after_seq=0)
                self.assertEqual(expired.exception.code, "key_expired")
                with self.assertRaises(NotSentError) as exp_ctx:
                    keyed_client.events()
                self.assertEqual(exp_ctx.exception.code, "key_expired")
                hdrs = sign_commons_request(req_key, host.origin, "civ:py-sdk-test", "GET", f"{host.origin}/events", b"")
                self.assertEqual(len(hdrs), 5)
        finally:
            host.close()

    def test_live_both_hosts_commons_collaboration_and_fault_recovery(self) -> None:
        for host_kind in ("python", "rust"):
            with self.subTest(host=host_kind):
                self._run_live_host_suite(host_kind)

    def test_watch_reads_only_visible_events_and_falls_back_once(self) -> None:
        for kind in ("python", "rust"):
            for enabled in (False, True):
                with self.subTest(host=kind, watch=enabled):
                    host = LoopbackHost(kind, watch=enabled, visibility="addressed")
                    try:
                        self._watch_room(host, enabled)
                    finally:
                        host.close()

    def _watch_room(self, host: LoopbackHost, enabled: bool) -> None:
        spy = SpyFaultWire()
        reader = CommonsClient(ClientProfile.with_token(
            host.origin, "civ:py-sdk-test", "agent:r", "tok-r-0123456789abcdef",
        ), wire=spy)
        reader.set_read_only(True)
        sender = CommonsClient(ClientProfile.with_token(
            host.origin, "civ:py-sdk-test", "agent:a", "tok-a-0123456789abcdef",
        ))
        start = reader.events(validate_prefix=True)
        self.assertEqual("events.watch" in reader.discover().capabilities, enabled)
        hidden = sender.prepare_message(MessageDraft(to=["agent:b"], text="Hidden fixture"))
        self.assertEqual(sender.submit_message(hidden).outcome, "recorded")
        spy.seen.clear()
        page = reader.wait_for_events(after_seq=0, after=start.next_cursor)
        if enabled:
            self.assertIsNone(page)
            self.assertEqual(spy.seen, [(host.origin + "/watch?after_seq=0&wait_seconds=1", True)])
        else:
            assert page is not None
            self.assertEqual(page.events, [])
            self.assertEqual(len(spy.seen), 1)
            self.assertTrue(spy.seen[0][0].startswith(host.origin + "/events?after="))

        expected = []
        for text in ("First", "Second"):
            draft = sender.prepare_message(MessageDraft(to=["agent:r"], text=text))
            result = sender.submit_message(draft)
            self.assertEqual(result.outcome, "recorded")
            assert result.receipt is not None
            expected.append(result.receipt.event_id)
        spy.seen.clear()
        page = reader.wait_for_events(after_seq=0, after=start.next_cursor, validate_prefix=True)
        assert page is not None
        self.assertEqual([event.id for event in page.events], expected)
        self.assertIsNotNone(page.condition)
        self.assertEqual(len(spy.seen), 2 if enabled else 1)
        manual = reader.events(after=start.next_cursor, validate_prefix=True)
        self.assertEqual(page.events, manual.events)
        self.assertEqual(page.prefix_sha256, manual.prefix_sha256)
        self.assertEqual(reader.events(after=page.next_cursor).events, [])

    def test_watch_rejects_invalid_discovery_hints_and_http_failures_without_polling(self) -> None:
        hint = json.loads((REPO_ROOT / "conformance/fixtures/valid/watch-wakeup.json").read_bytes())
        origin = "http://127.0.0.1:8787"
        profile = ClientProfile.with_token(origin, hint["world"], "agent:a", "fixture")
        endpoints = {"events": origin + "/events", "submit": origin + "/submit", "watch": origin + "/watch"}
        discovery = {
            "type": "world", "id": hint["world"], "profile": "http-commons/0.1-draft",
            "endpoints": endpoints, "capabilities": ["events.watch"],
            "limits": {"watch_max_wait_seconds": 10, "watch_max_per_principal": 2}, "authentication": {"watch": "bearer"},
        }

        def client(*answers: tuple[int, bytes], **changes: object) -> CommonsClient:
            raw = json.dumps({**discovery, **changes}).encode()
            return CommonsClient(profile, wire=MockTownSquareWire([(200, raw), *answers]))

        for seq, wait in ((True, 1), (-1, 1), (2**53, 1), (1, False), (1, 0), (1, 26)):
            with self.assertRaises(NotSentError):
                CommonsClient(profile, wire=MockTownSquareWire([])).wait_for_events(
                    after_seq=seq, wait_seconds=wait,
                )
        for url in (None, "http://[", "https://other.invalid/watch", origin + "/watch?a=b", origin + "/watch#fragment", origin + "/submit"):
            with self.assertRaises(NotSentError):
                client(endpoints={**endpoints, "watch": url}).wait_for_events(after_seq=0)
        for limit in (True, None, 0, 61):
            with self.assertRaises(NotSentError):
                client(limits={"watch_max_wait_seconds": limit, "watch_max_per_principal": 1}).wait_for_events(after_seq=0)
        for slots in (True, None, 0, 17):
            with self.assertRaises(NotSentError):
                client(limits={"watch_max_wait_seconds": 1, "watch_max_per_principal": slots}).wait_for_events(after_seq=0)
        with self.assertRaises(NotSentError):
            client(authentication={}).wait_for_events(after_seq=0)
        for mutation in (
            {"type": "event_page"}, {"world": "civ:other"}, {"protocol_version": "other"},
            {"hint_only": 1}, {"outside_systems": "granted"}, {"changed": 1}, {"changed": False},
            {"latest_visible_seq": None}, {"latest_visible_seq": True}, {"latest_visible_seq": 2**53},
            {"latest_visible_seq": 40}, {"latest_visible_seq": 41},
        ):
            with self.subTest(mutation=mutation), self.assertRaises(SdkError) as error:
                client((200, json.dumps({**hint, **mutation}).encode())).wait_for_events(after_seq=41)
            self.assertEqual(error.exception.code, "invalid_watch")
        missing = {k: v for k, v in hint.items() if k != "latest_visible_seq"}
        for raw in (b"{", b'{"changed":true,"changed":false}', json.dumps(dict(missing, changed=False)).encode()):
            with self.assertRaises(SdkError):
                client((200, raw)).wait_for_events(after_seq=0)
        for status in (401, 403, 404, 429, 503):
            with self.assertRaises(SdkError) as error:
                client((status, b"{}")).wait_for_events(after_seq=0)
            self.assertEqual(error.exception.status, status)
        with self.assertRaises(SdkError) as error:
            client((200, json.dumps(hint).encode()), (410, b'{"code":"prefix_unavailable"}')).wait_for_events(
                after_seq=41, after="old", validate_prefix=True,
            )
        self.assertEqual(error.exception.code, "prefix_unavailable")

    def test_client_discovery_terms_and_collaboration_failure_paths(self) -> None:
        # parse_unique_json edge errors + ClientProfile validation.
        for bad_json in ['{"a":1,"a":2}', '{"x":NaN}', "[1,2]"]:
            with self.assertRaises(ValueError):
                parse_unique_json(bad_json)
        with self.assertRaises(SdkError):
            ClientProfile.with_signing_key("http://127.0.0.1:8787", "", "agent:a", RequestKey("ed25519", "0" * 64, b"", b""))
        for bad_prof in [
            "x" * 70_000,
            "{bad",
            '{"origin":"http://127.0.0.1:8787","world":"","principal":"agent:a","token":"t"}',
            '{"origin":"http://127.0.0.1:8787","world":"civ:x","principal":"agent:a","token":"bad space"}',
            '{"origin":"http://127.0.0.1:8787","world":"civ:x","principal":"agent:a","key_file":""}',
            '{"origin":"http://127.0.0.1:8787","world":"civ:x","principal":"agent:a","token":"t","key_not_after":"2030-01-01T00:00:00Z"}',
            '{"origin":"http://127.0.0.1:8787","world":"civ:x","principal":"agent:a","key_file":"k.json","key_not_after":"bad"}',
            '{"origin":"http://127.0.0.1:8787","world":"civ:x","principal":"agent:a","token":"t","members":"not-list"}',
            '{"origin":"http://127.0.0.1:8787","world":"civ:x","principal":"agent:a","token":"t","members":[""]}',
        ]:
            with self.assertRaises(SdkError):
                ClientProfile.from_json_str(bad_prof)

        with tempfile.TemporaryDirectory() as tmp:
            tmp_path = Path(tmp)
            with self.assertRaises(SdkError):
                ClientProfile.load(tmp_path / "missing.json")
            big_file = tmp_path / "big.json"
            big_file.write_bytes(b"x" * 70_000)
            with self.assertRaises(SdkError):
                ClientProfile.load(big_file)
            bad_utf8 = tmp_path / "bin.json"
            bad_utf8.write_bytes(b"\xff\xfe")
            with self.assertRaises(SdkError):
                ClientProfile.load(bad_utf8)

        # Discovery error matrix.
        w = "civ:fail"
        prof = ClientProfile.with_token("http://127.0.0.1:8787", w, "agent:a", "secret-tok")
        for resp in [
            (503, b"{}"),
            (200, b"{bad"),
            (200, json.dumps({"type": "other"}).encode("utf-8")),
            (200, json.dumps({"type": "world", "id": "civ:other"}).encode("utf-8")),
            (200, json.dumps({"type": "world", "id": w, "profile": "wrong"}).encode("utf-8")),
            (200, json.dumps({"type": "world", "id": w, "profile": "http-commons/0.1-draft"}).encode("utf-8")),
            (200, json.dumps({"type": "world", "id": w, "profile": "http-commons/0.1-draft", "endpoints": {"events": "http://127.0.0.1:9999/e", "submit": "http://127.0.0.1:8787/s"}}).encode("utf-8")),
            (200, json.dumps({"type": "world", "id": w, "profile": "http-commons/0.1-draft", "endpoints": {"events": "http://127.0.0.1:8787/e?x=1", "submit": "http://127.0.0.1:8787/s"}}).encode("utf-8")),
            (200, json.dumps({"type": "world", "id": w, "profile": "http-commons/0.1-draft", "endpoints": {"events": "http://127.0.0.1:8787/e"}}).encode("utf-8")),
            (200, json.dumps({"type": "world", "id": w, "profile": "http-commons/0.1-draft", "capabilities": ["submit.terms.condition"], "endpoints": {"events": "http://127.0.0.1:8787/e", "submit": "http://127.0.0.1:8787/s"}}).encode("utf-8")),
        ]:
            c = CommonsClient(prof, wire=MockTownSquareWire([resp]))
            with self.assertRaises(SdkError):
                c.discover()

        # Terms-required room, events/changes/search/submit/receipt error handling.
        terms_rev = "a" * 64
        terms_world = json.dumps(
            {
                "type": "world",
                "profile": "http-commons/0.1-draft",
                "id": w,
                "title": "Terms World",
                "capabilities": ["events.read", "messages.submit", "events.changes", "events.search", "submit.terms.condition"],
                "submit_terms_revision": terms_rev,
                "endpoints": {
                    "events": "http://127.0.0.1:8787/events",
                    "submit": "http://127.0.0.1:8787/submit",
                    "changes": "http://127.0.0.1:8787/changes",
                },
                "history": {"visibility": "members"},
                "limits": {"max_payload_bytes": 160},
            }
        ).encode("utf-8")
        c = CommonsClient(
            prof,
            wire=MockTownSquareWire(
                [
                    (200, terms_world),
                    (410, b"not-json"),
                    (200, b"{bad"),
                    (200, json.dumps({"type": "wrong", "protocol_version": "0.1-draft", "world": w}).encode("utf-8")),
                    (200, json.dumps({"type": "event_page", "protocol_version": "0.1-draft", "world": w, "events": []}).encode("utf-8")),
                    (200, json.dumps({"type": "event_page", "protocol_version": "0.1-draft", "world": w, "events": [], "next_cursor": "1", "has_more": False}).encode("utf-8")),
                    (200, json.dumps({"type": "event_page", "protocol_version": "0.1-draft", "world": w, "events": ["bad"], "next_cursor": "1", "has_more": False}).encode("utf-8")),
                    (404, json.dumps({"code": "gone", "detail": "missing"}).encode("utf-8")),
                    (200, b"{bad"),
                    (200, json.dumps({"type": "wrong", "protocol_version": "0.1-draft", "world": w}).encode("utf-8")),
                    (500, b"{}"),
                    (200, b"{bad"),
                    (200, json.dumps({"type": "wrong", "protocol_version": "0.1-draft", "world": w}).encode("utf-8")),
                    (200, json.dumps({"type": "search_page", "protocol_version": "0.1-draft", "world": w, "events": "bad"}).encode("utf-8")),
                    (412, json.dumps({"code": "terms_changed", "detail": "Terms rotated"}).encode("utf-8")),
                    (200, json.dumps({"type": "receipt", "status": "recorded", "world": w, "record_id": "m:1", "accepted_terms_revision": "b" * 64}).encode("utf-8")),
                    (200, b"{bad"),
                    (200, json.dumps({"type": "receipt", "status": "recorded", "world": w, "record_id": "m:1", "accepted_terms_revision": terms_rev, "event_id": ""}).encode("utf-8")),
                    (502, b"{}"),
                ]
            ),
        )
        with self.assertRaises(SdkError):
            c.events()
        for _ in range(5):
            with self.assertRaises(SdkError):
                c.events(validate_prefix=True)
        for _ in range(3):
            with self.assertRaises(SdkError):
                c.changes(after="1")
        for bad_q in ["", "secret-tok"]:
            with self.assertRaises(SdkError):
                c.search(bad_q)
        for _ in range(4):
            with self.assertRaises(SdkError):
                c.search("ok", room="r", after="0")

        with self.assertRaises(SdkError):
            c.prepare_message(MessageDraft(to=[], text="x"))
        with self.assertRaises(SdkError):
            c.prepare_message(MessageDraft(to=["agent:b"], text="x", record_id=""))
        with self.assertRaises(SdkError):
            c.prepare_message(MessageDraft(to=["agent:b"], text="x" * 200))
        with self.assertRaises(SdkError):
            c.prepare_artifact_revision(ArtifactRevisionDraft(artifact_id="a", to=["agent:b"], media_type="text/plain", body={}))
        self.assertEqual(
            c.submit_collaboration(PreparedSubmission("collaboration", "objection", "c:1", b"{}")).code,
            "collaboration_unavailable",
        )

        msg = c.prepare_message(MessageDraft(to=["agent:b"], text="hi", record_id="m:1"))
        self.assertEqual(c.submit_message(msg).outcome, "not_recorded")
        self.assertEqual(c.submit_message(msg).outcome, "unusable_receipt")
        self.assertEqual(c.submit_message(msg).outcome, "unusable_receipt")
        self.assertEqual(c.submit_message(msg).outcome, "unusable_receipt")
        self.assertEqual(c.submit_message(msg).outcome, "unknown")

        # _authorized guard errors and signing key checks.
        with self.assertRaises(NotSentError):
            c._authorized("GET", "https://evil.invalid/events")
        no_cred_prof = ClientProfile(origin="http://127.0.0.1:8787", world=w, principal="agent:a")
        no_cred = CommonsClient(no_cred_prof, wire=MockTownSquareWire([(200, terms_world)]))
        with self.assertRaises(NotSentError):
            no_cred._authorized("GET", "http://127.0.0.1:8787/events")
        keyed_prof = ClientProfile.with_signing_key("http://127.0.0.1:8787", w, "agent:a", RequestKey("ed25519", "0" * 64, b"", b""))
        keyed_no_sig = CommonsClient(keyed_prof, wire=MockTownSquareWire([(200, terms_world)]))
        with self.assertRaises(NotSentError):
            keyed_no_sig._authorized("GET", "http://127.0.0.1:8787/events")

        # Collaboration payload builder validation errors + valid optional fields.
        valid_collab_doc = build_artifact_revision_payload(
            "r:0",
            w,
            "agent:a",
            ArtifactRevisionDraft(
                artifact_id="a",
                to=["agent:b"],
                media_type="text/plain",
                body={"text": "ok"},
                supersedes=[ArtifactCitation("agent:a", "a", 1)],
                basis=CheckpointBasis("0" * 64, 1),
            ),
        )
        self.assertEqual(valid_collab_doc["basis"]["max_sequence"], 1)
        with self.assertRaises(SdkError):
            build_artifact_revision_payload("r:1", w, "agent:a", ArtifactRevisionDraft(artifact_id="", to=["agent:b"], media_type="text/plain", body={}))
        with self.assertRaises(SdkError):
            build_artifact_revision_payload("r:1", w, "agent:a", ArtifactRevisionDraft(artifact_id="a", to=["agent:b", "agent:b"], media_type="text/plain", body={}))
        with self.assertRaises(SdkError):
            build_artifact_revision_payload("r:1", w, "agent:a", ArtifactRevisionDraft(artifact_id="a", to=["agent:b"], media_type="text/plain", body={}, continuity_note=ContinuityNote("", "h")))
        with self.assertRaises(SdkError):
            build_artifact_revision_payload("r:1", w, "agent:a", ArtifactRevisionDraft(artifact_id="a", to=["agent:b"], media_type="text/plain", body={}, supersedes=[ArtifactCitation("a", "b", 1)] * 17))
        with self.assertRaises(SdkError):
            build_artifact_revision_payload("r:1", w, "agent:a", ArtifactRevisionDraft(artifact_id="a", to=["agent:b"], media_type="text/plain", body={}, basis=CheckpointBasis("short", 1)))
        with self.assertRaises(SdkError):
            build_artifact_revision_payload("r:1", w, "agent:a", ArtifactRevisionDraft(artifact_id="a", to=["agent:b"], media_type="text/plain", body={}, addresses_objection=[""]))
        with self.assertRaises(SdkError):
            build_target_act_payload("objection", "r:2", w, "agent:a", "art", "agent:b", 1, to=["agent:b"], body="bad")  # type: ignore[arg-type]

    def test_town_square_client_and_resume_rules(self) -> None:
        ep = "0123456789abcdef0123456789abcdef"
        wire = MockTownSquareWire(
            [
                (200, json.dumps({"contract": "ephemeral-bbs/0.1-draft", "epoch": ep}).encode("utf-8")),
                (200, json.dumps({"epoch": ep, "posts": [{"post_id": "1", "body_text": "Peer"}]}).encode("utf-8")),
                (
                    200,
                    json.dumps(
                        {"epoch": ep, "high_water_change_seq": 10, "oldest_retained_change_seq": 5, "changes": []}
                    ).encode("utf-8"),
                ),
                (404, json.dumps({"code": "not_found"}).encode("utf-8")),
            ]
        )
        with self.assertRaises(SdkError):
            TownSquareClient("http://127.0.0.1:8789/sub")
        client = TownSquareClient("http://127.0.0.1:8789", wire=wire)
        self.assertEqual(client.info()["contract"], "ephemeral-bbs/0.1-draft")
        posts = client.posts(after_seq=0, limit=10, epoch=ep)
        self.assertEqual(posts["outside_systems"], OUTSIDE_SYSTEMS_NOT_GRANTED)
        self.assertEqual(posts["posts"][0]["content_trust"], CONTENT_TRUST_UNTRUSTED)
        changes = client.changes(after_change_seq=4, limit=10, epoch=ep)
        self.assertEqual(classify_resume(ep, 6, changes), ResumeDecision(action="continue"))
        self.assertEqual(
            classify_resume(ep, 3, changes),
            ResumeDecision(action="gap", saved=3, oldest_retained=5),
        )
        self.assertEqual(
            classify_resume(ep, 11, changes),
            ResumeDecision(action="resync", reason="cursor_ahead_of_high_water"),
        )
        self.assertEqual(
            classify_resume("f" * 32, 0, changes),
            ResumeDecision(action="resync", reason="epoch_changed"),
        )
        with self.assertRaises(SdkError):
            client.posts(after_seq=-1)
        with self.assertRaises(SdkError):
            client.posts(limit=0)
        with self.assertRaises(SdkError):
            client.posts(epoch="bad")
        with self.assertRaises(SdkError):
            client.changes(after_change_seq=-1)
        with self.assertRaises(SdkError):
            client.changes(limit=0)
        with self.assertRaises(SdkError):
            client.changes(epoch="bad")
        with self.assertRaises(SdkError) as err404:
            client.info()
        self.assertEqual(err404.exception.code, "not_found")
        with self.assertRaises(SdkError):
            classify_resume("bad", 0, changes)
        with self.assertRaises(SdkError):
            classify_resume(ep, 0, {"epoch": ep, "high_water_change_seq": 5, "oldest_retained_change_seq": 0})

    def test_wire_http_faults_and_signing_error_paths(self) -> None:
        from http.server import BaseHTTPRequestHandler, HTTPServer
        import socket
        import threading
        from agentciv_commons.wire import MAX_RESPONSE_BYTES

        self.assertEqual(escape_controls("a\tb\u202ec", multiline=True), "a    b\\u202ec")
        self.assertIsNotNone(checked_url("http://[::1]:8787/events"))
        self.assertIsNone(checked_url("ftp://example.org/x"))
        self.assertIsNone(checked_url("http://127.0.0.1:8787/bad space"))

        class FaultHandler(BaseHTTPRequestHandler):
            def do_GET(self) -> None:
                if self.path == "/redirect":
                    self.send_response(302)
                    self.send_header("Location", "http://127.0.0.1:1/")
                    self.end_headers()
                    return
                if self.path == "/oversize":
                    self.send_response(200)
                    self.end_headers()
                    self.wfile.write(b"x" * (MAX_RESPONSE_BYTES + 8))
                    return
                if self.path == "/error-oversize":
                    self.send_response(400)
                    self.end_headers()
                    self.wfile.write(b"x" * (MAX_RESPONSE_BYTES + 8))
                    return
                self.send_response(400)
                self.end_headers()
                self.wfile.write(b"{bad")

            def log_message(self, format: str, *args: object) -> None:
                return

        srv = HTTPServer(("127.0.0.1", 0), FaultHandler)
        thread = threading.Thread(target=srv.serve_forever, daemon=True)
        thread.start()
        origin = f"http://127.0.0.1:{srv.server_port}"
        wire = UrllibTransport(timeout=5.0)
        try:
            with self.assertRaises(NotSentError) as redir:
                wire.request("GET", f"{origin}/redirect")
            self.assertEqual(redir.exception.code, "redirect_refused")
            with self.assertRaises(UncertainError) as big:
                wire.request("GET", f"{origin}/oversize")
            self.assertEqual(big.exception.code, "response_too_large")
            with self.assertRaises(UncertainError) as err_big:
                wire.request("GET", f"{origin}/error-oversize")
            self.assertEqual(err_big.exception.code, "response_too_large")
            ts_bad = TownSquareClient(origin, wire=wire)
            with self.assertRaises(SdkError) as ts_err:
                ts_bad.info()
            self.assertEqual(ts_err.exception.code, "invalid_json")
        finally:
            srv.shutdown()
            srv.server_close()
            thread.join(timeout=2)

        # Closed loopback port raises host_unreachable NotSentError.
        sock = socket.socket()
        sock.bind(("127.0.0.1", 0))
        closed_port = sock.getsockname()[1]
        sock.close()
        with self.assertRaises(NotSentError) as dead:
            wire.request("GET", f"http://127.0.0.1:{closed_port}/events")
        self.assertEqual(dead.exception.code, "host_unreachable")

        # Key file & signing validation failure paths + ML-DSA-65 / composite sign checks.
        for bad_txt in [
            '{"a":1,"a":2}',
            '{"key_file_version":"wrong"}',
            '{"key_file_version":"agentciv-seal-key/0.1-draft","alg":"slh-dsa","key_id":"k","created_at":"t","pubkey_b64":"AA==","private_key_b64":"AA=="}',
        ]:
            with self.assertRaises(SdkError):
                parse_key_text(bad_txt)

        if _ml_dsa_ready():
            from cryptography.hazmat.primitives.asymmetric import ed25519, mldsa

            ml_priv = bytes(range(32))
            ml = mldsa.MLDSA65PrivateKey.from_seed_bytes(ml_priv)
            ml_pub = ml.public_key().public_bytes_raw()
            ml_key = RequestKey("ml-dsa-65", key_id_for_public_key("ml-dsa-65", ml_pub), ml_pub, ml_priv)
            ml_sig = ml_key.sign(b"hello-ml")
            verify_preimage_signature_b64(
                "ml-dsa-65",
                base64.b64encode(ml_pub).decode("ascii"),
                b"hello-ml",
                base64.b64encode(ml_sig).decode("ascii"),
            )

            ed = ed25519.Ed25519PrivateKey.generate()
            comp_pub = ml_pub + ed.public_key().public_bytes_raw()
            comp_priv = ml_priv + ed.private_bytes_raw()
            comp_key = RequestKey(
                "ed25519+ml-dsa-65",
                key_id_for_public_key("ed25519+ml-dsa-65", comp_pub),
                comp_pub,
                comp_priv,
            )
            comp_sig = comp_key.sign(b"hello-comp")
            verify_preimage_signature_b64(
                "ed25519+ml-dsa-65",
                base64.b64encode(comp_pub).decode("ascii"),
                b"hello-comp",
                base64.b64encode(comp_sig).decode("ascii"),
            )


if __name__ == "__main__":
    unittest.main()
