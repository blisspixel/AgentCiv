"""Self-contained player controls. CI needs neither a game nor an emulator."""

import hashlib
import io
import json
from contextlib import redirect_stdout, redirect_stderr
from pathlib import Path
import sys
import tempfile
import unittest
from unittest.mock import patch
import comet_frames as cf


class FrameTests(unittest.TestCase):
    def test_same_clock_with_remapped_pad(self) -> None:
        taps = {125: 128, 132: 4, 171: 128, 178: 4, 217: 128}
        for route in cf.ROUTES:
            with (
                patch.object(sys, "argv", ["frames", "--emit", route]),
                redirect_stdout(io.StringIO()) as out,
            ):
                self.assertEqual(cf.main(), 0)
            rows = list(map(json.loads, out.getvalue().splitlines()))
            self.assertEqual(len(rows), 225)
            for frame, row in enumerate(rows[:223], 1):
                mask = 0 if route == "idle" else taps.get(frame, 0)
                if route == "inverted" and mask == 4:
                    mask = 8
                self.assertEqual(
                    row,
                    dict(
                        seq=frame,
                        frame=frame - 1,
                        action=dict(op="advance", frames=1, mask=mask),
                    ),
                )
            self.assertEqual(
                rows[-2:],
                [
                    dict(seq=224, frame=223, action=dict(op="lane_view")),
                    dict(seq=225, frame=223, action=dict(op="leave")),
                ],
            )
        with self.assertRaises(ValueError):
            cf.masks("unknown")

    def test_check_all_frames_and_both_boots(self) -> None:
        with tempfile.TemporaryDirectory() as tmp, patch.dict(cf.DIGESTS):
            root = Path(tmp)
            for route in cf.ROUTES:
                frames = [{"screen_sha256": "a" * 64} for _ in range(223)]
                if route == "inverted":
                    frames[132]["screen_sha256"] = "b" * 64
                rows = [{}, *frames, {}, {}]
                raw = b"".join(json.dumps(row).encode() + b"\n" for row in rows)
                cf.DIGESTS[route] = hashlib.sha256(raw).hexdigest()
                (root / f"{route}-1.jsonl").write_bytes(raw)
                (root / f"{route}-2.jsonl").write_bytes(raw.replace(b"\n", b"\r\n"))
            with (
                patch.object(sys, "argv", ["frames", "--check", tmp]),
                redirect_stdout(io.StringIO()) as out,
            ):
                self.assertEqual(cf.main(), 0)
            report = json.loads(out.getvalue())
            self.assertEqual(
                report["inverted"],
                dict(frames=223, first_difference=133, different_from_normal=1),
            )
            self.assertEqual(report["normal"]["different_from_normal"], 0)
            self.assertIsNone(report["restored"]["first_difference"])
            second = root / "inverted-2.jsonl"
            second.write_bytes((root / "normal-1.jsonl").read_bytes())
            with self.assertRaisesRegex(ValueError, "inverted differs"):
                cf.compare(root)
            second.write_bytes(b"x" * 128001)
            with self.assertRaisesRegex(ValueError, "oversized"):
                cf.compare(root)
            second.unlink()
            with (
                patch.object(sys, "argv", ["frames", "--check", tmp]),
                redirect_stderr(io.StringIO()),
            ):
                self.assertEqual(cf.main(), 1)

    def test_incomplete_reviewed_trace(self) -> None:
        with (
            patch.object(cf, "pictures", return_value=["abc"]),
            self.assertRaisesRegex(ValueError, "incomplete"),
        ):
            cf.compare(Path("."))
