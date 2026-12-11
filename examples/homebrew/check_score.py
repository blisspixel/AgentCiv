"""Check the visible score cue for the two reviewed Comet Dispatch endpoints."""

import argparse
import hashlib
import json
import sys
from pathlib import Path

ROM = "872f4fcfa6c4a20afe6e431ac76b0a293c9827786bb8ac9add7349bf4af308cd"
# The PNGs were inspected separately from the companion responses.
PICTURES = {
    "route": ("e810f50eb4f65e183a340378c0c341b2f1ceceef5762f95f8e698c7950d8539c", "30/30"),
    "idle": ("e4c1da949ad832743669c302b4e27f52e1cd16772764234f07f2a8fbbbbe84e4", "00/30"),
}


def endpoint(path: Path) -> dict[str, object]:
    """Read sequence 13 from the greeting and 14 replies of the recorded route."""
    with path.open("rb") as stream:
        raw = stream.read(512_001)
    if len(raw) > 512_000:
        raise ValueError("replay exceeds size limit")
    lines = raw.splitlines()
    if len(lines) != 15:
        raise ValueError("expected greeting and 14 replies")
    hello = json.loads(lines[0])
    if hello != {"v": 1, "cart": "comet_dispatch", "region": "NTSC", "paced": False,
                 "frame": 0, "next_seq": 1, "rom_sha256": ROM}:
        raise ValueError("unexpected build or player greeting")
    record = json.loads(lines[13])
    if not isinstance(record, dict) or record.get("seq") != 13 or record.get("frame") != 323:
        raise ValueError("expected frame 323 at sequence 13")
    return record


def check(route: str, screen_path: Path, cue_path: Path) -> str:
    digest, visible = PICTURES[route]
    screen, cue = endpoint(screen_path), endpoint(cue_path)
    encoded = screen.get("png_hex")
    if not isinstance(encoded, str) or hashlib.sha256(bytes.fromhex(encoded)).hexdigest() != digest:
        raise ValueError("screen bytes differ from the inspected picture")
    if screen.get("screen_sha256") != digest or cue.get("screen_sha256") != digest:
        raise ValueError("screen and cue must identify the same inspected picture")
    lanes = cue.get("lanes")
    score, target = visible.split("/")
    if not isinstance(lanes, dict) or lanes.get("score_matches_target") is not (score == target):
        raise ValueError("score cue disagrees with the visible score")
    return visible


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("route", choices=PICTURES)
    parser.add_argument("screen", type=Path)
    parser.add_argument("cue", type=Path)
    args = parser.parse_args()
    try:
        visible = check(args.route, args.screen, args.cue)
    except (ValueError, OSError) as error:
        print(f"Score cue rejected: {error}", file=sys.stderr)
        return 1
    print(f"Frame 323 visible score: {visible}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
