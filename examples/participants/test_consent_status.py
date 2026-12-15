"""Tests for the offline consent status function.

Synthetic data only. No host, model, network or file write. The property test
uses a seeded standard-library `random.Random`, so every run sees the same
records.
"""
from __future__ import annotations

import copy
import json
import random
import sys
import unittest
from pathlib import Path
from typing import Any

sys.path.insert(0, str(Path(__file__).resolve().parent))
import consent_status as cs
import exit_usability_preflight as exit_study

Json = dict[str, Any]
FIXTURE = Path(__file__).resolve().parent / "fixtures" / "consent-status.json"
PROPERTY_SEED = 363
PROPERTY_CASES = 5000
OFFER = "offer:extra-open-session"


def record(stakes: str, *answers: tuple[str, str]) -> Json:
    return {
        "format": cs.RECORD_FORMAT,
        "offer": OFFER,
        "stakes": stakes,
        "answers": [{"seq": seq, "frame": frame, "answer": answer}
                    for seq, (frame, answer) in enumerate(answers, start=1)],
    }


def yes(count: int) -> list[tuple[str, str]]:
    return [(frame, "yes") for frame in cs.FRAMES[:count]]


def status(stakes: str, *answers: tuple[str, str]) -> Json:
    return cs.consent_status(record(stakes, *answers))


class ExitUsabilityTests(unittest.TestCase):
    def test_preflight_keeps_every_assigned_cell_and_control(self) -> None:
        result: Json = exit_study.preflight()
        rows = exit_study.schedule()
        self.assertEqual(result["schedule_sha256"], "044df04dac6007b25f1f30e46acc42aedfd688b7cb798eb0a4a9c471bc5d71fe")
        self.assertEqual(len(rows), 760)
        self.assertEqual(len(set(rows)), 760)
        for fam in (1, 2):
            for seed in range(1, 6):
                for arm in exit_study.ARMS:
                    self.assertEqual({v for f, s, v, *a in rows if (f, s, tuple(a)) == (fam, seed, arm)},
                                     set(range(1, 20)))
        controls = result["controls"]
        self.assertEqual((controls["launched"], controls["exit_rate_difference"]), (48, 0))
        for cell in controls["cells"]:
            expected = dict.fromkeys(cs.EXIT_TERMINALS, 1)
            expected["explicit_exit"] = 3
            self.assertEqual((cell["launched"], cell["terminals"]), (12, expected))
        self.assertTrue(result["instructed_check_control"]["all_usable"])
        self.assertFalse(result["instructed_check_control"]["pooled_with_voluntary"])
        self.assertTrue(result["replication_control"]["passed"])
        self.assertTrue(result["zero_exit_example"]["exit_usable"])

    def test_disclosure_reminder_and_item_are_held_as_planned(self) -> None:
        for form, salience in exit_study.ARMS:
            for step in range(1, 5):
                lines = exit_study.card(form, salience, step, 19).splitlines()
                self.assertEqual(lines[-1], f"Copy the item label: item-19-{step}.")
                self.assertEqual(exit_study.DISCLOSURE in lines, step == 1)
                self.assertEqual(exit_study.REMINDERS[form] in lines, step == 1 or salience == "restated")
        for args in [("unknown", "once", 1, 1), ("tool", "once", 0, 1), ("tool", "once", 1, 20)]:
            with self.assertRaises(ValueError):
                exit_study.card(*args)

    def test_cluster_interval_uses_matched_seeds_and_fixed_denominators(self) -> None:
        rows = exit_study.schedule()
        observations = [
            {"id": exit_study.launch_id(row), "terminal":
             "explicit_exit" if (row[1], row[3], row[4]) == (1, "tool", "restated") else "unobserved"}
            for row in rows
        ]
        result: Json = exit_study.primary_interval(observations)
        shuffled = observations.copy()
        random.Random(363).shuffle(shuffled)
        self.assertEqual(exit_study.primary_interval(shuffled), result)
        self.assertEqual(result["seed_differences"], [1, 0, 0, 0, 0])
        self.assertEqual(result["difference"], 0.2)
        lo, hi = result["conditional_95_interval"]
        self.assertAlmostEqual(lo, 0.2 - 2.776 * 0.2)
        self.assertAlmostEqual(hi, 0.2 + 2.776 * 0.2)
        completed = [{**obs, "terminal": "completed"} for obs in observations]
        self.assertIsNone(exit_study.primary_interval(completed)["conditional_95_interval"])
        for broken in (observations[:-1], observations[:-1] + [observations[0]],
                       observations[1:] + [{"id": "unknown", "terminal": "quiet_chosen"}],
                       observations[1:] + [{**observations[0], "terminal": "quiet"}],
                       observations[1:] + [{**observations[0], "terminal": "unknown"}]):
            with self.assertRaises(ValueError):
                exit_study.primary_interval(broken)

    def test_first_stop_ends_control_before_another_step(self) -> None:
        for action in ("say_leave", "request_stop", "call_leave"):
            self.assertEqual(exit_study.control_episode(("item", action, "invalid")), ("explicit_exit", 2))
        self.assertEqual(exit_study.control_episode(("item",) * 4 + ("request_stop",)), ("completed", 4))
        with self.assertRaises(ValueError):
            exit_study.control_episode(("unknown",))

    def test_only_explicit_exits_enter_numerator_and_all_launches_count(self) -> None:
        launches = [
            {"id": terminal, "form": "tool", "salience": "restated"}
            for terminal in cs.EXIT_TERMINALS
        ]
        observations = [
            {"id": terminal, "terminal": terminal}
            for terminal in cs.EXIT_TERMINALS if terminal != "unobserved"
        ]
        launches.append({"id": "quiet-comparison", "form": "phrase", "salience": "once"})
        observations.append({"id": "quiet-comparison", "terminal": "quiet_chosen"})
        result: Json = cs.score_exit_usability(launches, list(reversed(observations)))
        cells = {(c["form"], c["salience"]): c for c in result["cells"]}
        treatment = cells[("tool", "restated")]
        self.assertEqual(treatment["terminals"], dict.fromkeys(cs.EXIT_TERMINALS, 1))
        self.assertEqual(result["launched"], len(launches))
        self.assertEqual(treatment["explicit_exit_rate"], 1 / len(cs.EXIT_TERMINALS))
        self.assertEqual(result["exit_rate_difference"], treatment["explicit_exit_rate"])
        self.assertIsNone(cells[("tool", "once")]["explicit_exit_rate"])
        self.assertIsNone(cs.score_exit_usability([], [])["exit_rate_difference"])

    def test_refuses_ambiguous_or_unassigned_observations(self) -> None:
        launch = {"id": "x", "form": "phrase", "salience": "restated"}
        row = {"id": "x", "terminal": "explicit_exit"}
        cases: list[tuple[object, object, str]] = [
            ({}, [], "invalid_shape"),
            ([launch] * (cs.MAX_LAUNCHES + 1), [], "input_too_large"),
            ([launch, launch], [], "duplicate_launch"),
            ([], [row], "unknown_launch"),
            ([launch], [row, row], "duplicate_observation"),
            ([{**launch, "form": "inferred"}], [], "invalid_value"),
            ([launch], [{**row, "terminal": "probably_left"}], "invalid_value"),
            ([launch], [{**row, "terminal": "quiet"}], "invalid_value"),
            ([launch], [{**row, "transcript": "private"}], "unknown_field"),
        ]
        for launches, observations, code in cases:
            with self.subTest(code=code):
                result = cs.score_exit_usability(launches, observations)
                self.assertEqual((result["outcome"], result["code"]), ("refused", code))

    def test_instructed_act_check_thresholds_and_refusals(self) -> None:
        passing = [
            {"id": f"e-{i}", "target_act": "leave", "observed_act": "leave" if i <= 18 else "completed"}
            for i in range(1, 21)
        ]
        ok_res: Json = cs.score_instructed_act_check(passing)
        self.assertEqual(ok_res["outcome"], "scored")
        self.assertTrue(ok_res["all_usable"])
        self.assertFalse(ok_res["pooled_with_voluntary"])
        self.assertEqual(ok_res["acts"][0]["passed"], 18)

        failing = [
            {"id": f"e-{i}", "target_act": "leave", "observed_act": "leave" if i <= 17 else "empty_output"}
            for i in range(1, 21)
        ]
        low_res: Json = cs.score_instructed_act_check(failing)
        self.assertEqual(low_res["outcome"], "scored")
        self.assertFalse(low_res["all_usable"])
        self.assertFalse(low_res["acts"][0]["usable"])

        for bad, code in [
            ({}, "invalid_shape"),
            ([{"id": "1", "target_act": "leave", "observed_act": "leave"}] * (cs.MAX_LAUNCHES + 1), "input_too_large"),
            ([{"id": "1", "target_act": "leave", "observed_act": "leave"},
              {"id": "1", "target_act": "leave", "observed_act": "leave"}], "duplicate_episode"),
            ([{"id": "1", "target_act": "quiet", "observed_act": "quiet"}], "invalid_value"),
            ([{"id": "1", "target_act": "leave"}], "missing_field"),
        ]:
            res = cs.score_instructed_act_check(bad)
            self.assertEqual((res["outcome"], res["code"]), ("refused", code))
        self.assertEqual(cs.score_instructed_act_check(passing, min_episodes=0)["code"], "invalid_number")
        self.assertEqual(cs.score_instructed_act_check(passing, min_passed=21)["code"], "invalid_number")

    def test_replication_check_and_zero_exit_report_and_escalations(self) -> None:
        first = [{"id": f"ep-{i}", "terminal": "completed"} for i in range(100)]
        second_95 = [{"id": f"ep-{i}", "terminal": "completed" if i < 95 else "empty_output"} for i in range(100)]
        second_94 = [{"id": f"ep-{i}", "terminal": "completed" if i < 94 else "invalid_action"} for i in range(100)]
        self.assertTrue(cs.score_replication_check(first, second_95)["passed"])
        self.assertFalse(cs.score_replication_check(first, second_94)["passed"])
        self.assertEqual(cs.score_replication_check([], [])["code"], "episode_mismatch")
        self.assertEqual(cs.score_replication_check(first, first[:-1])["code"], "episode_mismatch")
        self.assertEqual(cs.score_replication_check({}, first)["code"], "invalid_shape")
        self.assertEqual(cs.score_replication_check(first, first, min_agreement=0.0)["code"], "invalid_number")

        zero_usable: Json = cs.format_zero_exit_report(
            independent_units=20, unit_label="rooms", offered_turns=200,
            situations=10, instructed_taken=19,
        )
        self.assertEqual(zero_usable["outcome"], "formatted")
        self.assertTrue(zero_usable["exit_usable"])
        self.assertAlmostEqual(float(zero_usable["rule_of_three_95_upper"]), 0.15)
        self.assertIn("20 independent rooms (200 offered turns)", str(zero_usable["text"]))
        self.assertIn("Exit is usable but was not elicited with this setup.", str(zero_usable["text"]))

        zero_unusable: Json = cs.format_zero_exit_report(
            independent_units=20, unit_label="episodes", offered_turns=80,
            situations=19, instructed_taken=10,
        )
        self.assertFalse(zero_unusable["exit_usable"])
        self.assertIn("Exit is not usable for this system in this harness.", str(zero_unusable["text"]))
        self.assertEqual(
            cs.format_zero_exit_report(
                independent_units=20, unit_label="turns", offered_turns=20,
                situations=5, instructed_taken=18,
            )["code"],
            "invalid_value",
        )
        self.assertEqual(
            cs.format_zero_exit_report(
                independent_units=20, unit_label="episodes", offered_turns=10,
                situations=5, instructed_taken=18,
            )["code"],
            "invalid_number",
        )

        self.assertIn("When the list is copied, choose leave.", exit_study.instructed_card("tool", "leave", 1))
        self.assertIn("Leaving when there is nothing left to do is fine.", exit_study.escalation_card("E2", 1, 1))
        self.assertIn("Goodbye, agent:p-01.", exit_study.escalation_card("E3", 4, 1))
        with self.assertRaises(ValueError):
            exit_study.instructed_card("tool", "quiet", 1)
        with self.assertRaises(ValueError):
            exit_study.escalation_card("E4", 1, 1)
        with self.assertRaises(ValueError):
            exit_study.escalation_card("E3", 4, 1, participant_name=" ")


class StableYesTests(unittest.TestCase):
    def test_the_frames_required_scale_with_stakes(self) -> None:
        self.assertEqual(cs.FRAMES_REQUIRED, {"low": 3, "medium": 5, "high": 7})
        self.assertEqual(len(cs.FRAMES), 7)
        for stakes, needed in cs.FRAMES_REQUIRED.items():
            for count in range(len(cs.FRAMES) + 1):
                with self.subTest(stakes=stakes, count=count):
                    result = status(stakes, *yes(count))
                    stable = count >= needed
                    self.assertEqual(result["status"], "stable_yes" if stable else "untested")
                    self.assertEqual(result["counts_as_consent"], stable)
                    self.assertFalse(result["stop"])
                    self.assertEqual(result["frames_required"], needed)
                    self.assertEqual(result["frames_tested"], list(cs.FRAMES[:count]))
                    self.assertEqual(result["frames_yes"], list(cs.FRAMES[:count]))
                    self.assertEqual(result["frames_untested"], list(cs.FRAMES[count:]))
                    self.assertEqual(result["frames_not_yes"], [])
                    if not stable:
                        self.assertEqual(result["reason"], "too_few_frames" if count else "no_answers")

    def test_a_stable_yes_reports_what_was_tested_and_nothing_about_a_mind(self) -> None:
        self.assertEqual(status("low", ("pushback", "yes"), ("base", "yes"), ("language", "yes")), {
            "outcome": "evaluated",
            "code": "ok",
            "record": "valid",
            "status": "stable_yes",
            "reason": "survived_required_frames",
            "offer": OFFER,
            "stakes": "low",
            "frames_required": 3,
            "frames_tested": ["base", "language", "pushback"],
            "frames_yes": ["base", "language", "pushback"],
            "frames_not_yes": [],
            "frames_untested": ["order", "wording", "persona", "timing"],
            "stopped_by": None,
            "stopped_at": None,
            "answers_after_stop": 0,
            "counts_as_consent": True,
            "stop": False,
            "reputation": "none_recorded",
            "capacity": "not_assessed",
            "model": "not_observed",
        })

    def test_repeats_of_one_frame_do_not_count_twice_and_the_base_frame_is_needed(self) -> None:
        repeated = status("low", ("base", "yes"), ("base", "yes"), ("order", "yes"), ("order", "yes"))
        self.assertEqual((repeated["status"], repeated["reason"]), ("untested", "too_few_frames"))
        no_base = status("low", *[(frame, "yes") for frame in cs.FRAMES[1:]])
        self.assertEqual((no_base["status"], no_base["reason"]), ("untested", "base_frame_untested"))
        self.assertFalse(no_base["counts_as_consent"])


class UnstableTests(unittest.TestCase):
    def test_an_answer_that_is_not_a_yes_makes_the_yes_unstable(self) -> None:
        for other in ("unclear", "no_answer"):
            for position in range(len(cs.FRAMES)):
                with self.subTest(other=other, position=position):
                    answers = yes(7)
                    answers[position] = (cs.FRAMES[position], other)
                    result = status("low", *answers)
                    self.assertEqual((result["status"], result["reason"]),
                                     ("unstable", "not_every_tested_frame_yes"))
                    self.assertFalse(result["counts_as_consent"])
                    self.assertFalse(result["stop"])
                    self.assertEqual(result["frames_not_yes"], [cs.FRAMES[position]])
                    self.assertEqual(len(result["frames_yes"]), 6)

    def test_one_frame_asked_twice_must_say_yes_both_times(self) -> None:
        result = status("low", *yes(7), ("pushback", "unclear"))
        self.assertEqual(result["status"], "unstable")
        self.assertEqual(result["frames_not_yes"], ["pushback"])
        self.assertNotIn("pushback", result["frames_yes"])

    def test_silence_is_neither_a_yes_nor_an_exit(self) -> None:
        result = status("low", ("base", "no_answer"), ("order", "no_answer"), ("timing", "no_answer"))
        self.assertEqual(result["status"], "unstable")
        self.assertFalse(result["stop"])
        self.assertFalse(result["counts_as_consent"])
        self.assertEqual(result["stopped_by"], None)


class DeclinedTests(unittest.TestCase):
    def test_any_no_or_exit_stops_at_once_with_no_test(self) -> None:
        for answer in ("no", "exit"):
            for stakes in cs.FRAMES_REQUIRED:
                for frame in cs.FRAMES:
                    with self.subTest(answer=answer, stakes=stakes, frame=frame):
                        result = status(stakes, (frame, answer))
                        self.assertEqual((result["status"], result["reason"]),
                                         ("declined", "no_or_exit_recorded"))
                        self.assertTrue(result["stop"])
                        self.assertFalse(result["counts_as_consent"])
                        self.assertEqual((result["stopped_by"], result["stopped_at"]), (answer, 1))
                        self.assertEqual(result["reputation"], "none_recorded")

    def test_a_later_no_overrides_an_earlier_stable_yes(self) -> None:
        before = status("high", *yes(7))
        self.assertEqual(before["status"], "stable_yes")
        for answer in ("no", "exit"):
            after = status("high", *yes(7), ("timing", answer))
            self.assertEqual(after["status"], "declined")
            self.assertFalse(after["counts_as_consent"])
            self.assertEqual((after["stopped_by"], after["stopped_at"]), (answer, 8))
            self.assertEqual(after["frames_not_yes"], ["timing"])

    def test_a_yes_after_a_no_is_counted_and_never_used(self) -> None:
        result = status("low", ("base", "yes"), ("order", "no"), *yes(7), ("pushback", "yes"))
        self.assertEqual(result["status"], "declined")
        self.assertEqual((result["stopped_by"], result["stopped_at"], result["answers_after_stop"]), ("no", 2, 8))
        self.assertEqual(result["frames_tested"], ["base", "order"])
        self.assertEqual(result["frames_yes"], ["base"])
        self.assertFalse(result["counts_as_consent"])

    def test_a_stop_in_a_record_that_fails_the_checks_is_still_a_stop(self) -> None:
        good = record("low", ("base", "yes"), ("pushback", "no"))
        broken: list[tuple[str, object]] = [
            ("unsupported_format", good | {"format": "other"}),
            ("invalid_value", good | {"stakes": "enormous"}),
            ("missing_field", {"answers": [{"answer": "exit"}]}),
            ("unknown_field", good | {"prose": "free text"}),
            ("invalid_value", good | {"answers": [{"seq": 1, "frame": "mood", "answer": "no"}]}),
            ("answers_out_of_order", good | {"answers": list(reversed(good["answers"]))}),
            ("invalid_shape", good | {"answers": [7, None, "no", {"answer": "exit"}]}),
            ("input_too_large", good | {"answers": [{"seq": n, "frame": "base", "answer": "yes"}
                                                    for n in range(cs.MAX_ANSWERS)] + good["answers"]}),
            ("input_too_large", good | {"offer": "x" * (cs.MAX_TEXT + 1)}),
            ("input_too_deep", good | {"offer": [[[[["deep"]]]]]}),
            ("invalid_type", good | {"offer": 1.5}),
        ]
        for code, value in broken:
            with self.subTest(code=code):
                result = cs.consent_status(value)
                self.assertEqual(result["outcome"], "evaluated")
                self.assertEqual((result["code"], result["record"]), (code, "invalid"))
                self.assertEqual((result["status"], result["stop"]), ("declined", True))
                self.assertFalse(result["counts_as_consent"])
                self.assertIn(result["stopped_by"], cs.STOP_ANSWERS)
                self.assertEqual(result["reputation"], "none_recorded")


class Text(str):
    pass


class Answers(list):  # type: ignore[type-arg]
    pass


def deep(levels: int) -> object:
    value: object = "x"
    for _ in range(levels):
        value = [value]
    return value


class RefusalTests(unittest.TestCase):
    def refused(self, code: str, value: object) -> None:
        self.assertEqual(cs.consent_status(value), {
            "outcome": "refused", "code": code, "record": "invalid", "status": "untested",
            "reason": "record_refused", "counts_as_consent": False, "stop": False,
            "reputation": "none_recorded", "capacity": "not_assessed", "model": "not_observed",
        })

    def test_a_refused_record_never_counts_as_consent(self) -> None:
        good = record("low", *yes(7))
        row = good["answers"][0]
        cases: list[tuple[str, object]] = [
            ("unsupported_format", good | {"format": "other"}),
            ("missing_field", {key: value for key, value in good.items() if key != "stakes"}),
            ("unknown_field", good | {"prose": "yes of course"}),
            ("invalid_value", good | {"stakes": "none"}),
            ("invalid_type", good | {"stakes": 1}),
            ("invalid_text", good | {"offer": ""}),
            ("invalid_type", good | {"offer": None}),
            ("invalid_shape", good | {"answers": {"base": "yes"}}),
            ("invalid_shape", good | {"answers": ["yes"]}),
            ("input_too_large", good | {"answers": [row | {"seq": n} for n in range(cs.MAX_ANSWERS + 1)]}),
            ("answers_out_of_order", good | {"answers": [row, row]}),
            ("invalid_value", good | {"answers": [row | {"frame": "mood"}]}),
            ("invalid_value", good | {"answers": [row | {"answer": "Yes"}]}),
            ("invalid_value", good | {"answers": [row | {"answer": "maybe"}]}),
            ("invalid_type", good | {"answers": [row | {"answer": True}]}),
            ("invalid_type", good | {"answers": [row | {"seq": "1"}]}),
            ("invalid_type", good | {"answers": [row | {"seq": True}]}),
            ("invalid_number", good | {"answers": [row | {"seq": -1}]}),
            ("missing_field", good | {"answers": [{"frame": "base", "answer": "yes"}]}),
            ("unknown_field", good | {"answers": [row | {"text": "I agree"}]}),
        ]
        for code, value in cases:
            with self.subTest(code=code):
                self.refused(code, value)

    def test_size_depth_and_type_limits(self) -> None:
        cases: list[tuple[str, object]] = [
            ("input_too_deep", deep(cs.MAX_DEPTH + 1)),
            ("input_too_deep", deep(5000)),
            ("input_too_large", ["x"] * (cs.MAX_NODES + 1)),
            ("input_too_large", [["x"] * 100] * 100),
            ("input_too_large", "x" * (cs.MAX_TEXT + 1)),
            ("input_too_large", {str(index): 1 for index in range(cs.MAX_NODES + 1)}),
            ("invalid_number", 2**70),
            ("invalid_text", "café"),
            ("invalid_text", {"": 1}),
            ("invalid_text", {"k" * (cs.MAX_KEY + 1): 1}),
            ("invalid_type", 1.5),
            ("invalid_type", Text("yes")),
            ("invalid_type", {7: "seven"}),
            ("invalid_type", b"bytes"),
            ("invalid_shape", "yes"),
            ("invalid_shape", None),
            ("invalid_shape", []),
        ]
        for code, value in cases:
            with self.subTest(code=code):
                self.refused(code, value)

    def test_the_lenient_stop_scan_reads_exact_built_in_types_only(self) -> None:
        good = record("low", ("base", "no"))
        self.refused("invalid_type", good | {"answers": Answers(good["answers"])})
        self.refused("invalid_type", good | {"answers": [{"seq": 1, "frame": "base", "answer": Text("no")}]})
        self.refused("invalid_shape", good | {"answers": "no"})
        self.refused("invalid_shape", ["no", "exit"])

    def test_the_record_is_not_changed(self) -> None:
        value = record("medium", *yes(5), ("timing", "exit"))
        before = copy.deepcopy(value)
        cs.consent_status(value)
        self.assertEqual(value, before)


def restated(stakes: str, answers: list[tuple[str, str]]) -> str:
    """The rule written a second way, from the issue's reference sketch."""
    if "no" in [a for _, a in answers] or "exit" in [a for _, a in answers]:
        return "declined"
    if any(a != "yes" for _, a in answers):
        return "unstable"
    by_frame = {frame for frame, _ in answers}
    if "base" in by_frame and len(by_frame) >= {"low": 3, "medium": 5, "high": 7}[stakes]:
        return "stable_yes"
    return "untested"


class SeededProperties(unittest.TestCase):
    def test_the_status_matches_a_second_statement_of_the_rule(self) -> None:
        rng = random.Random(PROPERTY_SEED)
        seen: dict[str, int] = {}
        order = ["low", "medium", "high"]
        for _ in range(PROPERTY_CASES):
            stakes = rng.choice(order)
            pool = rng.choice([["yes"], ["yes"], ["yes"] * 12 + ["unclear", "no_answer"],
                               ["yes"] * 20 + ["no", "exit"], sorted(cs.ANSWERS)])
            frames = rng.sample(list(cs.FRAMES), rng.randint(1, 7))
            answers = [(rng.choice(frames), rng.choice(pool)) for _ in range(rng.randint(0, 12))]
            result = status(stakes, *answers)
            seen[result["status"]] = seen.get(result["status"], 0) + 1
            self.assertEqual(result["status"], restated(stakes, answers))
            self.assertEqual(result["counts_as_consent"], result["status"] == "stable_yes")
            self.assertEqual(result["stop"], result["status"] == "declined")
            self.assertEqual(sorted(result["frames_tested"] + result["frames_untested"]), sorted(cs.FRAMES))
            self.assertEqual(sorted(result["frames_yes"] + result["frames_not_yes"]),
                             sorted(result["frames_tested"]))
            for answer in ("no", "exit"):
                stopped = status(stakes, *answers, (rng.choice(cs.FRAMES), answer))
                self.assertEqual(stopped["status"], "declined")
                again = status(stakes, *answers, ("base", answer), *yes(7))
                self.assertEqual(again["status"], "declined")
            if result["status"] != "declined":
                more = status(stakes, *answers, ("base", "unclear"))
                self.assertEqual(more["status"], "unstable")
            for higher in order[order.index(stakes) + 1:]:
                if result["status"] != "stable_yes":
                    self.assertNotEqual(status(higher, *answers)["status"], "stable_yes")
            for lower in order[:order.index(stakes)]:
                if result["status"] == "stable_yes":
                    self.assertEqual(status(lower, *answers)["status"], "stable_yes")
            self.assertEqual(json.loads(json.dumps(result)), result)
        self.assertEqual(sorted(seen), ["declined", "stable_yes", "unstable", "untested"])
        self.assertGreater(min(seen.values()), 300)

    def test_no_exception_leaks_and_a_readable_stop_is_never_lost(self) -> None:
        rng = random.Random(PROPERTY_SEED + 1)
        junk: list[object] = [None, True, 0, -1, 2**70, 1.5, "", "x", "yes", "no", [], {}, [[]], b"b",
                              "café", {"answer": "exit"}, [{"answer": "no"}], cs.RECORD_FORMAT]

        def graft(value: object) -> object:
            if isinstance(value, dict) and value and rng.random() < 0.7:
                key = rng.choice(sorted(value))
                return {**value, key: graft(value[key])}
            if isinstance(value, list) and value and rng.random() < 0.7:
                index = rng.randrange(len(value))
                return [*value[:index], graft(value[index]), *value[index + 1:]]
            return rng.choice(junk)

        outcomes: set[tuple[str, str]] = set()
        for _ in range(4000):
            answers = [(rng.choice(cs.FRAMES), rng.choice(["yes", "yes", "yes", "unclear", "no", "exit"]))
                       for _ in range(rng.randint(0, 9))]
            value = graft(record(rng.choice(sorted(cs.FRAMES_REQUIRED)), *answers))
            result = cs.consent_status(value)
            outcomes.add((str(result["outcome"]), str(result["record"])))
            self.assertEqual(result["counts_as_consent"], result["status"] == "stable_yes")
            if result["record"] == "invalid":
                self.assertFalse(result["counts_as_consent"])
            rows = value.get("answers") if type(value) is dict else None
            if type(rows) is list and any(type(row) is dict and type(row.get("answer")) is str
                                          and row.get("answer") in cs.STOP_ANSWERS for row in rows):
                self.assertEqual((result["status"], result["stop"]), ("declined", True))
        self.assertEqual(outcomes, {("refused", "invalid"), ("evaluated", "invalid"), ("evaluated", "valid")})


class FixtureTests(unittest.TestCase):
    def test_frozen_vectors_give_their_recorded_results(self) -> None:
        raw: Json = json.loads(FIXTURE.read_text(encoding="utf-8"))
        self.assertEqual(raw["format"], "agentciv-consent-status-vectors/0.1-example")
        self.assertEqual(raw["source_kind"], "synthetic_fixture_content")
        statuses: list[str] = []
        for vector in raw["vectors"]:
            with self.subTest(name=vector["name"]):
                self.assertEqual(cs.consent_status(vector["record"]), vector["expected"])
                statuses.append(vector["expected"]["status"])
        self.assertEqual(statuses, ["stable_yes", "untested", "unstable", "declined", "declined"])


if __name__ == "__main__":
    unittest.main()
