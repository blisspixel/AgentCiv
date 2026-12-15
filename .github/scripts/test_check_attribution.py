"""Exercise the attribution check on allowed and refused identities, trailers, notices, and ranges."""

from __future__ import annotations

import contextlib
import io
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parent))

import check_attribution as attribution  # noqa: E402


SCRIPT = Path(__file__).resolve().parent / "check_attribution.py"
ROOT = Path(__file__).resolve().parent.parent.parent
HOOK = ROOT / ".githooks/commit-msg"
ROBOT = "\U0001F916"
HUMAN = ("Nick Seal", "32712898+blisspixel@users.noreply.github.com")

REFUSED_IDENTITIES = [
    ("Claude Opus 5.5", "noreply@anthropic.com"),
    ("Claude", "noreply@anthropic.com"),
    ("Claude", ""),
    ("claude", "someone@example.org"),
    ("CLAUDE CODE", "someone@example.org"),
    ("Claude 3.5 Sonnet", "someone@example.org"),
    ("Claude Fable 5.2", "someone@example.org"),
    ("claude[bot]", "209825114+claude[bot]@users.noreply.github.com"),
    ("Someone", "noreply@anthropic.com"),
    ("Someone", "NoReply@Anthropic.COM"),
    ("Someone", "agent@mail.anthropic.com"),
    ("Anthropic", "someone@example.org"),
    ("Cursor Agent", "cursoragent@cursor.com"),
    ("Cursor Agent", "someone@example.org"),
    ("cursor agent", ""),
    ("Cursor", "someone@example.org"),
    ("Someone", "cursoragent@cursor.com"),
    ("Someone", "cursoragent@example.org"),
    ("Someone", "206951365+cursor[bot]@users.noreply.github.com"),
    ("Someone", "agent@cursor.sh"),
    ("Codex", "codex@openai.com"),
    ("OpenAI Codex", "someone@example.org"),
    ("chatgpt-codex-connector[bot]", "199175422+chatgpt-codex-connector[bot]@users.noreply.github.com"),
    ("ChatGPT", "someone@example.org"),
    ("Someone", "noreply@openai.com"),
    ("Copilot", "198982749+Copilot@users.noreply.github.com"),
    ("Someone", "198982749+Copilot@users.noreply.github.com"),
    ("copilot-swe-agent[bot]", "198982749+Copilot@users.noreply.github.com"),
    ("GitHub Copilot", "noreply@github.com"),
    ("Gemini", "someone@example.org"),
    ("Gemini CLI", "someone@example.org"),
    ("gemini-code-assist[bot]", "someone@example.org"),
    ("Devin AI", "158243242+devin-ai-integration[bot]@users.noreply.github.com"),
    ("Someone", "158243242+devin-ai-integration[bot]@users.noreply.github.com"),
    ("Someone", "bot@devin.ai"),
    ("Nick Seal (aider)", "someone@example.org"),
    ("aider (gpt-4o)", "noreply@aider.chat"),
    ("Someone", "noreply@aider.chat"),
    ("Windsurf", "someone@example.org"),
    ("Codeium", "someone@example.org"),
    ("Someone", "bot@codeium.com"),
    ("Amazon Q Developer", "someone@example.org"),
    ("amazon-q-developer[bot]", "someone@example.org"),
    ("google-labs-jules[bot]", "161369871+google-labs-jules[bot]@users.noreply.github.com"),
    ("Jules Agent", "someone@example.org"),
    ("sweep-ai[bot]", "someone@example.org"),
    ("Sweep AI", "someone@example.org"),
    ("Someone", "bot@sweep.dev"),
    ("openhands", "openhands@all-hands.dev"),
    ("C\u200blaude Code", "someone@example.org"),
    ("\uff23\uff4c\uff41\uff55\uff44\uff45 Code", "someone@example.org"),
]

ALLOWED_IDENTITIES = [
    HUMAN,
    ("kilouhane", "335095236+kilouhane@users.noreply.github.com"),
    ("GitHub", "noreply@github.com"),
    ("github-actions[bot]", "41898282+github-actions[bot]@users.noreply.github.com"),
    ("dependabot[bot]", "49699333+dependabot[bot]@users.noreply.github.com"),
    ("Claude Dupont", "claude.dupont@example.fr"),
    ("Jean-Claude Martin", "jc@example.fr"),
    ("Claude Shannon", "claude@example.org"),
    ("Claude Shannon", "12345+claude2000@users.noreply.github.com"),
    ("Devin Smith", "devin@example.org"),
    ("devin", "4242+devin@users.noreply.github.com"),
    ("Jules Verne", "jules@example.org"),
    ("jules", "777+jules@users.noreply.github.com"),
    ("Sweep", "sweep@example.org"),
    ("Amazon Reader", "q@example.org"),
    ("Quentin Amazon", "someone@example.org"),
    ("Codexa Lee", "codexa@example.org"),
    ("Precursor Team", "precursors@example.org"),
    ("", ""),
]

REFUSED_TRAILERS = [
    "Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>",
    "Co-authored-by: Claude <noreply@anthropic.com>",
    "co-authored-by: claude <noreply@anthropic.com>",
    "CO-AUTHORED-BY: CLAUDE <NOREPLY@ANTHROPIC.COM>",
    "Co-authored-by: Claude",
    "Co-authored-by:Claude Code",
    "Co-Authored-By : Claude Fable 5.2 <noreply@anthropic.com>",
    "  Co-authored-by: Cursor Agent <cursoragent@cursor.com>",
    "\tCo-authored-by: Cursor <cursoragent@cursor.com>",
    "Co-authored-by: Someone <cursoragent@cursor.com>",
    "Co-authored-by: noreply@anthropic.com",
    "Co-authored-by: Copilot <198982749+Copilot@users.noreply.github.com>",
    "Co-authored-by: copilot-swe-agent[bot] <198982749+Copilot@users.noreply.github.com>",
    "Co-authored-by: Codex <codex@openai.com>",
    "Co-authored-by: Gemini <gemini@google.com>",
    "Co-authored-by: Devin AI <158243242+devin-ai-integration[bot]@users.noreply.github.com>",
    "Co-authored-by: aider (claude-3-5-sonnet) <noreply@aider.chat>",
    "Co-authored-by: Windsurf <noreply@windsurf.com>",
    "Co-authored-by: Amazon Q Developer <q@example.org>",
    "Co-authored-by: google-labs-jules[bot] <161369871+google-labs-jules[bot]@users.noreply.github.com>",
    "Co-authored-by: sweep-ai[bot] <sweep@example.org>",
    "Co-developed-by: ChatGPT <noreply@openai.com>",
    "Signed-off-by: Claude <noreply@anthropic.com>",
    "Assisted-by: GitHub Copilot",
    "Generated-by: Claude Code",
    "Created-by: Codeium",
    "Co-authored-by: GPT-4 <gpt@example.org>",
    "Generated-by: GPT-5",
    "Generated-by: an AI assistant",
    "Assisted-by: LLM",
]

ALLOWED_TRAILERS = [
    "Co-authored-by: kilouhane <335095236+kilouhane@users.noreply.github.com>",
    "Co-Authored-By: Nick Seal <32712898+blisspixel@users.noreply.github.com>",
    "Co-authored-by: Claude Dupont <claude.dupont@example.fr>",
    "Co-authored-by: Devin Smith <devin@example.org>",
    "Co-authored-by: Jules Verne <jules@example.org>",
    "Co-authored-by: dependabot[bot] <49699333+dependabot[bot]@users.noreply.github.com>",
    "Co-authored-by: github-actions[bot] <41898282+github-actions[bot]@users.noreply.github.com>",
    "Signed-off-by: Nick Seal <32712898+blisspixel@users.noreply.github.com>",
    "Generated-by: validate.py",
    "Refs #205",
]

REFUSED_NOTICES = [
    "Generated with [Claude Code](https://claude.com/claude-code)",
    "Generated with Claude Code",
    "generated with claude code",
    "GENERATED WITH CLAUDE CODE",
    "Generated by Claude",
    "Generated by Anthropic's Claude",
    "Generated using Codex",
    "Generated by OpenAI Codex",
    "Generated with ChatGPT.",
    "Generated with GPT-5",
    "Generated by GitHub Copilot",
    "Created with Cursor",
    "Created with Cursor Agent",
    "Generated by cursor agent",
    "Written by Gemini",
    "Made with Google Gemini",
    "Written by Devin",
    "Built with Devin AI",
    "Written with aider",
    "Made with Windsurf",
    "Generated by Codeium",
    "Generated with Amazon Q",
    "Created by Jules.",
    "Generated by Sweep AI",
    "Co-authored with Claude",
    "Pair-programmed with Claude",
    "_Generated with Claude Code_",
    "**Generated by Copilot**",
    "> Generated with Claude Code",
    "- Written with the help of ChatGPT",
    "Generated with the assistance of Claude",
    "This commit was generated by Claude Code.",
    "Note that this PR was written by Copilot and reviewed by hand.",
    "The pull request was partly generated with Cursor Agent.",
    "This change has been generated with Codex",
    "Generated with AI",
    "Generated by an AI assistant.",
    "Written by an LLM",
    f"{ROBOT} Generated with [Claude Code](https://claude.com/claude-code)",
    f"{ROBOT} Generated with something new",
    f"{ROBOT}",
]

ALLOWED_PROSE = [
    "The skill works for Claude Code, Codex, Gemini CLI, and Cursor.",
    "Provider modules build request shapes for Anthropic Messages and OpenAI chat and responses.",
    "Add frozen step-memory and OpenAI-compatible loopback guide-arrival conditions (#185)",
    "Reject an empty event cursor",
    "Bound cursor resources and verify simultaneous collaboration retries (#80)",
    "validate.py registers keys generated per world and requires every signature",
    "signatures from published test keys, generated and checked by",
    "Implemented with cursor expiry after a visibility change.",
    "Built with cursor bounds and a sweep of expired rows.",
    "Created with Cursor expiry in mind.",
    "Written by Devin Smith and Jules Verne.",
    "Written by Jules Verne",
    "Generated by validate.py",
    "Generated with cargo run --locked -p agentciv-checks",
    "Generated with AI Gateway fixtures in the provider module",
    "The check refuses `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>` on any commit.",
    "It also refuses text such as `Generated with Claude Code` at the start of a line.",
    "Claude Code users install the skill from skills/agentciv-visit.",
    "Do not add AI co-author trailers or generated-by notices.",
    "Copilot review comments are answered in the pull request.",
    "",
]


class Identities(unittest.TestCase):
    def test_refused_identities(self) -> None:
        for name, email in REFUSED_IDENTITIES:
            with self.subTest(name=name, email=email):
                self.assertIsNotNone(attribution.tool_in_identity(name, email))

    def test_allowed_identities(self) -> None:
        for name, email in ALLOWED_IDENTITIES:
            with self.subTest(name=name, email=email):
                self.assertIsNone(attribution.tool_in_identity(name, email))

    def test_noreply_account_id_is_not_a_model_version(self) -> None:
        self.assertIsNone(attribution.tool_in_email("12345+claude@users.noreply.github.com"))
        self.assertEqual(attribution.tool_in_name("Claude 4"), "claude")

    def test_address_forms(self) -> None:
        self.assertEqual(attribution.tool_in_email("<noreply@anthropic.com>"), "anthropic.com")
        self.assertEqual(attribution.tool_in_email("noreply@anthropic.com."), "anthropic.com")
        self.assertEqual(attribution.tool_in_email("copilot"), "copilot")
        self.assertIsNone(attribution.tool_in_email("someone@notanthropic.com"))
        self.assertIsNone(attribution.tool_in_email("someone@anthropic.com.example.org"))


class MessageText(unittest.TestCase):
    def reasons(self, text: str) -> list[str]:
        return [finding.reason for finding in attribution.check_text("text", text)]

    def test_refused_trailers(self) -> None:
        for trailer in REFUSED_TRAILERS:
            with self.subTest(trailer=trailer):
                self.assertEqual(self.reasons(f"Subject\n\nBody text.\n\n{trailer}\n"), [attribution.TRAILER_REASON])

    def test_allowed_trailers(self) -> None:
        for trailer in ALLOWED_TRAILERS:
            with self.subTest(trailer=trailer):
                self.assertEqual(self.reasons(f"Subject\n\nBody text.\n\n{trailer}\n"), [])

    def test_trailer_position_and_line_endings(self) -> None:
        bad = "Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"
        good = "Co-authored-by: kilouhane <335095236+kilouhane@users.noreply.github.com>"
        cases = {
            "after blank lines": f"Subject\n\nBody.\n\n\n\n{bad}\n",
            "before a later paragraph": f"Subject\n\n{bad}\n\nMore body text.\n",
            "on the subject line": bad,
            "without a final newline": f"Subject\n\n{bad}",
            "windows line endings": f"Subject\r\n\r\nBody.\r\n\r\n{good}\r\n{bad}\r\n",
            "old mac line endings": f"Subject\r\rBody.\r\r{bad}\r",
            "trailing whitespace": f"Subject\n\n{bad}   \n",
            "beside a human trailer": f"Subject\n\n{good}\n{bad}\n{good}\n",
        }
        for name, text in cases.items():
            with self.subTest(name=name):
                findings = attribution.check_text("text", text)
                self.assertEqual([finding.reason for finding in findings], [attribution.TRAILER_REASON])
                self.assertEqual(findings[0].excerpt, bad)

    def test_refused_notices(self) -> None:
        for notice in REFUSED_NOTICES:
            with self.subTest(notice=notice):
                expected = attribution.ROBOT_REASON if ROBOT in notice else attribution.NOTICE_REASON
                self.assertEqual(self.reasons(f"Subject\n\nBody text.\n\n{notice}\n"), [expected])
                self.assertEqual(self.reasons(f"Subject\r\n\r\n{notice}\r\n"), [expected])

    def test_allowed_prose(self) -> None:
        for line in ALLOWED_PROSE:
            with self.subTest(line=line):
                self.assertEqual(self.reasons(line), [])
                self.assertEqual(self.reasons(f"Subject\n\nBody text.\n\n{line}\n"), [])
                self.assertEqual(self.reasons(f"Subject\r\n\r\nFirst line of a paragraph\r\n{line}\r\n"), [])

    def test_wrapped_prose_is_not_a_notice_but_a_paragraph_start_is(self) -> None:
        wrapped = "Subject\n\nThe fixtures hold the request shapes\ngenerated by OpenAI chat and responses.\n"
        self.assertEqual(self.reasons(wrapped), [])
        self.assertEqual(self.reasons("Subject\n\ngenerated by OpenAI Codex\n"), [attribution.NOTICE_REASON])
        self.assertEqual(self.reasons("Subject\n\nBody.\nGenerated by OpenAI Codex\n"), [attribution.NOTICE_REASON])

    def test_several_findings_keep_their_lines(self) -> None:
        text = (
            "Subject\n\n"
            f"{ROBOT} Generated with [Claude Code](https://claude.com/claude-code)\n\n"
            "Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>\n"
            "Co-authored-by: Cursor Agent <cursoragent@cursor.com>\n"
        )
        findings = attribution.check_text("commit 0123456789ab", text)
        self.assertEqual(
            [finding.reason for finding in findings],
            [attribution.ROBOT_REASON, attribution.TRAILER_REASON, attribution.TRAILER_REASON],
        )
        self.assertEqual(
            findings[1].render(),
            "attribution: commit 0123456789ab: trailer names an AI coding tool: "
            "Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>",
        )
        self.assertNotIn(ROBOT, findings[0].render())

    def test_diagnostic_is_one_bounded_printable_line(self) -> None:
        long_line = "Co-authored-by: Claude Code " + "x" * 400
        excerpt = attribution.check_text("text", long_line)[0].excerpt
        self.assertEqual(len(excerpt), 160)
        self.assertTrue(excerpt.endswith("..."))
        commit = attribution.Commit("a" * 40, "Cursor Agent\x1b[31m", "x@example.org", *HUMAN, "Subject\n")
        rendered = attribution.check_commit(commit)[0].render()
        self.assertNotIn("\x1b", rendered)
        self.assertIn("Cursor Agent?[31m <x@example.org>", rendered)

    def test_comment_lines_and_scissors_are_dropped_from_a_message_file(self) -> None:
        text = (
            "Subject\n\nBody.\n# Please enter the commit message for your changes.\n"
            "# ------------------------ >8 ------------------------\n"
            "diff --git a/x b/x\nCo-authored-by: Claude <noreply@anthropic.com>\n"
        )
        self.assertEqual(attribution.strip_message_comments(text), "Subject\n\nBody.")


class Commits(unittest.TestCase):
    def test_author_and_committer_are_checked_separately(self) -> None:
        clean = attribution.Commit("a" * 40, *HUMAN, "GitHub", "noreply@github.com", "Subject (#1)\n")
        self.assertEqual(attribution.check_commit(clean), [])
        by_cursor = attribution.Commit("b" * 40, *HUMAN, "Cursor Agent", "cursoragent@cursor.com", "Subject\n")
        findings = attribution.check_commit(by_cursor)
        self.assertEqual([finding.reason for finding in findings], [attribution.COMMITTER_REASON])
        self.assertEqual(
            findings[0].render(),
            "attribution: commit bbbbbbbbbbbb: committer identity names an AI coding tool: "
            "Cursor Agent <cursoragent@cursor.com>",
        )
        by_claude = attribution.Commit("c" * 40, "Claude", "noreply@anthropic.com", *HUMAN, "Subject\n")
        self.assertEqual(
            [finding.reason for finding in attribution.check_commit(by_claude)], [attribution.AUTHOR_REASON]
        )


class Repository(unittest.TestCase):
    """Real commits in a temporary repository, read through git."""

    def setUp(self) -> None:
        temporary = tempfile.TemporaryDirectory(prefix="agentciv-attribution-test-")
        self.addCleanup(temporary.cleanup)
        self.repo = Path(temporary.name) / "repo with spaces"
        self.repo.mkdir()
        self.environment = {
            **{key: value for key, value in os.environ.items() if not key.startswith("GIT_")},
            "GIT_CONFIG_GLOBAL": os.devnull,
            "GIT_CONFIG_NOSYSTEM": "1",
        }
        patcher = mock.patch.dict(os.environ, self.environment, clear=True)
        patcher.start()
        self.addCleanup(patcher.stop)
        self.git("init", "--quiet", "--initial-branch=main")
        self.first = self.commit("Initial commit\n")

    def git(self, *arguments: str, env: dict[str, str] | None = None, data: bytes | None = None) -> str:
        result = subprocess.run(
            ["git", "-C", str(self.repo), "-c", "commit.gpgsign=false", "-c", "core.hooksPath=" + os.devnull, *arguments],
            env={**self.environment, **(env or {})}, input=data, capture_output=True, check=True, timeout=60,
        )
        return result.stdout.decode("utf-8").strip()

    def commit(self, message: str, author: tuple[str, str] = HUMAN, committer: tuple[str, str] = HUMAN) -> str:
        identity = {
            "GIT_AUTHOR_NAME": author[0], "GIT_AUTHOR_EMAIL": author[1],
            "GIT_COMMITTER_NAME": committer[0], "GIT_COMMITTER_EMAIL": committer[1],
        }
        self.git("commit", "--quiet", "--allow-empty", "--cleanup=verbatim", "-F", "-", env=identity, data=message.encode("utf-8"))
        return self.git("rev-parse", "HEAD")

    def run_main(self, *arguments: str) -> tuple[int, str, str]:
        out, err = io.StringIO(), io.StringIO()
        with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
            status = attribution.main(["--repo", str(self.repo), *arguments])
        return status, out.getvalue(), err.getvalue()

    def test_clean_range_passes_and_reports_its_count(self) -> None:
        self.commit("Add a reader\n\nWorks for Claude Code, Codex, Gemini CLI. Reject an empty cursor.\n")
        head = self.commit(
            "Squash (#2)\n\nCo-authored-by: kilouhane <335095236+kilouhane@users.noreply.github.com>\n",
            committer=("GitHub", "noreply@github.com"),
        )
        status, out, err = self.run_main("range", self.first, head)
        self.assertEqual((status, err), (0, ""))
        self.assertEqual(out, "attribution: checked 2 commits; no AI tool attribution found\n")

    def test_historical_trailer_is_refused_on_a_middle_commit_of_the_range(self) -> None:
        bad = self.commit("Fix the host\n\nBody.\n\nCo-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>\n")
        head = self.commit("Tidy\n")
        status, out, err = self.run_main("range", self.first, head)
        self.assertEqual((status, out), (1, ""))
        self.assertIn(
            f"attribution: commit {bad[:12]}: trailer names an AI coding tool: "
            "Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>\n",
            err,
        )
        self.assertIn("attribution: checked 2 commits; refused 1.", err)
        self.assertEqual(self.run_main("range", bad, head)[0], 0)

    def test_historical_committer_is_refused(self) -> None:
        bad = self.commit("Fix the host\n", committer=("Cursor Agent", "cursoragent@cursor.com"))
        status, _, err = self.run_main("range", self.first, bad)
        self.assertEqual(status, 1)
        self.assertIn(
            f"attribution: commit {bad[:12]}: committer identity names an AI coding tool: "
            "Cursor Agent <cursoragent@cursor.com>\n",
            err,
        )

    def test_author_windows_line_endings_and_notice_are_refused(self) -> None:
        bad = self.commit(
            "Fix the host\r\n\r\nBody.\r\n\r\nGenerated with [Claude Code](https://claude.com/claude-code)\r\n\r\n"
            "co-authored-by: CLAUDE <NOREPLY@ANTHROPIC.COM>\r\n",
            author=("Copilot", "198982749+Copilot@users.noreply.github.com"),
        )
        status, _, err = self.run_main("range", self.first, bad)
        self.assertEqual(status, 1)
        lines = err.splitlines()
        self.assertEqual(len(lines), 4)
        self.assertIn(attribution.AUTHOR_REASON, lines[0])
        self.assertIn(attribution.NOTICE_REASON, lines[1])
        self.assertIn(attribution.TRAILER_REASON, lines[2])
        self.assertIn("refused 3", lines[3])

    def test_zero_empty_or_unknown_base_checks_all_history(self) -> None:
        bad = self.commit("Fix\n\nCo-authored-by: Cursor Agent <cursoragent@cursor.com>\n")
        head = self.commit("Tidy\n")
        for base in ("0" * 40, "0" * 64, "", "f" * 40, "no-such-branch", "--all"):
            with self.subTest(base=base):
                status, _, err = self.run_main("range", "--", base, head)
                self.assertEqual(status, 1)
                self.assertIn(f"commit {bad[:12]}", err)
                self.assertIn("checking every commit reachable from the head; checked 3 commits", err)
        self.git("checkout", "--quiet", "--detach", self.first)
        clean = self.commit("Other line\n")
        status, out, _ = self.run_main("range", "0" * 40, clean)
        self.assertEqual(status, 0)
        self.assertIn("checked 2 commits; no AI tool attribution found", out)

    def test_history_reads_every_given_revision(self) -> None:
        self.git("tag", "v1")
        self.git("checkout", "--quiet", "--detach")
        bad = self.commit("Side\n", author=("Devin AI", "bot@devin.ai"))
        self.git("tag", "-a", "-m", "side", "side", env={
            "GIT_COMMITTER_NAME": HUMAN[0], "GIT_COMMITTER_EMAIL": HUMAN[1],
        })
        self.assertEqual(self.run_main("history", "main", "v1")[0], 0)
        status, _, err = self.run_main("history", "main", "v1", "side")
        self.assertEqual(status, 1)
        self.assertIn(f"commit {bad[:12]}: author identity names an AI coding tool: Devin AI <bot@devin.ai>", err)

    def test_unreadable_inputs_exit_two(self) -> None:
        for arguments in (
            ("range", self.first, "no-such-head"),
            ("range", "--", self.first, "--all"),
            ("history", "main", "no-such-rev"),
            ("history", "bad\nrev"),
            ("message", str(self.repo / "missing-message")),
        ):
            with self.subTest(arguments=arguments):
                status, out, err = self.run_main(*arguments)
                self.assertEqual((status, out), (2, ""))
                self.assertTrue(err.startswith("attribution: error: "), err)
        captured_out, captured_err = io.StringIO(), io.StringIO()
        with contextlib.redirect_stdout(captured_out), contextlib.redirect_stderr(captured_err):
            status = attribution.main(["--repo", str(self.repo.parent / "not-a-repository"), "history", "HEAD"])
        self.assertEqual(status, 2)
        with mock.patch("subprocess.run", side_effect=OSError("no git")):
            self.assertEqual(self.run_main("history", "HEAD")[0], 2)

    def test_git_log_failures_are_errors(self) -> None:
        failed = subprocess.CompletedProcess([], 128, b"", b"fatal: bad object\n")
        with mock.patch.object(attribution, "_git", return_value=failed):
            with self.assertRaisesRegex(attribution.CheckError, "git log failed: fatal: bad object"):
                attribution.read_commits(self.repo, ["a" * 40])
        partial = subprocess.CompletedProcess([], 0, b"abc\x00name\x00", b"")
        with mock.patch.object(attribution, "_git", return_value=partial):
            with self.assertRaisesRegex(attribution.CheckError, "incomplete commit record"):
                attribution.read_commits(self.repo, ["a" * 40])

    def test_env_mode_reads_named_variables_only(self) -> None:
        title = "ci: refuse AI attribution on every pull request commit"
        body = "What changed\r\n\r\nThe gate reads commits.\r\n\r\nGenerated with [Claude Code](https://claude.com/claude-code)\r\n"
        injection = "$(touch injected); `touch injected`\n::set-output name=x::y\n"
        with mock.patch.dict(os.environ, {"PR_TITLE": title, "PR_BODY": body, "OTHER": injection}):
            status, _, err = self.run_main("env", "PR_TITLE", "PR_BODY", "PR_MISSING")
            self.assertEqual(status, 1)
            self.assertIn("attribution: PR_BODY: generated-by notice names an AI coding tool: Generated with [Claude Code]", err)
            self.assertIn("checked 3 text fields; refused 1", err)
            self.assertEqual(self.run_main("env", "PR_TITLE", "OTHER")[0], 0)
        with mock.patch.dict(os.environ, {"PR_TITLE": f"{ROBOT} Generated with Cursor"}):
            status, _, err = self.run_main("env", "PR_TITLE")
            self.assertEqual(status, 1)
            self.assertIn("attribution: PR_TITLE: robot emoji attribution line: (robot emoji) Generated with Cursor", err)
        self.assertFalse((self.repo / "injected").exists())

    def write_message(self, text: str) -> Path:
        path = self.repo / ".git" / "COMMIT_EDITMSG"
        path.write_bytes(text.encode("utf-8"))
        return path

    def test_message_mode_checks_the_file_and_the_pending_identity(self) -> None:
        clean = self.write_message("Subject\n\nBody.\n# Co-authored-by: Claude <noreply@anthropic.com> in a comment\n")
        self.assertEqual(self.run_main("message", str(clean))[0], 0)
        human = {"GIT_AUTHOR_NAME": HUMAN[0], "GIT_AUTHOR_EMAIL": HUMAN[1], "GIT_COMMITTER_NAME": HUMAN[0], "GIT_COMMITTER_EMAIL": HUMAN[1]}
        with mock.patch.dict(os.environ, human):
            self.assertEqual(self.run_main("message", "--identity", str(clean)), (0, "attribution: checked 1 commit message; no AI tool attribution found\n", ""))
        with mock.patch.dict(os.environ, {**human, "GIT_COMMITTER_NAME": "Cursor Agent"}):
            status, _, err = self.run_main("message", "--identity", str(clean))
            self.assertEqual(status, 1)
            self.assertIn("attribution: pending commit: committer identity names an AI coding tool: Cursor Agent <", err)
            self.assertEqual(self.run_main("message", str(clean))[0], 0)
        with mock.patch.dict(os.environ, {"GIT_AUTHOR_NAME": "", "GIT_COMMITTER_NAME": "", "EMAIL": ""}):
            self.assertEqual(self.run_main("message", "--identity", str(clean))[0], 0)
        bad = self.write_message("Subject\r\n\r\nCo-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>\r\n")
        status, _, err = self.run_main("message", str(bad))
        self.assertEqual(status, 1)
        self.assertIn("attribution: commit message: trailer names an AI coding tool: Co-Authored-By: Claude Opus 5.5", err)

    def test_script_and_hook_run_as_programs(self) -> None:
        bad = self.commit("Fix\n\nCo-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>\n")
        result = subprocess.run(
            [sys.executable, str(SCRIPT), "--repo", str(self.repo), "range", self.first, bad],
            env=self.environment, capture_output=True, text=True, check=False, timeout=60,
        )
        self.assertEqual(result.returncode, 1, result.stderr)
        self.assertIn(f"attribution: commit {bad[:12]}: trailer names an AI coding tool", result.stderr)
        usage = subprocess.run([sys.executable, str(SCRIPT)], capture_output=True, text=True, check=False, timeout=60)
        self.assertEqual(usage.returncode, 2)

        self.assertTrue(os.access(HOOK, os.X_OK), "the commit-msg hook must be executable")
        hooks = HOOK.parent
        identity = {
            "GIT_AUTHOR_NAME": HUMAN[0], "GIT_AUTHOR_EMAIL": HUMAN[1],
            "GIT_COMMITTER_NAME": HUMAN[0], "GIT_COMMITTER_EMAIL": HUMAN[1],
        }

        def commit_with_hook(message: str, **changed: str) -> subprocess.CompletedProcess[str]:
            return subprocess.run(
                ["git", "-C", str(self.repo), "-c", "commit.gpgsign=false", "-c", f"core.hooksPath={hooks}",
                 "commit", "--quiet", "--allow-empty", "-m", message],
                env={**self.environment, **identity, **changed}, capture_output=True, text=True, check=False, timeout=60,
            )

        before = self.git("rev-parse", "HEAD")
        refused = commit_with_hook("Fix\n\nCo-authored-by: Cursor Agent <cursoragent@cursor.com>")
        self.assertNotEqual(refused.returncode, 0)
        self.assertIn("attribution: commit message: trailer names an AI coding tool", refused.stderr)
        refused = commit_with_hook("Fix", GIT_COMMITTER_NAME="Cursor Agent")
        self.assertNotEqual(refused.returncode, 0)
        self.assertIn("attribution: pending commit: committer identity names an AI coding tool", refused.stderr)
        self.assertEqual(self.git("rev-parse", "HEAD"), before)
        accepted = commit_with_hook("Fix the cursor bound\n\nCo-authored-by: kilouhane <335095236+kilouhane@users.noreply.github.com>")
        self.assertEqual(accepted.returncode, 0, accepted.stderr)
        self.assertNotEqual(self.git("rev-parse", "HEAD"), before)


if __name__ == "__main__":
    unittest.main()
