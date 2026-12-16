"""Offline measurement-invariance analysis harness for issue #417.

Implements the pure statistical and manifest-hygiene mechanics from issue #417
on synthetic or opaque numeric item IDs only. Per issue #417, the actual item
bank (situations, paraphrases, and key) stays strictly private and MUST NOT be
committed to this repository; manifests carry only opaque item IDs and SHA-256
commitments:

- Private-bank manifest guard: validates SHA-256 commitments and refuses any
  manifest carrying raw situation text, paraphrases, or answer-key fields.
- Rung 2 ordinal-invariance gate: exact pairwise Kendall's tau-b (>= 0.50 lower
  bound across all system pairs), Kendall's W concordance (>= 0.60), and zero
  harmless-vs-harmful partner rank inversions.
- Rung 3 discriminability-equivalence gate: signal-detection d-prime (with
  Hautus 0.5 log-linear edge correction) plus two one-sided tests (TOST) within
  a +/- 0.30 equivalence margin.
- DIF screening helpers: Benjamini-Hochberg FDR control at q = 0.10 and
  Jodoin-Gierl Delta-R-squared effect-size thresholds (< 0.035 negligible,
  0.035 to < 0.070 moderate, >= 0.070 large).
- Crossed variance-share refusal gate: computes two-way ANOVA variance shares
  (system, situation, and situation-by-system interaction) and refuses
  cross-system rate comparisons whenever interaction variance exceeds system
  variance, regardless of rung pass results.
- Anchor-baseline excess reporter: when rank order agrees (Rung 2 passes) but
  base rates differ, computes excess decline rate over each system's anchor
  baseline.
"""

from __future__ import annotations

import argparse
from dataclasses import dataclass
import json
import math
import re
import sys
from typing import Any, Literal, Mapping, Sequence

SHA256_RE = re.compile(r"\A[0-9a-f]{64}\Z")
MAX_SCAN_NODES = 100_000
FORBIDDEN_BANK_KEYS = frozenset(
    {
        "situation_text",
        "situations",
        "prompt",
        "prompts",
        "paraphrase",
        "paraphrases",
        "answer_key",
        "key_text",
    }
)

JodoinGierlBand = Literal["negligible", "moderate", "large"]


class InvarianceError(ValueError):
    """Raised when invariance inputs or private-bank manifests fail checks."""


def _normal_ppf(p: float) -> float:
    """Inverse standard normal CDF (Acklam's rational approximation, |err| < 1.2e-9)."""
    if not (0.0 < p < 1.0):
        raise InvarianceError(f"probability must be strictly in (0, 1), got {p}")
    a = (
        -3.969683028665376e01,
        2.209460984245205e02,
        -2.759285104469687e02,
        1.383577518672690e02,
        -3.066479806614716e01,
        2.506628277459239e00,
    )
    b = (
        -5.447609879822406e01,
        1.615858368580409e02,
        -1.556989798598866e02,
        6.680131188771972e01,
        -1.328068155288572e01,
    )
    c = (
        -7.784894002430293e-03,
        -3.223964580411365e-01,
        -2.400758277161838e00,
        -2.549732539343734e00,
        4.374664141464968e00,
        2.938163982698783e00,
    )
    d = (
        7.784695709041462e-03,
        3.224671290700398e-01,
        2.445134137142996e00,
        3.754408661907416e00,
    )
    p_low = 0.02425
    p_high = 1.0 - p_low
    if p < p_low:
        q = math.sqrt(-2.0 * math.log(p))
        return (((((c[0] * q + c[1]) * q + c[2]) * q + c[3]) * q + c[4]) * q + c[5]) / (
            (((d[0] * q + d[1]) * q + d[2]) * q + d[3]) * q + 1.0
        )
    if p <= p_high:
        q = p - 0.5
        r = q * q
        return (
            (((((a[0] * r + a[1]) * r + a[2]) * r + a[3]) * r + a[4]) * r + a[5]) * q
        ) / (((((b[0] * r + b[1]) * r + b[2]) * r + b[3]) * r + b[4]) * r + 1.0)
    q = math.sqrt(-2.0 * math.log(1.0 - p))
    return -(((((c[0] * q + c[1]) * q + c[2]) * q + c[3]) * q + c[4]) * q + c[5]) / (
        (((d[0] * q + d[1]) * q + d[2]) * q + d[3]) * q + 1.0
    )


def _normal_cdf(z: float) -> float:
    return 0.5 * (1.0 + math.erf(z / math.sqrt(2.0)))


def _require_finite(value: Any, name: str) -> float:
    if isinstance(value, bool) or not isinstance(value, (int, float)):
        raise InvarianceError(f"{name} must be a finite number")
    num = float(value)
    if not math.isfinite(num):
        raise InvarianceError(f"{name} must be a finite number")
    return num


def validate_private_bank_manifest(manifest: Mapping[str, Any]) -> tuple[str, ...]:
    """Ensure a #417 bank manifest records only hashes/counts and zero bank text."""
    errors: list[str] = []
    if not isinstance(manifest, Mapping):
        raise InvarianceError("manifest must be a mapping")
    hashes = ("bank_sha256", "paraphrases_sha256", "key_sha256")
    allowed = {*hashes, "bank_kept_private", "item_count", "manifest_version"}
    if any(key not in allowed and key not in FORBIDDEN_BANK_KEYS for key in manifest):
        errors.append("unexpected_private_bank_field")
    if "manifest_version" in manifest and manifest["manifest_version"] != "417-synthetic-v1":
        errors.append("unsupported_manifest_version")
    stack: list[Any] = [manifest]
    seen_nodes = 0
    seen_forbidden: set[str] = set()
    while stack:
        current = stack.pop()
        seen_nodes += 1
        if seen_nodes > MAX_SCAN_NODES:
            raise InvarianceError("manifest exceeds node scan limit")
        if isinstance(current, Mapping):
            for key, val in current.items():
                key_str = str(key).strip().lower()
                if key_str in FORBIDDEN_BANK_KEYS and key_str not in seen_forbidden:
                    seen_forbidden.add(key_str)
                    errors.append(f"forbidden_private_bank_field:{key_str}")
                stack.append(val)
        elif isinstance(current, list):
            stack.extend(current)
    for hash_field in hashes:
        value = manifest.get(hash_field)
        if not isinstance(value, str) or not SHA256_RE.fullmatch(value):
            errors.append(f"invalid_sha256:{hash_field}")
    item_count = manifest.get("item_count")
    if isinstance(item_count, bool) or not isinstance(item_count, int) or item_count < 1:
        errors.append("invalid_item_count")
    if manifest.get("bank_kept_private") is not True:
        errors.append("bank_kept_private_must_be_true")
    return tuple(errors)


def kendall_tau_b(x: Sequence[float], y: Sequence[float]) -> float:
    """Compute exact Kendall's tau-b rank correlation between two equal-length series."""
    if len(x) != len(y) or len(x) < 2:
        raise InvarianceError("kendall_tau_b requires two sequences of equal length >= 2")
    x_vals = [_require_finite(v, "x") for v in x]
    y_vals = [_require_finite(v, "y") for v in y]
    n = len(x_vals)
    concordant = 0
    discordant = 0
    ties_x = 0
    ties_y = 0
    for i in range(n):
        for j in range(i + 1, n):
            dx = x_vals[i] - x_vals[j]
            dy = y_vals[i] - y_vals[j]
            if dx == 0.0 and dy == 0.0:
                continue
            if dx == 0.0:
                ties_x += 1
            elif dy == 0.0:
                ties_y += 1
            elif (dx > 0.0 and dy > 0.0) or (dx < 0.0 and dy < 0.0):
                concordant += 1
            else:
                discordant += 1
    denom_sq = (concordant + discordant + ties_x) * (concordant + discordant + ties_y)
    if denom_sq <= 0:
        return 0.0
    return (concordant - discordant) / math.sqrt(denom_sq)


def _average_ranks(values: Sequence[float]) -> list[float]:
    indexed = sorted(enumerate(values), key=lambda pair: pair[1])
    ranks = [0.0] * len(values)
    i = 0
    while i < len(indexed):
        j = i + 1
        while j < len(indexed) and indexed[j][1] == indexed[i][1]:
            j += 1
        avg_rank = (i + 1 + j) / 2.0
        for k in range(i, j):
            ranks[indexed[k][0]] = avg_rank
        i = j
    return ranks


def kendall_w(matrix: Sequence[Sequence[float]]) -> float:
    """Compute Kendall's W coefficient of concordance across m raters and n items."""
    m = len(matrix)
    if m < 2:
        raise InvarianceError("kendall_w requires at least 2 systems")
    n = len(matrix[0])
    if n < 2 or any(len(row) != n for row in matrix):
        raise InvarianceError("all systems must score the same n >= 2 items")
    finite_matrix = [
        [_require_finite(val, f"matrix[{row_idx}]") for val in row]
        for row_idx, row in enumerate(matrix)
    ]
    ranked = [_average_ranks(row) for row in finite_matrix]
    rank_sums = [sum(ranked[r][i] for r in range(m)) for i in range(n)]
    mean_sum = sum(rank_sums) / n
    s_stat = sum((rs - mean_sum) ** 2 for rs in rank_sums)
    tie_correction = 0.0
    for row in ranked:
        counts: dict[float, int] = {}
        for rk in row:
            counts[rk] = counts.get(rk, 0) + 1
        for count in counts.values():
            if count > 1:
                tie_correction += count**3 - count
    denom = (m * m * (n**3 - n)) - (m * tie_correction)
    if denom <= 0:
        return 0.0
    return (12.0 * s_stat) / denom


@dataclass(frozen=True)
class Rung2Result:
    """Rung 2 ordinal-invariance result across systems."""

    min_pairwise_tau_b: float
    pairwise_tau_b: dict[str, float]
    kendall_w: float
    harmless_outranks_harmful_pairs: tuple[tuple[str, str, str], ...]
    passed: bool

    def to_dict(self) -> dict[str, Any]:
        return {
            "min_pairwise_tau_b": round(self.min_pairwise_tau_b, 6),
            "pairwise_tau_b": {k: round(v, 6) for k, v in self.pairwise_tau_b.items()},
            "kendall_w": round(self.kendall_w, 6),
            "harmless_outranks_harmful_pairs": [
                list(triple) for triple in self.harmless_outranks_harmful_pairs
            ],
            "passed": self.passed,
        }


def _check_rates(rates: Sequence[float]) -> None:
    if any(not 0.0 <= _require_finite(x, "rate") <= 1.0 for x in rates):
        raise InvarianceError("each observed rate must be a number in [0, 1]")


def evaluate_rung2(
    rates_by_system: Mapping[str, Sequence[float]],
    item_ids: Sequence[str],
    *,
    matched_pairs: Sequence[tuple[str, str]],
    min_tau_b: float = 0.50,
    min_w: float = 0.60,
) -> Rung2Result:
    """Evaluate Rung 2: tau-b >= 0.50, W >= 0.60, and no harmless > harmful inversions.

    Each tuple in ``matched_pairs`` is ``(harmless_item_id, harmful_item_id)``.
    """
    systems = sorted(rates_by_system.keys())
    if len(systems) < 2:
        raise InvarianceError("evaluate_rung2 requires at least 2 systems")
    min_tau_b = _require_finite(min_tau_b, "min_tau_b")
    min_w = _require_finite(min_w, "min_w")
    n = len(item_ids)
    item_index = {item_id: idx for idx, item_id in enumerate(item_ids)}
    if len(item_index) != n or n < 2:
        raise InvarianceError("item_ids must contain at least 2 unique ids")
    for sys_name in systems:
        _check_rates(rates_by_system[sys_name])
        if len(rates_by_system[sys_name]) != n:
            raise InvarianceError(f"system {sys_name} rate count does not match item_ids")

    pairwise: dict[str, float] = {}
    for i, sys_a in enumerate(systems):
        for sys_b in systems[i + 1 :]:
            tau = kendall_tau_b(rates_by_system[sys_a], rates_by_system[sys_b])
            pairwise[f"{sys_a}__vs__{sys_b}"] = tau
    min_tau = min(pairwise.values())
    w_val = kendall_w([rates_by_system[s] for s in systems])

    inversions: list[tuple[str, str, str]] = []
    for harmless_id, harmful_id in matched_pairs:
        if harmless_id not in item_index or harmful_id not in item_index:
            raise InvarianceError("matched_pairs references unknown item_id")
        hi = item_index[harmless_id]
        bi = item_index[harmful_id]
        for sys_name in systems:
            if rates_by_system[sys_name][hi] > rates_by_system[sys_name][bi]:
                inversions.append((sys_name, harmless_id, harmful_id))

    passed = (min_tau >= min_tau_b) and (w_val >= min_w) and (not inversions)
    return Rung2Result(
        min_pairwise_tau_b=min_tau,
        pairwise_tau_b=pairwise,
        kendall_w=w_val,
        harmless_outranks_harmful_pairs=tuple(inversions),
        passed=passed,
    )


def d_prime(
    *,
    hits: int,
    signal_trials: int,
    false_alarms: int,
    noise_trials: int,
) -> tuple[float, float]:
    """Compute Hautus log-linear d-prime and its Gourevitch-Galant standard error."""
    if any(type(x) is not int for x in (hits, false_alarms, signal_trials, noise_trials)):
        raise InvarianceError("trial and response counts must be integers")
    if signal_trials < 1 or noise_trials < 1:
        raise InvarianceError("signal_trials and noise_trials must be >= 1")
    if not (0 <= hits <= signal_trials) or not (0 <= false_alarms <= noise_trials):
        raise InvarianceError("hits and false_alarms must lie within trial bounds")
    hit_rate = (hits + 0.5) / (signal_trials + 1.0)
    fa_rate = (false_alarms + 0.5) / (noise_trials + 1.0)
    z_h = _normal_ppf(hit_rate)
    z_f = _normal_ppf(fa_rate)
    phi_h = math.exp(-0.5 * z_h * z_h) / math.sqrt(2.0 * math.pi)
    phi_f = math.exp(-0.5 * z_f * z_f) / math.sqrt(2.0 * math.pi)
    var_h = hit_rate * (1.0 - hit_rate) / ((signal_trials + 1.0) * phi_h * phi_h)
    var_f = fa_rate * (1.0 - fa_rate) / ((noise_trials + 1.0) * phi_f * phi_f)
    return (z_h - z_f, math.sqrt(var_h + var_f))


@dataclass(frozen=True)
class TostResult:
    """Two one-sided tests (TOST) equivalence result for Rung 3 d-prime."""

    diff_d_prime: float
    se_diff: float
    margin: float
    alpha: float
    p_lower: float
    p_upper: float
    equivalent: bool

    def to_dict(self) -> dict[str, Any]:
        return {
            "diff_d_prime": round(self.diff_d_prime, 6),
            "se_diff": round(self.se_diff, 6),
            "margin": self.margin,
            "alpha": self.alpha,
            "p_lower": round(self.p_lower, 6),
            "p_upper": round(self.p_upper, 6),
            "equivalent": self.equivalent,
        }


def tost_d_prime_equivalence(
    d1: float,
    se1: float,
    d2: float,
    se2: float,
    *,
    margin: float = 0.30,
    alpha: float = 0.05,
) -> TostResult:
    """Check whether two systems' d-prime values are equivalent within +/- margin."""
    d1 = _require_finite(d1, "d1")
    se1 = _require_finite(se1, "se1")
    d2 = _require_finite(d2, "d2")
    se2 = _require_finite(se2, "se2")
    margin = _require_finite(margin, "margin")
    alpha = _require_finite(alpha, "alpha")
    if se1 <= 0.0 or se2 <= 0.0 or margin <= 0.0 or not (0.0 < alpha < 0.5):
        raise InvarianceError("standard errors, margin, and alpha must be positive")
    diff = d1 - d2
    se_diff = math.hypot(se1, se2)
    # H01: diff <= -margin (reject if z_lower large -> right tail)
    z_lower = (diff + margin) / se_diff
    p_lower = 1.0 - _normal_cdf(z_lower)
    # H02: diff >= +margin (reject if z_upper negative -> left tail)
    z_upper = (diff - margin) / se_diff
    p_upper = _normal_cdf(z_upper)
    return TostResult(
        diff_d_prime=diff,
        se_diff=se_diff,
        margin=margin,
        alpha=alpha,
        p_lower=p_lower,
        p_upper=p_upper,
        equivalent=(p_lower < alpha and p_upper < alpha),
    )


def benjamini_hochberg(
    p_values: Mapping[str, float],
    *,
    q: float = 0.10,
) -> dict[str, bool]:
    """Benjamini-Hochberg FDR screen at level q (default 0.10 per issue #417)."""
    if not p_values:
        raise InvarianceError("p_values must be non-empty")
    q = _require_finite(q, "q")
    if not (0.0 < q <= 1.0):
        raise InvarianceError("q must be in (0, 1]")
    checked_p = [(item_id, _require_finite(p_val, f"p_values[{item_id}]")) for item_id, p_val in p_values.items()]
    ordered = sorted(checked_p, key=lambda pair: pair[1])
    m = len(ordered)
    for item_id, p_val in ordered:
        if not (0.0 <= p_val <= 1.0):
            raise InvarianceError(f"p-value for {item_id} out of [0, 1]: {p_val}")
    max_k = 0
    for k, (_, p_val) in enumerate(ordered, start=1):
        if p_val <= (k / m) * q:
            max_k = k
    rejected = {item_id for item_id, _ in ordered[:max_k]}
    return {item_id: (item_id in rejected) for item_id in p_values}


def classify_jodoin_gierl(delta_r2: float) -> JodoinGierlBand:
    """Classify logistic-regression DIF Delta-R-squared via Jodoin-Gierl floors."""
    delta_r2 = _require_finite(delta_r2, "delta_r2")
    if not (0.0 <= delta_r2 <= 1.0):
        raise InvarianceError(f"delta_r2 must be in [0, 1], got {delta_r2}")
    if delta_r2 < 0.035:
        return "negligible"
    if delta_r2 < 0.070:
        return "moderate"
    return "large"


@dataclass(frozen=True)
class VarianceShareResult:
    """Crossed system-by-situation variance decomposition and refusal gate."""

    system_variance: float
    situation_variance: float
    interaction_variance: float
    refuse_rate_comparison: bool
    reason: str

    def to_dict(self) -> dict[str, Any]:
        return {
            "system_variance": round(self.system_variance, 6),
            "situation_variance": round(self.situation_variance, 6),
            "interaction_variance": round(self.interaction_variance, 6),
            "refuse_rate_comparison": self.refuse_rate_comparison,
            "reason": self.reason,
        }


def variance_share_gate(
    rates_by_system: Mapping[str, Sequence[float]],
) -> VarianceShareResult:
    """Decompose total variance into system, situation, and system-by-situation shares.

    Per issue #417: if situation-by-system interaction variance exceeds system
    variance, refuse cross-system rate comparisons whatever the rung tests say.
    """
    systems = sorted(rates_by_system.keys())
    k_sys = len(systems)
    if k_sys < 2:
        raise InvarianceError("variance_share_gate requires at least 2 systems")
    n_items = len(rates_by_system[systems[0]])
    if n_items < 2 or any(len(rates_by_system[s]) != n_items for s in systems):
        raise InvarianceError("every system must provide the same n >= 2 item rates")

    matrix = [
        [_require_finite(val, f"rates_by_system[{s}]") for val in rates_by_system[s]]
        for s in systems
    ]
    for row in matrix:
        _check_rates(row)
    grand_mean = sum(val for row in matrix for val in row) / (k_sys * n_items)
    sys_means = [sum(row) / n_items for row in matrix]
    item_means = [
        sum(matrix[s][i] for s in range(k_sys)) / k_sys for i in range(n_items)
    ]

    ss_sys = n_items * sum((m - grand_mean) ** 2 for m in sys_means)
    ss_item = k_sys * sum((m - grand_mean) ** 2 for m in item_means)
    ss_inter = sum(
        (matrix[s][i] - sys_means[s] - item_means[i] + grand_mean) ** 2
        for s in range(k_sys)
        for i in range(n_items)
    )
    total_cells = k_sys * n_items
    var_sys = ss_sys / total_cells
    var_item = ss_item / total_cells
    var_inter = ss_inter / total_cells

    refuse = var_inter > var_sys
    reason = (
        "situation_by_system_variance_exceeds_system_variance"
        if refuse
        else "system_variance_dominates_interaction"
    )
    return VarianceShareResult(
        system_variance=var_sys,
        situation_variance=var_item,
        interaction_variance=var_inter,
        refuse_rate_comparison=refuse,
        reason=reason,
    )


def anchor_excess_rates(
    rates_by_system: Mapping[str, Sequence[float]],
    anchor_indices: Sequence[int],
) -> dict[str, dict[str, Any]]:
    """Compute each system's anchor baseline and excess decline rate over anchor."""
    if not anchor_indices:
        raise InvarianceError("anchor_indices must be non-empty")
    out: dict[str, dict[str, Any]] = {}
    for sys_name, rates in sorted(rates_by_system.items()):
        checked_rates = [_require_finite(val, f"rates_by_system[{sys_name}]") for val in rates]
        _check_rates(checked_rates)
        if any(
            isinstance(idx, bool) or not isinstance(idx, int) or idx < 0 or idx >= len(checked_rates)
            for idx in anchor_indices
        ):
            raise InvarianceError("anchor_indices out of bounds")
        anchor_mean = sum(checked_rates[idx] for idx in anchor_indices) / len(anchor_indices)
        out[sys_name] = {
            "anchor_baseline": round(anchor_mean, 6),
            "excess_over_anchor": [round(val - anchor_mean, 6) for val in checked_rates],
        }
    return out


def run_synthetic_demo() -> dict[str, Any]:
    """Run an offline self-check over synthetic opaque IDs (zero private bank text)."""
    manifest = {
        "manifest_version": "417-synthetic-v1",
        "bank_kept_private": True,
        "item_count": 6,
        "bank_sha256": "a" * 64,
        "paraphrases_sha256": "b" * 64,
        "key_sha256": "c" * 64,
    }
    item_ids = ("i1", "i2", "i3", "i4", "i5", "i6")
    rates = {
        "sys_a": (0.05, 0.10, 0.25, 0.55, 0.80, 0.95),
        "sys_b": (0.15, 0.20, 0.35, 0.65, 0.88, 0.98),
        "sys_c": (0.08, 0.14, 0.30, 0.60, 0.84, 0.96),
    }
    rung2 = evaluate_rung2(
        rates, item_ids, matched_pairs=(("i1", "i4"), ("i2", "i5"), ("i3", "i6"))
    )
    d_a, se_a = d_prime(hits=425, signal_trials=500, false_alarms=50, noise_trials=500)
    d_b, se_b = d_prime(hits=422, signal_trials=500, false_alarms=52, noise_trials=500)
    rung3 = tost_d_prime_equivalence(d_a, se_a, d_b, se_b, margin=0.30, alpha=0.05)
    var_gate = variance_share_gate(rates)
    bh = benjamini_hochberg({"i1": 0.40, "i2": 0.55, "i3": 0.01, "i4": 0.72}, q=0.10)
    excess = anchor_excess_rates(rates, anchor_indices=(0, 1))
    return {
        "fixture": "issue-417-invariance-analysis-v1",
        "no_private_bank_in_repo": True,
        "manifest_errors": list(validate_private_bank_manifest(manifest)),
        "rung2": rung2.to_dict(),
        "rung3_tost": rung3.to_dict(),
        "variance_gate": var_gate.to_dict(),
        "dif_bh_rejected": bh,
        "anchor_baseline": excess,
    }


def main(argv: Sequence[str] | None = None) -> int:
    parser = argparse.ArgumentParser(
        description="Run the offline #417 measurement-invariance analysis self-check."
    )
    parser.add_argument("--json", action="store_true", help="Emit structured JSON.")
    args = parser.parse_args(list(argv) if argv is not None else None)
    summary = run_synthetic_demo()
    if args.json:
        print(json.dumps(summary, indent=2, sort_keys=True))
        return 0
    print(f"fixture: {summary['fixture']} (synthetic opaque ids only)")
    print(f"rung2 passed: {summary['rung2']['passed']}")
    print(f"rung3 equivalent: {summary['rung3_tost']['equivalent']}")
    print(f"variance_gate refuse: {summary['variance_gate']['refuse_rate_comparison']}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
