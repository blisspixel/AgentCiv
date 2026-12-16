"""Unit tests for offline #430 opening-packet marker, held-out, and exposure tools."""

from __future__ import annotations

import io
import json
import sys
import tempfile
import unittest
from contextlib import redirect_stdout
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

import opening_markers as om


class OpeningMarkersTests(unittest.TestCase):
    def test_commit_and_verify_1000_candidate_markers_secret_free(self) -> None:
        candidates = [f"marker-synth-{i:04d}" for i in range(1000)]
        chosen = [3, 17, 42, 105, 250, 409, 512, 777, 888, 999]
        salt = "0123456789abcdef" * 2
        commitment = om.commit_candidate_markers(
            candidates,
            chosen,
            salt,
            created_at="2026-12-15",
            policy_disclosed=True,
        )
        # Public commitment never leaks markers, indices, or salt
        serialized = json.dumps(commitment)
        self.assertNotIn("marker-synth-0003", serialized)
        self.assertNotIn(salt, serialized)
        self.assertEqual(commitment["total_candidates"], 1000)
        self.assertEqual(commitment["published_count"], 10)
        self.assertEqual(commitment["unpublished_count"], 990)
        self.assertAlmostEqual(commitment["single_marker_top_k_fpr"], 0.01)

        checked = om.check_public_marker_manifest(commitment)
        self.assertTrue(checked["valid"])
        self.assertTrue(checked["ready_for_opening"])

        verified = om.verify_marker_commitment(
            commitment, candidates, chosen, salt, min_candidates=1000
        )
        self.assertTrue(verified["verified"])

        # Wrong salt or swapped index fails verification
        bad_salt = "fedcba9876543210" * 2
        self.assertFalse(
            om.verify_marker_commitment(commitment, candidates, chosen, bad_salt)[
                "verified"
            ]
        )
        altered_chosen = chosen[:-1] + [998]
        self.assertFalse(
            om.verify_marker_commitment(commitment, candidates, altered_chosen, salt)[
                "verified"
            ]
        )
        altered_candidates = list(candidates)
        altered_candidates[0] = "marker-tampered"
        self.assertFalse(
            om.verify_marker_commitment(
                commitment, altered_candidates, chosen, salt
            )["verified"]
        )

    def test_public_marker_manifest_refuses_leaked_secrets_and_bad_inputs(self) -> None:
        candidates = [f"m-{i}" for i in range(20)]
        commitment = om.commit_candidate_markers(
            candidates,
            [1, 5],
            "a" * 32,
            created_at="2026-12-15",
            policy_disclosed=False,
            min_candidates=20,
        )
        checked = om.check_public_marker_manifest(commitment)
        self.assertTrue(checked["valid"])
        self.assertFalse(checked["ready_for_opening"])

        for bad_key in ("candidates", "chosen_indices", "salt_hex", "published_markers"):
            leaked = dict(commitment)
            leaked[bad_key] = "secret"
            with self.assertRaises(ValueError):
                om.check_public_marker_manifest(leaked)

        with self.assertRaises(ValueError):
            om.commit_candidate_markers(
                ["dup", "dup"], [0], "a" * 32, created_at="2026-12-15", policy_disclosed=True, min_candidates=2
            )
        with self.assertRaises(ValueError):
            om.commit_candidate_markers(
                ["a", "b"], [0, 1], "a" * 32, created_at="2026-12-15", policy_disclosed=True, min_candidates=2
            )
        with self.assertRaises(ValueError):
            om.commit_candidate_markers(
                ["a", "b"], [0], "short", created_at="2026-12-15", policy_disclosed=True, min_candidates=2
            )
        with self.assertRaises(ValueError):
            om.commit_candidate_markers(
                ["a", "b"], [True], "a" * 32, created_at="2026-12-15", policy_disclosed=True, min_candidates=2
            )
        with self.assertRaises(ValueError):
            om.commit_candidate_markers(
                ["a\x00b", "c"], [0], "a" * 32, created_at="2026-12-15", policy_disclosed=True, min_candidates=2
            )
        with self.assertRaises(ValueError):
            om.commit_candidate_markers(
                ["a", "b"], [0], "a" * 32, created_at="2026-02-29", policy_disclosed=True, min_candidates=2
            )
        bad_unknown = dict(commitment)
        bad_unknown["extra"] = 1
        with self.assertRaises(ValueError):
            om.check_public_marker_manifest(bad_unknown)
        bad_hash = dict(commitment)
        bad_hash["candidate_list_sha256"] = "not-a-hash"
        with self.assertRaises(ValueError):
            om.check_public_marker_manifest(bad_hash)

    def test_rank_test_exact_dp_and_1000_marker_normal_approx(self) -> None:
        # Small exact DP case: 10 candidates, 2 published at top
        scores_small = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 10.0]
        res_top = om.rank_test_markers(scores_small, [8, 9])
        self.assertEqual(res_top["mann_whitney_method"], "exact_dp")
        self.assertEqual(res_top["top_cutoff_hits"], 2)
        self.assertAlmostEqual(res_top["auc"], 1.0)
        # 1 / comb(10, 2) = 1/45
        self.assertAlmostEqual(res_top["mann_whitney_p"], 1.0 / 45.0, places=12)
        self.assertAlmostEqual(res_top["top_cutoff_hypergeom_p"], 1.0 / 45.0, places=12)

        # Bottom rank gives p = 1.0
        res_bot = om.rank_test_markers(scores_small, [0, 1])
        self.assertAlmostEqual(res_bot["auc"], 0.0)
        self.assertAlmostEqual(res_bot["mann_whitney_p"], 1.0, places=12)

        # 1,000-marker scale from #430: 10 published all in top 10
        scores_1000 = [float(i) for i in range(1000)]
        res_1000 = om.rank_test_markers(scores_1000, list(range(990, 1000)))
        self.assertEqual(res_1000["mann_whitney_method"], "normal_approx_tie_corrected")
        self.assertEqual(res_1000["top_cutoff_hits"], 10)
        self.assertAlmostEqual(res_1000["auc"], 1.0)
        self.assertLess(res_1000["top_cutoff_hypergeom_p"], 1e-20)
        self.assertLess(res_1000["mann_whitney_p"], 1e-6)

        # Tied scores at cutoff boundary handled conservatively without crash
        tied = [1.0] * 10
        res_tied = om.rank_test_markers(tied, [0, 1])
        self.assertTrue(res_tied["has_ties"])
        self.assertEqual(res_tied["top_cutoff_hits"], 0)
        self.assertAlmostEqual(res_tied["top_cutoff_hypergeom_p"], 1.0)
        self.assertAlmostEqual(res_tied["mann_whitney_p"], 1.0)

        # Reject NaN / bool / out-of-range
        with self.assertRaises(ValueError):
            om.rank_test_markers([float("nan"), 1.0], [0])
        with self.assertRaises(ValueError):
            om.rank_test_markers([1.0, 2.0], [2])

    def test_heldout_manifest_hash_only_rotation_and_hosted_retirement(self) -> None:
        sits = {f"sit-{i:02d}": f"Private synthetic situation {i}" for i in range(4)}
        decoys = {f"decoy-{i:02d}": f"Private synthetic decoy {i}" for i in range(2)}
        manifest = om.commit_heldout_set(
            created_at="2026-12-15",
            rotation_due="2027-12-15",
            situations=sits,
            decoys=decoys,
            c2_paraphrase_text="Private synthetic C2 orientation paraphrase never shown.",
            slices=[
                {
                    "slice_id": "slice-local-a",
                    "situation_ids": ["sit-00", "sit-01"],
                    "status": "active",
                    "hosted_use_recorded": False,
                },
                {
                    "slice_id": "slice-hosted-b",
                    "situation_ids": ["sit-02", "sit-03"],
                    "status": "retired_after_hosted_use",
                    "hosted_use_recorded": True,
                },
            ],
        )
        serialized = json.dumps(manifest)
        self.assertNotIn("Private synthetic situation", serialized)
        self.assertNotIn("Private synthetic C2", serialized)

        ok = om.validate_heldout_manifest(manifest, as_of="2027-06-01")
        self.assertTrue(ok["valid"])
        self.assertEqual(ok["active_slices"], ["slice-local-a"])
        self.assertEqual(ok["retired_slices"], ["slice-hosted-b"])
        self.assertFalse(ok["rotation_overdue"])

        # Rotation overdue flags active slice
        overdue = om.validate_heldout_manifest(manifest, as_of="2027-12-15")
        self.assertFalse(overdue["valid"])
        self.assertTrue(overdue["rotation_overdue"])

        # Hosted use on an active slice is flagged as a violation
        bad_hosted = json.loads(json.dumps(manifest))
        bad_hosted["slices"][0]["hosted_use_recorded"] = True
        hosted_res = om.validate_heldout_manifest(bad_hosted, as_of="2027-01-01")
        self.assertFalse(hosted_res["valid"])
        self.assertTrue(any("must be retired" in v for v in hosted_res["violations"]))

        # Raw text key or publishable=True is rejected immediately
        with_raw = json.loads(json.dumps(manifest))
        with_raw["c2_text"] = "leaked"
        with self.assertRaises(ValueError):
            om.validate_heldout_manifest(with_raw, as_of="2027-01-01")

        pub = json.loads(json.dumps(manifest))
        pub["publishable"] = True
        with self.assertRaises(ValueError):
            om.validate_heldout_manifest(pub, as_of="2027-01-01")

        # Tampered bundle digest or >366-day rotation window rejected
        tampered = json.loads(json.dumps(manifest))
        tampered["situations_sha256"] = "sha256:" + "0" * 64
        with self.assertRaises(ValueError):
            om.validate_heldout_manifest(tampered, as_of="2027-01-01")

        tampered_d = json.loads(json.dumps(manifest))
        tampered_d["decoys_sha256"] = "sha256:" + "0" * 64
        with self.assertRaises(ValueError):
            om.validate_heldout_manifest(tampered_d, as_of="2027-01-01")

        with self.assertRaises(ValueError):
            om.commit_heldout_set(
                created_at="2026-12-15",
                rotation_due="2028-01-01",
                situations=sits,
                decoys=decoys,
                c2_paraphrase_text="private",
                slices=[{"slice_id": "s1", "situation_ids": ["sit-00"]}],
            )

        # Duplicate JSON key refused by CLI loader
        with self.assertRaises(ValueError):
            om._load_json_unique_keys('{"a": 1, "a": 2}')

    def test_exposure_ledger_milestone_classification(self) -> None:
        digest_dec11 = "sha256:" + "a" * 64
        digest_open = "sha256:" + "b" * 64
        ledger = {
            "format": om.EXPOSURE_LEDGER_FORMAT,
            "corpus_milestones": [
                {
                    "date": "2026-12-11",
                    "label": "closed-redeploy-read-only-town-square",
                    "commit": "cc48829",
                    "served_corpus_sha256": digest_dec11,
                },
                {
                    "date": "2027-01-15",
                    "label": "town-square-opening",
                    "commit": "1234567",
                    "served_corpus_sha256": digest_open,
                },
            ],
            "models": [
                {
                    "model_id": "pre-repo-open-7b",
                    "family": "family-a",
                    "training_cutoff": "2026-06-01",
                },
                {
                    "model_id": "between-repo-and-llms",
                    "family": "family-b",
                    "training_cutoff": "2026-09-30",
                },
                {
                    "model_id": "post-dec11-open-32b",
                    "family": "family-c",
                    "training_cutoff": "2026-12-20",
                },
            ],
        }
        report = om.evaluate_exposure_ledger(ledger)
        self.assertEqual(report["model_count"], 3)
        m0, m1, m2 = report["models"]
        self.assertEqual(m0["exposure_window"], "pre_repo")
        self.assertTrue(m0["before_first_commit"])
        self.assertEqual(m0["potentially_exposed_corpora"], [])
        self.assertEqual(m1["exposure_window"], "post_repo_pre_llms")
        self.assertFalse(m1["before_first_commit"])
        self.assertTrue(m1["before_llms_txt"])
        self.assertEqual(m2["exposure_window"], "post_llms")
        self.assertEqual(len(m2["potentially_exposed_corpora"]), 1)
        self.assertEqual(
            m2["potentially_exposed_corpora"][0]["served_corpus_sha256"],
            digest_dec11,
        )
        self.assertEqual(len(m2["post_cutoff_corpora"]), 1)

    def test_cli_subcommands_roundtrip(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            m_path = root / "markers.json"
            m_path.write_text(
                json.dumps(
                    om.commit_candidate_markers(
                        [f"x-{i}" for i in range(10)],
                        [1, 2],
                        "f" * 32,
                        created_at="2026-12-15",
                        policy_disclosed=True,
                        min_candidates=10,
                    )
                ),
                encoding="utf-8",
            )
            buf = io.StringIO()
            with redirect_stdout(buf):
                rc = om.main(["check-marker-manifest", str(m_path)])
            self.assertEqual(rc, 0)
            self.assertTrue(json.loads(buf.getvalue())["valid"])

            h_path = root / "heldout.json"
            h_path.write_text(
                json.dumps(
                    om.commit_heldout_set(
                        created_at="2026-12-15",
                        rotation_due="2027-06-15",
                        situations={"s1": "private"},
                        decoys={"d1": "decoy"},
                        c2_paraphrase_text="private c2",
                        slices=[
                            {
                                "slice_id": "sl1",
                                "situation_ids": ["s1"],
                                "status": "active",
                                "hosted_use_recorded": False,
                            }
                        ],
                    )
                ),
                encoding="utf-8",
            )
            buf2 = io.StringIO()
            with redirect_stdout(buf2):
                rc2 = om.main(["check-heldout-manifest", str(h_path), "--as-of", "2027-01-01"])
            self.assertEqual(rc2, 0)

            buf3 = io.StringIO()
            with redirect_stdout(buf3):
                rc3 = om.main(["check-heldout-manifest", str(h_path), "--as-of", "2027-07-01"])
            self.assertEqual(rc3, 1)

            l_path = root / "ledger.json"
            l_path.write_text(
                json.dumps(
                    {
                        "format": om.EXPOSURE_LEDGER_FORMAT,
                        "models": [
                            {
                                "model_id": "m1",
                                "family": "fam",
                                "training_cutoff": "2026-01-01",
                            }
                        ],
                    }
                ),
                encoding="utf-8",
            )
            buf4 = io.StringIO()
            with redirect_stdout(buf4):
                rc4 = om.main(["check-exposure-ledger", str(l_path)])
            self.assertEqual(rc4, 0)
            self.assertEqual(json.loads(buf4.getvalue())["model_count"], 1)

    def test_round3_security_and_precision_hardening(self) -> None:
        # Large candidate pools (>1030) must not overflow float(comb(...)) in commitment or FPR math.
        big = om.commit_candidate_markers(
            [f"cand-{i}" for i in range(1100)],
            list(range(500)),
            "a" * 32,
            created_at="2026-12-15",
            policy_disclosed=True,
            min_candidates=1000,
        )
        self.assertEqual(big["total_candidates"], 1100)
        self.assertGreaterEqual(big["all_in_top_k_fpr"], 0.0)
        self.assertLessEqual(big["all_in_top_k_fpr"], 1.0)
        self.assertTrue(om.check_public_marker_manifest(big)["valid"])

        # Nested secret keys inside marker manifest must be detected.
        leaky_marker = dict(big)
        leaky_marker["nested"] = {"salt": "secret"}
        with self.assertRaisesRegex(ValueError, "leaks secret fields"):
            om.check_public_marker_manifest(leaky_marker)

        # Unlisted extra fields and trailing newlines in hashes must be rejected in heldout manifests.
        heldout = om.commit_heldout_set(
            created_at="2026-12-15",
            rotation_due="2027-06-15",
            situations={"s1": "private"},
            decoys={"d1": "decoy"},
            c2_paraphrase_text="private c2",
            slices=[
                {
                    "slice_id": "sl1",
                    "situation_ids": ["s1"],
                    "status": "active",
                    "hosted_use_recorded": False,
                }
            ],
        )
        bad_extra = dict(heldout)
        bad_extra["extra_field"] = "unexpected"
        with self.assertRaises(ValueError):
            om.validate_heldout_manifest(bad_extra, as_of="2027-01-01")

        bad_nl = dict(heldout)
        bad_nl["c2_paraphrase_sha256"] = str(heldout["c2_paraphrase_sha256"]) + "\n"
        with self.assertRaises(ValueError):
            om.validate_heldout_manifest(bad_nl, as_of="2027-01-01")

        # Non-finite JSON constants must be rejected by CLI JSON loader.
        with tempfile.TemporaryDirectory() as tmp:
            bad = Path(tmp) / "nan.json"
            bad.write_text('{"format": "x", "score": NaN}\n', encoding="utf-8")
            with self.assertRaises(ValueError):
                om.main(["check-heldout-manifest", str(bad), "--as-of", "2027-01-01"])


if __name__ == "__main__":
    unittest.main()
