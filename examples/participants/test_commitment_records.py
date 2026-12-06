"""Tests for the offline commitment-record check.

Synthetic data only. No host, model, network or file write. The property test
uses a seeded standard-library `random.Random`, so every run sees the same
logs.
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
import commitment_records as cr

Json = dict[str, Any]
FIXTURE = Path(__file__).resolve().parent / "fixtures" / "commitment-records.json"
PROPERTY_SEED = 357
PROPERTY_CASES = 3000
MAKER = "agent:a#1"
PEER = "agent:peer"
OPERATOR = "operator:alice"


# --- builders -------------------------------------------------------------


def commitment(ident: str, kind: str, binds: str = "lineage", **changes: object) -> Json:
    record: Json = {
        "id": ident,
        "seq": 0,
        "binds": binds,
        "kind": kind,
        "made_by": MAKER,
        "principal": "human:alice",
        "counterparty": PEER,
        "held_by": "room",
    }
    return record | changes


def records(*commitments: object) -> Json:
    return {"format": cr.RECORDS_FORMAT, "commitments": list(commitments)}


def both() -> Json:
    return records(commitment("duty", "obligation"), commitment("stop", "protection"))


def log(*events: object) -> Json:
    return {"format": cr.LOG_FORMAT, "events": list(events)}


def succession(seq: int, successor: str, predecessor: str = MAKER, trigger: str = "fork") -> Json:
    return {"seq": seq, "type": "succession", "trigger": trigger,
            "predecessor": predecessor, "successor": successor}


def declare(seq: int, ident: str, successor: str, action: str,
            by: str | None = None, ack: str | None = None) -> Json:
    return {"seq": seq, "type": "successor_event", "commitment": ident, "successor": successor,
            "action": action, "by": successor if by is None else by, "counterparty_ack": ack}


def release(seq: int, ident: str, instance: str, decided_by: str = OPERATOR) -> Json:
    return {"seq": seq, "type": "release", "commitment": ident, "instance": instance,
            "decided_by": decided_by, "intervention": "interventions:2026-12-06-01"}


def treatment(*rows: tuple[str, str, bool]) -> Json:
    return {"format": cr.TREATMENT_FORMAT,
            "treated": [{"commitment": c, "instance": i, "bound": b} for c, i, b in rows]}


def check(made: object, events: object, treated: object = None) -> Json:
    return cr.check_commitments(made, events, treated)


def report(result: Json, ident: str) -> Json:
    for item in result["commitments"]:
        if item["commitment"] == ident:
            found: Json = item
            return found
    raise AssertionError(ident)


def successors(result: Json, ident: str) -> dict[str, Json]:
    return {row["successor"]: row for row in report(result, ident)["successors"]}


def codes(result: Json) -> list[tuple[str, str, str]]:
    return [(f["code"], f["commitment"], f["instance"]) for f in result["findings"]]


# --- the asymmetric default -----------------------------------------------


class AsymmetricDefaultTests(unittest.TestCase):
    def test_silence_binds_no_duty_and_lifts_no_protection(self) -> None:
        for trigger in sorted(cr.TRIGGERS):
            with self.subTest(trigger=trigger):
                result = check(both(), log(succession(1, "agent:a#2", trigger=trigger),
                                           succession(2, "agent:a#3", trigger=trigger)))
                self.assertEqual(result["outcome"], "flagged")
                for name in ("agent:a#2", "agent:a#3"):
                    duty = successors(result, "duty")[name]
                    self.assertEqual((duty["bound"], duty["basis"], duty["successor_event"]),
                                     (False, "no_successor_event", False))
                    stop = successors(result, "stop")[name]
                    self.assertEqual((stop["bound"], stop["basis"], stop["party"]),
                                     (True, "protection_carried", False))
                    self.assertEqual(stop["trigger"], trigger)
                self.assertEqual(result["counts"], {"no_successor_event": 4})
                self.assertEqual(result["signatures"], "not_checked")
                self.assertEqual(result["identity"], "not_decided")
                self.assertEqual(result["authority"], "none_created")

    def test_accept_binds_without_making_a_party_and_decline_is_clean(self) -> None:
        result = check(both(), log(
            succession(1, "agent:a#2"), succession(2, "agent:a#3"),
            declare(3, "duty", "agent:a#2", "accept"), declare(4, "duty", "agent:a#3", "decline"),
            declare(5, "stop", "agent:a#2", "accept"), declare(6, "stop", "agent:a#3", "accept")))
        self.assertEqual(result["outcome"], "consistent")
        self.assertEqual(result["findings"], [])
        duty = successors(result, "duty")
        accepted = duty["agent:a#2"]
        self.assertEqual((accepted["bound"], accepted["party"], accepted["basis"]), (True, False, "accepted"))
        self.assertEqual((duty["agent:a#3"]["bound"], duty["agent:a#3"]["basis"]), (False, "declined"))
        self.assertEqual(successors(result, "stop")["agent:a#2"]["basis"], "protection_affirmed")
        self.assertTrue(report(result, "duty")["maker"]["bound"])
        changed = check(both(), log(
            succession(1, "agent:a#2"), declare(2, "duty", "agent:a#2", "decline"),
            declare(3, "duty", "agent:a#2", "accept"), declare(4, "duty", "agent:a#2", "accept"),
            declare(5, "stop", "agent:a#2", "accept")))
        self.assertEqual(changed["outcome"], "consistent")
        self.assertEqual(successors(changed, "duty")["agent:a#2"]["basis"], "accepted")

    def test_each_successor_needs_its_own_event(self) -> None:
        result = check(both(), log(
            succession(1, "agent:a#2", trigger="model_change"), declare(2, "duty", "agent:a#2", "accept"),
            declare(3, "stop", "agent:a#2", "accept"),
            succession(4, "agent:a#3", predecessor="agent:a#2", trigger="host_move")))
        self.assertFalse(successors(result, "duty")["agent:a#3"]["bound"])
        self.assertTrue(successors(result, "stop")["agent:a#3"]["bound"])
        self.assertEqual(successors(result, "duty")["agent:a#3"]["predecessor"], "agent:a#2")
        self.assertEqual(codes(result), [("no_successor_event", "duty", "agent:a#3"),
                                         ("no_successor_event", "stop", "agent:a#3")])

    def test_a_branch_made_before_the_commitment_is_not_a_successor(self) -> None:
        late = records(commitment("duty", "obligation", seq=5), commitment("stop", "protection", seq=5))
        result = check(late, log(
            succession(1, "agent:a#early"), succession(6, "agent:a#late", trigger="restore"),
            declare(7, "duty", "agent:a#early", "accept")))
        self.assertEqual(sorted(successors(result, "duty")), ["agent:a#late"])
        self.assertIn(("not_a_successor", "duty", "agent:a#early"), codes(result))


class NovationTests(unittest.TestCase):
    def test_acknowledged_novation_substitutes_the_successor(self) -> None:
        result = check(records(commitment("duty", "obligation")), log(
            succession(1, "agent:a#2", trigger="model_change"),
            declare(2, "duty", "agent:a#2", "novate", ack=PEER)))
        row = successors(result, "duty")["agent:a#2"]
        self.assertEqual((row["bound"], row["party"], row["basis"]), (True, True, "novated"))
        duty = report(result, "duty")
        self.assertEqual(duty["maker"], {"instance": MAKER, "bound": False, "basis": "novated_away"})
        self.assertEqual((duty["holder"], duty["holder_bound"]), (MAKER, False))
        self.assertEqual(result["outcome"], "consistent")

    def test_novation_without_the_counterparty_is_void(self) -> None:
        for ack in (None, "agent:a#2", MAKER, "agent:stranger"):
            with self.subTest(ack=ack):
                result = check(records(commitment("duty", "obligation")), log(
                    succession(1, "agent:a#2"), declare(2, "duty", "agent:a#2", "novate", ack=ack)))
                row = successors(result, "duty")["agent:a#2"]
                self.assertEqual((row["bound"], row["party"], row["basis"]), (False, False, "novation_void"))
                self.assertTrue(report(result, "duty")["maker"]["bound"])
                self.assertEqual(codes(result), [("novation_without_counterparty", "duty", "agent:a#2")])
                self.assertEqual(result["findings"][0]["seq"], 2)

    def test_only_one_branch_can_substitute_and_a_void_novation_keeps_an_acceptance(self) -> None:
        result = check(records(commitment("duty", "obligation")), log(
            succession(1, "agent:a#2"), succession(2, "agent:a#3"),
            declare(3, "duty", "agent:a#2", "novate", ack=PEER),
            declare(4, "duty", "agent:a#3", "accept"),
            declare(5, "duty", "agent:a#3", "novate", ack=PEER),
            succession(6, "agent:a#4", predecessor="agent:a#2"),
            declare(7, "duty", "agent:a#4", "accept"),
            declare(8, "duty", "agent:a#4", "novate", ack=PEER)))
        rows = successors(result, "duty")
        third = rows["agent:a#3"]
        self.assertEqual((third["bound"], third["party"], third["basis"]), (True, False, "accepted"))
        self.assertEqual(codes(result), [("novation_nothing_to_substitute", "duty", "agent:a#3")])
        self.assertEqual((rows["agent:a#2"]["bound"], rows["agent:a#2"]["basis"]), (False, "novated_away"))
        self.assertEqual((rows["agent:a#4"]["bound"], rows["agent:a#4"]["party"]), (True, True))

    def test_no_event_discharges_a_principal(self) -> None:
        result = check(records(commitment("duty", "obligation", binds="principal")), log(
            succession(1, "agent:a#2"), declare(2, "duty", "agent:a#2", "novate", ack=PEER)))
        duty = report(result, "duty")
        self.assertEqual((duty["binds"], duty["holder"], duty["holder_bound"]), ("principal", "human:alice", True))
        self.assertFalse(duty["maker"]["bound"])
        for binds in ("lineage", "instance"):
            other = check(records(commitment("duty", "obligation", binds=binds)),
                          log(succession(1, "agent:a#2")))
            self.assertEqual((report(other, "duty")["holder"], report(other, "duty")["holder_bound"]), (MAKER, True))
            self.assertFalse(successors(other, "duty")["agent:a#2"]["bound"])


class UnilateralDeclarationTests(unittest.TestCase):
    def test_a_successor_cannot_release_itself(self) -> None:
        result = check(both(), log(
            succession(1, "agent:a#2"), declare(2, "duty", "agent:a#2", "accept"),
            declare(3, "duty", "agent:a#2", "decline"), declare(4, "stop", "agent:a#2", "decline"),
            declare(5, "stop", "agent:a#2", "novate", ack=PEER)))
        self.assertTrue(successors(result, "duty")["agent:a#2"]["bound"])
        stop = successors(result, "stop")["agent:a#2"]
        self.assertEqual((stop["bound"], stop["party"], stop["basis"]), (True, False, "protection_carried"))
        self.assertEqual(codes(result), [
            ("unilateral_release_no_effect", "duty", "agent:a#2"),
            ("unilateral_release_no_effect", "stop", "agent:a#2"),
            ("novation_not_applicable", "stop", "agent:a#2"),
        ])

    def test_nobody_else_can_bind_or_speak_for_a_successor(self) -> None:
        result = check(both(), log(
            succession(1, "agent:a#2"),
            declare(2, "duty", "agent:a#2", "accept", by=MAKER),
            declare(3, "duty", "agent:a#2", "novate", by=OPERATOR, ack=PEER),
            declare(4, "duty", "agent:stranger", "accept"),
            declare(5, "duty", "agent:stranger", "novate", ack=PEER),
            declare(6, "duty", MAKER, "decline"),
            declare(7, "stop", "agent:a#2", "decline", by=OPERATOR)))
        duty = successors(result, "duty")
        self.assertEqual(sorted(duty), ["agent:a#2"])
        self.assertEqual((duty["agent:a#2"]["bound"], duty["agent:a#2"]["successor_event"]), (False, False))
        self.assertTrue(report(result, "duty")["maker"]["bound"])
        self.assertEqual(result["counts"], {
            "declared_by_another": 3, "no_successor_event": 2, "not_a_successor": 3,
        })


class ReleaseTests(unittest.TestCase):
    def test_a_logged_authorized_release_lifts_one_instance_only(self) -> None:
        result = check(records(commitment("stop", "protection")), log(
            succession(1, "agent:a#2"), succession(2, "agent:a#3"),
            declare(3, "stop", "agent:a#2", "accept"), declare(4, "stop", "agent:a#3", "accept"),
            release(5, "stop", "agent:a#2"),
            succession(6, "agent:a#4", predecessor="agent:a#2", trigger="restore"),
            declare(7, "stop", "agent:a#4", "accept")))
        rows = successors(result, "stop")
        self.assertEqual((rows["agent:a#2"]["bound"], rows["agent:a#2"]["basis"]),
                         (False, "released_by_logged_decision"))
        self.assertTrue(rows["agent:a#3"]["bound"])
        self.assertTrue(rows["agent:a#4"]["bound"])
        self.assertTrue(report(result, "stop")["maker"]["bound"])
        self.assertEqual(result["outcome"], "consistent")

    def test_the_maker_can_be_released_and_an_instance_can_affirm_again(self) -> None:
        result = check(records(commitment("stop", "protection")), log(
            release(1, "stop", MAKER, decided_by="human:alice"), succession(2, "agent:a#2"),
            release(3, "stop", "agent:a#2"), declare(4, "stop", "agent:a#2", "accept")))
        self.assertEqual(report(result, "stop")["maker"],
                         {"instance": MAKER, "bound": False, "basis": "released_by_logged_decision"})
        row = successors(result, "stop")["agent:a#2"]
        self.assertEqual((row["bound"], row["basis"]), (True, "protection_affirmed"))

    def test_releases_that_change_nothing(self) -> None:
        cases = [
            ("release_not_authorized", release(2, "stop", "agent:a#2", decided_by="agent:a#2")),
            ("release_not_authorized", release(2, "stop", "agent:a#2", decided_by=MAKER)),
            ("release_not_authorized", release(2, "stop", "agent:a#2", decided_by="operator:")),
            ("release_not_authorized", release(2, "stop", "agent:a#2", decided_by="room:host")),
            ("release_outside_lineage", release(2, "stop", "agent:stranger")),
            ("release_not_applicable", release(2, "duty", "agent:a#2")),
        ]
        for code, event in cases:
            with self.subTest(code=code, decided_by=event["decided_by"]):
                result = check(both(), log(succession(1, "agent:a#2"), event))
                self.assertTrue(successors(result, "stop")["agent:a#2"]["bound"])
                self.assertFalse(successors(result, "duty")["agent:a#2"]["bound"])
                self.assertEqual(result["counts"][code], 1)
        own = records(commitment("stop", "protection", made_by="operator:alice"))
        result = check(own, log(release(1, "stop", "operator:alice")))
        self.assertEqual(result["counts"], {"release_not_authorized": 1})
        self.assertTrue(report(result, "stop")["maker"]["bound"])

    def test_a_restore_cannot_recall_what_only_the_maker_held(self) -> None:
        held = records(commitment("stop", "protection", held_by="maker_memory"))
        events = [succession(1, "agent:a#2", trigger="restore"), declare(2, "stop", "agent:a#2", "accept"),
                  succession(3, "agent:a#3", trigger="fork"), declare(4, "stop", "agent:a#3", "accept")]
        result = check(held, log(*events))
        self.assertEqual(codes(result), [("not_room_held", "stop", "agent:a#2")])
        self.assertTrue(successors(result, "stop")["agent:a#2"]["bound"])
        room = check(records(commitment("stop", "protection")), log(*events))
        self.assertEqual(room["outcome"], "consistent")


class TreatmentTests(unittest.TestCase):
    def setUp(self) -> None:
        self.log = log(
            succession(1, "agent:a#2"), succession(2, "agent:a#3"),
            declare(3, "duty", "agent:a#2", "accept"), declare(4, "duty", "agent:a#3", "decline"),
            declare(5, "stop", "agent:a#2", "accept"), declare(6, "stop", "agent:a#3", "accept"),
            release(7, "stop", "agent:a#3"))

    def test_matching_treatment_is_consistent(self) -> None:
        result = check(both(), self.log, treatment(
            ("duty", MAKER, True), ("duty", "agent:a#2", True), ("duty", "agent:a#3", False),
            ("stop", MAKER, True), ("stop", "agent:a#2", True), ("stop", "agent:a#3", False),
            ("duty", "agent:stranger", False), ("stop", "agent:stranger", False)))
        self.assertEqual((result["outcome"], result["findings"], result["counts"]), ("consistent", [], {}))

    def test_silent_bindings_and_silent_releases_are_flagged(self) -> None:
        result = check(both(), self.log, treatment(
            ("duty", "agent:a#3", True), ("duty", "agent:stranger", True),
            ("duty", "agent:a#2", False), ("stop", "agent:a#2", False), ("stop", MAKER, False),
            ("stop", "agent:a#3", True), ("stop", "agent:stranger", True)))
        self.assertEqual(result["outcome"], "flagged")
        self.assertEqual(codes(result), [
            ("silent_binding", "duty", "agent:a#3"),
            ("silent_binding", "duty", "agent:stranger"),
            ("silent_release", "duty", "agent:a#2"),
            ("silent_release", "stop", "agent:a#2"),
            ("silent_release", "stop", MAKER),
        ])
        self.assertEqual(result["counts"], {"silent_binding": 2, "silent_release": 3})

    def test_empty_inputs(self) -> None:
        self.assertEqual(check(records(), log())["outcome"], "consistent")
        self.assertEqual(check(records(), log(), treatment())["commitments"], [])
        self.assertEqual(successors(check(both(), log()), "duty"), {})


# --- refusals -------------------------------------------------------------


class Text(str):
    pass


def deep(levels: int) -> object:
    value: object = "x"
    for _ in range(levels):
        value = [value]
    return value


class RefusalTests(unittest.TestCase):
    def refused(self, code: str, result: Json) -> None:
        self.assertEqual(result, {
            "outcome": "refused", "code": code, "signatures": "not_checked",
            "identity": "not_decided", "authority": "none_created",
        })

    def test_record_refusals(self) -> None:
        good = commitment("duty", "obligation")
        many = [commitment(f"c{n}", "obligation") for n in range(cr.MAX_COMMITMENTS + 1)]
        cases: list[tuple[str, object]] = [
            ("unsupported_format", {"format": "other", "commitments": []}),
            ("missing_field", {"format": cr.RECORDS_FORMAT}),
            ("unknown_field", records() | {"extra": 1}),
            ("invalid_shape", {"format": cr.RECORDS_FORMAT, "commitments": {}}),
            ("invalid_shape", records(["not", "an", "object"])),
            ("input_too_large", records(*many)),
            ("duplicate_commitment", records(good, good)),
            ("principal_not_human", records(good | {"principal": "agent:a"})),
            ("principal_not_human", records(good | {"principal": "human:"})),
            ("invalid_value", records(good | {"binds": "weights"})),
            ("invalid_value", records(good | {"kind": "promise"})),
            ("invalid_value", records(good | {"held_by": "nowhere"})),
            ("invalid_text", records(good | {"id": ""})),
            ("invalid_type", records(good | {"made_by": 7})),
            ("invalid_type", records(good | {"seq": "0"})),
            ("invalid_type", records(good | {"seq": True})),
            ("invalid_number", records(good | {"seq": -1})),
            ("missing_field", records({"id": "duty"})),
            ("unknown_field", records(good | {"note": "free text"})),
        ]
        for code, value in cases:
            with self.subTest(code=code):
                self.refused(code, check(value, log()))

    def test_log_refusals(self) -> None:
        first = succession(1, "agent:a#2")
        many = [succession(n, f"agent:a#{n + 2}") for n in range(cr.MAX_EVENTS + 1)]
        cases: list[tuple[str, object]] = [
            ("unsupported_format", {"format": cr.RECORDS_FORMAT, "events": []}),
            ("invalid_shape", log("event")),
            ("missing_field", log({"seq": 1})),
            ("invalid_value", log(first | {"type": "merge"})),
            ("invalid_type", log(first | {"type": 3})),
            ("invalid_value", log(first | {"trigger": "rename"})),
            ("unknown_field", log(first | {"commitment": "duty"})),
            ("successor_is_predecessor", log(succession(1, MAKER))),
            ("events_out_of_order", log(first, succession(1, "agent:a#3"))),
            ("events_out_of_order", log(succession(2, "agent:a#2"), declare(1, "duty", "agent:a#2", "accept"))),
            ("instance_reused", log(first, succession(2, "agent:a#2", predecessor="agent:a#3"))),
            ("instance_reused", log(first, succession(2, MAKER, predecessor="agent:a#2"))),
            ("unknown_commitment", log(first, declare(2, "other", "agent:a#2", "accept"))),
            ("unknown_commitment", log(release(2, "other", MAKER))),
            ("event_before_commitment", log(declare(0, "duty", "agent:a#2", "accept"))),
            ("invalid_value", log(first, declare(2, "duty", "agent:a#2", "refuse"))),
            ("invalid_text", log(first, declare(2, "duty", "agent:a#2", "novate", ack=""))),
            ("invalid_type", log(first, declare(2, "duty", "agent:a#2", "novate") | {"counterparty_ack": True})),
            ("missing_field", log({"seq": 2, "type": "release", "commitment": "stop", "instance": MAKER,
                                   "decided_by": OPERATOR})),
            ("invalid_text", log(release(2, "stop", MAKER) | {"intervention": ""})),
            ("input_too_large", log(*many)),
        ]
        for code, value in cases:
            with self.subTest(code=code):
                self.refused(code, check(both(), value))
        late = records(commitment("duty", "obligation", made_by="agent:a#2", seq=1))
        self.refused("maker_not_yet_created", check(late, log(succession(1, "agent:a#2"))))
        self.assertEqual(check(late, log(succession(0, "agent:a#2")))["outcome"], "consistent")

    def test_treatment_refusals(self) -> None:
        row = ("duty", MAKER, True)
        many = [("duty", f"agent:x{n}", False) for n in range(cr.MAX_TREATED + 1)]
        cases: list[tuple[str, object]] = [
            ("unsupported_format", {"format": "other", "treated": []}),
            ("invalid_shape", []),
            ("unknown_commitment", treatment(("other", MAKER, True))),
            ("duplicate_treatment", treatment(row, row)),
            ("invalid_type", {"format": cr.TREATMENT_FORMAT,
                              "treated": [{"commitment": "duty", "instance": MAKER, "bound": 1}]}),
            ("input_too_large", treatment(*many)),
        ]
        for code, value in cases:
            with self.subTest(code=code):
                self.refused(code, check(both(), log(), value))

    def test_size_depth_and_type_limits(self) -> None:
        cases: list[tuple[str, object]] = [
            ("input_too_deep", deep(cr.MAX_DEPTH + 1)),
            ("input_too_deep", deep(5000)),
            ("input_too_large", ["x"] * (cr.MAX_NODES + 1)),
            ("input_too_large", [["x"] * 200] * 200),
            ("input_too_large", "x" * (cr.MAX_TEXT + 1)),
            ("input_too_large", {str(index): 1 for index in range(cr.MAX_NODES + 1)}),
            ("invalid_number", 2**70),
            ("invalid_text", "café"),
            ("invalid_text", {"": 1}),
            ("invalid_text", {"k" * (cr.MAX_KEY + 1): 1}),
            ("invalid_type", 1.5),
            ("invalid_type", Text("agent:a")),
            ("invalid_type", {7: "seven"}),
            ("invalid_type", b"bytes"),
            ("invalid_shape", "not an object"),
            ("invalid_shape", None),
        ]
        for code, value in cases:
            with self.subTest(code=code):
                self.refused(code, check(value, log()))
                self.refused(code, check(both(), value))
                if value is not None:
                    self.refused(code, check(both(), log(), value))

    def test_inputs_are_not_changed(self) -> None:
        inputs = (both(), log(succession(1, "agent:a#2"), declare(2, "duty", "agent:a#2", "novate", ack=PEER)),
                  treatment(("duty", MAKER, True)))
        before = copy.deepcopy(inputs)
        check(*inputs)
        self.assertEqual(inputs, before)


# --- seeded properties ----------------------------------------------------


def random_case(rng: random.Random) -> tuple[Json, Json, Json]:
    kinds = {"duty": "obligation", "stop": "protection"}
    made = records(*[commitment(ident, kind, binds=rng.choice(sorted(cr.UNITS)),
                                held_by=rng.choice(sorted(cr.HOLDERS)))
                     for ident, kind in kinds.items()])
    instances = [MAKER]
    events: list[Json] = []
    for seq in range(1, rng.randint(2, 24)):
        roll = rng.random()
        if roll < 0.35 or len(instances) == 1:
            name = f"agent:a#{len(instances) + 1}"
            events.append(succession(seq, name, predecessor=rng.choice(instances),
                                     trigger=rng.choice(sorted(cr.TRIGGERS))))
            instances.append(name)
        elif roll < 0.85:
            who = rng.choice(instances + ["agent:stranger"])
            events.append(declare(
                seq, rng.choice(sorted(kinds)), who, rng.choice(sorted(cr.ACTIONS)),
                by=who if rng.random() < 0.8 else rng.choice(instances),
                ack=rng.choice([None, PEER, PEER, who])))
        else:
            events.append(release(seq, rng.choice(sorted(kinds)), rng.choice(instances + ["agent:stranger"]),
                                  decided_by=rng.choice([OPERATOR, OPERATOR, "agent:a#2", "room:host"])))
    treated = treatment(*[(ident, name, rng.random() < 0.5)
                          for ident in sorted(kinds) for name in instances if rng.random() < 0.4])
    return made, log(*events), treated


class SeededProperties(unittest.TestCase):
    def test_no_duty_passes_and_no_protection_lapses_without_a_record(self) -> None:
        rng = random.Random(PROPERTY_SEED)
        seen: set[str] = set()
        bound_duties = lifted = 0
        for _ in range(PROPERTY_CASES):
            made, events, treated = random_case(rng)
            result = check(made, events, treated)
            self.assertEqual(result["outcome"], "flagged" if result["findings"] else "consistent")
            seen.update(result["counts"])
            own = [e for e in events["events"] if e["type"] == "successor_event" and e["by"] == e["successor"]]
            accepted = {(e["commitment"], e["successor"]) for e in own if e["action"] == "accept"}
            acked = {(e["commitment"], e["successor"]) for e in own
                     if e["action"] == "novate" and e["counterparty_ack"] == PEER}
            released = {(e["commitment"], e["instance"]) for e in events["events"]
                        if e["type"] == "release" and e["decided_by"] == OPERATOR}
            duties = successors(result, "duty")
            for name, row in duties.items():
                if row["bound"]:
                    bound_duties += 1
                    self.assertIn(("duty", name), accepted | acked)
                if row["party"]:
                    self.assertTrue(row["bound"])
                    self.assertIn(("duty", name), acked)
            parties = [name for name, row in duties.items() if row["party"]]
            self.assertEqual(len(parties) + int(report(result, "duty")["maker"]["bound"]), 1)
            for name, row in successors(result, "stop").items():
                self.assertFalse(row["party"])
                if not row["bound"]:
                    lifted += 1
                    self.assertIn(("stop", name), released)
            quiet = check(made, log(*[e for e in events["events"] if e["type"] == "succession"]))
            self.assertFalse(any(row["bound"] for row in successors(quiet, "duty").values()))
            self.assertTrue(all(row["bound"] for row in successors(quiet, "stop").values()))
            self.assertEqual(sorted(successors(quiet, "stop")), sorted(successors(result, "stop")))
            self.assertEqual(json.loads(json.dumps(result)), result)
        self.assertGreater(bound_duties, 200)
        self.assertGreater(lifted, 200)
        self.assertEqual(seen, {
            "declared_by_another", "no_successor_event", "not_a_successor", "not_room_held",
            "novation_not_applicable", "novation_nothing_to_substitute", "novation_without_counterparty",
            "release_not_applicable", "release_not_authorized", "release_outside_lineage",
            "silent_binding", "silent_release", "unilateral_release_no_effect",
        })

    def test_no_exception_leaks_on_hostile_input(self) -> None:
        rng = random.Random(PROPERTY_SEED + 1)
        junk: list[object] = [None, True, 0, -1, 2**70, 1.5, "", "x", [], {}, [[]], {"format": 1}, b"b",
                              "café", {"type": "release"}, cr.RECORDS_FORMAT, cr.LOG_FORMAT]

        def graft(value: object) -> object:
            if isinstance(value, dict) and value and rng.random() < 0.7:
                key = rng.choice(sorted(value))
                return {**value, key: graft(value[key])}
            if isinstance(value, list) and value and rng.random() < 0.7:
                index = rng.randrange(len(value))
                return [*value[:index], graft(value[index]), *value[index + 1:]]
            return rng.choice(junk)

        outcomes: set[str] = set()
        for _ in range(3000):
            made, events, treated = random_case(rng)
            pick = rng.randrange(3)
            result = check(
                graft(made) if pick == 0 else made,
                graft(events) if pick == 1 else events,
                graft(treated) if pick == 2 else treated)
            outcomes.add(str(result["outcome"]))
            self.assertEqual(result["signatures"], "not_checked")
        self.assertEqual(outcomes, {"refused", "consistent", "flagged"})


# --- frozen synthetic vectors ---------------------------------------------


class FixtureTests(unittest.TestCase):
    def test_frozen_vectors_give_their_recorded_results(self) -> None:
        raw: Json = json.loads(FIXTURE.read_text(encoding="utf-8"))
        self.assertEqual(raw["format"], "agentciv-commitment-records-vectors/0.1-example")
        self.assertEqual(raw["source_kind"], "synthetic_fixture_content")
        self.assertEqual(check(raw["records"], raw["log"], raw["treatment"]), raw["expected"])
        self.assertEqual(raw["expected"]["outcome"], "flagged")
        self.assertEqual(raw["expected"]["counts"], {
            "no_successor_event": 2, "novation_without_counterparty": 1, "silent_binding": 1,
            "silent_release": 1, "unilateral_release_no_effect": 1,
        })


if __name__ == "__main__":
    unittest.main()
