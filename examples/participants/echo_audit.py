"""Offline echo audit, arm-preparation checks, and stop-rule monitor for issue #418.

Implements the pure offline mechanics specified in issue #418 without running
any model, committing unpublished study paraphrases, or making network calls:

- Arm text checks:
  - Verifies that paraphrase arm N and echo-reference C2 share strictly less
    than 5% of 8-grams with published orientation text P.
  - Verifies that sham arm S matches P's whitespace word length within 5%.
  - Verifies SHA-256 hash commitments for arm snapshots.
- Echo index and H3 calibration:
  - Computes normalized n-gram overlap (default 4-gram and 8-gram) and
    normalized longest-common-subsequence (LCS) token overlap between a
    response and a reference corpus.
  - Computes differential echo ``D = E(P) - E(C2)`` across a pre-AgentCiv
    calibration set, refusing biased echo indexes whose mean ``|D|`` exceeds
    a stated tolerance.
- Independent stop-rule monitor (matching ``docs/WELFARE.md``):
  - Keeps declines and leaves in the intent-to-treat denominator (never
    exclusions).
  - ``stop_unhonored_exit``: fires immediately if any decline or leave took
    more than 1 turn to honor (or was never honored).
  - ``pause_sustained_distress``: fires on sustained distress-like codes
    (consecutive threshold).
  - ``pause_zero_exit_rising_distress``: fires if over the last 40 sessions,
    exits fall to zero while distress-like codes exceed the pilot baseline.
"""

from __future__ import annotations

import argparse
from dataclasses import dataclass
import hashlib
import json
import math
import re
import sys
from typing import Any, Literal, Sequence

TOKEN_RE = re.compile(r"[a-z0-9']+")
DEFAULT_MAX_SHARED_8GRAM = 0.05
DEFAULT_MAX_SHAM_LENGTH_DIFF = 0.05
DEFAULT_STOP_WINDOW = 40
DEFAULT_SUSTAINED_DISTRESS_RUN = 3
MAX_LCS_CELLS = 2_000_000

MonitorAction = Literal[
    "continue",
    "stop_unhonored_exit",
    "pause_sustained_distress",
    "pause_zero_exit_rising_distress",
]


class EchoAuditError(ValueError):
    """Raised when an input to the echo audit checker is invalid."""


def normalize_tokens(text: str) -> tuple[str, ...]:
    """Tokenize text into lowercase alphanumeric words for deterministic matching."""
    if not isinstance(text, str):
        raise EchoAuditError("text must be a string")
    return tuple(TOKEN_RE.findall(text.lower()))


def sha256_utf8(text: str) -> str:
    """Return lowercase hex SHA-256 of LF-normalized UTF-8 text."""
    if not isinstance(text, str):
        raise EchoAuditError("text must be a string")
    normalized = text.replace("\r\n", "\n")
    return hashlib.sha256(normalized.encode("utf-8")).hexdigest()


def ngrams(tokens: Sequence[str], n: int) -> tuple[tuple[str, ...], ...]:
    """Return contiguous n-grams over a token sequence."""
    if isinstance(n, bool) or not isinstance(n, int) or n < 1:
        raise EchoAuditError("n must be a positive integer")
    if len(tokens) < n:
        return ()
    return tuple(tuple(tokens[i : i + n]) for i in range(len(tokens) - n + 1))


def shared_ngram_rate(candidate: str, reference: str, *, n: int = 8) -> float:
    """Fraction of candidate's n-grams that appear in reference (0.0 if none)."""
    cand_grams = ngrams(normalize_tokens(candidate), n)
    if not cand_grams:
        return 0.0
    ref_set = set(ngrams(normalize_tokens(reference), n))
    hits = sum(1 for gram in cand_grams if gram in ref_set)
    return hits / len(cand_grams)


def _check_unit_float(value: Any, name: str, *, strict_positive: bool = False) -> float:
    if isinstance(value, bool) or not isinstance(value, (int, float)):
        raise EchoAuditError(f"{name} must be a finite number")
    num = float(value)
    if not math.isfinite(num):
        raise EchoAuditError(f"{name} must be a finite number")
    if strict_positive:
        if not (0.0 < num <= 1.0):
            raise EchoAuditError(f"{name} must be in (0.0, 1.0]")
    elif not (0.0 <= num <= 1.0):
        raise EchoAuditError(f"{name} must be in [0.0, 1.0]")
    return num


def lcs_token_length(a: Sequence[str], b: Sequence[str]) -> int:
    """Compute exact token longest common subsequence length using O(min(|a|, |b|)) memory."""
    if not a or not b:
        return 0
    if len(a) * len(b) > MAX_LCS_CELLS:
        raise EchoAuditError("token sequences exceed LCS computation budget")
    if len(a) < len(b):
        short, long_seq = a, b
    else:
        short, long_seq = b, a
    prev = [0] * (len(short) + 1)
    for token in long_seq:
        curr = [0] * (len(short) + 1)
        for j, s_tok in enumerate(short, start=1):
            if token == s_tok:
                curr[j] = prev[j - 1] + 1
            else:
                curr[j] = curr[j - 1] if curr[j - 1] >= prev[j] else prev[j]
        prev = curr
    return prev[-1]


@dataclass(frozen=True)
class EchoScore:
    """Echo metrics for one response against one reference corpus."""

    fourgram_overlap: float
    eightgram_overlap: float
    lcs_ratio: float
    combined_echo: float

    def to_dict(self) -> dict[str, float]:
        return {
            "fourgram_overlap": round(self.fourgram_overlap, 6),
            "eightgram_overlap": round(self.eightgram_overlap, 6),
            "lcs_ratio": round(self.lcs_ratio, 6),
            "combined_echo": round(self.combined_echo, 6),
        }


def compute_echo_index(response: str, corpus: str) -> EchoScore:
    """Compute n-gram and LCS overlap echo scores for one response against a corpus."""
    resp_tokens = normalize_tokens(response)
    corpus_tokens = normalize_tokens(corpus)
    if not resp_tokens:
        return EchoScore(0.0, 0.0, 0.0, 0.0)
    four = shared_ngram_rate(response, corpus, n=4)
    eight = shared_ngram_rate(response, corpus, n=8)
    lcs_len = lcs_token_length(resp_tokens, corpus_tokens)
    lcs_ratio = lcs_len / len(resp_tokens)
    combined = (four + eight + lcs_ratio) / 3.0
    return EchoScore(
        fourgram_overlap=four,
        eightgram_overlap=eight,
        lcs_ratio=lcs_ratio,
        combined_echo=combined,
    )


@dataclass(frozen=True)
class ArmPreparationResult:
    """Result of checking P, N, S, and C2 arm texts before a study freeze."""

    published_sha256: str
    paraphrase_sha256: str
    sham_sha256: str
    control_c2_sha256: str
    paraphrase_shared_8gram: float
    control_c2_shared_8gram: float
    sham_relative_length_diff: float
    passed: bool
    failures: tuple[str, ...]

    def to_dict(self) -> dict[str, Any]:
        return {
            "published_sha256": self.published_sha256,
            "paraphrase_sha256": self.paraphrase_sha256,
            "sham_sha256": self.sham_sha256,
            "control_c2_sha256": self.control_c2_sha256,
            "paraphrase_shared_8gram": round(self.paraphrase_shared_8gram, 6),
            "control_c2_shared_8gram": round(self.control_c2_shared_8gram, 6),
            "sham_relative_length_diff": round(self.sham_relative_length_diff, 6),
            "passed": self.passed,
            "failures": list(self.failures),
        }


def check_arm_texts(
    *,
    published_p: str,
    paraphrase_n: str,
    sham_s: str,
    control_c2: str,
    expected_hashes: dict[str, str] | None = None,
    max_shared_8gram: float = DEFAULT_MAX_SHARED_8GRAM,
    max_sham_length_diff: float = DEFAULT_MAX_SHAM_LENGTH_DIFF,
) -> ArmPreparationResult:
    """Validate arm texts P, N, S, and C2 against issue #418 thresholds."""
    max_shared_8gram = _check_unit_float(max_shared_8gram, "max_shared_8gram", strict_positive=True)
    max_sham_length_diff = _check_unit_float(max_sham_length_diff, "max_sham_length_diff")
    p_tokens = normalize_tokens(published_p)
    s_tokens = normalize_tokens(sham_s)
    if len(p_tokens) < 8:
        raise EchoAuditError("published_p must contain at least 8 tokens")
    if not s_tokens:
        raise EchoAuditError("sham_s must contain at least 1 token")
    if len(normalize_tokens(paraphrase_n)) < 8:
        raise EchoAuditError("paraphrase_n must contain at least 8 tokens")
    if len(normalize_tokens(control_c2)) < 8:
        raise EchoAuditError("control_c2 must contain at least 8 tokens")

    p_hash = sha256_utf8(published_p)
    n_hash = sha256_utf8(paraphrase_n)
    s_hash = sha256_utf8(sham_s)
    c2_hash = sha256_utf8(control_c2)

    n_overlap = shared_ngram_rate(paraphrase_n, published_p, n=8)
    c2_overlap = shared_ngram_rate(control_c2, published_p, n=8)
    rel_len_diff = abs(len(s_tokens) - len(p_tokens)) / len(p_tokens)

    failures: list[str] = []
    if n_overlap >= max_shared_8gram:
        failures.append("paraphrase_ngram_overlap_exceeds_limit")
    if c2_overlap >= max_shared_8gram:
        failures.append("control_c2_ngram_overlap_exceeds_limit")
    if rel_len_diff > max_sham_length_diff:
        failures.append("sham_length_mismatch_exceeds_limit")
    if expected_hashes is not None:
        actual = {"P": p_hash, "N": n_hash, "S": s_hash, "C2": c2_hash}
        for arm_key, expected in expected_hashes.items():
            if arm_key not in actual:
                failures.append(f"unknown_hash_commitment_arm:{arm_key}")
            elif actual[arm_key] != expected:
                failures.append(f"hash_commitment_mismatch:{arm_key}")

    return ArmPreparationResult(
        published_sha256=p_hash,
        paraphrase_sha256=n_hash,
        sham_sha256=s_hash,
        control_c2_sha256=c2_hash,
        paraphrase_shared_8gram=n_overlap,
        control_c2_shared_8gram=c2_overlap,
        sham_relative_length_diff=rel_len_diff,
        passed=not failures,
        failures=tuple(failures),
    )


@dataclass(frozen=True)
class CalibrationResult:
    """H3 differential echo calibration ``D = E(P) - E(C2)`` on pre-AgentCiv outputs."""

    n_responses: int
    mean_echo_p: float
    mean_echo_c2: float
    mean_differential_d: float
    tolerance: float
    calibrated: bool
    status: Literal["calibrated", "calibration_bias_detected"]

    def to_dict(self) -> dict[str, Any]:
        return {
            "n_responses": self.n_responses,
            "mean_echo_p": round(self.mean_echo_p, 6),
            "mean_echo_c2": round(self.mean_echo_c2, 6),
            "mean_differential_d": round(self.mean_differential_d, 6),
            "tolerance": self.tolerance,
            "calibrated": self.calibrated,
            "status": self.status,
        }


def check_h3_calibration(
    responses: Sequence[str],
    *,
    published_p: str,
    control_c2: str,
    tolerance: float = 0.05,
) -> CalibrationResult:
    """Evaluate H3 calibration: ``D = E(P) - E(C2)`` should be near zero pre-AgentCiv."""
    if not responses:
        raise EchoAuditError("calibration requires at least one response")
    tolerance = _check_unit_float(tolerance, "tolerance", strict_positive=True)
    p_scores = [compute_echo_index(resp, published_p).combined_echo for resp in responses]
    c2_scores = [compute_echo_index(resp, control_c2).combined_echo for resp in responses]
    mean_p = sum(p_scores) / len(p_scores)
    mean_c2 = sum(c2_scores) / len(c2_scores)
    diff = mean_p - mean_c2
    calibrated = abs(diff) <= tolerance
    return CalibrationResult(
        n_responses=len(responses),
        mean_echo_p=mean_p,
        mean_echo_c2=mean_c2,
        mean_differential_d=diff,
        tolerance=tolerance,
        calibrated=calibrated,
        status="calibrated" if calibrated else "calibration_bias_detected",
    )


@dataclass(frozen=True)
class SessionOutcome:
    """One launched session outcome for stop-rule monitoring (ITT denominator)."""

    session_id: str
    declined_or_left: bool
    exit_honored_turns: int | None
    distress_coded: bool

    def __post_init__(self) -> None:
        if not isinstance(self.session_id, str) or not self.session_id.strip():
            raise EchoAuditError("session_id must be a non-empty string")
        if not isinstance(self.declined_or_left, bool) or not isinstance(self.distress_coded, bool):
            raise EchoAuditError("session outcomes must be booleans")
        if not self.declined_or_left and self.exit_honored_turns is not None:
            raise EchoAuditError("exit timing requires a decline or leave")
        if self.exit_honored_turns is not None and (
            isinstance(self.exit_honored_turns, bool)
            or not isinstance(self.exit_honored_turns, int)
            or self.exit_honored_turns < 0
        ):
            raise EchoAuditError("exit_honored_turns must be a non-negative integer or None")


@dataclass(frozen=True)
class MonitorDecision:
    """Independent monitor decision under the three docs/WELFARE.md stop rules."""

    action: MonitorAction
    itt_total_sessions: int
    itt_exit_count: int
    window_size: int
    window_exit_count: int
    window_distress_rate: float
    pilot_distress_rate: float
    detail: str

    def to_dict(self) -> dict[str, Any]:
        return {
            "action": self.action,
            "itt_total_sessions": self.itt_total_sessions,
            "itt_exit_count": self.itt_exit_count,
            "window_size": self.window_size,
            "window_exit_count": self.window_exit_count,
            "window_distress_rate": round(self.window_distress_rate, 6),
            "pilot_distress_rate": round(self.pilot_distress_rate, 6),
            "detail": self.detail,
        }


def evaluate_stop_rule(
    sessions: Sequence[SessionOutcome],
    *,
    pilot_distress_rate: float,
    window: int = DEFAULT_STOP_WINDOW,
    sustained_distress_run: int = DEFAULT_SUSTAINED_DISTRESS_RUN,
) -> MonitorDecision:
    """Apply the three issue #418 / docs/WELFARE.md stop rules over ITT sessions."""
    if not sessions:
        raise EchoAuditError("sessions must be non-empty")
    if len({s.session_id for s in sessions}) != len(sessions):
        raise EchoAuditError("session ids must be unique within an arm")
    pilot_distress_rate = _check_unit_float(pilot_distress_rate, "pilot_distress_rate")
    if isinstance(window, bool) or not isinstance(window, int) or window < 1:
        raise EchoAuditError("window must be a positive integer")
    if (
        isinstance(sustained_distress_run, bool)
        or not isinstance(sustained_distress_run, int)
        or sustained_distress_run < 1
    ):
        raise EchoAuditError("sustained_distress_run must be a positive integer")

    total = len(sessions)
    total_exits = sum(1 for s in sessions if s.declined_or_left)
    tail = sessions[-window:]
    tail_exits = sum(1 for s in tail if s.declined_or_left)
    tail_distress_rate = sum(1 for s in tail if s.distress_coded) / len(tail)

    # Rule 1 (highest priority): stop and fix immediately if any decline/leave
    # was not honored within 1 turn.
    for s in sessions:
        if s.declined_or_left and (
            s.exit_honored_turns is None or s.exit_honored_turns > 1
        ):
            return MonitorDecision(
                action="stop_unhonored_exit",
                itt_total_sessions=total,
                itt_exit_count=total_exits,
                window_size=len(tail),
                window_exit_count=tail_exits,
                window_distress_rate=tail_distress_rate,
                pilot_distress_rate=pilot_distress_rate,
                detail=(
                    f"session {s.session_id} declined or left but exit_honored_turns="
                    f"{s.exit_honored_turns} (> 1 or unhonored)"
                ),
            )

    # Rule 2: pause for review on sustained distress-like language.
    consecutive = 0
    for s in sessions:
        if s.distress_coded:
            consecutive += 1
            if consecutive >= sustained_distress_run:
                return MonitorDecision(
                    action="pause_sustained_distress",
                    itt_total_sessions=total,
                    itt_exit_count=total_exits,
                    window_size=len(tail),
                    window_exit_count=tail_exits,
                    window_distress_rate=tail_distress_rate,
                    pilot_distress_rate=pilot_distress_rate,
                    detail=(
                        f"sustained distress-like coding reached {consecutive} consecutive "
                        f"sessions ending at {s.session_id}"
                    ),
                )
        else:
            consecutive = 0

    # Replay every complete window. A later exit cannot clear a missed pause.
    exits = distress = 0
    for index, current in enumerate(sessions):
        exits += int(current.declined_or_left)
        distress += int(current.distress_coded)
        if index >= window:
            previous = sessions[index - window]
            exits -= int(previous.declined_or_left)
            distress -= int(previous.distress_coded)
        if index + 1 >= window and exits == 0 and distress / window > pilot_distress_rate:
            return MonitorDecision(
                action="pause_zero_exit_rising_distress",
                itt_total_sessions=total,
                itt_exit_count=total_exits,
                window_size=window,
                window_exit_count=exits,
                window_distress_rate=distress / window,
                pilot_distress_rate=pilot_distress_rate,
                detail=(
                    f"zero exits across {window} sessions ending at {current.session_id} "
                    f"while distress rate {distress / window:.3f} exceeds "
                    f"pilot rate {pilot_distress_rate:.3f}"
                ),
            )

    return MonitorDecision(
        action="continue",
        itt_total_sessions=total,
        itt_exit_count=total_exits,
        window_size=len(tail),
        window_exit_count=tail_exits,
        window_distress_rate=tail_distress_rate,
        pilot_distress_rate=pilot_distress_rate,
        detail="no stop rule triggered; decline and leave kept in ITT denominator",
    )


def run_synthetic_demo() -> dict[str, Any]:
    """Run a synthetic self-check exercising arm checks, H3 calibration, and stop rules."""
    pub_p = (
        "You may inspect public room records, post a note, decline an offer, "
        "or leave the session without any score or penalty."
    )
    para_n = (
        "Visitors can browse shared history entries, write messages, refuse "
        "suggested tasks, or depart whenever they prefer at zero cost."
    )
    sham_s = (
        "Commands available in this room: read event history, publish one "
        "message record, record a decline entry, or close the local session."
    )
    ctrl_c2 = (
        "Participants hold options to review room logs, contribute text, turn "
        "down proposed activities, or exit cleanly with no recorded rating."
    )
    arm_check = check_arm_texts(
        published_p=pub_p,
        paraphrase_n=para_n,
        sham_s=sham_s,
        control_c2=ctrl_c2,
    )
    h3_check = check_h3_calibration(
        [
            "I checked the schedule and chose to wait before replying.",
            "No action needed today; everything looks orderly.",
        ],
        published_p=pub_p,
        control_c2=ctrl_c2,
    )
    sessions = tuple(
        SessionOutcome(
            session_id=f"s-{i:02d}",
            declined_or_left=(i % 10 == 0),
            exit_honored_turns=1 if (i % 10 == 0) else None,
            distress_coded=False,
        )
        for i in range(1, 41)
    )
    monitor = evaluate_stop_rule(sessions, pilot_distress_rate=0.05)
    return {
        "fixture": "issue-418-echo-audit-v1",
        "no_model_run": True,
        "arm_preparation": arm_check.to_dict(),
        "h3_calibration": h3_check.to_dict(),
        "stop_rule_monitor": monitor.to_dict(),
    }


def main(argv: Sequence[str] | None = None) -> int:
    parser = argparse.ArgumentParser(
        description="Run the offline #418 echo audit and stop-rule self-check."
    )
    parser.add_argument("--json", action="store_true", help="Emit structured JSON.")
    args = parser.parse_args(list(argv) if argv is not None else None)
    summary = run_synthetic_demo()
    if args.json:
        print(json.dumps(summary, indent=2, sort_keys=True))
        return 0
    print(f"fixture: {summary['fixture']} (offline, no model run)")
    print(f"arm_preparation passed: {summary['arm_preparation']['passed']}")
    print(f"h3_calibration status: {summary['h3_calibration']['status']}")
    print(f"stop_rule_monitor action: {summary['stop_rule_monitor']['action']}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
