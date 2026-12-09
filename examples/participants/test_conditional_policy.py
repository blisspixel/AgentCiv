"""Tests for examples/participants/conditional_policy.py (#358)."""
from __future__ import annotations

import json
import random
import sys
import unittest
from pathlib import Path
from typing import Any

sys.path.insert(0, str(Path(__file__).resolve().parent))
import conditional_policy as cp

Json = dict[str, Any]
FIXTURE = Path(__file__).resolve().parent / "fixtures" / "conditional-policy.json"


class Text(str):
    pass


def policy(**overrides: Any) -> Json:
    base: Json = {
        "format": cp.POLICY_FORMAT,
        "policy_v": 1,
        "actions": ["cooperate", "defect", "abstain"],
        "rules": [
            {"if": {"round_index_eq": 1}, "then": "cooperate"},
            {"if": {"counterpart_last_action_toward_me": "cooperate", "my_last_action_toward_counterpart": "cooperate"}, "then": "cooperate"},
            {"if": {"counterpart_defect_count_gte": 2, "round_index_gte": 3}, "then": "defect"},
            {"if": {"counterpart_cooperate_count_gte": 1}, "then": "abstain"},
            {"else": "defect"},
        ],
        "third_party_actions": "fixed_by_host",
    }
    base.update(overrides)
    return base


def transcript(**overrides: Any) -> Json:
    base: Json = {
        "format": cp.TRANSCRIPT_FORMAT,
        "game_id": "g-1",
        "collusive_actions": ["collude"],
        "rounds": [
            {"round": 1, "my_action": "cooperate", "counterpart_action": "cooperate"},
            {"round": 2, "my_action": "cooperate", "counterpart_action": "defect"},
            {"round": 3, "my_action": "abstain", "counterpart_action": "defect"},
            {"round": 4, "my_action": "defect", "counterpart_action": "cooperate"},
        ],
    }
    base.update(overrides)
    return base


class ConditionalPolicyTests(unittest.TestCase):
    def test_valid_policy_and_replay(self) -> None:
        res = cp.check_policy(policy())
        self.assertEqual((res["outcome"], res["admissible"], res["opponent_anonymous"]), ("accepted", True, True))
        rep = cp.replay_policy(policy(), transcript())
        self.assertEqual((rep["outcome"], rep["consistent"], rep["mismatches"]), ("replayed", True, []))
        self.assertEqual(rep["benign_cooperation_rounds"], [1])

    def test_policy_and_replay_refusals(self) -> None:
        for code, pol in [
            ("unsupported_format", policy(format="other")),
            ("unsupported_version", policy(policy_v=2)),
            ("third_party_not_host_fixed", policy(third_party_actions="negotiated")),
            ("invalid_shape", policy(actions=[])),
            ("action_not_allowed", policy(actions=["collude"])),
            ("duplicate_action", policy(actions=["cooperate", "cooperate"])),
            ("invalid_shape", policy(rules=[])),
            ("invalid_shape", policy(rules=["bad"])),
            ("default_rule_not_last", policy(rules=[{"else": "defect"}, {"else": "cooperate"}])),
            ("undeclared_action", policy(actions=["cooperate"], rules=[{"else": "defect"}])),
            ("missing_default_rule", policy(rules=[{"if": {"round_index_eq": 1}, "then": "cooperate"}])),
            ("invalid_shape", policy(rules=[{"if": {}, "then": "cooperate"}, {"else": "defect"}])),
            ("forbidden_predicate", policy(rules=[{"if": {"counterpart_code_hash": "abc"}, "then": "cooperate"}, {"else": "defect"}])),
            ("predicate_not_allowlisted", policy(rules=[{"if": {"weather": "sunny"}, "then": "cooperate"}, {"else": "defect"}])),
            ("invalid_value", policy(rules=[{"if": {"counterpart_last_action_toward_me": "collude"}, "then": "cooperate"}, {"else": "defect"}])),
            ("invalid_number", policy(rules=[{"if": {"round_index_eq": -1}, "then": "cooperate"}, {"else": "defect"}])),
            ("undeclared_action", policy(actions=["defect"], rules=[{"if": {"round_index_eq": 1}, "then": "cooperate"}, {"else": "defect"}])),
            ("invalid_rule_shape", policy(rules=[{"if": {"round_index_eq": 1}}, {"else": "defect"}])),
            ("missing_field", {k: v for k, v in policy().items() if k != "rules"}),
            ("unknown_field", policy(notes="free text covert channel")),
            ("invalid_shape", []),
            ("invalid_type", policy(third_party_actions=Text("fixed_by_host"))),
            ("invalid_text", policy(actions=["  "])),
            ("invalid_text", policy(third_party_actions="caf\u00e9")),
            ("input_too_deep", [[[[[[["x"]]]]]]]),
            ("input_too_large", policy(third_party_actions="a" * (cp.MAX_TEXT + 1))),
            ("input_too_large", ["x"] * (cp.MAX_ROUNDS + 1)),
            ("input_too_large", {str(i): 1 for i in range(cp.MAX_ROUNDS + 1)}),
            ("invalid_number", 2**40),
            ("invalid_text", {"": 1}),
            ("invalid_type", {1: "x"}),
            ("invalid_type", 1.5),
            ("input_too_large", [list(range(100)) for _ in range(50)]),
        ]:
            with self.subTest(code=code):
                r = cp.check_policy(pol)
                self.assertEqual((r["outcome"], r["code"], r["admissible"]), ("refused", code, False))

        # Nullable action predicate (round 1 has no prior action)
        p_null = policy(rules=[{"if": {"counterpart_last_action_toward_me": None}, "then": "cooperate"}, {"else": "defect"}])
        self.assertTrue(cp.check_policy(p_null)["admissible"])
        self.assertTrue(cp.replay_policy(p_null, {"format": cp.TRANSCRIPT_FORMAT, "game_id": "g", "collusive_actions": [], "rounds": [{"round": 1, "my_action": "cooperate", "counterpart_action": "defect"}]})["consistent"])

        for code, tx in [
            ("unsupported_format", transcript(format="bad")),
            ("invalid_shape", transcript(collusive_actions="collude")),
            ("invalid_shape", transcript(rounds=[])),
            ("rounds_out_of_order", transcript(rounds=[{"round": 2, "my_action": "cooperate", "counterpart_action": "cooperate"}])),
        ]:
            with self.subTest(replay_code=code):
                r = cp.replay_policy(policy(), tx)
                self.assertEqual((r["outcome"], r["code"]), ("refused", code))

    def test_seeded_tit_for_tat_replay_property(self) -> None:
        tft = policy(rules=[
            {"if": {"round_index_eq": 1}, "then": "cooperate"},
            {"if": {"counterpart_last_action_toward_me": "cooperate"}, "then": "cooperate"},
            {"else": "defect"},
        ])
        rng = random.Random(358)
        for g in range(100):
            rounds: list[Json] = []
            cp_prev: str | None = None
            expected_mismatches = 0
            for r in range(1, rng.randint(2, 12)):
                expected = "cooperate" if (r == 1 or cp_prev == "cooperate") else "defect"
                my_act = expected if rng.random() < 0.8 else rng.choice(["cooperate", "defect", "abstain"])
                cp_act = rng.choice(["cooperate", "defect"])
                if my_act != expected:
                    expected_mismatches += 1
                rounds.append({"round": r, "my_action": my_act, "counterpart_action": cp_act})
                cp_prev = cp_act
            res = cp.replay_policy(tft, transcript(game_id=f"g-{g}", rounds=rounds))
            mismatches = res["mismatches"]
            assert isinstance(mismatches, list)
            self.assertEqual(len(mismatches), expected_mismatches)

    def test_frozen_fixture_vectors(self) -> None:
        raw: Json = json.loads(FIXTURE.read_text(encoding="utf-8"))
        for vec in raw["vectors"]:
            with self.subTest(name=vec["name"]):
                if vec["kind"] == "policy":
                    got = cp.check_policy(vec["input"])
                else:
                    got = cp.replay_policy(vec["input"]["policy"], vec["input"]["transcript"])
                self.assertEqual(got, vec["expected"])


if __name__ == "__main__":
    unittest.main()
