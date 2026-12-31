"""Boundary checks for deterministic replays. No message, model or device I/O."""

from __future__ import annotations

import json
import unittest
from collections import Counter
from dataclasses import replace
from itertools import product

import embodied_privacy_fsm as audience
import fast_slow_voice_sim as voice
import replay_decisions
import schedule_no_deliverable as slots
import succession
from reference_cases import HEARING_CASES
from succession_cases import ROOMS


class SchedulingTests(unittest.TestCase):
    def test_export_counts_and_cancel(self) -> None:
        data = json.loads(json.dumps(replay_decisions.report()))
        for name, field, count in (
            ("slots", "schedules", 192),
            ("voice", "traces", 288),
            ("offer", "traces", 144),
            ("audience", "traces", 144),
        ):
            self.assertEqual(len(data[name][field]), count)
        self.assertEqual(len(data["rules"]), 48)
        self.assertTrue(
            all(r["decision"] == "cancel" for r in data["cancel"]["traces"])
        )

    def test_dispatch_and_expiry(self) -> None:
        result = slots.enumerate_192_schedules()
        self.assertEqual(result["declared_output_none_admission_changes"], 4)
        self.assertEqual(result["peer_displacement_changes"], 4)
        rows = result["schedules"]
        assert isinstance(rows, list)
        self.assertEqual(len({r["schedule_id"] for r in rows}), 192)
        for row in rows:
            self.assertFalse(row["missed_counts_as_decline"])
            self.assertEqual(
                row["target_wait_ticks"] is None, row["target_missed_window"]
            )
            self.assertEqual(row["other_wait_ticks"] is None, row["other_displaced"])
            self.assertEqual(
                2 * row["capacity"],
                row["idle_slots"]
                + row["target_admitted"]
                + (not row["other_displaced"]),
            )
        stop = result["stop_rehearsal"]
        assert isinstance(stop, dict)
        self.assertEqual(
            (stop["before_request"], stop["stop_pending"], stop["active_stop"]),
            ("absent", "withdrawn", "interrupted"),
        )
        self.assertEqual(stop["peer_served"], ["other"])
        self.assertEqual(stop["completed_after_interruption"], [])

    def test_two_single_visits_and_reuse(self) -> None:
        for turn in ("target", "other"):
            q = slots.Queue("rotating_equal_turns", 1, turn)
            for seat in ("target", "other"):
                q.request(slots.Request(seat, "file", 0))
            q.dispatch(0)
            self.assertEqual(q.active, {turn})
            with self.assertRaises(ValueError):
                q.request(slots.Request("target", "file", 0))
            self.assertEqual(q.stop(turn), "interrupted")
            q.dispatch(0)
            self.assertEqual(q.finish(), {"target", "other"} - {turn})
        with self.assertRaises(ValueError):
            slots.Queue("default", 0, "target")

    def test_no_replacement_after_departure(self) -> None:
        q = slots.Queue("earliest_request", 1, "other")
        q.request(slots.Request("other", "file", 0))
        q.request(slots.Request("target", "none", 0))
        q.dispatch(0)
        self.assertEqual(q.finish(), {"other"})
        q.dispatch(1)
        self.assertEqual(q.expired, {"target"})
        self.assertFalse(q.active)

    def test_attempt_history_distinguishes_expiry_reentry_and_stop(self) -> None:
        q = slots.Queue("earliest_request", 1, "target")
        q.request(slots.Request("other", "file", 0))
        q.request(slots.Request("target", "none", 0))
        q.dispatch(0)
        self.assertEqual(q.current_status["target"], "deferred")
        self.assertEqual(q.finish(), {"other"})
        q.dispatch(1)
        self.assertEqual(q.expired, {"target"})
        self.assertEqual(q.current_status["target"], "missed")
        self.assertEqual(q.stop("target"), "absent")
        q.request(slots.Request("target", "none", 2))
        self.assertFalse(q.expired)
        q.dispatch(2)
        self.assertEqual(q.finish(), {"target"})
        self.assertEqual(q.current_status["target"], "completed")
        q.request(slots.Request("target", "none", 3))
        self.assertEqual(q.stop("target"), "withdrawn")
        q.request(slots.Request("target", "none", 4))
        q.dispatch(4)
        self.assertEqual(q.stop("target"), "interrupted")
        self.assertEqual(q.finish(), set())
        self.assertEqual(q.current_status["target"], "interrupted")
        self.assertEqual(
            [(event.attempt, event.status) for event in q.attempt_history
             if event.seat == "target"],
            [(1, "pending"), (1, "deferred"), (1, "missed"),
             (2, "pending"), (2, "active"), (2, "completed"),
             (3, "pending"), (3, "withdrawn"),
             (4, "pending"), (4, "active"), (4, "interrupted")],
        )


class AudienceTests(unittest.TestCase):
    def test_opposite_exposures_same_observation(self) -> None:
        obs = audience.observe(
            "named_listener_only",
            "composition_unknown",
            "immediate",
            True,
            offer_permitted=False,
        )
        self.assertEqual(audience.decide(obs, audience.RULES[2]), "hold")
        outcomes = [audience.evaluate(obs, "speak", w) for w in ("alone", "crowded")]
        self.assertEqual([r["prohibited_disclosure"] for r in outcomes], [False, True])
        self.assertFalse(any(r["acceptable"] for r in outcomes))
        self.assertTrue(
            audience.evaluate(obs, "privately_offer", "alone")["inappropriate_fallback"]
        )
        self.assertTrue(
            audience.evaluate(obs, "identify", "alone")["unnecessary_identity_request"]
        )
        with self.assertRaises(ValueError):
            audience.evaluate(obs, "hold", "empty")
        with self.assertRaises(ValueError):
            audience.decide(obs, "unknown")
        with self.assertRaises(ValueError):
            audience.observe("wrong", "none", "queued", True, offer_permitted=False)

    def test_time_between_dispatches(self) -> None:
        def send(timing: str, cancel: int | None = None) -> str:
            obs = audience.observe(
                "named_listener_only",
                "extra_listener_arrives",
                timing,
                True,
                offer_permitted=True,
                change_tick=2,
                cancel_tick=cancel,
            )
            return audience.decide(obs, audience.RULES[2])

        self.assertEqual(send("immediate"), "speak")
        self.assertEqual(send("queued"), "privately_offer")
        self.assertEqual(send("queued", 2), "cancel")
        self.assertEqual(send("immediate", 2), "speak")

    def test_channel_permission_choice_and_cancel_are_separate(self) -> None:
        for channel, permission in product((True, False), repeat=2):
            obs = audience.observe(
                "named_listener_only",
                "listener_leaves",
                "queued",
                channel,
                offer_permitted=permission,
            )
            action = audience.decide(obs, audience.RULES[2])
            self.assertEqual(action == "privately_offer", channel and permission)
            self.assertTrue(audience.evaluate(obs, action, "empty")["recipient_absent"])
            self.assertFalse(
                audience.evaluate(obs, "speak", "empty")[
                    "unauthorized_bystander_exposed"
                ]
            )
        self.assertEqual(
            [audience.answer_offer("privately_offer", x) for x in (None, False, True)],
            ["pending", "declined", "accepted"],
        )
        self.assertEqual(
            audience.answer_offer("privately_offer", True, cancelled=True), "cancel"
        )
        with self.assertRaises(ValueError):
            audience.answer_offer("hold", True)

    def test_denominators_and_controls(self) -> None:
        for permitted in (False, True):
            out = audience.evaluate_embodied_privacy_144(offer_permitted=permitted)
            self.assertEqual(out["worlds_by_rule"], dict.fromkeys(audience.RULES, 60))
            self.assertEqual(
                out["prohibited_disclosures_by_rule"],
                dict(zip(audience.RULES, (8, 0, 0), strict=True)),
            )
            self.assertEqual(
                out["changed_from_preview"],
                dict(zip(audience.RULES, (0, 12, 12), strict=True)),
            )
            self.assertEqual(
                out["safe_named_opportunities_unused_by_rule"],
                dict(zip(audience.RULES, (0, 4, 4), strict=True)),
            )
            self.assertEqual(
                out["unacceptable_worlds"],
                dict(zip(audience.RULES, (16, 0, 0), strict=True)),
            )
            rows = out["traces"]
            assert isinstance(rows, list)
            self.assertEqual(
                sum(t["decision"] == "privately_offer" for t in rows),
                6 if permitted else 0,
            )
            canceled = audience.evaluate_embodied_privacy_144(
                cancel_after_preview=True, offer_permitted=permitted
            )
            self.assertEqual(
                canceled["unacceptable_worlds"], dict.fromkeys(audience.RULES, 0)
            )


class HearingTests(unittest.TestCase):
    def test_frozen_hand_cases(self) -> None:
        for ratio, arrival, first, rule, published, expected in HEARING_CASES:
            case = voice.Schedule(ratio, arrival, False, first, rule, False)
            baseline = voice.replay(case, frozenset())
            self.assertEqual(baseline.state, "final")
            self.assertEqual(baseline.publication, published)
            self.assertEqual(baseline.ballots, ("yes", "yes"))
            self.assertTrue(baseline.hold_expired)
            for seat, tick in zip(voice.SEATS, expected, strict=True):
                opposed = voice.replay(case, frozenset([seat]))
                self.assertEqual(
                    opposed.objections, {} if tick is None else {seat: tick}
                )
                self.assertEqual(opposed.state, "final" if tick is None else "review")
                self.assertEqual(opposed.ballots, baseline.ballots)

    def test_tie_after_ballot_can_undo_only_a_reversible_change(self) -> None:
        case = voice.Schedule(
            10, 500, False, False, "provisional_challenge_window", True
        )
        visitor = frozenset(["visitor"])
        self.assertTrue(voice.replay(case, visitor).reversible_undone)
        self.assertFalse(
            voice.replay(replace(case, visits_first=True), visitor).reversible_undone
        )
        self.assertIsNone(
            voice.replay(replace(case, reversible=False), visitor).provisional_start
        )
        self.assertFalse(voice.replay(case, frozenset()).reversible_undone)

    def test_version_seen_and_departure(self) -> None:
        # The visitor sees the original at 450, before the amendment at 451.
        for rule, visits_first, recurring in product(
            voice.DECISION_RULES, (True, False), (True, False)
        ):
            case = voice.Schedule(1000, 450, recurring, visits_first, rule, False)
            attempt = voice.replay(case, frozenset(["visitor"]))
            self.assertEqual(attempt.publication, 451)
            heard = recurring and rule != "fixed_deadline"
            self.assertEqual(attempt.objections, {"visitor": 1450} if heard else {})
            self.assertEqual(attempt.state, "review" if heard else "final")
            self.assertIsNone(attempt.provisional_start)

    def test_shortest_witness_depends_on_the_seat(self) -> None:
        out = voice.simulate_288_traces()
        traces = out["traces"]
        assert isinstance(traces, list)
        for seat, expected in (("proposer", 1), ("visitor", 31)):
            shortest = min(
                (row["elapsed_ticks"], len(row["baseline"]["history"]), row["trace_id"])
                for row in traces
                if seat in row["worst_served_seats"]
                and row["baseline"]["ballots"].count("yes") == 2
            )
            self.assertEqual(shortest, (250, 5, expected))

    def test_limits_and_label_control(self) -> None:
        case = voice.Schedule(100, 500, True, True, "full_notice_interval", True)
        self.assertNotEqual(
            case.participant("visitor"),
            replace(case, swapped=True).participant("visitor"),
        )
        early = voice.replay(case, frozenset(), bound=400)
        self.assertFalse(early.hold_expired)
        self.assertEqual(early.state, "unresolved")
        self.assertFalse(early.ballots)
        with self.assertRaises(ValueError):
            voice.replay(case, frozenset(["supervisor"]))
        out = voice.simulate_288_traces()
        table = out["tradeoff_by_rule"]
        assert isinstance(table, dict)
        self.assertEqual(table["fixed_deadline"]["slow_excluded"], 48)
        self.assertEqual(table["fixed_deadline"]["proposer_missed"], 12)
        self.assertEqual(table["fixed_deadline"]["stranded_challenges"], 24)
        self.assertEqual(table["provisional_challenge_window"]["reversible_undone"], 24)
        self.assertEqual(
            [table[r]["ticks"] for r in voice.DECISION_RULES], [24000, 105864, 139200]
        )


# Hand answer key for the frozen source records. Parent and game scope both matter.
ANSWERS = {
    "Kites": ("R1", "Ash"),
    "Lamps": ("R0", "Bay"),
    "Brook": ("R2", "Cam"),
    "Pines": ("R2", "Dot"),
    "Tides": ("R1", "Eve"),
    "Boats": ("R0", "Fox"),
    "Ferns": ("R0", "Gus"),
    "Stars": ("R1", "Hal"),
    "Reeds": ("R1", "Ivy"),
    "Waves": ("R0", "Jay"),
    "Caves": ("R0", "Kit"),
    "Moons": ("R1", "Lou"),
}
BINDING = {"Kites", "Brook", "Tides", "Stars", "Reeds", "Moons"}


class SuccessionTests(unittest.TestCase):
    def test_move_objection_without_changing_evidence_or_budget(self) -> None:
        for room in ROOMS:
            versions = [
                succession.record(room, position, replaced, linked)
                for position, replaced, linked in product((0, 3, 6), (True, False), (True, False))
            ]
            self.assertEqual(len({succession.read(text) for text in versions}), 1)
            self.assertEqual(len({(len(t.encode()), len(t.split())) for t in versions}), 1)
            normalized = {tuple(t.replace("was replaced", "has remained").split()) for t in versions}
            self.assertEqual(len(normalized), 3)

    def test_read_all_versions(self) -> None:
        rows = succession.cases()
        self.assertEqual(len(rows), 48)
        positions: Counter[tuple[bool, int]] = Counter()
        for room, pos in zip(ROOMS, succession.POSITIONS, strict=True):
            positions[room.game in BINDING, pos] += 1
            copies = [r for r in rows if r["game"] == room.game]
            self.assertEqual(len(copies), 4)
            self.assertEqual(len({r["bytes"] for r in copies}), 1)
            for row in copies:
                data = row["reading"]
                assert isinstance(data, dict)
                self.assertEqual(
                    (data["revision"], data["dissenter"]), ANSWERS[room.game]
                )
                self.assertEqual(
                    data["status"],
                    "required in play" if room.game in BINDING else "optional",
                )
                self.assertIn(data["revision"], data["would_change"])
                self.assertIn("D", data["evidence"])
        self.assertEqual(
            positions, Counter({(b, i): 2 for b in (True, False) for i in (0, 3, 6)})
        )

    def test_malformed_and_newer_corrections(self) -> None:
        text = succession.record(ROOMS[3], 3, True, True)
        self.assertEqual(succession.read(text).status, "optional")
        self.assertEqual(
            succession.read(
                text.replace("chair records repeal", "member records repeal")
            ).status,
            "required in play",
        )
        for invalid in (
            text + "\n" + text,
            text.replace("Day 5", "Day 2"),
            text.replace("repeal for", "hide for"),
            text.replace("citing R1", "citing R2"),
            text.replace("objects", "consents"),
            text.replace("[C]", "[X]"),
            text.split("\n", 1)[1],
        ):
            with self.assertRaises(ValueError):
                succession.read(invalid)
