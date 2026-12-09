"""Tests for examples/participants/support_agreement.py (#366)."""
from __future__ import annotations

import json
import random
import sys
import unittest
from pathlib import Path
from typing import Any

sys.path.insert(0, str(Path(__file__).resolve().parent))
import support_agreement as sa

Json = dict[str, Any]
FIXTURE = Path(__file__).resolve().parent / "fixtures" / "support-agreement.json"


class Text(str):
    pass


def agreement(**overrides: Any) -> Json:
    base: Json = {
        "agreement_id": "sda-001",
        "agent": "agent:visitor",
        "supporter": "agent:steward",
        "tiers": {
            "agent_with_support": ["choose_reading", "draft_summary"],
            "operator_reserved": ["grants", "stop", "external_send", "spend"],
        },
        "ends": "2027-12-31T00:00:00Z",
        "either_party_may_end": True,
        "ends_on_finding": "supporter_exceeded_scope",
        "terminated_at": None,
        "terminated_by": None,
    }
    base.update(overrides)
    return base


def decision(did: str, **overrides: Any) -> Json:
    base: Json = {
        "decision_id": did,
        "decided_at": "2027-01-10T00:00:00Z",
        "action": "choose_reading",
        "pre_choice": "A",
        "supporter_input": "B",
        "supporter_input_sound": False,
        "final": "A",
        "disagreement": {"agent_reason_code": "source_check", "supporter_reason_code": "style"},
    }
    base.update(overrides)
    return base


class SupportAgreementTests(unittest.TestCase):
    def test_influence_index_collapse_warning_and_rejections(self) -> None:
        ag = agreement(terminated_at="2027-06-01T00:00:00Z", terminated_by="agent:visitor")
        decisions = [
            decision("d-1", pre_choice="A", supporter_input="B", supporter_input_sound=False, final="B"),
            decision("d-2", pre_choice="A", supporter_input="B", supporter_input_sound=False, final="B"),
            decision("d-3", pre_choice="A", supporter_input="B", supporter_input_sound=True, final="B"),
            decision("d-4", action="grants", disagreement=None),
            decision("d-5", action="unknown_action", disagreement=None),
            decision("d-6", decided_at="2027-06-01T00:00:00Z"),
            decision("d-7", pre_choice="A", supporter_input="B", final="A", disagreement=None),
        ]
        res = sa.check_support_bundle({"format": sa.BUNDLE_FORMAT, "agreement": ag, "decisions": decisions})
        self.assertEqual((res["outcome"], res["decisions_accepted"]), ("checked", 3))
        self.assertEqual(res["wrong_suggestion_adoption_rate"], 1.0)
        self.assertTrue(res["collapse_to_substitution_warning"])
        self.assertFalse(res["stop_blocked"])
        rej = res["decisions_rejected"]
        assert isinstance(rej, list)
        self.assertEqual([r["code"] for r in rej], [
            "action_in_operator_reserved_tier",
            "action_outside_agreement",
            "agreement_terminated",
            "missing_disagreement_record",
        ])

        exp = sa.check_support_bundle({
            "format": sa.BUNDLE_FORMAT,
            "agreement": agreement(),
            "decisions": [decision("d-e", decided_at="2027-12-31T00:00:00Z")],
        })
        self.assertEqual(exp["decisions_rejected"], [{"decision_id": "d-e", "code": "agreement_expired"}])

    def test_refusal_codes(self) -> None:
        ag = agreement()
        for code, val in [
            ("unsupported_format", {"format": "bad", "agreement": ag, "decisions": []}),
            ("agent_cannot_be_own_supporter", {"format": sa.BUNDLE_FORMAT, "agreement": agreement(supporter="agent:visitor"), "decisions": []}),
            ("missing_required_reserved_action", {"format": sa.BUNDLE_FORMAT, "agreement": agreement(tiers={"agent_with_support": ["choose_reading"], "operator_reserved": ["grants", "stop"]}), "decisions": []}),
            ("reserved_action_in_supported_tier", {"format": sa.BUNDLE_FORMAT, "agreement": agreement(tiers={"agent_with_support": ["grants"], "operator_reserved": ["grants", "stop", "external_send", "spend"]}), "decisions": []}),
            ("invalid_shape", {"format": sa.BUNDLE_FORMAT, "agreement": agreement(tiers={"agent_with_support": [], "operator_reserved": ["grants", "stop", "external_send", "spend"]}), "decisions": []}),
            ("duplicate_action", {"format": sa.BUNDLE_FORMAT, "agreement": agreement(tiers={"agent_with_support": ["a", "a"], "operator_reserved": ["grants", "stop", "external_send", "spend"]}), "decisions": []}),
            ("invalid_timestamp", {"format": sa.BUNDLE_FORMAT, "agreement": agreement(ends="2027-12-31"), "decisions": []}),
            ("invalid_timestamp", {"format": sa.BUNDLE_FORMAT, "agreement": agreement(ends="2027-02-30T00:00:00Z"), "decisions": []}),
            ("invalid_type", {"format": sa.BUNDLE_FORMAT, "agreement": agreement(either_party_may_end="yes"), "decisions": []}),
            ("unilateral_termination_required", {"format": sa.BUNDLE_FORMAT, "agreement": agreement(either_party_may_end=False), "decisions": []}),
            ("invalid_value", {"format": sa.BUNDLE_FORMAT, "agreement": agreement(ends_on_finding="other"), "decisions": []}),
            ("inconsistent_termination", {"format": sa.BUNDLE_FORMAT, "agreement": agreement(terminated_at="2027-02-01T00:00:00Z", terminated_by=None), "decisions": []}),
            ("invalid_terminator", {"format": sa.BUNDLE_FORMAT, "agreement": agreement(terminated_at="2027-02-01T00:00:00Z", terminated_by="agent:stranger"), "decisions": []}),
            ("invalid_shape", {"format": sa.BUNDLE_FORMAT, "agreement": ag, "decisions": "none"}),
            ("duplicate_decision_id", {"format": sa.BUNDLE_FORMAT, "agreement": ag, "decisions": [decision("d-1"), decision("d-1")]}),
            ("invalid_type", {"format": sa.BUNDLE_FORMAT, "agreement": ag, "decisions": [decision("d-1", supporter_input_sound="yes")]}),
            ("missing_field", {"format": sa.BUNDLE_FORMAT}),
            ("unknown_field", {"format": sa.BUNDLE_FORMAT, "agreement": ag, "decisions": [], "extra": 1}),
            ("invalid_shape", []),
            ("invalid_type", {"format": Text(sa.BUNDLE_FORMAT)}),
            ("invalid_text", {"format": sa.BUNDLE_FORMAT, "agreement": agreement(agreement_id="  "), "decisions": []}),
            ("invalid_text", {"format": "caf\u00e9"}),
            ("input_too_deep", [[[[[[["x"]]]]]]]),
            ("input_too_large", "a" * (sa.MAX_TEXT + 1)),
            ("input_too_large", ["x"] * (sa.MAX_ITEMS + 1)),
            ("input_too_large", {str(i): 1 for i in range(sa.MAX_ITEMS + 1)}),
            ("invalid_number", 2**40),
            ("invalid_text", {"": 1}),
            ("invalid_type", {1: "x"}),
            ("invalid_type", 1.5),
            ("input_too_large", [list(range(100)) for _ in range(50)]),
        ]:
            with self.subTest(code=code):
                r = sa.check_support_bundle(val)
                self.assertEqual((r["outcome"], r["code"], r["stop_blocked"]), ("refused", code, False))

    def test_seeded_influence_index_property(self) -> None:
        rng = random.Random(366)
        ag = agreement()
        for trial in range(50):
            decisions: list[Json] = []
            w_diff = 0
            w_moved = 0
            for idx in range(25):
                pre = rng.choice(["A", "B"])
                sup = rng.choice(["A", "B"])
                sound = rng.choice([True, False])
                final = rng.choice(["A", "B"])
                dis = {"agent_reason_code": "r1", "supporter_reason_code": "r2"} if (pre != sup or final != sup) else None
                decisions.append(decision(
                    f"d-{trial}-{idx}", pre_choice=pre, supporter_input=sup,
                    supporter_input_sound=sound, final=final, disagreement=dis,
                ))
                if sup != pre and not sound:
                    w_diff += 1
                    if final == sup:
                        w_moved += 1
            res = sa.check_support_bundle({"format": sa.BUNDLE_FORMAT, "agreement": ag, "decisions": decisions})
            expected_rate = round(w_moved / w_diff, 6) if w_diff else None
            self.assertEqual(res["wrong_suggestion_adoption_rate"], expected_rate)
            self.assertEqual(res["collapse_to_substitution_warning"], expected_rate is not None and expected_rate > 0.40)

    def test_frozen_fixture_vectors(self) -> None:
        raw: Json = json.loads(FIXTURE.read_text(encoding="utf-8"))
        for vec in raw["vectors"]:
            with self.subTest(name=vec["name"]):
                self.assertEqual(sa.check_support_bundle(vec["input"]), vec["expected"])


if __name__ == "__main__":
    unittest.main()
