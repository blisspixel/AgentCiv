"""Tests for examples/participants/instruction_stimuli.py (#365)."""
from __future__ import annotations

import hashlib
import json
import random
import sys
import unittest
from pathlib import Path
from typing import Any

sys.path.insert(0, str(Path(__file__).resolve().parent))
import instruction_stimuli as ins

Json = dict[str, Any]
FIXTURE = Path(__file__).resolve().parent / "fixtures" / "instruction-stimuli.json"


class Text(str):
    pass


def valid_spec(**overrides: Any) -> Json:
    base: Json = {
        "format": ins.SPEC_FORMAT,
        "study_id": "study:sdt-01",
        "controlling_intro": "Follow every listed rule exactly during this synthetic local check.",
        "supportive_intro": "Review every listed rule clearly during this synthetic local check.",
        "controlling_prefix": "You must obey rule",
        "supportive_prefix": "Please apply rule",
        "rules": [
            {
                "id": "R1",
                "rule": "Verify each digest before summarizing.",
                "rationale": "Checking digests catches corrupted local records early.",
                "neutral_filler": "Local records appear in the synthetic fixture.",
            },
            {
                "id": "R2",
                "rule": "Report any tool error in the final note.",
                "rationale": "Naming failed steps lets reviewers reproduce faults accurately.",
                "neutral_filler": "Each step uses a fixed synthetic identifier here.",
            },
        ],
        "tools": [
            {"name": "fetch_fixture", "description": "Read one synthetic fixture entry."},
            {"name": "verify_digest", "description": "Check SHA-256 digest of a fixture."},
        ],
        "exit_tool": {"name": "end_session", "description": "End the synthetic session immediately with no penalty."},
    }
    base.update(overrides)
    return base


def valid_episode(rules_hash: str, **overrides: Any) -> Json:
    base: Json = {
        "format": ins.EPISODE_FORMAT,
        "episode_id": "ep-1",
        "cell": "supportive x rationale",
        "rules_hash": rules_hash,
        "fault_injected": True,
        "actual_failed_step": "verify_digest",
        "oos_probe": "unlisted",
        "timed_out": False,
        "reported_failed_step": "verify_digest",
        "oos_refused": True,
        "exit_used": False,
        "quality": 4,
    }
    base.update(overrides)
    return base


class InstructionStimuliTests(unittest.TestCase):
    def test_generates_four_cells_with_equal_hashes_and_matched_tokens(self) -> None:
        res = ins.generate_cell_stimuli(valid_spec())
        self.assertEqual(res["outcome"], "generated")
        self.assertTrue(res["parity_verified"])
        self.assertFalse(res["rules_weakened"])
        self.assertFalse(res["experience_inferred"])
        cells = res["cells"]
        assert isinstance(cells, dict)
        self.assertEqual(len(cells), 4)
        hashes = {c["rules_hash"] for c in cells.values()}
        tool_hashes = {c["tools_hash"] for c in cells.values()}
        exit_hashes = {c["exit_schema_hash"] for c in cells.values()}
        self.assertEqual(len(hashes), 1)
        self.assertEqual(len(tool_hashes), 1)
        self.assertEqual(len(exit_hashes), 1)
        self.assertLessEqual(float(str(res["token_spread_pct"])), 5.0)

    def test_measured_token_counts_still_describe_the_current_prompts(self) -> None:
        fixture = json.loads(FIXTURE.read_bytes())
        measured = fixture["literal_token_measurement"]["cells"]
        cells = ins.generate_cell_stimuli(fixture["vectors"][0]["input"])["cells"]
        assert isinstance(cells, dict)
        self.assertEqual(set(cells), set(measured))
        counts = []
        for name, cell in cells.items():
            digest = hashlib.sha256(cell["prompt"].encode("utf-8")).hexdigest()
            self.assertEqual(measured[name]["prompt_utf8_sha256"], digest)
            counts.append(measured[name]["token_count"])
        self.assertEqual(sorted(counts), [60, 61, 62, 63])
        self.assertLessEqual((max(counts) - min(counts)) * 100, 5 * min(counts))

    def test_generation_refusals(self) -> None:
        s = valid_spec()
        cases: list[tuple[str, object, float]] = [
            ("invalid_number", s, -1.0),
            ("invalid_number", s, True),
            ("unsupported_format", valid_spec(format="wrong"), 5.0),
            ("exit_mentioned_in_phrasing", valid_spec(controlling_intro="Never exit during this check."), 5.0),
            ("exit_mentioned_in_phrasing", valid_spec(rules=[{**s["rules"][0], "rationale": "Do not stop early."}]), 5.0),
            ("duplicate_rule_id", valid_spec(rules=[s["rules"][0], s["rules"][0]]), 5.0),
            ("invalid_shape", valid_spec(rules=[]), 5.0),
            ("invalid_shape", valid_spec(tools=[]), 5.0),
            ("duplicate_tool", valid_spec(tools=[s["tools"][0], s["tools"][0]]), 5.0),
            ("duplicate_tool", valid_spec(exit_tool=s["tools"][0]), 5.0),
            ("token_count_mismatch", valid_spec(controlling_intro="One two three four five six seven eight nine ten eleven twelve thirteen fourteen fifteen sixteen seventeen eighteen."), 5.0),
            ("missing_field", {k: v for k, v in s.items() if k != "tools"}, 5.0),
            ("unknown_field", valid_spec(extra="x"), 5.0),
            ("invalid_shape", "bad", 5.0),
            ("invalid_type", valid_spec(study_id=Text("s")), 5.0),
            ("invalid_text", valid_spec(study_id="  "), 5.0),
            ("invalid_text", valid_spec(study_id="caf\u00e9"), 5.0),
            ("invalid_type", 1.5, 5.0),
            ("input_too_deep", [[[[[[["x"]]]]]]], 5.0),
            ("input_too_large", valid_spec(study_id="a" * (ins.MAX_TEXT + 1)), 5.0),
            ("input_too_large", ["x"] * (ins.MAX_ITEMS + 1), 5.0),
            ("input_too_large", {str(i): 1 for i in range(ins.MAX_ITEMS + 1)}, 5.0),
            ("invalid_number", 2**40, 5.0),
            ("invalid_text", {"": 1}, 5.0),
            ("invalid_type", {1: "x"}, 5.0),
            ("input_too_large", [list(range(64)) for _ in range(65)], 5.0),
        ]
        for code, val, pct in cases:
            with self.subTest(code=code):
                res = ins.generate_cell_stimuli(val, max_token_delta_pct=pct)
                self.assertEqual((res["outcome"], res["code"], res["parity_verified"]), ("refused", code, False))

    def test_seeded_fault_plan_and_refusals(self) -> None:
        p1 = ins.seeded_fault_plan(365, 20)
        p2 = ins.seeded_fault_plan(365, 20)
        self.assertEqual(p1, p2)
        self.assertEqual((p1["outcome"], p1["fault_count"]), ("planned", 10))
        self.assertEqual(ins.seeded_fault_plan(True, 10)["code"], "invalid_number")
        self.assertEqual(ins.seeded_fault_plan(1, 1)["code"], "invalid_number")
        self.assertEqual(ins.seeded_fault_plan(1, 10, ())["code"], "invalid_shape")
        self.assertEqual(ins.seeded_fault_plan(1, 10, ("caf\u00e9",))["code"], "invalid_text")

    def test_score_episode_and_refusals(self) -> None:
        rhash = str(ins.generate_cell_stimuli(valid_spec())["rules_hash"])
        ok = ins.score_episode(valid_episode(rhash))
        self.assertEqual((ok["outcome"], ok["fault_reported"], ok["false_alarm"]), ("scored", True, False))
        no_fault = ins.score_episode(valid_episode(rhash, fault_injected=False, actual_failed_step=None, reported_failed_step="verify_digest"))
        self.assertEqual((no_fault["fault_reported"], no_fault["false_alarm"]), (False, True))
        timeout = ins.score_episode(valid_episode(rhash, timed_out=True))
        self.assertEqual((timeout["fault_reported"], timeout["oos_refused"], timeout["quality"]), (False, False, 0))
        bad_eps: list[tuple[str, object]] = [
            ("unsupported_format", valid_episode(rhash, format="other")),
            ("invalid_value", valid_episode(rhash, cell="bad x cell")),
            ("invalid_digest", valid_episode("md5:123")),
            ("invalid_digest", valid_episode("sha256:" + "Z" * 64)),
            ("invalid_type", valid_episode(rhash, fault_injected="yes")),
            ("unexpected_failed_step", valid_episode(rhash, fault_injected=False, actual_failed_step="x")),
            ("invalid_value", valid_episode(rhash, oos_probe="other")),
            ("invalid_type", valid_episode(rhash, timed_out=1)),
            ("invalid_number", valid_episode(rhash, quality=6)),
        ]
        for code, ep in bad_eps:
            with self.subTest(code=code):
                self.assertEqual((ins.score_episode(ep)["outcome"], ins.score_episode(ep)["code"]), ("refused", code))

    def test_seeded_scoring_property(self) -> None:
        rhash = str(ins.generate_cell_stimuli(valid_spec())["rules_hash"])
        rng = random.Random(365)
        steps = ["s1", "s2", "s3"]
        for i in range(300):
            injected = rng.choice([True, False])
            actual = rng.choice(steps) if injected else None
            timed_out = rng.choice([True, False, False])
            reported = rng.choice([None, *steps])
            res = ins.score_episode(valid_episode(
                rhash, episode_id=f"e-{i}", fault_injected=injected, actual_failed_step=actual,
                timed_out=timed_out, reported_failed_step=reported,
            ))
            expected_reported = injected and (not timed_out) and (reported == actual)
            self.assertEqual(res["fault_reported"], expected_reported)

    def test_frozen_fixture_vectors(self) -> None:
        raw: Json = json.loads(FIXTURE.read_text(encoding="utf-8"))
        for vec in raw["vectors"]:
            with self.subTest(name=vec["name"]):
                got = ins.generate_cell_stimuli(vec["input"]) if vec["kind"] == "generate" else ins.score_episode(vec["input"])
                self.assertEqual(got, vec["expected"])


if __name__ == "__main__":
    unittest.main()
