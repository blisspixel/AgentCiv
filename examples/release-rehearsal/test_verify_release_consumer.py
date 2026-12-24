"""Unit tests for #499 consumer release verification and key-rotation rehearsal."""

from __future__ import annotations

import json
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parent))
import verify_release_consumer as rel  # noqa: E402

REPO_ROOT = Path(__file__).resolve().parents[2]
SCRIPT_PATH = Path(__file__).resolve().parent / "verify_release_consumer.py"


class ConsumerReleaseRehearsalTests(unittest.TestCase):
    archive_bin: Path

    @classmethod
    def setUpClass(cls) -> None:
        cls.archive_bin = rel.find_or_build_archive_binary(REPO_ROOT)

    def _setup_fixture(
        self, root: Path
    ) -> tuple[Path, Path, rel.ConsumerPolicy, Path]:
        k1_priv = root / "k1.key.json"
        k2_priv = root / "k2.key.json"
        k1_pub = rel._run_keygen(self.archive_bin, "ed25519+ml-dsa-65", k1_priv)
        k2_pub = rel._run_keygen(self.archive_bin, "slh-dsa-sha2-128s", k2_priv)

        ks_dir = root / "keys"
        ks_dir.mkdir()
        ks_file = ks_dir / "keyset.json"
        ks_file.write_text(
            json.dumps(
                {
                    "keyset_version": "agentciv-release-keys/0.1-draft",
                    "state": "keys_published",
                    "keys": [
                        {
                            "name": "release-hybrid",
                            "alg": k1_pub["alg"],
                            "key_id": k1_pub["key_id"],
                            "pubkey_b64": k1_pub["pubkey_b64"],
                            "not_before": "2026-12-01T00:00:00Z",
                            "status": "active",
                            "introduced_by": "genesis",
                        },
                        {
                            "name": "release-slh-dsa",
                            "alg": k2_pub["alg"],
                            "key_id": k2_pub["key_id"],
                            "pubkey_b64": k2_pub["pubkey_b64"],
                            "not_before": "2026-12-01T00:00:00Z",
                            "status": "active",
                            "introduced_by": "genesis",
                        },
                    ],
                },
                indent=2,
            ),
            encoding="utf-8",
        )

        cand_dir = root / "candidate"
        prov_path = rel.build_synthetic_candidate(
            self.archive_bin,
            cand_dir,
            version="v0.9.0",
            commit="aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
            asset_name="agentciv-v0.9.0-linux-x86_64.tar.gz",
            asset_bytes=b"not an executed binary\n",
            signing_keys=[(str(k1_pub["key_id"]), k1_priv), (str(k2_pub["key_id"]), k2_priv)],
            sealed_at="2026-12-10T00:00:00Z",
        )
        policy = rel.ConsumerPolicy(
            expected_repo="blisspixel/AgentCiv",
            expected_workflow=".github/workflows/release.yml",
            expected_ref="refs/heads/main",
            min_version="v0.9.0",
            expected_version="v0.9.0",
            target_asset="agentciv-v0.9.0-linux-x86_64.tar.gz",
            pinned_keyset_path=ks_file,
            pinned_keyset_sha256=rel.sha256_file(ks_file),
            trusted_time="2026-12-20T00:00:00Z",
        )
        return ks_file, cand_dir, policy, prov_path

    def test_valid_offline_and_failure_refusal_paths(self) -> None:
        with tempfile.TemporaryDirectory(prefix="agentciv-rel-test-") as tmp:
            root = Path(tmp)
            ks_file, cand_dir, policy, prov_path = self._setup_fixture(root)

            # 1. Valid candidate passes all three independent verdicts without executing candidate.
            ok_res = rel.verify_candidate_release(
                cand_dir, policy, archive_bin=self.archive_bin, provenance_bundle_path=prov_path
            )
            self.assertTrue(ok_res["install_permitted"])
            verdicts = ok_res["verdicts"]
            assert isinstance(verdicts, dict)
            self.assertEqual(verdicts["byte_integrity"]["status"], "pass")  # type: ignore[index]
            self.assertFalse(verdicts["byte_integrity"]["executed_candidate"])  # type: ignore[index]
            self.assertEqual(verdicts["build_provenance"]["status"], "pass")  # type: ignore[index]
            self.assertEqual(verdicts["publisher_approval"]["status"], "pass")  # type: ignore[index]

            # 2. Offline without provenance reports truthful unavailable_offline and refuses if provenance required.
            off_strict = rel.verify_candidate_release(
                cand_dir, policy, archive_bin=self.archive_bin, provenance_bundle_path=None
            )
            self.assertFalse(off_strict["install_permitted"])
            self.assertEqual(off_strict["verdicts"]["build_provenance"]["status"], "unavailable_offline")  # type: ignore[index]

            # 3. Wrong workflow refused even when byte integrity and seals are valid.
            bad_prov = root / "bad_prov.json"
            prov_obj = json.loads(prov_path.read_text(encoding="utf-8"))
            prov_obj["signer_workflow"] = ".github/workflows/untrusted.yml"
            bad_prov.write_text(json.dumps(prov_obj), encoding="utf-8")
            bad_wf = rel.verify_candidate_release(
                cand_dir, policy, archive_bin=self.archive_bin, provenance_bundle_path=bad_prov
            )
            self.assertFalse(bad_wf["install_permitted"])
            self.assertIn("provenance_workflow_mismatch", bad_wf["refusal_reasons"])  # type: ignore[operator]

            # 4. Rollback below min_version refused.
            rollback_pol = rel.ConsumerPolicy(
                expected_repo=policy.expected_repo,
                expected_workflow=policy.expected_workflow,
                expected_ref=policy.expected_ref,
                min_version="v0.9.5",
                expected_version=None,
                target_asset=policy.target_asset,
                pinned_keyset_path=policy.pinned_keyset_path,
                pinned_keyset_sha256=policy.pinned_keyset_sha256,
                trusted_time=policy.trusted_time,
            )
            rb_res = rel.verify_candidate_release(
                cand_dir, rollback_pol, archive_bin=self.archive_bin, provenance_bundle_path=prov_path
            )
            self.assertFalse(rb_res["install_permitted"])
            self.assertIn("rollback_rejected", rb_res["refusal_reasons"])  # type: ignore[operator]

            # 5. Wrong expected version / target refused.
            wrong_ver = rel.ConsumerPolicy(
                expected_repo=policy.expected_repo,
                expected_workflow=policy.expected_workflow,
                expected_ref=policy.expected_ref,
                min_version="v0.9.0",
                expected_version="v0.9.9",
                target_asset="agentciv-v0.9.0-wrong-target.tar.gz",
                pinned_keyset_path=policy.pinned_keyset_path,
                pinned_keyset_sha256=policy.pinned_keyset_sha256,
                trusted_time=policy.trusted_time,
            )
            wv_res = rel.verify_candidate_release(
                cand_dir, wrong_ver, archive_bin=self.archive_bin, provenance_bundle_path=prov_path
            )
            self.assertFalse(wv_res["install_permitted"])
            self.assertIn("wrong_version", wv_res["refusal_reasons"])  # type: ignore[operator]

            # 6. Substituted or stale keyset refused.
            ks_sub = root / "substituted_keyset.json"
            shutil.copyfile(ks_file, ks_sub)
            ks_sub.write_text(ks_sub.read_text(encoding="utf-8") + "\n", encoding="utf-8")
            stale_pol = rel.ConsumerPolicy(
                expected_repo=policy.expected_repo,
                expected_workflow=policy.expected_workflow,
                expected_ref=policy.expected_ref,
                min_version=policy.min_version,
                expected_version=policy.expected_version,
                target_asset=policy.target_asset,
                pinned_keyset_path=ks_sub,
                pinned_keyset_sha256=policy.pinned_keyset_sha256,
                trusted_time=policy.trusted_time,
            )
            sub_res = rel.verify_candidate_release(
                cand_dir, stale_pol, archive_bin=self.archive_bin, provenance_bundle_path=prov_path
            )
            self.assertFalse(sub_res["install_permitted"])
            self.assertIn("pinned_keyset_digest_mismatch", sub_res["refusal_reasons"])  # type: ignore[operator]

            # 7. Missing 1 of 2 required seals refused even with valid provenance and 1 valid seal.
            seals = sorted(cand_dir.glob("SHA256SUMS.*.seal.json"))
            self.assertEqual(len(seals), 2)
            seals[0].unlink()
            missing_seal = rel.verify_candidate_release(
                cand_dir, policy, archive_bin=self.archive_bin, provenance_bundle_path=prov_path
            )
            self.assertFalse(missing_seal["install_permitted"])
            self.assertEqual(missing_seal["verdicts"]["publisher_approval"]["status"], "fail")  # type: ignore[index]

    def test_key_rotation_rehearsal_and_cli(self) -> None:
        res = rel.run_synthetic_rehearsal(self.archive_bin)
        self.assertTrue(res["pre_rotation"]["install_permitted"])  # type: ignore[index]
        self.assertTrue(res["post_rotation"]["install_permitted"])  # type: ignore[index]

        proc = subprocess.run(
            [sys.executable, str(SCRIPT_PATH), "--self-rehearsal", "--archive-bin", str(self.archive_bin)],
            capture_output=True,
            text=True,
            timeout=60,
            check=True,
        )
        parsed = json.loads(proc.stdout)
        self.assertTrue(parsed["post_rotation"]["install_permitted"])


if __name__ == "__main__":
    unittest.main()
