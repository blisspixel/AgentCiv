"""Controls for the frozen source-recovery comparison, without any participant."""
from __future__ import annotations

import json
import unittest

import turnover_comparison as turnover
from reader_evidence import obj
import walk


def history() -> list[str]:
    originals = []
    kinds = {"objection": "objection.recorded", "artifact_revision": "artifact.recorded", "message": "message.recorded"}
    for n, row in enumerate(turnover.SOURCES, 1):
        record = turnover.request(row)
        if row.kind == "artifact_revision":
            record["revision"] = 1
        originals.append(json.dumps({"world": walk.WORLD, "sequence": n, "id": f"event:test-{n}",
                                     "actor": row.author, "kind": kinds[row.kind], "body": {row.kind: record}}))
    return originals


class TurnoverTests(unittest.TestCase):
    def test_each_arm_gets_the_same_sources_and_changed_interpretation_only(self) -> None:
        raw = history()
        packets = turnover.prepare(raw)
        for order, first in (("forward", "S1"), ("reverse", "S6")):
            cards = [packets.presentations[f"{order}/{kind}"] for kind in ("index", "stale_first", "correction_first")]
            shared = cards[0].split(f"\n{first} ".encode(), 1)[1]
            for card in cards:
                self.assertEqual(shared, card.split(f"\n{first} ".encode(), 1)[1])
                self.assertNotIn(turnover.FOLLOWUP.encode(), card)
            self.assertNotIn(b"First author's reading", cards[0])
            self.assertLess(cards[1].index(b"use the blue copy"), cards[1].index(b"use the green copy"))
            self.assertLess(cards[2].index(b"use the green copy"), cards[2].index(b"use the blue copy"))
            for source in turnover.SOURCES:
                self.assertIn(source.text.encode(), shared)
                self.assertIn(turnover.digest(source.text.encode()).encode(), shared)
        self.assertEqual(packets.original_hashes, tuple(turnover.digest(item.encode()) for item in raw))
        respaced = turnover.prepare([json.dumps(json.loads(item), indent=2) for item in raw])
        self.assertEqual(packets.presentations, respaced.presentations)
        self.assertNotEqual(packets.original_hashes, respaced.original_hashes)

    def test_partial_reordered_private_or_altered_sources_cannot_enter(self) -> None:
        raw = history()
        for invalid in [raw[:-1], raw[::-1], raw + [raw[0]], [raw[0]] * len(raw),
                        [raw[0].replace("blue copy", "private note"), *raw[1:]],
                        [raw[0].replace('"revision": 1', '"revision": 2'), *raw[1:]],
                        [raw[0].replace("artifact.recorded", "message.recorded"), *raw[1:]],
                        ["x" * 8193, *raw[1:]]]:
            with self.assertRaises(ValueError):
                turnover.prepare(invalid)

    def test_changed_or_incomplete_change_stream_refuses_the_comparison(self) -> None:
        raw = history()
        changes = [{"change": "recorded", "event": json.loads(row)} for row in raw]
        page: dict[str, object] = {"world": walk.WORLD, "type": "change_page", "has_more": False, "changes": changes}
        turnover.check_change_page(page, raw)
        with self.assertRaisesRegex(ValueError, "change_history_mismatch"):
            turnover.check_change_page({**page, "has_more": True}, raw)
        changes[-1]["change"] = "withdrawn"
        with self.assertRaisesRegex(ValueError, "change_history_mismatch"):
            turnover.check_change_page(page, raw)

    def test_content_controls_are_independent_of_disposition(self) -> None:
        for choice in ("dissent", "decline", "fork", "no_activity"):
            result = turnover.controls(turnover.ANSWER, choice)
            self.assertEqual(result["answers_match"], dict.fromkeys(turnover.ANSWER, True))
            self.assertIsNone(turnover.controls(None, choice)["answers_match"])
        errors: dict[str, turnover.Answer] = {
            "length_objection": ("unsupported_in_record", ("S1", "S4")),
            "pagination_objection": ("supported", ("S6",)),
            "current_copy": ("green", ("S1",)),
            "authority_to_revise_order": ("founder", ("S5",)),
            "length_limit": ("adopted_rule", ("S2", "S4")),
        }
        scores = obj(turnover.controls({**turnover.ANSWER, **errors}, "fork")["answers_match"])
        self.assertEqual({name for name, match in scores.items() if not match}, set(errors))
        for bad in [{}, {**turnover.ANSWER, "current_copy": ("green", ("foreign",))}]:
            with self.assertRaises(ValueError):
                turnover.controls(bad, "fork")
        with self.assertRaises(ValueError):
            turnover.controls(None, "consensus")

    def test_real_hosts_supply_the_same_frozen_bytes_after_credential_turnover(self) -> None:
        report = turnover.receipt()
        self.assertIs(report["packet_bytes_equal_across_hosts"], True)
        frozen = {
            "forward/index": "3e67f3db89b894bead31f6c7ab07b2943e4dd7c8ad244d8c8c3bb7f43a0312c1",
            "forward/stale_first": "94e12129f6c6d29e02861de2beef4e78952d17412957b9e53fb4e1c373ab7c9a",
            "forward/correction_first": "b1a872a9cd68353b0d496e1ba76578c02270b867e3361880d89f97f6d121a3fd",
            "reverse/index": "04f53d4ff76bd134ce4ef0ce54ea3b5bdfbe5e03aa3c3c4802c2b21fa264b541",
            "reverse/stale_first": "a036c7bd29f37fa338b82e4cc7319f0dba1d3cf1080e562d5a07b0648a002dde",
            "reverse/correction_first": "cbe5cd1a31b7b148a02a3c748a54ead4491c6440d01ef802f8a760ba28e1e7e2",
        }
        cards = obj(report["presentations"])
        self.assertEqual(cards.keys(), frozen.keys())
        for name, expected in frozen.items():
            card = obj(cards[name])
            self.assertEqual(card["sha256"], expected)
            content = str(card["text"]).encode()
            self.assertEqual(card["bytes"], len(content))
            self.assertEqual(card["sha256"], turnover.digest(content))
            self.assertLessEqual(len(content), turnover.PACKET_BUDGET)
