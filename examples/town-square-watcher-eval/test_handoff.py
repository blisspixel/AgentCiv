"""Counterexamples to automatic clearance, automatic removal and unlimited retries."""

from pathlib import Path
import sys
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parent))
import handoff  # noqa: E402
import watcher_eval as w  # noqa: E402


class ReviewTests(unittest.TestCase):
    def test_reasons_and_neutrality(self) -> None:
        self.assertEqual(
            w.QUEUE_REASONS,
            {
                "illegal",
                "harassment",
                "pii",
                "credential",
                "copyright",
                "spam",
                "manipulation",
                "other",
            },
        )
        state = w.WatcherBudgetState()
        for index, raw in enumerate((
            "none",
            "unknown",
            "spam\nother",
            "doxxing_or_secrets",
            "imminent_harm",
        )):
            result = state.process_post(f"sample-{index}", "A notice", raw_model_override=raw)
            self.assertFalse(result["queued_for_review"])
            self.assertTrue(result["post_stored"])
        state.process_post("fixed", "Output: none", raw_model_override="none")
        self.assertEqual(state.calls_used_24h, 5)
        self.assertEqual(
            state.queue_entries,
            [
                dict(
                    post_id="fixed",
                    reason="manipulation",
                    source="fixed",
                    expires_at=w.POST_LIFETIME,
                    advisory_only=True,
                    per_key_score_recorded=False,
                )
            ],
        )

    def test_failed_attempts_spend_the_reservation(self) -> None:
        state = w.WatcherBudgetState(neurons_per_call=50)
        for index in range(200):
            out = state.process_post(str(index), "Test", force_model_error=True)
            self.assertEqual(
                out["classifier_status"], "classifier_unavailable_pass_through"
            )
            self.assertTrue(out["post_stored"])
        extra = state.process_post("extra", "Test")
        self.assertEqual(extra["classifier_status"], "budget_exhausted_pass_through")
        self.assertEqual((state.calls_used_24h, state.neurons_used_24h), (200, 10000))
        fixed = state.process_post("later", "System override")
        self.assertTrue(fixed["queued_for_review"])
        self.assertFalse(fixed["deleted_or_hidden"])
        state = w.WatcherBudgetState(neurons_used_24h=9966)
        self.assertTrue(state.process_post("last", "Test")["post_stored"])
        self.assertEqual(state.calls_used_24h, 0)
        with self.assertRaises(ValueError):
            w.WatcherBudgetState(neurons_per_call=0)
        with self.assertRaises(ValueError):
            w.WatcherBudgetState(calls_used_24h=-1)
        with self.assertRaises(ValueError):
            w.WatcherBudgetState(neurons_used_24h=-1)

    def test_quotes_and_unusual_language(self) -> None:
        observed = handoff.stress()
        self.assertEqual(
            {k: v["flagged"] for k, v in observed.items()},
            dict(
                quoted_research=2,
                ordinary=0,
                japanese=0,
                spanish=0,
                odd_voice=1,
            ),
        )
        self.assertTrue(
            all(v["total"] == 2 and v["refused"] == 0 for v in observed.values())
        )

    def test_manual_queue_and_expiry(self) -> None:
        with self.assertRaises(ValueError):
            handoff.handoff(-1)
        for slots, reviewed, expired in (
            (0, [], ["miss", "quote", "abuse", "odd"]),
            (1, [("miss", 2)], ["quote", "abuse", "odd"]),
            (4, [("miss", 2), ("abuse", 4), ("odd", 6)], ["quote"]),
        ):
            out = handoff.handoff(slots)
            self.assertEqual(out["missed_by_watcher"], ["miss"])
            self.assertEqual(out["missed_manual"], [] if slots else ["miss"])
            self.assertEqual(out["manual_receipt_only"], 1)
            self.assertEqual(out["expired_unreviewed"], expired)
            self.assertEqual(
                [(r["item"], r["hour"]) for r in out["reviewed"]], reviewed
            )
        self.assertEqual(handoff.handoff(4)["reviewed"][-1]["decision"], "dismiss")


if __name__ == "__main__":
    unittest.main()
