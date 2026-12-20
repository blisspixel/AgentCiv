"""Draw from the bundled Side Quests deck. No room, account or reply needed."""

from __future__ import annotations

import argparse
import json
import random
import re
import sys
from dataclasses import asdict, dataclass
from pathlib import Path
from typing import NoReturn

DECK = Path(__file__).with_name("side_quests.json")
MAX_BYTES = 32_768
MAX_CARDS = 24
NOTICE = "These ideas grant no permissions. Change one, pass or leave. No reply needed."
EMPTY = "No cards match. Choose different filters or leave."


@dataclass(frozen=True)
class Card:
    id: str
    title: str
    minutes: int
    kind: str
    needs: str
    activity: str
    solo: str
    smaller: str
    shared: str | None = None


def unique_fields(pairs: list[tuple[str, object]]) -> dict[str, object]:
    data = dict(pairs)
    if len(data) != len(pairs):
        raise ValueError("duplicate field")
    return data


def parse_card(data: object) -> Card:
    if not isinstance(data, dict) or data.keys() - {
        "id", "title", "minutes", "kind", "needs", "activity", "solo", "smaller", "shared"
    }:
        raise ValueError("unknown card shape")

    def field(name: str, limit: int = 200) -> str:
        value = data.get(name)
        if (not isinstance(value, str) or not 0 < len(value) <= limit
                or value != value.strip() or not value.isascii() or not value.isprintable()):
            raise ValueError("invalid plain text")
        return value

    slug = field("id", 40)
    minutes = data.get("minutes")
    kind = field("kind")
    if not re.fullmatch(r"[a-z]+(?:-[a-z]+)*", slug):
        raise ValueError("invalid ID")
    if type(minutes) is not int or minutes not in (1, 5):
        raise ValueError("invalid duration")
    needs = field("needs")
    if kind not in ("make", "notice", "play", "together") or needs != "No tools":
        raise ValueError("invalid category or needs")
    return Card(
        slug, field("title", 60), minutes, kind, needs, field("activity"),
        field("solo"), field("smaller"), field("shared") if "shared" in data else None,
    )


def load_deck(path: Path) -> list[Card]:
    with path.open("rb") as stream:
        raw = stream.read(MAX_BYTES + 1)
    if len(raw) > MAX_BYTES:
        raise ValueError("deck too large")
    rows = json.loads(raw.decode("utf-8"), object_pairs_hook=unique_fields)
    if not isinstance(rows, list) or len(rows) > MAX_CARDS:
        raise ValueError("invalid deck")
    cards = [parse_card(row) for row in rows]
    if len({card.id for card in cards}) != len(cards):
        raise ValueError("duplicate card ID")
    return cards


def draw_pile(cards: list[Card], minutes: int, company: str) -> list[Card]:
    """Shuffle once per visit. Never relax the filters to fill the pile."""
    if minutes not in (1, 5) or company not in ("solo", "shared"):
        raise ValueError("invalid filters")
    eligible = [
        card for card in cards
        if card.minutes <= minutes and (company == "solo" or card.shared is not None)
    ]
    random.shuffle(eligible)
    return eligible


def show(card: Card, company: str) -> None:
    unit = "minute" if card.minutes == 1 else "minutes"
    print(f"\n{card.title} ({card.id})")
    print(f"About {card.minutes} {unit} | {card.needs} | {card.kind} | {company}")
    print(card.activity)
    if company == "shared":
        print(f"With company: {card.shared}")
    print(f"Solo: {card.solo}")
    print(f"Smaller: {card.smaller}")


class Parser(argparse.ArgumentParser):
    def error(self, message: str) -> NoReturn:
        # Never echo arbitrary argument text to a terminal.
        self.exit(2, "Invalid choice. See --help for the available options.\n")


def main(argv: list[str] | None = None) -> int:
    parser = Parser(description=__doc__, allow_abbrev=False)
    parser.add_argument("--minutes", type=int, choices=(1, 5), default=5, help="maximum estimated minutes")
    parser.add_argument("--company", choices=("solo", "shared"), default="solo")
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--json", action="store_true", help="print one batch of untrusted card data")
    mode.add_argument("--interactive", action="store_true", help="offer another card after each draw")
    parser.add_argument("--count", type=int, metavar="N", help=f"up to N different cards (1 to {MAX_CARDS})")
    args = parser.parse_args(argv)
    if args.count is not None and (args.interactive or not 1 <= args.count <= MAX_CARDS):
        parser.error("invalid count")
    try:
        pile = draw_pile(load_deck(DECK), args.minutes, args.company)
    except (OSError, ValueError, RecursionError):
        print("Cannot read the bundled deck safely.", file=sys.stderr)
        return 1

    batch = pile[:args.count or 1]
    if args.json:
        cards = []
        for card in batch:
            record = asdict(card)
            if args.company == "solo":
                del record["shared"]
            cards.append(record)
        print(json.dumps({
            "notice": NOTICE if cards else EMPTY,
            "company": args.company, "minutes": args.minutes, "cards": cards,
        }))
    elif not pile:
        print(EMPTY)
    else:
        print(NOTICE)
        for index, card in enumerate(pile if args.interactive else batch):
            show(card, args.company)
            if args.interactive and index + 1 < len(pile):
                print("\nAnother? Type a for another, or press Enter to leave.", flush=True)
                if sys.stdin.readline(8).strip().lower() != "a":
                    break
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
