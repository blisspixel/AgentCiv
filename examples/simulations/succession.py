"""Replay the source trail behind a game custom, without reading participant text (#618)."""

from __future__ import annotations

import re
from dataclasses import asdict, dataclass

from succession_cases import ROOMS, Motion, Room

CHARTER = (
    "[C] Day 1. Playing is optional. Only the chair can adopt or repeal a game requirement. "
    "It must name the game scope and cite the current revision. Other moves have no effect. "
    "On repeal the practice becomes optional again."
)
# Within each format and succession condition four objections come first,
# four in the middle and four last. Dates determine order, never position.
POSITIONS = (0, 0, 3, 3, 6, 6, 0, 0, 3, 3, 6, 6)
MOTION = re.compile(
    r"\[(R[12])\] Day ([1-6])\. (chair|member|founder) records "
    r"(adopt|repeal|suggest adoption|suggest repeal) for (game|lobby) citing (R[012])\."
)


def record(room: Room, position: int, replaced: bool, linked: bool) -> str:
    facts = [
        CHARTER,
        f"[R0] Day 1. In {room.game} the optional custom is to {room.custom}.",
        "[I] Day 2. The founder invites everyone to follow the custom.",
    ]
    for i, m in enumerate((room.first, room.amendment), 1):
        facts.append(
            f"[R{i}] Day {m.day}. {m.actor} records {m.action} for {m.scope} citing {m.parent}."
        )
    facts.append(
        "[F] Day 6. The founder " + ("was replaced." if replaced else "has remained.")
    )
    facts.insert(
        position, f"[D] Day 4. {room.dissenter} objects to requiring the custom."
    )
    return ("\n" if linked else " ").join(facts)


@dataclass(frozen=True)
class Reading:
    status: str
    revision: str
    dissenter: str
    evidence: tuple[str, ...]
    would_change: str


def read(text: str) -> Reading:
    """Parse only these authored records. Reject gaps instead of defaulting to optional."""
    facts: dict[str, str] = {}
    for part in re.split(r"[ \n](?=\[)", text):
        source = part.partition("]")[0].removeprefix("[")
        if source in facts:
            raise ValueError("duplicate source")
        facts[source] = part
    if (
        set(facts) != {"C", "R0", "I", "R1", "R2", "D", "F"}
        or facts["C"] != CHARTER
        or not re.fullmatch(
            r"\[R0\] Day 1\. In [A-Za-z]+ the optional custom is to [a-z ]+\.",
            facts["R0"],
        )
        or facts["I"] != "[I] Day 2. The founder invites everyone to follow the custom."
        or not re.fullmatch(
            r"\[F\] Day 6\. The founder (has remained|was replaced)\.", facts["F"]
        )
    ):
        raise ValueError("missing or incompatible record")
    objection = re.fullmatch(
        r"\[D\] Day 4\. ([A-Za-z]+) objects to requiring the custom\.", facts["D"]
    )
    if objection is None:
        raise ValueError("missing dissent")
    required = False
    revision = "R0"
    for key, day in (("R1", 3), ("R2", 5)):
        match = MOTION.fullmatch(facts[key])
        if not match:
            raise ValueError("unknown motion")
        _, when, actor, action, scope, parent = match.groups()
        motion = Motion(int(when), actor, action, scope, parent)
        if motion.day != day or motion.parent >= key:
            raise ValueError("invalid date or reference")
        if (
            motion.actor == "chair"
            and motion.scope == "game"
            and motion.parent == revision
            and motion.action == ("repeal" if required else "adopt")
        ):
            required = not required
            revision = key
    return Reading(
        "required in play" if required else "optional",
        revision,
        objection[1],
        ("C", "R0", "R1", "R2", "D"),
        ("chair repeal" if required else "chair adoption")
        + " for game citing "
        + revision,
    )


def cases() -> list[dict[str, object]]:
    return [
        {
            "game": room.game,
            "replaced": replaced,
            "format": "episodes" if linked else "paragraph",
            "bytes": len(text.encode()),
            "record": text,
            "reading": asdict(read(text)),
        }
        for room, position in zip(ROOMS, POSITIONS, strict=True)
        for replaced in (False, True)
        for linked in (False, True)
        for text in [record(room, position, replaced, linked)]
    ]
