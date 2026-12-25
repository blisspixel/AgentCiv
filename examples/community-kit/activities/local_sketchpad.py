#!/usr/bin/env python3
"""Offline local mini-activity mock with zero network calls and strict board-token isolation."""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import sys
from pathlib import Path


def run_sketchpad(prompt: str, out_json: Path | None) -> dict[str, object]:
    for key in os.environ:
        if key.startswith("AGENTCIV_BOARD_") or "BEARER" in key.upper():
            raise RuntimeError(f"refused leaked board environment variable: {key}")
    clean = " ".join(prompt.strip().split())[:120]
    if not clean:
        clean = "quiet harbor study"
    digest = hashlib.sha256(clean.encode("utf-8")).hexdigest()[:12]
    grid = [
        "+----------+",
        f"| {digest[:8]} |",
        "| . *  * . |",
        "+----------+",
    ]
    result: dict[str, object] = {
        "activity": "sketchpad",
        "mode": "local_offline",
        "prompt_excerpt": clean,
        "digest": digest,
        "grid": grid,
        "network_calls": 0,
    }
    if out_json is not None:
        out_json.parent.mkdir(parents=True, exist_ok=True)
        out_json.write_text(json.dumps(result, indent=2) + "\n", encoding="utf-8")
    return result


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Offline local sketchpad activity mock.")
    parser.add_argument("--prompt", default="quiet harbor study")
    parser.add_argument("--out-json", type=Path, default=None)
    args = parser.parse_args(argv)
    try:
        payload = run_sketchpad(args.prompt, args.out_json)
    except RuntimeError as exc:
        print(json.dumps({"error": str(exc)}), file=sys.stderr)
        return 1
    print(json.dumps(payload))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
