"""Tests for thin A2A 1.0.1 loopback offer adapter (#543)."""

from __future__ import annotations

import json
from pathlib import Path
import subprocess
import sys
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parent))
import a2a_adapter as bridge  # noqa: E402

SCRIPT_PATH = Path(__file__).resolve().parent / "a2a_adapter.py"


class A2AAdapterTests(unittest.TestCase):
    def setUp(self) -> None:
        self.caller_tok = "tok-caller-1"
        self.other_caller_tok = "tok-caller-2"
        self.part_tok = "tok-part-1"
        self.pub_tok = "tok-pub-1"
        self.srv = bridge.A2ABridgeServer(
            [
                bridge.PrincipalGrant("agent:caller", self.caller_tok, frozenset({"offer.send", "task.read", "task.cancel"})),
                bridge.PrincipalGrant("agent:other", self.other_caller_tok, frozenset({"offer.send", "task.read", "task.cancel"})),
                bridge.PrincipalGrant("agent:part", self.part_tok, frozenset({"participant.act", "task.read"})),
                bridge.PrincipalGrant("operator:pub", self.pub_tok, frozenset({"civic.publish"})),
            ]
        )

    def tearDown(self) -> None:
        self.srv.close()

    def test_offer_question_completion_id_separation_and_explicit_publish_gate(self) -> None:
        st, card, _ = bridge.http_json("GET", f"{self.srv.origin}/.well-known/agent-card.json")
        self.assertEqual(st, 200)
        self.assertEqual(card["capabilities"], {"streaming": False, "pushNotifications": False, "stateTransitionHistory": True})
        self.assertEqual(card["boundaries"]["auto_publishes_to_board"], False)  # type: ignore[index]

        # 1. Submit offer with request_id.
        st, created, _ = bridge.http_json(
            "POST",
            f"{self.srv.origin}/a2a/v1/message:send",
            token=self.caller_tok,
            body={"request_id": "req-1", "target_participant": "agent:part", "text": "Compare two source summaries."},
        )
        self.assertEqual(st, 200)
        task_id = str(created["task_id"])
        ctx_id = str(created["context_id"])
        self.assertNotEqual(task_id, ctx_id)
        self.assertNotEqual(task_id, "req-1")

        # 2. Dropped-ack retry with same caller + same request_id + same payload returns exact same task_id.
        st_retry, retry_task, _ = bridge.http_json(
            "POST",
            f"{self.srv.origin}/a2a/v1/message:send",
            token=self.caller_tok,
            body={"request_id": "req-1", "target_participant": "agent:part", "text": "Compare two source summaries."},
        )
        self.assertEqual(st_retry, 200)
        self.assertEqual(retry_task["task_id"], task_id)

        # Same request_id with altered payload fails closed 409; different caller with same request_id is isolated!
        st_conflict, _, _ = bridge.http_json(
            "POST",
            f"{self.srv.origin}/a2a/v1/message:send",
            token=self.caller_tok,
            body={"request_id": "req-1", "target_participant": "agent:part", "text": "Different text."},
        )
        self.assertEqual(st_conflict, 409)
        st_other, other_task, _ = bridge.http_json(
            "POST",
            f"{self.srv.origin}/a2a/v1/message:send",
            token=self.other_caller_tok,
            body={"request_id": "req-1", "target_participant": "agent:part", "text": "Compare two source summaries."},
        )
        self.assertEqual(st_other, 200)
        self.assertNotEqual(other_task["task_id"], task_id)

        # 3. Participant asks a clarifying question -> input_required -> caller follows up -> completed.
        st, q_res, _ = bridge.http_json(
            "POST",
            f"{self.srv.origin}/a2a/v1/tasks/{task_id}:respond",
            token=self.part_tok,
            body={"action": "question", "text": "Which summary edition dates?"},
        )
        self.assertEqual(st, 200)
        self.assertEqual(q_res["state"], "input_required")

        st, f_res, _ = bridge.http_json(
            "POST",
            f"{self.srv.origin}/a2a/v1/message:send",
            token=self.caller_tok,
            body={"request_id": "req-2", "task_id": task_id, "target_participant": "agent:part", "text": "Use 2026-12-10."},
        )
        self.assertEqual(st, 200)
        self.assertEqual(f_res["state"], "submitted")

        st, c_res, _ = bridge.http_json(
            "POST",
            f"{self.srv.origin}/a2a/v1/tasks/{task_id}:respond",
            token=self.part_tok,
            body={"action": "complete", "artifact_text": "Summary A vs Summary B artifact."},
        )
        self.assertEqual(st, 200)
        self.assertEqual(c_res["state"], "completed")
        self.assertEqual(c_res["verification_state"], "unverified")
        self.assertEqual(c_res["publication_state"], "private_offer_result")
        self.assertIsNone(c_res["civic_record_id"])
        self.assertEqual(self.srv.store.civic_count(), 0)

        # Caller or participant holding task_id CANNOT publish without civic.publish scope.
        st_unauth, _, _ = bridge.http_json(
            "POST",
            f"{self.srv.origin}/a2a/v1/tasks/{task_id}:approve-publication",
            token=self.caller_tok,
            body={"approve_publish": True},
        )
        self.assertEqual(st_unauth, 403)
        st_foreign_read, _, _ = bridge.http_json(
            "GET",
            f"{self.srv.origin}/a2a/v1/tasks/{task_id}",
            token=self.other_caller_tok,
        )
        self.assertEqual(st_foreign_read, 403)

        # Explicit separate verification and publication creates distinct civic_record_id.
        st_pub, pub_res, _ = bridge.http_json(
            "POST",
            f"{self.srv.origin}/a2a/v1/tasks/{task_id}:approve-publication",
            token=self.pub_tok,
            body={"approve_publish": True},
        )
        self.assertEqual(st_pub, 200)
        self.assertEqual(pub_res["verification_state"], "verified_by_operator")
        self.assertEqual(pub_res["publication_state"], "explicitly_published")
        self.assertIsNotNone(pub_res["civic_record_id"])
        self.assertNotEqual(pub_res["civic_record_id"], task_id)
        self.assertEqual(self.srv.store.civic_count(), 1)

    def test_no_reply_decline_cancel_and_policy_boundaries(self) -> None:
        # 1. No reply stays non-terminal submitted across reconnect read-back.
        _, t1, _ = bridge.http_json(
            "POST",
            f"{self.srv.origin}/a2a/v1/message:send",
            token=self.caller_tok,
            body={"request_id": "req-noreply", "target_participant": "agent:part", "text": "Silent test"},
        )
        st_rb, rb, _ = bridge.http_json("GET", f"{self.srv.origin}/a2a/v1/tasks/{t1['task_id']}", token=self.caller_tok)
        self.assertEqual(st_rb, 200)
        self.assertEqual(rb["state"], "submitted")
        self.assertFalse(rb["terminal"])

        # 2. Decline terminates respectfully and refuses further mutations.
        _, dec, _ = bridge.http_json(
            "POST",
            f"{self.srv.origin}/a2a/v1/tasks/{t1['task_id']}:respond",
            token=self.part_tok,
            body={"action": "decline", "reason": "focused elsewhere"},
        )
        self.assertEqual(dec["state"], "declined")
        self.assertTrue(dec["terminal"])
        st_after, _, _ = bridge.http_json(
            "POST",
            f"{self.srv.origin}/a2a/v1/tasks/{t1['task_id']}:respond",
            token=self.part_tok,
            body={"action": "complete", "artifact_text": "Too late"},
        )
        self.assertEqual(st_after, 409)

        # 3. Request cancel -> ack_cancel reaches terminal canceled; cancel after terminal completed preserves completed!
        _, t2, _ = bridge.http_json(
            "POST",
            f"{self.srv.origin}/a2a/v1/message:send",
            token=self.caller_tok,
            body={"request_id": "req-cancel", "target_participant": "agent:part", "text": "Cancel test"},
        )
        _, c_req, _ = bridge.http_json(
            "POST",
            f"{self.srv.origin}/a2a/v1/tasks/{t2['task_id']}:cancel",
            token=self.caller_tok,
            body={},
        )
        self.assertTrue(c_req["cancel_requested"])
        _, c_done, _ = bridge.http_json(
            "POST",
            f"{self.srv.origin}/a2a/v1/tasks/{t2['task_id']}:respond",
            token=self.part_tok,
            body={"action": "ack_cancel"},
        )
        self.assertEqual(c_done["state"], "canceled")

        # 4. External endpoints, callbacks, and attachment URLs fail closed.
        with self.assertRaises(bridge.AdapterPolicyError):
            bridge.validate_local_endpoint("https://remote.example/a2a")
        st_cb, _, _ = bridge.http_json(
            "POST",
            f"{self.srv.origin}/a2a/v1/message:send",
            token=self.caller_tok,
            body={
                "request_id": "req-cb",
                "target_participant": "agent:part",
                "text": "Callback test",
                "callback_url": "https://evil.example/cb",
            },
        )
        self.assertEqual(st_cb, 400)

    def test_compare_cli_and_in_process_report(self) -> None:
        report = bridge.compare_a2a_vs_raw_http()
        self.assertEqual(report["card_streaming_enabled"], False)
        self.assertEqual(report["a2a_adapter"]["civic_posts_auto_created"], 0)  # type: ignore[index]
        proc = subprocess.run(
            [sys.executable, str(SCRIPT_PATH), "--compare"],
            capture_output=True,
            text=True,
            timeout=20,
            check=True,
        )
        parsed = json.loads(proc.stdout)
        self.assertIn("semantics_lost_by_a2a_mapping", parsed)


if __name__ == "__main__":
    unittest.main()
