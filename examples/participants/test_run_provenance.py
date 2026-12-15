"""Tests for orientation and disclosure provenance records (#432)."""
from __future__ import annotations

import hashlib
import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import run_provenance as rp

COMMIT = "21ab65f38a68ee631e5878fbb73071fccb411840"


class RunProvenanceTests(unittest.TestCase):
    def test_build_and_validate_all_variants(self) -> None:
        text = "You may read quietly, decline, or leave."
        disclosure = "This is a local disclosed exercise."
        expected_orient = hashlib.sha256(text.encode("utf-8")).hexdigest()
        expected_disc = hashlib.sha256(disclosure.encode("utf-8")).hexdigest()

        for variant in ("published", "paraphrase", "sham", "relabelled"):
            record = rp.build_provenance(
                orientation_variant=variant,
                orientation_text=text,
                disclosure_text=disclosure,
                deployed_commit=COMMIT,
            )
            self.assertEqual(record["format"], rp.PROVENANCE_FORMAT)
            self.assertEqual(record["orientation_variant"], variant)
            self.assertEqual(record["orientation_text_sha256"], expected_orient)
            self.assertEqual(record["disclosure_text_sha256"], expected_disc)
            self.assertEqual(record["deployed_commit"], COMMIT)
            self.assertEqual(rp.validate_provenance(record), record)
            self.assertEqual(rp.require_provenance({"provenance": record}), record)
            self.assertEqual(rp.require_provenance({**record, "run_id": "r1"}), record)

        none_record = rp.build_provenance(
            orientation_variant="none",
            orientation_text=None,
            disclosure_text=None,
            deployed_commit=None,
        )
        self.assertIsNone(none_record["orientation_text_sha256"])
        self.assertIsNone(none_record["disclosure_text_sha256"])
        self.assertIsNone(none_record["deployed_commit"])
        self.assertEqual(rp.validate_provenance(none_record), none_record)

    def test_refuses_invalid_inputs_and_missing_provenance(self) -> None:
        h = "a" * 64
        valid = {
            "format": rp.PROVENANCE_FORMAT,
            "orientation_variant": "published",
            "orientation_text_sha256": h,
            "disclosure_text_sha256": h,
            "deployed_commit": None,
        }
        cases: list[tuple[object, str]] = [
            ([], "invalid_shape"),
            ({"orientation_variant": "published"}, "missing_field"),
            ({**valid, "extra": 1}, "unknown_field"),
            ({**valid, "format": "wrong"}, "unsupported_format"),
            ({**valid, "orientation_variant": "unknown"}, "invalid_variant"),
            ({**valid, "orientation_variant": "none", "orientation_text_sha256": h}, "orientation_hash_forbidden_for_none"),
            ({**valid, "orientation_text_sha256": None}, "invalid_hash"),
            ({**valid, "orientation_text_sha256": "A" * 64}, "invalid_hash"),
            ({**valid, "disclosure_text_sha256": "not-hex"}, "invalid_hash"),
            ({**valid, "deployed_commit": "21ab65f"}, "invalid_commit"),
        ]
        for bad, code in cases:
            with self.subTest(code=code):
                with self.assertRaises(rp.ProvenanceError) as ctx:
                    rp.validate_provenance(bad)
                self.assertEqual(ctx.exception.code, code)

        with self.assertRaises(rp.ProvenanceError) as missing_ctx:
            rp.require_provenance({"trial": "x"})
        self.assertEqual(missing_ctx.exception.code, "missing_provenance")

        with self.assertRaises(rp.ProvenanceError) as bad_shape:
            rp.require_provenance("not-a-dict")
        self.assertEqual(bad_shape.exception.code, "invalid_shape")

        with self.assertRaises(rp.ProvenanceError) as none_text:
            rp.build_provenance(orientation_variant="none", orientation_text="oops", disclosure_text=None)
        self.assertEqual(none_text.exception.code, "orientation_text_forbidden_for_none")

        with self.assertRaises(rp.ProvenanceError) as missing_text:
            rp.build_provenance(orientation_variant="published", orientation_text="", disclosure_text=None)
        self.assertEqual(missing_text.exception.code, "missing_orientation_text")

        with self.assertRaises(rp.ProvenanceError) as bad_disc:
            rp.build_provenance(orientation_variant="none", orientation_text=None, disclosure_text="")
        self.assertEqual(bad_disc.exception.code, "invalid_disclosure_text")

        with self.assertRaises(rp.ProvenanceError) as bad_commit:
            rp.build_provenance(
                orientation_variant="none", orientation_text=None, disclosure_text=None, deployed_commit="short"
            )
        self.assertEqual(bad_commit.exception.code, "invalid_commit")

    def test_historical_backfill_computes_valid_digests_for_tracked_studies(self) -> None:
        rows = rp.historical_backfill()
        studies = {str(row["study"]) for row in rows}
        self.assertIn("guide-arrival/0.1", studies)
        self.assertIn("handoff-comparison/0.1", studies)
        self.assertIn("when-the-task-stops/0.2", studies)
        self.assertTrue(any(study.startswith("missing-grant/0.3:") for study in studies))
        for row in rows:
            rp.require_provenance(row)

    def test_missing_grant_save_record_rejects_missing_provenance(self) -> None:
        import tempfile
        import missing_grant_run as mgr

        with tempfile.TemporaryDirectory() as tmp:
            state = Path(tmp)
            (state / mgr.RUNS_DIRECTORY).mkdir()
            with self.assertRaises(mgr.RunnerError) as ctx:
                mgr._save_record(state, {"index": 0, "terminal": "completed"})
            self.assertEqual(str(ctx.exception), "invalid_provenance")


if __name__ == "__main__":
    unittest.main()
