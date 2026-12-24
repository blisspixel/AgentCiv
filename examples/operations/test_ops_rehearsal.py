"""Tests for the #675 operational readiness rehearsal helpers."""

from __future__ import annotations

import hashlib
import io
import json
import sys
import tempfile
import unittest
from contextlib import redirect_stdout
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "examples" / "operations"))

import ops_rehearsal  # noqa: E402


class OperationalReadinessTests(unittest.TestCase):
    def test_end_to_end_rehearsal_and_negative_backup_guards(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            work = Path(tmp)
            report = ops_rehearsal.run_rehearsal(work / "e2e")
            d2 = report["deliverable2_encrypted_rotation"]
            d3 = report["deliverable3_https_proxy"]
            d4 = report["deliverable4_clean_install"]
            assert isinstance(d2, dict) and isinstance(d3, dict) and isinstance(d4, dict)
            self.assertTrue(d2["budget_refusal_retained_prior"])
            self.assertTrue(d2["interruption_retained_prior"])
            self.assertTrue(d2["decrypted_gen2_verified"])
            self.assertEqual((d3["range_206"], d3["range_416"], d3["excluded_404"], d3["revoked_401"]), (206, 416, 404, 401))
            self.assertEqual((d3["proxy_limit_413"], d3["host_quota_507"]), (413, 507))
            self.assertTrue(d3["zero_secrets_or_bodies_in_proxy_logs"])
            self.assertTrue(d4["cross_language_rust_to_py_verify"])
            self.assertTrue(d4["cross_language_py_to_rust_verify"])

            # Operator key inside backup directory is refused; tampered ciphertext fails closed.
            bad_dir = work / "backups"
            with self.assertRaises(ValueError):
                ops_rehearsal.generate_backup_key(bad_dir / "operator.key", bad_dir)
            key_path = work / "outside.key"
            key = ops_rehearsal.generate_backup_key(key_path, bad_dir)
            fake_snap = work / "fake-snap"
            fake_snap.mkdir()
            (fake_snap / "manifest.json").write_text(json.dumps({"snapshot_id": "s1", "world_id": "civ:t"}), encoding="utf-8")
            (fake_snap / "payload.bin").write_bytes(b"hello")
            b_rep = ops_rehearsal.encrypted_backup_and_rotate(fake_snap, bad_dir, key_path, budget_bytes=200_000, keep_generations=1)
            bundle = Path(str(b_rep["archive_file"]))
            raw = json.loads(bundle.read_text(encoding="utf-8"))
            raw["ciphertext_sha256"] = hashlib.sha256(b"other").hexdigest()
            tampered = work / "tampered.backup.json"
            tampered.write_text(json.dumps(raw), encoding="utf-8")
            with self.assertRaises(ValueError):
                ops_rehearsal._extract_bundle_tar(tampered, key, work / "out-tamper")

    def test_cli_json_entrypoint(self) -> None:
        buf = io.StringIO()
        with redirect_stdout(buf):
            rc = ops_rehearsal.main(["--json"])
        self.assertEqual(rc, 0)
        parsed = json.loads(buf.getvalue())
        self.assertIn("deliverable4_clean_install", parsed)


if __name__ == "__main__":
    unittest.main()
