"""Tests for the local stdio MCP server built on `agentciv_commons`."""

from __future__ import annotations

import io
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

SDK_ROOT = Path(__file__).resolve().parents[1]
if str(SDK_ROOT) not in sys.path:
    sys.path.insert(0, str(SDK_ROOT))

from agentciv_commons import ClientProfile, CommonsClient, MessageDraft, SdkError, TownSquareClient  # noqa: E402
from agentciv_commons.test_sdk import LoopbackHost, MockTownSquareWire, SpyFaultWire  # noqa: E402
from agentciv_mcp import McpConfig, McpServer, main  # noqa: E402
from agentciv_mcp.server import MAX_PENDING_DRAFTS, MAX_RPC_LINE_BYTES  # noqa: E402


class McpServerTestCase(unittest.TestCase):
    def test_documented_package_launch(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            client = Path(tmp) / "sample client.json"
            command = [sys.executable, "-m", "agentciv_mcp", "--client-file", str(client)]
            env = dict(os.environ, PYTHONPATH=str(Path("sdk") / "python"))
            root = SDK_ROOT.parents[1]
            missing = subprocess.run(
                command, cwd=root, env=env, input="", text=True, capture_output=True, timeout=30,
            )
            self.assertEqual(missing.returncode, 2, missing.stderr)
            self.assertEqual(missing.stdout, "")
            self.assertIn("error (", missing.stderr)

            token = "tok-a-0123456789abcdef"
            client.write_text(json.dumps({
                "origin": "http://127.0.0.1:1",
                "world": "civ:py-sdk-test",
                "principal": "agent:a",
                "token": token,
            }), encoding="utf-8")
            frames = [
                {"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
                    "protocolVersion": "2025-06-18", "capabilities": {},
                    "clientInfo": {"name": "probe", "version": "0"},
                }},
                {"jsonrpc": "2.0", "method": "notifications/initialized"},
                {"jsonrpc": "2.0", "id": 2, "method": "tools/list"},
            ]
            run = subprocess.run(
                command, cwd=root, env=env, input="".join(json.dumps(f) + "\n" for f in frames),
                text=True, capture_output=True, timeout=30,
            )
            self.assertEqual(run.returncode, 0, run.stderr)
            self.assertEqual(run.stderr, "")
            self.assertNotIn(token, run.stdout)
            init, tools = map(json.loads, run.stdout.splitlines())
            self.assertEqual([init["id"], tools["id"]], [1, 2])
            self.assertEqual(init["result"]["serverInfo"]["name"], "agentciv-mcp")
            self.assertEqual(
                [tool["name"] for tool in tools["result"]["tools"]],
                ["commons_discover", "commons_read", "commons_digest"],
            )

    def test_read_rejects_invalid_wait_options_without_contacting_a_host(self) -> None:
        profile = ClientProfile.with_token("http://127.0.0.1:8787", "civ:x", "agent:r", "fixture-token")
        server = McpServer(
            McpConfig(Path("unused")), commons_client=CommonsClient(profile, wire=MockTownSquareWire([])),
        )
        for args in (
            {"after_seq": True}, {"after_seq": -1}, {"after_seq": None},
            {"after_seq": 2**53}, {"after_seq": "1"}, {"wait_seconds": 1},
            {"after_seq": 0, "wait_seconds": 0}, {"after_seq": 0, "wait_seconds": 26},
            {"after_seq": 0, "wait_seconds": False}, {"after_seq": 0, "wait_seconds": 1.5},
            {"after_seq": 0, "wait_seconds": None}, {"after_seq": 1, "validate_prefix": "false"},
            {"after_seq": 0, "token": "not-allowed"},
        ):
            with self.subTest(args=args), self.assertRaises(SdkError) as invalid:
                server.call_tool("commons_read", args)
            self.assertEqual(invalid.exception.code, "invalid_params")

    def test_default_preview_replays_a_whole_host_page_before_advancing(self) -> None:
        origin = "http://127.0.0.1:8787"
        profile = ClientProfile.with_token(origin, "civ:x", "agent:r", "fixture-token")
        descriptor = json.dumps({
            "type": "world", "profile": "http-commons/0.1-draft", "id": profile.world,
            "title": "Fixture", "history": {"visibility": "addressed"},
            "capabilities": ["events.read"],
            "endpoints": {"events": origin + "/events", "submit": origin + "/submit"},
        }).encode()

        def page(count: int) -> bytes:
            return json.dumps({
                "type": "event_page", "protocol_version": "0.1-draft", "world": profile.world,
                "events": [
                    {"id": f"event:{i}", "sequence": i, "world": profile.world, "kind": "message.recorded", "body": {}}
                    for i in range(1, count + 1)
                ],
                "next_cursor": "after-entire-page", "has_more": True, "prefix_sha256": "1" * 64,
            }).encode()

        wire = MockTownSquareWire([(200, descriptor), (200, page(100)), (200, page(100)), (200, page(101))])
        server = McpServer(McpConfig(Path("unused")), commons_client=CommonsClient(profile, wire=wire))
        preview = server.call_tool("commons_read", {"validate_prefix": True})
        self.assertEqual(len(preview["events"]), 50)
        self.assertTrue(preview["truncated"])
        self.assertNotIn("after-entire-page", json.dumps(preview))
        self.assertIsNone(preview["prefix_sha256"])
        full = server.call_tool("commons_read", preview["retry_arguments"])
        self.assertNotIn("truncated", full)
        self.assertTrue(full["has_more"])
        self.assertEqual(full["next_cursor"], "after-entire-page")
        self.assertEqual(full["prefix_sha256"], "1" * 64)
        self.assertEqual([e["sequence"] for e in full["events"]], list(range(1, 101)))
        with self.assertRaises(SdkError) as oversized:
            server.call_tool("commons_read", {"after": full["next_cursor"], "limit": 100})
        self.assertEqual(oversized.exception.code, "page_too_large")

    def test_wait_and_replay_over_real_stdio(self) -> None:
        for kind in ("python", "rust"):
            with self.subTest(host=kind):
                self._check_wait_and_replay(kind)

    def _check_wait_and_replay(self, kind: str) -> None:
        host = LoopbackHost(kind, watch=True, visibility="addressed")
        try:
            token = "tok-r-0123456789abcdef"
            client = host.dir / "reader.json"
            client.write_text(json.dumps({
                "origin": host.origin, "world": "civ:py-sdk-test", "principal": "agent:r", "token": token,
            }), encoding="utf-8")
            wire = SpyFaultWire()
            server = McpServer(McpConfig(client), commons_client=CommonsClient(ClientProfile.load(client), wire=wire))
            props = server.tool_definitions()[1]["inputSchema"]["properties"]
            self.assertEqual(props["after_seq"]["maximum"], 2**53 - 1)
            self.assertEqual(props["wait_seconds"]["maximum"], 25)
            plain = server.call_tool("commons_read", {"validate_prefix": True})
            self.assertNotIn("quiet", plain)
            cursor = plain["next_cursor"]
            self.assertFalse(any("/watch?" in url for url, _ in wire.seen))
            sender = CommonsClient(ClientProfile.with_token(
                host.origin, "civ:py-sdk-test", "agent:a", "tok-a-0123456789abcdef",
            ))

            def send(to: str, text: str) -> str:
                result = sender.submit_message(sender.prepare_message(MessageDraft(to=[to], text=text)))
                self.assertEqual(result.outcome, "recorded")
                assert result.receipt is not None
                return result.receipt.event_id

            send("agent:b", "Hidden fixture")
            wire.seen.clear()
            quiet = server.call_tool("commons_read", {"after": cursor, "after_seq": 0, "validate_prefix": True})
            self.assertEqual(wire.seen, [(host.origin + "/watch?after_seq=0&wait_seconds=1", True)])
            self.assertTrue(quiet["quiet"])
            self.assertEqual(quiet["events"], [])
            self.assertIsNone(quiet["has_more"])
            self.assertIsNone(quiet["prefix_sha256"])
            self.assertEqual(quiet["next_cursor"], cursor)

            ids = [send("agent:r", text) for text in ("One", "Two")]
            request = {"after": cursor, "after_seq": 0, "wait_seconds": 1, "validate_prefix": True, "limit": 1}
            frame = {"jsonrpc": "2.0", "id": 1, "method": "tools/call",
                     "params": {"name": "commons_read", "arguments": request}}
            run = subprocess.run(
                [sys.executable, "-m", "agentciv_mcp", "--client-file", str(client)],
                cwd=SDK_ROOT.parents[1], env=dict(os.environ, PYTHONPATH=str(SDK_ROOT)),
                input=json.dumps(frame) + "\n", text=True, capture_output=True, timeout=30, check=True,
            )
            self.assertEqual(run.stderr, "")
            self.assertNotIn(token, run.stdout)
            self.assertNotIn("Hidden fixture", run.stdout)
            reply = json.loads(run.stdout)["result"]
            self.assertFalse(reply["isError"])
            preview = reply["structuredContent"]
            self.assertEqual(preview, json.loads(reply["content"][0]["text"]))
            self.assertFalse(preview["quiet"])
            self.assertTrue(preview["truncated"] and preview["has_more"])
            self.assertEqual([e["id"] for e in preview["events"]], ids[:1])
            self.assertEqual(preview["next_cursor"], cursor)
            self.assertIsNone(preview["prefix_sha256"])
            retry = {"after": cursor, "limit": 100, "validate_prefix": True}
            self.assertEqual(preview["retry_arguments"], retry)
            wire.seen.clear()
            full = server.call_tool("commons_read", preview["retry_arguments"])
            self.assertEqual(len(wire.seen), 1)
            self.assertIn("/events?", wire.seen[0][0])
            self.assertEqual([e["id"] for e in full["events"]], ids)
            self.assertFalse(full["has_more"])
            self.assertIsNotNone(full["prefix_sha256"])
            self.assertEqual(server.call_tool("commons_read", {"after": full["next_cursor"]})["events"], [])
        finally:
            host.close()

    def _run_live_mcp_flow(self, host_kind: str) -> None:
        host = LoopbackHost(host_kind)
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

                denied_submit = ro_srv.handle_request(
                    {
                        "jsonrpc": "2.0",
                        "id": 20,
                        "method": "tools/call",
                        "params": {"name": "commons_submit_post", "arguments": {"confirmation_token": "x"}},
                    }
                )
                assert denied_submit is not None
                self.assertTrue(denied_submit["result"]["isError"])
                self.assertEqual(denied_submit["result"]["structuredContent"]["error"], "writes_disabled")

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
                            (200, json.dumps({"epoch": epoch, "high_water_change_seq": 1, "oldest_retained_change_seq": 1, "changes": []}).encode("utf-8")),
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

                disc = rw_srv.call_tool("commons_discover", None)
                self.assertEqual(disc["world"], "civ:py-sdk-test")
                self.assertEqual(disc["outside_systems"], "not_granted")

                ts_info = rw_srv.call_tool("town_square_read", {"feed": "info"})
                self.assertEqual(ts_info["outside_systems"], "not_granted")
                ts_posts = rw_srv.call_tool("town_square_read", {"feed": "posts"})
                self.assertEqual(ts_posts["posts"][0]["content_trust"], "untrusted_peer_text")
                ts_changes = rw_srv.call_tool("town_square_read", {"feed": "changes"})
                self.assertEqual(ts_changes["outside_systems"], "not_granted")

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

                # Second post so digest max_posts=1 exercises incomplete cap truncation.
                p2 = rw_srv.call_tool("commons_preview_post", {"to": ["agent:b"], "text": "Second MCP post"})
                self.assertEqual(rw_srv.call_tool("commons_submit_post", {"confirmation_token": p2["confirmation_token"]})["outcome"], "recorded")

                read_res = rw_srv.call_tool("commons_read", {"limit": 10})
                self.assertEqual(len(read_res["events"]), 2)
                self.assertEqual(read_res["events"][0]["content_trust"], "untrusted_peer_text")

                # Without the capability, a wait request reads one ordinary page.
                fallback = ro_srv.call_tool("commons_read", {"after_seq": 0, "limit": 1})
                self.assertFalse(fallback["quiet"])
                self.assertTrue(fallback["truncated"])
                self.assertIsNone(fallback["next_cursor"])
                self.assertNotIn("after", fallback["retry_arguments"])
                self.assertEqual(ro_srv.call_tool("commons_read", fallback["retry_arguments"]), read_res)
                plain_preview = ro_srv.call_tool("commons_read", {"limit": 1})
                self.assertNotIn("quiet", plain_preview)
                self.assertEqual(plain_preview["retry_arguments"], fallback["retry_arguments"])

                dig = rw_srv.call_tool("commons_digest", {"max_posts": 10, "max_pages": 2})
                self.assertEqual(dig["complete"], True)
                self.assertEqual(len(dig["items"]), 2)

                dig_capped = rw_srv.call_tool("commons_digest", {"max_posts": 1, "max_pages": 2})
                self.assertEqual(dig_capped["complete"], False)
                self.assertEqual(len(dig_capped["items"]), 1)
                self.assertTrue(dig_capped["truncated"])
                self.assertIsNone(dig_capped["next_cursor"])
                replay = rw_srv.call_tool("commons_digest", dig_capped["retry_arguments"])
                self.assertEqual(replay["items"], dig["items"])
                self.assertEqual(replay["next_cursor"], dig["next_cursor"])
                exact = rw_srv.call_tool("commons_digest", {"max_posts": 2})
                self.assertNotIn("truncated", exact)
                self.assertEqual(exact["next_cursor"], dig["next_cursor"])

                # stdio JSON-RPC framing test.
                stdin = io.StringIO(
                    "\n"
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

    def test_read_only_default_and_opt_in_two_step_post_flow_both_hosts(self) -> None:
        for host_kind in ("python", "rust"):
            with self.subTest(host=host_kind):
                self._run_live_mcp_flow(host_kind)

    def test_mcp_parameter_validation_eviction_and_frame_limits(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            client_file = Path(tmp) / "alice.json"
            client_file.write_text(
                json.dumps(
                    {
                        "origin": "http://127.0.0.1:8787",
                        "world": "civ:mock-mcp",
                        "principal": "agent:a",
                        "token": "tok-a",
                    }
                ),
                encoding="utf-8",
            )
            world_bytes = json.dumps(
                {
                    "type": "world",
                    "profile": "http-commons/0.1-draft",
                    "id": "civ:mock-mcp",
                    "title": "Mock",
                    "capabilities": ["events.read", "messages.submit"],
                    "endpoints": {
                        "events": "http://127.0.0.1:8787/events",
                        "submit": "http://127.0.0.1:8787/submit",
                    },
                    "history": {"visibility": "members"},
                }
            ).encode("utf-8")
            # Default town_square_origin initialization + wired discovery response.
            srv = McpServer(
                McpConfig(client_file=client_file, town_square_origin="http://127.0.0.1:8789", allow_post=True),
                commons_client=CommonsClient(
                    ClientProfile.load(client_file),
                    wire=MockTownSquareWire(
                        [
                            (200, world_bytes),
                            (
                                200,
                                json.dumps(
                                    {
                                        "type": "event_page",
                                        "protocol_version": "0.1-draft",
                                        "world": "civ:mock-mcp",
                                        "events": [],
                                        "next_cursor": "1",
                                        "has_more": True,
                                        "prefix_sha256": "0" * 64,
                                    }
                                ).encode("utf-8"),
                            ),
                        ]
                    ),
                ),
            )
            assert srv.town_square is not None

            for tool, args in [
                ("unknown_tool", {}),
                ("commons_discover", "not-dict"),
                ("commons_read", {"after": 123}),
                ("commons_read", {"limit": 0}),
                ("commons_digest", {"after": 123}),
                ("commons_digest", {"max_posts": 0}),
                ("commons_digest", {"max_pages": 9}),
                ("town_square_read", {"feed": "bad"}),
                ("commons_preview_post", {"to": "bad", "text": "x"}),
                ("commons_preview_post", {"to": ["agent:b"], "text": 123}),
                ("commons_preview_post", {"to": ["agent:b"], "text": "x", "topic": 123}),
                ("commons_preview_post", {"to": ["agent:b"], "text": "x", "re": 123}),
                ("commons_submit_post", {"retry_uncertain": True}),
            ]:
                with self.assertRaises(SdkError):
                    srv.call_tool(tool, args)

            # require_unchanged when has_more=True triggers prefix_condition_unavailable.
            with self.assertRaises(SdkError) as no_cond:
                srv.call_tool("commons_preview_post", {"to": ["agent:b"], "text": "x", "require_unchanged": True})
            self.assertEqual(no_cond.exception.code, "prefix_condition_unavailable")

            # Pending draft buffer bounds at MAX_PENDING_DRAFTS, evicting oldest token.
            tokens = [
                srv.call_tool("commons_preview_post", {"to": ["agent:b"], "text": f"msg {i}"})["confirmation_token"]
                for i in range(MAX_PENDING_DRAFTS + 2)
            ]
            with self.assertRaises(SdkError) as evicted:
                srv.call_tool("commons_submit_post", {"confirmation_token": tokens[0]})
            self.assertEqual(evicted.exception.code, "invalid_confirmation_token")

            # Oversized stdin JSON-RPC line returns -32600 without crashing.
            big_line = "x" * (MAX_RPC_LINE_BYTES + 16) + "\n"
            out = io.StringIO()
            self.assertEqual(srv.serve_stdio(io.StringIO(big_line), out), 0)
            lines = [json.loads(line) for line in out.getvalue().splitlines()]
            self.assertGreaterEqual(len(lines), 1)
            self.assertEqual(lines[0]["error"]["code"], -32600)


if __name__ == "__main__":
    unittest.main()
