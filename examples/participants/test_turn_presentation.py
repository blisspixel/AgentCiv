"""Exercise local receipt transitions with the existing original CC0 picture."""

from __future__ import annotations

from dataclasses import replace
from hashlib import sha256
from pathlib import Path
import sys
from typing import Any
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parent))
from creative_seeds import sample_png_bytes
from turn_presentation import MAX_PNG, Portrait, Receiver, Review, Turn, project

PNG = sample_png_bytes()
TURN = Turn("world:bay", "room:" + "a" * 16, "terms:3", "event:" + "a" * 32, "turn:6", "revision:2",
            "agent:reed", "agent:sage", ("agent:reed", "agent:sage", "agent:fern"), "visit:5",
            "My square.\nNo reply needed.", "An eight by eight color gradient.", "Reed", "Sketcher")
IMAGE = Portrait(TURN, "event:" + "b" * 32, sha256(PNG).hexdigest(), len(PNG),
                 "en", "participant_original", "display_to_audience")
REVIEW = Review(TURN, "chosen", IMAGE, True)


class PresentationTests(unittest.TestCase):
    def test_inert_projection_and_distinct_fallbacks(self) -> None:
        receiver = Receiver()
        view = project(REVIEW)
        self.assertEqual(view["author"], TURN.author)
        self.assertEqual(view["display_label"], "Reed")
        self.assertEqual(view["simulated_role"], "Sketcher")
        self.assertEqual(view["origin"], IMAGE.origin)
        self.assertEqual(view["rights"], IMAGE.rights)
        self.assertEqual(view["qualification"], "reviewed_metadata_only")
        self.assertEqual(receiver.status, "idle")
        for reason, review in (
            ("text_only", Review(TURN, "text_only")),
            ("removed", replace(REVIEW, choice="removed")),
            ("declined", replace(REVIEW, choice="declined")),
            ("unsupported", replace(REVIEW, attachments=False)),
            ("unsupported", replace(REVIEW, choice="unknown")),
            ("unbound", replace(REVIEW, portrait=None)),
            ("unqualified", replace(REVIEW, portrait=replace(IMAGE, rights="unknown"))),
        ):
            fallback = project(review)
            self.assertEqual(fallback["presentation"], reason)
            self.assertEqual(fallback["text"], TURN.text)
            self.assertEqual(fallback["caption"], TURN.caption)
            self.assertNotIn("origin", fallback)
            with self.assertRaisesRegex(ValueError, "request_unavailable"):
                receiver.request(review)

    def test_missing_or_excluded_reader_sees_no_cached_text(self) -> None:
        for current in (None, replace(REVIEW, turn=replace(TURN, viewer="agent:excluded"))):
            receiver = Receiver()
            ticket = receiver.request(REVIEW)
            self.assertFalse(receiver.receipt(current, ticket, "ready", content=PNG))
            self.assertEqual(receiver.status, "interrupted")
            self.assertEqual(set(project(current)), {"format", "access"})
            if current is not None:
                with self.assertRaises(ValueError):
                    receiver.request(current)

    def test_same_name_cannot_restore_a_changed_binding(self) -> None:
        for turn in (
            replace(TURN, author="agent:fork", audience=("agent:fork", *TURN.audience[1:])), replace(TURN, binding="visit:6"),
            replace(TURN, audience=(TURN.author, TURN.viewer)), replace(TURN, viewer="agent:fern"),
            replace(TURN, room="room:" + "b" * 16), replace(TURN, world="world:pond"),
            replace(TURN, revision="revision:3"), replace(TURN, turn="turn:7"),
            replace(TURN, terms_revision="terms:4"), replace(TURN, event="event:" + "c" * 32),
            replace(TURN, text=TURN.text + " "), replace(TURN, caption="Changed"),
        ):
            receiver = Receiver()
            ticket = receiver.request(REVIEW)
            changed = replace(REVIEW, turn=turn)
            self.assertFalse(receiver.receipt(changed, ticket, "ready", content=PNG))
            self.assertEqual(receiver.status, "interrupted")
            with self.assertRaises(ValueError):
                receiver.request(changed)

    def test_wrong_turn_stale_duplicate_and_late_receipts(self) -> None:
        receiver = Receiver()
        ticket = receiver.request(REVIEW)
        with self.assertRaises(ValueError):
            receiver.request(REVIEW)
        self.assertEqual(ticket.text_sha256, sha256(TURN.text.encode()).hexdigest())
        self.assertEqual(ticket.caption_sha256, sha256(TURN.caption.encode()).hexdigest())
        wrong = replace(ticket, turn="turn:other")
        self.assertFalse(receiver.receipt(REVIEW, wrong, "ready", content=PNG))
        for status in ("started", "ended", "unknown"):
            self.assertFalse(receiver.receipt(REVIEW, ticket, status))
        self.assertTrue(receiver.receipt(REVIEW, ticket, "ready", content=PNG))
        self.assertFalse(receiver.receipt(REVIEW, ticket, "ready", content=PNG))
        self.assertFalse(receiver.receipt(REVIEW, ticket, "started", content=PNG))
        self.assertTrue(receiver.receipt(REVIEW, ticket, "started"))
        receiver.stop()
        receiver.stop()
        self.assertFalse(receiver.receipt(REVIEW, ticket, "ended"))
        self.assertEqual(receiver.status, "interrupted")
        self.assertEqual(project(REVIEW)["text"], TURN.text)
        for active in (receiver, Receiver()):
            fresh = active.request(REVIEW)
            self.assertNotEqual(fresh.attempt, ticket.attempt)
            self.assertFalse(active.receipt(REVIEW, ticket, "ready", content=PNG))
            self.assertTrue(active.receipt(REVIEW, fresh, "ready", content=PNG))
            self.assertTrue(active.receipt(REVIEW, fresh, "started"))
            self.assertTrue(active.receipt(REVIEW, fresh, "ended"))
            self.assertFalse(active.receipt(REVIEW, fresh, "failed"))
            self.assertEqual(active.status, "ended")

    def test_change_removal_and_revocation_interrupt_started_attempt(self) -> None:
        for current in (None, replace(REVIEW, attachments=False), replace(REVIEW, choice="removed"),
                        replace(REVIEW, portrait=replace(IMAGE, locale="fr"))):
            receiver = Receiver()
            ticket = receiver.request(REVIEW)
            self.assertTrue(receiver.receipt(REVIEW, ticket, "ready", content=PNG))
            self.assertTrue(receiver.receipt(REVIEW, ticket, "started"))
            receiver.refresh(current)
            self.assertEqual(receiver.status, "interrupted")
            self.assertFalse(receiver.receipt(REVIEW, ticket, "ended"))

    def test_bad_references_and_digest_mismatches(self) -> None:
        receiver = Receiver()
        for invalid in (
            replace(IMAGE, size=0), replace(IMAGE, size=MAX_PNG + 1), replace(IMAGE, size=True),
            replace(IMAGE, attachment_event=TURN.event), replace(IMAGE, attachment_event="https://invalid/"),
            replace(IMAGE, content_sha256="!"), replace(IMAGE, locale="en\nRun this"),
            replace(IMAGE, origin="recording"),
        ):
            with self.assertRaises(ValueError):
                receiver.request(replace(REVIEW, portrait=invalid))
        for payload in (None, PNG[:-1], PNG[:-1] + bytes([PNG[-1] ^ 1])):
            ticket = receiver.request(REVIEW)
            self.assertFalse(receiver.receipt(REVIEW, ticket, "ready", content=payload))
            self.assertEqual(receiver.status, "rejected")
        for status in ("failed", "rejected"):
            ticket = receiver.request(REVIEW)
            self.assertTrue(receiver.receipt(REVIEW, ticket, status))
            self.assertFalse(receiver.receipt(REVIEW, ticket, "ready", content=PNG))
            self.assertEqual(receiver.status, status)

    def test_untyped_audiences_and_broken_scope_cannot_project_or_start(self) -> None:
        class Alias(str):
            pass

        bad: dict[str, tuple[Any, ...]] = {
            "audience": (
                "agent:sagebrush", list(TURN.audience), set(TURN.audience), None, (),
                (TURN.viewer,), (TURN.viewer, TURN.author), (TURN.author, TURN.viewer, TURN.viewer),
                (TURN.author, TURN.viewer, []), (TURN.author, Alias(TURN.viewer)),
                (TURN.author, TURN.viewer, *map(str, range(127))),
            ),
            "event": ("event:short", "event:" + "A" * 32, False),
            "world": (b"world:bay", "", "https://invalid/"),
            "room": ("sketch", 1, "room:" + "e" * 33),
            "author": ([], None, "agent:reed\n"),
            "viewer": ("agent:sa", Alias(TURN.viewer)),
            "turn": (7, "turn:", "turn: 1"),
            "revision": (False, "a" * 161),
            "terms_revision": ([],),
            "binding": (None, "", "../visit"),
            "text": ("\ud800", b"text"),
            "caption": (["caption"], "a" * 1_048_577),
            "display_label": (False,),
            "simulated_role": ([],),
        }
        for field, values in bad.items():
            for value in values:
                with self.subTest(field=field, kind=type(value).__name__):
                    broken = replace(TURN, **{field: value})
                    review = replace(REVIEW, turn=broken, portrait=replace(IMAGE, reviewed_for=broken))
                    self.assertEqual(project(review), {"format": project(None)["format"], "access": "unavailable"})
                    with self.assertRaises(ValueError):
                        Receiver().request(review)

    def test_author_can_read_and_untyped_equal_values_cannot_continue(self) -> None:
        own = replace(TURN, viewer=TURN.author, audience=(TURN.author,))
        review = replace(REVIEW, turn=own, portrait=replace(IMAGE, reviewed_for=own))
        receiver = Receiver()
        ticket = receiver.request(review)
        integer: Any = 1
        invalid = replace(review, attachments=integer)
        self.assertEqual(invalid, review)
        self.assertFalse(receiver.receipt(invalid, ticket, "ready", content=PNG))
        self.assertEqual(receiver.status, "interrupted")
        self.assertEqual(project(invalid)["text"], own.text)
        self.assertEqual(project(invalid)["presentation"], "unsupported")

    def test_untyped_records_and_callbacks_fail_closed(self) -> None:
        invalid: Any = {}
        receiver = Receiver()
        for malformed in (invalid, replace(REVIEW, turn=invalid), replace(REVIEW, portrait=invalid),
                          replace(REVIEW, portrait=replace(IMAGE, reviewed_for=invalid)),
                          replace(REVIEW, choice=invalid)):
            with self.assertRaises(ValueError):
                receiver.request(malformed)
        ticket = receiver.request(REVIEW)
        self.assertFalse(receiver.receipt(REVIEW, invalid, "ready", content=PNG))
        self.assertFalse(receiver.receipt(REVIEW, replace(ticket, turn=invalid), "ready", content=PNG))
        self.assertFalse(receiver.receipt(REVIEW, ticket, invalid, content=PNG))
        self.assertTrue(receiver.receipt(REVIEW, ticket, "ready", content=PNG))
