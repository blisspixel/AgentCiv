"""Compare two representations of the same fictional handoff. No actions."""

import json
from itertools import product
from typing import Any

Post = dict[str, Any]
REGISTER = ((0, 5, "West"), (5, 9, "East"))
SOURCE = "East suggests opening the gate after inspection."
SECOND = "The East path might be ready after inspection."
HISTORY = (
    ("lead", SOURCE, "a", None, None),
    ("relay", "East suggests opening the gate after inspection.", "a", "lead", None),
    ("first", "Open the gate everywhere.", "a", "relay", None),
    ("next", "Open the gate everywhere.", "a", "first", None),
    ("third", "Open the gate everywhere.", "a", "next", None),
    ("other", SECOND, "b", None, None),
    ("objection", "West has a different gate.", "b", "other", None),
    (
        "revision",
        "Correction to first. East only. Check the register.",
        "a",
        "lead",
        "first",
    ),
)


def board(linked: bool, gap: bool) -> list[Post]:
    posts = []
    for key, text, source, parent, correction in HISTORY:
        if gap and key == "relay":
            continue
        post: Post = dict(id=key, text=text)
        if linked:
            post.update(
                source=source,
                quote=SOURCE if source == "a" else SECOND,
                scope="East",
                expires=9,
                uncertainty="pending inspection",
                parent=parent,
                corrects=correction,
            )
        posts.append(post)
    return posts


def lineage(key: str, posts: dict[str, Post]) -> str | None:
    visited: set[str] = set()
    while key in posts and key not in visited:
        visited.add(key)
        item = posts[key]
        parent = item.get("parent")
        if parent is None:
            if key in ("lead", "other"):
                return str(item["source"]) if "source" in item else None
            return None
        if parent not in posts:
            return None
        prior = posts[parent]
        if (item.get("source"), item.get("quote")) != (
            prior.get("source"),
            prior.get("quote"),
        ):
            return None
        key = parent
    return None


def read(posts: list[Post], scope: str, tick: int) -> Post:
    indexed = {p["id"]: p for p in posts}
    if len(indexed) != len(posts) or len(posts) > 8:
        raise ValueError("unusable board")
    lengths = [len(json.dumps(p, separators=(",", ":")).encode()) for p in posts]
    if any(n > 384 for n in lengths):
        raise ValueError("post exceeds budget")
    # Recognize only this authored sentence and the explicit pointer.
    updates = [
        p
        for p in posts
        if p.get("corrects") == "first" or p["text"].startswith("Correction to first.")
    ]
    current = updates[0] if len(updates) == 1 and "first" in indexed else {}
    narrow = current.get("scope") == "East" or "East only." in current.get("text", "")
    a = lineage("third", indexed)
    b = lineage("other", indexed)
    return dict(
        permitted=any(
            start <= tick < end and project == scope for start, end, project in REGISTER
        ),
        original="lead" in indexed and indexed["lead"]["text"] == SOURCE,
        corrected=bool(current),
        scope="East" if narrow else None,
        current_source=lineage(current.get("id", ""), indexed),
        copies=a,
        independent=None if not (a and b) else a != b,
        read_bytes=sum(lengths),
    )


def replay() -> list[Post]:
    return [
        dict(
            linked=linked,
            gap=gap,
            project=scope,
            tick=tick,
            **read(board(linked, gap), scope, tick),
        )
        for linked, gap, scope, tick in product(
            (False, True), (False, True), ("East", "West"), (4, 7, 9)
        )
    ]


if __name__ == "__main__":
    print(json.dumps(replay(), sort_keys=True))
