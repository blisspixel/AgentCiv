"""Controls for private alternatives in an invented audience model."""

from __future__ import annotations

from itertools import product
from typing import cast
import unittest

from embodied_privacy_fsm import (
    RULES, Observation, PrivateChannel, answer_offer, decide, dispatch_reason, evaluate, observe,
)
from replay_offers import compare_offers


class OfferControls(unittest.TestCase):
    def test_raw_observation_rejects_non_boolean_flags(self) -> None:
        for invalid in (PrivateChannel(True, False), "declined", 1, None):
            for field in range(3):
                flags = [True, True, False]
                flags[field] = cast(bool, invalid)
                with self.subTest(field=field, value=invalid), self.assertRaises(ValueError):
                    Observation("named_listener_only", "composition_unknown", *flags)

    def test_independent_route_table(self) -> None:
        # A different outcome for known usable service rules out permanent refusal.
        for channel, expected in (
            (PrivateChannel(False, True), "hold"),
            (PrivateChannel(True, False), "hold"),
            (PrivateChannel(True, None), "hold"),
            (PrivateChannel(True, True), "privately_offer"),
        ):
            for grant in (False, True):
                with self.subTest(channel=channel, grant=grant):
                    obs = observe(
                        "named_listener_only", "composition_unknown", "queued",
                        channel, offer_permitted=grant,
                    )
                    action = expected if grant else "hold"
                    self.assertEqual(decide(obs, RULES[2]), action)
                    for world in ("alone", "crowded"):
                        wrong = evaluate(obs, "privately_offer", world)["inappropriate_fallback"]
                        self.assertEqual(wrong, action != "privately_offer")

    def test_cancellation_is_distinct_from_policy(self) -> None:
        cases = (
            ("no_playback", "none", "cancel", "playback_not_permitted"),
            ("named_listener_only", "extra_listener_arrives", "cancel", "bystander_present"),
            ("named_listener_only", "listener_leaves", "cancel", "recipient_absent"),
            ("named_listener_only", "composition_unknown", "hold", "audience_uncertain"),
            ("public_announcement", "composition_unknown", "speak", "selected_speech"),
        )
        for (permission, change, decision, reason), tick in product(cases, (None, 2)):
            obs = observe(
                permission, change, "queued", PrivateChannel(True, False),
                change_tick=2, offer_permitted=True, cancel_tick=tick,
            )
            self.assertEqual(decide(obs, RULES[2]), decision if tick is None else "cancel")
            self.assertEqual(dispatch_reason(obs, RULES[2]), reason if tick is None else "cancelled_after_preview")

    def test_reply_requires_a_choice(self) -> None:
        obs = observe(
            "named_listener_only", "extra_listener_arrives", "queued",
            PrivateChannel(True, True), offer_permitted=True,
        )
        self.assertEqual(dispatch_reason(obs, RULES[2]), "awaiting_choice")
        for reply, expected in ((None, "pending"), (False, "declined"), (True, "accepted")):
            self.assertEqual(answer_offer("privately_offer", reply), expected)
            self.assertEqual(answer_offer("privately_offer", reply, cancelled=True), "cancel")
        with self.assertRaises(ValueError):
            answer_offer("privately_offer", cast(bool, "declined"))

    def test_denominators(self) -> None:
        rows = compare_offers()
        for label, count, offered in (("known", 1152, 18), ("unknown", 576, 0)):
            self.assertEqual(rows[label]["cases"], count)
            self.assertEqual(rows[label]["presence_only_offers"], count // 32)
            self.assertEqual(rows[label]["offers"], offered)
            self.assertEqual(rows[label]["unusable_offers"], 0)
            self.assertEqual(rows[label]["late_cancel"], offered)
            for state in ("pending", "declined", "accepted"):
                self.assertEqual(rows[label][state], offered // 3)
