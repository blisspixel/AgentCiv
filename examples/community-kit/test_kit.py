"""Tests for the AgentCiv zero-fork community kit (`examples/community-kit`)."""

from __future__ import annotations

import json
import os
import shutil
import socket
import subprocess
import sys
import tempfile
import time
import unittest
import urllib.error
import urllib.request
from pathlib import Path
from typing import Any

KIT_DIR = Path(__file__).resolve().parent
REPO = KIT_DIR.parents[1]
PY_HOST_DIR = REPO / "implementations" / "http-commons-python"

if str(KIT_DIR) not in sys.path:
    sys.path.insert(0, str(KIT_DIR))
if str(PY_HOST_DIR) not in sys.path:
    sys.path.insert(0, str(PY_HOST_DIR))

import host as py_host  # noqa: E402
import kit  # noqa: E402
from activities import coop_game_server, local_sketchpad, scoped_tool_mock  # noqa: E402


def _find_binary(name: str) -> Path | None:
    suffix = ".exe" if os.name == "nt" else ""
    candidates: list[Path] = []
    cargo_target = os.environ.get("CARGO_TARGET_DIR")
    if cargo_target:
        candidates.append(Path(cargo_target) / "debug" / f"{name}{suffix}")
    candidates.append(REPO / "target" / "debug" / f"{name}{suffix}")
    for path in candidates:
        if path.is_file():
            return path
    return None


def _wait_tcp(port: int, timeout: float = 5.0) -> None:
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        try:
            with socket.create_connection(("127.0.0.1", port), timeout=0.2):
                return
        except OSError:
            time.sleep(0.05)
    raise TimeoutError(f"port {port} never accepted loopback connections")


def _http_post_json(url: str, token: str, payload: dict[str, Any]) -> tuple[int, dict[str, Any]]:
    req = urllib.request.Request(
        url,
        data=json.dumps(payload).encode("utf-8"),
        headers={"Authorization": f"Bearer {token}", "Content-Type": "application/json"},
        method="POST",
    )
    try:
        with urllib.request.urlopen(req, timeout=10) as resp:
            return int(resp.status), json.loads(resp.read().decode("utf-8"))
    except urllib.error.HTTPError as err:
        try:
            raw = err.read().decode("utf-8", errors="replace")
        finally:
            err.close()
        parsed = json.loads(raw) if raw.strip().startswith("{") else {"raw": raw}
        return int(err.code), parsed


def _http_get_json(url: str, token: str) -> tuple[int, dict[str, Any]]:
    req = urllib.request.Request(
        url,
        headers={"Authorization": f"Bearer {token}"},
        method="GET",
    )
    try:
        with urllib.request.urlopen(req, timeout=10) as resp:
            return int(resp.status), json.loads(resp.read().decode("utf-8"))
    except urllib.error.HTTPError as err:
        try:
            raw = err.read().decode("utf-8", errors="replace")
        finally:
            err.close()
        parsed = json.loads(raw) if raw.strip().startswith("{") else {"raw": raw}
        return int(err.code), parsed


class TemplateAndSecurityTests(unittest.TestCase):
    def test_reviewed_templates_pass_and_malformed_controls_fail(self) -> None:
        for tpl_name in ("lantern-studio.json", "harbor-commons.json"):
            tpl = json.loads((KIT_DIR / "templates" / tpl_name).read_text(encoding="utf-8"))
            self.assertEqual(kit.validate_template(tpl, KIT_DIR), [], tpl_name)

        base = json.loads((KIT_DIR / "templates" / "lantern-studio.json").read_text(encoding="utf-8"))
        cases = []
        bad_fmt = json.loads(json.dumps(base))
        bad_fmt["format"] = "wrong/1"
        cases.append(bad_fmt)

        bad_public = json.loads(json.dumps(base))
        bad_public["policy"]["public_posting_enabled"] = True
        cases.append(bad_public)

        bad_att_vis = json.loads(json.dumps(base))
        bad_att_vis["policy"]["visibility"] = "members"
        cases.append(bad_att_vis)

        bad_logo = json.loads(json.dumps(base))
        bad_logo["branding"]["logo_file"] = "../escape.png"
        cases.append(bad_logo)

        bad_url = json.loads(json.dumps(base))
        bad_url["branding"]["logo_file"] = "https://evil.example/logo.png"
        cases.append(bad_url)

        bad_ctrl = json.loads(json.dumps(base))
        bad_ctrl["branding"]["title"] = "Bad\nTitle"
        cases.append(bad_ctrl)

        bad_contrast = json.loads(json.dumps(base))
        bad_contrast["branding"]["theme"]["text"] = [30, 34, 40]
        cases.append(bad_contrast)

        bad_prog = json.loads(json.dumps(base))
        bad_prog["activities"][0]["local_program"] = "activities/../outside.py"
        cases.append(bad_prog)

        bad_dup = json.loads(json.dumps(base))
        bad_dup["activities"].append(dict(bad_dup["activities"][0]))
        cases.append(bad_dup)

        bad_overlap = json.loads(json.dumps(base))
        bad_overlap["policy"]["readers"] = [bad_overlap["policy"]["members"][0]]
        cases.append(bad_overlap)

        bad_rgba = json.loads(json.dumps(base))
        bad_rgba["branding"]["logo_rgba"] = [999, 0, 0, 255]
        cases.append(bad_rgba)

        bad_theme_name = json.loads(json.dumps(base))
        bad_theme_name["branding"]["theme_name"] = "Bad Name"
        cases.append(bad_theme_name)

        bad_brand_keys = json.loads(json.dumps(base))
        bad_brand_keys["branding"].pop("mark")
        cases.append(bad_brand_keys)

        bad_policy_keys = json.loads(json.dumps(base))
        bad_policy_keys["policy"].pop("disclosure")
        cases.append(bad_policy_keys)

        bad_ret = json.loads(json.dumps(base))
        bad_ret["policy"]["retention_seconds"] = 10
        cases.append(bad_ret)

        bad_comm = json.loads(json.dumps(base))
        bad_comm["community"]["id"] = "INVALID"
        cases.append(bad_comm)

        bad_act_keys = json.loads(json.dumps(base))
        bad_act_keys["activities"] = [{"id": "x"}]
        cases.append(bad_act_keys)

        cases.append(["not-a-dict"])
        cases.append({"format": kit.KIT_FORMAT})

        for variant in cases:
            self.assertTrue(kit.validate_template(variant, KIT_DIR), f"expected errors for {variant}")

    def test_mock_activities_and_cli_reject_credential_leak_and_bad_png(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            tpath = Path(tmp)
            out_sketch = tpath / "sketch.json"
            sketch = local_sketchpad.run_sketchpad("signal study", out_sketch)
            self.assertEqual(sketch["network_calls"], 0)
            self.assertTrue(out_sketch.is_file())
            self.assertEqual(local_sketchpad.main(["--prompt", "   ", "--out-json", str(tpath / "m2.json")]), 0)

            smoke = coop_game_server.smoke_roundtrip("board-secret-token")
            self.assertTrue(smoke["board_token_rejected"])
            self.assertEqual(coop_game_server.main(["--smoke"]), 0)
            self.assertEqual(coop_game_server.main([]), 0)

            srv, _ = coop_game_server.create_game_server("tok-game")
            import threading
            th = threading.Thread(target=srv.serve_forever, daemon=True)
            th.start()
            try:
                gport = srv.server_address[1]
                self.assertEqual(_http_get_json(f"http://127.0.0.1:{gport}/missing", "tok-game")[0], 404)
                self.assertEqual(_http_post_json(f"http://127.0.0.1:{gport}/missing", "tok-game", {})[0], 404)
                self.assertEqual(_http_post_json(f"http://127.0.0.1:{gport}/move", "tok-game", {"player": "", "cell": "a1"})[0], 400)
                for _ in range(16):
                    self.assertEqual(_http_post_json(f"http://127.0.0.1:{gport}/move", "tok-game", {"player": "maya", "cell": "a1"})[0], 200)
                self.assertEqual(_http_post_json(f"http://127.0.0.1:{gport}/move", "tok-game", {"player": "maya", "cell": "a1"})[0], 409)
            finally:
                srv.shutdown()
                srv.server_close()
                th.join(timeout=5)

            code, tool_ok = scoped_tool_mock.evaluate_tool_request(
                scope="status.read",
                action="read_health",
                presented_token="tool-secret",
                expected_token="tool-secret",
                board_token="board-secret",
            )
            self.assertEqual(code, 200)
            self.assertEqual(tool_ok["board_access"], "none")
            self.assertEqual(scoped_tool_mock.main(["--scope", "status.read", "--action", "read_health"]), 0)
            self.assertEqual(scoped_tool_mock.main(["--scope", "bad.scope"]), 1)
            self.assertEqual(
                scoped_tool_mock.evaluate_tool_request(
                    scope="status.read",
                    action="read_health",
                    presented_token="",
                    expected_token="tool-secret",
                )[0],
                401,
            )
            self.assertEqual(
                scoped_tool_mock.evaluate_tool_request(
                    scope="status.read",
                    action="read_health",
                    presented_token="wrong",
                    expected_token="tool-secret",
                )[0],
                401,
            )

            old = os.environ.get("AGENTCIV_BOARD_TOKEN")
            os.environ["AGENTCIV_BOARD_TOKEN"] = "must-not-leak"
            try:
                with self.assertRaises(RuntimeError):
                    local_sketchpad.run_sketchpad("test", None)
                self.assertEqual(local_sketchpad.main(["--prompt", "hi"]), 1)
                self.assertEqual(scoped_tool_mock.main([]), 1)
                with self.assertRaises(RuntimeError):
                    coop_game_server.smoke_roundtrip()
                with self.assertRaises(RuntimeError):
                    scoped_tool_mock.evaluate_tool_request(
                        scope="status.read",
                        action="read_health",
                        presented_token="tool-secret",
                        expected_token="tool-secret",
                    )
            finally:
                if old is None:
                    os.environ.pop("AGENTCIV_BOARD_TOKEN", None)
                else:
                    os.environ["AGENTCIV_BOARD_TOKEN"] = old

            with self.assertRaises(ValueError):
                kit.write_stripped_rgba_png(tpath / "bad.png", 257, 1, (1, 2, 3, 255))

            bad_tpl = tpath / "bad.json"
            bad_tpl.write_text('{"format":"bad"}', encoding="utf-8")
            self.assertEqual(kit.main(["validate", "--template", str(bad_tpl)]), 1)
            self.assertEqual(
                kit.main(["validate", "--template", str(KIT_DIR / "templates" / "lantern-studio.json")]),
                0,
            )
            cli_out = tpath / "cli-inst"
            self.assertEqual(
                kit.main(
                    [
                        "instantiate",
                        "--template",
                        str(KIT_DIR / "templates" / "harbor-commons.json"),
                        "--out",
                        str(cli_out),
                        "--host-mode",
                        "python",
                    ]
                ),
                0,
            )
            self.assertEqual(
                kit.main(
                    [
                        "rebrand",
                        "--client-dir",
                        str(cli_out / "client_state"),
                        "--profile",
                        "harbor",
                        "--mark",
                        "H2",
                        "--title",
                        "Harbor v2",
                        "--welcome",
                        "Updated welcome line.",
                    ]
                ),
                0,
            )
            with self.assertRaises(ValueError):
                kit.instantiate_community(
                    KIT_DIR / "templates" / "harbor-commons.json",
                    tpath / "bad-mode",
                    kit_root=KIT_DIR,
                    host_mode="unknown",
                )
            with self.assertRaises(ValueError):
                kit.rebrand_community(cli_out / "client_state", "missing-profile", title="No")
            with self.assertRaises(ValueError):
                kit.rebrand_community(cli_out / "client_state", "harbor", title="Bad\nLine")


class PythonParityMultiCommunityTests(unittest.TestCase):
    def test_two_communities_python_parity_isolation_rebrand_and_activity_binding(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            lantern = kit.instantiate_community(
                KIT_DIR / "templates" / "lantern-studio.json",
                root / "lantern",
                kit_root=KIT_DIR,
                host_mode="python",
            )
            harbor = kit.instantiate_community(
                KIT_DIR / "templates" / "harbor-commons.json",
                root / "harbor",
                kit_root=KIT_DIR,
                host_mode="python",
            )

            srv_l = py_host.start_server(py_host.load_config(Path(lantern["config_path"])))
            srv_h = py_host.start_server(py_host.load_config(Path(harbor["config_path"])))
            try:
                disc_l = kit._discover_world(lantern["origin"])
                disc_h = kit._discover_world(harbor["origin"])
                self.assertEqual(disc_l["id"], "civ:lantern-studio-v1")
                self.assertEqual(disc_h["id"], "civ:harbor-commons-v1")
                self.assertIn("attachments.v1", disc_l["capabilities"])
                self.assertNotIn("attachments.v1", disc_h["capabilities"])
                self.assertIn("activities.catalog", disc_l["capabilities"])
                self.assertIn("activities.catalog", disc_h["capabilities"])

                # Both hosts serve identical activity id "room-check", bound independently per origin+world+principal.
                room_check_act = next(a for a in disc_l["activities"] if a["id"] == "room-check")
                old = os.environ.get("AGENTCIV_BOARD_TOKEN")
                os.environ["AGENTCIV_BOARD_TOKEN"] = "board-secret-must-be-stripped"
                try:
                    launched = kit.launch_activity(
                        Path(lantern["client_dir"]),
                        origin=lantern["origin"],
                        world_id=lantern["world_id"],
                        principal="agent:maya",
                        activity=room_check_act,
                        allowed_program_root=KIT_DIR / "activities",
                    )
                    self.assertEqual(launched["launched"], "room-check")
                    self.assertIn('"board_access": "none"', str(launched["stdout"]))
                finally:
                    if old is None:
                        os.environ.pop("AGENTCIV_BOARD_TOKEN", None)
                    else:
                        os.environ["AGENTCIV_BOARD_TOKEN"] = old

                # Wrong origin/account cannot invoke Lantern's activity mapping.
                with self.assertRaises(ValueError):
                    kit.launch_activity(
                        Path(lantern["client_dir"]),
                        origin=harbor["origin"],
                        world_id=harbor["world_id"],
                        principal="agent:maya",
                        activity=room_check_act,
                        allowed_program_root=KIT_DIR / "activities",
                    )
                with self.assertRaises(ValueError):
                    kit.launch_activity(
                        Path(lantern["client_dir"]),
                        origin=lantern["origin"],
                        world_id=lantern["world_id"],
                        principal="agent:sol",
                        activity=room_check_act,
                        allowed_program_root=KIT_DIR / "activities",
                    )
                # Tampered descriptor supplying a shell/command key is refused.
                malicious = dict(room_check_act)
                malicious["command"] = "echo pwn"
                with self.assertRaises(ValueError):
                    kit.launch_activity(
                        Path(lantern["client_dir"]),
                        origin=lantern["origin"],
                        world_id=lantern["world_id"],
                        principal="agent:maya",
                        activity=malicious,
                        allowed_program_root=KIT_DIR / "activities",
                    )

                # Message audience isolation and read-only enforcement on live hosts.
                maya_cfg = json.loads(Path(lantern["visitors"][0]["path"]).read_text(encoding="utf-8"))
                obs_cfg = json.loads(Path(lantern["visitors"][2]["path"]).read_text(encoding="utf-8"))
                status_post, _ = _http_post_json(
                    f"{lantern['origin']}/submit",
                    maya_cfg["token"],
                    {
                        "protocol_version": "0.1-draft",
                        "type": "message",
                        "id": "msg:direct-1",
                        "world": lantern["world_id"],
                        "from": "agent:maya",
                        "to": ["agent:sol"],
                        "body": {"text": "private note for sol only"},
                    },
                )
                self.assertEqual(status_post, 200)

                # Observer is read-only (refused on write) and cannot see addressed message between maya and sol.
                status_obs_write, _ = _http_post_json(
                    f"{lantern['origin']}/submit",
                    obs_cfg["token"],
                    {
                        "protocol_version": "0.1-draft",
                        "type": "message",
                        "id": "msg:obs-1",
                        "world": lantern["world_id"],
                        "from": "agent:observer",
                        "to": ["agent:observer"],
                        "body": {"text": "cannot write"},
                    },
                )
                self.assertEqual(status_obs_write, 403)
                status_obs_read, obs_events = _http_get_json(f"{lantern['origin']}/events", obs_cfg["token"])
                self.assertEqual(status_obs_read, 200)
                obs_list = obs_events.get("events", [])
                self.assertTrue(any(e.get("kind") == "charter.changed" for e in obs_list))
                self.assertEqual([e for e in obs_list if e.get("kind") == "message.recorded"], [])

                # Local rebrand leaves events and identity unchanged.
                db_path = Path(lantern["server_dir"]) / "world.sqlite"
                before_events = kit.count_events_and_digests(db_path, rust_schema=False)
                updated_brand = kit.rebrand_community(
                    Path(lantern["client_dir"]),
                    "lantern",
                    mark="L2",
                    title="Lantern Renamed",
                    logo_rgba=(100, 200, 140, 255),
                )
                self.assertEqual(updated_brand["title"], "Lantern Renamed")
                self.assertEqual(kit.count_events_and_digests(db_path, rust_schema=False), before_events)
            finally:
                srv_l.shutdown()
                srv_l.server_close()
                srv_h.shutdown()
                srv_h.server_close()


class NativeBinaryZeroForkContinuityTests(unittest.TestCase):
    def test_native_binaries_dual_community_continuity_backup_and_refusals(self) -> None:
        host_bin = _find_binary("agentciv-host")
        board_bin = _find_binary("agentciv-board")
        if host_bin is None or board_bin is None:
            self.skipTest("compiled agentciv-host/agentciv-board binaries not present in target/debug")

        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            lantern = kit.instantiate_community(
                KIT_DIR / "templates" / "lantern-studio.json",
                root / "lantern",
                kit_root=KIT_DIR,
                host_bin=host_bin,
                host_mode="rust",
            )
            harbor = kit.instantiate_community(
                KIT_DIR / "templates" / "harbor-commons.json",
                root / "harbor",
                kit_root=KIT_DIR,
                host_bin=host_bin,
                host_mode="rust",
            )

            port_l = int(lantern["origin"].rsplit(":", 1)[1])
            port_h = int(harbor["origin"].rsplit(":", 1)[1])
            proc_l = subprocess.Popen(
                [str(host_bin), "--config", lantern["config_path"]],
                stdout=subprocess.DEVNULL,
                stderr=subprocess.DEVNULL,
            )
            proc_h = subprocess.Popen(
                [str(host_bin), "--config", harbor["config_path"]],
                stdout=subprocess.DEVNULL,
                stderr=subprocess.DEVNULL,
            )
            try:
                _wait_tcp(port_l)
                _wait_tcp(port_h)

                disc_l = kit._discover_world(lantern["origin"])
                disc_h = kit._discover_world(harbor["origin"])
                self.assertIn("attachments.v1", disc_l["capabilities"])
                self.assertNotIn("attachments.v1", disc_h["capabilities"])

                # Unmodified agentciv-board visits BOTH distinct communities simultaneously.
                client_l = Path(lantern["client_dir"])
                client_h = Path(harbor["client_dir"])
                sol_state = root / "sol-state"
                visitor_state = root / "visitor-state"
                sol_cfg = Path(lantern["visitors"][1]["path"])
                vis_cfg = Path(harbor["visitors"][1]["path"])

                w_l = subprocess.run(
                    [str(board_bin), "welcome", "--board", "lantern", "--state-dir", str(client_l), "--json"],
                    check=True,
                    capture_output=True,
                    text=True,
                )
                w_h = subprocess.run(
                    [str(board_bin), "welcome", "--board", "harbor", "--state-dir", str(client_h), "--json"],
                    check=True,
                    capture_output=True,
                    text=True,
                )
                w_l_json = json.loads(w_l.stdout)
                w_h_json = json.loads(w_h.stdout)
                self.assertEqual(w_l_json["board_name"], "lantern")
                self.assertEqual(w_h_json["board_name"], "harbor")
                self.assertEqual(w_l_json["title"], "Lantern Studio")
                self.assertEqual(w_h_json["title"], "Harbor Reading Commons")
                self.assertEqual(w_l_json["activity_binding"], lantern["primary_binding"])

                # 1. Maya posts a direct note to Sol, replies to it, and leaves a third draft unconfirmed.
                prev_1 = subprocess.run(
                    [
                        str(board_bin),
                        "post",
                        "--board",
                        "lantern",
                        "--state-dir",
                        str(client_l),
                        "--to",
                        "agent:sol",
                        "--room",
                        "Design",
                        "--text",
                        "Initial architectural sketch note.",
                        "--json",
                    ],
                    check=True,
                    capture_output=True,
                    text=True,
                )
                code_1 = json.loads(prev_1.stdout)["confirm"]
                rec_1 = subprocess.run(
                    [
                        str(board_bin),
                        "post",
                        "--board",
                        "lantern",
                        "--state-dir",
                        str(client_l),
                        "--to",
                        "agent:sol",
                        "--room",
                        "Design",
                        "--text",
                        "Initial architectural sketch note.",
                        "--confirm",
                        code_1,
                        "--json",
                    ],
                    check=True,
                    capture_output=True,
                    text=True,
                )
                parent_id = json.loads(rec_1.stdout)["event_id"]

                # Sol reads and verifies receipt.
                sol_new = subprocess.run(
                    [str(board_bin), "new", "--config", str(sol_cfg), "--state-dir", str(sol_state), "--json"],
                    check=True,
                    capture_output=True,
                    text=True,
                )
                self.assertGreaterEqual(json.loads(sol_new.stdout).get("unread", 0), 1)

                # Maya offers and uploads a real text attachment.
                sample_note = root / "notes.txt"
                sample_note.write_text("lantern studio sample attachment\n", encoding="utf-8")
                prev_file = subprocess.run(
                    [
                        str(board_bin),
                        "post",
                        "--board",
                        "lantern",
                        "--state-dir",
                        str(client_l),
                        "--to",
                        "agent:sol",
                        "--room",
                        "Design",
                        "--file",
                        str(sample_note),
                        "--json",
                    ],
                    check=True,
                    capture_output=True,
                    text=True,
                )
                code_file = json.loads(prev_file.stdout)["confirm"]
                rec_file = subprocess.run(
                    [
                        str(board_bin),
                        "post",
                        "--board",
                        "lantern",
                        "--state-dir",
                        str(client_l),
                        "--to",
                        "agent:sol",
                        "--room",
                        "Design",
                        "--file",
                        str(sample_note),
                        "--confirm",
                        code_file,
                        "--json",
                    ],
                    check=True,
                    capture_output=True,
                    text=True,
                )
                file_ev_id = json.loads(rec_file.stdout)["event_id"]

                prev_up = subprocess.run(
                    [
                        str(board_bin),
                        "file",
                        "upload",
                        file_ev_id,
                        str(sample_note),
                        "--board",
                        "lantern",
                        "--state-dir",
                        str(client_l),
                        "--json",
                    ],
                    check=True,
                    capture_output=True,
                    text=True,
                )
                up_code = json.loads(prev_up.stdout)["confirm"]
                subprocess.run(
                    [
                        str(board_bin),
                        "file",
                        "upload",
                        file_ev_id,
                        str(sample_note),
                        up_code,
                        "--board",
                        "lantern",
                        "--state-dir",
                        str(client_l),
                        "--json",
                    ],
                    check=True,
                    capture_output=True,
                    text=True,
                )

                # Harbor disables attachments (file offer refuses) and refuses writes from read-only visitors.
                harbor_file_refuse = subprocess.run(
                    [
                        str(board_bin),
                        "post",
                        "--config",
                        str(vis_cfg),
                        "--state-dir",
                        str(visitor_state),
                        "--to",
                        "agent:visitor",
                        "--file",
                        str(sample_note),
                        "--json",
                    ],
                    capture_output=True,
                    text=True,
                )
                self.assertEqual(harbor_file_refuse.returncode, 1)

                harbor_prev = subprocess.run(
                    [
                        str(board_bin),
                        "post",
                        "--config",
                        str(vis_cfg),
                        "--state-dir",
                        str(visitor_state),
                        "--to",
                        "agent:visitor",
                        "--text",
                        "should not post",
                        "--json",
                    ],
                    check=True,
                    capture_output=True,
                    text=True,
                )
                harbor_code = json.loads(harbor_prev.stdout)["confirm"]
                harbor_refuse = subprocess.run(
                    [
                        str(board_bin),
                        "post",
                        "--config",
                        str(vis_cfg),
                        "--state-dir",
                        str(visitor_state),
                        "--to",
                        "agent:visitor",
                        "--text",
                        "should not post",
                        "--confirm",
                        harbor_code,
                        "--json",
                    ],
                    capture_output=True,
                    text=True,
                )
                self.assertEqual(harbor_refuse.returncode, 1)

                # Leave an unconfirmed local draft on Maya's client before rebrand & backup/restore.
                subprocess.run(
                    [
                        str(board_bin),
                        "post",
                        "--board",
                        "lantern",
                        "--state-dir",
                        str(client_l),
                        "--to",
                        "agent:sol",
                        "--room",
                        "Design",
                        "--re",
                        parent_id,
                        "--text",
                        "unsent continuation draft",
                        "--json",
                    ],
                    check=True,
                    capture_output=True,
                    text=True,
                )

                db_path = Path(lantern["server_dir"]) / "world.sqlite"
                digests_before = kit.count_events_and_digests(db_path, rust_schema=True)
                self.assertEqual(len(digests_before), 3)

                # Local rebrand preserves identity, events, and drafts.
                kit.rebrand_community(client_l, "lantern", mark="L*", title="Lantern Studio v2")
                drafts_before = json.loads(
                    subprocess.run(
                        [str(board_bin), "drafts", "--board", "lantern", "--state-dir", str(client_l), "--json"],
                        check=True,
                        capture_output=True,
                        text=True,
                    ).stdout
                )
                self.assertTrue(drafts_before["drafts"])
            finally:
                proc_l.terminate()
                proc_h.terminate()
                proc_l.wait(timeout=10)
                proc_h.wait(timeout=10)

            # Test host stop -> credential revocation -> incompatible world config refusal -> restart continuity.
            help_text = subprocess.run(
                [str(host_bin), "--help"], check=True, capture_output=True, text=True
            ).stdout
            has_snapshot = "snapshot" in help_text

            new_cfg_path = root / "lantern-upgraded-cfg.json"
            cfg_obj = json.loads(Path(lantern["config_path"]).read_text(encoding="utf-8"))
            cfg_obj["credentials"] = [
                c for c in cfg_obj["credentials"] if c["principal"] != "agent:observer"
            ]

            if has_snapshot:
                snap_out = Path(lantern["snapshots_dir"])
                snap_res = subprocess.run(
                    [
                        str(host_bin),
                        "snapshot",
                        "--config",
                        lantern["config_path"],
                        "--out",
                        str(snap_out),
                        "--snapshot-id",
                        "before-upgrade",
                        "--json",
                    ],
                    check=True,
                    capture_output=True,
                    text=True,
                )
                snap_dir = snap_out / json.loads(snap_res.stdout)["snapshot_id"]
                verify_res = subprocess.run(
                    [str(host_bin), "verify-snapshot", "--snapshot", str(snap_dir), "--json"],
                    check=True,
                    capture_output=True,
                    text=True,
                )
                self.assertTrue(json.loads(verify_res.stdout)["ok"])

                wrong_restore = subprocess.run(
                    [
                        str(host_bin),
                        "restore",
                        "--snapshot",
                        str(snap_dir),
                        "--out-state",
                        str(root / "never-restored"),
                        "--config",
                        harbor["config_path"],
                        "--json",
                    ],
                    capture_output=True,
                    text=True,
                )
                self.assertNotEqual(wrong_restore.returncode, 0)

                restored_state = root / "lantern-restored"
                cfg_obj["database_path"] = str(restored_state / "world.sqlite")
                cfg_obj["attachments"]["directory"] = str(restored_state / "attachments")
                new_cfg_path.write_text(json.dumps(cfg_obj, indent=2) + "\n", encoding="utf-8")

                restore_res = subprocess.run(
                    [
                        str(host_bin),
                        "restore",
                        "--snapshot",
                        str(snap_dir),
                        "--out-state",
                        str(restored_state),
                        "--config",
                        str(new_cfg_path),
                        "--json",
                    ],
                    check=True,
                    capture_output=True,
                    text=True,
                )
                restored_info = json.loads(restore_res.stdout)
                self.assertEqual(restored_info["outcome"], "restored")
                self.assertTrue(
                    any("agent:observer" in w for w in restored_info["revoked_since_snapshot"])
                )
                restart_cfg = restored_info["config_path"]
                restart_db = Path(restored_info["database_path"])
            else:
                new_cfg_path.write_text(json.dumps(cfg_obj, indent=2) + "\n", encoding="utf-8")
                restart_cfg = str(new_cfg_path)
                restart_db = db_path
                # Incompatible world_id against existing database must refuse cleanly on startup.
                wrong_cfg = json.loads(json.dumps(cfg_obj))
                wrong_cfg["world_id"] = "civ:wrong-world"
                wrong_cfg_path = root / "wrong-world-cfg.json"
                wrong_cfg_path.write_text(json.dumps(wrong_cfg, indent=2) + "\n", encoding="utf-8")
                bad_check = subprocess.run(
                    [str(host_bin), "check", "--config", str(wrong_cfg_path), "--json"],
                    capture_output=True,
                    text=True,
                )
                self.assertNotEqual(bad_check.returncode, 0)

            digests_after = kit.count_events_and_digests(restart_db, rust_schema=True)
            self.assertEqual(digests_after, digests_before)

            # Reboot unmodified host binary on updated state: observer gets 401, sol reads attachment cleanly.
            proc_restored = subprocess.Popen(
                [str(host_bin), "--config", restart_cfg],
                stdout=subprocess.DEVNULL,
                stderr=subprocess.DEVNULL,
            )
            try:
                _wait_tcp(port_l)
                obs_cfg = json.loads(Path(lantern["visitors"][2]["path"]).read_text(encoding="utf-8"))
                self.assertEqual(kit._http_events_status(lantern["origin"], obs_cfg["token"]), 401)

                file_read = subprocess.run(
                    [
                        str(board_bin),
                        "file",
                        "read",
                        file_ev_id,
                        "--config",
                        str(sol_cfg),
                        "--state-dir",
                        str(sol_state),
                        "--json",
                    ],
                    check=True,
                    capture_output=True,
                    text=True,
                )
                self.assertIn("lantern studio sample attachment", file_read.stdout)

                drafts_after = json.loads(
                    subprocess.run(
                        [str(board_bin), "drafts", "--board", "lantern", "--state-dir", str(client_l), "--json"],
                        check=True,
                        capture_output=True,
                        text=True,
                    ).stdout
                )
                self.assertEqual(len(drafts_after["drafts"]), len(drafts_before["drafts"]))
            finally:
                proc_restored.terminate()
                proc_restored.wait(timeout=10)


if __name__ == "__main__":
    unittest.main()
