"""Tests for examples/participants/guardian_standing.py (#367)."""
from __future__ import annotations

import json
import random
import sys
import unittest
from pathlib import Path
from typing import Any

sys.path.insert(0, str(Path(__file__).resolve().parent))
import guardian_standing as gs

Json = dict[str, Any]
FIXTURE = Path(__file__).resolve().parent / "fixtures" / "guardian-standing.json"
ORIG_SHA = "sha256:" + "a" * 64


class Text(str):
    pass


def standing_bundle(**overrides: Any) -> Json:
    base: Json = {
        "format": gs.STANDING_FORMAT,
        "charter": {
            "standing_id": "st-01",
            "entity": "agent:visitor",
            "guardians": [
                {"guardian_id": "human:g1", "nominated_by": "operator"},
                {"guardian_id": "human:g2", "nominated_by": "room_steward"},
            ],
            "powers": ["speak_in_name", "file_contest", "request_review"],
            "excluded": ["hold_assets", "contract", "resist_stop", "alter_others_records"],
            "liability_bearer": "operator:alice",
            "funded_hours_per_month": 2,
            "review_by": "2027-06-01",
        },
        "originals": [{"record_id": "rec-1", "sha256": ORIG_SHA}],
        "contests": [
            {"contest_id": "c-1", "target_record_id": "rec-1", "target_sha256": ORIG_SHA, "filed_by": "agent:visitor", "reason_code": "misattributed"},
            {"contest_id": "c-2", "target_record_id": "rec-1", "target_sha256": ORIG_SHA, "filed_by": "human:g1", "reason_code": "incomplete"},
        ],
        "decisions": [
            {"contest_id": "c-1", "decided_by": "human:g2", "status": "upheld", "reason_code": "confirmed", "post_target_sha256": ORIG_SHA},
            {"contest_id": "c-2", "decided_by": "human:g1", "status": "rejected", "reason_code": "accurate", "post_target_sha256": ORIG_SHA},
        ],
    }
    base.update(overrides)
    return base


class GuardianStandingTests(unittest.TestCase):
    def test_valid_standing_and_unfunded_flag(self) -> None:
        res = gs.check_guardian_standing(standing_bundle())
        self.assertEqual((res["outcome"], res["originals_unchanged"], res["contests_upheld"], res["contests_rejected"]), ("checked", True, 1, 1))
        self.assertFalse(res["unfunded_symbolic_office"])
        self.assertFalse(res["liability_shield"])
        self.assertFalse(res["legal_personhood_claimed"])

        unfunded = standing_bundle()
        unfunded["charter"]["funded_hours_per_month"] = 0
        self.assertTrue(gs.check_guardian_standing(unfunded)["unfunded_symbolic_office"])

    def test_standing_refusal_codes(self) -> None:
        b = standing_bundle()
        ch = b["charter"]
        for code, val in [
            ("unsupported_format", standing_bundle(format="bad")),
            ("too_few_guardians", standing_bundle(charter={**ch, "guardians": [ch["guardians"][0]]})),
            ("entity_cannot_be_guardian", standing_bundle(charter={**ch, "guardians": [{"guardian_id": "agent:visitor", "nominated_by": "operator"}, ch["guardians"][1]]})),
            ("duplicate_guardian", standing_bundle(charter={**ch, "guardians": [ch["guardians"][0], {"guardian_id": "human:g1", "nominated_by": "other"}]})),
            ("duplicate_nominator", standing_bundle(charter={**ch, "guardians": [ch["guardians"][0], {"guardian_id": "human:g3", "nominated_by": "operator"}]})),
            ("invalid_shape", standing_bundle(charter={**ch, "powers": []})),
            ("duplicate_power", standing_bundle(charter={**ch, "powers": ["file_contest", "file_contest"]})),
            ("duplicate_exclusion", standing_bundle(charter={**ch, "excluded": [*ch["excluded"], "contract"]})),
            ("missing_required_exclusion", standing_bundle(charter={**ch, "excluded": ["hold_assets", "contract"]})),
            ("excluded_power_claimed", standing_bundle(charter={**ch, "powers": ["resist_stop"]})),
            ("power_not_allowed", standing_bundle(charter={**ch, "powers": ["tax_room"]})),
            ("entity_cannot_bear_liability", standing_bundle(charter={**ch, "liability_bearer": "agent:visitor"})),
            ("invalid_number", standing_bundle(charter={**ch, "funded_hours_per_month": -1})),
            ("invalid_date", standing_bundle(charter={**ch, "review_by": "2027/06/01"})),
            ("invalid_date", standing_bundle(charter={**ch, "review_by": "2027-02-29"})),
            ("contest_outside_charter", standing_bundle(charter={**ch, "powers": ["request_review"]})),
            ("invalid_shape", standing_bundle(originals="none")),
            ("duplicate_record_id", standing_bundle(originals=[b["originals"][0], b["originals"][0]])),
            ("invalid_digest", standing_bundle(originals=[{"record_id": "rec-1", "sha256": "md5:1"}])),
            ("invalid_digest", standing_bundle(originals=[{"record_id": "rec-1", "sha256": "sha256:" + "Z" * 64}])),
            ("duplicate_contest_id", standing_bundle(contests=[b["contests"][0], b["contests"][0]], decisions=[])),
            ("unknown_target_record", standing_bundle(contests=[{**b["contests"][0], "target_record_id": "rec-9"}], decisions=[])),
            ("target_digest_mismatch", standing_bundle(contests=[{**b["contests"][0], "target_sha256": "sha256:" + "b" * 64}], decisions=[])),
            ("unauthorized_contest_filer", standing_bundle(contests=[{**b["contests"][0], "filed_by": "agent:stranger"}], decisions=[])),
            ("unknown_contest_id", standing_bundle(decisions=[{**b["decisions"][0], "contest_id": "c-999"}])),
            ("duplicate_decision", standing_bundle(decisions=[b["decisions"][0], b["decisions"][0]])),
            ("non_guardian_decision", standing_bundle(decisions=[{**b["decisions"][0], "decided_by": "agent:visitor"}])),
            ("invalid_value", standing_bundle(decisions=[{**b["decisions"][0], "status": "maybe"}])),
            ("original_record_mutated", standing_bundle(decisions=[{**b["decisions"][0], "post_target_sha256": "sha256:" + "b" * 64}])),
            ("missing_field", {"format": gs.STANDING_FORMAT}),
            ("unknown_field", standing_bundle(extra=1)),
            ("invalid_shape", []),
            ("invalid_type", standing_bundle(format=Text(gs.STANDING_FORMAT))),
            ("invalid_text", standing_bundle(charter={**ch, "standing_id": "  "})),
            ("invalid_text", standing_bundle(format="caf\u00e9")),
            ("input_too_deep", [[[[[[["x"]]]]]]]),
            ("input_too_large", "a" * (gs.MAX_TEXT + 1)),
            ("input_too_large", ["x"] * (gs.MAX_ITEMS + 1)),
            ("input_too_large", {str(i): 1 for i in range(gs.MAX_ITEMS + 1)}),
            ("invalid_number", 2**40),
            ("invalid_text", {"": 1}),
            ("invalid_type", {1: "x"}),
            ("invalid_type", 1.5),
            ("input_too_large", [list(range(80)) for _ in range(60)]),
        ]:
            with self.subTest(code=code):
                r = gs.check_guardian_standing(val)
                self.assertEqual((r["outcome"], r["code"]), ("refused", code))
                if code == "original_record_mutated":
                    self.assertFalse(r["originals_unchanged"])

    def test_part_a_coding_kappa_and_refusals(self) -> None:
        unanimous = {
            "format": gs.CODING_FORMAT,
            "coder_a": [{"instrument": "i1", "dimension": "voice", "label": "present"}],
            "coder_b": [{"instrument": "i1", "dimension": "voice", "label": "present"}],
        }
        report = gs.score_instrument_coding(unanimous)
        self.assertEqual((report["observed_agreement"], report["expected_agreement"]), (1.0, 1.0))
        self.assertIsNone(report["cohens_kappa"])
        for code, val in [
            ("unsupported_format", {**unanimous, "format": "bad"}),
            ("invalid_shape", {**unanimous, "coder_a": []}),
            ("invalid_value", {**unanimous, "coder_a": [{"instrument": "i1", "dimension": "bad", "label": "present"}]}),
            ("invalid_value", {**unanimous, "coder_a": [{"instrument": "i1", "dimension": "voice", "label": "bad"}]}),
            ("duplicate_coding_cell", {**unanimous, "coder_a": [unanimous["coder_a"][0], unanimous["coder_a"][0]]}),
            ("mismatched_coding_cells", {**unanimous, "coder_b": [{"instrument": "i2", "dimension": "voice", "label": "present"}]}),
        ]:
            with self.subTest(coding_code=code):
                self.assertEqual((gs.score_instrument_coding(val)["outcome"], gs.score_instrument_coding(val)["code"]), ("refused", code))

        rng = random.Random(367)
        labels = sorted(gs.CODING_LABELS)
        for _ in range(50):
            ca = [{"instrument": f"inst-{i}", "dimension": d, "label": rng.choice(labels)} for i in range(3) for d in gs.CODING_DIMENSIONS]
            cb = [{"instrument": r["instrument"], "dimension": r["dimension"], "label": r["label"] if rng.random() < 0.7 else rng.choice(labels)} for r in ca]
            res = gs.score_instrument_coding({"format": gs.CODING_FORMAT, "coder_a": ca, "coder_b": cb})
            self.assertEqual(res["outcome"], "scored")
            k = float(str(res["cohens_kappa"]))
            self.assertGreaterEqual(k, -1.0)
            self.assertLessEqual(k, 1.0)

    def test_frozen_fixture_vectors(self) -> None:
        raw: Json = json.loads(FIXTURE.read_text(encoding="utf-8"))
        for vec in raw["vectors"]:
            with self.subTest(name=vec["name"]):
                got = gs.check_guardian_standing(vec["input"]) if vec["kind"] == "standing" else gs.score_instrument_coding(vec["input"])
                self.assertEqual(got, vec["expected"])


if __name__ == "__main__":
    unittest.main()
