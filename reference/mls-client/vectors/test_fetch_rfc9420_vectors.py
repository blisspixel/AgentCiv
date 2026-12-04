"""Offline tests for the pinned RFC 9420 vector fetch helper; no network access."""

from __future__ import annotations

import hashlib
import importlib.util
import io
import json
import shutil
import sys
import tempfile
import unittest
import urllib.error
from contextlib import redirect_stderr, redirect_stdout
from pathlib import Path
from typing import Any
from unittest import mock

MODULE_PATH = Path(__file__).resolve().parent / "fetch_rfc9420_vectors.py"


def load_module() -> Any:
    spec = importlib.util.spec_from_file_location("agentciv_fetch_rfc9420_vectors", MODULE_PATH)
    assert spec is not None and spec.loader is not None
    module = importlib.util.module_from_spec(spec)
    sys.modules[spec.name] = module
    spec.loader.exec_module(module)
    return module


fetcher = load_module()

BODY_A = json.dumps([{"cipher_suite": 1, "n": 0}, {"cipher_suite": 2}, {"cipher_suite": 1}]).encode()
BODY_B = json.dumps([{"cipher_suite": 3}, {"cipher_suite": 1}]).encode()


def entry(name: str, body: bytes, cases: int, suite_cases: int, url: str | None = None) -> dict[str, Any]:
    return {
        "name": name,
        "url": url or f"https://example.test/{name}",
        "sha256": hashlib.sha256(body).hexdigest(),
        "bytes": len(body),
        "cases": cases,
        "suite_cases": suite_cases,
    }


class Fixture:
    def __init__(self, files: list[dict[str, Any]] | None = None) -> None:
        self.temp = tempfile.TemporaryDirectory()
        self.root = Path(self.temp.name)
        self.checkout = self.root / "checkout"
        self.checkout.mkdir()
        self.manifest = self.root / "source.json"
        if files is None:
            files = [entry("a.json", BODY_A, 3, 2), entry("b.json", BODY_B, 2, 1)]
        self.manifest.write_text(json.dumps({"cipher_suite": 1, "files": files}), encoding="utf-8")
        self.bodies = {"https://example.test/a.json": BODY_A, "https://example.test/b.json": BODY_B}
        self.requests: list[tuple[str, int]] = []
        self.sleeps: list[float] = []

    def fetch(self, url: str, limit: int) -> bytes:
        self.requests.append((url, limit))
        return self.bodies[url][:limit]

    def run(self, output: Path | None) -> Path:
        with redirect_stdout(io.StringIO()):
            result: Path = fetcher.run(
                output,
                fetch=self.fetch,
                sleep=self.sleeps.append,
                manifest_path=self.manifest,
                checkout=self.checkout,
            )
        return result

    def close(self) -> None:
        self.temp.cleanup()


class FetchTests(unittest.TestCase):
    def setUp(self) -> None:
        self.fixture = Fixture()
        self.addCleanup(self.fixture.close)

    def test_the_committed_manifest_pins_https_urls_at_one_commit(self) -> None:
        manifest = fetcher.load_manifest()
        self.assertEqual(manifest.cipher_suite, 1)
        self.assertEqual(
            [vector.name for vector in manifest.files],
            ["passive-client-welcome.json", "passive-client-handling-commit.json"],
        )
        source = json.loads(fetcher.MANIFEST.read_text(encoding="utf-8"))
        for vector in manifest.files:
            self.assertTrue(vector.url.startswith("https://raw.githubusercontent.com/mlswg/"))
            self.assertIn(source["upstream_commit"], vector.url)
            self.assertTrue(vector.url.endswith("/test-vectors/" + vector.name))
            self.assertEqual(len(vector.sha256), 64)
        self.assertEqual(sum(vector.suite_cases for vector in manifest.files), 21)

    def test_verified_originals_are_written_outside_the_checkout(self) -> None:
        output = self.fixture.root / "out"
        target = self.fixture.run(output)
        self.assertEqual(target, output.resolve())
        self.assertEqual((target / "a.json").read_bytes(), BODY_A)
        self.assertEqual((target / "b.json").read_bytes(), BODY_B)
        self.assertEqual(sorted(path.name for path in target.iterdir()), ["a.json", "b.json"])
        # Each request reads one byte past the expected size so a longer body is detected.
        self.assertEqual(self.fixture.requests[0], ("https://example.test/a.json", len(BODY_A) + 1))

    def test_default_output_is_a_new_temporary_directory(self) -> None:
        target = self.fixture.run(None)
        self.addCleanup(shutil.rmtree, target)
        self.assertTrue(target.name.startswith("agentciv-mls-vectors-"))
        self.assertEqual((target / "b.json").read_bytes(), BODY_B)

    def test_an_output_inside_the_checkout_is_refused(self) -> None:
        for output in (self.fixture.checkout, self.fixture.checkout / "target" / "vectors"):
            with self.assertRaisesRegex(fetcher.Refused, "inside the checkout"):
                self.fixture.run(output)
        self.assertEqual(self.fixture.requests, [])

    def test_size_and_digest_mismatches_are_refused_without_retry(self) -> None:
        url = "https://example.test/a.json"
        for body, reason in (
            (BODY_A[:-1], "expected .* bytes, got"),
            (BODY_A + b" ", "or more"),
            (BODY_A.replace(b'"n": 0', b'"n": 9'), "SHA-256"),
        ):
            self.fixture.bodies[url] = body
            self.fixture.requests.clear()
            with self.assertRaisesRegex(fetcher.Refused, reason):
                self.fixture.run(self.fixture.root / "out")
            self.assertEqual(len(self.fixture.requests), 1)
        self.assertFalse((self.fixture.root / "out" / "a.json").exists())

    def test_transport_failures_are_retried_a_bounded_number_of_times(self) -> None:
        vector = fetcher.load_manifest(self.fixture.manifest).files[0]
        failures = [urllib.error.URLError("reset"), TimeoutError("slow")]

        def flaky(url: str, limit: int) -> bytes:
            if failures:
                raise failures.pop(0)
            return BODY_A

        sleeps: list[float] = []
        self.assertEqual(fetcher.fetch_verified(vector, flaky, sleeps.append), BODY_A)
        self.assertEqual(sleeps, [2.0, 4.0])

        calls: list[str] = []

        def down(url: str, limit: int) -> bytes:
            calls.append(url)
            raise urllib.error.HTTPError(url, 503, "unavailable", {}, None)  # type: ignore[arg-type]

        sleeps.clear()
        with self.assertRaisesRegex(fetcher.Refused, "failed after 3 attempts .*HTTPError"):
            fetcher.fetch_verified(vector, down, sleeps.append)
        self.assertEqual(len(calls), 3)
        self.assertEqual(sleeps, [2.0, 4.0])

    def test_filter_counts_must_match_the_manifest(self) -> None:
        vector = fetcher.load_manifest(self.fixture.manifest).files[0]
        self.assertEqual(len(fetcher.select_suite(BODY_A, vector, 1)), 2)
        with self.assertRaisesRegex(fetcher.Refused, "filter selected 0"):
            fetcher.select_suite(BODY_A, vector, 7)
        with self.assertRaisesRegex(fetcher.Refused, "array of 3"):
            fetcher.select_suite(b'{"cipher_suite": 1}', vector, 1)
        with self.assertRaisesRegex(fetcher.Refused, "array of 3"):
            fetcher.select_suite(b"[]", vector, 1)

    def test_bad_manifests_are_refused(self) -> None:
        for files, reason in (
            ([entry("a.json", BODY_A, 3, 2, url="http://example.test/a.json")], "non-HTTPS"),
            ([entry("../a.json", BODY_A, 3, 2)], "file name"),
            ([entry("..", BODY_A, 3, 2)], "file name"),
            ([], "no files"),
        ):
            fixture = Fixture(files)
            self.addCleanup(fixture.close)
            with self.assertRaisesRegex(fetcher.Refused, reason):
                fetcher.load_manifest(fixture.manifest)

    def test_https_fetch_reads_at_most_the_limit(self) -> None:
        response = mock.MagicMock()
        response.__enter__.return_value.read.return_value = b"abc"
        with mock.patch.object(fetcher.urllib.request, "urlopen", return_value=response) as urlopen:
            self.assertEqual(fetcher.https_fetch("https://example.test/a.json", 4), b"abc")
        request = urlopen.call_args.args[0]
        self.assertEqual(request.full_url, "https://example.test/a.json")
        self.assertEqual(urlopen.call_args.kwargs["timeout"], fetcher.TIMEOUT_SECONDS)
        response.__enter__.return_value.read.assert_called_once_with(4)

    def test_main_prints_the_directory_or_refuses(self) -> None:
        output = self.fixture.root / "main-out"
        stdout = io.StringIO()
        with mock.patch.object(fetcher, "run", return_value=output) as run, redirect_stdout(stdout):
            self.assertEqual(fetcher.main(["--output", str(output)]), 0)
        run.assert_called_once_with(output)
        self.assertIn(f"{fetcher.ENV_NAME}={output}", stdout.getvalue())

        stderr = io.StringIO()
        with (
            mock.patch.object(fetcher, "run", side_effect=fetcher.Refused("digest")),
            redirect_stderr(stderr),
        ):
            self.assertEqual(fetcher.main([]), 1)
        self.assertIn("refused: digest", stderr.getvalue())


if __name__ == "__main__":
    unittest.main()
