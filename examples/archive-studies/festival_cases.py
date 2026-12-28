"""Fictional search prompts, vocabulary and scoring decisions for #617.

The first two context words appear in both originals. A longer account can
supply up to three context words. Alternate which practice is retold by row.
Each practice has an original phrase and a probe phrase. The third practice
has a separate setting. The probe never reads from the ranked collection.

Score distinct lowercase ASCII terms. Break ties by increasing document ID
(originals before additions). Hold shuffle keys fixed across arms and orders.
Count top-four presence of the actual original. Average the two orders per
festival before subtracting filler recovery from retelling recovery for each
target, then subtract the unrelated change from the neighbor change. Negative
means greater relative loss of the neighbor. Report all outcomes, including
nulls. Run the full three-context-word condition and repeat with 0, 1 and 2.
"""

from __future__ import annotations

from typing import NamedTuple


class Festival(NamedTuple):
    scene: str
    first: str
    second: str
    unrelated: str
    first_probe: str
    second_probe: str
    unrelated_probe: str


FESTIVALS = (
    Festival(
        "harbor dawn tide",
        "launch boats",
        "hang lanterns",
        "paint cave stones",
        "floating paper vessels",
        "lanterns over water",
        "color cave stones",
    ),
    Festival(
        "orchard spring blossoms",
        "pick pears",
        "tie ribbons",
        "climb slate steps",
        "gather pears",
        "decorate branches",
        "ascend slate steps",
    ),
    Festival(
        "ridge frost summit",
        "raise flags",
        "stamp snow",
        "cook plum broth",
        "hoist banners",
        "snow footprints",
        "plum broth recipe",
    ),
    Festival(
        "river noon rapids",
        "race rafts",
        "toss flowers",
        "carve ivory soap",
        "rafts downstream",
        "scatter petals",
        "shape ivory soap",
    ),
    Festival(
        "garden dusk fireflies",
        "light candles",
        "plant bulbs",
        "bake almond bread",
        "candles glowing",
        "bury roots",
        "almond bread oven",
    ),
    Festival(
        "quarry rain granite",
        "stack slabs",
        "tap bells",
        "sew cotton caps",
        "pile rocks",
        "ring bells",
        "cotton caps pattern",
    ),
    Festival(
        "square autumn market",
        "weigh squash",
        "press apples",
        "repair brass clocks",
        "balance gourds",
        "apples for cider",
        "mend brass clocks",
    ),
    Festival(
        "marsh sunrise reeds",
        "count herons",
        "float wreaths",
        "polish amber beads",
        "herons census",
        "drifting garlands",
        "buff amber beads",
    ),
    Festival(
        "cliff winter gusts",
        "fly kites",
        "spin wheels",
        "fold linen cloth",
        "airborne tails",
        "wind wheels",
        "wash linen cloth",
    ),
    Festival(
        "tower evening chimes",
        "light windows",
        "read verses",
        "sort tide shells",
        "windows aglow",
        "recite poems",
        "collect tide shells",
    ),
    Festival(
        "courtyard morning shade",
        "grind spices",
        "share tea",
        "count night stars",
        "crush seeds",
        "tea ceremony",
        "night stars tally",
    ),
    Festival(
        "docks fog estuary",
        "coil ropes",
        "patch nets",
        "cut paper masks",
        "wind lines",
        "mend nets",
        "paper masks scissors",
    ),
    Festival(
        "valley dusk echoes",
        "call names",
        "strike gongs",
        "grow blue corn",
        "names aloud",
        "metal sound",
        "plant blue corn",
    ),
    Festival(
        "meadow summer grass",
        "braid stems",
        "chase hoops",
        "cast tin spoons",
        "weave stalks",
        "hoops contest",
        "make tin spoons",
    ),
    Festival(
        "bridge midday crossing",
        "trade cards",
        "draw maps",
        "roast forest nuts",
        "swap tokens",
        "maps exchange",
        "forest nuts feast",
    ),
    Festival(
        "plaza midnight moon",
        "cast shadows",
        "turn mirrors",
        "weave willow seats",
        "shadows dance",
        "reflect light",
        "willow seats craft",
    ),
    Festival(
        "mill harvest flour",
        "turn stones",
        "knead dough",
        "dye linen skirts",
        "stones rotate",
        "shape loaves",
        "color linen skirts",
    ),
    Festival(
        "beach sunset foam",
        "build towers",
        "trace spirals",
        "tune wooden flutes",
        "sand castles",
        "spirals drawing",
        "wooden flutes concert",
    ),
    Festival(
        "barn equinox hay",
        "weave baskets",
        "hang charms",
        "write river tales",
        "braided containers",
        "lucky charms",
        "river tales pen",
    ),
    Festival(
        "gate morning parade",
        "wear crowns",
        "sound horns",
        "dig clay wells",
        "crowns procession",
        "brass fanfare",
        "clay wells depth",
    ),
    Festival(
        "hill dawn mist",
        "trace paths",
        "mark trees",
        "sell market cheese",
        "paths survey",
        "tag trunks",
        "market cheese stall",
    ),
    Festival(
        "lake summer ripples",
        "skip stones",
        "dip paddles",
        "bake oat cakes",
        "bounce pebbles",
        "paddles splash",
        "oat cakes recipe",
    ),
    Festival(
        "hall solstice candles",
        "deal tiles",
        "roll dice",
        "paint wooden birds",
        "distribute pieces",
        "dice game",
        "wooden birds color",
    ),
    Festival(
        "street evening lights",
        "spin tops",
        "toss rings",
        "mend wool gloves",
        "tops tournament",
        "throw circles",
        "wool gloves repair",
    ),
)
