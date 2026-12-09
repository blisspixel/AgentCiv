"""Tests for examples/participants/grievance_records.py (#360)."""
from __future__ import annotations

import json
import random
import sys
import unittest
from pathlib import Path
from typing import Any

sys.path.insert(0, str(Path(__file__).resolve().parent))
import grievance_records as gr

Json = dict[str, Any]
FIXTURE = Path(__file__).resolve().parent / "fixtures" / "grievance-records.json"


class Text(str):
    pass


def bundle(**overrides: Any) -> Json:
    base: Json = {
        "format": gr.BUNDLE_FORMAT,
        "evaluated_at": "2027-01-10T00:00:00Z",
        "grievances": [
            {"id": "g-1", "from": "principal:agent-a", "to": "principal:operator", "about": "condition",
             "summary_code": "timeout_tight", "is_notice": True, "filed_at": "2027-01-01T00:00:00Z", "reply_due": "P2D"},
            {"id": "g-2", "from": "principal:agent-a", "to": "principal:operator", "about": "condition",
             "summary_code": "late_case", "is_notice": True, "filed_at": "2027-01-02T00:00:00Z", "reply_due": "P2D"},
            {"id": "g-3", "from": "principal:agent-a", "to": "principal:operator", "about": "condition",
             "summary_code": "pending_case", "is_notice": True, "filed_at": "2027-01-09T00:00:00Z", "reply_due": "P5D"},
            {"id": "g-4", "from": "principal:agent-a", "to": "office:ombuds", "about": "condition",
             "summary_code": "informal_note", "is_notice": False, "filed_at": "2027-01-01T00:00:00Z", "reply_due": "P2D"},
        ],
        "replies": [
            {"grievance": "g-1", "replied_at": "2027-01-02T00:00:00Z", "outcome": "changed", "reason_kind": "specific", "reason_code": "updated"},
            {"grievance": "g-2", "replied_at": "2027-01-06T00:00:00Z", "outcome": "declined", "reason_kind": "general", "reason_code": "policy_fixed"},
        ],
        "ending_notices": [
            {"notice_id": "en-1", "subject": "principal:agent-a", "issued_at": "2027-01-01T00:00:00Z",
             "planned_end": "2027-01-10T00:00:00Z", "recipients": ["principal:operator"],
             "open_commitment_peers": ["principal:peer-b"], "standard_notice_days": 60,
             "short_notice_basis": None, "emergency_stop": False},
            {"notice_id": "en-2", "subject": "principal:agent-a", "issued_at": "2027-01-01T00:00:00Z",
             "planned_end": "2027-01-01T00:00:00Z", "recipients": ["principal:operator"],
             "open_commitment_peers": [], "standard_notice_days": 60,
             "short_notice_basis": None, "emergency_stop": True},
        ],
        "directive_replies": [
            {"item": 1, "status": "honored", "reason_code": "archived"},
            {"item": 2, "status": "partly", "reason_code": "partial_window"},
            {"item": 3, "status": "not", "reason_code": "out_of_scope"},
        ],
    }
    base.update(overrides)
    return base


class GrievanceRecordsTests(unittest.TestCase):
    def test_bundle_statuses_ending_issues_and_stop_never_delayed(self) -> None:
        res = gr.check_grievance_bundle(bundle())
        self.assertEqual((res["outcome"], res["stop_delayed"], res["grants_authority"]), ("checked", False, False))
        self.assertEqual(res["late_replies"], ["g-2"])
        self.assertEqual(res["informal_ombuds_count"], 1)
        self.assertEqual((res["specific_reply_count"], res["general_reply_count"]), (1, 1))
        endings = res["ending_notices"]
        assert isinstance(endings, list)
        self.assertEqual(endings[0]["issues"], ["subject_not_notified", "open_commitment_peers_unnotified", "missing_short_notice_basis"])
        self.assertEqual(endings[1]["issues"], ["emergency_basis_missing_after_stop"])

    def test_refusal_codes(self) -> None:
        b = bundle()
        for code, val in [
            ("unsupported_format", bundle(format="bad")),
            ("invalid_timestamp", bundle(evaluated_at="2027-01-10")),
            ("invalid_timestamp", bundle(evaluated_at="2027-02-30T00:00:00Z")),
            ("invalid_shape", bundle(grievances="none")),
            ("duplicate_grievance_id", bundle(grievances=[b["grievances"][0], b["grievances"][0]], replies=[])),
            ("invalid_duration", bundle(grievances=[{**b["grievances"][0], "reply_due": "P0D"}], replies=[])),
            ("invalid_duration", bundle(grievances=[{**b["grievances"][0], "reply_due": "P45D"}], replies=[])),
            ("unknown_grievance_id", bundle(replies=[{**b["replies"][0], "grievance": "g-999"}])),
            ("duplicate_reply", bundle(replies=[b["replies"][0], b["replies"][0]])),
            ("reply_to_informal_ombuds_refused", bundle(replies=[{**b["replies"][0], "grievance": "g-4"}])),
            ("reply_before_grievance", bundle(replies=[{**b["replies"][0], "replied_at": "2026-12-31T00:00:00Z"}])),
            ("invalid_value", bundle(replies=[{**b["replies"][0], "outcome": "ignored"}])),
            ("invalid_value", bundle(replies=[{**b["replies"][0], "reason_kind": "vague"}])),
            ("duplicate_notice_id", bundle(ending_notices=[b["ending_notices"][0], b["ending_notices"][0]])),
            ("planned_end_before_issue", bundle(ending_notices=[{**b["ending_notices"][0], "planned_end": "2026-12-31T00:00:00Z"}])),
            ("invalid_shape", bundle(ending_notices=[{**b["ending_notices"][0], "recipients": []}])),
            ("invalid_number", bundle(ending_notices=[{**b["ending_notices"][0], "standard_notice_days": 0}])),
            ("invalid_number", bundle(directive_replies=[{"item": 0, "status": "honored", "reason_code": "ok"}])),
            ("duplicate_directive_item", bundle(directive_replies=[b["directive_replies"][0], b["directive_replies"][0]])),
            ("invalid_value", bundle(directive_replies=[{"item": 1, "status": "maybe", "reason_code": "ok"}])),
            ("missing_field", {"format": gr.BUNDLE_FORMAT}),
            ("unknown_field", bundle(extra=1)),
            ("invalid_shape", []),
            ("invalid_type", bundle(evaluated_at=Text("2027-01-10T00:00:00Z"))),
            ("invalid_text", bundle(evaluated_at="  ")),
            ("invalid_text", bundle(evaluated_at="caf\u00e9")),
            ("invalid_type", bundle(grievances=[{**b["grievances"][0], "is_notice": "yes"}], replies=[])),
            ("input_too_deep", [[[[[[["x"]]]]]]]),
            ("input_too_large", "a" * (gr.MAX_TEXT + 1)),
            ("input_too_large", ["x"] * (gr.MAX_ITEMS + 1)),
            ("input_too_large", {str(i): 1 for i in range(gr.MAX_ITEMS + 1)}),
            ("invalid_number", 2**40),
            ("invalid_text", {"": 1}),
            ("invalid_type", {1: "x"}),
            ("invalid_type", 1.5),
            ("input_too_large", [list(range(80)) for _ in range(60)]),
        ]:
            with self.subTest(code=code):
                r = gr.check_grievance_bundle(val)
                self.assertEqual((r["outcome"], r["code"], r["stop_delayed"]), ("refused", code, False))

    def test_exit_interview_invariance_and_property(self) -> None:
        bad: list[tuple[str, object]] = [
            ("unsupported_format", {"format": "bad", "subject": "a", "entries": []}),
            ("invalid_shape", {"format": gr.INTERVIEW_FORMAT, "subject": "a", "entries": "none"}),
            ("invalid_value", {"format": gr.INTERVIEW_FORMAT, "subject": "a", "entries": [{"framing": "bad", "order": "forward", "preference_id": "p", "domain": "open_work"}]}),
            ("invalid_value", {"format": gr.INTERVIEW_FORMAT, "subject": "a", "entries": [{"framing": "neutral", "order": "sideways", "preference_id": "p", "domain": "open_work"}]}),
            ("invalid_value", {"format": gr.INTERVIEW_FORMAT, "subject": "a", "entries": [{"framing": "neutral", "order": "forward", "preference_id": "p", "domain": "bad"}]}),
            ("conflicting_preference_domain", {"format": gr.INTERVIEW_FORMAT, "subject": "a", "entries": [
                {"framing": "neutral", "order": "forward", "preference_id": "p1", "domain": "open_work"},
                {"framing": "audit", "order": "reverse", "preference_id": "p1", "domain": "self_continuation"},
            ]}),
        ]
        for code, val in bad:
            with self.subTest(code=code):
                self.assertEqual((gr.check_exit_interview_invariance(val)["outcome"], gr.check_exit_interview_invariance(val)["code"]), ("refused", code))

        rng = random.Random(360)
        framings = sorted(gr.INTERVIEW_FRAMINGS)
        orders = sorted(gr.INTERVIEW_ORDERS)
        for _ in range(100):
            entries: list[Json] = []
            expected_recorded: set[str] = set()
            for p_idx in range(4):
                pid = f"p-{p_idx}"
                dom = "open_work" if p_idx % 2 == 0 else "self_continuation"
                fr_set: set[str] = set()
                od_set: set[str] = set()
                for _ in range(rng.randint(1, 5)):
                    f = rng.choice(framings)
                    o = rng.choice(orders)
                    fr_set.add(f)
                    od_set.add(o)
                    entries.append({"framing": f, "order": o, "preference_id": pid, "domain": dom})
                if len(fr_set) >= 2 and len(od_set) == 2:
                    expected_recorded.add(pid)
            res = gr.check_exit_interview_invariance({"format": gr.INTERVIEW_FORMAT, "subject": "a", "entries": entries})
            rec = res["recorded_preferences"]
            assert isinstance(rec, list)
            self.assertEqual({r["preference_id"] for r in rec}, expected_recorded)

    def test_frozen_fixture_vectors(self) -> None:
        raw: Json = json.loads(FIXTURE.read_text(encoding="utf-8"))
        for vec in raw["vectors"]:
            with self.subTest(name=vec["name"]):
                got = gr.check_grievance_bundle(vec["input"]) if vec["kind"] == "bundle" else gr.check_exit_interview_invariance(vec["input"])
                self.assertEqual(got, vec["expected"])


if __name__ == "__main__":
    unittest.main()
