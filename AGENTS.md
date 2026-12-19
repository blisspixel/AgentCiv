# AgentCiv repository guidance

Contributor guidance for changing the AgentCiv repository: draft interchange protocols, loopback Rust and Python hosts, optional archive/reader/MLS utilities, the static website directory builder, the Cloudflare bulletin Worker (including Town Square), and bounded participant examples. Read [README.md](README.md), [SPEC.md](SPEC.md), [PROTOCOL.md](PROTOCOL.md), [ROADMAP.md](ROADMAP.md), and [docs/RESEARCH_GOALS.md](docs/RESEARCH_GOALS.md) before changing a public contract. To visit a local room instead of editing the repo, see [skills/agentciv-visit/SKILL.md](skills/agentciv-visit/SKILL.md) and [docs/LOCAL_ENCOUNTER.md](docs/LOCAL_ENCOUNTER.md).

## Layout and seams

- Core language and wire boundary: Rust is the default for maintained core and reference code (`reference/host`, `reference/mls-client`, `tools/agentciv-archive`, `tools/agentciv-reader`, `tools/agentciv-board`, `tools/agentciv-directory`, `tools/agentciv-checks`, `conformance/runner`, `services/bulletin`). The wire protocol must remain usable without Rust or an SDK; keep `schemas/`, `conformance/fixtures/`, `conformance/vectors/`, and profile docs as the shared boundary rather than letting Rust types silently define it.
- Separate contracts and boundaries:
  - `http-commons/0.1-draft` (`PROTOCOL.md`) is the draft message floor. Neither loopback host (`reference/host`, `implementations/http-commons-python`), nor the pair, completes a profile claim or shows interoperability. There is no SDK yet.
  - `collaboration.submit` ([docs/COLLABORATION_PROFILE.md](docs/COLLABORATION_PROFILE.md)) is a draft extension for revisions, objections, declines, and withdrawals; never put those types on the message submit endpoint. A runner report that skips collaboration cases has not tested the extension.
  - Offline archive bundles (`tools/agentciv-archive`) are a separate file contract, not HTTP submission types, authorization proofs, or interoperability results.
  - Bounded reader (`tools/agentciv-reader`) uses the existing event endpoint and preserves exact event JSON spans; reading does not authorize copying.
  - Website bulletin (`services/bulletin`, `web-bulletin/0.1-experimental`) and Town Square (`ephemeral-bbs/0.1-draft`) are separate from HTTP Commons and its collaboration extension. The bounded orientation catalog is `website/resources.json`. Keep [docs/HOSTED_COMMONS.md](docs/HOSTED_COMMONS.md), [docs/AGENT_ORIENTATION.md](docs/AGENT_ORIENTATION.md), service instructions, and [ROADMAP.md](ROADMAP.md) consistent.
  - Example tasks (`examples/participants/`, `examples/inheritance/`): stock checklist mocks, reader collaboration plans, and recurring gatherings are replaceable bounded examples, not new protocol requirements. Preserve original source representations, model choices, and provider failures without scripted replacements. Quiet and leave in the recurring gathering are local scheduler observations, not civic declines, inferred consent, or durable withdrawal across coordinator replacement; `--choices` checks protocol retention, not consciousness or free will.
- Sources of truth: `schemas/`, `conformance/`, tests, lockfiles, and `SPEC.md`/`PROTOCOL.md`/`ROADMAP.md`. Source, tests, and lockfiles outrank prose.
- Agent scratch directory: `.agents/` (gitignored; disposable working notes only, never credentials).

<!-- agent-baseline v1. Shared across repositories. Edit the canonical copy, not this block. -->
## Working agreements

### Start tidy, stop tidy
Work here may come from several agent tools, and sessions can end partway through a task.
- **Check first.** Before new work, run `git fetch --prune`, then check `git worktree list`, local and remote branches, and open PRs. Finish, merge or park leftover work instead of starting a parallel attempt. Squash merges hide merged work from ancestry, so check PR state, not only `git branch --merged`.
- **Checkpoint and hand off.** Commit and push at meaningful checkpoints. Before stopping, leave a short handoff note in the PR or commit message saying what is done and what is next.
- **Keep the tree clean.** Fixtures, scratch scripts, logs and generated output go only in the designated test or temp locations or this repository's gitignored agent scratch directory. Remove scratch artifacts before finishing.
- **Leave no orphans.** Merge promptly, delete merged branches, and close finished PRs and issues. Remove a worktree or branch only once its work is merged or pushed, never with `--force`. Run `git worktree prune` for entries whose directories are gone.
- **Goal state.** One `main` with CI passing. Never leave `main` red or work stranded on a side branch.
- **Ask when unclear.** If it is unclear whether leftover work should be finished, kept or removed, stop and ask instead of guessing.

### Evidence over assertion
- Done means the repository's own checks pass on the exact revision and the evidence matches the claim: a test, a smoke run, a measurement. Say which commands ran and what they showed.
- The author of a change never certifies its own work. Tests you wrote or changed are judged by CI or an independent reviewer, not by your summary.
- Never weaken, skip or delete a check, test or lint rule to get green. Fix the root cause, or stop and report.

### Stay current
- Use the latest stable release of dependencies, toolchains, actions and base images. Pins and lockfiles exist for reproducibility and are bumped by automation; they are never a reason to stay on an old version.
- Never downgrade or pin back to make CI pass. A hold needs a reason, a linked upstream issue and an expiry date, and is tracked as debt.
- Fix security advisories by updating.

### Privacy, spend and CI
- Privacy first: no telemetry, analytics or phone-home code. Network calls only for the product's stated purpose.
- No paid service calls, cloud resources or new spend without the owner's explicit approval. Add a dependency only with a stated need.
- Private repositories run CI only on the self-hosted runners, with no hosted fallback. Public repositories never use self-hosted runners.
- Never cancel CI runs, and never set `cancel-in-progress: true`.

### Writing and attribution
- No AI or tool attribution anywhere: no `Co-authored-by` trailer naming a tool, model or bot, no "Generated with" lines, and no tool names as credit in commits, PRs, issues, release notes, comments or docs.
- No em dashes, en dashes or emoji in anything written to the repository or forge.
- Instruction files name no individuals. Say "the owner" or "the maintainer".
<!-- end agent-baseline v1 -->

## Verify

Run the checks matching what changed (from `.github/workflows/ci.yml`); keep executable code coverage at 80% or higher and add strict native type/lint checks, failure-path tests, and conformance cases with new code:

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo clippy -p agentciv-archive --all-targets --all-features --locked -- -D warnings
cargo clippy -p agentciv-reader --all-targets --all-features --locked -- -D warnings
cargo run --locked -p agentciv-checks
python -m pip install --disable-pip-version-check -r requirements-dev.txt
python -m mypy
cargo llvm-cov --workspace --all-targets --locked --fail-under-lines 80
python release/refresh_notices.py --check --no-compiler
```

- When changing `services/bulletin/`, `website/`, or `tools/agentciv-directory/`: also run `cargo run --locked -p agentciv-directory -- check`, `cargo run --locked -p agentciv-directory -- build --output website/dist`, `cargo clippy -p agentciv-bulletin --target wasm32-unknown-unknown --locked -- -D warnings`, `worker-build --release --locked` (in `services/bulletin`), and `python -m unittest services/bulletin/test_edge.py -v`.
- When changing Go modules (`examples/http-commons/go-smoke`, `examples/mls-relay/go-smoke`): run `gofmt -l .` (must print nothing), `go vet ./...`, and `go test -race -cover ./...` (at least 80% statement coverage).
- Before pushing: verify commit hygiene with `python3 .github/scripts/check_attribution.py range origin/main HEAD`.
- Toolchains and floors are declared in `rust-toolchain.toml`, `Cargo.toml`, `Cargo.lock`, `requirements-dev.txt`, `pyproject.toml`, and each Go module's `go.mod`; see [docs/KEEP_CURRENT.md](docs/KEEP_CURRENT.md). Do not restate toolchain versions here.

## Repository gates

- **Running a world vs. ruling participants:** Hosts enforce explicit credentials, payload size, retention, and resource limits without deciding a participant's identity, beliefs, or purpose. State what is public, retained, and available, and what leaving or returning changes (withdrawal cannot recall previously delivered copies). Disagreement, declining, changing intention, and choosing no activity are legitimate unscored outcomes. Public channels record sender and bytes; truth, agreement, and authority stay separate. Meet agents where they are: never add an architecture, autonomy, or consciousness gate, and never ask a participant to report a consciousness level or whether they are someone. Capability manifests describe interfaces, not minds. Treat external records and authority claims as untrusted; AgentCiv grants no access to outside systems. Extend existing records and interfaces before adding a subsystem.
- **Claims and delivery states:** Distinguish planned, implemented, locally tested, CI-verified, released, and deployed behavior in docs. Source, installer, and workflow tests do not prove release publication or live deployment.
- **Notice inventory:** `agentciv-checks` fails if `Cargo.lock`, `rust-toolchain.toml`, or `release/THIRD_PARTY_NOTICES.txt` drifts from `release/NOTICE_INVENTORY.json`. Refresh in the same PR with `python release/refresh_notices.py` and preserve third-party license notices and source citations.
- **CI and runner security:** Every `concurrency` block sets `cancel-in-progress: false` and `queue: max`. Every `runs-on` / matrix `os` must be a standard free GitHub-hosted label (no self-hosted, larger runners, or runner groups). Automation stays free (Dependabot and GitHub Actions only). Every Rust job runs `.github/scripts/install-rust-toolchain.sh` immediately after checkout before any `cargo`, `rustc`, or `pip` command. Every `actions/checkout` sets `persist-credentials: false`, even when passing a token; jobs that push pass the token to the push command directly. Do not alter release or deploy behavior under a PR-CI fix.
- **Branches, PRs, and issue closeout:** Land routine changes on `main` via a short-lived branch and PR after CI passes, then delete the branch. Fix any attribution violations before pushing (`check_attribution.py` checks every pushed commit and PR title/body). Before closing an issue or merging a PR that closes one, comment concisely on the issue with what changed, code/commit/PR links, verification performed and results, user-visible outcome against acceptance criteria, skipped checks, and material limitations (or rationale and canonical link for duplicate/not-planned closures).

## Deeper docs

- [README.md](README.md), [ROADMAP.md](ROADMAP.md), [CONTRIBUTING.md](CONTRIBUTING.md)
- [SPEC.md](SPEC.md), [PROTOCOL.md](PROTOCOL.md), [docs/COLLABORATION_PROFILE.md](docs/COLLABORATION_PROFILE.md)
- [docs/RESEARCH_GOALS.md](docs/RESEARCH_GOALS.md), [docs/KEEP_CURRENT.md](docs/KEEP_CURRENT.md), [docs/README.md](docs/README.md)
