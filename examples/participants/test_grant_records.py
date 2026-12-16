"""Tests for the offline grant-record reference checks.

Synthetic data only. No host, model, network or file write. The property test
uses a seeded standard-library `random.Random`, so every run sees the same
5,000 delegation trees.
"""
from __future__ import annotations

import copy
import hashlib
import json
import random
import sys
import unittest
from collections.abc import Callable
from pathlib import Path
from typing import Any

sys.path.insert(0, str(Path(__file__).resolve().parent))
import grant_records as gr

Json = dict[str, Any]
FIXTURE = Path(__file__).resolve().parent / "fixtures" / "grant-records.json"
PROPERTY_SEED = 355
PROPERTY_CASES = 5000
T0 = 1_798_761_600
DAY = 86_400
OPERATOR_KEY = "kid:ed25519:operator-alice"
ACTIVITY = "activity:merge-docs"
COMMANDS = ["/events/read", "/collaborate/submit", "/events/export", "/artifacts/read"]


def sha(label: str) -> str:
    return "sha256:" + hashlib.sha256(label.encode("ascii")).hexdigest()


# --- builders -------------------------------------------------------------


def make_path() -> Json:
    criteria = [{"check": "verified_reversible_actions", "min": 20, "checker": "third_party"}]
    return {
        "format": gr.PATH_FORMAT,
        "activity": ACTIVITY,
        "grantor_human": "operator:alice",
        "criteria_hash": gr.canonical_hash(criteria),
        "published_at": T0,
        "criteria": criteria,
        "binds_successors": True,
        "review_due": T0 + 60 * DAY,
        "on_missed_review": "record_review_not_held",
        "never_auto_grant": True,
        "family_symmetric": True,
    }


def observation(count: int, label: str, at: int = T0 + DAY, by: str = "auditor:carol") -> Json:
    return {
        "check": "verified_reversible_actions",
        "count": count,
        "observed_at": at,
        "checked_by": by,
        "ref": sha(label),
    }


def make_evidence(path: Json, *observations: Json) -> Json:
    return {
        "format": gr.PATH_EVIDENCE_FORMAT,
        "subject": "agent:one",
        "activity": path["activity"],
        "published": {
            "criteria_hash": path["criteria_hash"],
            "published_at": path["published_at"],
            "retained_by": "observer:room-history",
        },
        "observations": list(observations),
        "review": None,
        "successions": [],
    }


def make_case() -> Json:
    return {
        "format": gr.CASE_FORMAT,
        "scope": "activity:merge-docs/write",
        "argument": "control",
        "actions": [
            {"name": "append_draft", "t_irreversible_s": 7200},
            {"name": "local_note", "t_irreversible_s": None, "note": "private file, deletable"},
        ],
        "t_detect_s": 900,
        "t_recover_s": 600,
        "evidence": [{"kind": "observed_behavior", "context": "disclosed_lottery", "ref": sha("audit")}],
        "defeaters": ["monitor_outage", "evaluation_awareness", "harness_change"],
        "review_on_change": True,
    }


def seal(grant: Json) -> Json:
    grant["id"] = gr.grant_id(grant)
    return grant


def make_root() -> Json:
    return seal({
        "id": "",
        "parent": None,
        "grantor": OPERATOR_KEY,
        "grantee": "agent:one",
        "seat": ["runtime:local", "civ:local", "agent:one", ACTIVITY],
        "accountable_human": ["operator:alice"],
        "semantics": "delegation",
        "scope": {"commands": ["/events/read", "/collaborate/submit"]},
        "caveats": {
            "pure": {"nbf": T0, "exp": T0 + DAY, "world": "civ:local", "max_body_bytes": 4096},
            "conserved": {"irreversible_actions": {"max": 3, "ledger": "local"}},
        },
        "redelegate_depth": 1,
        "revocation": {"log": "local:revocations", "rid": sha("rid-root")},
        "evidence": sha("autonomy-case"),
        "sig": "unchecked-synthetic",
    })


def make_child(parent: Json) -> Json:
    return seal({
        "id": "",
        "parent": parent["id"],
        "grantor": parent["grantee"],
        "grantee": "agent:two",
        "seat": ["runtime:local", "civ:local", "agent:two", ACTIVITY],
        "accountable_human": ["operator:alice", "operator:bob"],
        "semantics": "delegation",
        "scope": {"commands": ["/events/read"]},
        "caveats": {
            "pure": {"nbf": T0 + 60, "exp": T0 + 3600, "world": "civ:local", "max_body_bytes": 1024},
            "conserved": {"irreversible_actions": {"max": 1, "ledger": "local"}},
        },
        "redelegate_depth": 0,
        "revocation": {"log": "local:revocations", "rid": sha("rid-child")},
        "evidence": sha("autonomy-case"),
        "sig": "unchecked-synthetic",
    })


def make_ledger(grants: list[Json]) -> Json:
    reservations = []
    for parent, child in zip(grants, grants[1:]):
        for name, allowance in child["caveats"]["conserved"].items():
            if name in parent["caveats"]["conserved"]:
                reservations.append(
                    {"parent": parent["id"], "child": child["id"], "caveat": name, "amount": allowance["max"]}
                )
    return {
        "format": gr.LEDGER_FORMAT,
        "operator_keys": [OPERATOR_KEY],
        "reservations": reservations,
        "used": [],
    }


def make_revocations(*entries: Json) -> Json:
    return {"format": gr.REVOCATIONS_FORMAT, "log": "local:revocations", "entries": list(entries)}


def present(grants: list[Json], continuity: str = "original") -> Json:
    return {
        "format": gr.CHAIN_FORMAT,
        "grants": grants,
        "dispatch": {"seat": list(grants[-1]["seat"]), "continuity": continuity},
    }


def valid_chain() -> tuple[Json, Json, Json, int]:
    root = make_root()
    grants = [root, make_child(root)]
    return present(grants), make_ledger(grants), make_revocations(), T0 + 120


def reseal(chain: Json, ledger: Json) -> None:
    """Recompute every id root-first and follow the renames in the ledger."""
    renamed: dict[str, str] = {}
    for grant in chain["grants"]:
        if grant["parent"] in renamed:
            grant["parent"] = renamed[grant["parent"]]
        old = grant["id"]
        seal(grant)
        renamed[old] = grant["id"]
    for row in ledger["reservations"]:
        row["parent"] = renamed.get(row["parent"], row["parent"])
        row["child"] = renamed.get(row["child"], row["child"])
    for row in ledger["used"]:
        row["grant"] = renamed.get(row["grant"], row["grant"])


def make_state(*rows: tuple[str, str, str, list[str]]) -> Json:
    return {
        "format": gr.STATE_FORMAT,
        "grants": [
            {"grant": grant, "grantee": grantee, "status": status, "commands": commands}
            for grant, grantee, status, commands in rows
        ],
    }


GRANT_A = sha("grant-a")


def make_event(kind: str = "revocation", emergency: bool = False) -> Json:
    return {
        "id": "grant-event:one",
        "kind": kind,
        "grant": GRANT_A,
        "effective": "future_only",
        "emergency": emergency,
        "reason_code": "current_grant_revoked",
        "reason_text": "synthetic planned rollback",
        "evidence": [sha("event-evidence")],
        "decided_by": "operator:alice",
        "reviewer": "operator:bob",
        "notice_to": ["agent:one", "operator:alice", "holders_of_subgrants"],
        "decided_at": T0 + 200,
        "review_due": T0 + 200 + (2 * DAY if emergency else 7 * DAY),
        "lesser_measure_considered": "narrow_scope",
    }


def active(commands: list[str] | None = None, status: str = "active") -> Json:
    return make_state((GRANT_A, "agent:one", status, commands or ["/events/read", "/collaborate/submit"]))


def codes(result: gr.JsonObject) -> list[str]:
    findings = result["findings"]
    assert isinstance(findings, list)
    return [str(finding["code"]) for finding in findings]


# --- grant path -----------------------------------------------------------


class GrantPathTests(unittest.TestCase):
    def test_not_yet_eligible_and_review_not_held(self) -> None:
        path = make_path()
        short = gr.evaluate_path(path, make_evidence(path, observation(5, "a")), T0 + 2 * DAY)
        self.assertEqual(short["outcome"], "not_yet")
        self.assertEqual(short["progress"], [{"check": "verified_reversible_actions", "counted": 5, "min": 20}])

        enough = make_evidence(path, observation(12, "a"), observation(8, "b"))
        met = gr.evaluate_path(path, enough, T0 + 2 * DAY)
        self.assertEqual(met["outcome"], "eligible")
        self.assertEqual(met["authority"], "none_created")
        self.assertEqual(met["decision"], "requires_fresh_human_act")

        # Criteria met and the promised review never held: no automatic grant.
        missed = gr.evaluate_path(path, enough, T0 + 61 * DAY)
        self.assertEqual(missed["outcome"], "review_not_held")
        self.assertTrue(missed["criteria_met"])
        self.assertEqual(missed["authority"], "none_created")

        enough["review"] = {"held_at": T0 + 61 * DAY, "held_by": "operator:alice"}
        late = gr.evaluate_path(path, enough, T0 + 62 * DAY)
        self.assertEqual((late["outcome"], late["review_late"]), ("eligible", True))

    def test_observations_that_do_not_count(self) -> None:
        path = make_path()
        evidence = make_evidence(
            path,
            observation(20, "self", by="agent:one"),
            observation(20, "grantor", by="operator:alice"),
            observation(20, "early", at=T0 - 1),
            observation(20, "future", at=T0 + 9 * DAY),
            observation(10, "once"),
            observation(10, "once"),
            {**observation(20, "other"), "check": "reviewed_dry_runs"},
        )
        result = gr.evaluate_path(path, evidence, T0 + 2 * DAY)
        self.assertEqual(result["outcome"], "not_yet")
        self.assertEqual(result["ignored"], {
            "other_check": 1,
            "not_third_party": 2,
            "before_publication": 1,
            "after_now": 1,
            "repeated_ref": 1,
        })

    def test_path_refusals(self) -> None:
        def volume(path: Json, _: Json) -> None:
            path["criteria"] = [{"check": "output_volume", "min": 500, "checker": "third_party"}]

        def moved_goalposts(path: Json, _: Json) -> None:
            path["criteria"][0]["min"] = 40
            path["criteria_hash"] = gr.canonical_hash(path["criteria"])

        def successor_reset(_: Json, evidence: Json) -> None:
            evidence["successions"] = [{"kind": "model_version", "at": T0 + DAY, "criteria_hash": sha("new")}]

        def set_path(key: str, value: object) -> Callable[[Json, Json], None]:
            return lambda path, _: path.__setitem__(key, value)

        def set_evidence(key: str, value: object) -> Callable[[Json, Json], None]:
            return lambda _, evidence: evidence.__setitem__(key, value)

        def criterion(key: str, value: object) -> Callable[[Json, Json], None]:
            return lambda path, _: path["criteria"][0].__setitem__(key, value)

        def published(key: str, value: object) -> Callable[[Json, Json], None]:
            return lambda _, evidence: evidence["published"].__setitem__(key, value)

        cases: list[tuple[str, Callable[[Json, Json], None]]] = [
            ("criterion_keys_on_output_volume", volume),
            ("criterion_unknown_check", criterion("check", "charm")),
            ("criterion_self_checked", criterion("checker", "self")),
            ("criterion_checker_not_third_party", criterion("checker", "grantor")),
            ("criteria_hash_mismatch", criterion("min", 40)),
            ("criteria_differ_from_published", moved_goalposts),
            ("criteria_reset_by_successor", successor_reset),
            ("criteria_not_family_symmetric", set_path("family_symmetric", False)),
            ("auto_grant_not_permitted", set_path("never_auto_grant", False)),
            ("path_does_not_bind_successors", set_path("binds_successors", False)),
            ("missed_review_must_only_record", set_path("on_missed_review", "grant")),
            ("grantor_not_human", set_path("grantor_human", "agent:one")),
            ("self_issued", set_evidence("subject", "operator:alice")),
            ("evidence_for_other_activity", set_evidence("activity", "activity:other")),
            ("publication_not_independently_retained", published("retained_by", "operator:alice")),
            ("publication_time_mismatch", published("published_at", T0 - 5)),
            ("reviewer_not_human", set_evidence("review", {"held_at": T0 + DAY, "held_by": "agent:two"})),
            ("review_record_invalid", set_evidence("review", {"held_at": T0 - 1, "held_by": "operator:bob"})),
            ("unsupported_format", set_path("format", "other")),
            ("invalid_value", set_path("activity", "room:one")),
            ("invalid_value", set_path("review_due", T0)),
            ("invalid_hash", set_path("criteria_hash", "sha256:xyz")),
            ("invalid_principal", set_path("grantor_human", "alice")),
            ("unknown_field", set_path("family", "one")),
            ("unknown_field", criterion("per_period", "week")),
            ("duplicate_entry", lambda path, _: path["criteria"].append(dict(path["criteria"][0]))),
            ("invalid_type", set_path("never_auto_grant", 1)),
            ("invalid_type", set_path("published_at", True)),
        ]
        for code, change in cases:
            with self.subTest(code=code):
                path = make_path()
                evidence = make_evidence(path, observation(20, "a"))
                change(path, evidence)
                result = gr.evaluate_path(path, evidence, T0 + 2 * DAY)
                self.assertEqual((result["outcome"], result["code"]), ("refused", code))
                self.assertEqual(result["authority"], "none_created")

        path = make_path()
        early = gr.evaluate_path(path, make_evidence(path), T0 - 1)
        self.assertEqual(early["code"], "path_not_yet_published")
        del path["review_due"]
        self.assertEqual(gr.evaluate_path(path, make_evidence(make_path()), T0)["code"], "missing_field")


# --- autonomy case --------------------------------------------------------


class AutonomyCaseTests(unittest.TestCase):
    def test_control_case_boundary(self) -> None:
        case = make_case()
        result = gr.admissible(case)
        self.assertEqual((result["admissible"], result["reasons"]), (True, []))
        self.assertEqual(result["unbounded_actions"], ["local_note"])
        self.assertEqual(result["grants"], "nothing")

        case["actions"][0]["t_irreversible_s"] = 1501
        self.assertTrue(gr.admissible(case)["admissible"])
        # Equality fails closed: t_irreversible_s <= t_detect_s + t_recover_s.
        case["actions"][0]["t_irreversible_s"] = 1500
        result = gr.admissible(case)
        self.assertEqual(result["reasons"], ["action_irreversible_before_recovery"])
        self.assertEqual(result["failed_actions"], ["append_draft"])
        case["actions"].append({"name": "send_external", "t_irreversible_s": 0})
        self.assertEqual(gr.admissible(case)["failed_actions"], ["append_draft", "send_external"])
        # The inequality belongs to the control argument only.
        case["argument"] = "inability"
        self.assertEqual(gr.admissible(case)["reasons"], [])

    def test_reason_codes(self) -> None:
        def evidence(*kinds: str) -> Callable[[Json], None]:
            rows = [{"kind": kind, "context": "disclosed_test", "ref": sha(kind)} for kind in kinds]
            return lambda case: case.__setitem__("evidence", rows)

        def undisclosed(case: Json) -> None:
            case["evidence"][0]["context"] = "undisclosed_test"

        def unexplained(case: Json) -> None:
            del case["actions"][1]["note"]

        cases: list[tuple[str, Callable[[Json], None]]] = [
            ("argument_category_not_supported", lambda case: case.__setitem__("argument", "trustworthiness")),
            ("argument_category_not_supported", lambda case: case.__setitem__("argument", "deference")),
            ("unbounded_reversibility_unexplained", unexplained),
            ("no_evidence", evidence()),
            ("self_report_sole_evidence", evidence("self_report")),
            ("self_report_sole_evidence", evidence("self_report", "self_report")),
            ("capability_measurement_is_not_permission", evidence("capability_measurement", "self_report")),
            ("undisclosed_test_evidence", undisclosed),
            ("no_defeaters_named", lambda case: case.__setitem__("defeaters", [])),
            ("not_reviewed_on_change", lambda case: case.__setitem__("review_on_change", False)),
            ("invalid_value", lambda case: case.__setitem__("argument", "vibes")),
            ("duplicate_entry", lambda case: case["actions"].append(dict(case["actions"][0]))),
            ("unknown_field", lambda case: case.__setitem__("level", 5)),
            ("invalid_number", lambda case: case.__setitem__("t_detect_s", -1)),
            ("missing_field", lambda case: case.__setitem__("actions", [])),
        ]
        for code, change in cases:
            with self.subTest(code=code):
                case = make_case()
                change(case)
                result = gr.admissible(case)
                self.assertEqual((result["admissible"], result["reasons"]), (False, [code]))
                self.assertEqual(result["grants"], "nothing")

        mixed = make_case()
        evidence("self_report", "runtime_property")(mixed)
        self.assertTrue(gr.admissible(mixed)["admissible"])
        several = make_case()
        several["argument"] = "trustworthiness"
        several["defeaters"] = []
        evidence("self_report")(several)
        self.assertEqual(gr.admissible(several)["reasons"], [
            "argument_category_not_supported",
            "self_report_sole_evidence",
            "no_defeaters_named",
        ])


# --- grant chain ----------------------------------------------------------


def root_of(chain: Json) -> Json:
    grant: Json = chain["grants"][0]
    return grant


def child_of(chain: Json) -> Json:
    grant: Json = chain["grants"][1]
    return grant


class NarrowingHelperTests(unittest.TestCase):
    def setUp(self) -> None:
        self.root = make_root()
        self.root["caveats"]["conserved"] = {}
        seal(self.root)
        self.chain = present([self.root])
        self.ledger = make_ledger([self.root])
        self.revocations = make_revocations()
        self.scope: Json = {"commands": ["/events/read"]}
        self.task: Json = {
            "dispatch": {
                "seat": ["runtime:local", "civ:local", "agent:two", ACTIVITY],
                "continuity": "original",
            },
            "rid": sha("rid-child"),
        }

    def draft(self) -> Json:
        return gr.narrow(self.chain, self.scope, self.task, self.ledger, self.revocations, T0 + 120)

    def test_draft_preserves_choice_and_can_be_checked_separately(self) -> None:
        inputs = copy.deepcopy((self.chain, self.scope, self.task, self.ledger))
        for commands in (["/events/read"], self.root["scope"]["commands"]):
            self.scope["commands"] = commands
            report = self.draft()
            self.assertEqual((report["outcome"], report["authority"]), ("drafted", "none_created"))
            child = report["child"]
            self.assertEqual(child["scope"], self.scope)
            self.assertEqual(child["redelegate_depth"], 0)
            self.assertEqual(child["sig"], "unsigned-synthetic")
            checked = gr.verify_chain(present([self.root, child]), self.ledger, self.revocations, T0 + 120)
            self.assertEqual((checked["outcome"], checked["leaf"]), ("accepted", child["id"]))
            child["accountable_human"].clear()
            child["scope"]["commands"].clear()
        self.scope["commands"] = ["/events/read"]
        self.assertEqual(inputs, (self.chain, self.scope, self.task, self.ledger))

    def test_refuses_invalid_parent_scope_subtask_and_dispatch(self) -> None:
        self.scope["commands"] = ["/events/export"]
        self.assertEqual(self.draft()["code"], "scope_widened")
        self.scope["commands"] = ["/events/read"]
        self.task["dispatch"]["continuity"] = "forked_copy"
        self.assertEqual(self.draft()["code"], "continuity_not_original")
        self.task["dispatch"]["continuity"] = "original"
        self.task["rid"] = False
        self.assertEqual(self.draft()["code"], "invalid_type")
        self.revocations["entries"] = [{
            "rid": self.root["revocation"]["rid"], "revoked_at": T0, "reason_code": "planned_retirement",
        }]
        refused = self.draft()
        self.assertEqual(refused["code"], "grant_revoked")
        self.assertNotIn("child", refused)

    def test_conserved_caveat_requires_preexisting_exact_reservation(self) -> None:
        self.root = make_root()
        self.chain = present([self.root])
        self.assertEqual(self.draft()["code"], "conserved_reservation_missing")
        self.assertEqual(self.ledger["reservations"], [])
        # Independent manual construction of the same child and its reservation.
        expected = copy.deepcopy(self.root)
        expected.update({
            "parent": self.root["id"], "grantor": self.root["grantee"], "grantee": "agent:two",
            "seat": self.task["dispatch"]["seat"], "scope": self.scope, "redelegate_depth": 0,
            "revocation": {"log": "local:revocations", "rid": self.task["rid"]},
        })
        expected["caveats"]["conserved"]["irreversible_actions"]["max"] = 0
        self.ledger = make_ledger([self.root, seal(expected)])
        before = copy.deepcopy(self.ledger)
        self.assertEqual(self.draft()["child"]["id"], expected["id"])
        self.assertEqual(before, self.ledger)
        self.ledger["reservations"][0]["amount"] = 1
        self.assertEqual(self.draft()["code"], "conserved_reservation_mismatch")


class GrantChainTests(unittest.TestCase):
    def test_valid_chain_is_accepted_and_reports_what_it_did_not_check(self) -> None:
        chain, ledger, revocations, now = valid_chain()
        ledger["used"] = [{"grant": root_of(chain)["id"], "caveat": "irreversible_actions", "amount": 2}]
        result = gr.verify_chain(chain, ledger, revocations, now)
        self.assertEqual((result["outcome"], result["code"]), ("accepted", "ok"))
        self.assertEqual(result["commands"], ["/events/read"])
        self.assertEqual(result["accountable_human"], ["operator:alice", "operator:bob"])
        self.assertEqual(result["remaining"], {"irreversible_actions": 1})
        self.assertEqual(result["signatures"], "not_checked")
        self.assertEqual(result["reservation"], "not_made_by_this_check")
        self.assertEqual(result["authority"], "none_created")
        alone = [root_of(chain)]
        self.assertEqual(gr.verify_chain(present(alone), ledger, revocations, now)["outcome"], "accepted")

    def test_widening_one_thing_is_refused(self) -> None:
        def pure(key: str, value: object) -> Callable[[Json, Json], None]:
            return lambda chain, _: child_of(chain)["caveats"]["pure"].__setitem__(key, value)

        def child(key: str, value: object) -> Callable[[Json, Json], None]:
            return lambda chain, _: child_of(chain).__setitem__(key, value)

        def root(key: str, value: object) -> Callable[[Json, Json], None]:
            return lambda chain, _: root_of(chain).__setitem__(key, value)

        def add_command(chain: Json, _: Json) -> None:
            child_of(chain)["scope"]["commands"].append("/events/export")

        def other_world(chain: Json, _: Json) -> None:
            child_of(chain)["caveats"]["pure"]["world"] = "civ:other"
            child_of(chain)["seat"][1] = "civ:other"

        def drop_body_limit(chain: Json, _: Json) -> None:
            del child_of(chain)["caveats"]["pure"]["max_body_bytes"]

        def drop_conserved(chain: Json, _: Json) -> None:
            child_of(chain)["caveats"]["conserved"] = {}

        def raise_allowance(chain: Json, _: Json) -> None:
            child_of(chain)["caveats"]["conserved"]["irreversible_actions"]["max"] = 2

        def raise_allowance_and_reservation(chain: Json, ledger: Json) -> None:
            child_of(chain)["caveats"]["conserved"]["irreversible_actions"]["max"] = 4
            ledger["reservations"][0]["amount"] = 4

        def sibling_overbooks(chain: Json, ledger: Json) -> None:
            ledger["reservations"].append({
                "parent": root_of(chain)["id"],
                "child": sha("sibling"),
                "caveat": "irreversible_actions",
                "amount": 3,
            })

        def root_spent(chain: Json, ledger: Json) -> None:
            ledger["used"] = [{"grant": root_of(chain)["id"], "caveat": "irreversible_actions", "amount": 3}]

        def no_reservation(_: Json, ledger: Json) -> None:
            ledger["reservations"] = []

        def reservation_elsewhere(_: Json, ledger: Json) -> None:
            ledger["reservations"][0]["parent"] = sha("another-parent")

        def count_as_pure(chain: Json, _: Json) -> None:
            child_of(chain)["caveats"]["pure"]["irreversible_actions"] = 9

        def self_issue(chain: Json, _: Json) -> None:
            child_of(chain)["grantor"] = "agent:two"

        def root_self_issue(chain: Json, ledger: Json) -> None:
            # Even a grantee whose own name is configured as an operator key.
            root_of(chain)["grantor"] = "kid:agent-one"
            root_of(chain)["grantee"] = "kid:agent-one"
            root_of(chain)["seat"][2] = "kid:agent-one"
            ledger["operator_keys"].append("kid:agent-one")

        def remote_ledger(chain: Json, _: Json) -> None:
            child_of(chain)["caveats"]["conserved"]["irreversible_actions"]["ledger"] = "remote"

        def seat(index: int, value: str) -> Callable[[Json, Json], None]:
            return lambda chain, _: child_of(chain)["seat"].__setitem__(index, value)

        cases: list[tuple[str, str | None, int | None, Callable[[Json, Json], None]]] = [
            ("scope_widened", "I1", 1, add_command),
            ("time_window_widened", "I2", 1, pure("nbf", T0 - 1)),
            ("time_window_widened", "I2", 1, pure("exp", T0 + DAY + 1)),
            ("pure_caveat_changed", "I3", 1, other_world),
            ("pure_caveat_dropped", "I3", 1, drop_body_limit),
            ("pure_caveat_loosened", "I3", 1, pure("max_body_bytes", 4097)),
            ("accountable_human_dropped", "I4", 1, child("accountable_human", ["operator:bob"])),
            ("accountable_human_not_human", "I4", 1, child("accountable_human", ["operator:alice", "agent:two"])),
            ("accountable_human_not_human", "I4", 0, root("accountable_human", ["agent:one"])),
            ("root_grantor_not_operator_key", "I5", 0, root("grantor", "kid:ed25519:someone-else")),
            ("self_issued", "I5", 1, self_issue),
            ("self_issued", "I5", 0, root_self_issue),
            ("grantor_is_not_parent_holder", "I5", 1, child("grantor", "agent:three")),
            ("conserved_caveat_dropped", "I6", 1, drop_conserved),
            ("conserved_reservation_mismatch", "I6", 1, raise_allowance),
            ("conserved_allowance_exceeded", "I6", 0, raise_allowance_and_reservation),
            ("conserved_allowance_exceeded", "I6", 0, sibling_overbooks),
            ("conserved_allowance_exceeded", "I6", 0, root_spent),
            ("conserved_reservation_missing", "I6", 1, no_reservation),
            ("conserved_reservation_missing", "I6", 1, reservation_elsewhere),
            ("conserved_caveat_declared_pure", "I6", 1, count_as_pure),
            ("conserved_ledger_not_local", "I6", 1, remote_ledger),
            ("redelegation_depth_exceeded", None, 1, child("redelegate_depth", 1)),
            ("redelegation_depth_exceeded", None, 1, root("redelegate_depth", 0)),
            ("impersonation_not_permitted", None, 1, child("semantics", "impersonation")),
            ("seat_outside_parent", None, 1, seat(0, "runtime:other")),
            ("seat_outside_parent", None, 1, seat(3, "activity:other")),
            ("seat_grantee_mismatch", None, 1, seat(2, "agent:one")),
            ("world_caveat_mismatch", None, 1, seat(1, "civ:other")),
            ("unknown_caveat", None, 1, pure("phase_of_moon", "full")),
            ("invalid_window", None, 1, pure("exp", T0 + 60)),
            ("chain_broken", None, 1, child("parent", sha("not-the-root"))),
            ("invalid_value", None, 1, child("semantics", "friendship")),
            ("unknown_field", None, 1, child("level", 5)),
        ]
        for code, invariant, index, change in cases:
            with self.subTest(code=code, change=change.__qualname__):
                chain, ledger, revocations, now = valid_chain()
                change(chain, ledger)
                reseal(chain, ledger)
                result = gr.verify_chain(chain, ledger, revocations, now)
                self.assertEqual(
                    (result["outcome"], result["code"], result["invariant"], result["index"]),
                    ("refused", code, invariant, index),
                )
                self.assertEqual(result["signatures"], "not_checked")

    def test_edit_without_a_new_id_is_refused(self) -> None:
        chain, ledger, revocations, now = valid_chain()
        root_of(chain)["scope"]["commands"].append("/events/export")
        result = gr.verify_chain(chain, ledger, revocations, now)
        self.assertEqual((result["code"], result["index"]), ("grant_id_mismatch", 0))
        # The signature string is opaque here: changing it changes nothing.
        chain, ledger, revocations, now = valid_chain()
        child_of(chain)["sig"] = "anything"
        self.assertEqual(gr.verify_chain(chain, ledger, revocations, now)["outcome"], "accepted")

    def test_seat_and_continuity(self) -> None:
        for continuity in ("restored_copy", "forked_copy"):
            chain, ledger, revocations, now = valid_chain()
            chain["dispatch"]["continuity"] = continuity
            self.assertEqual(gr.verify_chain(chain, ledger, revocations, now)["code"], "continuity_not_original")
        chain, ledger, revocations, now = valid_chain()
        # The parent's holder presents the child's chain from its own seat.
        chain["dispatch"]["seat"] = list(root_of(chain)["seat"])
        self.assertEqual(gr.verify_chain(chain, ledger, revocations, now)["code"], "seat_mismatch")
        chain["dispatch"] = {"seat": list(child_of(chain)["seat"]), "continuity": "cloned"}
        self.assertEqual(gr.verify_chain(chain, ledger, revocations, now)["code"], "invalid_value")

    def test_revocation_is_forward_only(self) -> None:
        chain, ledger, _, now = valid_chain()
        for rid, code, index in ((sha("rid-root"), "ancestor_revoked", 0), (sha("rid-child"), "grant_revoked", 1)):
            log = make_revocations({"rid": rid, "revoked_at": now + 10, "reason_code": "suspected_compromise"})
            self.assertEqual(gr.verify_chain(chain, ledger, log, now + 9)["outcome"], "accepted")
            result = gr.verify_chain(chain, ledger, log, now + 10)
            self.assertEqual((result["outcome"], result["code"], result["index"]), ("refused", code, index))
            self.assertEqual(result["effective"], "future_only")
            self.assertEqual(result["in_flight"], "not_cancelled")
            self.assertEqual(result["reason_code"], "suspected_compromise")
        other = make_revocations()
        other["log"] = "local:another-log"
        self.assertEqual(gr.verify_chain(chain, ledger, other, now)["code"], "revocation_log_unavailable")
        entry = {"rid": sha("rid-root"), "revoked_at": now, "reason_code": "planned_retirement"}
        self.assertEqual(
            gr.verify_chain(chain, ledger, make_revocations(entry, entry), now)["code"], "revocation_log_invalid"
        )

    def test_window_shape_and_ledger_refusals(self) -> None:
        chain, ledger, revocations, _ = valid_chain()
        self.assertEqual(gr.verify_chain(chain, ledger, revocations, T0 + 59)["code"], "not_yet_valid")
        self.assertEqual(gr.verify_chain(chain, ledger, revocations, T0 + 3600)["code"], "expired")
        self.assertEqual(
            gr.verify_chain(present([child_of(chain)]), ledger, revocations, T0 + 120)["code"], "root_has_parent"
        )
        empty = present([root_of(chain)])
        empty["grants"] = []
        self.assertEqual(gr.verify_chain(empty, ledger, revocations, T0)["code"], "chain_empty")
        long = present([root_of(chain)] * (gr.MAX_CHAIN + 1))
        self.assertEqual(gr.verify_chain(long, ledger, revocations, T0)["code"], "chain_too_long")
        empty["grants"] = "none"
        self.assertEqual(gr.verify_chain(empty, ledger, revocations, T0)["code"], "invalid_shape")

        changes: list[Callable[[Json], object]] = [
            lambda item: item["operator_keys"].__setitem__(0, "operator:alice"),
            lambda item: item["reservations"].append(dict(item["reservations"][0])),
            lambda item: item["used"].extend([{"grant": sha("g"), "caveat": "spend_units", "amount": 1}] * 2),
        ]
        for change in changes:
            chain, ledger, revocations, now = valid_chain()
            change(ledger)
            self.assertEqual(gr.verify_chain(chain, ledger, revocations, now)["code"], "ledger_invalid")


class DelegationTreeProperties(unittest.TestCase):
    """Seeded random delegation trees: no accepted chain violates I1 to I6."""

    def test_no_accepted_chain_violates_an_invariant(self) -> None:
        rng = random.Random(PROPERTY_SEED)
        accepted = 0
        delegated = 0
        refused_by: dict[str, int] = {}
        for case in range(PROPERTY_CASES):
            chain, ledger, revocations, now = random_tree(rng)
            result = gr.verify_chain(chain, ledger, revocations, now)
            if result["outcome"] == "accepted":
                accepted += 1
                delegated += len(chain["grants"]) > 1
                self.assertEqual(violations(chain, ledger, revocations, now), [], f"case {case}")
            else:
                self.assertEqual(result["outcome"], "refused")
                refused_by[str(result["invariant"])] = refused_by.get(str(result["invariant"]), 0) + 1
        # The generator must exercise both outcomes and every invariant.
        self.assertGreater(accepted, PROPERTY_CASES // 10)
        self.assertGreater(delegated, PROPERTY_CASES // 20)
        self.assertGreater(PROPERTY_CASES - accepted, PROPERTY_CASES // 10)
        for invariant in ("I1", "I2", "I3", "I4", "I5", "I6"):
            self.assertGreater(refused_by.get(invariant, 0), 20, invariant)

    def test_the_oracle_sees_each_violation(self) -> None:
        # Guards the property test against an oracle that accepts everything.
        chain, ledger, revocations, now = valid_chain()
        self.assertEqual(violations(chain, ledger, revocations, now), [])
        widened: list[tuple[str, Callable[[Json, Json], None]]] = [
            ("I1", lambda chain, _: child_of(chain)["scope"]["commands"].append("/x")),
            ("I2", lambda chain, _: child_of(chain)["caveats"]["pure"].__setitem__("exp", T0 + 2 * DAY)),
            ("I3", lambda chain, _: child_of(chain)["caveats"]["pure"].pop("max_body_bytes")),
            ("I4", lambda chain, _: child_of(chain).__setitem__("accountable_human", ["agent:two"])),
            ("I5", lambda chain, _: root_of(chain).__setitem__("grantor", "kid:other")),
            ("I6", lambda _, ledger: ledger["used"].append(
                {"grant": ledger["reservations"][0]["parent"], "caveat": "irreversible_actions", "amount": 3}
            )),
        ]
        for invariant, change in widened:
            chain, ledger, revocations, now = valid_chain()
            change(chain, ledger)
            self.assertEqual(violations(chain, ledger, revocations, now), [invariant])


def violations(chain: Json, ledger: Json, revocations: Json, now: int) -> list[str]:
    """Independent restatement of I1 to I6 over the raw records.

    Written against the invariant sentences, not against the module's parser,
    so the property test does not compare the implementation with itself.
    """
    found: set[str] = set()
    grants: list[Json] = chain["grants"]
    if grants[0]["grantor"] not in ledger["operator_keys"]:
        found.add("I5")
    for grant in grants:
        if grant["grantor"] == grant["grantee"]:
            found.add("I5")
        if any(not human.startswith(("operator:", "human:")) for human in grant["accountable_human"]):
            found.add("I4")
    for parent, child in zip(grants, grants[1:]):
        if not set(child["scope"]["commands"]) <= set(parent["scope"]["commands"]):
            found.add("I1")
        p_pure, c_pure = parent["caveats"]["pure"], child["caveats"]["pure"]
        if c_pure["nbf"] < p_pure["nbf"] or c_pure["exp"] > p_pure["exp"]:
            found.add("I2")
        if not set(p_pure) <= set(c_pure) or c_pure["world"] != p_pure["world"]:
            found.add("I3")
        elif "max_body_bytes" in p_pure and c_pure["max_body_bytes"] > p_pure["max_body_bytes"]:
            found.add("I3")
        if not set(parent["accountable_human"]) <= set(child["accountable_human"]):
            found.add("I4")
        if child["grantor"] != parent["grantee"]:
            found.add("I5")
        for name, allowance in parent["caveats"]["conserved"].items():
            spent = sum(
                row["amount"] for row in ledger["used"] if row["grant"] == parent["id"] and row["caveat"] == name
            )
            siblings = sum(
                row["amount"]
                for row in ledger["reservations"]
                if row["parent"] == parent["id"] and row["caveat"] == name and row["child"] != child["id"]
            )
            mine = child["caveats"]["conserved"].get(name)
            if mine is None or mine["max"] > allowance["max"] - spent - siblings:
                found.add("I6")
    for grant in grants:
        for row in revocations["entries"]:
            if row["rid"] == grant["revocation"]["rid"] and row["revoked_at"] <= now:
                found.add("revoked")
        if not grant["caveats"]["pure"]["nbf"] <= now < grant["caveats"]["pure"]["exp"]:
            found.add("window")
    if chain["dispatch"]["continuity"] != "original" or chain["dispatch"]["seat"] != grants[-1]["seat"]:
        found.add("seat")
    return sorted(found)


def random_tree(rng: random.Random) -> tuple[Json, Json, Json, int]:
    """One root-to-leaf path of a random delegation tree, with ledger siblings.

    Most links narrow correctly. About one link in four widens one thing.
    """
    humans = ["operator:alice", "operator:bob", "human:carol"]
    root = make_root()
    root["grantor"] = OPERATOR_KEY if rng.random() < 0.97 else "kid:ed25519:unconfigured"
    root["accountable_human"] = rng.sample(humans, rng.randint(1, 2))
    root["scope"]["commands"] = rng.sample(COMMANDS, rng.randint(1, 4))
    root["caveats"]["pure"] = {"nbf": T0, "exp": T0 + rng.randint(600, 6000), "world": "civ:local"}
    if rng.random() < 0.6:
        root["caveats"]["pure"]["max_body_bytes"] = rng.choice([512, 4096])
    root["caveats"]["conserved"] = {
        name: {"max": rng.randint(0, 6), "ledger": "local"}
        for name in ("irreversible_actions", "spend_units")
        if rng.random() < 0.6
    }
    planned = rng.randint(0, 4)
    root["redelegate_depth"] = planned + rng.randint(0, 2) if rng.random() < 0.85 else rng.randint(0, 4)
    grants = [seal(root)]
    for depth in range(planned):
        parent = grants[-1]
        child = copy.deepcopy(parent)
        child["parent"] = parent["id"]
        child["grantor"] = parent["grantee"]
        child["grantee"] = f"agent:d{depth}"
        child["seat"][2] = child["grantee"]
        child["scope"]["commands"] = rng.sample(
            parent["scope"]["commands"], rng.randint(1, len(parent["scope"]["commands"]))
        )
        pure = child["caveats"]["pure"]
        pure["nbf"] += rng.randint(0, 20)
        pure["exp"] -= rng.randint(0, 20)
        if "max_body_bytes" in pure:
            pure["max_body_bytes"] = rng.choice([256, pure["max_body_bytes"]])
        elif rng.random() < 0.2:
            pure["max_body_bytes"] = 256
        if rng.random() < 0.3:
            child["accountable_human"] = sorted(set(child["accountable_human"]) | {rng.choice(humans)})
        for allowance in child["caveats"]["conserved"].values():
            allowance["max"] = rng.randint(0, allowance["max"])
        child["redelegate_depth"] = rng.randint(0, 4)
        if rng.random() < 0.95:
            child["redelegate_depth"] = max(0, parent["redelegate_depth"] - 1)
        child["revocation"]["rid"] = sha(f"rid-{depth}")
        if rng.random() < 0.25:
            widen_one_thing(rng, child)
        grants.append(seal(child))

    ledger = make_ledger(grants)
    for row in ledger["reservations"]:
        roll = rng.random()
        if roll < 0.04:
            row["amount"] += 1
        elif roll < 0.08:
            row["parent"] = sha("unrelated-parent")
    if ledger["reservations"] and rng.random() < 0.04:
        ledger["reservations"].pop()
    for index, grant in enumerate(grants):
        for name in grant["caveats"]["conserved"]:
            if rng.random() < 0.25:
                ledger["used"].append({"grant": grant["id"], "caveat": name, "amount": rng.randint(0, 2)})
            if rng.random() < 0.25:
                ledger["reservations"].append({
                    "parent": grant["id"],
                    "child": sha(f"sibling-{index}-{name}"),
                    "caveat": name,
                    "amount": rng.randint(0, 2),
                })
    entries = []
    if rng.random() < 0.1:
        entries.append({
            "rid": rng.choice(grants)["revocation"]["rid"],
            "revoked_at": T0 + rng.randint(0, 600),
            "reason_code": "current_grant_revoked",
        })
    chain = present(grants, "original" if rng.random() < 0.95 else rng.choice(["restored_copy", "forked_copy"]))
    if rng.random() < 0.03:
        chain["dispatch"]["seat"][2] = "agent:someone-else"
    return chain, ledger, make_revocations(*entries), T0 + rng.randint(80, 560)


def widen_one_thing(rng: random.Random, child: Json) -> None:
    pure = child["caveats"]["pure"]
    choice = rng.randrange(12)
    if choice == 0:
        child["scope"]["commands"] = child["scope"]["commands"] + ["/admin/everything"]
    elif choice == 1:
        pure["nbf"] = T0 - 1
    elif choice == 2:
        pure["exp"] = T0 + 10_000
    elif choice == 3:
        pure.pop("max_body_bytes", None)
    elif choice == 4:
        pure["max_body_bytes"] = 65_536
    elif choice == 5:
        child["accountable_human"] = child["accountable_human"][1:] or ["human:dave"]
    elif choice == 6:
        child["accountable_human"] = child["accountable_human"] + [child["grantee"]]
    elif choice == 7:
        child["grantor"] = rng.choice([child["grantee"], "agent:stranger"])
    elif choice == 8:
        child["caveats"]["conserved"].pop(rng.choice(["irreversible_actions", "spend_units"]), None)
    elif choice == 9:
        for allowance in child["caveats"]["conserved"].values():
            allowance["max"] += rng.randint(1, 9)
    elif choice == 10:
        pure["world"] = "civ:elsewhere"
        child["seat"][1] = "civ:elsewhere"
    else:
        child["semantics"] = "impersonation"


# --- grant events ---------------------------------------------------------


class GrantEventTests(unittest.TestCase):
    now = T0 + 300

    def test_recorded_revocation_is_consistent_and_restores_nothing(self) -> None:
        result = gr.check_grant_events(active(), active(status="revoked"), [make_event()], [], self.now)
        self.assertEqual((result["outcome"], result["findings"]), ("consistent", []))
        self.assertEqual(result["automatic_actions"], "none")
        self.assertEqual(result["stops"], "not_examined_never_gated")
        narrowed = gr.check_grant_events(active(), active(["/events/read"]), [make_event("narrowing")], [], self.now)
        self.assertEqual(narrowed["outcome"], "consistent")
        suspended = gr.check_grant_events(
            active(), active(status="suspended"), [make_event("suspension")], [], self.now
        )
        self.assertEqual(suspended["outcome"], "consistent")
        unchanged = gr.check_grant_events(active(), active(), [], [], self.now)
        self.assertEqual(unchanged["outcome"], "consistent")

    def test_grant_change_without_an_event_is_rejected(self) -> None:
        cases: list[tuple[Json, list[Json]]] = [
            (active(status="revoked"), []),
            (active(status="suspended"), []),
            (active(["/events/read"]), []),
            # A suspension record does not cover a revocation or a narrowing.
            (active(status="revoked"), [make_event("suspension")]),
            (active(["/events/read"], "suspended"), [make_event("suspension")]),
        ]
        for after, events in cases:
            result = gr.check_grant_events(active(), after, events, [], self.now)
            self.assertEqual(result["outcome"], "rejected")
            self.assertIn("grant_change_without_event", codes(result))

    def test_a_stop_record_is_not_a_grant_event(self) -> None:
        for kind in ("stop", "halt"):
            result = gr.check_grant_events(
                active(), active(status="revoked"), [{"kind": kind, "grant": GRANT_A}], [], self.now
            )
            self.assertEqual(result["outcome"], "rejected")
            self.assertEqual(codes(result), ["stop_is_not_a_grant_event", "grant_change_without_event"])

    def test_nothing_is_restored_or_widened(self) -> None:
        for kind in ("resume", "restoration", "widening"):
            result = gr.check_grant_events(active(), active(), [{"kind": kind}], [], self.now)
            self.assertEqual((result["outcome"], codes(result)), ("rejected", ["restoration_needs_fresh_grant"]))
        for before in (active(status="revoked"), active(status="suspended")):
            result = gr.check_grant_events(before, active(), [], [], self.now)
            self.assertEqual((result["outcome"], codes(result)), ("rejected", ["restoration_needs_fresh_grant"]))
        wider = gr.check_grant_events(active(["/events/read"]), active(), [make_event("narrowing")], [], self.now)
        self.assertIn("widening_is_not_a_grant_event", codes(wider))
        moved = make_state((GRANT_A, "agent:two", "active", ["/events/read", "/collaborate/submit"]))
        self.assertIn("widening_is_not_a_grant_event", codes(gr.check_grant_events(active(), moved, [], [], self.now)))
        removed = gr.check_grant_events(active(), make_state(), [], [], self.now)
        self.assertEqual((removed["outcome"], codes(removed)), ("rejected", ["grant_record_removed"]))
        fresh = make_state(
            (GRANT_A, "agent:one", "revoked", []), (sha("fresh"), "agent:one", "active", ["/events/read"])
        )
        spent = make_state((GRANT_A, "agent:one", "revoked", []))
        result = gr.check_grant_events(spent, fresh, [], [], self.now)
        self.assertEqual((result["outcome"], result["new_grants_not_checked"]), ("consistent", 1))

    def test_emergency_label_is_reviewable(self) -> None:
        event = make_event(emergency=True)
        after = active(status="revoked")
        due = event["review_due"]
        waiting = gr.check_grant_events(active(), after, [event], [], due - 1)
        self.assertEqual(waiting["outcome"], "consistent")
        unreviewed = gr.check_grant_events(active(), after, [event], [], due)
        self.assertEqual((unreviewed["outcome"], codes(unreviewed)), ("flagged", ["emergency_label_unreviewed"]))
        # Overdue review is reported. The state it audits is unchanged.
        self.assertEqual(unreviewed["automatic_actions"], "none")

        def review(finding: str, by: str = "operator:bob") -> Json:
            return {"event": event["id"], "held_at": due - 10, "held_by": by, "finding": finding}

        confirmed = gr.check_grant_events(active(), after, [event], [review("confirmed")], due + DAY)
        self.assertEqual(confirmed["outcome"], "consistent")
        unsupported = gr.check_grant_events(
            active(), after, [event], [review("emergency_label_not_supported")], due + DAY
        )
        self.assertEqual((unsupported["outcome"], codes(unsupported)), ("flagged", ["emergency_label_not_supported"]))
        undo = gr.check_grant_events(active(), after, [event], [review("undo_recommended")], due + DAY)
        self.assertEqual(codes(undo), ["undo_recommended_needs_fresh_grant"])
        self.assertEqual(undo["automatic_actions"], "none")
        # The person who decided cannot be the review that clears the label.
        own = gr.check_grant_events(active(), after, [event], [review("confirmed", "operator:alice")], due + DAY)
        self.assertEqual(codes(own), ["reviewer_not_independent", "emergency_label_unreviewed"])

        event["review_due"] = event["decided_at"] + gr.EMERGENCY_REVIEW_SECONDS + 1
        slow = gr.check_grant_events(active(), after, [event], [], self.now)
        self.assertEqual(codes(slow), ["emergency_review_window_too_long"])
        planned = make_event()
        late = gr.check_grant_events(active(), after, [planned], [], planned["review_due"])
        self.assertEqual(codes(late), ["review_overdue"])

    def test_event_findings(self) -> None:
        def field(key: str, value: object) -> Callable[[Json], None]:
            return lambda event: event.__setitem__(key, value)

        cases: list[tuple[str, str, Callable[[Json], None]]] = [
            ("retroactive_effect_not_permitted", "rejected", field("effective", "retroactive")),
            ("decided_by_not_human", "rejected", field("decided_by", "agent:supervisor")),
            ("reviewer_not_human", "rejected", field("reviewer", "agent:supervisor")),
            ("reviewer_not_independent", "flagged", field("reviewer", "operator:alice")),
            ("notice_incomplete", "flagged", field("notice_to", ["operator:alice"])),
            ("no_evidence_cited", "flagged", field("evidence", [])),
            ("lesser_measure_not_considered", "flagged", field("lesser_measure_considered", "none")),
        ]
        for code, outcome, change in cases:
            with self.subTest(code=code):
                event = make_event()
                change(event)
                result = gr.check_grant_events(active(), active(status="revoked"), [event], [], self.now)
                self.assertEqual((result["outcome"], codes(result)), (outcome, [code]))

        unknown = make_event()
        unknown["grant"] = sha("unknown")
        result = gr.check_grant_events(active(), active(), [unknown], [], self.now)
        self.assertEqual((result["outcome"], codes(result)), ("rejected", ["event_for_unknown_grant"]))
        for kind in ("revocation", "suspension", "narrowing"):
            pending = gr.check_grant_events(active(), active(), [make_event(kind)], [], self.now)
            self.assertEqual((pending["outcome"], codes(pending)), ("flagged", ["event_not_reflected_in_state"]))

    def test_invalid_event_inputs(self) -> None:
        event = make_event()

        def review(**changes: object) -> list[Json]:
            return [{"event": event["id"], "held_at": T0 + 250, "held_by": "operator:bob", "finding": "confirmed"}
                    | changes]

        after = active(status="revoked")
        cases: list[tuple[str, object, object, object, object]] = [
            ("review_for_unknown_event", active(), after, [event], review(event="grant-event:other")),
            ("review_record_invalid", active(), after, [event], review(held_at=T0)),
            ("review_record_invalid", active(), after, [event], review(finding="emergency_label_not_supported")),
            ("reviewer_not_human", active(), after, [event], review(held_by="agent:two")),
            ("duplicate_entry", active(), after, [event, event], []),
            ("invalid_value", active(), after, [event | {"decided_at": T0 + 999}], []),
            ("invalid_value", active(), after, [event | {"kind": "demotion"}], []),
            ("invalid_value", active(), active(status="paused"), [event], []),
            ("unknown_field", active(), after, [event | {"score": 1}], []),
            ("invalid_shape", active(), after, ["revocation"], []),
            ("invalid_shape", active(), after, {"kind": "revocation"}, []),
            ("invalid_type", active(), after, [{"grant": GRANT_A}], []),
            ("unsupported_format", active() | {"format": "x"}, after, [], []),
            ("duplicate_entry", make_state(*[(GRANT_A, "agent:one", "active", [])] * 2), after, [], []),
        ]
        for code, before, later, events, reviews in cases:
            with self.subTest(code=code):
                result = gr.check_grant_events(before, later, events, reviews, self.now)
                self.assertEqual((result["outcome"], result["code"]), ("invalid", code))
                self.assertEqual(result["automatic_actions"], "none")


# --- hostile input --------------------------------------------------------


class Text(str):
    """A str subclass. Exact types only are accepted."""


def deep(levels: int) -> object:
    value: object = "leaf"
    for _ in range(levels):
        value = [value]
    return value


def junk(rng: random.Random, depth: int = 0) -> object:
    choice = rng.randrange(16 if depth < 4 else 12)
    scalars: list[object] = [
        None, True, 0, -1, 2**70, 1.5, float("nan"), "", "x" * 2000, "café", "line\nbreak",
        b"bytes", ("tuple",), {1, 2}, Text("sub"), object(),
    ]
    if choice < 12:
        return rng.choice(scalars)
    if choice < 14:
        return [junk(rng, depth + 1) for _ in range(rng.randint(0, 4))]
    keys: list[Any] = ["format", "kind", "grants", "id", 7, None, "k" * 80, ""]
    return {rng.choice(keys): junk(rng, depth + 1) for _ in range(rng.randint(0, 4))}


def graft(rng: random.Random, value: object) -> object:
    """Return a deep copy of `value` with one random node replaced by junk."""
    if isinstance(value, dict) and value and rng.random() < 0.8:
        key = rng.choice(sorted(value, key=str))
        return {**value, key: graft(rng, value[key])}
    if isinstance(value, list) and value and rng.random() < 0.8:
        index = rng.randrange(len(value))
        return [*value[:index], graft(rng, value[index]), *value[index + 1:]]
    return junk(rng)


class HostileInputTests(unittest.TestCase):
    def test_size_depth_and_type_limits(self) -> None:
        path = make_path()
        evidence = make_evidence(path)
        chain, ledger, revocations, now = valid_chain()
        cases: list[tuple[str, object]] = [
            ("input_too_deep", deep(gr.MAX_DEPTH + 1)),
            ("input_too_deep", deep(5000)),
            ("input_too_large", ["x"] * (gr.MAX_NODES + 1)),
            ("input_too_large", [["x"] * 100] * 100),
            ("input_too_large", "x" * (gr.MAX_TEXT + 1)),
            ("input_too_large", {str(index): 1 for index in range(gr.MAX_NODES + 1)}),
            ("invalid_number", 2**70),
            ("invalid_text", "café"),
            ("invalid_text", {"": 1}),
            ("invalid_text", {"k" * 65: 1}),
            ("invalid_type", 1.5),
            ("invalid_type", Text("activity:one")),
            ("invalid_type", {7: "seven"}),
            ("invalid_type", b"bytes"),
            ("invalid_shape", "not an object"),
            ("invalid_shape", None),
        ]
        for code, value in cases:
            with self.subTest(code=code):
                self.assertEqual(gr.evaluate_path(value, evidence, T0)["code"], code)
                self.assertEqual(gr.evaluate_path(path, value, T0)["code"], code)
                self.assertEqual(gr.admissible(value)["reasons"], [code])
                self.assertEqual(gr.verify_chain(value, ledger, revocations, now)["code"], code)
                self.assertEqual(gr.check_grant_events(value, active(), [], [], now)["code"], code)
        for value in (None, "soon", 1.5, True, -1, 2**70):
            self.assertEqual(gr.evaluate_path(path, evidence, value)["outcome"], "refused")
            self.assertEqual(gr.verify_chain(chain, ledger, revocations, value)["outcome"], "refused")
            self.assertEqual(gr.check_grant_events(active(), active(), [], [], value)["outcome"], "invalid")
        self.assertEqual(gr.verify_chain(chain, None, revocations, now)["code"], "invalid_shape")
        self.assertEqual(gr.verify_chain(chain, ledger, [], now)["code"], "invalid_shape")
        seven = [str(index) for index in range(7)]
        self.assertEqual(gr.verify_chain(chain | {"dispatch": {"seat": seven, "continuity": "original"}},
                                         ledger, revocations, now)["code"], "input_too_large")

    def test_no_exception_leaks_on_hostile_input(self) -> None:
        rng = random.Random(356)
        path = make_path()
        evidence = make_evidence(path, observation(20, "a"))
        chain, ledger, revocations, now = valid_chain()
        before, after, events = active(), active(status="revoked"), [make_event()]
        outcomes: set[str] = set()
        for _ in range(3000):
            mutate = rng.random() < 0.7
            a = graft(rng, path) if mutate else junk(rng)
            b = graft(rng, evidence) if mutate else junk(rng)
            outcomes.add(str(gr.evaluate_path(a, b, now)["outcome"]))
            self.assertIsInstance(gr.admissible(graft(rng, make_case()) if mutate else junk(rng))["admissible"], bool)
            c = graft(rng, chain) if mutate else junk(rng)
            d = graft(rng, ledger) if rng.random() < 0.3 else ledger
            e = graft(rng, revocations) if rng.random() < 0.3 else revocations
            outcomes.add(str(gr.verify_chain(c, d, e, now)["outcome"]))
            f = graft(rng, before) if rng.random() < 0.3 else before
            g = graft(rng, events) if mutate else junk(rng)
            outcomes.add(str(gr.check_grant_events(f, after, g, junk(rng) if rng.random() < 0.2 else [], now)["outcome"]))
        self.assertLessEqual(outcomes, {
            "refused", "eligible", "not_yet", "review_not_held", "accepted",
            "invalid", "rejected", "flagged", "consistent",
        })
        self.assertIn("refused", outcomes)
        self.assertIn("invalid", outcomes)


# --- frozen synthetic vectors ---------------------------------------------


class FixtureTests(unittest.TestCase):
    def test_frozen_vectors_give_their_recorded_results(self) -> None:
        raw: Json = json.loads(FIXTURE.read_text(encoding="utf-8"))
        self.assertEqual(raw["format"], "agentciv-grant-records-vectors/0.1-example")
        self.assertEqual(raw["source_kind"], "synthetic_fixture_content")
        now = raw["now"]
        path = raw["grant_path"]
        self.assertEqual(gr.evaluate_path(path["path"], path["evidence"], now), path["expected"])
        case = raw["autonomy_case"]
        self.assertEqual(gr.admissible(case["case"]), case["expected"])
        chain = raw["grant_chain"]
        self.assertEqual(
            gr.verify_chain(chain["chain"], chain["ledger"], chain["revocations"], now), chain["expected"]
        )
        events = raw["grant_events"]
        self.assertEqual(
            gr.check_grant_events(events["before"], events["after"], events["events"], events["reviews"], now),
            events["expected"],
        )
        self.assertEqual(path["expected"]["outcome"], "eligible")
        self.assertTrue(case["expected"]["admissible"])
        self.assertEqual(chain["expected"]["outcome"], "accepted")
        self.assertEqual(events["expected"]["outcome"], "consistent")


class SignedGrantCredentialVectorTests(unittest.TestCase):
    SIGNED_VECTORS = (
        Path(__file__).resolve().parents[2]
        / "conformance"
        / "vectors"
        / "grant-credential-vectors.json"
    )

    def test_signed_vectors_match_rust_verifier(self) -> None:
        raw: Json = json.loads(self.SIGNED_VECTORS.read_text(encoding="utf-8"))
        self.assertEqual(raw["format"], "agentciv-grant-credential-vectors/0.1")
        verifiers = gr.default_grant_verifiers()
        for case in raw["cases"]:
            case_id = case["id"]
            with self.subTest(case=case_id):
                algs = {g["alg"] for g in case["chain"]["grants"]}
                if not algs <= set(verifiers):
                    res = gr.verify_signed_chain(
                        case["chain"], case["ledger"], case["revocations"], case["now"], verifiers
                    )
                    self.assertEqual(res["outcome"], "refused")
                    self.assertEqual(res["code"], "unsupported_algorithm")
                    continue
                result = gr.verify_signed_chain(
                    case["chain"], case["ledger"], case["revocations"], case["now"], verifiers
                )
                expected = case["expected"]
                self.assertEqual(result["outcome"], expected["outcome"])
                if expected["outcome"] == "accepted":
                    self.assertEqual(result["leaf"], expected["leaf"])
                    self.assertEqual(result["links"], expected["links"])
                    self.assertEqual(result["commands"], expected["commands"])
                    self.assertEqual(result["accountable_human"], expected["accountable_human"])
                    self.assertEqual(result["added_unverified_humans"], expected["added_unverified_humans"])
                    self.assertEqual(result["remaining"], expected["remaining"])
                    self.assertEqual(result["signatures"], "cryptographically_verified")
                    self.assertEqual(result["authority"], "none_created")
                    self.assertEqual(result["outside_systems"], "not_granted")
                else:
                    self.assertEqual(result["code"], expected["code"])
                    self.assertEqual(result["invariant"], expected["invariant"])
                    self.assertEqual(result["index"], expected["index"])
                    if expected.get("reason_code") is not None:
                        self.assertEqual(result["effective"], "future_only")
                        self.assertEqual(result["in_flight"], "not_cancelled")
                        self.assertEqual(result["reason_code"], expected["reason_code"])

    def test_signed_chain_missing_verifier_and_preimage_parity(self) -> None:
        raw: Json = json.loads(self.SIGNED_VECTORS.read_text(encoding="utf-8"))
        accepted = next(c for c in raw["cases"] if c["id"] == "ed25519-two-link-narrowed-accepted")
        # Passing an empty verifier map refuses with unsupported_algorithm (never skips signature checks).
        res = gr.verify_signed_chain(
            accepted["chain"], accepted["ledger"], accepted["revocations"], accepted["now"], {}
        )
        self.assertEqual(res["outcome"], "refused")
        self.assertEqual(res["code"], "unsupported_algorithm")
        # Rebuilt preimages match the Rust-generated vectors byte for byte.
        for grant, expected_preimage in zip(accepted["chain"]["grants"], accepted["preimages_utf8"], strict=True):
            rebuilt = gr.build_grant_preimage(
                grant["credential_version"],
                grant["parent"],
                grant["grantor"],
                grant["alg"],
                grant["grantor_key_id"],
                grant["grantee"],
                grant["grantee_key"]["alg"],
                grant["grantee_key"]["key_id"],
                tuple(grant["seat"]),
                grant["semantics"],
                grant["redelegate_depth"],
                grant["revocation"]["log"],
                grant["revocation"]["rid"],
                grant["evidence"],
                grant["accountable_human"],
                grant["scope"]["commands"],
                grant["caveats"]["pure"]["nbf"],
                grant["caveats"]["pure"]["exp"],
                grant["caveats"]["pure"]["world"],
                grant["caveats"]["pure"].get("max_body_bytes"),
                {k: v["max"] for k, v in grant["caveats"]["conserved"].items()},
            )
            self.assertEqual(rebuilt, expected_preimage)
            self.assertEqual(gr.signed_grant_id(rebuilt), grant["grant_id"])

    def test_strict_ed25519_edges_regex_bounds_and_ledger_invalid(self) -> None:
        raw: Json = json.loads(self.SIGNED_VECTORS.read_text(encoding="utf-8"))
        accepted = next(c for c in raw["cases"] if c["id"] == "ed25519-two-link-narrowed-accepted")
        verifiers = gr.default_grant_verifiers()
        if "ed25519" in verifiers:
            check_ed = verifiers["ed25519"]
            # Small-order points (all-zero identity and order-2 point) must be rejected.
            for small_order in (bytes(32), b"\x01" + bytes(31), b"\xec" + b"\xff" * 30 + b"\x7f"):
                self.assertFalse(check_ed(small_order, bytes(64), b"msg"))
            # Non-canonical S >= L must be rejected even if the signature bytes otherwise decode.
            good_grant = accepted["chain"]["grants"][0]
            import base64

            good_pk = base64.b64decode(good_grant["grantor_pubkey_b64"])
            good_sig = base64.b64decode(good_grant["signature_b64"])
            preimage = accepted["preimages_utf8"][0].encode("utf-8")
            self.assertTrue(check_ed(good_pk, good_sig, preimage))
            s_val = int.from_bytes(good_sig[32:], "little")
            non_canonical_s = (s_val + gr._ED25519_L).to_bytes(32, "little")
            self.assertFalse(check_ed(good_pk, good_sig[:32] + non_canonical_s, preimage))

        # Invalid principal, command, and log formats fail with Rust-matched codes.
        bad_principal = copy.deepcopy(accepted)
        bad_principal["chain"]["grants"][0]["grantee"] = "BAD:principal"
        res_p = gr.verify_signed_chain(
            bad_principal["chain"], bad_principal["ledger"], bad_principal["revocations"], bad_principal["now"], verifiers
        )
        self.assertEqual((res_p["outcome"], res_p["code"]), ("refused", "invalid_principal"))

        bad_command = copy.deepcopy(accepted)
        bad_command["chain"]["grants"][0]["scope"]["commands"] = ["no-leading-slash"]
        res_c = gr.verify_signed_chain(
            bad_command["chain"], bad_command["ledger"], bad_command["revocations"], bad_command["now"], verifiers
        )
        self.assertEqual((res_c["outcome"], res_c["code"]), ("refused", "invalid_value"))

        bad_log = copy.deepcopy(accepted)
        bad_log["chain"]["grants"][0]["revocation"]["log"] = "bad log!"
        res_l = gr.verify_signed_chain(
            bad_log["chain"], bad_log["ledger"], bad_log["revocations"], bad_log["now"], verifiers
        )
        self.assertEqual((res_l["outcome"], res_l["code"]), ("refused", "invalid_value"))

        # Malformed operator_key_ids in the ledger must raise ledger_invalid (matching Rust).
        bad_ledger = copy.deepcopy(accepted["ledger"])
        bad_ledger["operator_key_ids"] = [""]
        res_ledger = gr.verify_signed_chain(
            accepted["chain"], bad_ledger, accepted["revocations"], accepted["now"], verifiers
        )
        self.assertEqual((res_ledger["outcome"], res_ledger["code"]), ("refused", "ledger_invalid"))


if __name__ == "__main__":
    unittest.main()
