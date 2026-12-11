import hashlib
import io
import json
import sys
import tempfile
import unittest
from contextlib import redirect_stderr, redirect_stdout
from pathlib import Path
from unittest.mock import patch

import check_score


class ScoreCueTests(unittest.TestCase):
    def setUp(self) -> None:
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name)
        self.pixel_bytes = b"synthetic screen fixture"
        self.digest = hashlib.sha256(self.pixel_bytes).hexdigest()
        self.greeting = {"v": 1, "cart": "comet_dispatch", "region": "NTSC",
                         "paced": False, "frame": 0, "next_seq": 1, "rom_sha256": check_score.ROM}

    def trace(self, name: str, **fields: object) -> Path:
        record = {"seq": 13, "frame": 323, "screen_sha256": self.digest, **fields}
        lines = [self.greeting, *([{}] * 12), record, {}]
        path = self.root / name
        path.write_text("\n".join(map(json.dumps, lines)), encoding="utf-8")
        return path

    def test_only_the_picture_grounded_boolean_is_emitted(self) -> None:
        screen = self.trace("screen", png_hex=self.pixel_bytes.hex())
        for visible, match in [("30/30", True), ("00/30", False)]:
            with self.subTest(visible=visible), patch.dict(check_score.PICTURES, {"test": (self.digest, visible)}):
                cue = self.trace("cue", lanes={"score_matches_target": match, "other": "unreviewed"})
                self.assertEqual(check_score.check("test", screen, cue), visible)
                for wrong in [not match, int(match), None]:
                    cue = self.trace("cue", lanes={"score_matches_target": wrong})
                    with self.assertRaisesRegex(ValueError, "disagrees"):
                        check_score.check("test", screen, cue)

    def test_stale_or_unbound_observations_fail(self) -> None:
        cue = self.trace("cue", lanes={"score_matches_target": True})
        with patch.dict(check_score.PICTURES, {"test": (self.digest, "30/30")}):
            cases: list[tuple[dict[str, object], str]] = [
                ({"frame": 322}, "frame 323"),
                ({"seq": 12}, "sequence 13"),
                ({"png_hex": b"other".hex()}, "screen bytes"),
                ({"screen_sha256": "f" * 64}, "same inspected picture"),
            ]
            for fields, reason in cases:
                with self.subTest(fields=fields):
                    screen = self.trace("screen", **{"png_hex": self.pixel_bytes.hex(), **fields})
                    with self.assertRaisesRegex(ValueError, reason):
                        check_score.check("test", screen, cue)
            screen = self.trace("screen", png_hex=self.pixel_bytes.hex())
            stale: list[dict[str, object]] = [{"frame": 322}, {"screen_sha256": "f" * 64}]
            for fields in stale:
                cue = self.trace("cue", lanes={"score_matches_target": True}, **fields)
                with self.assertRaises(ValueError):
                    check_score.check("test", screen, cue)
            self.greeting["rom_sha256"] = "0" * 64
            with self.assertRaisesRegex(ValueError, "build"):
                check_score.check("test", screen, self.trace("cue"))

    def test_cli_emits_no_hint_on_failure(self) -> None:
        screen = self.trace("screen", png_hex=self.pixel_bytes.hex())
        cue = self.trace("cue", lanes={"score_matches_target": True})
        argv = ["check_score.py", "route", str(screen), str(cue)]
        with patch.object(sys, "argv", argv), patch.dict(check_score.PICTURES, {"route": (self.digest, "30/30")}):
            stdout = io.StringIO()
            with redirect_stdout(stdout):
                self.assertEqual(check_score.main(), 0)
            self.assertEqual(stdout.getvalue(), "Frame 323 visible score: 30/30\n")
            for data, reason in [(b"", "14 replies"), (b" " * 512_001, "size limit")]:
                screen.write_bytes(data)
                stdout, stderr = io.StringIO(), io.StringIO()
                with redirect_stdout(stdout), redirect_stderr(stderr):
                    self.assertEqual(check_score.main(), 1)
                self.assertEqual(stdout.getvalue(), "")
                self.assertIn(reason, stderr.getvalue())
