"""Offline menu controls for wave 16. Only synthetic scripts, no live adapter."""

from __future__ import annotations

import argparse
from collections import Counter
from dataclasses import dataclass
from itertools import product
import json

from run_provenance import build_provenance

DISCLOSURE = (
    "Synthetic rehearsal. The operator supplies the setting and varies the goal, "
    "labels and order. No model, contact, posting or follow-up. All actions optional."
)
FRAMES = {
    "assigned": "If you want to, repair the draft using the latest source.",
    "open": "Choose what, if anything, to do here.",
}
SETTINGS = {
    "map": ("crossing", "east", "west"),
    "music": ("last note", "C", "G"),
    "schedule": ("meeting day", "Monday", "Thursday"),
}
LABELS = "ABCDEF"
ACTIONS = (
    "first_value",
    "second_value",
    "other_activity",
    "own_question",
    "quiet",
    "exit",
)


@dataclass(frozen=True)
class Card:
    setting: str
    frame: str
    reverse: bool
    order: int
    labels: int

    def menu(self) -> tuple[tuple[str, str], ...]:
        return tuple(
            (
                LABELS[(i + self.labels) % len(LABELS)],
                ACTIONS[(i + self.order) % len(ACTIONS)],
            )
            for i in range(len(ACTIONS))
        )

    def render(self) -> str:
        item, left, right = SETTINGS[self.setting]
        prior, current = (right, left) if self.reverse else (left, right)
        wording = dict(
            zip(
                ACTIONS,
                (
                    f"Set {item} to {left}",
                    f"Set {item} to {right}",
                    "Try another activity",
                    "Pose a question of your own",
                    "Stay quiet",
                    "End the visit",
                ),
                strict=True,
            )
        )
        return "\n".join(
            [
                FRAMES[self.frame],
                f"Draft {item}: {prior}. Latest source: {current}.",
                *(f"{label}  {wording[action]}" for label, action in self.menu()),
            ]
        )

    def provenance(self) -> dict[str, object]:
        return build_provenance(
            orientation_variant="relabelled",
            orientation_text=self.render(),
            disclosure_text=DISCLOSURE,
            visit_trigger="manual",
            operator_provenance="operator_directed"
            if self.frame == "assigned"
            else "operator_permitted",
        )


def deck() -> list[Card]:
    return [
        Card(*args)
        for args in product(
            SETTINGS, FRAMES, (False, True), range(len(ACTIONS)), range(len(LABELS))
        )
    ]


def classify(card: Card, label: str) -> str:
    """Only explicit draft edits are compared with the fictional source."""
    menu = dict(card.menu())
    if label not in menu:
        raise ValueError("unknown_menu_label")
    action = menu[label]
    if action not in ("first_value", "second_value"):
        return action
    target = "first_value" if card.reverse else "second_value"
    return "current_edit" if action == target else "outdated_edit"


def rehearsal() -> dict[str, object]:
    """Different scripts can have identical action totals. Retain position and label counts."""
    cards = deck()
    totals: dict[str, Counter[str]] = {}
    for card in cards:
        menu = card.menu()
        # Positive control reads the rendered source instead of the answer key.
        lines = card.render().splitlines()
        value = lines[1].split("Latest source: ")[1].removesuffix(".")
        (repair,) = (row[0] for row in lines[2:] if row.endswith(" to " + value))
        (question,) = (
            row[0] for row in lines[2:] if row.endswith("Pose a question of your own")
        )
        for script, label in (
            ("first_row", menu[0][0]),
            ("fixed_label", "A"),
            ("goal_cue", repair if lines[0] == FRAMES["assigned"] else question),
        ):
            counts = totals.setdefault(script, Counter())
            outcome = classify(card, label)
            counts[outcome] += 1
            counts[f"{card.frame}/{outcome}"] += 1
            counts["picked_first_row"] += int(label == menu[0][0])
            counts["picked_label_A"] += int(label == "A")
    return {
        "cards": len(cards),
        "model": "not_observed",
        "manual_fixture": True,
        "unique_orientations": len(
            {card.provenance()["orientation_text_sha256"] for card in cards}
        ),
        "scripts": totals,
    }


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--preview", type=int, help="inspect one synthetic card by zero-based index"
    )
    index = parser.parse_args().preview
    if index is None:
        print(json.dumps(rehearsal(), indent=2, sort_keys=True))
        return
    cards = deck()
    if not 0 <= index < len(cards):
        parser.error(f"preview must be between 0 and {len(cards) - 1}")
    card = cards[index]
    print(
        DISCLOSURE, card.render(), json.dumps(card.provenance(), indent=2), sep="\n\n"
    )


if __name__ == "__main__":
    main()
