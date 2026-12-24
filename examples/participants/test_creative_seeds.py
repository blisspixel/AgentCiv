"""Two-host tests for opt-in creative studio seeds and constraint profiles (`#637`, `#638`)."""

from __future__ import annotations

import json
from pathlib import Path
import subprocess
import sys
import unittest

ROOT = Path(__file__).resolve().parents[2]
PARTICIPANTS_DIR = Path(__file__).resolve().parent
HTTP_COMMONS_DIR = ROOT / "examples" / "http-commons"
if str(PARTICIPANTS_DIR) not in sys.path:
    sys.path.insert(0, str(PARTICIPANTS_DIR))
if str(HTTP_COMMONS_DIR) not in sys.path:
    sys.path.insert(0, str(HTTP_COMMONS_DIR))

import creative_seeds as seeds  # noqa: E402
import walk  # noqa: E402


class CreativeSeedsAndProfilesTests(unittest.TestCase):
    host_bin: Path

    @classmethod
    def setUpClass(cls) -> None:
        cls.host_bin = walk.rust_binary()

    def test_synthetic_cc0_sample_assets_and_catalog_shapes(self) -> None:
        png = seeds.sample_png_bytes()
        wav = seeds.sample_wav_bytes()
        self.assertTrue(png.startswith(b"\x89PNG\r\n\x1a\n"))
        self.assertIn(b"IHDR", png)
        self.assertIn(b"IEND", png)
        self.assertTrue(wav.startswith(b"RIFF"))
        self.assertEqual(wav[8:12], b"WAVE")

        catalog = seeds.list_catalog()
        raw_seeds = catalog["seeds"]
        raw_profiles = catalog["profiles"]
        assert isinstance(raw_seeds, list) and isinstance(raw_profiles, list)
        seed_ids = [item["id"] for item in raw_seeds if isinstance(item, dict)]
        profile_ids = [item["id"] for item in raw_profiles if isinstance(item, dict)]
        self.assertEqual(seed_ids, ["audio-visual-remix", "story-poetry-chain", "slow-correspondence-salon"])
        self.assertEqual(profile_ids, ["postcard-tight-bytes", "tide-slow-cadence", "bounded-shelf-curation"])

    def test_all_seeds_and_profiles_on_both_loopback_hosts(self) -> None:
        cases = [
            ("audio-visual-remix", "bounded-shelf-curation", 4096, False),
            ("story-poetry-chain", "postcard-tight-bytes", 1024, True),
            ("slow-correspondence-salon", "tide-slow-cadence", 4096, False),
        ]
        for host_kind in ("python", "rust"):
            for seed_id, profile_id, expected_limit, expect_413 in cases:
                with self.subTest(host=host_kind, seed=seed_id, profile=profile_id):
                    report = seeds.seed_room(
                        seed_id=seed_id,
                        profile_id=profile_id,
                        host=host_kind,
                        host_binary=self.host_bin,
                        include_rust_resources=(host_kind == "rust"),
                    )
                    self.assertEqual(report["format"], seeds.REPORT_FORMAT)
                    self.assertEqual(report["advertised_max_payload_bytes"], expected_limit)
                    self.assertTrue(report["advertised_charter"])
                    self.assertTrue(report["quiet_visit_verified"])
                    self.assertEqual(report["seeded_prompts"], 3)
                    self.assertEqual(report["oversize_rejected_413"], expect_413)

    def test_cli_list_seed_run_and_error_refusals(self) -> None:
        with self.assertRaises(ValueError):
            seeds.seed_room(seed_id="nonexistent")
        with self.assertRaises(ValueError):
            seeds.seed_room(seed_id="story-poetry-chain", profile_id="nonexistent")
        with self.assertRaises(ValueError):
            seeds.seed_room(seed_id="story-poetry-chain", host="invalid")

        list_proc = subprocess.run(
            [sys.executable, str(PARTICIPANTS_DIR / "creative_seeds.py"), "--list"],
            cwd=ROOT,
            capture_output=True,
            text=True,
            timeout=20,
            check=False,
        )
        self.assertEqual(list_proc.returncode, 0)
        self.assertIn("audio-visual-remix", list_proc.stdout)

        run_proc = subprocess.run(
            [
                sys.executable,
                str(PARTICIPANTS_DIR / "creative_seeds.py"),
                "--seed",
                "slow-correspondence-salon",
                "--profile",
                "postcard-tight-bytes",
                "--host",
                "python",
            ],
            cwd=ROOT,
            capture_output=True,
            text=True,
            timeout=40,
            check=False,
        )
        self.assertEqual(run_proc.returncode, 0, run_proc.stderr)
        parsed = json.loads(run_proc.stdout)
        self.assertEqual(parsed["advertised_max_payload_bytes"], 1024)
        self.assertTrue(parsed["oversize_rejected_413"])


if __name__ == "__main__":
    unittest.main()
