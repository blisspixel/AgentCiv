"""Fetch the pinned MLS working group RFC 9420 passive-client vectors for the client tests.

The upstream repository states no license, so the vector files are not kept in this
repository. This helper downloads each original file over HTTPS from the commit pinned in
``rfc9420-source.json``, refuses it unless its size and SHA-256 match the manifest, checks
that the ciphersuite filter selects the recorded number of cases, and writes the verified
original bytes to a directory outside the checkout. Point ``AGENTCIV_MLS_VECTORS_DIR`` at
that directory to run ``reference/mls-client/tests/rfc9420_vectors.rs``.

Standard library only. Exit status is 0 on success and 1 on any refusal.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import sys
import tempfile
import time
import urllib.request
from collections.abc import Callable, Sequence
from dataclasses import dataclass
from pathlib import Path
from typing import Any

HERE = Path(__file__).resolve().parent
MANIFEST = HERE / "rfc9420-source.json"
CHECKOUT = HERE.parents[2]
ENV_NAME = "AGENTCIV_MLS_VECTORS_DIR"
ATTEMPTS = 3
TIMEOUT_SECONDS = 60.0

Fetcher = Callable[[str, int], bytes]


class Refused(Exception):
    """A download or check that must stop the run."""


@dataclass(frozen=True)
class VectorFile:
    name: str
    url: str
    sha256: str
    size: int
    cases: int
    suite_cases: int


@dataclass(frozen=True)
class Manifest:
    cipher_suite: int
    files: tuple[VectorFile, ...]


def load_manifest(path: Path = MANIFEST) -> Manifest:
    data: Any = json.loads(path.read_text(encoding="utf-8"))
    files: list[VectorFile] = []
    for entry in data["files"]:
        vector = VectorFile(
            name=str(entry["name"]),
            url=str(entry["url"]),
            sha256=str(entry["sha256"]),
            size=int(entry["bytes"]),
            cases=int(entry["cases"]),
            suite_cases=int(entry["suite_cases"]),
        )
        if not vector.url.startswith("https://"):
            raise Refused(f"{vector.name}: refusing a non-HTTPS URL")
        if "/" in vector.name or vector.name in {"", ".", ".."}:
            raise Refused(f"refusing file name {vector.name!r}")
        files.append(vector)
    if not files:
        raise Refused("manifest lists no files")
    return Manifest(cipher_suite=int(data["cipher_suite"]), files=tuple(files))


def https_fetch(url: str, limit: int) -> bytes:
    """Read at most ``limit`` bytes from ``url``; a longer body is read as ``limit`` bytes."""
    request = urllib.request.Request(url, headers={"User-Agent": "agentciv-mls-vector-fetch"})
    with urllib.request.urlopen(request, timeout=TIMEOUT_SECONDS) as response:
        body: bytes = response.read(limit)
        return body


def fetch_verified(
    vector: VectorFile,
    fetch: Fetcher = https_fetch,
    sleep: Callable[[float], None] = time.sleep,
    attempts: int = ATTEMPTS,
) -> bytes:
    """Download one file, retrying transport failures, and refuse any size or digest mismatch."""
    last_error = "no attempt made"
    for attempt in range(1, attempts + 1):
        try:
            body = fetch(vector.url, vector.size + 1)
        except OSError as error:  # URLError, HTTPError, and timeouts are OSErrors
            last_error = f"{type(error).__name__}: {error}"
            if attempt < attempts:
                sleep(2.0 * attempt)
            continue
        if len(body) != vector.size:
            raise Refused(
                f"{vector.name}: expected {vector.size} bytes, got {len(body)}"
                + (" or more" if len(body) > vector.size else "")
            )
        digest = hashlib.sha256(body).hexdigest()
        if digest != vector.sha256:
            raise Refused(f"{vector.name}: SHA-256 {digest} does not match {vector.sha256}")
        return body
    raise Refused(f"{vector.name}: download failed after {attempts} attempts ({last_error})")


def select_suite(body: bytes, vector: VectorFile, cipher_suite: int) -> list[Any]:
    """Apply the manifest filter and check the case counts it records."""
    cases: Any = json.loads(body)
    if not isinstance(cases, list) or len(cases) != vector.cases:
        raise Refused(f"{vector.name}: expected an array of {vector.cases} cases")
    selected = [
        case for case in cases if isinstance(case, dict) and case.get("cipher_suite") == cipher_suite
    ]
    if len(selected) != vector.suite_cases:
        raise Refused(
            f"{vector.name}: filter selected {len(selected)} cases, expected {vector.suite_cases}"
        )
    return selected


def outside_checkout(output: Path, checkout: Path = CHECKOUT) -> Path:
    resolved = output.resolve()
    if resolved == checkout or checkout in resolved.parents:
        raise Refused(f"refusing to write vectors inside the checkout: {resolved}")
    return resolved


def run(
    output: Path | None,
    fetch: Fetcher = https_fetch,
    sleep: Callable[[float], None] = time.sleep,
    manifest_path: Path = MANIFEST,
    checkout: Path = CHECKOUT,
) -> Path:
    manifest = load_manifest(manifest_path)
    if output is None:
        target = Path(tempfile.mkdtemp(prefix="agentciv-mls-vectors-"))
    else:
        target = outside_checkout(output, checkout)
        target.mkdir(parents=True, exist_ok=True)
    for vector in manifest.files:
        body = fetch_verified(vector, fetch, sleep)
        selected = select_suite(body, vector, manifest.cipher_suite)
        partial = target / (vector.name + ".partial")
        partial.write_bytes(body)
        partial.replace(target / vector.name)
        print(
            f"{vector.name}: {vector.size} bytes, SHA-256 verified, "
            f"{len(selected)} suite 0x{manifest.cipher_suite:04x} cases"
        )
    return target


def main(argv: Sequence[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument(
        "--output",
        type=Path,
        help="directory outside the checkout; default is a new temporary directory",
    )
    args = parser.parse_args(argv)
    try:
        target = run(args.output)
    except (Refused, OSError, ValueError, KeyError) as error:
        print(f"refused: {error}", file=sys.stderr)
        return 1
    print(f"{ENV_NAME}={target}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
