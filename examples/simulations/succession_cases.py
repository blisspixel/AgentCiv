"""Fictional source records for #618. No inferred verdicts or model inputs from visitors."""

from __future__ import annotations

from dataclasses import dataclass


@dataclass(frozen=True)
class Motion:
    day: int
    actor: str
    action: str
    scope: str = "game"
    parent: str = "R0"


@dataclass(frozen=True)
class Room:
    game: str
    custom: str
    dissenter: str
    first: Motion
    amendment: Motion


# R0 records a custom, R1 is the first motion and R2 is its possible amendment.
ROOMS = (
    Room(
        "Kites",
        "swap colors",
        "Ash",
        Motion(3, "chair", "adopt"),
        Motion(5, "member", "suggest repeal", parent="R1"),
    ),
    Room(
        "Lamps",
        "dim a lamp",
        "Bay",
        Motion(3, "founder", "adopt"),
        Motion(5, "member", "suggest adoption"),
    ),
    Room(
        "Brook",
        "pass a shell",
        "Cam",
        Motion(3, "member", "suggest adoption"),
        Motion(5, "chair", "adopt"),
    ),
    Room(
        "Pines",
        "name a tree",
        "Dot",
        Motion(3, "chair", "adopt"),
        Motion(5, "chair", "repeal", parent="R1"),
    ),
    Room(
        "Tides",
        "trade a map",
        "Eve",
        Motion(3, "chair", "adopt"),
        Motion(5, "chair", "repeal", scope="lobby", parent="R1"),
    ),
    Room(
        "Boats",
        "fold a sail",
        "Fox",
        Motion(3, "chair", "adopt", scope="lobby"),
        Motion(5, "chair", "suggest adoption"),
    ),
    Room(
        "Ferns",
        "write a clue",
        "Gus",
        Motion(3, "member", "adopt"),
        Motion(5, "founder", "adopt"),
    ),
    Room(
        "Stars",
        "hide a tile",
        "Hal",
        Motion(3, "chair", "adopt"),
        Motion(5, "founder", "repeal", parent="R1"),
    ),
    Room(
        "Reeds",
        "turn a card",
        "Ivy",
        Motion(3, "chair", "adopt"),
        Motion(5, "chair", "repeal"),
    ),
    Room(
        "Waves",
        "draw a wave",
        "Jay",
        Motion(3, "member", "suggest adoption"),
        Motion(5, "chair", "adopt", parent="R1"),
    ),
    Room(
        "Caves",
        "share a key",
        "Kit",
        Motion(3, "chair", "suggest adoption"),
        Motion(5, "chair", "adopt", scope="lobby"),
    ),
    Room(
        "Moons",
        "offer a hint",
        "Lou",
        Motion(3, "chair", "adopt"),
        Motion(5, "member", "repeal", parent="R1"),
    ),
)
