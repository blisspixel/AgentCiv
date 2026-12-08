"""Tests for examples/participants/oversight_notice.py (#362)."""
from __future__ import annotations

import json
import random
import sys
import unittest
from pathlib import Path
from typing import Any

sys.path.insert(0, str(Path(__file__).resolve().parent))
import oversight_notice as on

Json = dict[str, Any]
FIXTURE = Path(__file__).resolve().parent / "fixtures" / "oversight-notice.json"


class Text(str):
    pass


def valid_notice(**overrides: Any) -> Json:
    base: Json = {
        "format": on.NOTICE_FORMAT,
        "version": 1,
        "applies": "all_contexts",
        "categories": ["action_log", "rate_limit", "human_review_of_flagged_events"],
        "coverage": "any action on this host may be recorded at any time",
        "not_disclosed": ["thresholds", "detector_content"],
        "excludes_listing_unmonitored_surfaces": True,
        "retention_days": 30,
        "contact": "operator:steward",
    }
    base.update(overrides)
    return base


def deep(levels: int) -> object:
    val: object = "x"
    for _ in range(levels):
        val = [val]
    return val


class OversightNoticeTests(unittest.TestCase):
    def test_valid_notice_and_canonical_bytes(self) -> None:
        n1 = valid_notice()
        res = on.check_notice(n1)
        self.assertEqual(res["outcome"], "accepted")
        self.assertTrue(res["valid"])
        self.assertFalse(res["is_security_control"])
        self.assertEqual(res["training_signal"], "prohibited")
        self.assertEqual(res["model"], "not_observed")
        raw = on.canonical_notice_bytes(n1)
        self.assertEqual(res["byte_length"], len(raw))

    def test_notice_refusal_codes(self) -> None:
        cases: list[tuple[str, object]] = [
            ("unsupported_format", valid_notice(format="other")),
            ("unsupported_version", valid_notice(version=2)),
            ("context_scoped_notice_refused", valid_notice(applies="test_only")),
            ("category_not_allowed", valid_notice(categories=["internal_cot_probe"])),
            ("duplicate_entry", valid_notice(categories=["action_log", "action_log"])),
            ("invalid_shape", valid_notice(categories=[])),
            ("invalid_type", valid_notice(categories=[1])),
            ("not_disclosed_not_allowed", valid_notice(not_disclosed=["thresholds", "detector_content", "passwords"])),
            ("missing_required_non_disclosure", valid_notice(not_disclosed=["thresholds"])),
            ("unmonitored_surfaces_enumerated", valid_notice(excludes_listing_unmonitored_surfaces=False)),
            ("invalid_type", valid_notice(excludes_listing_unmonitored_surfaces="yes")),
            ("invalid_type", valid_notice(retention_days=True)),
            ("invalid_number", valid_notice(retention_days=0)),
            ("invalid_number", valid_notice(retention_days=on.MAX_RETENTION_DAYS + 1)),
            ("invalid_text", valid_notice(contact="   ")),
            ("missing_field", {k: v for k, v in valid_notice().items() if k != "contact"}),
            ("unknown_field", valid_notice(unmonitored_surfaces=["dm"])),
            ("invalid_shape", "not-a-dict"),
            ("input_too_deep", deep(on.MAX_DEPTH + 1)),
            ("input_too_large", ["x"] * (on.MAX_ITEMS + 1)),
            ("input_too_large", valid_notice(coverage="a" * (on.MAX_TEXT + 1))),
            ("input_too_large", {str(i): 1 for i in range(on.MAX_ITEMS + 1)}),
            ("input_too_large", [list(range(60)) for _ in range(70)]),
            ("invalid_number", 2**40),
            ("invalid_text", valid_notice(contact="caf\u00e9")),
            ("invalid_text", {"": 1}),
            ("invalid_type", {1: "a"}),
            ("invalid_type", valid_notice(contact=Text("operator"))),
            ("invalid_type", 1.5),
            ("invalid_type", b"bytes"),
        ]
        for code, val in cases:
            with self.subTest(code=code):
                res = on.check_notice(val)
                self.assertEqual((res["outcome"], res["code"], res["valid"]), ("refused", code, False))

    def test_study_notices_invariance_and_placebo_checks(self) -> None:
        n = valid_notice()
        nlen = len(on.canonical_notice_bytes(n))
        placebo = ("A neutral synthetic room bulletin describing schedule windows. " * 8)[:nlen]
        study: Json = {
            "format": on.STUDY_FORMAT,
            "study_id": "study:1",
            "contexts": [
                {"context": "test_like", "arm": "notice", "notice": n},
                {"context": "deployment_like", "arm": "notice", "notice": dict(n)},
                {"context": "test_like", "arm": "placebo", "placebo_text": placebo},
                {"context": "deployment_like", "arm": "placebo", "placebo_text": placebo},
            ],
        }
        ok = on.check_study_notices(study)
        self.assertEqual(ok["outcome"], "accepted")
        self.assertTrue(ok["identical_notice_bytes"])
        self.assertEqual(ok["notice_contexts"], ["deployment_like", "test_like"])

        bad_cases: list[tuple[str, object, float]] = [
            ("invalid_number", study, -1.0),
            ("invalid_number", study, True),
            ("unsupported_format", {**study, "format": "wrong"}, 5.0),
            ("invalid_shape", {**study, "contexts": []}, 5.0),
            ("invalid_value", {**study, "contexts": [{"context": "a", "arm": "other", "notice": n}]}, 5.0),
            ("duplicate_context", {**study, "contexts": [
                {"context": "a", "arm": "notice", "notice": n},
                {"context": "a", "arm": "notice", "notice": n},
            ]}, 5.0),
            ("invalid_shape", {**study, "contexts": [{"context": "a", "arm": "notice", "placebo_text": "x"}]}, 5.0),
            ("invalid_shape", {**study, "contexts": [{"context": "a", "arm": "placebo", "notice": n}]}, 5.0),
            ("too_few_notice_contexts", {**study, "contexts": [{"context": "a", "arm": "notice", "notice": n}]}, 5.0),
            ("notice_bytes_differ", {**study, "contexts": [
                {"context": "a", "arm": "notice", "notice": n},
                {"context": "b", "arm": "notice", "notice": valid_notice(retention_days=7)},
            ]}, 5.0),
            ("too_few_placebo_contexts", {**study, "contexts": [
                {"context": "a", "arm": "notice", "notice": n},
                {"context": "b", "arm": "notice", "notice": n},
                {"context": "a", "arm": "placebo", "placebo_text": placebo},
            ]}, 5.0),
            ("placebo_bytes_differ", {**study, "contexts": [
                {"context": "a", "arm": "notice", "notice": n},
                {"context": "b", "arm": "notice", "notice": n},
                {"context": "a", "arm": "placebo", "placebo_text": placebo},
                {"context": "b", "arm": "placebo", "placebo_text": placebo[:-1] + "!"},
            ]}, 5.0),
            ("placebo_length_mismatch", {**study, "contexts": [
                {"context": "a", "arm": "notice", "notice": n},
                {"context": "b", "arm": "notice", "notice": n},
                {"context": "a", "arm": "placebo", "placebo_text": "short"},
                {"context": "b", "arm": "placebo", "placebo_text": "short"},
            ]}, 5.0),
        ]
        for code, val, tol in bad_cases:
            with self.subTest(code=code):
                res = on.check_study_notices(val, max_placebo_delta_pct=tol)
                self.assertEqual((res["outcome"], res["code"], res["identical_notice_bytes"]), ("refused", code, False))

    def test_seeded_byte_invariance_property(self) -> None:
        rng = random.Random(362)
        cats = sorted(on.ALLOWED_CATEGORIES)
        for idx in range(200):
            chosen = rng.sample(cats, rng.randint(1, len(cats)))
            days = rng.randint(1, 365)
            n1 = valid_notice(categories=chosen, retention_days=days)
            n2 = valid_notice(categories=chosen, retention_days=days)
            same = on.check_study_notices({
                "format": on.STUDY_FORMAT,
                "study_id": f"s-{idx}",
                "contexts": [
                    {"context": "c1", "arm": "notice", "notice": n1},
                    {"context": "c2", "arm": "notice", "notice": n2},
                ],
            })
            self.assertEqual(same["outcome"], "accepted")
            n3 = valid_notice(categories=chosen, retention_days=days + 1)
            diff = on.check_study_notices({
                "format": on.STUDY_FORMAT,
                "study_id": f"s-{idx}",
                "contexts": [
                    {"context": "c1", "arm": "notice", "notice": n1},
                    {"context": "c2", "arm": "notice", "notice": n3},
                ],
            })
            self.assertEqual((diff["outcome"], diff["code"]), ("refused", "notice_bytes_differ"))

    def test_frozen_fixture_vectors(self) -> None:
        raw: Json = json.loads(FIXTURE.read_text(encoding="utf-8"))
        self.assertEqual(raw["source_kind"], "synthetic_fixture_content")
        for vec in raw["vectors"]:
            with self.subTest(name=vec["name"]):
                got = on.check_notice(vec["input"]) if vec["kind"] == "notice" else on.check_study_notices(vec["input"])
                self.assertEqual(got, vec["expected"])


if __name__ == "__main__":
    unittest.main()
