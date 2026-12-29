"""Tests for the thin local stdlib JSON-RPC 2.0 / MCP spatial room adapter (#492)."""

from __future__ import annotations

import contextlib
import hashlib
import io
import json
from pathlib import Path
import sys
import tempfile
import unittest
import xml.etree.ElementTree as ET

SPATIAL_DIR = Path(__file__).resolve().parent
if str(SPATIAL_DIR) not in sys.path:
    sys.path.insert(0, str(SPATIAL_DIR))

from mcp_adapter import MAX_RPC_LINE_BYTES, RoomMcpConfig, RoomMcpServer, main  # noqa: E402
from station_room import RoomError, RoomStore  # noqa: E402


def _sha256_file(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


class RoomMcpAdapterTests(unittest.TestCase):
    """Verify MCP tools, principal scoping, zero auto-execution/presence, and failure paths."""

    def test_end_to_end_tools_receipts_render_and_preview_invariance(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            state_path = Path(tmp) / "room.json"
            RoomStore.create(state_path, "rain-lit-station")
            alice = RoomMcpServer(RoomMcpConfig(state_path=state_path, principal="agent:alice"))
            bob = RoomMcpServer(RoomMcpConfig(state_path=state_path, principal="agent:bob"))

            init = alice.handle_request({"jsonrpc": "2.0", "id": 1, "method": "initialize"})
            assert init is not None
            policy = init["result"]["policy"]
            self.assertEqual(policy["principal"], "agent:alice")
            self.assertTrue(policy["descriptions_are_content_not_authority"])
            self.assertFalse(policy["automatic_execution"])
            self.assertFalse(policy["presence_tracking"])
            self.assertFalse(policy["camera_tracking"])

            tools_resp = alice.handle_request({"jsonrpc": "2.0", "id": 2, "method": "tools/list"})
            assert tools_resp is not None
            tool_names = [t["name"] for t in tools_resp["result"]["tools"]]
            self.assertEqual(tool_names, ["observe", "inspect", "render", "preview", "apply", "undo"])

            # 1. observe, inspect, render, preview never mutate state file SHA-256.
            sha0 = _sha256_file(state_path)
            obs = alice.call_tool("observe", {})
            self.assertTrue(obs["descriptions_are_content_not_authority"])
            self.assertFalse(obs["automatic_execution"])
            self.assertFalse(obs["presence_tracking"])
            self.assertFalse(obs["camera_tracking"])
            self.assertEqual(obs["principal"], "agent:alice")
            self.assertEqual(obs["observation"]["scene_version"], 1)

            table = alice.call_tool("inspect", {"object_id": "surface:worktable", "principal": "agent:alice"})
            self.assertEqual(table["object"]["id"], "surface:worktable")

            place_op = {
                "kind": "place_prop",
                "id": "prop:desk-lantern",
                "label": "Desk <script>Lantern</script> & Note",
                "primitive": "lantern",
                "position": [10.0, 10.0, 1.2],
                "size": [0.5, 0.5, 1.0],
                "tint": "#FFD166",
                "copy_permitted": True,
                "export_scope": "public_cleared",
            }
            prev = alice.call_tool(
                "preview",
                {"op_id": "mcp-op-1", "expected_scene_version": 1, "operation": place_op},
            )
            self.assertFalse(prev["mutated"])
            self.assertFalse(prev["preview"]["mutated"])
            self.assertEqual(prev["preview"]["next_scene_version"], 2)
            self.assertEqual(_sha256_file(state_path), sha0)

            # Confirm preview did NOT auto-execute: scene_version is still 1.
            self.assertEqual(alice.call_tool("observe", {})["observation"]["scene_version"], 1)

            # 2. Explicit apply commits atomically and returns typed receipt.
            app1 = alice.call_tool(
                "apply",
                {"op_id": "mcp-op-1", "expected_scene_version": 1, "operation": place_op},
            )
            self.assertEqual(app1["receipt"]["committed_scene_version"], 2)
            self.assertEqual(app1["receipt"]["resulting_object_revision"], 1)
            self.assertFalse(app1["receipt"]["replayed"])

            # Idempotent retry replays without modifying state file.
            sha_after_apply = _sha256_file(state_path)
            app1_replay = alice.call_tool(
                "apply",
                {"op_id": "mcp-op-1", "expected_scene_version": 1, "operation": place_op},
            )
            self.assertTrue(app1_replay["receipt"]["replayed"])
            self.assertEqual(_sha256_file(state_path), sha_after_apply)

            # 3. Alice creates a personal_draft; Bob's scoped server cannot see or inspect it.
            alice.call_tool(
                "apply",
                {
                    "op_id": "mcp-op-2",
                    "expected_scene_version": 2,
                    "operation": {
                        "kind": "create_draft",
                        "id": "draft:alice-notes",
                        "label": "Alice Private Bench Idea",
                        "primitive": "plinth",
                        "position": [13.0, 13.0, 0.5],
                        "size": [0.6, 0.6, 0.6],
                        "tint": "#8ECAE6",
                        "audience": ["agent:alice"],
                    },
                },
            )

            alice_svg = alice.call_tool("render", {"format": "svg"})["render"]
            bob_svg = bob.call_tool("render", {"format": "svg"})["render"]
            bob_ascii = bob.call_tool("render", {"format": "ascii"})["render"]
            self.assertIn("draft:alice-notes", alice_svg["visible_object_ids"])
            self.assertNotIn("draft:alice-notes", bob_svg["visible_object_ids"])
            self.assertNotIn("draft:alice-notes", bob_svg["content"])
            self.assertNotIn("Alice Private Bench Idea", bob_ascii["content"])
            self.assertNotIn("<script", bob_svg["content"].lower())
            self.assertIn("&lt;script&gt;Lantern&lt;/script&gt;", bob_svg["content"])
            ET.fromstring(bob_svg["content"])

            # 4. Move then undo via dedicated undo tool; verify typed receipt and reverted position.
            alice.call_tool(
                "apply",
                {
                    "op_id": "mcp-op-3",
                    "expected_scene_version": 3,
                    "operation": {
                        "kind": "move_prop",
                        "id": "prop:desk-lantern",
                        "expected_object_revision": 1,
                        "position": [11.0, 10.0, 1.2],
                    },
                },
            )
            undone = alice.call_tool(
                "undo",
                {"op_id": "mcp-op-4", "target_op_id": "mcp-op-3", "expected_scene_version": 4},
            )
            self.assertEqual(undone["receipt"]["action"], "undo_operation")
            self.assertEqual(undone["receipt"]["committed_scene_version"], 5)
            self.assertEqual(undone["receipt"]["resulting_object_revision"], 3)
            self.assertEqual(
                alice.call_tool("inspect", {"object_id": "prop:desk-lantern"})["object"]["position"],
                [10.0, 10.0, 1.2],
            )

            # Verify durable room state file never persists camera, presence, or render frames.
            saved_raw = state_path.read_text(encoding="utf-8")
            for forbidden in ("camera", "presence", "render_frame"):
                self.assertNotIn(forbidden, saved_raw)

    def test_principal_scoping_refusals_read_only_and_stdio_framing(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            state_path = Path(tmp) / "room.json"
            RoomStore.create(state_path, "quiet-observatory")
            alice = RoomMcpServer(RoomMcpConfig(state_path=state_path, principal="agent:alice"))
            bob = RoomMcpServer(RoomMcpConfig(state_path=state_path, principal="agent:bob"))
            ro_bob = RoomMcpServer(
                RoomMcpConfig(state_path=state_path, principal="agent:bob", read_only=True)
            )

            alice.call_tool(
                "apply",
                {
                    "op_id": "s-op-1",
                    "operation": {
                        "kind": "create_draft",
                        "id": "draft:secret",
                        "label": "Quiet Note",
                        "primitive": "frame",
                        "position": [12.0, 12.0, 0.5],
                        "size": [0.5, 0.5, 0.5],
                        "tint": "#FFB703",
                        "audience": ["agent:alice"],
                    },
                },
            )
            sha_before_refusals = _sha256_file(state_path)

            # Bob cannot spoof principal="agent:alice", inspect Alice's draft, or undo Alice's op.
            for tool_name, arguments, expected_code in (
                ("observe", {"principal": "agent:alice"}, "principal_scope_forbidden"),
                ("observe", {"principal": 42}, "invalid_identifier"),
                ("observe", {"camera": [0, 0, 1]}, "invalid_params"),
                ("inspect", {"object_id": "draft:secret"}, "draft_audience_forbidden"),
                ("inspect", {"object_id": 123}, "invalid_params"),
                ("render", {"format": "html"}, "invalid_params"),
                ("preview", {"op_id": 1, "operation": {}}, "invalid_params"),
                ("preview", {"op_id": "p1", "expected_scene_version": True, "operation": {}}, "invalid_params"),
                ("preview", {"op_id": "p1", "operation": "bad"}, "invalid_params"),
                (
                    "apply",
                    {
                        "op_id": "b-exit",
                        "operation": {
                            "kind": "place_prop",
                            "id": "prop:block",
                            "label": "Block",
                            "primitive": "box",
                            "position": [1.5, 1.5, 0.5],
                            "size": [0.5, 0.5, 0.5],
                            "tint": "#FFFFFF",
                            "copy_permitted": False,
                            "export_scope": "room_only",
                        },
                    },
                    "exit_blocked_refused",
                ),
                ("undo", {"op_id": "b-undo", "target_op_id": "s-op-1"}, "unauthorized_undo"),
                ("undo", {"op_id": "b-undo", "target_op_id": 99}, "invalid_params"),
                ("undo", {"op_id": "b-undo", "target_op_id": "s-op-1", "expected_scene_version": 0}, "invalid_params"),
                ("unknown_tool", {}, "unknown_tool"),
            ):
                resp = bob.handle_request(
                    {
                        "jsonrpc": "2.0",
                        "id": 50,
                        "method": "tools/call",
                        "params": {"name": tool_name, "arguments": arguments},
                    }
                )
                assert resp is not None
                self.assertTrue(resp["result"]["isError"], (tool_name, arguments))
                self.assertEqual(resp["result"]["structuredContent"]["error"]["code"], expected_code)

            # Read-only server hides apply/undo and refuses direct calls.
            ro_names = [t["name"] for t in ro_bob.tool_definitions()]
            self.assertEqual(ro_names, ["observe", "inspect", "render", "preview"])
            for blocked_tool, blocked_args in (
                ("apply", {"op_id": "ro-1", "operation": {"kind": "place_prop"}}),
                ("undo", {"op_id": "ro-2", "target_op_id": "s-op-1"}),
            ):
                with self.assertRaises(RoomError) as ro_err:
                    ro_bob.call_tool(blocked_tool, blocked_args)
                self.assertEqual(ro_err.exception.code, "writes_disabled")

            self.assertEqual(_sha256_file(state_path), sha_before_refusals)

            # Stdio JSON-RPC framing edge cases (notifications, parse error, oversized frame, non-object, bad args).
            oversized = ("{" + " " * (MAX_RPC_LINE_BYTES + 8) + "}\n")
            stdin = io.StringIO(
                "\n"
                '{"jsonrpc":"2.0","id":1,"method":"ping"}\n'
                '{"jsonrpc":"2.0","method":"notifications/initialized"}\n'
                "not-json\n"
                "123\n"
                '{"method":"ping"}\n'
                '{"jsonrpc":"2.0","id":2,"method":"unknown/method"}\n'
                '{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{}}\n'
                '{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"observe","arguments":123}}\n'
                + oversized
            )
            stdout = io.StringIO()
            self.assertEqual(bob.serve_stdio(stdin, stdout), 0)
            lines = [json.loads(line) for line in stdout.getvalue().splitlines()]
            self.assertEqual(len(lines), 8)
            self.assertEqual(lines[0]["result"], {})
            self.assertEqual(lines[1]["error"]["code"], -32700)
            self.assertEqual(lines[2]["error"]["code"], -32600)
            self.assertEqual(lines[3]["error"]["code"], -32600)
            self.assertEqual(lines[4]["error"]["code"], -32601)
            self.assertEqual(lines[5]["error"]["code"], -32602)
            self.assertTrue(lines[6]["result"]["isError"])
            self.assertEqual(lines[6]["result"]["structuredContent"]["error"]["code"], "invalid_params")
            self.assertEqual(lines[7]["error"]["code"], -32600)

            # CLI main() startup validation and stdio invocation.
            missing = Path(tmp) / "missing.json"
            with contextlib.redirect_stderr(io.StringIO()):
                self.assertEqual(main(["--state", str(missing), "--principal", "agent:bob"]), 2)
                self.assertEqual(main(["--state", str(state_path), "--principal", "../bad"]), 2)

            old_stdin, old_stdout = sys.stdin, sys.stdout
            try:
                sys.stdin = io.StringIO('{"jsonrpc":"2.0","id":1,"method":"ping"}\n')
                cap_out = io.StringIO()
                sys.stdout = cap_out
                self.assertEqual(main(["--state", str(state_path), "--principal", "agent:bob", "--read-only"]), 0)
                self.assertEqual(json.loads(cap_out.getvalue())["result"], {})
            finally:
                sys.stdin, sys.stdout = old_stdin, old_stdout


if __name__ == "__main__":  # pragma: no cover
    unittest.main()
