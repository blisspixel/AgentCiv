"""Tests for the #675 operational readiness rehearsal helpers."""

from __future__ import annotations

from contextlib import redirect_stdout
import hashlib
import io
import json
import os
from pathlib import Path
import struct
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch
import urllib.error
import urllib.request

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
            audio = report["deliverable4_audio_rehearsal"]
            assert isinstance(d2, dict) and isinstance(d3, dict) and isinstance(d4, dict) and isinstance(audio, dict)
            self.assertTrue(d2["budget_refusal_retained_prior"])
            self.assertTrue(d2["interruption_retained_prior"])
            self.assertTrue(d2["decrypted_gen2_verified"])
            self.assertEqual((d3["range_206"], d3["range_416"], d3["excluded_404"], d3["revoked_401"]), (206, 416, 404, 401))
            self.assertEqual((d3["proxy_limit_413"], d3["host_quota_507"]), (413, 507))
            self.assertTrue(d3["zero_secrets_or_bodies_in_proxy_logs"])
            self.assertTrue(d4["cross_language_rust_to_py_verify"])
            self.assertTrue(d4["cross_language_py_to_rust_verify"])

            # Verify Deliverable 4 timed audio receipts (transport, decode_render, native_playback).
            fixture = audio["fixture"]
            transport = audio["transport"]
            decode_render = audio["decode_render"]
            native = audio["native_playback"]
            self.assertFalse(fixture["padded_id3"])
            self.assertEqual(fixture["encoding"], "riff_wave_pcm_s16le")
            self.assertEqual(fixture["sample_rate_hz"], 8000)
            self.assertEqual(transport["status"], "verified")
            self.assertTrue(transport["audience_enforced"])
            self.assertEqual(transport["excluded_reader_refusal_code"], "file_unavailable")
            self.assertTrue(transport["restart_conversation_reopened"])
            self.assertTrue(transport["restart_no_fetch_on_open"])
            self.assertTrue(transport["restart_no_autoplay_on_open"])
            self.assertEqual(transport["restart_open_attachment_requests"], 0)
            self.assertTrue(transport["deliberate_download_after_restart"])
            self.assertTrue(transport["interrupted_download_preserves_conversation"])
            proxy_rng = transport["proxy_audio_byte_ranges"]
            self.assertEqual(
                (
                    proxy_rng["header_range_206"],
                    proxy_rng["moment_1_range_206"],
                    proxy_rng["moment_2_range_206"],
                    proxy_rng["moment_3_range_206"],
                    proxy_rng["suffix_range_206"],
                    proxy_rng["unsatisfiable_range_416"],
                    proxy_rng["excluded_reader_404"],
                    proxy_rng["unauthenticated_401"],
                    proxy_rng["revoked_reader_401"],
                ),
                (206, 206, 206, 206, 206, 416, 404, 401, 401),
            )
            self.assertTrue(proxy_rng["zero_secrets_or_bodies_in_proxy_logs"])

            self.assertEqual(decode_render["status"], "verified")
            self.assertTrue(decode_render["sha256_verified_before_decode"])
            self.assertTrue(decode_render["pause_resume_verified"])
            self.assertTrue(decode_render["seek_verified_in_decoder"])
            self.assertTrue(decode_render["cancel_mid_playback_verified"])
            self.assertTrue(decode_render["conversation_intact_after_cancel_and_failure"])
            self.assertEqual(decode_render["moments_verified"]["start"]["dominant_hz"], 500.0)
            self.assertIsNone(decode_render["moments_verified"]["pause_resume_boundary"]["dominant_hz"])
            self.assertEqual(decode_render["moments_verified"]["middle"]["dominant_hz"], 1100.0)
            self.assertIsNone(decode_render["moments_verified"]["silence_2"]["dominant_hz"])
            self.assertEqual(decode_render["moments_verified"]["end"]["dominant_hz"], 1700.0)
            self.assertEqual(
                decode_render["proxy_range_pcm_verified"],
                {"moment_1_dominant_hz": 500.0, "moment_2_dominant_hz": 1100.0, "moment_3_dominant_hz": 1700.0},
            )
            self.assertIn(native["status"], ("skipped_headless", "unsupported"))
            self.assertFalse(native["audible_output_verified"])
            self.assertTrue(native["decoder_construction_only_insufficient"])
            self.assertEqual(native["missing_native_controls"], ["pause_resume", "seek"])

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

    def test_backup_refuses_before_body_reads_or_encryption(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            key_path = root / "operator.key"
            archive = root / "archive"
            key = ops_rehearsal.generate_backup_key(key_path, archive)
            snapshot = root / "snapshot"
            snapshot.mkdir()
            manifest = snapshot / "manifest.json"
            objects = snapshot / "objects"
            objects.mkdir()
            payload = objects / ("a" * 99)
            payload.write_bytes(b"x" * 513)
            manifest.write_text(json.dumps({"snapshot_id": "one", "world_id": "civ:test"}), encoding="utf-8")
            first = ops_rehearsal.encrypted_backup_and_rotate(snapshot, archive, key_path, 200_000)
            prior = Path(first["archive_file"])
            original = prior.read_bytes()
            manifest.write_text(json.dumps({"snapshot_id": "two", "world_id": "civ:test"}), encoding="utf-8")
            collision = archive / f".staging-two-{os.getpid()}.tmp"
            collision.write_bytes(b"other writer")
            with self.assertRaises(FileExistsError):
                ops_rehearsal.encrypted_backup_and_rotate(snapshot, archive, key_path, 200_000)
            self.assertEqual(collision.read_bytes(), b"other writer")
            collision.unlink()
            valid = manifest.read_bytes()
            for bad in ["", ".", "..", "nested/file", "x" * 65, None]:
                manifest.write_text(json.dumps({"snapshot_id": bad, "world_id": "civ:test"}), encoding="utf-8")
                with self.assertRaisesRegex(ValueError, "invalid snapshot id"):
                    ops_rehearsal.encrypted_backup_and_rotate(snapshot, archive, key_path, 200_000)
            manifest.write_bytes(valid)
            exact = len(original) + first["peak_projected_bytes"]

            with patch("tarfile.TarFile.addfile", side_effect=AssertionError("read snapshot body")), patch.object(
                ops_rehearsal, "AESGCM", side_effect=AssertionError("started encryption")
            ):
                with self.assertRaisesRegex(RuntimeError, "backup_budget_exceeded"):
                    ops_rehearsal.encrypted_backup_and_rotate(snapshot, archive, key_path, exact - 1)
                with payload.open("wb") as f:
                    f.truncate(ops_rehearsal.MAX_REHEARSAL_TAR_BYTES)
                with self.assertRaisesRegex(RuntimeError, "backup_demo_limit"):
                    ops_rehearsal.encrypted_backup_and_rotate(snapshot, archive, key_path, 2**34)
                header = manifest.read_bytes()
                manifest.write_bytes(header + b" " * ops_rehearsal.MAX_MANIFEST_BYTES)
                with self.assertRaisesRegex(RuntimeError, "backup_demo_limit: manifest"):
                    ops_rehearsal.encrypted_backup_and_rotate(snapshot, archive, key_path, 2**34)
                manifest.write_bytes(header)

            self.assertEqual(list(archive.iterdir()), [prior])
            self.assertEqual(prior.read_bytes(), original)
            restored = ops_rehearsal._extract_bundle_tar(prior, key, root / "restored")
            self.assertEqual((restored / "objects" / payload.name).read_bytes(), b"x" * 513)
            payload.write_bytes(b"x" * 513)
            second = ops_rehearsal.encrypted_backup_and_rotate(snapshot, archive, key_path, exact)
            self.assertEqual(second["peak_projected_bytes"], exact)
            self.assertEqual(second["pruned_backups"], [prior.name])

    def test_audio_fixture_decoder_player_and_failure_guards(self) -> None:
        wav_bytes, moments = ops_rehearsal.make_timed_pcm_wav()
        wav_sha = hashlib.sha256(wav_bytes).hexdigest()
        self.assertTrue(wav_bytes.startswith(b"RIFF"))
        self.assertFalse(wav_bytes.startswith(b"ID3"))
        self.assertEqual(len(wav_bytes), 44 + 20_000 * 2)
        self.assertEqual([m.name for m in moments], ["start", "silence_1", "middle", "silence_2", "end"])

        decoded = ops_rehearsal.decode_pcm_wav(wav_bytes, expected_sha256=wav_sha)
        self.assertEqual(decoded.sample_rate_hz, 8000)
        self.assertEqual(len(decoded.samples), 20_000)

        # Negative container, slice, and state-transition guards.
        with self.assertRaises(ValueError):
            ops_rehearsal.make_timed_pcm_wav(moment_seconds=0.0)
        with self.assertRaises(ValueError):
            ops_rehearsal._encode_pcm_wav([])
        with self.assertRaises(ValueError):
            ops_rehearsal._encode_pcm_wav([0, 1], sample_rate=0)
        with self.assertRaises(ValueError):
            ops_rehearsal.measure_pcm_window([])
        with self.assertRaises(ValueError):
            ops_rehearsal.measure_raw_pcm_slice(b"\x00\x01\x02")
        with self.assertRaises(ValueError):
            ops_rehearsal.decode_pcm_wav(b"ID3\x03\x00\x00\x00\x00\x00\x04\x00\x00\x00\x00")
        with self.assertRaises(ValueError):
            ops_rehearsal.decode_pcm_wav(wav_bytes + b"\x00")

        stereo_buf = io.BytesIO()
        import wave
        with wave.open(stereo_buf, "wb") as wf:
            wf.setnchannels(2)
            wf.setsampwidth(2)
            wf.setframerate(8000)
            wf.writeframes(struct.pack("<4h", 10, 20, 30, 40))
        with self.assertRaises(ValueError):
            ops_rehearsal.decode_pcm_wav(stereo_buf.getvalue())

        player = ops_rehearsal.DecodedPcmPlayer(decoded)
        with self.assertRaises(ValueError):
            player.pause()
        with self.assertRaises(ValueError):
            player.resume()
        with self.assertRaises(ValueError):
            player.render_frames(0)
        with self.assertRaises(ValueError):
            player.seek(-0.1)
        with self.assertRaises(ValueError):
            player.seek(99.0)
        player.play()
        player.seek(2.0)
        self.assertGreater(len(player.render_frames(4000)), 0)
        self.assertEqual(player.state, "completed")
        # Seeking backward from completed resumes playability cleanly.
        player.seek(1.0)
        self.assertEqual(player.state, "playing")
        player.cancel()
        with self.assertRaises(ValueError):
            player.play()
        with self.assertRaises(ValueError):
            player.seek(0.0)

        # Compatibility helper make_pcm_wav produces valid playable PCM WAV.
        compat_wav = ops_rehearsal.make_pcm_wav(800, seed="studio-chime")
        compat_decoded = ops_rehearsal.decode_pcm_wav(compat_wav)
        self.assertEqual(len(compat_decoded.samples), 800)

    def test_native_playback_probe_honest_states_and_proxy_invalid_length(self) -> None:
        wav_bytes, _ = ops_rehearsal.make_timed_pcm_wav()
        with patch.dict(os.environ, {"CI": "true"}, clear=False):
            headless_rep = ops_rehearsal.probe_native_playback(wav_bytes, enable_native_playback=True)
            self.assertEqual(headless_rep["status"], "skipped_headless")
            self.assertFalse(headless_rep["audible_output_verified"])

        # Simulate an interactive non-headless desktop environment to test missing/failing/succeeding desktop binary.
        clean_env = {k: v for k, v in os.environ.items() if k not in ("CI", "GITHUB_ACTIONS", "AGENTCIV_HEADLESS")}
        clean_env["DISPLAY"] = ":0"
        with patch.dict(os.environ, clean_env, clear=True):
            missing_rep = ops_rehearsal.probe_native_playback(
                wav_bytes,
                desktop_bin=Path("nonexistent-agentciv-desktop-bin"),
                enable_native_playback=True,
            )
            self.assertEqual(missing_rep["status"], "unsupported")
            self.assertFalse(missing_rep["sink_invoked"])

            with patch.object(subprocess, "run") as mock_run:
                mock_run.return_value = subprocess.CompletedProcess(["desk"], 1, b"", b"no sink")
                fail_rep = ops_rehearsal.probe_native_playback(
                    wav_bytes,
                    desktop_bin=Path(__file__),
                    enable_native_playback=True,
                )
                self.assertEqual(fail_rep["status"], "unsupported")
                self.assertTrue(fail_rep["sink_invoked"])
                self.assertFalse(fail_rep["audible_output_verified"])

                mock_run.return_value = subprocess.CompletedProcess(["desk"], 0, b"", b"")
                ok_rep = ops_rehearsal.probe_native_playback(
                    wav_bytes,
                    desktop_bin=Path(__file__),
                    enable_native_playback=True,
                )
                self.assertEqual(ok_rep["status"], "sink_completed")
                self.assertTrue(ok_rep["sink_invoked"])
                self.assertFalse(ok_rep["audible_output_verified"])

        # Verify LoopbackHttpObserver handles invalid Content-Length (400) and proxy_body_too_large (413).
        obs = ops_rehearsal.LoopbackHttpObserver("http://127.0.0.1:9", max_request_bytes=16, rewrite_discovery_origin=False)
        origin = obs.start()
        try:
            req_bad = urllib.request.Request(
                f"{origin}/submit",
                data=b"abc",
                method="POST",
                headers={"Content-Length": "not-an-int"},
            )
            with self.assertRaises(urllib.error.HTTPError) as ctx_400:
                urllib.request.urlopen(req_bad, timeout=5)
            self.assertEqual(ctx_400.exception.code, 400)
            ctx_400.exception.close()

            req_413 = urllib.request.Request(
                f"{origin}/submit",
                data=b"X" * 32,
                method="POST",
            )
            with self.assertRaises(urllib.error.HTTPError) as ctx_413:
                urllib.request.urlopen(req_413, timeout=5)
            self.assertEqual(ctx_413.exception.code, 413)
            ctx_413.exception.close()
        finally:
            obs.stop()

    def test_cli_json_entrypoint(self) -> None:
        buf = io.StringIO()
        with redirect_stdout(buf):
            rc = ops_rehearsal.main(["--json"])
        self.assertEqual(rc, 0)
        parsed = json.loads(buf.getvalue())
        self.assertIn("deliverable4_clean_install", parsed)
        self.assertIn("deliverable4_audio_rehearsal", parsed)


if __name__ == "__main__":
    unittest.main()
