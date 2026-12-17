"""Emit controller requests or compare pinned offline player receipts for wave 17."""

import argparse
import hashlib
import json
from pathlib import Path
import sys

FRAMES = 223
TAPS = {125: 128, 132: 4, 171: 128, 178: 4, 217: 128}
ROUTES = ("normal", "idle", "inverted", "restored")
# SHA-256 of the complete LF-delimited replies, including greeting and leave.
DIGESTS = {
    "normal": "bec0be03b2a2ffa6882a70bcbbb3f267d39fe6a69a5aa521f483b7ed316520b2",
    "idle": "ac85a80606149ab1d4f14ef4690019d70f444273011b61bddfd80efdd732b5e7",
    "inverted": "d13d18b241cf821adf8dd3c6c867219c38e6069c675bdd3f82b5d2361fa98b19",
    "restored": "bec0be03b2a2ffa6882a70bcbbb3f267d39fe6a69a5aa521f483b7ed316520b2",
}


def masks(route: str) -> list[int]:
    if route not in ROUTES:
        raise ValueError("unknown route")
    swap = {4: 8, 8: 4}
    pad = [TAPS.get(frame, 0) for frame in range(1, FRAMES + 1)]
    if route == "idle":
        return [0] * FRAMES
    if route in ("inverted", "restored"):
        pad = [swap.get(mask, mask) for mask in pad]
    if route == "restored":
        pad = [swap.get(mask, mask) for mask in pad]
    return pad


def requests(route: str) -> list[dict[str, object]]:
    rows: list[dict[str, object]] = []
    for frame, mask in enumerate(masks(route)):
        rows.append(
            {
                "seq": frame + 1,
                "frame": frame,
                "action": {"op": "advance", "frames": 1, "mask": mask},
            }
        )
    for operation in ("lane_view", "leave"):
        rows.append(
            {"seq": len(rows) + 1, "frame": FRAMES, "action": {"op": operation}}
        )
    return rows


def pictures(path: Path, route: str) -> list[str]:
    with path.open("rb") as stream:
        raw = stream.read(128_001)
    if len(raw) > 128_000:
        raise ValueError("oversized receipt")
    data = raw.replace(b"\r\n", b"\n")
    if hashlib.sha256(data).hexdigest() != DIGESTS[route]:
        raise ValueError(f"{route} differs from the reviewed replay")
    # Only parse the pinned transcript. Compare every advance, excluding
    # the greeting and the two zero-duration commands at the end.
    return [json.loads(line)["screen_sha256"] for line in data.splitlines()[1:-2]]


def compare(directory: Path) -> dict[str, dict[str, int | None]]:
    report: dict[str, dict[str, int | None]] = {}
    normal = pictures(directory / "normal-1.jsonl", "normal")
    for route in ROUTES:
        first = (
            normal
            if route == "normal"
            else pictures(directory / f"{route}-1.jsonl", route)
        )
        second = pictures(directory / f"{route}-2.jsonl", route)
        if len(first) != FRAMES or first != second:
            raise ValueError("incomplete or inconsistent replay")
        changed = [
            i for i, (a, b) in enumerate(zip(normal, first, strict=True), 1) if a != b
        ]
        report[route] = {
            "frames": len(first),
            "different_from_normal": len(changed),
            "first_difference": changed[0] if changed else None,
        }
    return report


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument("--emit", choices=ROUTES)
    mode.add_argument("--check", type=Path, metavar="DIRECTORY")
    args = parser.parse_args()
    if args.emit is not None:
        for row in requests(args.emit):
            print(json.dumps(row, separators=(",", ":")))
        return 0
    try:
        print(json.dumps(compare(args.check), indent=2))
    except (OSError, ValueError) as error:
        print(f"Replay rejected: {error}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
