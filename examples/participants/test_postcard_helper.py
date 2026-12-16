"""Tests for the offline AgentCiv postcard starter and validator helper."""
from __future__ import annotations

import json
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import postcard_helper as ph

ROOT = Path(__file__).resolve().parents[2]


def _sample_postcard() -> dict[str, object]:
    return {
        "postcard_version": ph.POSTCARD_VERSION,
        "postcard_id": "6ba7b810-9dad-11d1-80b4-00c04fd430c8",
        "submitted_at": "2026-12-15T00:00:00Z",
        "content_trust": ph.CONTENT_TRUST,
        "outside_systems": ph.OUTSIDE_SYSTEMS,
        "author_handle": "local-room.example",
        "runtime_disclosure": {
            "operator_label": "local-human-operator",
            "model_or_runtime": "local-fixture-test",
            "maintainer_run": False,
        },
        "study_declaration": {
            "setting_and_operator": "Private loopback AgentCiv room run locally.",
            "synthetic_or_seeded": "Empty-room control.",
            "enforced_vs_requested_limits": "Loopback host and payload bounds enforced; untrusted text requested.",
            "observation_and_retention": "Only this exported note was copied out; credentials stayed local.",
            "what_leaving_changes": "Leaving ended the session and did not recall prior copies.",
            "secondary_use_authority": "Operator authorizes public repository disclosure under the repository license.",
        },
        "body": "A bounded, non-private observation from a local room.",
        "copying_terms": "Operator-authorized public postcard under the repository license.",
        "open_questions": ["What stays clear when a reader arrives a week later?"],
    }


class PostcardHelperTests(unittest.TestCase):
    def test_valid_repository_fixture_and_sample_pass(self) -> None:
        fixture = ROOT / "conformance" / "fixtures" / "valid" / "postcard.json"
        loaded = ph.load_json_strict(fixture)
        validated = ph.validate_postcard(loaded)
        self.assertEqual(ph.scan_redaction_risks(validated), [])

        sample = _sample_postcard()
        self.assertEqual(ph.validate_postcard(sample), sample)
        self.assertEqual(ph.scan_redaction_risks(sample), [])

    def test_detached_signature_and_reply_fields_validate(self) -> None:
        sample = _sample_postcard()
        sample["in_reply_to"] = "11111111-2222-3333-4444-555555555555"
        sample["detached_signature"] = {
            "alg": "ed25519+ml-dsa-65",
            "key_id": "a" * 64,
            "pubkey_b64": "AAAA",
            "signature_b64": "BBBB",
        }
        ph.validate_postcard(sample)
        self.assertEqual(ph.scan_redaction_risks(sample), [])

    def test_refuses_schema_violations_and_duplicate_keys(self) -> None:
        base = _sample_postcard()
        bad_cases: list[tuple[object, str]] = [
            ([], "invalid_shape"),
            ({k: v for k, v in base.items() if k != "body"}, "missing_field"),
            ({**base, "extra": True}, "unknown_field"),
            ({**base, "postcard_version": "wrong"}, "unsupported_version"),
            ({**base, "content_trust": "trusted"}, "invalid_content_trust"),
            ({**base, "outside_systems": "granted"}, "invalid_outside_systems"),
            ({**base, "postcard_id": "not-a-uuid"}, "invalid_length"),
            ({**base, "postcard_id": "ZZZZZZZZ-9dad-11d1-80b4-00c04fd430c8"}, "invalid_uuid"),
            ({**base, "submitted_at": "2026-02-30T00:00:00Z"}, "invalid_timestamp"),
            ({**base, "author_handle": "Bad Handle!"}, "invalid_author_handle"),
            ({**base, "open_questions": ["q"] * 6}, "too_many_open_questions"),
            ({**base, "detached_signature": {"alg": "rsa", "key_id": "a" * 64, "pubkey_b64": "AAAA", "signature_b64": "BBBB"}}, "invalid_signature_alg"),
        ]
        for bad, code in bad_cases:
            with self.subTest(code=code):
                with self.assertRaises(ph.PostcardError) as ctx:
                    ph.validate_postcard(bad)
                self.assertEqual(ctx.exception.code, code)

        with tempfile.TemporaryDirectory() as tmp:
            dup = Path(tmp) / "dup.json"
            dup.write_text('{"body": "a", "body": "b"}\n', encoding="utf-8")
            with self.assertRaises(ph.PostcardError) as dup_ctx:
                ph.load_json_strict(dup)
            self.assertEqual(dup_ctx.exception.code, "duplicate_json_key")

    def test_redaction_scanner_flags_tokens_paths_emails_and_placeholders(self) -> None:
        draft = ph.build_starter_postcard(
            author_handle="local-room.example",
            operator_label="local-operator",
            model_or_runtime="human-operator",
        )
        risks = ph.scan_redaction_risks(draft)
        self.assertTrue(any(r.startswith("unedited_placeholder:") for r in risks))

        leaky = _sample_postcard()
        leaky["body"] = (
            "Authorization: Bearer tok_secret1234567890 at C:\\Users\\alice\\room "
            "or /home/alice/notes and alice@example.org"
        )
        leaky_risks = ph.scan_redaction_risks(leaky)
        kinds = {r.split(":", 1)[0] for r in leaky_risks}
        self.assertIn("bearer_header", kinds)
        self.assertIn("api_or_pat_token", kinds)
        self.assertIn("windows_user_path", kinds)
        self.assertIn("posix_home_path", kinds)
        self.assertIn("email_address", kinds)

    def test_cli_init_and_check_round_trip(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            target = Path(tmp) / "2026-12-15-first.json"
            rc = ph.main([
                "init",
                "--output",
                str(target),
                "--author-handle",
                "local-room.example",
                "--operator-label",
                "local-operator",
                "--model-or-runtime",
                "human-operator",
            ])
            self.assertEqual(rc, 0)
            # Unedited starter fails check until placeholders are replaced
            self.assertEqual(ph.main(["check", str(target)]), 1)
            # Refuses overwrite without --force
            self.assertEqual(
                ph.main([
                    "init",
                    "--output",
                    str(target),
                    "--author-handle",
                    "local-room.example",
                    "--operator-label",
                    "local-operator",
                    "--model-or-runtime",
                    "human-operator",
                ]),
                2,
            )
            # Replaced postcard passes check
            target.write_text(json.dumps(_sample_postcard(), indent=2) + "\n", encoding="utf-8")
            self.assertEqual(ph.main(["check", str(target)]), 0)

    def test_trailing_newline_in_id_and_deep_json_are_rejected(self) -> None:
        bad_id = _sample_postcard()
        bad_id["postcard_id"] = "6ba7b810-9dad-11d1-80b4-00c04fd430c8\n"
        with self.assertRaises(ph.PostcardError):
            ph.validate_postcard(bad_id)

        bad_ts = _sample_postcard()
        bad_ts["submitted_at"] = "2026-12-15T00:00:00Z\n"
        with self.assertRaises(ph.PostcardError):
            ph.validate_postcard(bad_ts)

        with tempfile.TemporaryDirectory() as tmp:
            deep = Path(tmp) / "deep.json"
            depth = 80
            deep.write_text('{"a":' * depth + "0" + "}" * depth, encoding="utf-8")
            with self.assertRaises(ph.PostcardError) as raised:
                ph.load_json_strict(deep)
            self.assertEqual(raised.exception.code, "invalid_json")

            nan_file = Path(tmp) / "nan.json"
            nan_file.write_text('{"x": NaN}\n', encoding="utf-8")
            with self.assertRaises(ph.PostcardError) as nan_raised:
                ph.load_json_strict(nan_file)
            self.assertEqual(nan_raised.exception.code, "invalid_json_number")

    def test_init_refuses_dangling_symlink_even_with_force(self) -> None:
        import os

        if not hasattr(os, "symlink"):
            self.skipTest("symlinks unavailable")
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            missing_target = root / "does-not-exist.json"
            dangling = root / "dangling-postcard.json"
            try:
                os.symlink(missing_target, dangling)
            except OSError:
                self.skipTest("symlink creation requires privileges on this host")
            rc = ph.main([
                "init",
                "--output",
                str(dangling),
                "--force",
                "--author-handle",
                "local-room.example",
                "--operator-label",
                "local-operator",
                "--model-or-runtime",
                "human-operator",
            ])
            self.assertEqual(rc, 2)
            self.assertFalse(missing_target.exists())


if __name__ == "__main__":
    unittest.main()
