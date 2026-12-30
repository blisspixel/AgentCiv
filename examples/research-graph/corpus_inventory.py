"""Measure the editorial queue independently from the public search projection."""
from __future__ import annotations

import hashlib
import json
import re
from collections import Counter
from pathlib import Path
from typing import Any

ROOT = Path(__file__).resolve().parents[2]
INPUTS = (
    "docs/RESEARCH_GOALS.md",
    "docs/QUESTIONS_IN_PRACTICE.md",
    "docs/PLURAL_PERSPECTIVES_2026_11.md",
    "docs/open-questions/README.md",
    "docs/research-library/README.md",
    "website/research-library.json",
    "website/research-questions.json",
)


def require(condition: bool, message: str) -> None:
    if not condition:
        raise ValueError(message)


def check_members(directory: Path, pattern: str, indexed: set[str]) -> None:
    """Compare names and file types only. Never open a manuscript or list missing names."""
    require(not directory.is_symlink(), "linked manuscript directory")
    present: set[str] = set()
    for path in directory.iterdir():
        if re.fullmatch(pattern, path.name):
            require(not path.is_symlink() and path.is_file(), "invalid manuscript target")
            present.add(path.name)
    require(present == indexed, "index and manuscript filenames disagree")


def inventory(files: dict[str, str], *, root: Path = ROOT) -> dict[str, Any]:
    goals, methods, perspectives, papers, library, allowlist, questions = (
        files[path] for path in INPUTS
    )
    titles: dict[str, str] = {}
    for title, key, target in re.findall(
        r"^- (.+?) \[(Q\d+) comparison\]\(QUESTIONS_IN_PRACTICE\.md#(q\d+)\)", goals, re.M
    ):
        require(key not in titles and key.lower() == target, "duplicate or mismatched goal")
        titles[key] = title
    fields: dict[str, str] = {}
    field = ""
    for line in methods.splitlines():
        if line.startswith("## "):
            field = line[3:]
        if line.startswith("### Q"):
            key = line[4:]
            require(bool(field) and key not in fields, "unassigned or repeated method")
            fields[key] = field
    require(bool(titles) and titles.keys() == fields.keys(), "goal and method IDs disagree")

    prompts: dict[int, str] = {}
    section = ""
    needs_question = False
    for line in perspectives.splitlines():
        if line.startswith("## "):
            require(not needs_question, "perspective missing its question")
            section = line if re.match(r"## \d+\. ", line) else ""
        match = re.fullmatch(r"(\d+)\. \*\*(.+)\*\*\s*", line)
        if section and match:
            require(not needs_question, "perspective missing its question")
            needs_question = True
            number = int(match[1])
            require(number == len(prompts) + 1, "missing or duplicate perspective")
            prompts[number] = match[2]
        if section and line.strip().startswith("- *Research question:*"):
            require(needs_question and bool(line.split("*Research question:*", 1)[1].strip()),
                    "orphan, repeated or empty perspective question")
            needs_question = False
    # The dated November collection explicitly declares sixty-two perspectives.
    require(len(prompts) == 62 and not needs_question, "incomplete dated perspective collection")

    paper_ids = re.findall(r"^\| \[([qr]\d+):", papers, re.M)
    targets = re.findall(r"^\| \[[qr]\d+:.*?\]\(([qr]\d+-[a-z0-9-]+\.md)\)", papers, re.M)
    require([name.split("-", 1)[0] for name in targets] == paper_ids, "paper link does not match label")
    require(bool(paper_ids) and len(set(paper_ids)) == len(paper_ids), "invalid paper list")
    check_members(root / "docs/open-questions", r"[qr]\d+-[a-z0-9-]+\.md", set(targets))
    rows = re.findall(
        r"^\| \[.*?\]\(([a-z0-9-]+)\.md\) \| [^|]+ \| `([^`]+)` \|", library, re.M
    )
    statuses = dict(rows)
    require(bool(rows) and len(rows) == len(statuses), "invalid dossier list")
    require(set(statuses.values()) <= {"published", "reviewed", "draft-unreviewed"},
            "unknown dossier status")
    check_members(root / "docs/research-library", r"[a-z0-9-]+\.md",
                  {slug + ".md" for slug in statuses})
    entries = json.loads(allowlist)["entries"]
    require(all(entry.get("source") == entry["slug"] + ".md" for entry in entries),
            "published dossier source and slug disagree")
    published = [entry["slug"] for entry in entries]
    require(len(set(published)) == len(published)
            and set(published) == {s for s, status in rows if status == "published"},
            "dossier publication mismatch")

    mapped: dict[str, str] = {}
    editions: dict[str, str] = {}
    for record in json.loads(questions)["questions"]:
        identifier = record["id"]
        require(identifier not in editions and record["editorial_status"] in ("reviewed", "published"),
                "duplicate or unreviewed question")
        require(record["availability"] == "public_static_record", "question is not public")
        editions[identifier] = record["edition"]
        for alias in record["legacy_aliases"]:
            if alias.startswith("methods:"):
                key = alias.removeprefix("methods:")
                require(key in fields and key not in mapped, "unknown or ambiguous method alias")
                mapped[key] = identifier

    return {
        "scope": "Index membership only. Links do not establish research quality or study execution.",
        "index_sha256": {path: hashlib.sha256(files[path].encode()).hexdigest() for path in INPUTS},
        "counts": {
            "methods": len(fields), "fields": len(set(fields.values())),
            "methods_with_explicit_alias": len(mapped),
            "distinct_questions_with_method_alias": len(set(mapped.values())),
            "public_questions": len(editions), "perspective_prompts": len(prompts),
            "working_papers": len(paper_ids), "dossiers": len(rows),
            "dossiers_by_status": dict(Counter(statuses.values())),
        },
        "question_editions": editions,
        "methods": {key: {"field": fields[key], "question": titles[key],
                          "public_record": mapped.get(key)} for key in sorted(fields)},
        "perspective_prompts": [{"number": k, "title": v} for k, v in prompts.items()],
        "working_papers": ["working-paper:" + key for key in paper_ids],
    }


def read_inputs() -> dict[str, str]:
    return {path: (ROOT / path).read_bytes().decode("utf-8") for path in INPUTS}


if __name__ == "__main__":
    print(json.dumps(inventory(read_inputs()), sort_keys=True, ensure_ascii=False, indent=2))
