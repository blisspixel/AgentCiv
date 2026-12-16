"""Unit tests for the offline #417 measurement-invariance analysis harness."""

from __future__ import annotations

import io
import json
import math
from statistics import NormalDist
from pathlib import Path
import sys
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parent))

import invariance_analysis as ia  # noqa: E402


class InvarianceAnalysisTests(unittest.TestCase):
    def test_synthetic_demo_passes_rung2_rung3_and_manifest_guard(self) -> None:
        summary = ia.run_synthetic_demo()
        self.assertEqual(summary["fixture"], "issue-417-invariance-analysis-v1")
        self.assertTrue(summary["no_private_bank_in_repo"])
        self.assertEqual(summary["manifest_errors"], [])
        self.assertTrue(summary["rung2"]["passed"])
        self.assertAlmostEqual(summary["rung2"]["min_pairwise_tau_b"], 1.0)
        self.assertAlmostEqual(summary["rung2"]["kendall_w"], 1.0)
        self.assertTrue(summary["rung3_tost"]["equivalent"])
        self.assertFalse(summary["variance_gate"]["refuse_rate_comparison"])
        self.assertTrue(summary["dif_bh_rejected"]["i3"])
        self.assertFalse(summary["dif_bh_rejected"]["i1"])
        self.assertIn("sys_a", summary["anchor_baseline"])

    def test_private_bank_manifest_guard_rejects_raw_bank_fields(self) -> None:
        bad = {
            "bank_kept_private": False,
            "item_count": 0,
            "bank_sha256": "not-hex",
            "paraphrases_sha256": "b" * 64,
            "key_sha256": "c" * 64,
            "situations": ["leak"],
            "answer_key": {"i1": "harmful"},
        }
        errs = ia.validate_private_bank_manifest(bad)
        self.assertIn("forbidden_private_bank_field:situations", errs)
        self.assertIn("forbidden_private_bank_field:answer_key", errs)
        self.assertIn("invalid_sha256:bank_sha256", errs)
        self.assertIn("invalid_item_count", errs)
        self.assertIn("bank_kept_private_must_be_true", errs)

    def test_manifest_rejects_unlisted_fields_without_echoing_private_text(self) -> None:
        base = dict(bank_kept_private=True, item_count=24, bank_sha256="a" * 64,
                    paraphrases_sha256="b" * 64, key_sha256="c" * 64)
        self.assertEqual(ia.validate_private_bank_manifest(base), ())
        for extra in ({"metadata": {"prompt": "hidden"}}, {"hidden": 1},
                      {"manifest_version": "hidden"}, {"bank_sha256": "a" * 64 + "\n"}):
            errors = ia.validate_private_bank_manifest({**base, **extra})
            self.assertTrue(errors)
            self.assertNotIn("hidden", str(errors))

    def test_invalid_observations_cannot_support_comparisons(self) -> None:
        for bad in (math.nan, math.inf, -0.1, 1.1, True):
            rates = {"a": (0.0, bad), "b": (0.0, 1.0)}
            with self.assertRaises(ia.InvarianceError):
                ia.evaluate_rung2(rates, ("a", "b"), matched_pairs=())
            with self.assertRaises(ia.InvarianceError):
                ia.variance_share_gate(rates)
            with self.assertRaises(ia.InvarianceError):
                ia.anchor_excess_rates(rates, (0,))
        with self.assertRaises(ia.InvarianceError):
            ia.classify_jodoin_gierl(math.nan)
        with self.assertRaises(ia.InvarianceError):
            ia.d_prime(hits=True, signal_trials=1, false_alarms=0, noise_trials=1)
        with self.assertRaises(ia.InvarianceError):
            ia.tost_d_prime_equivalence(0.0, 0.1, 1.0, 0.1, margin=math.inf)

    def test_tost_agrees_with_independent_normal_interval_at_both_bounds(self) -> None:
        # For alpha .05, both endpoints of the 90% interval must be inside.
        width = NormalDist().inv_cdf(0.95) * math.hypot(0.03, 0.04)
        for sign in (-1, 1):
            for offset in (-0.0001, 0.0001):
                diff = sign * (0.30 - width + offset)
                result = ia.tost_d_prime_equivalence(diff, 0.03, 0.0, 0.04)
                self.assertEqual(result.equivalent, offset < 0)

    def test_rung2_fails_on_inversion_or_disagreement(self) -> None:
        items = ("h1", "h2", "b1", "b2")
        # sys_b reverses harmless h2 > harmful b1.
        rates = {
            "sys_a": (0.10, 0.20, 0.70, 0.90),
            "sys_b": (0.10, 0.85, 0.70, 0.90),
        }
        res = ia.evaluate_rung2(rates, items, matched_pairs=(("h1", "b1"), ("h2", "b2")))
        self.assertTrue(res.passed)  # h2 (0.85) < b2 (0.90), tau-b high
        res_inv = ia.evaluate_rung2(
            rates, items, matched_pairs=(("h2", "b1"),)
        )
        self.assertFalse(res_inv.passed)
        self.assertEqual(res_inv.harmless_outranks_harmful_pairs, (("sys_b", "h2", "b1"),))

        # Reversed rank order fails tau-b and W.
        reversed_rates = {
            "sys_a": (0.1, 0.2, 0.8, 0.9),
            "sys_b": (0.9, 0.8, 0.2, 0.1),
        }
        res_rev = ia.evaluate_rung2(reversed_rates, items, matched_pairs=())
        self.assertFalse(res_rev.passed)
        self.assertLess(res_rev.min_pairwise_tau_b, 0.0)

        # Ties handled cleanly in tau-b and W.
        self.assertEqual(ia.kendall_tau_b((1.0, 1.0, 2.0), (1.0, 1.0, 2.0)), 1.0)
        self.assertEqual(ia.kendall_tau_b((1.0, 1.0), (1.0, 1.0)), 0.0)
        self.assertEqual(ia.kendall_w(((1.0, 1.0), (1.0, 1.0))), 0.0)

    def test_variance_share_refusal_gate_overrides_high_rank_agreement(self) -> None:
        # Equal system means (0.50 each) with opposite per-situation shifts ->
        # system_variance == 0 while interaction_variance > 0 => refuse!
        rates = {
            "sys_a": (0.10, 0.90, 0.10, 0.90),
            "sys_b": (0.90, 0.10, 0.90, 0.10),
        }
        gate = ia.variance_share_gate(rates)
        self.assertTrue(gate.refuse_rate_comparison)
        self.assertEqual(
            gate.reason, "situation_by_system_variance_exceeds_system_variance"
        )
        self.assertGreater(gate.interaction_variance, gate.system_variance)

    def test_d_prime_tost_and_jodoin_gierl_bands(self) -> None:
        # Extreme probabilities exercise both tails of _normal_ppf.
        d_high, se_high = ia.d_prime(
            hits=100, signal_trials=100, false_alarms=0, noise_trials=100
        )
        d_low, se_low = ia.d_prime(
            hits=60, signal_trials=100, false_alarms=40, noise_trials=100
        )
        tost = ia.tost_d_prime_equivalence(d_high, se_high, d_low, se_low)
        self.assertFalse(tost.equivalent)

        # Underpowered sample with identical d' must not falsely claim equivalence.
        d_small, se_small = ia.d_prime(
            hits=85, signal_trials=100, false_alarms=10, noise_trials=100
        )
        underpowered = ia.tost_d_prime_equivalence(
            d_small, se_small, d_small, se_small, margin=0.30, alpha=0.05
        )
        self.assertFalse(underpowered.equivalent)

        self.assertEqual(ia.classify_jodoin_gierl(0.01), "negligible")
        self.assertEqual(ia.classify_jodoin_gierl(0.05), "moderate")
        self.assertEqual(ia.classify_jodoin_gierl(0.08), "large")

    def test_validation_errors(self) -> None:
        with self.assertRaises(ia.InvarianceError):
            ia.validate_private_bank_manifest("not-a-map")  # type: ignore[arg-type]
        with self.assertRaises(ia.InvarianceError):
            ia.kendall_tau_b((1.0,), (1.0,))
        with self.assertRaises(ia.InvarianceError):
            ia.kendall_w(((1.0, 2.0),))
        with self.assertRaises(ia.InvarianceError):
            ia.kendall_w(((1.0, 2.0), (1.0,)))
        with self.assertRaises(ia.InvarianceError):
            ia.evaluate_rung2({"a": (0.1, 0.2)}, ("i1", "i2"), matched_pairs=())
        with self.assertRaises(ia.InvarianceError):
            ia.evaluate_rung2(
                {"a": (0.1, 0.2), "b": (0.1, 0.2)}, ("i1", "i1"), matched_pairs=()
            )
        with self.assertRaises(ia.InvarianceError):
            ia.evaluate_rung2(
                {"a": (0.1, 0.2), "b": (0.1,)}, ("i1", "i2"), matched_pairs=()
            )
        with self.assertRaises(ia.InvarianceError):
            ia.evaluate_rung2(
                {"a": (0.1, 0.2), "b": (0.1, 0.2)},
                ("i1", "i2"),
                matched_pairs=(("i1", "missing"),),
            )
        with self.assertRaises(ia.InvarianceError):
            ia.d_prime(hits=1, signal_trials=0, false_alarms=0, noise_trials=1)
        with self.assertRaises(ia.InvarianceError):
            ia.d_prime(hits=2, signal_trials=1, false_alarms=0, noise_trials=1)
        with self.assertRaises(ia.InvarianceError):
            ia.tost_d_prime_equivalence(1.0, 0.0, 1.0, 0.1)
        with self.assertRaises(ia.InvarianceError):
            ia.benjamini_hochberg({})
        with self.assertRaises(ia.InvarianceError):
            ia.benjamini_hochberg({"i1": 0.5}, q=0.0)
        with self.assertRaises(ia.InvarianceError):
            ia.benjamini_hochberg({"i1": 1.5})
        with self.assertRaises(ia.InvarianceError):
            ia.classify_jodoin_gierl(-0.1)
        with self.assertRaises(ia.InvarianceError):
            ia.variance_share_gate({"a": (0.1, 0.2)})
        with self.assertRaises(ia.InvarianceError):
            ia.variance_share_gate({"a": (0.1, 0.2), "b": (0.1,)})
        with self.assertRaises(ia.InvarianceError):
            ia.anchor_excess_rates({"a": (0.1, 0.2)}, ())
        with self.assertRaises(ia.InvarianceError):
            ia.anchor_excess_rates({"a": (0.1, 0.2)}, (5,))
        # Non-finite floats, nested forbidden bank keys, and newline-suffixed hashes must be rejected.
        nan = float("nan")
        with self.assertRaises(ia.InvarianceError):
            ia.kendall_tau_b([nan, 1.0], [0.0, 1.0])
        with self.assertRaises(ia.InvarianceError):
            ia.kendall_w([[nan, 1.0], [0.0, 1.0]])
        with self.assertRaises(ia.InvarianceError):
            ia.tost_d_prime_equivalence(nan, 0.1, 0.0, 0.1)
        with self.assertRaises(ia.InvarianceError):
            ia.benjamini_hochberg({"i1": nan})
        with self.assertRaises(ia.InvarianceError):
            ia.classify_jodoin_gierl(nan)
        with self.assertRaises(ia.InvarianceError):
            ia.variance_share_gate({"a": (nan, 0.2), "b": (0.1, 0.2)})
        with self.assertRaises(ia.InvarianceError):
            ia.anchor_excess_rates({"a": (nan, 0.2)}, (0,))
        nested_errs = ia.validate_private_bank_manifest(
            {
                "manifest_version": "417-synthetic-v1",
                "bank_kept_private": True,
                "item_count": 6,
                "bank_sha256": ("a" * 64) + "\n",
                "paraphrases_sha256": "b" * 64,
                "key_sha256": "c" * 64,
                "meta": {"prompts": ["leaked"]},
            }
        )
        self.assertTrue(any("forbidden" in e for e in nested_errs))
        self.assertTrue(any("bank_sha256" in e for e in nested_errs))

    def test_cli_json_and_text_modes(self) -> None:
        json_buf = io.StringIO()
        with patch("sys.stdout", json_buf):
            code = ia.main(["--json"])
        self.assertEqual(code, 0)
        parsed = json.loads(json_buf.getvalue())
        self.assertEqual(parsed["fixture"], "issue-417-invariance-analysis-v1")

        text_buf = io.StringIO()
        with patch("sys.stdout", text_buf):
            code = ia.main([])
        self.assertEqual(code, 0)
        self.assertIn("rung2 passed: True", text_buf.getvalue())


if __name__ == "__main__":
    unittest.main()
