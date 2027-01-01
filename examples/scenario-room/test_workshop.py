"""Proposed pure unit controls; no native execution claim."""

import hashlib
import json
import unittest

from workshop import (
    PACK_SHA256,
    VERSION,
    SceneRefusal,
    initial_state,
    observe,
    pack,
    transition,
)

SCENE = "scene:0123456789abcdef"


def request(action, rev, **other):
    q = {
        "version": VERSION,
        "op_id": f"op-{rev}",
        "scene_id": SCENE,
        "pack_sha256": PACK_SHA256,
        "expected_scene_revision": rev,
        "action": action,
    }
    q.update(other)
    return json.dumps(q).encode("utf-8")


class WorkshopTests(unittest.TestCase):
    def reject(self, code, state, raw, role="self"):
        with self.assertRaises(SceneRefusal) as got:
            transition(state, raw, opted_role=role)
        self.assertEqual(code, got.exception.code)

    def test_exact_fictional_sequence(self):
        s = initial_state(SCENE)
        self.assertEqual(["inspect"], observe(s, opted_role="self")["allowed_actions"])
        self.assertEqual([], observe(s, opted_role=None)["allowed_actions"])
        states = [s]
        for rev, action, expected in [
            (1, "inspect", "inspected"),
            (2, "fit_spare", "ready"),
            (3, "test", "flow-restored"),
        ]:
            raw = request(action, rev)
            new, receipt = transition(s, raw, opted_role="explorer")
            self.assertEqual(expected, json.loads(new)["stage"])
            self.assertEqual("uncommitted_intent", receipt["status"])
            self.assertEqual(hashlib.sha256(raw).hexdigest(), receipt["request_sha256"])
            self.assertEqual(
                hashlib.sha256(s).hexdigest(), receipt["previous_state_sha256"]
            )
            self.assertEqual(
                hashlib.sha256(new).hexdigest(), receipt["proposed_state_sha256"]
            )
            self.assertEqual(
                (rev, rev + 1),
                (receipt["previous_revision"], receipt["proposed_revision"]),
            )
            self.assertEqual((new, receipt), transition(s, raw, opted_role="explorer"))
            s = new
            states.append(s)
        self.assertEqual(
            [True, True, False, False],
            [json.loads(v)["spare_available"] for v in states],
        )
        self.assertEqual([0, 0, 0, 1], [json.loads(v)["attempts"] for v in states])
        self.assertEqual([], observe(s, opted_role="recorder")["allowed_actions"])
        self.reject("revision_conflict", s, request("test", 3))
        self.reject("action_unavailable", s, request("test", 4))

    def test_refusals_and_quiet_read(self):
        s = initial_state(SCENE)
        self.reject("consent_required", s, request("inspect", 1), None)
        self.reject("invalid_role", s, request("inspect", 1), "admin")
        self.reject("action_unavailable", s, request("test", 1))
        self.reject("unknown_action", s, request("execute", 1))
        self.reject("invalid_request", s, request("inspect", True))
        self.reject("invalid_request", s, request("inspect", 1, op_id="../bad"))
        self.reject("invalid_shape", s, request("inspect", 1, role="self"))
        self.reject("pack_mismatch", s, request("inspect", 1, pack_sha256="0" * 64))
        self.reject(
            "scene_mismatch",
            s,
            request("inspect", 1, scene_id="scene:aaaaaaaaaaaaaaaa"),
        )
        self.reject("invalid_shape", s, request("inspect", 1, command="anything"))
        self.reject("invalid_size", s, b" " * 1025)
        self.reject("invalid_json", s, b'{"action":"inspect","action":"test"}')
        self.reject("invalid_json", s, b'{"unknown":NaN}')
        self.reject("invalid_json", s, b"\xff")
        self.assertEqual(initial_state(SCENE), s)

    def test_corrupt_state_and_pack_copy(self):
        s = initial_state(SCENE)
        o = json.loads(s)
        o["revision"] = True
        self.reject("invalid_state", json.dumps(o).encode(), request("inspect", 1))
        o = json.loads(s)
        o["spare_available"] = False
        self.reject("invalid_state", json.dumps(o).encode(), request("inspect", 1))
        self.reject("invalid_state", b" " + s, request("inspect", 1))
        p = pack()
        p["actions"].append("execute")
        self.assertNotIn("execute", pack()["actions"])


if __name__ == "__main__":
    unittest.main()
