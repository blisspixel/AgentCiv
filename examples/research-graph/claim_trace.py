"""Reproduce one draft comparison and rehearse changes to its evidence, offline."""
from __future__ import annotations

from hashlib import sha256
import json
from pathlib import Path
import sys
from typing import Any

from research_graph import GraphVerificationError, load_graph

ROOT = Path(__file__).resolve().parents[2]
SLUG = "human-effects-of-chatbot-use"
SOURCE = f"docs/research-library/{SLUG}.md"
GUIDE = "examples/research-graph/endpoints-2026-12-31.md"
EDITION = "endpoints/2026-12-31/r1"
PINS = {
    "allowlist_entry": "e8d82114de8e0acc41d25c3d1fda6deddde873a23c1c538e204c6efe5053f34a",
    SOURCE: "8719d0e19aa83f2c9a8f3e07a4ee8bbc977f127e17256d8bf2ae6a098ec0444d",
    GUIDE: "032ce0f188e5e1992eac3257a092f7f707de9980335fa661085e24ec51c8e73d",
}
USAGE = "claim_trace.py [--revised ROW | --withdrawn WORK | --added CLAIM]"


def checked_path(root: Path, path: str) -> Path:
    """Expect a regular file at a fixed checkout path."""
    file = root / path
    if file.resolve(strict=True) != file or not file.is_file():
        raise ValueError("unexpected file")
    return file


def read(root: Path, path: str) -> bytes:
    return checked_path(root, path).read_bytes().replace(b"\r\n", b"\n")


def checked_guide(root: Path) -> str:
    catalog = load_graph(checked_path(root, "website/research-library.json"))
    if type(catalog["schema_version"]) is not int or catalog["schema_version"] != 1:
        raise ValueError("unknown catalog")
    # The URL slug and the source file must identify the same single entry.
    (entry,) = [
        e for e in catalog["entries"]
        if e["slug"] == SLUG or e["source"] == SLUG + ".md"
    ]
    canonical = json.dumps(entry, sort_keys=True, separators=(",", ":")).encode()
    if sha256(canonical).hexdigest() != PINS["allowlist_entry"]:
        raise ValueError("review selection")
    if sha256(read(root, SOURCE)).hexdigest() != PINS[SOURCE]:
        raise ValueError("review source")
    guide = read(root, GUIDE)
    if sha256(guide).hexdigest() != PINS[GUIDE]:
        raise ValueError("review comparison")
    return guide.decode("utf-8")


def table(guide: str, header: str) -> dict[str, dict[str, str]]:
    """Only the two pinned tables, whose cells have no nested pipes."""
    lines = guide.split("\n| " + header + " | ", 1)[1].split("\n\n", 1)[0].splitlines()
    fields = lines[0].strip(" |").split(" | ")
    result: dict[str, dict[str, str]] = {}
    for line in lines[2:]:
        key, *values = [cell.strip() for cell in line[1:-1].split("|")]
        if key in result:
            raise ValueError("duplicate row")
        result[key] = dict(zip(fields, values, strict=True))
    return result


def report(root: Path, args: list[str]) -> dict[str, Any]:
    """Trace what needs review. Never automatically substitute another edition."""
    guide = checked_guide(root)
    rows = table(guide, "Key")
    claims = table(guide, "Claim")
    held: set[str] = set()
    if args:
        if len(args) != 2:
            raise ValueError(USAGE)
        option, value = args
        if option == "--revised" and value in rows:
            held = {key for key, row in rows.items() if row["Edition"] == rows[value]["Edition"]}
        elif option == "--withdrawn":
            held = {key for key, row in rows.items() if row["Work"] == value}
            if not held:
                raise ValueError(USAGE)
        elif option != "--added" or value not in claims:
            raise ValueError(USAGE)

    affected = []
    available = {}
    included: set[str] = set()
    for name, claim in claims.items():
        roles = {role: claim[role].split() for role in ("Supports", "Challenges", "Qualifies", "Context")}
        cited = {key for keys in roles.values() for key in keys}
        if held & cited or args == ["--added", name]:
            affected.append(name)
            continue
        direct = roles["Supports"] + roles["Challenges"]
        available[name] = {
            "statement_under_examination": claim["Statement under examination"],
            "roles": roles,
            "direct_work_ids": sorted({rows[key]["Work"] for key in direct}),
        }
        included.update(cited)

    return {
        "edition": EDITION,
        "source_dossier": "dossier:" + SLUG,
        "source_commit": "32ef635f2bb20c99bf6bf62599b5d78c2bcc83cd",
        "editorial_status": "draft",
        "input_state": "needs_review" if affected else "matched",
        "simulated_change": args or None,
        "withheld_claims": affected,
        "independent_comparison_reviews": 0,
        "pins_sha256": PINS,
        "scope": "Only claims shown, including context. Work identity does not establish independence.",
        "distinct_works": len({rows[key]["Work"] for key in included}),
        "distinct_editions": len({rows[key]["Edition"] for key in included}),
        "claims": available,
        "evidence": {key: rows[key] for key in sorted(included)},
    }


def main(args: list[str]) -> int:
    try:
        result = report(ROOT, args)
    except (OSError, ValueError, TypeError, KeyError, RuntimeError, GraphVerificationError):
        # Never print unknown paths, input values, exception messages or source bytes.
        print(json.dumps({"input_state": "needs_review", "usage": USAGE}))
        return 1
    print(json.dumps(result, ensure_ascii=True, indent=2, sort_keys=True))
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
