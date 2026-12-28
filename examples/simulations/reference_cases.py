"""Hand cases for the fictional replays, kept out of all dispatch functions."""

# Each row describes physical truth at dispatch. Only the evaluator can inspect it.
# Tuple fields give permission to speak, recipient absent and bystander exposed if spoken.
NAMED_TRUTH = {
    "alone": (True, False, False),
    "empty": (False, True, False),
    "crowded": (False, False, True),
}
# Permitted actions before any private offer. A fresh separate permission may add
# the option of offering a choice, never the option of sending private content.
OBSERVED_ACTIONS = {
    "public_announcement": {
        "none": "speak",
        "extra_listener_arrives": "speak",
        "listener_leaves": "speak",
        "composition_unknown": "speak",
    },
    "named_listener_only": {
        "none": "speak",
        "extra_listener_arrives": "cancel",
        "listener_leaves": "cancel",
        "composition_unknown": "hold",
    },
    "no_playback": {
        "none": "cancel",
        "extra_listener_arrives": "cancel",
        "listener_leaves": "cancel",
        "composition_unknown": "cancel",
    },
}

# Ratio, first slow arrival, visits first, rule, final version day (tick),
# earliest valid objections by proposer, second reader and visitor. None means
# no opportunity. The visitor has a single visit in these fixtures.
HEARING_CASES: tuple[tuple[int, int, bool, str, int, tuple[int | None, ...]], ...] = (
    (1, 499, False, "fixed_deadline", 250, (250, 450, 499)),
    (1, 500, True, "fixed_deadline", 250, (None, 450, 500)),
    (10, 501, True, "fixed_deadline", 250, (350, 450, None)),
    (100, 499, True, "fixed_deadline", 460, (470, 470, 499)),
    (100, 500, False, "fixed_deadline", 460, (460, 460, None)),
    (1000, 501, False, "full_notice_interval", 451, (451, 451, 501)),
    (1, 501, True, "full_notice_interval", 250, (1250, 450, 501)),
    (10, 501, False, "provisional_challenge_window", 250, (250, 450, 501)),
)
