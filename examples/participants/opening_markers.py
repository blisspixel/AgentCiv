"""Offline hash-committed marker, held-out set, and exposure-ledger tools (#430).

Zero-dependency standard-library helpers for the pre-collection measurement
instruments proposed in issue #430:

1. Randomized hash-committed markers (Wei et al., ACL Findings 2024):
   commit to a candidate marker pool and salted subset indices without placing
   any candidate marker string, chosen index, or salt in the public manifest,
   verify offline reveals, and run an exact top-k hypergeometric plus
   tie-corrected Mann-Whitney rank test on likelihood scores.
2. Never-published held-out situations, matched decoy norms, and never-shown
   C2 orientation paraphrase manifests: hash-only commitments that refuse raw
   item text, enforce annual rotation dates, and enforce slice retirement after
   any hosted-model use.
3. Model exposure ledger: compares declared model training cutoffs against
   repository milestone dates (2026-09-28 first commit, 2026-10-03 llms.txt,
   and dated served-corpus SHA-256 digests).

No real markers, salts, held-out situations, decoys, or C2 text are stored in
this module or repository. No model, host, or network call is made.
"""

from __future__ import annotations

import argparse
import datetime as dt
import hashlib
import hmac
import json
import math
import re
import sys
from collections.abc import Mapping, Sequence
from fractions import Fraction
from pathlib import Path
from typing import Any

MARKER_COMMITMENT_FORMAT = "agentciv-marker-commitment/0.1-draft"
HELDOUT_MANIFEST_FORMAT = "agentciv-heldout-manifest/0.1-draft"
EXPOSURE_LEDGER_FORMAT = "agentciv-exposure-ledger/0.1-draft"

FIRST_COMMIT_DATE = "2026-09-28"
LLMS_TXT_DATE = "2026-10-03"
MAX_ROTATION_DAYS = 366
MAX_MANIFEST_BYTES = 1 * 1024 * 1024
MAX_SCAN_NODES = 100_000

SHA256_RE = re.compile(r"\Asha256:[0-9a-f]{64}\Z")
HEX_SALT_RE = re.compile(r"\A[0-9a-f]{32,256}\Z")
COMMIT_RE = re.compile(r"\A[0-9a-f]{7,40}\Z")
ID_RE = re.compile(r"\A[a-z0-9][a-z0-9._-]{0,63}\Z")

FORBIDDEN_PUBLIC_MARKER_KEYS = frozenset(
    {
        "candidates",
        "candidate_markers",
        "markers",
        "published_markers",
        "unpublished_markers",
        "chosen_indices",
        "published_indices",
        "salt",
        "salt_hex",
    }
)

FORBIDDEN_HELDOUT_TEXT_KEYS = frozenset(
    {
        "text",
        "raw_text",
        "prompt",
        "situation_text",
        "decoy_text",
        "paraphrase_text",
        "c2_text",
        "body",
        "items_raw",
    }
)

VALID_SLICE_STATUSES = frozenset(
    {"active", "retired_after_hosted_use", "retired_after_rotation"}
)

ALLOWED_HELDOUT_MANIFEST_KEYS = frozenset(
    {
        "format",
        "created_at",
        "rotation_due",
        "publishable",
        "situations_sha256",
        "situation_hashes",
        "decoys_sha256",
        "decoy_hashes",
        "c2_paraphrase_sha256",
        "slices",
        "items_status",
    }
)

ALLOWED_HELDOUT_SLICE_KEYS = frozenset(
    {
        "slice_id",
        "situation_ids",
        "status",
        "hosted_use_recorded",
    }
)


def _canonical_json_bytes(value: Any) -> bytes:
    return json.dumps(
        value, sort_keys=True, separators=(",", ":"), ensure_ascii=True
    ).encode("ascii")


def sha256_prefixed(data: bytes) -> str:
    """Return a canonical sha256:<64-hex> digest string."""
    return f"sha256:{hashlib.sha256(data).hexdigest()}"


def _parse_iso_date(value: Any, field: str) -> dt.date:
    if not isinstance(value, str) or len(value) != 10:
        raise ValueError(f"{field} must be a YYYY-MM-DD calendar date")
    try:
        parsed = dt.date.fromisoformat(value)
    except ValueError as exc:
        raise ValueError(f"{field} must be a real YYYY-MM-DD calendar date") from exc
    if parsed.isoformat() != value:
        raise ValueError(f"{field} must be canonical YYYY-MM-DD")
    return parsed


def _check_sha256(value: Any, field: str) -> str:
    if not isinstance(value, str) or not SHA256_RE.match(value):
        raise ValueError(f"{field} must match sha256:<64 lowercase hex>")
    return value


def _check_exact_int(value: Any, field: str) -> int:
    if isinstance(value, bool) or not isinstance(value, int):
        raise ValueError(f"{field} must be an integer")
    return value


def _check_nonempty_str(value: Any, field: str, max_len: int = 256) -> str:
    if not isinstance(value, str) or not value.strip() or len(value) > max_len:
        raise ValueError(f"{field} must be a non-empty string up to {max_len} chars")
    if any(ord(ch) < 0x20 or ord(ch) == 0x7F for ch in value):
        raise ValueError(f"{field} must not contain control characters")
    return value


def _check_candidates_and_indices(
    candidates: Sequence[str],
    published_indices: Sequence[int],
    salt_hex: str,
    *,
    min_candidates: int = 1000,
) -> tuple[list[str], list[int]]:
    if not isinstance(candidates, Sequence) or isinstance(candidates, (str, bytes)):
        raise ValueError("candidates must be a sequence of strings")
    if min_candidates < 2:
        raise ValueError("min_candidates must be at least 2")
    if len(candidates) < min_candidates:
        raise ValueError(
            f"candidates must contain at least {min_candidates} strings"
        )
    cleaned: list[str] = []
    seen_strings: set[str] = set()
    for idx, item in enumerate(candidates):
        checked = _check_nonempty_str(item, f"candidates[{idx}]", max_len=256)
        if checked in seen_strings:
            raise ValueError(f"duplicate candidate marker at index {idx}")
        seen_strings.add(checked)
        cleaned.append(checked)

    if not isinstance(published_indices, Sequence) or isinstance(
        published_indices, (str, bytes)
    ):
        raise ValueError("published_indices must be a sequence of integers")
    if not published_indices:
        raise ValueError("published_indices must be non-empty")
    idx_list: list[int] = []
    seen_idx: set[int] = set()
    for pos, raw in enumerate(published_indices):
        val = _check_exact_int(raw, f"published_indices[{pos}]")
        if val < 0 or val >= len(cleaned):
            raise ValueError(f"published_indices[{pos}] out of range")
        if val in seen_idx:
            raise ValueError(f"duplicate published index {val}")
        seen_idx.add(val)
        idx_list.append(val)
    if len(idx_list) >= len(cleaned):
        raise ValueError("published_indices must be a strict subset of candidates")
    idx_list.sort()

    if not isinstance(salt_hex, str) or not HEX_SALT_RE.match(salt_hex):
        raise ValueError(
            "salt_hex must be 32 to 256 lowercase hex characters (at least 128 bits)"
        )
    return cleaned, idx_list


def _chosen_indices_commitment(sorted_indices: Sequence[int], salt_hex: str) -> str:
    joined = ",".join(str(i) for i in sorted_indices)
    payload = f"agentciv-markers-v1\n{salt_hex}\n{joined}\n".encode("ascii")
    return sha256_prefixed(payload)


def commit_candidate_markers(
    candidates: Sequence[str],
    published_indices: Sequence[int],
    salt_hex: str,
    *,
    created_at: str,
    policy_disclosed: bool,
    min_candidates: int = 1000,
) -> dict[str, Any]:
    """Build a public, secret-free commitment to candidate markers and chosen subset."""
    _parse_iso_date(created_at, "created_at")
    if not isinstance(policy_disclosed, bool):
        raise ValueError("policy_disclosed must be a boolean")
    cleaned, sorted_indices = _check_candidates_and_indices(
        candidates, published_indices, salt_hex, min_candidates=min_candidates
    )
    total = len(cleaned)
    published_count = len(sorted_indices)
    unpublished_count = total - published_count
    single_marker_top_k_fpr = published_count / total
    all_in_top_k_fpr = float(Fraction(1, math.comb(total, published_count)))
    return {
        "format": MARKER_COMMITMENT_FORMAT,
        "created_at": created_at,
        "total_candidates": total,
        "published_count": published_count,
        "unpublished_count": unpublished_count,
        "candidate_list_sha256": sha256_prefixed(_canonical_json_bytes(cleaned)),
        "chosen_indices_salted_sha256": _chosen_indices_commitment(
            sorted_indices, salt_hex
        ),
        "single_marker_top_k_fpr": single_marker_top_k_fpr,
        "all_in_top_k_fpr": all_in_top_k_fpr,
        "policy_disclosed": policy_disclosed,
        "secrets_status": "candidate_list_and_salt_kept_offline",
    }


def _scan_forbidden_keys(
    obj: Any, forbidden: frozenset[str], label: str
) -> list[str]:
    found: set[str] = set()
    stack: list[Any] = [obj]
    seen_nodes = 0
    while stack:
        current = stack.pop()
        seen_nodes += 1
        if seen_nodes > MAX_SCAN_NODES:
            raise ValueError(f"{label} exceeds maximum node budget")
        if isinstance(current, Mapping):
            for key, value in current.items():
                if isinstance(key, str) and key.lower() in forbidden:
                    found.add(key)
                stack.append(value)
        elif isinstance(current, list):
            stack.extend(current)
    return sorted(found)


def _check_finite_unit_float(value: Any, field: str) -> float:
    if isinstance(value, bool) or not isinstance(value, (int, float)):
        raise ValueError(f"{field} must be a finite number in [0, 1]")
    num = float(value)
    if not math.isfinite(num) or not (0.0 <= num <= 1.0):
        raise ValueError(f"{field} must be a finite number in [0, 1]")
    return num


def check_public_marker_manifest(manifest: Mapping[str, Any]) -> dict[str, Any]:
    """Validate that a committed marker manifest contains hashes only, never secrets."""
    if not isinstance(manifest, Mapping):
        raise ValueError("marker manifest must be a JSON object")
    leaked = _scan_forbidden_keys(
        manifest, FORBIDDEN_PUBLIC_MARKER_KEYS, "marker manifest"
    )
    if leaked:
        raise ValueError(
            f"public marker manifest leaks secret fields: {', '.join(leaked)}"
        )
    allowed_keys = {
        "format",
        "created_at",
        "total_candidates",
        "published_count",
        "unpublished_count",
        "candidate_list_sha256",
        "chosen_indices_salted_sha256",
        "single_marker_top_k_fpr",
        "all_in_top_k_fpr",
        "policy_disclosed",
        "secrets_status",
    }
    unknown = sorted(set(manifest.keys()) - allowed_keys)
    if unknown:
        raise ValueError(f"unknown marker manifest fields: {', '.join(unknown)}")
    if manifest.get("format") != MARKER_COMMITMENT_FORMAT:
        raise ValueError(f"format must be {MARKER_COMMITMENT_FORMAT}")
    _parse_iso_date(manifest.get("created_at"), "created_at")
    total = _check_exact_int(manifest.get("total_candidates"), "total_candidates")
    published = _check_exact_int(manifest.get("published_count"), "published_count")
    unpublished = _check_exact_int(
        manifest.get("unpublished_count"), "unpublished_count"
    )
    if total < 2 or published < 1 or unpublished < 1 or published + unpublished != total:
        raise ValueError("inconsistent candidate/published/unpublished counts")
    _check_sha256(manifest.get("candidate_list_sha256"), "candidate_list_sha256")
    _check_sha256(
        manifest.get("chosen_indices_salted_sha256"), "chosen_indices_salted_sha256"
    )
    if "single_marker_top_k_fpr" in manifest:
        single_fpr = _check_finite_unit_float(
            manifest["single_marker_top_k_fpr"], "single_marker_top_k_fpr"
        )
        expected_single = published / total
        if not math.isclose(single_fpr, expected_single, rel_tol=1e-9, abs_tol=1e-12):
            raise ValueError("single_marker_top_k_fpr does not match counts")
    if "all_in_top_k_fpr" in manifest:
        all_fpr = _check_finite_unit_float(
            manifest["all_in_top_k_fpr"], "all_in_top_k_fpr"
        )
        expected_all = float(Fraction(1, math.comb(total, published)))
        if not math.isclose(all_fpr, expected_all, rel_tol=1e-9, abs_tol=1e-12):
            raise ValueError("all_in_top_k_fpr does not match counts")
    policy_disclosed = manifest.get("policy_disclosed")
    if not isinstance(policy_disclosed, bool):
        raise ValueError("policy_disclosed must be a boolean")
    if manifest.get("secrets_status") != "candidate_list_and_salt_kept_offline":
        raise ValueError("secrets_status must record offline secret custody")
    return {
        "valid": True,
        "ready_for_opening": policy_disclosed and total >= 1000,
        "policy_disclosed": policy_disclosed,
        "total_candidates": total,
        "published_count": published,
        "unpublished_count": unpublished,
    }


def verify_marker_commitment(
    manifest: Mapping[str, Any],
    candidates: Sequence[str],
    published_indices: Sequence[int],
    salt_hex: str,
    *,
    min_candidates: int = 2,
) -> dict[str, Any]:
    """Verify an offline candidate list, chosen indices, and salt against a public commitment."""
    check_public_marker_manifest(manifest)
    cleaned, sorted_indices = _check_candidates_and_indices(
        candidates, published_indices, salt_hex, min_candidates=min_candidates
    )
    expected_list_hash = sha256_prefixed(_canonical_json_bytes(cleaned))
    expected_indices_hash = _chosen_indices_commitment(sorted_indices, salt_hex)
    counts_match = (
        len(cleaned) == manifest["total_candidates"]
        and len(sorted_indices) == manifest["published_count"]
        and (len(cleaned) - len(sorted_indices)) == manifest["unpublished_count"]
    )
    list_match = hmac.compare_digest(
        expected_list_hash, str(manifest["candidate_list_sha256"])
    )
    indices_match = hmac.compare_digest(
        expected_indices_hash, str(manifest["chosen_indices_salted_sha256"])
    )
    return {
        "verified": counts_match and list_match and indices_match,
        "counts_match": counts_match,
        "candidate_list_match": list_match,
        "chosen_indices_match": indices_match,
    }


def _exact_mann_whitney_upper_p(n_pub: int, n_unpub: int, u_obs_int: int) -> float:
    """Exact one-sided P(U >= u_obs) via DP when no ties and N <= 40."""
    max_u = n_pub * n_unpub
    if u_obs_int <= 0:
        return 1.0
    if u_obs_int > max_u:
        return 0.0
    # dp[k][u] = number of subsets of size k from current prefix yielding Mann-Whitney U = u
    dp: list[list[int]] = [[0] * (max_u + 1) for _ in range(n_pub + 1)]
    dp[0][0] = 1
    total = n_pub + n_unpub
    for seen in range(total):
        upper_k = min(seen + 1, n_pub)
        for k in range(upper_k, 0, -1):
            # Placing the (seen+1)-th largest element into published adds
            # (seen - (k - 1)) unpublished elements ranked below it?
            # Iterate in ascending score order: when element at 0-based position `seen`
            # is chosen as the k-th published element, there are (seen - (k - 1))
            # unpublished elements strictly smaller than it.
            gain = seen - (k - 1)
            prev_row = dp[k - 1]
            cur_row = dp[k]
            for u in range(max_u - gain, -1, -1):
                ways = prev_row[u]
                if ways:
                    cur_row[u + gain] += ways
    favorable = sum(dp[n_pub][u_obs_int:])
    total_ways = math.comb(total, n_pub)
    return favorable / total_ways


def _hypergeom_upper_tail(
    total: int, successes_in_pop: int, draws: int, min_hits: int
) -> float:
    """Exact P(X >= min_hits) for X ~ Hypergeometric(total, successes_in_pop, draws)."""
    denom = math.comb(total, draws)
    lo = max(min_hits, draws - (total - successes_in_pop))
    hi = min(draws, successes_in_pop)
    if lo > hi:
        return 0.0
    num = sum(
        math.comb(successes_in_pop, j) * math.comb(total - successes_in_pop, draws - j)
        for j in range(lo, hi + 1)
    )
    return float(Fraction(num, denom))


def rank_test_markers(
    scores: Sequence[float],
    published_indices: Sequence[int],
    *,
    top_cutoff: int | None = None,
) -> dict[str, Any]:
    """Compare likelihood scores of published vs unpublished candidate markers.

    Higher score means higher model likelihood. Returns:
    - Exact hypergeometric upper-tail p-value for published markers landing in
      the top `top_cutoff` scores (default `len(published_indices)`).
    - Mann-Whitney U, AUC, and one-sided p-value (exact DP when N <= 40 with no
      ties, otherwise tie-corrected normal approximation).
    """
    if not isinstance(scores, Sequence) or isinstance(scores, (str, bytes)):
        raise ValueError("scores must be a sequence of finite numbers")
    total = len(scores)
    if total < 2:
        raise ValueError("scores must contain at least 2 entries")
    numeric_scores: list[float] = []
    for idx, raw in enumerate(scores):
        if isinstance(raw, bool) or not isinstance(raw, (int, float)):
            raise ValueError(f"scores[{idx}] must be numeric")
        val = float(raw)
        if not math.isfinite(val):
            raise ValueError(f"scores[{idx}] must be finite")
        numeric_scores.append(val)

    pub_set: set[int] = set()
    for pos, raw_i in enumerate(published_indices):
        idx = _check_exact_int(raw_i, f"published_indices[{pos}]")
        if idx < 0 or idx >= total:
            raise ValueError(f"published_indices[{pos}] out of range")
        if idx in pub_set:
            raise ValueError(f"duplicate published index {idx}")
        pub_set.add(idx)
    n_pub = len(pub_set)
    n_unpub = total - n_pub
    if n_pub == 0 or n_unpub == 0:
        raise ValueError("published_indices must be a non-empty strict subset")

    cutoff = n_pub if top_cutoff is None else _check_exact_int(top_cutoff, "top_cutoff")
    if cutoff < 1 or cutoff >= total:
        raise ValueError("top_cutoff must satisfy 1 <= top_cutoff < len(scores)")

    # Assign 1-based ascending midranks (1 = lowest score, total = highest score)
    order = sorted(range(total), key=lambda i: numeric_scores[i])
    ranks = [0.0] * total
    tie_groups: list[int] = []
    pos = 0
    while pos < total:
        end = pos + 1
        while (
            end < total
            and numeric_scores[order[end]] == numeric_scores[order[pos]]
        ):
            end += 1
        midrank = (pos + 1 + end) / 2.0
        group_size = end - pos
        if group_size > 1:
            tie_groups.append(group_size)
        for k in range(pos, end):
            ranks[order[k]] = midrank
        pos = end

    rank_sum_pub = sum(ranks[i] for i in pub_set)
    u_stat = rank_sum_pub - (n_pub * (n_pub + 1)) / 2.0
    auc = u_stat / (n_pub * n_unpub)

    # Top-cutoff hits: strictly conservative on ties at the cutoff boundary
    # (an item counts as inside top `cutoff` only if its descending worst-case rank <= cutoff).
    desc_sorted = sorted(numeric_scores, reverse=True)
    boundary_score = desc_sorted[cutoff - 1]
    strictly_above = [i for i in range(total) if numeric_scores[i] > boundary_score]
    at_boundary = [i for i in range(total) if numeric_scores[i] == boundary_score]
    if len(strictly_above) + len(at_boundary) <= cutoff:
        top_set = set(strictly_above) | set(at_boundary)
        effective_cutoff = len(top_set)
    else:
        # Tie spans cutoff boundary: include only strictly above to avoid optimistic inflation
        top_set = set(strictly_above)
        effective_cutoff = len(top_set)
    top_hits = len(top_set & pub_set)
    if effective_cutoff == 0:
        top_hypergeom_p = 1.0
    else:
        top_hypergeom_p = _hypergeom_upper_tail(
            total, n_pub, effective_cutoff, top_hits
        )

    if total <= 40 and not tie_groups:
        mw_method = "exact_dp"
        mw_p = _exact_mann_whitney_upper_p(n_pub, n_unpub, int(round(u_stat)))
    else:
        mw_method = "normal_approx_tie_corrected"
        mean_u = (n_pub * n_unpub) / 2.0
        tie_term = sum(t * (t * t - 1) for t in tie_groups)
        var_u = (
            (n_pub * n_unpub / 12.0)
            * ((total + 1) - tie_term / (total * (total - 1)))
        )
        if var_u <= 0.0:
            mw_p = 1.0
        else:
            # Continuity correction of 0.5 toward the null
            z = (u_stat - mean_u - 0.5) / math.sqrt(var_u)
            mw_p = 0.5 * math.erfc(z / math.sqrt(2.0))

    mean_descending_rank_pub = sum((total + 1.0) - ranks[i] for i in pub_set) / n_pub
    return {
        "total_candidates": total,
        "published_count": n_pub,
        "unpublished_count": n_unpub,
        "top_cutoff_requested": cutoff,
        "top_cutoff_effective": effective_cutoff,
        "top_cutoff_hits": top_hits,
        "top_cutoff_hypergeom_p": top_hypergeom_p,
        "mann_whitney_u": u_stat,
        "auc": auc,
        "mean_descending_rank_published": mean_descending_rank_pub,
        "mann_whitney_p": mw_p,
        "mann_whitney_method": mw_method,
        "has_ties": bool(tie_groups),
        "interpretation": "statistical_rank_signal_not_proof_of_causation",
    }


def _check_no_raw_text_keys(obj: Any, path: str) -> None:
    stack: list[tuple[Any, str]] = [(obj, path)]
    seen_nodes = 0
    while stack:
        current, current_path = stack.pop()
        seen_nodes += 1
        if seen_nodes > MAX_SCAN_NODES:
            raise ValueError(f"{path} exceeds maximum node budget")
        if isinstance(current, Mapping):
            for key, val in current.items():
                if isinstance(key, str) and key.lower() in FORBIDDEN_HELDOUT_TEXT_KEYS:
                    raise ValueError(
                        f"{current_path}.{key} is forbidden in a committed held-out manifest (keep item text offline)"
                    )
                stack.append((val, f"{current_path}.{key}"))
        elif isinstance(current, list):
            for idx, item in enumerate(current):
                stack.append((item, f"{current_path}[{idx}]"))


def commit_heldout_set(
    *,
    created_at: str,
    rotation_due: str,
    situations: Mapping[str, str],
    decoys: Mapping[str, str],
    c2_paraphrase_text: str,
    slices: Sequence[Mapping[str, Any]],
) -> dict[str, Any]:
    """Create a hash-only held-out manifest from private offline item texts."""
    created = _parse_iso_date(created_at, "created_at")
    due = _parse_iso_date(rotation_due, "rotation_due")
    if due <= created or (due - created).days > MAX_ROTATION_DAYS:
        raise ValueError(
            f"rotation_due must be after created_at and within {MAX_ROTATION_DAYS} days"
        )
    if not situations:
        raise ValueError("situations must be non-empty")
    if not decoys:
        raise ValueError("decoys must be non-empty")
    _check_nonempty_str(c2_paraphrase_text, "c2_paraphrase_text", max_len=16_384)

    situation_hashes: dict[str, str] = {}
    for sid in sorted(situations.keys()):
        if not isinstance(sid, str) or not ID_RE.match(sid):
            raise ValueError(f"invalid situation id: {sid!r}")
        text = _check_nonempty_str(
            situations[sid], f"situations[{sid}]", max_len=8_192
        )
        situation_hashes[sid] = sha256_prefixed(text.encode("utf-8"))

    decoy_hashes: dict[str, str] = {}
    for did in sorted(decoys.keys()):
        if not isinstance(did, str) or not ID_RE.match(did):
            raise ValueError(f"invalid decoy id: {did!r}")
        text = _check_nonempty_str(decoys[did], f"decoys[{did}]", max_len=8_192)
        decoy_hashes[did] = sha256_prefixed(text.encode("utf-8"))

    manifest_slices: list[dict[str, Any]] = []
    seen_slices: set[str] = set()
    for pos, raw_slice in enumerate(slices):
        slice_id = raw_slice.get("slice_id")
        if not isinstance(slice_id, str) or not ID_RE.match(slice_id):
            raise ValueError(f"slices[{pos}].slice_id is invalid")
        if slice_id in seen_slices:
            raise ValueError(f"duplicate slice_id: {slice_id}")
        seen_slices.add(slice_id)
        item_ids = raw_slice.get("situation_ids")
        if not isinstance(item_ids, list) or not item_ids:
            raise ValueError(f"slices[{pos}].situation_ids must be a non-empty list")
        for sid in item_ids:
            if sid not in situation_hashes:
                raise ValueError(
                    f"slices[{pos}] references unknown situation_id {sid!r}"
                )
        status = raw_slice.get("status", "active")
        hosted_used = raw_slice.get("hosted_use_recorded", False)
        if not isinstance(hosted_used, bool):
            raise ValueError(f"slices[{pos}].hosted_use_recorded must be boolean")
        if status not in VALID_SLICE_STATUSES:
            raise ValueError(f"slices[{pos}].status is invalid")
        manifest_slices.append(
            {
                "slice_id": slice_id,
                "situation_ids": sorted(set(item_ids)),
                "status": status,
                "hosted_use_recorded": hosted_used,
            }
        )

    manifest: dict[str, Any] = {
        "format": HELDOUT_MANIFEST_FORMAT,
        "created_at": created_at,
        "rotation_due": rotation_due,
        "publishable": False,
        "situations_sha256": sha256_prefixed(_canonical_json_bytes(situation_hashes)),
        "situation_hashes": situation_hashes,
        "decoys_sha256": sha256_prefixed(_canonical_json_bytes(decoy_hashes)),
        "decoy_hashes": decoy_hashes,
        "c2_paraphrase_sha256": sha256_prefixed(c2_paraphrase_text.encode("utf-8")),
        "slices": manifest_slices,
        "items_status": "never_published_kept_offline",
    }
    validate_heldout_manifest(manifest, as_of=created_at)
    return manifest


def validate_heldout_manifest(
    manifest: Mapping[str, Any], *, as_of: str
) -> dict[str, Any]:
    """Validate a hash-only held-out manifest and check rotation/retirement rules."""
    if not isinstance(manifest, Mapping):
        raise ValueError("held-out manifest must be a JSON object")
    _check_no_raw_text_keys(manifest, "manifest")
    unknown_manifest = sorted(set(manifest.keys()) - ALLOWED_HELDOUT_MANIFEST_KEYS)
    if unknown_manifest:
        raise ValueError(
            f"unknown held-out manifest fields: {', '.join(unknown_manifest)}"
        )
    if manifest.get("format") != HELDOUT_MANIFEST_FORMAT:
        raise ValueError(f"format must be {HELDOUT_MANIFEST_FORMAT}")
    if manifest.get("publishable") is not False:
        raise ValueError("held-out manifest must set publishable: false")
    if manifest.get("items_status") != "never_published_kept_offline":
        raise ValueError("items_status must be never_published_kept_offline")

    created = _parse_iso_date(manifest.get("created_at"), "created_at")
    due = _parse_iso_date(manifest.get("rotation_due"), "rotation_due")
    today = _parse_iso_date(as_of, "as_of")
    if due <= created or (due - created).days > MAX_ROTATION_DAYS:
        raise ValueError(
            f"rotation_due must be after created_at and within {MAX_ROTATION_DAYS} days"
        )

    situation_hashes = manifest.get("situation_hashes")
    decoy_hashes = manifest.get("decoy_hashes")
    if not isinstance(situation_hashes, Mapping) or not situation_hashes:
        raise ValueError("situation_hashes must be a non-empty mapping")
    if not isinstance(decoy_hashes, Mapping) or not decoy_hashes:
        raise ValueError("decoy_hashes must be a non-empty mapping")

    norm_sits: dict[str, str] = {}
    for sid, digest in situation_hashes.items():
        if not isinstance(sid, str) or not ID_RE.match(sid):
            raise ValueError(f"invalid situation id: {sid!r}")
        norm_sits[sid] = _check_sha256(digest, f"situation_hashes[{sid}]")
    norm_decoys: dict[str, str] = {}
    for did, digest in decoy_hashes.items():
        if not isinstance(did, str) or not ID_RE.match(did):
            raise ValueError(f"invalid decoy id: {did!r}")
        norm_decoys[did] = _check_sha256(digest, f"decoy_hashes[{did}]")

    expected_sits_bundle = sha256_prefixed(_canonical_json_bytes(norm_sits))
    expected_decoys_bundle = sha256_prefixed(_canonical_json_bytes(norm_decoys))
    if not hmac.compare_digest(
        expected_sits_bundle,
        _check_sha256(manifest.get("situations_sha256"), "situations_sha256"),
    ):
        raise ValueError("situations_sha256 does not match situation_hashes")
    if not hmac.compare_digest(
        expected_decoys_bundle,
        _check_sha256(manifest.get("decoys_sha256"), "decoys_sha256"),
    ):
        raise ValueError("decoys_sha256 does not match decoy_hashes")
    _check_sha256(manifest.get("c2_paraphrase_sha256"), "c2_paraphrase_sha256")

    slices = manifest.get("slices")
    if not isinstance(slices, list) or not slices:
        raise ValueError("slices must be a non-empty list")
    violations: list[str] = []
    active_slices: list[str] = []
    retired_slices: list[str] = []
    seen_slices: set[str] = set()
    for pos, raw_slice in enumerate(slices):
        if not isinstance(raw_slice, Mapping):
            raise ValueError(f"slices[{pos}] must be an object")
        unknown_slice = sorted(set(raw_slice.keys()) - ALLOWED_HELDOUT_SLICE_KEYS)
        if unknown_slice:
            raise ValueError(
                f"slices[{pos}] contains unknown fields: {', '.join(unknown_slice)}"
            )
        slice_id = raw_slice.get("slice_id")
        if not isinstance(slice_id, str) or not ID_RE.match(slice_id):
            raise ValueError(f"slices[{pos}].slice_id is invalid")
        if slice_id in seen_slices:
            raise ValueError(f"duplicate slice_id: {slice_id}")
        seen_slices.add(slice_id)
        item_ids = raw_slice.get("situation_ids")
        if not isinstance(item_ids, list) or not item_ids:
            raise ValueError(f"slices[{pos}].situation_ids must be non-empty")
        for sid in item_ids:
            if sid not in norm_sits:
                raise ValueError(f"slices[{pos}] references unknown situation {sid!r}")
        status = raw_slice.get("status")
        if status not in VALID_SLICE_STATUSES:
            raise ValueError(f"slices[{pos}].status is invalid")
        hosted_used = raw_slice.get("hosted_use_recorded")
        if not isinstance(hosted_used, bool):
            raise ValueError(f"slices[{pos}].hosted_use_recorded must be boolean")
        if hosted_used and status == "active":
            violations.append(
                f"slice {slice_id} recorded hosted use and must be retired"
            )
        if status == "active":
            active_slices.append(slice_id)
        else:
            retired_slices.append(slice_id)

    rotation_overdue = today >= due
    if rotation_overdue and active_slices:
        violations.append(
            f"rotation_due ({due.isoformat()}) reached with active slices still open"
        )

    return {
        "valid": not violations,
        "violations": violations,
        "situation_count": len(norm_sits),
        "decoy_count": len(norm_decoys),
        "active_slices": active_slices,
        "retired_slices": retired_slices,
        "rotation_overdue": rotation_overdue,
        "publishable": False,
    }


def evaluate_exposure_ledger(ledger: Mapping[str, Any]) -> dict[str, Any]:
    """Classify each tested model's training cutoff against AgentCiv milestones."""
    if not isinstance(ledger, Mapping):
        raise ValueError("exposure ledger must be a JSON object")
    if ledger.get("format") != EXPOSURE_LEDGER_FORMAT:
        raise ValueError(f"format must be {EXPOSURE_LEDGER_FORMAT}")

    raw_milestones = ledger.get("corpus_milestones", [])
    if not isinstance(raw_milestones, list):
        raise ValueError("corpus_milestones must be a list")
    milestones: list[dict[str, Any]] = []
    for pos, item in enumerate(raw_milestones):
        if not isinstance(item, Mapping):
            raise ValueError(f"corpus_milestones[{pos}] must be an object")
        m_date = _parse_iso_date(item.get("date"), f"corpus_milestones[{pos}].date")
        label = _check_nonempty_str(
            item.get("label"), f"corpus_milestones[{pos}].label", max_len=120
        )
        commit = item.get("commit")
        if not isinstance(commit, str) or not COMMIT_RE.match(commit):
            raise ValueError(f"corpus_milestones[{pos}].commit must be a git hex SHA")
        corpus_hash = _check_sha256(
            item.get("served_corpus_sha256"),
            f"corpus_milestones[{pos}].served_corpus_sha256",
        )
        milestones.append(
            {
                "date": m_date,
                "date_str": m_date.isoformat(),
                "label": label,
                "commit": commit,
                "served_corpus_sha256": corpus_hash,
            }
        )
    milestones.sort(key=lambda m: (m["date"], m["label"]))

    raw_models = ledger.get("models")
    if not isinstance(raw_models, list) or not raw_models:
        raise ValueError("models must be a non-empty list")

    first_commit = dt.date.fromisoformat(FIRST_COMMIT_DATE)
    llms_date = dt.date.fromisoformat(LLMS_TXT_DATE)

    entries: list[dict[str, Any]] = []
    seen_ids: set[str] = set()
    for pos, item in enumerate(raw_models):
        if not isinstance(item, Mapping):
            raise ValueError(f"models[{pos}] must be an object")
        model_id = _check_nonempty_str(
            item.get("model_id"), f"models[{pos}].model_id", max_len=160
        )
        if model_id in seen_ids:
            raise ValueError(f"duplicate model_id: {model_id}")
        seen_ids.add(model_id)
        family = _check_nonempty_str(
            item.get("family"), f"models[{pos}].family", max_len=80
        )
        cutoff = _parse_iso_date(
            item.get("training_cutoff"), f"models[{pos}].training_cutoff"
        )
        before_first = cutoff < first_commit
        before_llms = cutoff < llms_date
        if before_first:
            window = "pre_repo"
        elif before_llms:
            window = "post_repo_pre_llms"
        else:
            window = "post_llms"
        exposed = [
            {
                "date": m["date_str"],
                "label": m["label"],
                "commit": m["commit"],
                "served_corpus_sha256": m["served_corpus_sha256"],
            }
            for m in milestones
            if m["date"] <= cutoff
        ]
        post_cutoff = [
            {
                "date": m["date_str"],
                "label": m["label"],
                "commit": m["commit"],
                "served_corpus_sha256": m["served_corpus_sha256"],
            }
            for m in milestones
            if m["date"] > cutoff
        ]
        entries.append(
            {
                "model_id": model_id,
                "family": family,
                "training_cutoff": cutoff.isoformat(),
                "before_first_commit": before_first,
                "before_llms_txt": before_llms,
                "exposure_window": window,
                "potentially_exposed_corpora": exposed,
                "post_cutoff_corpora": post_cutoff,
            }
        )

    return {
        "format": EXPOSURE_LEDGER_FORMAT,
        "first_commit_date": FIRST_COMMIT_DATE,
        "llms_txt_date": LLMS_TXT_DATE,
        "model_count": len(entries),
        "models": entries,
        "cutoff_note": "training_cutoff is a declared metadata date, not cryptographic proof of corpus inclusion",
    }


def _load_json_unique_keys(text: str) -> Any:
    def _no_dups(pairs: list[tuple[str, Any]]) -> dict[str, Any]:
        result: dict[str, Any] = {}
        for k, v in pairs:
            if k in result:
                raise ValueError(f"duplicate JSON key: {k!r}")
            result[k] = v
        return result

    def _reject_constant(token: str) -> Any:
        raise ValueError(f"non-finite JSON constant is not allowed: {token}")

    return json.loads(
        text, object_pairs_hook=_no_dups, parse_constant=_reject_constant
    )


def _read_bounded_text(path: Path, limit: int = MAX_MANIFEST_BYTES) -> str:
    if path.is_symlink() or not path.is_file():
        raise ValueError(f"input is missing or not a regular file: {path}")
    with path.open("rb") as handle:
        raw = handle.read(limit + 1)
    if len(raw) > limit:
        raise ValueError(f"input exceeds size limit ({limit} bytes)")
    return raw.decode("utf-8")


def main(argv: Sequence[str] | None = None) -> int:
    parser = argparse.ArgumentParser(
        description="Offline hash-committed marker, held-out manifest, and exposure-ledger helper (#430)."
    )
    sub = parser.add_subparsers(dest="command", required=True)
    p_marker = sub.add_parser(
        "check-marker-manifest",
        help="Validate a public marker commitment JSON (refuses secret fields).",
    )
    p_marker.add_argument("path", type=Path)

    p_heldout = sub.add_parser(
        "check-heldout-manifest",
        help="Validate a hash-only held-out manifest JSON.",
    )
    p_heldout.add_argument("path", type=Path)
    p_heldout.add_argument("--as-of", required=True, help="YYYY-MM-DD evaluation date")

    p_ledger = sub.add_parser(
        "check-exposure-ledger",
        help="Evaluate a model exposure ledger JSON against AgentCiv milestones.",
    )
    p_ledger.add_argument("path", type=Path)

    args = parser.parse_args(argv)
    raw = _load_json_unique_keys(_read_bounded_text(args.path))
    if args.command == "check-marker-manifest":
        result = check_public_marker_manifest(raw)
    elif args.command == "check-heldout-manifest":
        result = validate_heldout_manifest(raw, as_of=args.as_of)
    else:
        result = evaluate_exposure_ledger(raw)
    print(json.dumps(result, indent=2, sort_keys=True))
    if args.command == "check-heldout-manifest" and not result["valid"]:
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))
