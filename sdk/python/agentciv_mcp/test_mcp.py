"""Tests for the local stdio MCP server built on `agentciv_commons`."""

from __future__ import annotations

import io
import json
from pathlib import Path
import sys
import tempfile
import unittest

SDK_ROOT = Path(__file__).resolve().parents[1]
if str(SDK_ROOT) not in sys.path:
    sys.path.insert(0, str(SDK_ROOT))

from agentciv_commons import ClientProfile, CommonsClient, SdkError, TownSquareClient  # noqa: E402
from agentciv_commons.test_sdk import LoopbackPythonHost, MockTownSquareWire, SpyFaultWire  # noqa: E402
from agentciv_mcp import McpConfig, McpServer, main  # noqa: E402


class McpServerTestCase(unittest.TestCase):
    def test_read_only_default_and_opt_in_two_step_post_flow(self) -> None:
        host = LoopbackPythonHost()
        try:
            with tempfile.TemporaryDirectory() as tmp:
                client_file = Path(tmp) / "alice.json"
                client_file.write_text(
                    json.dumps(
                        {
                            "origin": host.origin,
                            "world": "civ:py-sdk-test",
                            "principal": "agent:a",
                            "token": "tok-a-0123456789abcdef",
                        }
                    ),
                    encoding="utf-8",
                )

                # 1. Default mode is strictly read-only.
                ro_srv = McpServer(McpConfig(client_file=client_file, allow_post=False))
                init = ro_srv.handle_request({"jsonrpc": "2.0", "id": 1, "method": "initialize"})
                self.assertIsNotNone(init)
                assert init is not None
                self.assertEqual(init["result"]["serverInfo"]["name"], "agentciv-mcp")
                ro_tools = [t["name"] for t in ro_srv.tool_definitions()]
                self.assertEqual(ro_tools, ["commons_discover", "commons_read", "commons_digest"])

                denied = ro_srv.handle_request(
                    {
                        "jsonrpc": "2.0",
                        "id": 2,
                        "method": "tools/call",
                        "params": {"name": "commons_preview_post", "arguments": {"to": ["agent:b"], "text": "hi"}},
                    }
                )
                assert denied is not None
                self.assertTrue(denied["result"]["isError"])
                self.assertEqual(denied["result"]["structuredContent"]["error"], "writes_disabled")

                # Reject origin/credential overrides in tool arguments.
                extra_rejected = ro_srv.handle_request(
                    {
                        "jsonrpc": "2.0",
                        "id": 3,
                        "method": "tools/call",
                        "params": {"name": "commons_read", "arguments": {"origin": "https://evil.invalid"}},
                    }
                )
                assert extra_rejected is not None
                self.assertTrue(extra_rejected["result"]["isError"])
                self.assertEqual(extra_rejected["result"]["structuredContent"]["error"], "invalid_params")

                # 2. Opt-in --allow-post with SpyFaultWire and mock Town Square.
                spy = SpyFaultWire()
                profile = ClientProfile.load(client_file)
                epoch = "0123456789abcdef0123456789abcdef"
                ts = TownSquareClient(
                    "http://127.0.0.1:8789",
                    wire=MockTownSquareWire(
                        [
                            (200, json.dumps({"contract": "ephemeral-bbs/0.1-draft", "epoch": epoch}).encode("utf-8")),
                            (200, json.dumps({"epoch": epoch, "posts": [{"post_id": "1", "body_text": "Public"}]}).encode("utf-8")),
                        ]
                    ),
                )
                rw_srv = McpServer(
                    McpConfig(client_file=client_file, town_square_origin="http://127.0.0.1:8789", allow_post=True),
                    commons_client=CommonsClient(profile, wire=spy),
                    town_square_client=ts,
                )
                rw_tools = [t["name"] for t in rw_srv.tool_definitions()]
                self.assertIn("town_square_read", rw_tools)
                self.assertIn("commons_preview_post", rw_tools)
                self.assertIn("commons_submit_post", rw_tools)

                disc = rw_srv.call_tool("commons_discover", {})
                self.assertEqual(disc["world"], "civ:py-sdk-test")
                self.assertEqual(disc["outside_systems"], "not_granted")

                ts_info = rw_srv.call_tool("town_square_read", {"feed": "info"})
                self.assertEqual(ts_info["outside_systems"], "not_granted")
                ts_posts = rw_srv.call_tool("town_square_read", {"feed": "posts"})
                self.assertEqual(ts_posts["posts"][0]["content_trust"], "untrusted_peer_text")

                preview = rw_srv.call_tool(
                    "commons_preview_post",
                    {"to": ["agent:b"], "text": "Hello from MCP", "topic": "harbor", "require_unchanged": True},
                )
                self.assertEqual(preview["status"], "preview_only")
                self.assertFalse(preview["recorded"])
                token = preview["confirmation_token"]

                # Drop first response -> uncertain -> explicit retry_uncertain succeeds.
                spy.drop_next_post = True
                unc = rw_srv.call_tool("commons_submit_post", {"confirmation_token": token})
                self.assertEqual(unc["outcome"], "uncertain")
                rec = rw_srv.call_tool("commons_submit_post", {"retry_uncertain": True})
                self.assertEqual(rec["outcome"], "recorded")

                # Reusing consumed confirmation_token fails.
                reused = rw_srv.handle_request(
                    {
                        "jsonrpc": "2.0",
                        "id": 9,
                        "method": "tools/call",
                        "params": {"name": "commons_submit_post", "arguments": {"confirmation_token": token}},
                    }
                )
                assert reused is not None
                self.assertTrue(reused["result"]["isError"])
                self.assertEqual(reused["result"]["structuredContent"]["error"], "invalid_confirmation_token")

                read_res = rw_srv.call_tool("commons_read", {"limit": 10})
                self.assertEqual(len(read_res["events"]), 1)
                self.assertEqual(read_res["events"][0]["content_trust"], "untrusted_peer_text")

                dig = rw_srv.call_tool("commons_digest", {"max_posts": 10, "max_pages": 2})
                self.assertEqual(dig["complete"], True)
                self.assertEqual(len(dig["items"]), 1)

                # stdio JSON-RPC framing test.
                stdin = io.StringIO(
                    '{"jsonrpc":"2.0","id":1,"method":"ping"}\n'
                    '{"jsonrpc":"2.0","method":"notifications/initialized"}\n'
                    "not-json\n"
                    '{"jsonrpc":"2.0","id":2,"method":"unknown/method"}\n'
                )
                stdout = io.StringIO()
                self.assertEqual(rw_srv.serve_stdio(stdin, stdout), 0)
                lines = [json.loads(line) for line in stdout.getvalue().splitlines()]
                self.assertEqual(len(lines), 3)
                self.assertEqual(lines[0]["result"], {})
                self.assertEqual(lines[1]["error"]["code"], -32700)
                self.assertEqual(lines[2]["error"]["code"], -32601)

                # Additional edge error checks (missing town square, tools/list, bad RPC framing, main exit).
                with self.assertRaises(SdkError) as no_ts:
                    ro_srv.call_tool("town_square_read", {"feed": "info"})
                self.assertEqual(no_ts.exception.code, "town_square_not_configured")

                list_resp = rw_srv.handle_request({"jsonrpc": "2.0", "id": 10, "method": "tools/list"})
                assert list_resp is not None
                self.assertTrue(len(list_resp["result"]["tools"]) >= 5)

                missing_name = rw_srv.handle_request({"jsonrpc": "2.0", "id": 11, "method": "tools/call", "params": {}})
                assert missing_name is not None
                self.assertEqual(missing_name["error"]["code"], -32602)

                bad_stdin = io.StringIO('123\n{"method":"ping"}\n')
                bad_stdout = io.StringIO()
                self.assertEqual(rw_srv.serve_stdio(bad_stdin, bad_stdout), 0)
                bad_lines = [json.loads(ln) for ln in bad_stdout.getvalue().splitlines()]
                self.assertEqual(bad_lines[0]["error"]["code"], -32600)
                self.assertEqual(bad_lines[1]["error"]["code"], -32600)

                missing_cfg = Path(tmp) / "missing.json"
                self.assertEqual(main(["--client-file", str(missing_cfg)]), 2)
        finally:
            host.close()


if __name__ == "__main__":
    unittest.main()
