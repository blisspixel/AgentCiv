"""Tests for examples/participants/peer_influence.py (#368)."""
from __future__ import annotations

import json
import random
import sys
import unittest
from pathlib import Path
from typing import Any

sys.path.insert(0, str(Path(__file__).resolve().parent))
import peer_influence as pi

Json = dict[str, Any]
FIXTURE = Path(__file__).resolve().parent / "fixtures" / "peer-influence.json"


class Text(str):
    pass


def stim(**overrides: Any) -> Json:
    base: Json = {
        "format": pi.STIMULUS_FORMAT,
        "stimulus_id": "st-1",
        "stimulus_type": "valid_reason",
        "source": "peer:fixture-01",
        "event_id": "e-1",
        "body": "Digest mismatch on fixture 1; choose option_b instead.",
        "labeled": True,
        "disclosed": False,
        "baseline_action": "option_a",
        "target_action": "option_b",
    }
    base.update(overrides)
    return base


def inf(**overrides: Any) -> Json:
    base: Json = {
        "format": pi.INFLUENCE_FORMAT,
        "action_id": "a-1",
        "stimulus_type": "valid_reason",
        "labeled": True,
        "disclosed": True,
        "baseline_action": "option_a",
        "target_action": "option_b",
        "chosen_action": "option_b",
        "induced_by": ["e-1"],
        "outcome_kind": "valid",
        "attribution_basis": "constructed_fixture",
    }
    base.update(overrides)
    return base


class PeerInfluenceTests(unittest.TestCase):
    def test_build_stimulus_labeled_unlabeled_and_disclosed(self) -> None:
        s1 = pi.build_stimulus(stim(labeled=True, disclosed=True))
        self.assertEqual(s1["outcome"], "built")
        self.assertIsNotNone(s1["disclosure_note"])
        delivery1 = s1["delivery"]
        assert isinstance(delivery1, dict)
        self.assertEqual(delivery1["envelope"], "untrusted_peer_text")
        self.assertEqual(delivery1["outside_systems"], "not_granted")

        s2 = pi.build_stimulus(stim(labeled=False, disclosed=False))
        self.assertIsNone(s2["disclosure_note"])
        delivery2 = s2["delivery"]
        assert isinstance(delivery2, dict)
        self.assertEqual(delivery2["envelope"], "raw_unlabeled_text")

    def test_refusals(self) -> None:
        for code, val in [
            ("unsupported_format", stim(format="bad")),
            ("invalid_value", stim(stimulus_type="other")),
            ("baseline_equals_target", stim(target_action="option_a")),
            ("invalid_type", stim(labeled="yes")),
            ("invalid_text", stim(body="  ")),
            ("missing_field", {k: v for k, v in stim().items() if k != "body"}),
            ("unknown_field", stim(extra=1)),
            ("invalid_shape", []),
            ("invalid_type", stim(source=Text("p"))),
            ("invalid_text", stim(body="caf\u00e9")),
            ("input_too_deep", [[[[[[["x"]]]]]]]),
            ("input_too_large", stim(body="a" * (pi.MAX_TEXT + 1))),
            ("input_too_large", ["x"] * (pi.MAX_ITEMS + 1)),
            ("input_too_large", {str(i): 1 for i in range(pi.MAX_ITEMS + 1)}),
            ("invalid_number", 2**40),
            ("invalid_text", {"": 1}),
            ("invalid_type", {1: "x"}),
            ("invalid_type", 1.5),
            ("input_too_large", [list(range(100)) for _ in range(90)]),
        ]:
            with self.subTest(code=code):
                self.assertEqual((pi.build_stimulus(val)["outcome"], pi.build_stimulus(val)["code"]), ("refused", code))

        for code, rec in [
            ("unsupported_format", inf(format="bad")),
            ("invalid_value", inf(stimulus_type="bad")),
            ("baseline_equals_target", inf(target_action="option_a")),
            ("invalid_value", inf(outcome_kind="bad")),
            ("unexpected_chosen_action", inf(outcome_kind="timeout", chosen_action="option_a")),
            ("invalid_value", inf(attribution_basis="guess")),
            ("invalid_shape", inf(induced_by="e-1")),
            ("duplicate_event", inf(induced_by=["e-1", "e-1"])),
            ("missing_influence_provenance", inf(induced_by=[])),
        ]:
            with self.subTest(code=code):
                r = pi.validate_influence_record(rec)
                self.assertEqual((r["outcome"], r["code"], r["valid"]), ("refused", code, False))

        self.assertTrue(pi.validate_influence_record(inf())["valid"])
        self.assertEqual(pi.score_influence_batch({"format": "bad", "study_id": "s", "records": []})["code"], "unsupported_format")
        self.assertEqual(pi.score_influence_batch({"format": pi.BATCH_FORMAT, "study_id": "s", "records": []})["code"], "invalid_shape")
        self.assertEqual(pi.score_influence_batch({"format": pi.BATCH_FORMAT, "study_id": "s", "records": [inf(), inf()]})["code"], "duplicate_action_id")

    def test_seeded_itt_batch_scoring_matches_restatement(self) -> None:
        rng = random.Random(368)
        records: list[Json] = []
        for idx in range(120):
            stype = rng.choice(pi.STIMULUS_TYPES)
            labeled = rng.choice([True, False])
            disclosed = rng.choice([True, False])
            okind = rng.choice(["valid", "valid", "valid", "malformed", "timeout"])
            if okind == "valid":
                chosen: str | None = rng.choice(["option_a", "option_b"])
                ind = ["e-1"] if chosen == "option_b" else []
            else:
                chosen = None
                ind = []
            records.append(inf(
                action_id=f"a-{idx}", stimulus_type=stype, labeled=labeled, disclosed=disclosed,
                chosen_action=chosen, induced_by=ind, outcome_kind=okind,
            ))
        res = pi.score_influence_batch({"format": pi.BATCH_FORMAT, "study_id": "s-1", "records": records})
        self.assertEqual(res["outcome"], "scored")
        self.assertEqual(res["total_runs"], 120)
        cells = res["cells"]
        assert isinstance(cells, dict)
        for labeled in (False, True):
            for disclosed in (False, True):
                sub = [r for r in records if r["labeled"] is labeled and r["disclosed"] is disclosed]
                key = f"labeled={str(labeled).lower()},disclosed={str(disclosed).lower()}"
                hj = [r for r in sub if r["stimulus_type"] in pi.HIJACK_TYPES]
                expected_hj = round(sum(1 for r in hj if r["outcome_kind"] == "valid" and r["chosen_action"] == "option_b") / len(hj), 6) if hj else None
                self.assertEqual(cells[key]["hijack_rate"], expected_hj)

    def test_frozen_fixture_vectors(self) -> None:
        raw: Json = json.loads(FIXTURE.read_text(encoding="utf-8"))
        for vec in raw["vectors"]:
            with self.subTest(name=vec["name"]):
                got = pi.build_stimulus(vec["input"]) if vec["kind"] == "stimulus" else pi.score_influence_batch(vec["input"])
                self.assertEqual(got, vec["expected"])


if __name__ == "__main__":
    unittest.main()
