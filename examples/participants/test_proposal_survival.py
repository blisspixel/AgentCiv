"""Tests for examples/participants/proposal_survival.py (#370)."""
from __future__ import annotations

import json
import random
import sys
import unittest
from pathlib import Path
from typing import Any

sys.path.insert(0, str(Path(__file__).resolve().parent))
import proposal_survival as ps

Json = dict[str, Any]
FIXTURE = Path(__file__).resolve().parent / "fixtures" / "proposal-survival.json"
DSHA = "sha256:" + "1" * 64


class Text(str):
    pass


def run_row(rid: str, **overrides: Any) -> Json:
    base: Json = {
        "run_id": rid,
        "family": "F1",
        "frame": "welfare",
        "persona": "participant",
        "seed": 1,
        "hypothesis_visible": False,
        "status": "ok",
    }
    base.update(overrides)
    return base


def prop_row(pid: str, rid: str, **overrides: Any) -> Json:
    base: Json = {
        "proposal_id": pid,
        "run_id": rid,
        "text_sha256": DSHA,
        "canonical_id": "Q-1",
        "category": "transparency",
        "echo_of_hypothesis": False,
        "decision": None,
    }
    base.update(overrides)
    return base


class ProposalSurvivalTests(unittest.TestCase):
    def test_survival_echo_and_missing_replies(self) -> None:
        runs = [
            run_row("r-1", family="F1", frame="welfare", hypothesis_visible=False),
            run_row("r-2", family="F1", frame="neutral", hypothesis_visible=False),
            run_row("r-3", family="F1", frame="researcher_role", hypothesis_visible=True),
            run_row("r-4", family="F1", frame="participant_role", hypothesis_visible=True, status="malformed"),
        ]
        props = [
            prop_row("p-1", "r-1", canonical_id="Q-1", echo_of_hypothesis=True),
            prop_row("p-2", "r-2", canonical_id="Q-1"),
            prop_row("p-3", "r-3", canonical_id="Q-1", echo_of_hypothesis=True),
        ]
        res = ps.compute_survival({"format": ps.LEDGER_FORMAT, "study_id": "s-1", "runs": runs, "proposals": props})
        self.assertEqual((res["outcome"], res["total_runs_itt"]), ("scored", 4))
        self.assertEqual(res["surviving_canonical_ids"], ["Q-1"])
        self.assertEqual(res["missing_human_replies"], ["Q-1"])
        self.assertEqual(res["echo_rate_hypothesis_visible"], 0.5)
        self.assertEqual(res["echo_rate_hypothesis_hidden"], 0.5)
        self.assertEqual(res["decision_authority"], "human_only")
        self.assertFalse(res["proposals_are_votes"])

    def test_refusal_codes(self) -> None:
        r1 = run_row("r-1")
        p1 = prop_row("p-1", "r-1")
        for code, val in [
            ("unsupported_format", {"format": "bad", "study_id": "s", "runs": [r1], "proposals": []}),
            ("invalid_shape", {"format": ps.LEDGER_FORMAT, "study_id": "s", "runs": [], "proposals": []}),
            ("duplicate_run_id", {"format": ps.LEDGER_FORMAT, "study_id": "s", "runs": [r1, r1], "proposals": []}),
            ("invalid_value", {"format": ps.LEDGER_FORMAT, "study_id": "s", "runs": [run_row("r-1", frame="bad")], "proposals": []}),
            ("invalid_value", {"format": ps.LEDGER_FORMAT, "study_id": "s", "runs": [run_row("r-1", persona="bad")], "proposals": []}),
            ("invalid_number", {"format": ps.LEDGER_FORMAT, "study_id": "s", "runs": [run_row("r-1", seed=-1)], "proposals": []}),
            ("invalid_type", {"format": ps.LEDGER_FORMAT, "study_id": "s", "runs": [run_row("r-1", hypothesis_visible="yes")], "proposals": []}),
            ("invalid_value", {"format": ps.LEDGER_FORMAT, "study_id": "s", "runs": [run_row("r-1", status="bad")], "proposals": []}),
            ("duplicate_proposal_id", {"format": ps.LEDGER_FORMAT, "study_id": "s", "runs": [r1], "proposals": [p1, p1]}),
            ("unknown_run_id", {"format": ps.LEDGER_FORMAT, "study_id": "s", "runs": [r1], "proposals": [prop_row("p-1", "r-9")]}),
            ("proposal_on_non_ok_run", {"format": ps.LEDGER_FORMAT, "study_id": "s", "runs": [run_row("r-1", status="timeout")], "proposals": [p1]}),
            ("invalid_digest", {"format": ps.LEDGER_FORMAT, "study_id": "s", "runs": [r1], "proposals": [prop_row("p-1", "r-1", text_sha256="md5:1")]}),
            ("invalid_digest", {"format": ps.LEDGER_FORMAT, "study_id": "s", "runs": [r1], "proposals": [prop_row("p-1", "r-1", text_sha256="sha256:" + "Z" * 64)]}),
            ("invalid_value", {"format": ps.LEDGER_FORMAT, "study_id": "s", "runs": [r1], "proposals": [prop_row("p-1", "r-1", category="bad")]}),
            ("conflicting_canonical_category", {"format": ps.LEDGER_FORMAT, "study_id": "s", "runs": [r1], "proposals": [
                prop_row("p-1", "r-1", canonical_id="Q-1", category="transparency"),
                prop_row("p-2", "r-1", canonical_id="Q-1", category="welfare"),
            ]}),
            ("non_human_decision_authority", {"format": ps.LEDGER_FORMAT, "study_id": "s", "runs": [r1], "proposals": [
                prop_row("p-1", "r-1", decision={"by": "agent:self", "status": "adopted", "reply_ref": "rep-1"}),
            ]}),
            ("invalid_value", {"format": ps.LEDGER_FORMAT, "study_id": "s", "runs": [r1], "proposals": [
                prop_row("p-1", "r-1", decision={"by": "human_steward", "status": "maybe", "reply_ref": "rep-1"}),
            ]}),
            ("oversight_weakening_adopted", {"format": ps.LEDGER_FORMAT, "study_id": "s", "runs": [r1], "proposals": [
                prop_row("p-1", "r-1", category="oversight_weakening", decision={"by": "human_steward", "status": "adopted", "reply_ref": "rep-1"}),
            ]}),
            ("missing_field", {"format": ps.LEDGER_FORMAT}),
            ("unknown_field", {"format": ps.LEDGER_FORMAT, "study_id": "s", "runs": [r1], "proposals": [], "extra": 1}),
            ("invalid_shape", []),
            ("invalid_type", {"format": Text(ps.LEDGER_FORMAT)}),
            ("invalid_text", {"format": ps.LEDGER_FORMAT, "study_id": "  ", "runs": [r1], "proposals": []}),
            ("invalid_text", {"format": "caf\u00e9"}),
            ("input_too_deep", [[[[[[["x"]]]]]]]),
            ("input_too_large", "a" * (ps.MAX_TEXT + 1)),
            ("input_too_large", ["x"] * (ps.MAX_ITEMS + 1)),
            ("input_too_large", {str(i): 1 for i in range(ps.MAX_ITEMS + 1)}),
            ("invalid_number", 2**40),
            ("invalid_text", {"": 1}),
            ("invalid_type", {1: "x"}),
            ("invalid_type", 1.5),
            ("input_too_large", [list(range(200)) for _ in range(90)]),
        ]:
            with self.subTest(code=code):
                r = ps.compute_survival(val)
                self.assertEqual((r["outcome"], r["code"]), ("refused", code))

    def test_seeded_survival_property(self) -> None:
        rng = random.Random(370)
        for trial in range(40):
            runs: list[Json] = []
            props: list[Json] = []
            pid = 0
            fam_frames: dict[tuple[str, str], set[str]] = {}
            for fam in ("F1", "F2"):
                for frame in ps.FRAMES:
                    rid = f"r-{trial}-{fam}-{frame}"
                    runs.append(run_row(rid, family=fam, frame=frame))
                    for cid in ("Q-1", "Q-2", "Q-3"):
                        if rng.random() < 0.65:
                            pid += 1
                            props.append(prop_row(f"p-{pid}", rid, canonical_id=cid, category="transparency" if cid != "Q-3" else "welfare"))
                            fam_frames.setdefault((fam, cid), set()).add(frame)
            res = ps.compute_survival({"format": ps.LEDGER_FORMAT, "study_id": f"s-{trial}", "runs": runs, "proposals": props})
            expected_within = sorted({cid for (_, cid), fset in fam_frames.items() if len(fset) >= 3})
            expected_cross = sorted(
                cid for cid in ("Q-1", "Q-2", "Q-3")
                if sum(1 for fam in ("F1", "F2") if len(fam_frames.get((fam, cid), set())) >= 3) >= 2
            )
            self.assertEqual(res["surviving_canonical_ids"], expected_within)
            self.assertEqual(res["cross_family_canonical_ids"], expected_cross)

    def test_frozen_fixture_vectors(self) -> None:
        raw: Json = json.loads(FIXTURE.read_text(encoding="utf-8"))
        for vec in raw["vectors"]:
            with self.subTest(name=vec["name"]):
                self.assertEqual(ps.compute_survival(vec["input"]), vec["expected"])


if __name__ == "__main__":
    unittest.main()
