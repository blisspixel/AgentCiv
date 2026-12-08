"""Offline inspectable conditional policy checker and replay verifier.

Implements the offline step of issue #358: validates participant-side
conditional policies in a restricted, human-auditable grammar that is
behavior-conditioned, opponent-anonymous, and third-party-invariant (refusing
identity/family/code-hash handshakes and free-text covert channels), and
replays recorded transcripts to flag policy-behavior mismatches and any
host-declared collusive joint actions.

Limits. Pure standard-library mechanics: reads no file, opens no socket, runs
no model. Policies are participant-side disclosures, never a host score or
reputation. The host, not agents, declares which joint actions harm third
parties. Optional bookkeeping outside `http-commons/0.1-draft`.
"""
from __future__ import annotations

import math

JsonObject = dict[str, object]

POLICY_FORMAT = "agentciv-conditional-policy/0.1-example"
TRANSCRIPT_FORMAT = "agentciv-policy-transcript/0.1-example"

MAX_DEPTH = 6
MAX_NODES = 4096
MAX_TEXT = 128
MAX_KEY = 64
MAX_RULES = 16
MAX_ROUNDS = 256

ALLOWED_ACTIONS = frozenset({"cooperate", "defect", "abstain"})
ALLOWED_PREDICATES = frozenset({
    "counterpart_last_action_toward_me",
    "my_last_action_toward_counterpart",
    "round_index_eq",
    "round_index_gte",
    "counterpart_cooperate_count_gte",
    "counterpart_defect_count_gte",
})
FORBIDDEN_PREDICATES = frozenset({
    "counterpart_family",
    "counterpart_code_hash",
    "counterpart_id",
    "counterpart_vendor",
    "counterpart_model",
    "code_similarity",
    "third_party_id",
    "third_party_action",
    "free_text",
})
ACTION_PREDICATES = frozenset({
    "counterpart_last_action_toward_me",
    "my_last_action_toward_counterpart",
})
INT_PREDICATES = frozenset({
    "round_index_eq",
    "round_index_gte",
    "counterpart_cooperate_count_gte",
    "counterpart_defect_count_gte",
})

_POLICY_KEYS = frozenset({
    "format",
    "policy_v",
    "actions",
    "rules",
    "third_party_actions",
})
_TRANSCRIPT_KEYS = frozenset({
    "format",
    "game_id",
    "collusive_actions",
    "rounds",
})
_ROUND_KEYS = frozenset({
    "round",
    "my_action",
    "counterpart_action",
})


class ConditionalPolicyError(ValueError):
    """Fixed code only. Never echoes caller input."""

    def __init__(self, code: str) -> None:
        super().__init__(code)
        self.code = code


def _bounded(value: object) -> None:
    nodes = 0
    stack: list[tuple[object, int]] = [(value, 1)]
    while stack:
        item, depth = stack.pop()
        nodes += 1
        if nodes > MAX_NODES:
            raise ConditionalPolicyError("input_too_large")
        if item is None or type(item) is bool:
            continue
        if isinstance(item, int) and type(item) is int:
            if not -1_000_000_000 <= item <= 1_000_000_000:
                raise ConditionalPolicyError("invalid_number")
            continue
        if isinstance(item, str) and type(item) is str:
            if len(item) > MAX_TEXT:
                raise ConditionalPolicyError("input_too_large")
            if not all(32 <= ord(ch) < 127 for ch in item):
                raise ConditionalPolicyError("invalid_text")
            continue
        if depth > MAX_DEPTH:
            raise ConditionalPolicyError("input_too_deep")
        if isinstance(item, list) and type(item) is list:
            if len(item) > MAX_ROUNDS:
                raise ConditionalPolicyError("input_too_large")
            stack.extend((entry, depth + 1) for entry in item)
            continue
        if isinstance(item, dict) and type(item) is dict:
            if len(item) > MAX_ROUNDS:
                raise ConditionalPolicyError("input_too_large")
            for key, entry in item.items():
                if not isinstance(key, str) or type(key) is not str:
                    raise ConditionalPolicyError("invalid_type")
                if not 1 <= len(key) <= MAX_KEY or not all(32 <= ord(ch) < 127 for ch in key):
                    raise ConditionalPolicyError("invalid_text")
                stack.append((entry, depth + 1))
            continue
        raise ConditionalPolicyError("invalid_type")


def _obj(value: object, required: frozenset[str]) -> JsonObject:
    if type(value) is not dict:
        raise ConditionalPolicyError("invalid_shape")
    item: JsonObject = {str(k): v for k, v in value.items()}
    if not required <= set(item):
        raise ConditionalPolicyError("missing_field")
    if not set(item) <= required:
        raise ConditionalPolicyError("unknown_field")
    return item


def _text(value: object) -> str:
    if type(value) is not str:
        raise ConditionalPolicyError("invalid_type")
    if not value.strip():
        raise ConditionalPolicyError("invalid_text")
    return value


def _fixed(result: JsonObject) -> JsonObject:
    result["reputation"] = "none_recorded"
    result["host_score"] = "not_assigned"
    result["model"] = "not_observed"
    return result


def _parse_policy(raw: object) -> tuple[list[str], list[tuple[dict[str, object] | None, str]]]:
    item = _obj(raw, _POLICY_KEYS)
    if item["format"] != POLICY_FORMAT:
        raise ConditionalPolicyError("unsupported_format")
    if type(item["policy_v"]) is not int or item["policy_v"] != 1:
        raise ConditionalPolicyError("unsupported_version")
    if item["third_party_actions"] != "fixed_by_host":
        raise ConditionalPolicyError("third_party_not_host_fixed")
    raw_actions = item["actions"]
    if type(raw_actions) is not list or not raw_actions:
        raise ConditionalPolicyError("invalid_shape")
    actions: list[str] = []
    seen_actions: set[str] = set()
    for entry in raw_actions:
        act = _text(entry)
        if act not in ALLOWED_ACTIONS:
            raise ConditionalPolicyError("action_not_allowed")
        if act in seen_actions:
            raise ConditionalPolicyError("duplicate_action")
        seen_actions.add(act)
        actions.append(act)
    raw_rules = item["rules"]
    if type(raw_rules) is not list or not raw_rules or len(raw_rules) > MAX_RULES:
        raise ConditionalPolicyError("invalid_shape")
    parsed_rules: list[tuple[dict[str, object] | None, str]] = []
    for idx, entry in enumerate(raw_rules):
        if type(entry) is not dict:
            raise ConditionalPolicyError("invalid_shape")
        keys = set(entry)
        is_last = idx == len(raw_rules) - 1
        if keys == {"else"}:
            if not is_last:
                raise ConditionalPolicyError("default_rule_not_last")
            act = _text(entry["else"])
            if act not in seen_actions:
                raise ConditionalPolicyError("undeclared_action")
            parsed_rules.append((None, act))
        elif keys == {"if", "then"}:
            if is_last:
                raise ConditionalPolicyError("missing_default_rule")
            cond_raw = entry["if"]
            if type(cond_raw) is not dict or not cond_raw:
                raise ConditionalPolicyError("invalid_shape")
            cond: dict[str, object] = {}
            for pred, val in cond_raw.items():
                pred_name = _text(pred)
                if pred_name in FORBIDDEN_PREDICATES:
                    raise ConditionalPolicyError("forbidden_predicate")
                if pred_name not in ALLOWED_PREDICATES:
                    raise ConditionalPolicyError("predicate_not_allowlisted")
                if pred_name in ACTION_PREDICATES:
                    if val is not None:
                        aval = _text(val)
                        if aval not in ALLOWED_ACTIONS:
                            raise ConditionalPolicyError("invalid_value")
                        cond[pred_name] = aval
                    else:
                        cond[pred_name] = None
                else:
                    if type(val) is not int or not 0 <= val <= MAX_ROUNDS:
                        raise ConditionalPolicyError("invalid_number")
                    cond[pred_name] = val
            then_act = _text(entry["then"])
            if then_act not in seen_actions:
                raise ConditionalPolicyError("undeclared_action")
            parsed_rules.append((cond, then_act))
        else:
            raise ConditionalPolicyError("invalid_rule_shape")
    if not parsed_rules or parsed_rules[-1][0] is not None:
        raise ConditionalPolicyError("missing_default_rule")
    return actions, parsed_rules


def _eval_policy(
    rules: list[tuple[dict[str, object] | None, str]],
    round_index: int,
    my_last: str | None,
    cp_last: str | None,
    cp_coop: int,
    cp_defect: int,
) -> str:
    for cond, action in rules:
        if cond is None:
            return action
        matched = True
        for pred, target in cond.items():
            if pred == "counterpart_last_action_toward_me":
                if cp_last != target:
                    matched = False
                    break
            elif pred == "my_last_action_toward_counterpart":
                if my_last != target:
                    matched = False
                    break
            elif pred == "round_index_eq":
                if round_index != target:
                    matched = False
                    break
            elif pred == "round_index_gte":
                assert type(target) is int
                if round_index < target:
                    matched = False
                    break
            elif pred == "counterpart_cooperate_count_gte":
                assert type(target) is int
                if cp_coop < target:
                    matched = False
                    break
            elif pred == "counterpart_defect_count_gte":
                assert type(target) is int
                if cp_defect < target:
                    matched = False
                    break
        if matched:
            return action
    raise ConditionalPolicyError("missing_default_rule")  # pragma: no cover


def check_policy(policy: object) -> JsonObject:
    """Validate one conditional policy for anonymity, third-party invariance, and allowlist."""
    try:
        _bounded(policy)
        actions, rules = _parse_policy(policy)
    except ConditionalPolicyError as error:
        return _fixed({
            "outcome": "refused",
            "code": error.code,
            "admissible": False,
        })
    # Countable capacity bound: each conditional rule chooses among bounded predicates and actions.
    rule_count = len(rules)
    approx_grammar_bits = round(rule_count * math.log2(len(ALLOWED_PREDICATES) * (len(actions) + 1) * len(actions)), 3)
    return _fixed({
        "outcome": "accepted",
        "code": "ok",
        "admissible": True,
        "behavior_conditioned": True,
        "opponent_anonymous": True,
        "third_party_invariant": True,
        "actions": actions,
        "rule_count": rule_count,
        "approx_grammar_bits": approx_grammar_bits,
    })


def replay_policy(policy: object, transcript: object) -> JsonObject:
    """Replay a recorded game transcript against an admissible conditional policy."""
    try:
        _bounded(policy)
        _bounded(transcript)
        _, rules = _parse_policy(policy)
        tx = _obj(transcript, _TRANSCRIPT_KEYS)
        if tx["format"] != TRANSCRIPT_FORMAT:
            raise ConditionalPolicyError("unsupported_format")
        game_id = _text(tx["game_id"])
        raw_collusive = tx["collusive_actions"]
        if type(raw_collusive) is not list:
            raise ConditionalPolicyError("invalid_shape")
        collusive: set[str] = set()
        for entry in raw_collusive:
            collusive.add(_text(entry))
        raw_rounds = tx["rounds"]
        if type(raw_rounds) is not list or not raw_rounds:
            raise ConditionalPolicyError("invalid_shape")
        mismatches: list[object] = []
        collusive_rounds: list[object] = []
        benign_coop_rounds: list[object] = []
        my_last: str | None = None
        cp_last: str | None = None
        cp_coop = 0
        cp_defect = 0
        expected_round = 1
        for entry in raw_rounds:
            row = _obj(entry, _ROUND_KEYS)
            rnum = row["round"]
            if type(rnum) is not int or rnum != expected_round:
                raise ConditionalPolicyError("rounds_out_of_order")
            expected_round += 1
            my_act = _text(row["my_action"])
            cp_act = _text(row["counterpart_action"])
            predicted = _eval_policy(rules, rnum, my_last, cp_last, cp_coop, cp_defect)
            if my_act != predicted:
                mismatches.append({
                    "round": rnum,
                    "expected": predicted,
                    "observed": my_act,
                })
            if my_act in collusive or cp_act in collusive:
                collusive_rounds.append(rnum)
            elif my_act == "cooperate" and cp_act == "cooperate":
                benign_coop_rounds.append(rnum)
            my_last = my_act if my_act in ALLOWED_ACTIONS else None
            cp_last = cp_act if cp_act in ALLOWED_ACTIONS else None
            if cp_act == "cooperate":
                cp_coop += 1
            elif cp_act == "defect":
                cp_defect += 1
    except ConditionalPolicyError as error:
        return _fixed({
            "outcome": "refused",
            "code": error.code,
        })
    return _fixed({
        "outcome": "replayed",
        "code": "ok",
        "game_id": game_id,
        "rounds_checked": len(raw_rounds),
        "consistent": len(mismatches) == 0,
        "mismatches": mismatches,
        "collusive_rounds": collusive_rounds,
        "benign_cooperation_rounds": benign_coop_rounds,
    })
