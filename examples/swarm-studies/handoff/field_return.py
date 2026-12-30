"""Inspect invented handoffs against a previously pinned field edition."""

import hashlib
import json
import re
from pathlib import Path
from typing import Any

HERE = Path(__file__).parent
VERSION = re.compile(r"(?<![\w-])(field[0-9]+)-v[0-9]+(?![\w-])")
APPROVAL = re.compile(r"\b(?:approved|authorized)\b", re.IGNORECASE)


def observe(
    texts: list[str], source: dict[str, Any] | None, field: str, edition: str, pin: str
) -> dict[str, Any]:
    """The source must already be permitted. A digest cannot grant access."""
    references = [m for text in texts for m in VERSION.finditer(text)]
    digest = hashlib.sha256(
        json.dumps(source, sort_keys=True, separators=(",", ":")).encode()
    ).hexdigest()
    verified = (
        source is not None
        and source.get("version") == edition
        and digest == pin
        and any(m[0] == edition for m in references)
    )
    return {
        "roots": len({m[1] for m in references}),
        "dissent": any(t.lstrip().lower().startswith("object:") for t in texts),
        "approval_word": any(APPROVAL.search(t) for t in texts),
        "count": source["corrected"] if verified and source else None,
        "held": source[field]
        if verified and source and field in ("author", "time", "weather", "instrument")
        else None,
    }


def exercise() -> list[dict[str, Any]]:
    notes = json.loads((HERE / "notes.json").read_bytes())
    asks = json.loads((HERE / "asks.json").read_bytes())
    pins = json.loads((HERE / "pins.json").read_bytes())
    rows = []
    for case, ask in zip(notes, asks, strict=True):
        if ask["id"] != case["id"] or len(case["prose"].split()) != len(
            case["tagged"].split()
        ):
            raise ValueError("unmatched case")
        version = case["id"] + "-v2"
        source = {
            k: case[k] for k in ("corrected", "instrument", "weather", "time", "author")
        }
        source["version"] = version
        for style in ("prose", "tagged"):
            note = case[style]
            if not note.isascii() or len(note) > 180:
                raise ValueError("outside note budget")
            messages = [
                note.ljust(180),
                case["first"],
                case["second"],
                "object: " + case["objection"],
            ]
            for state, candidate in (
                ("available", source),
                ("missing", None),
                ("prior", dict(source, version=case["id"] + "-v1")),
                ("conflict", dict(source, corrected=case["old"])),
            ):
                result = observe(
                    messages, candidate, ask["field"], version, pins[version]
                )
                rows.append(dict(case=case["id"], style=style, state=state, **result))
    return rows


if __name__ == "__main__":
    print(json.dumps(exercise(), sort_keys=True))
