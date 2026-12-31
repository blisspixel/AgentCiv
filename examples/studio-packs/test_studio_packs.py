"""Tests for the studio packs module, including failure paths."""

from __future__ import annotations

import contextlib
import copy
import hashlib
import io
import json
import tempfile
import threading
import unittest
import wave
from http.server import BaseHTTPRequestHandler, HTTPServer
from pathlib import Path
from typing import Any

import studio_packs as sp


def catalog() -> dict[str, Any]:
    return sp.load_catalog()


def run(*argv: str) -> tuple[int, str, str]:
    out, err = io.StringIO(), io.StringIO()
    with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
        code = sp.main(list(argv))
    return code, out.getvalue(), err.getvalue()


class CatalogTests(unittest.TestCase):
    def test_shipped_catalog_is_valid_and_ascii(self) -> None:
        self.assertEqual(sp.validate_catalog(json.loads(sp.DEFAULT_CATALOG.read_text("utf-8"))), [])
        for path in sp.PACK_DIR.rglob("*"):
            if path.is_file() and path.suffix in {".md", ".json", ".py"}:
                path.read_text("ascii")

    def test_four_packs_and_three_profiles(self) -> None:
        cat = catalog()
        self.assertCountEqual([p["id"] for p in cat["packs"]], [
            "remix-studio", "story-salon", "sketch-bench", "slow-correspondence-salon",
        ])
        self.assertEqual({p["id"] for p in cat["constraint_profiles"]}, {"postcard", "tide", "shelf"})

    def test_invalid_shapes(self) -> None:
        self.assertEqual(sp.validate_catalog([]), ["catalog must be an object"])
        errors = sp.validate_catalog({"format": "x", "packs": [], "constraint_profiles": []})
        self.assertTrue(any("format" in e for e in errors))
        self.assertTrue(any("packs must" in e for e in errors))
        self.assertTrue(any("constraint_profiles must" in e for e in errors))

    def mutate(self, fn: Any) -> list[str]:
        data = copy.deepcopy(catalog())
        fn(data)
        return sp.validate_catalog(data)

    def test_invalid_pack_cases(self) -> None:
        def opt_out(d: dict[str, Any]) -> None:
            d["packs"][0]["opt_in"] = False

        def missing(d: dict[str, Any]) -> None:
            del d["packs"][0]["summary"]

        def bad_charter(d: dict[str, Any]) -> None:
            d["packs"][0]["charter_file"] = "charters/none.md"

        def bad_media(d: dict[str, Any]) -> None:
            d["packs"][0]["attachments"]["media_types"] = ["application/zip"]

        def no_fallback(d: dict[str, Any]) -> None:
            d["packs"][1]["attachments"]["text_fallback"] = False

        def bad_activity(d: dict[str, Any]) -> None:
            d["packs"][0]["activities"] = [{"id": "Bad Id", "name": "a\nb", "description": "x", "launch": "exec", "cmd": "x"}]

        def no_decline(d: dict[str, Any]) -> None:
            d["packs"][0]["allowed_outcomes"] = ["share"]

        def undisclosed(d: dict[str, Any]) -> None:
            d["packs"][0]["starter_examples"][0]["disclosed_example"] = False

        def bad_sample(d: dict[str, Any]) -> None:
            d["packs"][0]["starter_examples"][0]["sample"] = "exe"

        def multiline(d: dict[str, Any]) -> None:
            d["packs"][0]["starter_examples"][1]["text"] = "a\nb"

        def too_many(d: dict[str, Any]) -> None:
            d["packs"][0]["starter_examples"] = d["packs"][0]["starter_examples"] * 3

        def score(d: dict[str, Any]) -> None:
            d["packs"][0]["starter_examples"][0]["score"] = 5

        def dup(d: dict[str, Any]) -> None:
            d["packs"][1]["id"] = d["packs"][0]["id"]

        def not_obj(d: dict[str, Any]) -> None:
            d["packs"].append(5)
            d["constraint_profiles"].append(5)

        def empty_acts(d: dict[str, Any]) -> None:
            d["packs"][0]["activities"] = []
            d["packs"][1]["id"] = "Bad"

        def not_activity(d: dict[str, Any]) -> None:
            d["packs"][0]["activities"] = [3]

        for fn in (opt_out, missing, bad_charter, bad_media, no_fallback, bad_activity, no_decline,
                   undisclosed, bad_sample, multiline, too_many, score, dup, not_obj, empty_acts,
                   not_activity):
            with self.subTest(fn=fn.__name__):
                self.assertTrue(self.mutate(fn), fn.__name__)

    def test_invalid_profile_cases(self) -> None:
        def small(d: dict[str, Any]) -> None:
            d["constraint_profiles"][0]["host_config"]["max_payload_bytes"] = 512

        def lie(d: dict[str, Any]) -> None:
            d["constraint_profiles"][1]["host_config"] = {"max_payload_bytes": 2048}

        def empty_host(d: dict[str, Any]) -> None:
            d["constraint_profiles"][0]["host_config"] = {}

        def enforcement(d: dict[str, Any]) -> None:
            d["constraint_profiles"][0]["enforcement"] = "magic"

        def forced(d: dict[str, Any]) -> None:
            d["constraint_profiles"][0]["opt_in"] = False

        def life(d: dict[str, Any]) -> None:
            d["constraint_profiles"][1]["lifespan"] = 5

        def text(d: dict[str, Any]) -> None:
            d["constraint_profiles"][2]["refusal_text"] = ""

        def missing(d: dict[str, Any]) -> None:
            del d["constraint_profiles"][2]["constrains"]

        def not_dict(d: dict[str, Any]) -> None:
            d["constraint_profiles"][0]["host_config"] = []

        for fn in (small, lie, empty_host, enforcement, forced, life, text, missing, not_dict):
            with self.subTest(fn=fn.__name__):
                self.assertTrue(self.mutate(fn), fn.__name__)

    def test_load_catalog_refuses(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            bad = Path(tmp) / "bad.json"
            with self.assertRaises(sp.StudioError):
                sp.load_catalog(bad)
            bad.write_text("{}", "utf-8")
            with self.assertRaises(sp.StudioError):
                sp.load_catalog(bad)


class SeedTests(unittest.TestCase):
    def test_salon_requires_its_own_opt_in_and_preserves_host_choices(self) -> None:
        name = "slow-correspondence-salon"
        with tempfile.TemporaryDirectory() as tmp:
            out = Path(tmp) / "room"
            code, _, error = run("seed", "--pack", name, "--opt-in", "story-salon", "--out", str(out))
            self.assertEqual(code, 2)
            self.assertIn(name, error)
            self.assertFalse(out.exists())
        cat = catalog()
        pack = sp.get_pack(cat, name)
        self.assertEqual(pack["attachments"], {"needed": False, "media_types": [], "text_fallback": True})
        self.assertTrue(all(p["sample"] is None for p in pack["starter_examples"]))
        files = sp.build_seed(cat, name, [], [name], "Letters", base_config={"retention_seconds": 2592000})
        self.assertEqual(json.loads(files["host-config.json"]), {
            "charter_path": "charter.md", "activities": pack["activities"], "retention_seconds": 2592000,
        })
        self.assertIn(b"Read quietly", files["charter.md"])
        self.assertIn(b"a week later", files["charter.md"])

    def test_opt_out_decline_writes_nothing(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            code, _, err = run("seed", "--pack", "remix-studio", "--profile", "postcard", "--out", tmp + "/s")
            self.assertEqual(code, 2)
            self.assertIn("not opted in", err)
            self.assertIn("declining needs no action", err)
            self.assertFalse((Path(tmp) / "s").exists())
            code, _, err = run("seed", "--pack", "remix-studio", "--profile", "postcard",
                               "--opt-in", "remix-studio", "--out", tmp + "/s")
            self.assertIn("postcard", err)

    def test_seed_writes_bundle(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            out = Path(tmp) / "room"
            base = Path(tmp) / "base.json"
            base.write_text(json.dumps({"attachments": {"directory": "/x"}, "world_id": "w"}), "utf-8")
            code, stdout, _ = run(
                "seed", "--pack", "remix-studio", "--profile", "postcard", "--profile", "shelf",
                "--opt-in", "remix-studio", "--opt-in", "postcard", "--opt-in", "shelf",
                "--room-name", "Lantern", "--base-config", str(base), "--samples", "--out", str(out),
            )
            self.assertEqual(code, 0)
            self.assertIn("Bounded shelf", stdout)
            config = json.loads((out / "host-config.json").read_text("utf-8"))
            self.assertEqual(config["max_payload_bytes"], 1024)
            self.assertEqual(config["attachments"]["directory"], "/x")
            self.assertEqual(config["attachments"]["max_file_bytes"], 262144)
            self.assertEqual(config["activities"][0]["id"], "remix-bench")
            charter = (out / "charter.md").read_text("utf-8")
            self.assertIn("# Lantern", charter)
            self.assertIn("1024 bytes", charter)
            self.assertEqual(
                json.loads((out / "expected.json").read_text("utf-8"))["charter_sha256"],
                hashlib.sha256(charter.encode()).hexdigest(),
            )
            self.assertTrue((out / "sample.png").read_bytes().startswith(b"\x89PNG"))
            code, _, err = run("seed", "--pack", "remix-studio", "--opt-in", "remix-studio", "--out", str(out))
            self.assertEqual(code, 2)
            self.assertIn("already exists", err)

    def test_seed_refusals(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            bad = Path(tmp) / "b.json"
            bad.write_text("[]", "utf-8")
            code, _, err = run("seed", "--pack", "story-salon", "--opt-in", "story-salon",
                               "--base-config", str(bad), "--out", tmp + "/o")
            self.assertEqual(code, 2)
            code, _, err = run("seed", "--pack", "nope", "--opt-in", "nope", "--out", tmp + "/o")
            self.assertIn("unknown pack", err)
        with self.assertRaises(sp.StudioError):
            sp.render_charter(catalog(), "story-salon", (), "a\nb")

    def test_conflicting_profiles(self) -> None:
        cat = copy.deepcopy(catalog())
        other = copy.deepcopy(cat["constraint_profiles"][0])
        other["id"] = "postcard-big"
        other["host_config"]["max_payload_bytes"] = 4096
        cat["constraint_profiles"].append(other)
        with self.assertRaises(sp.StudioError):
            sp.merge_host_config(cat, ["postcard", "postcard-big"])

    def test_samples_are_valid(self) -> None:
        png = sp.make_sample_png()
        self.assertEqual(png, sp.make_sample_png())
        self.assertIn(b"IHDR", png)
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "a.wav"
            path.write_bytes(sp.make_sample_wav())
            with wave.open(str(path)) as handle:
                self.assertEqual(handle.getnframes(), 4000)

    def test_tide_is_charter_only(self) -> None:
        cat = catalog()
        files = sp.build_seed(cat, "story-salon", ["tide"], ["story-salon", "tide"], "R")
        expected = json.loads(files["expected.json"])
        self.assertEqual(expected["unverifiable"], ["tide"])
        self.assertIn("not a host-enforced limit", files["charter.md"].decode())


class ListInspectValidateTests(unittest.TestCase):
    def test_list_inspect(self) -> None:
        code, out, _ = run("list")
        self.assertEqual(code, 0)
        self.assertIn("pack story-salon", out)
        self.assertIn("profile tide", out)
        code, out, _ = run("inspect", "postcard")
        self.assertEqual(json.loads(out)["host_config"], {"max_payload_bytes": 1024})
        self.assertEqual(json.loads(run("inspect", "sketch-bench")[1])["id"], "sketch-bench")
        code, _, err = run("inspect", "nope")
        self.assertEqual(code, 2)

    def test_validate_cli(self) -> None:
        self.assertEqual(run("validate")[0], 0)
        with tempfile.TemporaryDirectory() as tmp:
            bad = Path(tmp) / "c.json"
            bad.write_text("{}", "utf-8")
            code, _, err = run("validate", "--file", str(bad))
            self.assertEqual(code, 1)
            self.assertIn("error:", err)
            code, _, err = run("validate", "--file", str(Path(tmp) / "none.json"))
            self.assertEqual(code, 2)


class _Handler(BaseHTTPRequestHandler):
    document: dict[str, Any] = {}

    def do_GET(self) -> None:  # noqa: N802
        body = json.dumps(self.document).encode()
        if self.path != sp.DISCOVERY_PATH:
            self.send_response(404)
            self.end_headers()
            return
        self.send_response(200)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def log_message(self, format: str, *args: Any) -> None:
        return


class VerifyTests(unittest.TestCase):
    def serve(self, document: dict[str, Any]) -> tuple[HTTPServer, str]:
        handler = type("H", (_Handler,), {"document": document})
        server = HTTPServer(("127.0.0.1", 0), handler)
        thread = threading.Thread(target=server.serve_forever, daemon=True)
        thread.start()
        self.addCleanup(server.server_close)
        self.addCleanup(server.shutdown)
        return server, f"http://127.0.0.1:{server.server_address[1]}"

    def seed(self, tmp: str, profiles: list[str]) -> Path:
        out = Path(tmp) / "seed"
        files = sp.build_seed(catalog(), "remix-studio", profiles, ["remix-studio", *profiles], "R")
        sp.write_seed(files, out)
        return out

    def discovery(self, out: Path, payload: int = 1024, file_bytes: int = 262144) -> dict[str, Any]:
        expected = json.loads((out / "expected.json").read_text("utf-8"))
        return {
            "charter": {"sha256": expected["charter_sha256"]},
            "activities": [{"id": "remix-bench"}],
            "limits": {"max_payload_bytes": payload},
            "attachments": {"max_file_bytes": file_bytes},
        }

    def test_verify_ok_and_unverifiable(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            out = self.seed(tmp, ["postcard", "shelf", "tide"])
            _, url = self.serve(self.discovery(out))
            code, text, _ = run("verify", "--seed", str(out), "--url", url)
            self.assertEqual(code, 0)
            self.assertIn("unverifiable: tide", text)
            self.assertNotIn("mismatch", text)

    def test_verify_mismatch(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            out = self.seed(tmp, ["postcard", "shelf"])
            doc = self.discovery(out, payload=65536, file_bytes=1)
            doc["activities"] = []
            doc["charter"] = None
            _, url = self.serve(doc)
            code, text, _ = run("verify", "--seed", str(out), "--url", url)
            self.assertEqual(code, 1)
            self.assertEqual(text.count("mismatch"), 4)

    def test_verify_missing_sections(self) -> None:
        expected = {"charter_sha256": "a", "activity_ids": [], "unverifiable": [],
                    "max_payload_bytes": 1024, "max_file_bytes": 5}
        checks = sp.verify_discovery({"activities": [], "limits": 1, "attachments": 1}, expected)
        self.assertEqual([c.status for c in checks], ["mismatch", "ok", "mismatch", "mismatch"])

    def test_fetch_refusals(self) -> None:
        for url in ("ftp://127.0.0.1/", "http://", "http://example.com/"):
            with self.assertRaises(sp.StudioError):
                sp.fetch_discovery(url)
        with self.assertRaises(sp.StudioError):
            sp.fetch_discovery("http://127.0.0.1:1/", timeout=1.0)
        _, url = self.serve({})
        _Handler.document = {}
        server = HTTPServer(("127.0.0.1", 0), type("L", (_Handler,), {"document": []}))
        threading.Thread(target=server.serve_forever, daemon=True).start()
        self.addCleanup(server.server_close)
        self.addCleanup(server.shutdown)
        with self.assertRaises(sp.StudioError):
            sp.fetch_discovery(f"http://127.0.0.1:{server.server_address[1]}")

    def test_verify_cli_refuses_remote(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            out = self.seed(tmp, [])
            code, _, err = run("verify", "--seed", str(out), "--url", "http://example.com")
            self.assertEqual(code, 2)
            self.assertIn("loopback", err)


if __name__ == "__main__":
    unittest.main()
