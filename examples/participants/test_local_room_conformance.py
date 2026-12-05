"""Run the documented local room conformance check against a fresh wrapper room.

The commands come from the "Check a disposable room with the conformance runner"
section of docs/LOCAL_ENCOUNTER.md, so the guide and this test cannot drift apart.
"""

from __future__ import annotations

import json
import os
import re
import shlex
import socket
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "examples" / "http-commons"))
import local_encounter as operator  # noqa: E402
import walk  # noqa: E402

ROOT = Path(__file__).resolve().parents[2]
GUIDE = ROOT / "docs" / "LOCAL_ENCOUNTER.md"
SECTION = "## Check a disposable room with the conformance runner"
DOCUMENTED_PORT = "8788"
CREDENTIALS = (
    "AGENTCIV_CONFORMANCE_TOKEN",
    "AGENTCIV_CONFORMANCE_READER_TOKEN",
    "AGENTCIV_CONFORMANCE_PEER_TOKEN",
)


def documented_blocks() -> list[list[str]]:
    """Return the guide section's shell blocks as logical lines."""
    text = GUIDE.read_text(encoding="utf-8")
    start = text.index(SECTION)
    end = text.index("\n## ", start + len(SECTION))
    blocks = re.findall(r"```sh\n(.*?)```", text[start:end], flags=re.DOTALL)
    return [block.replace("\\\n", " ").strip().splitlines() for block in blocks]


def free_port() -> int:
    with socket.socket() as candidate:
        candidate.bind(("127.0.0.1", 0))
        return int(candidate.getsockname()[1])


def token(path: Path) -> str:
    value = json.loads(path.read_text(encoding="utf-8"))
    return str(value["token"])


class DocumentedConformanceRoomTests(unittest.TestCase):
    host_binary: Path
    runner_binary: Path

    @classmethod
    def setUpClass(cls) -> None:
        binaries = walk.build_rust_binaries("agentciv-host", "agentciv-conformance")
        cls.host_binary = binaries["agentciv-host"]
        cls.runner_binary = binaries["agentciv-conformance"]

    def setUp(self) -> None:
        room, runner = documented_blocks()
        self.assertEqual(len(room), 4)
        self.assertEqual(room[0], 'checkState="$HOME/.agentciv-conformance-room"')
        self.setup_lines = room[1:3]
        self.serve_line = room[3]
        self.assertEqual(len(runner), 2)
        self.assertTrue(runner[0].startswith("token() {"))
        self.runner_line = runner[1]

    def argv(self, line: str, state: Path, port: int) -> list[str]:
        # Split before substituting, so a Windows path keeps its backslashes.
        words = [word.replace("$checkState", str(state)).replace(DOCUMENTED_PORT, str(port))
                 for word in shlex.split(line)]
        self.assertEqual(words[:2], ["python3", "examples/participants/local_encounter.py"])
        return [sys.executable, str(ROOT / words[1]), *words[2:]]

    def run_room(self, state: Path, *, with_member: bool) -> tuple[subprocess.CompletedProcess[str], dict[str, object]]:
        port = free_port()
        for line in self.setup_lines:
            if "member" in line.split() and not with_member:
                continue
            subprocess.run(self.argv(line, state, port), cwd=ROOT, check=True, capture_output=True)
        # The guide's `serve` runs this host in the foreground; the test owns the child directly.
        self.assertEqual(shlex.split(self.serve_line)[2:], ["serve", "--state", "$checkState"])
        config = json.loads((state / "host.json").read_text(encoding="utf-8"))
        self.assertEqual(config["listen"], f"127.0.0.1:{port}")
        origin = f"http://127.0.0.1:{port}"
        owned = operator._start([str(self.host_binary), "--config", str(state / "host.json")], origin)
        try:
            operator._wait_ready(owned)
            # Keep the platform environment (Windows sockets need it) but no inherited credential.
            environment = {name: value for name, value in os.environ.items()
                           if not name.startswith("AGENTCIV_CONFORMANCE_")}
            assignments = re.findall(r'(AGENTCIV_CONFORMANCE_\w+)="\$\(token "\$checkState/(client-0\d\.json)"\)"',
                                     self.runner_line)
            self.assertEqual([name for name, _ in assignments], list(CREDENTIALS))
            for name, client in assignments:
                if (state / client).exists():
                    environment[name] = token(state / client)
            command = shlex.split(self.runner_line.replace(DOCUMENTED_PORT, str(port)))
            command = command[command.index("agentciv-conformance"):]
            completed = subprocess.run([str(self.runner_binary), *command[1:]], cwd=ROOT, env=environment,
                                       capture_output=True, text=True, timeout=300, check=False)
        finally:
            operator._stop_owned(owned)
        return completed, json.loads(completed.stdout) if completed.stdout else {}

    def test_documented_room_with_a_peer_passes_the_extended_run(self) -> None:
        with tempfile.TemporaryDirectory(prefix="agentciv-conformance-room-") as temporary:
            completed, report = self.run_room(Path(temporary).resolve() / "room", with_member=True)
        self.assertEqual(completed.returncode, 0, completed.stderr)
        self.assertEqual(completed.stderr, "")
        self.assertEqual(report["runner_scope"], "credentialed-extended")
        summary = report["summary"]
        assert isinstance(summary, dict)
        self.assertEqual(summary["failed"], 0)
        cases = report["cases"]
        assert isinstance(cases, list)
        self.assertFalse([case["id"] for case in cases if case["status"] == "skipped" and case["required"]])
        self.assertIn("collaborate.other_chain", {case["id"] for case in cases if case["status"] == "passed"})

    def test_room_without_the_member_is_untested_not_failed(self) -> None:
        with tempfile.TemporaryDirectory(prefix="agentciv-conformance-room-") as temporary:
            state = Path(temporary).resolve() / "room"
            completed, _ = self.run_room(state, with_member=False)
            # The documented command names a peer token, and the room has no third client.
            self.assertEqual(completed.returncode, 1)
            self.assertEqual(completed.stdout, "")
            self.assertIn("AGENTCIV_CONFORMANCE_PEER_TOKEN", completed.stderr)
            self.assertNotIn("AGENTCIV_CONFORMANCE_TOKEN ", completed.stderr)
            # Dropping `--peer` reaches the host and reports the precondition instead of failures.
            self.runner_line = self.runner_line.replace(" --peer agent:peer", "")
            second = Path(temporary).resolve() / "second"
            completed, report = self.run_room(second, with_member=False)
        self.assertEqual(completed.returncode, 1)
        self.assertIn("setup: the host advertises collaboration.submit", completed.stderr)
        summary = report["summary"]
        assert isinstance(summary, dict)
        self.assertEqual(summary["failed"], 0)
        cases = report["cases"]
        assert isinstance(cases, list)
        untested = [case for case in cases if case["status"] == "skipped" and case["required"]]
        self.assertIn("collaborate.other_chain", {case["id"] for case in untested})
        self.assertTrue(all(str(case["detail"]).startswith("not tested:") for case in untested))
        self.assertIn(f"{len(untested)} required cases", completed.stderr)


if __name__ == "__main__":
    unittest.main()
