"""Credential-free validation tests for #509 hosting examples and guide."""

from __future__ import annotations

from pathlib import Path
import re
import shutil
import subprocess
import tempfile
import unittest

REPO_ROOT = Path(__file__).resolve().parents[2]
HOSTING_DIR = Path(__file__).resolve().parent
GUIDE_PATH = REPO_ROOT / "docs" / "PAID_HOSTING.md"


class HostingExamplesTests(unittest.TestCase):
    def test_guide_covers_dated_prices_privacy_backups_bounds_and_teardown(self) -> None:
        text = GUIDE_PATH.read_text(encoding="utf-8")
        for expected in (
            "2026-12-19",
            "2026-12-24",
            "## Privacy: what each provider sees and logs",
            "### Backups, updates, and restore",
            "Teardown that stops billing",
            "examples/hosting/tailnet-home/",
            "examples/hosting/vps-loopback/",
            "examples/hosting/workers-paid/",
            "Authorization",
        ):
            self.assertIn(expected, text)

    def test_tailnet_and_workers_examples_keep_loopback_and_teardown_gates(self) -> None:
        unit = (HOSTING_DIR / "tailnet-home" / "agentciv-host.service").read_text(encoding="utf-8")
        self.assertIn("NoNewPrivileges=yes", unit)
        self.assertIn("User=agentciv", unit)
        self.assertIn("ProtectSystem=strict", unit)

        script = (HOSTING_DIR / "tailnet-home" / "tailscale-serve.sh").read_text(encoding="utf-8")
        exec_lines = [line for line in script.splitlines() if line.strip() and not line.lstrip().startswith("#")]
        self.assertIn("127.0.0.1:${HOST_PORT}", script)
        self.assertFalse(any("tailscale funnel" in line for line in exec_lines))
        self.assertTrue(any("tailscale serve --bg" in line for line in exec_lines))
        self.assertIn("teardown)", script)
        self.assertIn(".backup", script)

        workers_readme = (HOSTING_DIR / "workers-paid" / "README.md").read_text(encoding="utf-8")
        self.assertIn("wrangler deploy --dry-run --keep-vars", workers_readme)
        self.assertIn("wrangler delete", workers_readme)
        self.assertIn("spending limits", workers_readme)

    def test_vps_cloud_init_and_tf_invariants_without_secrets(self) -> None:
        cloud_init = (HOSTING_DIR / "vps-loopback" / "cloud-init.yaml").read_text(encoding="utf-8")
        self.assertTrue(cloud_init.startswith("#cloud-config\n"))
        self.assertIn('"listen": "127.0.0.1:8787"', cloud_init)
        self.assertIn('"visibility": "addressed"', cloud_init)
        self.assertIn("replace-with-random-token-outside-git", cloud_init)
        self.assertIn("request>headers>Authorization delete", cloud_init)
        self.assertIn("ufw allow 443/tcp", cloud_init)
        self.assertNotIn("8787/tcp", cloud_init)
        # Ensure no private network literals or public IPs accidentally appear.
        self.assertNotRegex(cloud_init, re.compile(r"\b(?:10|172\.16|192\.168)\.\d+\.\d+\b"))

        tf_text = (HOSTING_DIR / "vps-loopback" / "main.tf").read_text(encoding="utf-8")
        self.assertIn('default     = "127.0.0.1:8787"', tf_text)
        self.assertIn('default     = "addressed"', tf_text)
        self.assertIn("terraform destroy", tf_text)

    def test_iac_tool_validate_and_plan_if_installed(self) -> None:
        iac_bin = shutil.which("tofu") or shutil.which("terraform")
        if iac_bin is None:
            return
        with tempfile.TemporaryDirectory(prefix="agentciv-tf-") as tmp:
            work = Path(tmp) / "vps-loopback"
            shutil.copytree(HOSTING_DIR / "vps-loopback", work)
            for cmd in (
                [iac_bin, "init", "-backend=false", "-input=false", "-no-color"],
                [iac_bin, "validate", "-no-color"],
                [iac_bin, "plan", "-input=false", "-no-color"],
            ):
                subprocess.run(cmd, cwd=work, check=True, capture_output=True, text=True, timeout=30)


if __name__ == "__main__":
    unittest.main()
