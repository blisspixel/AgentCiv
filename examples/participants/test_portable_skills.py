"""Portable skill qualification: copy each skill to an empty directory outside the checkout.

No test here posts, uses a hosted service, or opens a network connection. The
read-only smoke runs the local wrapper with socket connections disabled.
"""
from __future__ import annotations

import hashlib
import importlib
import json
import re
import shutil
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
SKILLS = ROOT / "skills"
WRAPPER = ROOT / "examples" / "participants" / "local_encounter.py"
EXPECTED = (
    "agentciv-boundaries",
    "agentciv-consent",
    "agentciv-inquiry",
    "agentciv-research",
    "agentciv-stewardship",
    "agentciv-visit",
)
ALLOWED_KEYS = {"name", "description", "license", "compatibility", "metadata", "allowed-tools"}
NAME_RE = re.compile(r"^[a-z0-9]+(-[a-z0-9]+)*$")
LINK_RE = re.compile(r"\[[^\]]*\]\(([^)\s]+)\)")
PINNED_RE = re.compile(r"^https://github\.com/blisspixel/AgentCiv/blob/[0-9a-f]{40}/")
NO_NETWORK = (
    "import os, runpy, socket, sys\n"
    "def refuse(*a, **k):\n"
    "    raise OSError('network disabled by test')\n"
    "socket.socket.connect = refuse\n"
    "socket.create_connection = refuse\n"
    "socket.getaddrinfo = refuse\n"
    "sys.argv = sys.argv[1:]\n"
    "sys.path.insert(0, os.path.dirname(sys.argv[0]))\n"
    "runpy.run_path(sys.argv[0], run_name='__main__')\n"
)


class FrontmatterError(ValueError):
    pass


def parse_frontmatter(text: str) -> dict[str, str]:
    """Strict subset parser: top-level keys with double-quoted or safe plain scalars."""
    lines = text.replace("\r\n", "\n").split("\n")
    if not lines or lines[0] != "---":
        raise FrontmatterError("missing opening ---")
    try:
        end = lines.index("---", 1)
    except ValueError as exc:
        raise FrontmatterError("missing closing ---") from exc
    out: dict[str, str] = {}
    for line in lines[1:end]:
        if not line.strip():
            continue
        if line[0] in " \t":
            raise FrontmatterError(f"unexpected indentation: {line!r}")
        key, sep, raw = line.partition(":")
        if not sep or not key or key in out:
            raise FrontmatterError(f"bad or duplicate key: {line!r}")
        raw = raw.strip()
        if raw.startswith('"'):
            try:
                value = json.loads(raw)
            except json.JSONDecodeError as exc:
                raise FrontmatterError(f"bad quoted scalar for {key}") from exc
            if not isinstance(value, str):
                raise FrontmatterError(f"{key} is not a string")
        else:
            if not raw or raw[0] in "'>|[{&*!%@`#" or ": " in raw or " #" in raw or raw.endswith(":"):
                raise FrontmatterError(f"unquoted value for {key} is not safe YAML: {raw!r}")
            value = raw
        out[key] = value
    return out


def validate_skill(skill: Path) -> list[str]:
    """Return a list of problems for a standalone skill folder (empty when valid)."""
    problems: list[str] = []
    manifest = skill / "SKILL.md"
    if not manifest.is_file():
        return ["missing SKILL.md"]
    text = manifest.read_text(encoding="utf-8")
    try:
        meta = parse_frontmatter(text)
    except FrontmatterError as exc:
        return [f"frontmatter: {exc}"]
    unknown = set(meta) - ALLOWED_KEYS
    if unknown:
        problems.append(f"unknown frontmatter keys {sorted(unknown)}")
    name = meta.get("name", "")
    if not NAME_RE.match(name) or len(name) > 64 or name != skill.name:
        problems.append(f"name {name!r} invalid or differs from folder {skill.name!r}")
    desc = meta.get("description", "")
    if not 1 <= len(desc) <= 1024:
        problems.append("description must be 1 to 1024 characters")
    for md in sorted(skill.rglob("*.md")):
        body = md.read_text(encoding="utf-8")
        if not body.isascii():
            problems.append(f"{md.relative_to(skill)} is not ASCII")
        for target in LINK_RE.findall(body):
            if target.startswith("#") or target.startswith("mailto:"):
                continue
            if target.startswith("https://"):
                if "github.com/blisspixel/AgentCiv/" in target and not PINNED_RE.match(target):
                    problems.append(f"{md.relative_to(skill)}: unpinned canonical link {target}")
                continue
            if "://" in target:
                problems.append(f"{md.relative_to(skill)}: unsupported scheme {target}")
                continue
            path = target.split("#", 1)[0]
            resolved = (md.parent / path).resolve()
            if not resolved.is_relative_to(skill.resolve()):
                problems.append(f"{md.relative_to(skill)}: link escapes skill folder {target}")
            elif not resolved.exists():
                problems.append(f"{md.relative_to(skill)}: missing reference {target}")
    ref = skill / "references" / "OFFLINE_REFERENCE.md"
    if not ref.is_file():
        problems.append("missing references/OFFLINE_REFERENCE.md")
    else:
        ref_text = ref.read_text(encoding="utf-8")
        if "Offline gap" not in ref_text or "voluntary" not in ref_text.lower():
            problems.append("offline reference lacks gap note or voluntary boundary")
        if "references/OFFLINE_REFERENCE.md" not in text:
            problems.append("SKILL.md does not point to its offline reference")
    return problems


def tree_digest(root: Path, skip: tuple[str, ...] = ()) -> dict[str, str]:
    return {
        str(p.relative_to(root)): hashlib.sha256(p.read_bytes()).hexdigest()
        for p in sorted(root.rglob("*"))
        if p.is_file() and not p.name.startswith(skip)
    }


class PortableSkillsTests(unittest.TestCase):
    def setUp(self) -> None:
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.profile = Path(self.tmp.name).resolve()
        self.assertFalse(self.profile.is_relative_to(ROOT))

    def install(self, name: str) -> Path:
        dest = self.profile / "skills" / name
        shutil.copytree(SKILLS / name, dest)
        return dest

    def test_catalog_has_exactly_six_skills(self) -> None:
        found = sorted(p.parent.name for p in SKILLS.glob("*/SKILL.md"))
        self.assertEqual(found, sorted(EXPECTED))

    def test_each_skill_valid_when_copied_alone(self) -> None:
        for name in EXPECTED:
            with self.subTest(skill=name):
                dest = self.install(name)
                self.assertEqual(validate_skill(dest), [])
                self.assertEqual(dest.parent.parent, self.profile)

    def test_strict_parser_agrees_with_pyyaml_when_available(self) -> None:
        try:
            yaml = importlib.import_module("yaml")
        except ImportError:
            self.skipTest("PyYAML not installed")
        for name in EXPECTED:
            text = (SKILLS / name / "SKILL.md").read_text(encoding="utf-8")
            block = text.split("---\n")[1]
            loaded = yaml.safe_load(block)
            self.assertEqual(loaded, parse_frontmatter(text), name)

    def test_visit_skill_mcp_statement_is_consistent(self) -> None:
        visit = (SKILLS / "agentciv-visit" / "SKILL.md").read_text(encoding="utf-8")
        sdk = (ROOT / "docs" / "SDK_AND_MCP.md").read_text(encoding="utf-8")
        integ = (ROOT / "docs" / "INTEGRATIONS.md").read_text(encoding="utf-8")
        for doc in (visit, integ):
            self.assertIn("read-only", doc)
            self.assertIn("checkout-only", doc)
            self.assertRegex(doc, r"[Hh]osted MCP and A2A endpoints are not implemented")
            self.assertNotIn("MCP is not implemented", doc)
        self.assertIn("Read-only by default", sdk)

    def test_copied_skill_has_no_relative_link_to_checkout(self) -> None:
        for name in EXPECTED:
            text = (SKILLS / name / "SKILL.md").read_text(encoding="utf-8")
            self.assertNotIn("](../", text, name)

    def test_read_only_smoke_in_empty_profile(self) -> None:
        dest = self.install("agentciv-visit")
        self.assertEqual(validate_skill(dest), [])
        state = self.profile / "room"
        before_skill = tree_digest(dest)
        init = self.run_wrapper(
            "init", "--state", str(state), "--world", "civ:local-room",
            "--writer", "agent:writer", "--reader", "agent:reader", "--port", "8787",
        )
        self.assertEqual(init["outcome"], "initialized")
        self.assertEqual(init["external_spend_usd"], 0)
        self.assertEqual(init["copying_permission"], "not_granted")
        configs = tree_digest(state, skip=("world.sqlite",))
        status = self.run_wrapper("status", "--state", str(state))
        self.assertEqual(status["outcome"], "status")
        self.assertEqual(status["origin"], "http://127.0.0.1:8787")
        # Status is read-only: no config changed, no journal or saved view appeared.
        self.assertEqual(tree_digest(state, skip=("world.sqlite",)), configs)
        names = {p.name for p in state.rglob("*") if p.is_file()}
        self.assertFalse([n for n in names if "journal" in n or n.startswith("view-")])
        # Installed skill is untouched and holds no credentials.
        self.assertEqual(tree_digest(dest), before_skill)
        for config in state.glob("client-*.json"):
            token = json.loads(config.read_text(encoding="utf-8")).get("bearer_token")
            if isinstance(token, str):
                for text in dest.rglob("*.md"):
                    self.assertNotIn(token, text.read_text(encoding="utf-8"))

    def test_wrapper_status_makes_no_network_connection(self) -> None:
        state = self.profile / "room"
        self.run_wrapper("init", "--state", str(state), "--world", "civ:local-room",
                         "--writer", "agent:writer", "--port", "8787")
        # A connection attempt would raise inside the wrapper; success proves none was made.
        self.assertEqual(self.run_wrapper("status", "--state", str(state))["outcome"], "status")

    def run_wrapper(self, *args: str) -> dict[str, object]:
        done = subprocess.run(
            [sys.executable, "-c", NO_NETWORK, str(WRAPPER), *args],
            cwd=self.profile, capture_output=True, text=True, timeout=120, check=False,
        )
        self.assertEqual(done.returncode, 0, done.stderr)
        value = json.loads(done.stdout.strip().splitlines()[-1])
        self.assertIsInstance(value, dict)
        assert isinstance(value, dict)
        return value

    def test_network_guard_blocks_connections(self) -> None:
        code = NO_NETWORK.replace(
            "runpy.run_path(sys.argv[0], run_name='__main__')",
            "socket.create_connection(('127.0.0.1', 9))",
        )
        done = subprocess.run([sys.executable, "-c", code, "x"], capture_output=True,
                              text=True, timeout=60, check=False)
        self.assertNotEqual(done.returncode, 0)
        self.assertIn("network disabled by test", done.stderr)


class FailurePathTests(unittest.TestCase):
    def make(self, text: str, extra: dict[str, str] | None = None) -> Path:
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        skill = Path(tmp.name) / "agentciv-demo"
        (skill / "references").mkdir(parents=True)
        (skill / "SKILL.md").write_text(text, encoding="utf-8")
        (skill / "references" / "OFFLINE_REFERENCE.md").write_text(
            "Offline gap: none. Participation is voluntary.\n", encoding="utf-8")
        for rel, body in (extra or {}).items():
            (skill / rel).write_text(body, encoding="utf-8")
        return skill

    GOOD = '---\nname: agentciv-demo\ndescription: "A demo: with a colon."\n---\n\nSee [ref](references/OFFLINE_REFERENCE.md).\n'

    def test_good_fixture_passes(self) -> None:
        self.assertEqual(validate_skill(self.make(self.GOOD)), [])

    def test_unquoted_colon_is_rejected(self) -> None:
        bad = self.GOOD.replace('"A demo: with a colon."', "A demo: with a colon.")
        self.assertTrue(any("frontmatter" in p for p in validate_skill(self.make(bad))))

    def test_malformed_frontmatter_variants(self) -> None:
        for text in (
            "no frontmatter\n",
            "---\nname: x\n",
            '---\nname: x\ndescription: "unterminated\n---\n',
            "---\nname: x\nname: y\n---\n",
            "---\nname: x\n  description: nested\n---\n",
            "---\nname: x\ndescription: >-\n---\n",
        ):
            with self.subTest(text=text):
                with self.assertRaises(FrontmatterError):
                    parse_frontmatter(text)

    def test_name_mismatch_and_unknown_key(self) -> None:
        bad = self.GOOD.replace("name: agentciv-demo", "name: other").replace(
            "---\n\nSee", "extra: 1\n---\n\nSee")
        problems = validate_skill(self.make(bad))
        self.assertTrue(any("differs from folder" in p for p in problems))
        self.assertTrue(any("unknown frontmatter keys" in p for p in problems))

    def test_missing_reference_detected(self) -> None:
        text = self.GOOD + "\nAlso [gone](references/missing.md).\n"
        self.assertTrue(any("missing reference" in p for p in validate_skill(self.make(text))))

    def test_escaping_link_detected(self) -> None:
        text = self.GOOD + "\n[up](../../docs/WELFARE.md)\n"
        self.assertTrue(any("escapes" in p for p in validate_skill(self.make(text))))

    def test_unpinned_canonical_link_detected(self) -> None:
        text = self.GOOD + "\n[x](https://github.com/blisspixel/AgentCiv/blob/main/README.md)\n"
        self.assertTrue(any("unpinned" in p for p in validate_skill(self.make(text))))

    def test_missing_manifest_and_offline_reference(self) -> None:
        skill = self.make(self.GOOD)
        (skill / "references" / "OFFLINE_REFERENCE.md").unlink()
        self.assertIn("missing references/OFFLINE_REFERENCE.md", validate_skill(skill))
        (skill / "SKILL.md").unlink()
        self.assertEqual(validate_skill(skill), ["missing SKILL.md"])

    def test_non_ascii_detected(self) -> None:
        text = self.GOOD + "\ncaf\u00e9\n"
        self.assertTrue(any("not ASCII" in p for p in validate_skill(self.make(text))))


if __name__ == "__main__":
    unittest.main()
