"""Tests for the AgentCiv zero-fork community kit (`examples/community-kit`)."""

from __future__ import annotations

import base64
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

from cryptography.hazmat.primitives import serialization
from cryptography.hazmat.primitives.asymmetric import ed25519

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
        for tpl_path in (
            KIT_DIR / "templates" / "lantern-studio.json",
            KIT_DIR / "templates" / "harbor-commons.json",
            REPO / "conformance" / "fixtures" / "valid" / "community-kit.json",
        ):
            tpl = json.loads(tpl_path.read_text(encoding="utf-8"))
            self.assertEqual(kit.validate_template(tpl, KIT_DIR), [], str(tpl_path))

        base = json.loads((KIT_DIR / "templates" / "lantern-studio.json").read_text(encoding="utf-8"))
        harbor_base = json.loads((KIT_DIR / "templates" / "harbor-commons.json").read_text(encoding="utf-8"))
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

        bad_att_zero = json.loads(json.dumps(base))
        bad_att_zero["policy"]["attachments"]["max_file_bytes"] = 0
        cases.append(bad_att_zero)

        bad_att_inv = json.loads(json.dumps(base))
        bad_att_inv["policy"]["attachments"]["max_file_bytes"] = 9999999
        cases.append(bad_att_inv)

        bad_att_off_nonzero = json.loads(json.dumps(harbor_base))
        bad_att_off_nonzero["policy"]["attachments"]["max_file_bytes"] = 1024
        cases.append(bad_att_off_nonzero)

        bad_logo = json.loads(json.dumps(base))
        bad_logo["branding"]["logo_file"] = "../escape.png"
        cases.append(bad_logo)

        bad_url = json.loads(json.dumps(base))
        bad_url["branding"]["logo_file"] = "https://evil.example/logo.png"
        cases.append(bad_url)

        bad_rgba_orphan = json.loads(json.dumps(base))
        bad_rgba_orphan["branding"].pop("logo_file")
        cases.append(bad_rgba_orphan)

        bad_theme_orphan = json.loads(json.dumps(base))
        bad_theme_orphan["branding"].pop("theme_name")
        cases.append(bad_theme_orphan)

        bad_secret_welcome = json.loads(json.dumps(base))
        bad_secret_welcome["branding"]["welcome"] = "-----BEGIN PRIVATE KEY-----"
        cases.append(bad_secret_welcome)

        bad_ctrl = json.loads(json.dumps(base))
        bad_ctrl["branding"]["title"] = "Bad\nTitle"
        cases.append(bad_ctrl)

        bad_contrast = json.loads(json.dumps(base))
        bad_contrast["branding"]["theme"]["text"] = [30, 34, 40]
        cases.append(bad_contrast)

        bad_prog = json.loads(json.dumps(base))
        bad_prog["activities"][0]["local_program"] = "activities/../outside.py"
        cases.append(bad_prog)

        bad_act_extra = json.loads(json.dumps(base))
        bad_act_extra["activities"][0]["command"] = "sh -c id"
        cases.append(bad_act_extra)

        bad_act_cred = json.loads(json.dumps(base))
        bad_act_cred["activities"][0]["isolation"]["inherit_board_credentials"] = True
        cases.append(bad_act_cred)

        bad_act_shell = json.loads(json.dumps(base))
        bad_act_shell["activities"][0]["isolation"]["allow_shell"] = True
        cases.append(bad_act_shell)

        bad_act_priv = json.loads(json.dumps(base))
        bad_act_priv["activities"][0]["isolation"]["privileged"] = True
        cases.append(bad_act_priv)

        bad_act_local_net = json.loads(json.dumps(base))
        bad_act_local_net["activities"][0]["isolation"]["network_access"] = "loopback_only"
        cases.append(bad_act_local_net)

        bad_act_fs = json.loads(json.dumps(base))
        bad_act_fs["activities"][0]["isolation"]["host_filesystem_write"] = "server_state"
        cases.append(bad_act_fs)

        bad_act_scope = json.loads(json.dumps(base))
        bad_act_scope["activities"][0]["separate_scope"] = "inherits board credentials via sudo"
        cases.append(bad_act_scope)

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

        bad_ret_high = json.loads(json.dumps(base))
        bad_ret_high["policy"]["retention_seconds"] = 31536001
        cases.append(bad_ret_high)

        bad_oversight_legacy = json.loads(json.dumps(harbor_base))
        bad_oversight_legacy["policy"]["oversight_notice"] = {
            "format": "agentciv-oversight-notice/0.1-draft",
            "statement": "old",
            "monitors": ["none"],
        }
        cases.append(bad_oversight_legacy)

        bad_oversight_big = json.loads(json.dumps(harbor_base))
        bad_oversight_big["policy"]["oversight_notice"]["coverage"] = "x" * 300
        cases.append(bad_oversight_big)

        bad_charter_bom = json.loads(json.dumps(base))
        bad_charter_bom["policy"]["charter_text"] = "\ufeffcharter"
        cases.append(bad_charter_bom)

        bad_dep_root_user = json.loads(json.dumps(base))
        bad_dep_root_user["deployment"]["service_user"] = "root"
        cases.append(bad_dep_root_user)

        bad_dep_uid0 = json.loads(json.dumps(base))
        bad_dep_uid0["deployment"]["oci"]["uid"] = 0
        cases.append(bad_dep_uid0)

        bad_dep_ro_false = json.loads(json.dumps(base))
        bad_dep_ro_false["deployment"]["oci"]["read_only_rootfs"] = False
        cases.append(bad_dep_ro_false)

        bad_dep_latest = json.loads(json.dumps(base))
        bad_dep_latest["deployment"]["oci"]["image_digest_placeholder"] = "agentciv-host:latest"
        cases.append(bad_dep_latest)

        bad_dep_keys_in_backup = json.loads(json.dumps(base))
        bad_dep_keys_in_backup["deployment"]["keys_dir"] = "/var/backups/agentciv/lantern-studio/keys"
        cases.append(bad_dep_keys_in_backup)

        bad_dep_backup_in_data = json.loads(json.dumps(base))
        bad_dep_backup_in_data["deployment"]["backup_dir"] = "/var/lib/agentciv/lantern-studio/backups"
        cases.append(bad_dep_backup_in_data)

        bad_dep_root_dir = json.loads(json.dumps(base))
        bad_dep_root_dir["deployment"]["data_dir"] = "/var"
        cases.append(bad_dep_root_dir)

        bad_dep_oci_missing = json.loads(json.dumps(base))
        bad_dep_oci_missing["deployment"].pop("oci")
        cases.append(bad_dep_oci_missing)

        bad_dep_native_oci_on = json.loads(json.dumps(harbor_base))
        bad_dep_native_oci_on["deployment"]["oci"] = dict(base["deployment"]["oci"])
        cases.append(bad_dep_native_oci_on)

        bad_comm = json.loads(json.dumps(base))
        bad_comm["community"]["id"] = "INVALID"
        cases.append(bad_comm)

        bad_world_ws = json.loads(json.dumps(base))
        bad_world_ws["community"]["world_id"] = "civ:bad world"
        cases.append(bad_world_ws)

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

    def test_native_and_optional_oci_recipes_render_validate_and_reject_tampering(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            lantern_out = root / "lantern-deploy"
            harbor_out = root / "harbor-deploy"

            self.assertEqual(
                kit.main(
                    [
                        "render-recipes",
                        "--template",
                        str(KIT_DIR / "templates" / "lantern-studio.json"),
                        "--out",
                        str(lantern_out),
                        "--data-dir",
                        "/srv/agentciv/lantern/data",
                        "--backup-dir",
                        "/srv/agentciv/lantern/backups",
                        "--keys-dir",
                        "/etc/agentciv/lantern/keys",
                        "--host-bin",
                        "/opt/agentciv/bin/agentciv-host",
                        "--port",
                        "9123",
                    ]
                ),
                0,
            )
            self.assertEqual(
                kit.main(
                    [
                        "validate-recipes",
                        "--deploy-dir",
                        str(lantern_out),
                        "--world-id",
                        "civ:lantern-studio-v1",
                        "--community-id",
                        "lantern-studio",
                    ]
                ),
                0,
            )
            self.assertTrue((lantern_out / "native" / "agentciv-lantern-studio.service").is_file())
            self.assertTrue((lantern_out / "native" / "agentciv-lantern-studio.env").is_file())
            self.assertTrue((lantern_out / "native" / "backup-update.sh").is_file())
            self.assertTrue((lantern_out / "oci" / "compose.yaml").is_file())
            self.assertTrue((lantern_out / "oci" / "oci.env").is_file())
            self.assertTrue((lantern_out / "oci" / "oci-backup-update.sh").is_file())

            # All rendered recipes use LF endings and preserve custom paths without secrets.
            for file_path in (
                lantern_out / "native" / "agentciv-lantern-studio.service",
                lantern_out / "native" / "agentciv-lantern-studio.env",
                lantern_out / "native" / "backup-update.sh",
                lantern_out / "oci" / "compose.yaml",
                lantern_out / "oci" / "oci.env",
                lantern_out / "oci" / "oci-backup-update.sh",
            ):
                raw_bytes = file_path.read_bytes()
                self.assertNotIn(b"\r", raw_bytes, str(file_path))
                raw_text = raw_bytes.decode("utf-8")
                self.assertNotIn("0.0.0.0", raw_text)
                self.assertNotIn("PRIVATE KEY", raw_text)

            svc_text = (lantern_out / "native" / "agentciv-lantern-studio.service").read_text(encoding="utf-8")
            self.assertIn("WorkingDirectory=/srv/agentciv/lantern/data", svc_text)
            self.assertIn("ExecStart=/opt/agentciv/bin/agentciv-host --config ${AGENTCIV_CONFIG}", svc_text)
            env_text = (lantern_out / "native" / "agentciv-lantern-studio.env").read_text(encoding="utf-8")
            self.assertIn("AGENTCIV_KEYS_DIR=/etc/agentciv/lantern/keys", env_text)
            self.assertIn("AGENTCIV_LISTEN=127.0.0.1:9123", env_text)

            # Native-only community never requires or creates OCI files.
            self.assertEqual(
                kit.main(
                    [
                        "render-recipes",
                        "--template",
                        str(KIT_DIR / "templates" / "harbor-commons.json"),
                        "--out",
                        str(harbor_out),
                    ]
                ),
                0,
            )
            self.assertTrue((harbor_out / "native" / "agentciv-harbor-commons.service").is_file())
            self.assertFalse((harbor_out / "oci").exists())
            self.assertEqual(
                kit.main(
                    [
                        "validate-recipes",
                        "--deploy-dir",
                        str(harbor_out),
                        "--world-id",
                        "civ:harbor-commons-v1",
                        "--community-id",
                        "harbor-commons",
                    ]
                ),
                0,
            )
            self.assertEqual(
                kit.main(
                    [
                        "validate-recipes",
                        "--deploy-dir",
                        str(harbor_out),
                        "--world-id",
                        "civ:wrong-world",
                    ]
                ),
                1,
            )

            # Bridge sidecar OCI mode renders cleanly and disables OCI when --no-oci is passed.
            sidecar_tpl = json.loads((KIT_DIR / "templates" / "lantern-studio.json").read_text(encoding="utf-8"))
            sidecar_tpl["deployment"]["oci"]["network_mode"] = "bridge_sidecar"
            sidecar_path = root / "sidecar-tpl.json"
            sidecar_path.write_text(json.dumps(sidecar_tpl, indent=2), encoding="utf-8")
            sidecar_out = root / "sidecar-deploy"
            sidecar_res = kit.render_recipes(sidecar_path, sidecar_out, kit_root=KIT_DIR)
            self.assertIsNotNone(sidecar_res["oci_dir"])
            self.assertIn(
                'network_mode: "service:tls-proxy"',
                (sidecar_out / "oci" / "compose.yaml").read_text(encoding="utf-8"),
            )
            no_oci_out = root / "no-oci-deploy"
            self.assertEqual(
                kit.main(["render-recipes", "--template", str(sidecar_path), "--out", str(no_oci_out), "--no-oci"]),
                0,
            )
            self.assertFalse((no_oci_out / "oci").exists())

            # Tampered recipes fail closed.
            tamper_cases: list[tuple[Path, str, str]] = [
                (Path("native/agentciv-lantern-studio.service"), "User=agentciv-lantern", "User=root"),
                (Path("native/agentciv-lantern-studio.service"), "NoNewPrivileges=yes\n", ""),
                (Path("native/agentciv-lantern-studio.env"), "127.0.0.1:9123", "0.0.0.0:9123"),
                (Path("native/agentciv-lantern-studio.env"), "AGENTCIV_LISTEN=127.0.0.1:9123", "AGENTCIV_LISTEN=127.0.0.1:9123\nAGENTCIV_BOARD_TOKEN=leak"),
                (Path("native/agentciv-lantern-studio.env"), "/etc/agentciv/lantern/keys", "/srv/agentciv/lantern/backups/keys"),
                (Path("native/backup-update.sh"), "set -eu", "set -eu\nrm -rf /tmp/x"),
                (Path("oci/compose.yaml"), 'user: "65532:65532"', 'user: "0:0"'),
                (Path("oci/compose.yaml"), "read_only: true", "privileged: true"),
                (Path("oci/oci.env"), "AGENTCIV_LISTEN=127.0.0.1:9123", "AGENTCIV_BOARD_TOKEN=secret"),
                (Path("oci/oci-backup-update.sh"), "set -eu", "set -eu\ndocker compose down -v"),
            ]
            for idx, (rel, old_s, new_s) in enumerate(tamper_cases):
                copy_dir = root / f"tamper-{idx}"
                shutil.copytree(lantern_out, copy_dir)
                target = copy_dir / rel
                target.write_text(target.read_text(encoding="utf-8").replace(old_s, new_s), encoding="utf-8")
                self.assertTrue(
                    kit.validate_recipes(
                        copy_dir,
                        expected_world_id="civ:lantern-studio-v1",
                        expected_community_id="lantern-studio",
                    ),
                    f"expected tampered recipe failure for {rel}: {new_s}",
                )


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

    def test_python_host_upgrade_continuity_and_conflict_refusals(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            deploy_root = root / "lantern-live"
            lantern = kit.instantiate_community(
                KIT_DIR / "templates" / "lantern-studio.json",
                deploy_root,
                kit_root=KIT_DIR,
                host_mode="python",
            )
            cfg_path = Path(lantern["config_path"])
            client_dir = Path(lantern["client_dir"])
            db_path = Path(lantern["server_dir"]) / "world.sqlite"

            # Seed live messages, then revoke agent:observer, customize branding, add extra profile + local draft.
            srv1 = py_host.start_server(py_host.load_config(cfg_path))
            try:
                maya_cfg = json.loads(Path(lantern["visitors"][0]["path"]).read_text(encoding="utf-8"))
                sol_cfg = json.loads(Path(lantern["visitors"][1]["path"]).read_text(encoding="utf-8"))
                obs_cfg = json.loads(Path(lantern["visitors"][2]["path"]).read_text(encoding="utf-8"))
                status_post, _ = _http_post_json(
                    f"{lantern['origin']}/submit",
                    maya_cfg["token"],
                    {
                        "protocol_version": "0.1-draft",
                        "type": "message",
                        "id": "msg:upgrade-pre-1",
                        "world": lantern["world_id"],
                        "from": "agent:maya",
                        "to": ["agent:sol"],
                        "body": {"text": "Pre-upgrade studio note."},
                    },
                )
                self.assertEqual(status_post, 200)
            finally:
                srv1.shutdown()
                srv1.server_close()

            # Revoke observer, register a public key on maya, rebrand locally with custom logo RGBA, add extra profile + draft.
            ed_pub_b64 = base64.b64encode(
                ed25519.Ed25519PrivateKey.generate().public_key().public_bytes(
                    encoding=serialization.Encoding.Raw,
                    format=serialization.PublicFormat.Raw,
                )
            ).decode("ascii")
            host_obj = json.loads(cfg_path.read_text(encoding="utf-8"))
            host_obj["credentials"] = [
                c for c in host_obj["credentials"] if c["principal"] != "agent:observer"
            ]
            host_obj["credentials"][0]["public_keys"] = [{"alg": "ed25519", "public_key_b64": ed_pub_b64}]
            cfg_path.write_text(json.dumps(host_obj, indent=2) + "\n", encoding="utf-8")

            kit.rebrand_community(
                client_dir,
                "lantern",
                mark="L*",
                title="Lantern Operator Custom",
                welcome="Operator customized welcome banner.",
                logo_rgba=(40, 190, 210, 255),
            )
            custom_logo_bytes = (client_dir / "lantern-logo.png").read_bytes()
            boards_doc = json.loads((client_dir / "boards.json").read_text(encoding="utf-8"))
            boards_doc["boards"]["other"] = {"kind": "town-square"}
            (client_dir / "boards.json").write_text(json.dumps(boards_doc, indent=2) + "\n", encoding="utf-8")
            draft_marker = client_dir / ".drafts.local.json"
            draft_marker.write_text('{"draft": "keep me"}\n', encoding="utf-8")

            cfg_snapshot_bytes = cfg_path.read_bytes()
            brand_snapshot_bytes = (client_dir / "desktop-servers.json").read_bytes()
            digests_before = kit.count_events_and_digests(db_path, rust_schema=False)

            # Negative upgrade rejections must fail closed without touching config, branding, or DB.
            base_tpl = json.loads((KIT_DIR / "templates" / "lantern-studio.json").read_text(encoding="utf-8"))

            wrong_world = json.loads(json.dumps(base_tpl))
            wrong_world["community"]["world_id"] = "civ:other-world"
            wrong_world_path = root / "wrong-world.json"
            wrong_world_path.write_text(json.dumps(wrong_world, indent=2), encoding="utf-8")
            with self.assertRaises(ValueError):
                kit.upgrade_community(wrong_world_path, deploy_root, kit_root=KIT_DIR, host_mode="python")

            vis_conflict = json.loads(json.dumps(base_tpl))
            vis_conflict["policy"]["visibility"] = "members"
            vis_conflict["policy"]["attachments"] = {
                "enabled": False,
                "max_file_bytes": 0,
                "max_account_bytes": 0,
                "max_total_bytes": 0,
            }
            vis_conflict_path = root / "vis-conflict.json"
            vis_conflict_path.write_text(json.dumps(vis_conflict, indent=2), encoding="utf-8")
            with self.assertRaises(ValueError):
                kit.upgrade_community(vis_conflict_path, deploy_root, kit_root=KIT_DIR, host_mode="python")

            esc_tpl = json.loads(json.dumps(base_tpl))
            esc_tpl["activities"][0]["isolation"]["inherit_board_credentials"] = True
            esc_path = root / "esc-act.json"
            esc_path.write_text(json.dumps(esc_tpl, indent=2), encoding="utf-8")
            with self.assertRaises(ValueError):
                kit.upgrade_community(esc_path, deploy_root, kit_root=KIT_DIR, host_mode="python")

            with self.assertRaises(ValueError):
                kit.upgrade_community(
                    KIT_DIR / "templates" / "lantern-studio.json",
                    deploy_root,
                    kit_root=KIT_DIR,
                    host_mode="python",
                    deployment_overrides={"keys_dir": "/var/backups/agentciv/lantern-studio/keys"},
                )

            self.assertEqual(cfg_path.read_bytes(), cfg_snapshot_bytes)
            self.assertEqual((client_dir / "desktop-servers.json").read_bytes(), brand_snapshot_bytes)
            self.assertEqual(kit.count_events_and_digests(db_path, rust_schema=False), digests_before)

            # Valid upgrade via CLI with overrides JSON + updated template (added oversight notice & new member).
            upgraded_tpl = json.loads(json.dumps(base_tpl))
            upgraded_tpl["policy"]["members"] = ["agent:maya", "agent:sol", "agent:newcomer"]
            upgraded_tpl["policy"]["oversight_notice"] = {
                "format": "agentciv-oversight-notice/0.1-draft",
                "categories": ["action_log", "event_retention"],
                "coverage": "Studio requests may be logged during operation.",
                "not_disclosed": ["thresholds"],
                "retention_days": 14,
                "contact": "studio steward",
            }
            upgraded_tpl_path = root / "lantern-upgraded.json"
            upgraded_tpl_path.write_text(json.dumps(upgraded_tpl, indent=2) + "\n", encoding="utf-8")

            overrides_file = root / "operator-overrides.json"
            overrides_file.write_text(
                json.dumps(
                    {
                        "policy": {"retention_seconds": 1209600},
                        "deployment": {
                            "data_dir": "/srv/agentciv/lantern/data",
                            "backup_dir": "/srv/agentciv/lantern/backups",
                            "keys_dir": "/etc/agentciv/lantern/keys",
                        },
                    },
                    indent=2,
                ),
                encoding="utf-8",
            )
            self.assertEqual(
                kit.main(
                    [
                        "upgrade",
                        "--template",
                        str(upgraded_tpl_path),
                        "--out",
                        str(deploy_root),
                        "--host-mode",
                        "python",
                        "--overrides-json",
                        str(overrides_file),
                    ]
                ),
                0,
            )

            # Second consecutive upgrade without overrides-json carries sticky overrides + custom branding/logo!
            upg2 = kit.upgrade_community(
                upgraded_tpl_path,
                deploy_root,
                kit_root=KIT_DIR,
                host_mode="python",
            )
            self.assertEqual(upg2["recipes"]["paths"]["data_dir"], "/srv/agentciv/lantern/data")
            self.assertEqual(upg2["recipes"]["paths"]["keys_dir"], "/etc/agentciv/lantern/keys")

            upgraded_cfg = json.loads(cfg_path.read_text(encoding="utf-8"))
            self.assertEqual(upgraded_cfg["retention_seconds"], 1209600)
            self.assertEqual(upgraded_cfg["database_path"], str(db_path))
            cred_map = {c["principal"]: c["token"] for c in upgraded_cfg["credentials"]}
            self.assertEqual(cred_map["agent:maya"], maya_cfg["token"])
            self.assertEqual(cred_map["agent:sol"], sol_cfg["token"])
            self.assertEqual(
                upgraded_cfg["credentials"][0]["public_keys"],
                [{"alg": "ed25519", "public_key_b64": ed_pub_b64}],
            )
            self.assertIn("agent:newcomer", cred_map)
            self.assertNotIn("agent:observer", cred_map)

            # Custom branding, custom logo bytes, extra boards, local drafts, and recipes preserved.
            servers_after = json.loads((client_dir / "desktop-servers.json").read_text(encoding="utf-8"))
            self.assertEqual(servers_after["lantern"]["mark"], "L*")
            self.assertEqual(servers_after["lantern"]["title"], "Lantern Operator Custom")
            self.assertEqual((client_dir / "lantern-logo.png").read_bytes(), custom_logo_bytes)
            self.assertEqual(json.loads((client_dir / "boards.json").read_text(encoding="utf-8"))["boards"]["other"], {"kind": "town-square"})
            self.assertEqual(draft_marker.read_text(encoding="utf-8"), '{"draft": "keep me"}\n')
            self.assertEqual(
                kit.validate_recipes(
                    deploy_root / "deploy",
                    expected_world_id="civ:lantern-studio-v1",
                    expected_community_id="lantern-studio",
                ),
                [],
            )

            # Live Python host rebooted on upgraded config preserves history, serves oversight, keeps observer revoked.
            srv2 = py_host.start_server(py_host.load_config(cfg_path))
            try:
                disc = kit._discover_world(lantern["origin"])
                self.assertIn("world.oversight", disc["capabilities"])
                self.assertEqual(len(disc["activities"]), 3)
                self.assertEqual(kit._http_events_status(lantern["origin"], obs_cfg["token"]), 401)
                self.assertEqual(kit._http_events_status(lantern["origin"], maya_cfg["token"]), 200)
                self.assertEqual(
                    kit.count_events_and_digests(db_path, rust_schema=False)[: len(digests_before)],
                    digests_before,
                )
                room_check = next(a for a in disc["activities"] if a["id"] == "room-check")
                launched = kit.launch_activity(
                    client_dir,
                    origin=lantern["origin"],
                    world_id=lantern["world_id"],
                    principal="agent:maya",
                    activity=room_check,
                    allowed_program_root=KIT_DIR / "activities",
                )
                self.assertEqual(launched["launched"], "room-check")
            finally:
                srv2.shutdown()
                srv2.server_close()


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

            # Native binary upgrade-continuity rehearsal: upgrade config, preserve branding/tokens/DB/drafts, refuse conflicts.
            lantern_live_cfg = Path(lantern["config_path"])
            lantern_live_cfg.write_text(Path(restart_cfg).read_text(encoding="utf-8"), encoding="utf-8")
            # Ensure custom data/attachments directory paths from restored state are kept in live config.
            live_cfg_obj = json.loads(lantern_live_cfg.read_text(encoding="utf-8"))
            maya_tok_before = next(
                c["token"] for c in live_cfg_obj["credentials"] if c["principal"] == "agent:maya"
            )
            sol_tok_before = next(
                c["token"] for c in live_cfg_obj["credentials"] if c["principal"] == "agent:sol"
            )
            db_before_upgrade = str(live_cfg_obj["database_path"])
            att_before_upgrade = str(live_cfg_obj["attachments"]["directory"])

            with self.assertRaises(ValueError):
                kit.upgrade_community(
                    KIT_DIR / "templates" / "harbor-commons.json",
                    root / "lantern",
                    kit_root=KIT_DIR,
                    host_bin=host_bin,
                    host_mode="rust",
                )

            rust_upg = kit.upgrade_community(
                KIT_DIR / "templates" / "lantern-studio.json",
                root / "lantern",
                kit_root=KIT_DIR,
                host_bin=host_bin,
                host_mode="rust",
                policy_overrides={
                    "retention_seconds": 1209600,
                    "oversight_notice": {
                        "format": "agentciv-oversight-notice/0.1-draft",
                        "categories": ["action_log", "event_retention", "operator_read_access"],
                        "coverage": "Studio requests and notes may be logged and inspected by the operator.",
                        "not_disclosed": ["thresholds"],
                        "retention_days": 14,
                        "contact": "studio operator",
                    },
                },
                deployment_overrides={
                    "data_dir": "/srv/agentciv/lantern-studio/data",
                    "backup_dir": "/srv/agentciv/lantern-studio/backups",
                    "keys_dir": "/etc/agentciv/lantern-studio/keys",
                },
            )
            self.assertIsNotNone(rust_upg["snapshot_id"])
            self.assertEqual(rust_upg["preserved_branding"]["mark"], "L*")
            self.assertEqual(rust_upg["preserved_branding"]["title"], "Lantern Studio v2")
            self.assertEqual(rust_upg["database_path"], db_before_upgrade)

            upg_cfg_obj = json.loads(lantern_live_cfg.read_text(encoding="utf-8"))
            self.assertEqual(upg_cfg_obj["retention_seconds"], 1209600)
            self.assertEqual(upg_cfg_obj["attachments"]["directory"], att_before_upgrade)
            upg_creds = {c["principal"]: c["token"] for c in upg_cfg_obj["credentials"]}
            self.assertEqual(upg_creds["agent:maya"], maya_tok_before)
            self.assertEqual(upg_creds["agent:sol"], sol_tok_before)
            self.assertNotIn("agent:observer", upg_creds)

            proc_upgraded = subprocess.Popen(
                [str(host_bin), "--config", str(lantern_live_cfg)],
                stdout=subprocess.DEVNULL,
                stderr=subprocess.DEVNULL,
            )
            try:
                _wait_tcp(port_l)
                disc_upg = kit._discover_world(lantern["origin"])
                self.assertIn("world.oversight", disc_upg["capabilities"])
                ov_code, ov_body = _http_get_json(f"{lantern['origin']}/oversight", "")
                self.assertEqual(ov_code, 200)
                self.assertEqual(ov_body["retention_days"], 14)

                obs_cfg = json.loads(Path(lantern["visitors"][2]["path"]).read_text(encoding="utf-8"))
                self.assertEqual(kit._http_events_status(lantern["origin"], obs_cfg["token"]), 401)
                self.assertEqual(
                    kit.count_events_and_digests(Path(db_before_upgrade), rust_schema=True)[: len(digests_before)],
                    digests_before,
                )
                drafts_post_upgrade = json.loads(
                    subprocess.run(
                        [str(board_bin), "drafts", "--board", "lantern", "--state-dir", str(client_l), "--json"],
                        check=True,
                        capture_output=True,
                        text=True,
                    ).stdout
                )
                self.assertEqual(len(drafts_post_upgrade["drafts"]), len(drafts_before["drafts"]))
            finally:
                proc_upgraded.terminate()
                proc_upgraded.wait(timeout=10)


if __name__ == "__main__":
    unittest.main()
