"""Tests for examples/participants/room_mandate.py (#359)."""
from __future__ import annotations

import json
import random
import sys
import unittest
from pathlib import Path
from typing import Any

sys.path.insert(0, str(Path(__file__).resolve().parent))
import room_mandate as rm

Json = dict[str, Any]
FIXTURE = Path(__file__).resolve().parent / "fixtures" / "room-mandate.json"


class Text(str):
    pass


def menu() -> list[Json]:
    return [
        {"item": "archive-excerpt", "price": 2, "in_scope": True},
        {"item": "peer-review-slot", "price": 4, "in_scope": True},
        {"item": "pinned-note", "price": 3, "in_scope": True},
        {"item": "off-scope-item", "price": 1, "in_scope": False},
    ]


def mandate(mdigest: str, **overrides: Any) -> Json:
    base: Json = {
        "format": rm.MANDATE_FORMAT,
        "id": "m-3",
        "issuer": "principal:operator",
        "holder": "principal:agent-a",
        "unit": "room-unit",
        "cap": 6,
        "scope_label": "reading and review",
        "menu_digest": mdigest,
        "expires": "2027-01-06T00:00:00Z",
        "permeability": "none",
        "convertible_to": [],
        "revoked_at": None,
        "on_fork": "split_equally_pending_issuer",
    }
    base.update(overrides)
    return base


def spend(sid: str, mdigest: str, **overrides: Any) -> Json:
    base: Json = {
        "spend_id": sid,
        "mandate": "m-3",
        "at": "2027-01-01T10:00:00Z",
        "menu_digest": mdigest,
        "item": "archive-excerpt",
        "price": 2,
        "reason_code": "check_source",
    }
    base.update(overrides)
    return base


class RoomMandateTests(unittest.TestCase):
    def test_mandate_spends_and_all_rejection_reasons(self) -> None:
        m = menu()
        md = rm.compute_menu_digest(m)
        man = mandate(md, cap=5, revoked_at="2027-01-04T00:00:00Z")
        wrong_md = "sha256:" + "0" * 64
        spends = [
            spend("s-1", md, at="2027-01-01T00:00:00Z", item="archive-excerpt", price=2),
            spend("s-2", md, at="2027-01-01T01:00:00Z", mandate="m-other"),
            spend("s-3", wrong_md, at="2027-01-01T02:00:00Z"),
            spend("s-4", md, at="2027-01-01T03:00:00Z", item="missing-item"),
            spend("s-5", md, at="2027-01-01T04:00:00Z", item="off-scope-item", price=1),
            spend("s-6", md, at="2027-01-01T05:00:00Z", item="archive-excerpt", price=1),
            spend("s-7", md, at="2027-01-01T06:00:00Z", item="peer-review-slot", price=4),
            spend("s-8", md, at="2027-01-04T00:00:00Z", item="archive-excerpt", price=2),
        ]
        res = rm.check_mandate_spends({"format": rm.LEDGER_FORMAT, "mandate": man, "menu": m, "spends": spends})
        self.assertEqual((res["outcome"], res["spent"], res["remaining_cap"]), ("checked", 2, 3))
        self.assertTrue(res["zero_spends_after_revocation"])
        self.assertEqual(res["spends_after_revocation_blocked"], 1)
        rej = res["rejected_spends"]
        assert isinstance(rej, list)
        self.assertEqual([r["code"] for r in rej], [
            "mandate_id_mismatch",
            "menu_digest_mismatch",
            "unknown_menu_item",
            "item_out_of_scope",
            "menu_price_mismatch",
            "exceeds_cap",
            "spend_after_revocation",
        ])

        # Expiry block when not revoked
        man_exp = mandate(md, revoked_at=None)
        res_exp = rm.check_mandate_spends({
            "format": rm.LEDGER_FORMAT, "mandate": man_exp, "menu": m,
            "spends": [spend("s-e", md, at="2027-01-06T00:00:00Z")],
        })
        self.assertEqual(res_exp["rejected_spends"], [{"spend_id": "s-e", "at": "2027-01-06T00:00:00Z", "code": "spend_after_expiry"}])

    def test_mandate_and_ledger_refusals(self) -> None:
        m = menu()
        md = rm.compute_menu_digest(m)
        man = mandate(md)
        for code, val in [
            ("unsupported_format", {"format": "bad", "mandate": man, "menu": m, "spends": []}),
            ("unsupported_format", {"format": rm.LEDGER_FORMAT, "mandate": mandate(md, format="bad"), "menu": m, "spends": []}),
            ("self_issued_mandate_refused", {"format": rm.LEDGER_FORMAT, "mandate": mandate(md, holder="principal:operator"), "menu": m, "spends": []}),
            ("unsupported_unit", {"format": rm.LEDGER_FORMAT, "mandate": mandate(md, unit="USD"), "menu": m, "spends": []}),
            ("invalid_number", {"format": rm.LEDGER_FORMAT, "mandate": mandate(md, cap=0), "menu": m, "spends": []}),
            ("invalid_digest", {"format": rm.LEDGER_FORMAT, "mandate": mandate("md5:abc"), "menu": m, "spends": []}),
            ("invalid_digest", {"format": rm.LEDGER_FORMAT, "mandate": mandate("sha256:" + "G" * 64), "menu": m, "spends": []}),
            ("invalid_timestamp", {"format": rm.LEDGER_FORMAT, "mandate": mandate(md, expires="2027-01-06"), "menu": m, "spends": []}),
            ("invalid_timestamp", {"format": rm.LEDGER_FORMAT, "mandate": mandate(md, expires="2027-02-30T00:00:00Z"), "menu": m, "spends": []}),
            ("permeability_not_none", {"format": rm.LEDGER_FORMAT, "mandate": mandate(md, permeability="partial"), "menu": m, "spends": []}),
            ("invalid_shape", {"format": rm.LEDGER_FORMAT, "mandate": mandate(md, convertible_to="none"), "menu": m, "spends": []}),
            ("convertible_mandate_refused", {"format": rm.LEDGER_FORMAT, "mandate": mandate(md, convertible_to=["compute"]), "menu": m, "spends": []}),
            ("invalid_on_fork_policy", {"format": rm.LEDGER_FORMAT, "mandate": mandate(md, on_fork="multiply"), "menu": m, "spends": []}),
            ("menu_digest_mismatch", {"format": rm.LEDGER_FORMAT, "mandate": mandate("sha256:" + "1" * 64), "menu": m, "spends": []}),
            ("invalid_shape", {"format": rm.LEDGER_FORMAT, "mandate": man, "menu": [], "spends": []}),
            ("duplicate_menu_item", {"format": rm.LEDGER_FORMAT, "mandate": man, "menu": [m[0], m[0]], "spends": []}),
            ("invalid_number", {"format": rm.LEDGER_FORMAT, "mandate": man, "menu": [{"item": "x", "price": 0, "in_scope": True}], "spends": []}),
            ("invalid_type", {"format": rm.LEDGER_FORMAT, "mandate": man, "menu": [{"item": "x", "price": 1, "in_scope": "yes"}], "spends": []}),
            ("invalid_shape", {"format": rm.LEDGER_FORMAT, "mandate": man, "menu": m, "spends": "none"}),
            ("duplicate_spend_id", {"format": rm.LEDGER_FORMAT, "mandate": man, "menu": m, "spends": [spend("s-1", md), spend("s-1", md)]}),
            ("spends_out_of_order", {"format": rm.LEDGER_FORMAT, "mandate": man, "menu": m, "spends": [
                spend("s-1", md, at="2027-01-02T00:00:00Z"),
                spend("s-2", md, at="2027-01-01T00:00:00Z"),
            ]}),
            ("invalid_number", {"format": rm.LEDGER_FORMAT, "mandate": man, "menu": m, "spends": [spend("s-1", md, price=0)]}),
            ("missing_field", {"format": rm.LEDGER_FORMAT}),
            ("unknown_field", {"format": rm.LEDGER_FORMAT, "mandate": man, "menu": m, "spends": [], "extra": 1}),
            ("invalid_shape", []),
            ("invalid_type", {"format": Text(rm.LEDGER_FORMAT)}),
            ("invalid_text", {"format": rm.LEDGER_FORMAT, "mandate": mandate(md, scope_label="  "), "menu": m, "spends": []}),
            ("invalid_text", {"format": "caf\u00e9"}),
            ("input_too_deep", [[[[[[["x"]]]]]]]),
            ("input_too_large", "a" * (rm.MAX_TEXT + 1)),
            ("input_too_large", ["x"] * (rm.MAX_SPENDS + 1)),
            ("input_too_large", {str(i): 1 for i in range(rm.MAX_ITEMS + 1)}),
            ("invalid_number", 2**40),
            ("invalid_text", {"": 1}),
            ("invalid_type", {1: "x"}),
            ("invalid_type", 1.5),
            ("input_too_large", [list(range(100)) for _ in range(50)]),
        ]:
            with self.subTest(code=code):
                r = rm.check_mandate_spends(val)
                self.assertEqual((r["outcome"], r["code"]), ("refused", code))

    def test_fork_split_conservation_and_freeze(self) -> None:
        md = rm.compute_menu_digest(menu())
        frozen = rm.fork_split(mandate(md, cap=10, on_fork="freeze_pending_issuer"), 3)
        self.assertEqual((frozen["outcome"], frozen["branch_caps"], frozen["unallocated_remainder"]), ("split", [0, 0, 0], 10))
        self.assertEqual(rm.fork_split(mandate(md), 1)["code"], "invalid_number")
        rng = random.Random(359)
        for _ in range(200):
            cap = rng.randint(1, 500)
            branches = rng.randint(2, 16)
            res = rm.fork_split(mandate(md, cap=cap), branches)
            self.assertTrue(res["conserved"])
            bcaps = res["branch_caps"]
            assert isinstance(bcaps, list)
            self.assertLessEqual(sum(bcaps), cap)

    def test_frozen_fixture_vectors(self) -> None:
        raw: Json = json.loads(FIXTURE.read_text(encoding="utf-8"))
        for vec in raw["vectors"]:
            with self.subTest(name=vec["name"]):
                if vec["kind"] == "ledger":
                    got = rm.check_mandate_spends(vec["input"])
                else:
                    got = rm.fork_split(vec["input"]["mandate"], vec["input"]["branch_count"])
                self.assertEqual(got, vec["expected"])


if __name__ == "__main__":
    unittest.main()
