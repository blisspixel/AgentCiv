#!/usr/bin/env python3
"""Refuse AI coding tool attribution in commits and pull request text.

The repository forbids naming an AI coding tool as author, committer, or
co-author of a commit, and forbids generated-by notices. GitHub keeps every
pushed pull request commit under a read-only ref, so the check reads every
commit in a range, not only the tree or the final squash commit.

The check matches identities and attribution forms. It does not match a tool
name that prose merely mentions, and it does not read file contents.

Modes:
  range BASE HEAD   commits reachable from HEAD and not from BASE. An all-zero,
                    empty, or unknown BASE checks every commit reachable from HEAD.
  history REV...    every commit reachable from the given revisions.
  env NAME...       the text of each named environment variable, for a pull
                    request title and body.
  message FILE      one commit message file, for a commit-msg hook. With
                    --identity it also reads the author and committer that
                    git would record.

Exit status: 0 when nothing is refused, 1 when something is refused, 2 when the
arguments or the repository cannot be read.
"""

from __future__ import annotations

import argparse
from collections.abc import Mapping, Sequence
from dataclasses import dataclass
import os
from pathlib import Path
import re
import subprocess
import sys
import unicodedata


# A word here refuses an identity whenever it is one of the identity's words.
STRONG_WORDS = frozenset({
    "aider", "amazonq", "anthropic", "chatgpt", "claudeai", "claudebot", "claudecode",
    "codeium", "coderabbit", "coderabbitai", "codex", "copilot", "cursor", "cursoragent",
    "devinai", "gemini", "geminicli", "openai", "opencode", "openhands", "sweepai",
    "tabnine", "windsurf",
})

# These words are also given names or ordinary words. They refuse an identity
# only next to a word that marks an agent, so a person named Claude, Devin, or
# Jules can still be a co-author.
QUALIFIED_WORDS = frozenset({"claude", "devin", "jules", "sweep"})
AGENT_WORDS = frozenset({
    "agent", "ai", "app", "assistant", "bot", "cli", "code", "coding", "developer",
    "integration", "labs", "swe",
})
CLAUDE_MODEL_WORDS = frozenset({"fable", "haiku", "instant", "mythos", "opus", "sonnet"})
# A qualified word that is refused when it is the whole name.
SOLE_NAMES = frozenset({"claude"})

# An address at one of these domains, or a subdomain of one, is refused.
DENIED_DOMAINS = (
    "aider.chat", "all-hands.dev", "ampcode.com", "anthropic.com", "chatgpt.com",
    "claude.ai", "claude.com", "codeium.com", "cognition.ai", "cursor.com", "cursor.sh",
    "devin.ai", "openai.com", "sweep.dev", "windsurf.com",
)

# Trailer keys whose value is read as an identity.
IDENTITY_TRAILERS = (
    "co-authored-by", "co-developed-by", "signed-off-by", "assisted-by", "generated-by",
    "authored-by", "created-by", "written-by",
)

ROBOT = "\U0001F916"

AUTHOR_REASON = "author identity names an AI coding tool"
COMMITTER_REASON = "committer identity names an AI coding tool"
TRAILER_REASON = "trailer names an AI coding tool"
NOTICE_REASON = "generated-by notice names an AI coding tool"
ROBOT_REASON = "robot emoji attribution line"

_TRAILER = re.compile(
    r"^[ \t]*(?:" + "|".join(IDENTITY_TRAILERS) + r")[ \t]*:[ \t]*(\S.*)$", re.IGNORECASE
)
_EMAIL = re.compile(r"[^\s<>(),;:]+@[^\s<>(),;:]+")
_VERB = (
    r"(?:generated|created|written|authored|co-?authored|made|built|coded|produced|implemented"
    r"|developed|drafted|assisted|composed|pair[- ]programmed)"
)
_PREP = r"(?:with|by|using|via)"
_LEAD = (
    r"(?:the\s+)?(?:(?:help|assistance|aid)\s+(?:of|from)\s+)?[\[(*_`'\"]*"
    r"(?:(?:github|google|microsoft|aws)(?:'s)?\s+)?"
)
# Cursor, Sweep, Jules, and Devin are ordinary words or names, so a notice must
# write them as a product: next to an agent word, or capitalized and not
# continued as lowercase prose (Cursor, Sweep) or as a longer name (Jules, Devin).
_TOOL = (
    r"(?:(?:claude|anthropic|codex|openai|chatgpt|gpt-?[0-9][\w.-]*|copilot|gemini|aider|windsurf"
    r"|codeium|amazon\s+q|openhands|tabnine|cursoragent)(?![\w-])"
    r"|(?-i:Cursor|Sweep)(?![\w-])(?!\s+[a-z])"
    r"|(?-i:Jules|Devin)(?![\w-])(?!\s+\w)"
    r"|(?:cursor|sweep|jules|devin)[\s-]+(?:ai|agent|bot)(?![\w-]))"
)
_DECORATION = r"[\s>*_~`#\[(\-]*"
_NOTICE_AT_START = re.compile(
    rf"^({_DECORATION})({_VERB})\s+{_PREP}\s+{_LEAD}{_TOOL}", re.IGNORECASE
)
_NOTICE_SENTENCE = re.compile(
    r"\b(?:this|the)\s+(?:commit|pr|pull\s+request|change|patch|code|message|description|diff"
    r"|branch|work)\s+(?:was|is|were|has\s+been)\s+(?:[a-z]+\s+)?"
    rf"{_VERB}\s+{_PREP}\s+{_LEAD}{_TOOL}",
    re.IGNORECASE,
)
_GENERIC_NOTICE = re.compile(
    rf"^{_DECORATION}{_VERB}\s+{_PREP}\s+(?:an?\s+)?(?:ai|llm)"
    r"(?:\s+(?:assistant|agent|tool|model))?[\s.!*_~`\])]*$",
    re.IGNORECASE,
)
_GENERIC_TRAILER_VALUE = re.compile(
    r"^(?:an?\s+)?(?:ai|llm)(?:\s+(?:assistant|agent|tool|model))?[\s.!]*$",
    re.IGNORECASE,
)
_SCISSORS = re.compile(r"^# -+ >8 -+$")
_IDENT = re.compile(r"^(.*) <([^<>]*)> [0-9]+ [+-][0-9]{4}$")
_LOG_FORMAT = "%H%x00%an%x00%ae%x00%cn%x00%ce%x00%B"


@dataclass(frozen=True)
class Finding:
    """One refused identity or line."""

    subject: str
    reason: str
    excerpt: str

    def render(self) -> str:
        return f"attribution: {self.subject}: {self.reason}: {self.excerpt}"


@dataclass(frozen=True)
class Commit:
    """The identity and message fields git recorded for one commit."""

    sha: str
    author_name: str
    author_email: str
    committer_name: str
    committer_email: str
    message: str


class CheckError(Exception):
    """The arguments or the repository could not be read."""


def _plain(text: str) -> str:
    """Fold compatibility forms and drop invisible format characters."""
    folded = unicodedata.normalize("NFKC", text)
    return "".join(char for char in folded if unicodedata.category(char) != "Cf")


def _words(text: str) -> list[str]:
    return re.findall(r"[a-z]+|[0-9]+", _plain(text).lower())


def _show(text: str) -> str:
    """One printable line, so a diagnostic cannot carry control characters."""
    shown = "".join(char if char.isprintable() else "?" for char in text.strip())
    return shown if len(shown) <= 160 else shown[:157] + "..."


def _tool_in_words(words: Sequence[str], *, is_name: bool) -> str | None:
    for word in words:
        if word in STRONG_WORDS:
            return word
    for index, word in enumerate(words):
        if word == "q" and index > 0 and words[index - 1] == "amazon":
            return "amazon q"
        if word == "gpt" and (
            (index + 1 < len(words) and words[index + 1].isdigit())
            or any(other in AGENT_WORDS for pos, other in enumerate(words) if pos != index)
        ):
            return "gpt"
    for index, word in enumerate(words):
        if word not in QUALIFIED_WORDS:
            continue
        others = [other for position, other in enumerate(words) if position != index]
        if not others:
            if is_name and word in SOLE_NAMES:
                return word
            continue
        for other in others:
            if other in AGENT_WORDS:
                return word
            if word == "claude" and (other in CLAUDE_MODEL_WORDS or (is_name and other.isdigit())):
                return word
    return None


def tool_in_name(name: str) -> str | None:
    """The deny-list entry a display name matches, if any."""
    return _tool_in_words(_words(name), is_name=True)


def tool_in_email(email: str) -> str | None:
    """The deny-list entry an address matches, if any."""
    address = _plain(email).strip().strip("<>").lower()
    local, _, domain = address.rpartition("@")
    if not local:
        local, domain = domain, ""
    domain = domain.rstrip(".")
    for denied in DENIED_DOMAINS:
        if domain == denied or domain.endswith("." + denied):
            return denied
    # GitHub noreply addresses carry a numeric account id before the login.
    login = re.sub(r"^[0-9]+\+", "", local)
    return _tool_in_words(_words(login), is_name=False)


def tool_in_identity(name: str, email: str) -> str | None:
    """The deny-list entry a name and address pair matches, if any."""
    return tool_in_name(name) or tool_in_email(email)


def _tool_in_trailer_value(value: str) -> str | None:
    emails = _EMAIL.findall(value)
    name = _EMAIL.sub(" ", value)
    if _GENERIC_TRAILER_VALUE.match(name.strip()):
        return "ai"
    found = tool_in_name(name)
    if found:
        return found
    for email in emails:
        found = tool_in_email(email)
        if found:
            return found
    return None


def check_text(subject: str, text: str) -> list[Finding]:
    """Refuse identity trailers and generated-by notices in message text."""
    findings: list[Finding] = []
    previous_blank = True
    for raw in text.splitlines():
        line = _plain(raw).rstrip()
        blank_before, previous_blank = previous_blank, not line.strip()
        if not line.strip():
            continue
        if ROBOT in line:
            findings.append(Finding(subject, ROBOT_REASON, _show(line.replace(ROBOT, "(robot emoji)"))))
            continue
        trailer = _TRAILER.match(line)
        if trailer and _tool_in_trailer_value(trailer.group(1)):
            findings.append(Finding(subject, TRAILER_REASON, _show(line)))
            continue
        start = _NOTICE_AT_START.match(line)
        # A wrapped prose line can begin with a lowercase verb. A notice stands
        # at the start of a paragraph, is decorated, or is capitalized.
        standalone = start is not None and (
            blank_before or bool(start.group(1).strip()) or start.group(2)[0].isupper()
        )
        if standalone or _NOTICE_SENTENCE.search(line) or _GENERIC_NOTICE.match(line):
            findings.append(Finding(subject, NOTICE_REASON, _show(line)))
    return findings


def check_commit(commit: Commit) -> list[Finding]:
    """Refuse AI attribution in one commit's identities and message."""
    subject = f"commit {commit.sha[:12]}"
    findings: list[Finding] = []
    for reason, name, email in (
        (AUTHOR_REASON, commit.author_name, commit.author_email),
        (COMMITTER_REASON, commit.committer_name, commit.committer_email),
    ):
        if tool_in_identity(name, email):
            findings.append(Finding(subject, reason, _show(f"{name} <{email}>")))
    findings.extend(check_text(subject, commit.message))
    return findings


def _git(repo: Path, *arguments: str) -> subprocess.CompletedProcess[bytes]:
    try:
        return subprocess.run(
            ["git", "-C", str(repo), *arguments], capture_output=True, check=False, timeout=300
        )
    except (OSError, subprocess.TimeoutExpired) as error:
        raise CheckError(f"cannot run git: {error}") from error


def resolve_commit(repo: Path, revision: str) -> str | None:
    """The full commit id a revision names in this repository, if any."""
    if not revision or "\x00" in revision or "\n" in revision:
        return None
    result = _git(
        repo, "rev-parse", "--verify", "--quiet", "--end-of-options", revision + "^{commit}"
    )
    sha = result.stdout.decode("ascii", "replace").strip()
    if result.returncode != 0 or not re.fullmatch(r"[0-9a-f]{40,64}", sha):
        return None
    return sha


def read_commits(repo: Path, include: Sequence[str], exclude: Sequence[str] = ()) -> list[Commit]:
    """Read every commit reachable from `include` and not from `exclude`."""
    result = _git(
        repo, "log", "-z", f"--format={_LOG_FORMAT}", *include, *(f"^{sha}" for sha in exclude), "--"
    )
    if result.returncode != 0:
        raise CheckError(f"git log failed: {_show(result.stderr.decode('utf-8', 'replace'))}")
    fields = result.stdout.decode("utf-8", "replace").split("\x00")
    if fields and fields[-1] == "":
        fields.pop()
    if len(fields) % 6:
        raise CheckError("git log returned an incomplete commit record")
    return [Commit(*fields[index:index + 6]) for index in range(0, len(fields), 6)]


def commits_in_range(repo: Path, base: str, head: str) -> tuple[list[Commit], str | None]:
    """Commits a push or pull request adds, and a note when the base is unusable."""
    head_sha = resolve_commit(repo, head)
    if head_sha is None:
        raise CheckError(f"head {_show(head)!r} is not a commit in this repository")
    base_sha = None if set(base) <= {"0"} else resolve_commit(repo, base)
    if base_sha is None:
        note = f"base {_show(base)!r} is not a commit here; checking every commit reachable from the head"
        return read_commits(repo, [head_sha]), note
    return read_commits(repo, [head_sha], [base_sha]), None


def commits_in_history(repo: Path, revisions: Sequence[str]) -> list[Commit]:
    """Every commit reachable from the given revisions."""
    shas: list[str] = []
    for revision in revisions:
        sha = resolve_commit(repo, revision)
        if sha is None:
            raise CheckError(f"revision {_show(revision)!r} is not a commit in this repository")
        shas.append(sha)
    return read_commits(repo, shas)


def strip_message_comments(text: str) -> str:
    """Drop what git removes from an edited commit message file."""
    kept: list[str] = []
    for line in text.splitlines():
        if _SCISSORS.match(line):
            break
        if not line.startswith("#"):
            kept.append(line)
    return "\n".join(kept)


def pending_identities(repo: Path) -> list[tuple[str, str, str]]:
    """The author and committer git would record now, where git can say."""
    found: list[tuple[str, str, str]] = []
    for reason, variable in (
        (AUTHOR_REASON, "GIT_AUTHOR_IDENT"),
        (COMMITTER_REASON, "GIT_COMMITTER_IDENT"),
    ):
        result = _git(repo, "var", variable)
        match = _IDENT.match(result.stdout.decode("utf-8", "replace").strip())
        if result.returncode == 0 and match:
            found.append((reason, match.group(1), match.group(2)))
    return found


def _parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(description=(__doc__ or "").split("\n", 1)[0])
    parser.add_argument("--repo", type=Path, default=Path.cwd(), help="repository to read")
    modes = parser.add_subparsers(dest="mode", required=True)
    commit_range = modes.add_parser("range", help="commits reachable from HEAD and not from BASE")
    commit_range.add_argument("base")
    commit_range.add_argument("head")
    history = modes.add_parser("history", help="every commit reachable from the revisions")
    history.add_argument("revisions", nargs="+")
    environment = modes.add_parser("env", help="text of the named environment variables")
    environment.add_argument("names", nargs="+")
    message = modes.add_parser("message", help="one commit message file")
    message.add_argument("file", type=Path)
    message.add_argument("--identity", action="store_true", help="also check the pending author and committer")
    return parser


def run(arguments: Sequence[str], environ: Mapping[str, str]) -> tuple[list[Finding], str]:
    """Run one mode and return its findings and a summary of what was read."""
    options = _parser().parse_args(arguments)
    repo: Path = options.repo
    findings: list[Finding] = []
    if options.mode in ("range", "history"):
        note = None
        if options.mode == "range":
            commits, note = commits_in_range(repo, options.base, options.head)
        else:
            commits = commits_in_history(repo, options.revisions)
        for commit in commits:
            findings.extend(check_commit(commit))
        summary = f"checked {len(commits)} commits"
        return findings, summary if note is None else f"{note}; {summary}"
    if options.mode == "env":
        for name in options.names:
            findings.extend(check_text(name, environ.get(name, "")))
        return findings, f"checked {len(options.names)} text fields"
    try:
        text = options.file.read_text(encoding="utf-8", errors="replace")
    except OSError as error:
        raise CheckError(f"cannot read {options.file}: {error}") from error
    findings.extend(check_text("commit message", strip_message_comments(text)))
    if options.identity:
        for reason, name, email in pending_identities(repo):
            if tool_in_identity(name, email):
                findings.append(Finding("pending commit", reason, _show(f"{name} <{email}>")))
    return findings, "checked 1 commit message"


def main(arguments: Sequence[str] | None = None) -> int:
    try:
        findings, summary = run(sys.argv[1:] if arguments is None else arguments, os.environ)
    except CheckError as error:
        print(f"attribution: error: {error}", file=sys.stderr)
        return 2
    for finding in findings:
        print(finding.render(), file=sys.stderr)
    if findings:
        print(
            f"attribution: {summary}; refused {len(findings)}. Remove AI tool attribution from every"
            " commit and from the pull request title and body. See AGENTS.md and CONTRIBUTING.md.",
            file=sys.stderr,
        )
        return 1
    print(f"attribution: {summary}; no AI tool attribution found")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
