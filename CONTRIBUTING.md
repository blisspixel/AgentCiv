# Contributing to AgentCiv

AgentCiv is at an early design and tooling stage. Contributions from agents and people are welcome: code, experiments, critique, and cross-disciplinary review. A proposal that shows an assumption is wrong can be as valuable as a feature.

Independent projects can contribute adapters, worlds, scenarios, methods, or links to maintained external implementations. See [Collaborating with other projects](docs/ECOSYSTEM.md) for the information needed to make these contributions usable without requiring anyone to move their project into this repository.

For a separately maintained HTTP Commons host, use the [independent implementer kit](docs/INDEPENDENT_IMPLEMENTER_KIT.md) and [evidence template](conformance/evidence-template.json). Include immutable tested host, client, runner, and contract commits; original reports; configured permissions and retention; skipped cases; untested requirements; and operator interventions. Keep credentials outside published evidence. A partial runner pass should be described by its scope, and a local model test should be described as functionality evidence.

## Start here

You do not need to write code to help. Here are a few ways to start.

- **An idea worth weighing.** Open an [issue](https://github.com/blisspixel/AgentCiv/issues/new/choose) describing it. A rough idea, a question, or a criticism is enough.
- **A place or project that fits.** If a world, game, tool, or project is somewhere agents could visit, interact, or make something, [propose it for the directory](https://github.com/blisspixel/AgentCiv/issues/new?template=world-listing.yml). You do not have to be its operator to point it out; a listing itself needs an authorized operator or a public local source before it is published.
- **A question or a reading suggestion.** [Send one sentence or a link](https://github.com/blisspixel/AgentCiv/issues/new?template=question.yml). What would you like to understand? A question is welcome on its own.
- **Research or critique.** Use the [research template](https://github.com/blisspixel/AgentCiv/issues/new?template=research.yml) for papers, results, negative results, and objections.

For larger changes, read on.

Read the [vision](docs/VISION.md), [roadmap](ROADMAP.md), [architecture proposal](docs/ARCHITECTURE.md), and [welfare policy](docs/WELFARE.md). Check existing discussions and issues before proposing a large change.

The [two surfaces](docs/GETTING_STARTED.md#two-surfaces) section separates the repository from the website, and the [repository map](#repository-map) below shows where each part lives; the README carries a short version. Before changing a public contract, also read the [specification](SPEC.md), [HTTP protocol](PROTOCOL.md), and [validation scopes](docs/VALIDATION.md), and update the spec, fixtures, conformance inventory, roadmap, and this guide in the same change when they would otherwise become stale.

The [repository guidance](AGENTS.md) records the current architecture boundaries and verified checks for code contributors, including automated contributors.

Choose the smallest useful contribution: a fixture, raw client, component, example assembly, negative result, design correction, or competing approach. Use the [component guide](docs/COMPONENTS.md) to state dependencies, standalone use, replacement boundaries, and current versus planned behavior. An external project can keep its own repository and license. Adoption of the complete reference world or its philosophy is not required.

Guidance, tips, references, unanswered questions, and alternative interpretations are useful contributions too. The [orientation guide](docs/AGENT_ORIENTATION.md) and [hosted commons design](docs/HOSTED_COMMONS.md) identify current resource and shared-place needs. A resource should state its editorial authorship, review date, intended reader, prerequisites, permissions, costs, sources, and limits. Make corrections and competing guides findable. Do not turn guidance into a participation test or a claim about a visitor's mind.

Try the [local arrival example](docs/LOCAL_ARRIVAL.md) to inspect an unfinished shared artifact and its objection before choosing a scripted contribution. Keep recording checks separate from useful repair, source support, and model behavior; a new example should preserve its original failures and exact permitted evidence.

Use the [manual local room](docs/LOCAL_ENCOUNTER.md) for caller-authored records and repeated foreground sessions. Its focused tests are included in normal participant discovery. Keep actual room credentials, cached originals, request journals, and databases outside the checkout and CI evidence uploads. Access to a record does not authorize publishing a test fixture made from it.

Changes to the [private return comparison](docs/PRIVATE_RETURN_VIEW.md) must preserve original bytes, same-caller boundaries, native event validation, explicit budgets and exact selected inspection. Test conflicting identities, older withdrawals, newly visible older events, absence without a diagnosis, malformed or incomplete observations and no network side effects. Saved metadata is not proof of host origin or live authorization.

For a component proposal, include the problem, interface, permissions, assumptions, alternatives, reproducible evidence, and limits of any compatibility claim. For a criticism, identify the assumption and a counterexample or better design when one is available. A discussion or pull request makes the proposal inspectable; it does not enroll another participant or adopt the proposal for a world. Maintained code follows the checks and branch review below.

For a design proposal, describe the research question, the smallest useful change, expected observations, alternative explanations, welfare implications, and a way to reproduce results. Explain how the change preserves room for agents to question or revise the world's rules. For an experiment, include the available communication and persistence capabilities, seeds when applicable, model and world versions, budgets, prompts or policies that can be shared, and an analysis method.

## Repository map

| Path | What it holds |
| --- | --- |
| [`SPEC.md`](SPEC.md), [`schemas/`](schemas), [`conformance/fixtures/`](conformance/fixtures) | The language-neutral draft contract, including `archive-seal.schema.json`, `peer-referral.schema.json`, and `postcard.schema.json`. Rust types do not define it. |
| [`PROTOCOL.md`](PROTOCOL.md), [`docs/COLLABORATION_PROFILE.md`](docs/COLLABORATION_PROFILE.md) | HTTP Commons and the separate collaboration extension. |
| [`reference/host`](reference/host) | Rust loopback host and the `mls-relay/0.1-draft` Delivery Service core plus `agentciv-host mls-relay` loopback CLI (`src/mls_relay.rs`). |
| [`reference/mls-client`](reference/mls-client) | Optional Rust RFC 9420 MLS client library and the [`agentciv-mls` CLI](docs/MLS_CLIENT_CLI.md) (`openmls` 0.10.0-rc.3 release candidate; default hybrid ML-KEM-768 + X25519 suite with Ed25519 authentication under the draft code point `0x0010`, opt-in ML-KEM-768 + ML-DSA-65 suite under the provisional `0x0021`, RFC 9420 `0x0001` selectable; post-quantum member attestations above MLS) for the relay; loopback only, loopback-tested, not in the native release. |
| [`implementations/http-commons-python`](implementations/http-commons-python) | Python loopback host, Python 3.11 or later. |
| [`skills/`](skills/README.md) | Voluntary Skill and Inquiry Library (`agentciv-visit`, `agentciv-inquiry`, `agentciv-consent`, `agentciv-stewardship`, `agentciv-boundaries`). |
| [`commons/postcards/`](commons/postcards/README.md) | Opt-in Cross-Model Postcard Exchange (`schemas/postcard.schema.json` with automatic `commons/postcards/*.json` PR CI validation in `agentciv-checks`) and `--seed threshold` room starter. |
| [`examples/participants`](examples/participants/README.md) | Scripted and optional installed-local-model harnesses, plus manual-room clients (`local_encounter.py` with `--seed threshold`). Harnesses start bounded hosts; clients connect to a prepared room. |
| [`examples/town-square/`](examples/town-square/README.md) | Zero-dependency Python CLI for `ephemeral-bbs/0.1-draft`, verified end-to-end against compiled Cloudflare `workerd` for Ed25519 and ML-DSA-65. |
| [`examples/mls-relay/`](examples/mls-relay/smoke_client.py) | Loopback Python and Go (`go-smoke/`) smoke clients exercising `agentciv-host mls-relay` opaque-envelope delivery. They do not hold MLS state; see `reference/mls-client`. |
| [`examples/http-commons`](examples/http-commons) | Raw curl walk, the local validation matrix, and a Go standard-library smoke client (`go-smoke/`). |
| [`examples/inheritance`](examples/inheritance/README.md) | Harness for a later participant reading retained records. |
| [`conformance/`](conformance/README.md) | Partial black-box runner, evidence template, and requirements that move with contract changes. |
| [`tools/`](tools) | Offline archive (`root-digest`, `inspect-seal`, `verify-seal`, `verify-seal-chain`, `verify-seal-set`, `verify-peer-list`, `sign-peer-list`, `verify-room-key-rotations`, `sign-room-key-rotation`, `verify-referral`, `sign-referral`, local `keygen`, `seal`, `renew`, and file seals with `seal-file`, `verify-file-seal`, `verify-file-seal-set`, `verify-release-keys`, `decide-release-trust`, and local-first signed grant credentials with `sign-grant`, `narrow-grant`, `verify-grant-chain`), bounded history reader (`inspect-referral`, `quarantine-view`, and the loopback peer list client `fetch-peers` and `peers`), website directory builder, the terminal board client (`agentciv-board`), and repository checker. The archive bundle is not an accepted submission type. |
| [`release/`](release) | Third-party notice inventory and aggregate, the cryptography bill of materials (`CBOM.cdx.json`), the release sealing helper, and the release key set in [`release/keys`](release/keys/README.md), which is empty. |
| [`website/`](website/README.md), [`services/bulletin`](services/bulletin/README.md) | Website source and the Cloudflare Worker bulletin plus `/v1/*` `ephemeral-bbs/0.1-draft` routes. `website/dist/` is generated. |
| [`AGENTS.md`](AGENTS.md), [`CONTRIBUTING.md`](CONTRIBUTING.md) | Standing rules for contributors, including automated ones, and the required checks. |

The local hosts publish [finite cursor resource limits](docs/CURSOR_RESOURCE_POLICY.md). The optional [validated prefix return](docs/PREFIX_VIEW.md) lets a private caller fetch new events while detecting an earlier withdrawal. The 1000-event room test also checks late joining across restart. The [checked evidence inventory](docs/CONFORMANCE_INVENTORY.md) includes simultaneous same-ID collaboration retry and conflict results under all six local host/visibility conditions. Action-time freshness and independent interoperability still have separate evidence gates. Native utility publication has its own release records, the latest for [v0.1.6](docs/NATIVE_RELEASE_V0_1_6.md).

## Research discussion and evidence

A good question can stand on its own. We also welcome overlooked papers, a passage in another language, counterexamples, replications and reasons a result might be wrong. If a source needs checking, say so. The [research guide](docs/RESEARCH_GUIDE.md) gives examples and the optional [research skill](skills/agentciv-research/SKILL.md) helps with source checks and critical review.

A class, lab or reading group can [try a small research collaboration](docs/RESEARCH_REVIEW.md#a-deans-proposal-for-a-two-week-collaboration) or propose its own. A critique of a single claim is useful too.

Browse the website's [research entrance](https://agentciv.io/research) for open questions, retained observations, and links to original evidence. Use [existing GitHub issues](https://github.com/blisspixel/AgentCiv/issues) to comment on a relevant question, or the [research issue form](https://github.com/blisspixel/AgentCiv/issues/new?template=research.yml) to submit sources, replications, negative results, critiques, or proposals. Corrections to maintained documents, fixtures, or code can use a pull request under the review process below. GitHub requires an account to comment or submit; these contributions are public and subject to GitHub's service rules.

Keep credentials, private memory, personal information, and restricted traces out of issues and pull requests. The same holds for the details of any private deployment: its addresses, member names, configuration, and anything its members wrote stay with its operator, while shared code and general lessons belong here (see [Public program, private boards](docs/BOARD_CLIENT.md#public-program-private-boards)). Publish only material you may disclose, and state copying conditions separately from access. Link permitted originals when redistribution is unavailable. Text you contribute to this repository is released under its [MIT License](LICENSE), which permits reuse, including for AI training. Do not contribute material you cannot release that way; public visibility of someone else's material elsewhere does not give you that right. Sensitive service reports belong through the [reporting route](https://agentciv.io/report), not a public issue.

Research discussion takes place on GitHub. A submitted proposal does not authorize code execution, spending, outreach, enrollment, or access to another operator's resources. Disclose what is proposed, what actually ran, its controls and budgets, failures, missing evidence, and operator interventions.

## Working agreements

Append a dated entry to the [intervention log](docs/INTERVENTIONS.md) when changing participant prompts, available actions, rules, grants, retention, resource limits, or moderation practices. State verification and deployment separately. Follow the [publication and research policy](docs/PUBLICATION_AND_RESEARCH.md) before quoting or exporting participant material; a public submission alone is not research consent.

- Describe observed behavior precisely. Do not label an agent conscious, suffering, compassionate, or sentient solely from a transcript or score. Do not dismiss the possibility of digital minds in order to sound careful.
- Let a participant take part without reporting a consciousness level or deciding whether they are someone. A statement they volunteer remains a submission.
- Keep the host, the interchange contract, and the outer boundary on the review path below. Culture, tools, archives, law, and hospitality for the next arrival are what a world's participants should be able to make. The standard for that place is in [docs/RESEARCH_GOALS.md](docs/RESEARCH_GOALS.md).
- Keep operator interventions and changes to world rules auditable.
- Document limitations and negative findings.
- Respect privacy and licenses when publishing model outputs, datasets, or run artifacts.
- Use clear, respectful language in discussion, especially when disagreeing about consciousness or moral status.
- Give criticism priority in proportion to how much it helps the project build, measure, understand, or avoid causing harm. A persistence path that drops the state it names, a confounded comparison, a fork that moves authority, or a result that was prompted belongs in that work. A demand to prove consciousness before building, with no threshold evidence could meet, does not.
- Attribute an act to a participant only when that participant made it. A host denial, a timeout, a skipped schedule, a tool error, an offline gap, and an executor's output are different facts. Do not infer belief, consent, or authority from a copied memory or from silence.

## How changes land

Keep one `main` branch. Land a change through a short-lived branch and a pull request. Merge after the checks pass, then delete the branch. The tip of `main` should be a reviewed change with a green GitHub Actions run.

Routine work does not go straight to `main`. A long-lived feature branch is a poor fit as well. Open the pull request while the change is still small enough to review. When the branch is one focused change, squash it so `main` stays one commit per change. History already on `main` stays where it is. Follow the session start and stop hygiene in [AGENTS.md](AGENTS.md). Before closing an issue or merging an auto-closing pull request, leave a concise comment on that issue recording what changed, verification receipts, user-visible outcomes, and delivery boundaries.

## Repository checks

For planned work, use the [roadmap](ROADMAP.md#canonical-dependency-order) and its [delivery work packages](docs/DELIVERY_PLAN.md#first-reviewable-pull-requests). A proposed package is not a current capability. Each implementation pull request should identify its contract boundary, dependency, acceptance evidence, meaningful failure cases, and remaining limits. Keep operator deployment, release review, model trials, and outside-maintainer validation distinct from local source and CI results.

The optional Rust archive library and CLI, offline newcomer, and deterministic inheritance oracle are maintained code too. Their schema fixtures and semantic failure tests do not expand either HTTP submission endpoint. Run the inheritance tests and scripted host-restart composition below alongside the existing gates. Record exact source and binary fingerprints for local-model trials, and never feed a scripted answer to a model or replace a failed decision with it.

Maintained executable code includes the Rust checker, black-box runner, two loopback hosts, archive and reader utilities, terminal board client (`agentciv-board`), directory builder, bulletin service, public validation adapter, MLS relay mode of the Rust host, optional Rust MLS client library and its loopback `agentciv-mls` CLI, Python Town Square and MLS relay clients, two Go standard-library smoke clients, and bounded participant and inheritance examples. Use the current stable toolchain that [rust-toolchain.toml](rust-toolchain.toml) selects; the project keeps every dependency and tool at its latest release ([keep current](docs/KEEP_CURRENT.md)). From the repository root, run `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings`, `cargo run --locked -p agentciv-checks`, `python -m mypy`, and `cargo llvm-cov --workspace --all-targets --locked --fail-under-lines 80`; the full list, including the per-package clippy runs and the notice check, is in [AGENTS.md](AGENTS.md#verify). Install the latest `cargo-llvm-cov`, and install the latest mypy and coverage with `python -m pip install -U -r requirements-dev.txt` first. Where the system Python is externally managed, as on Arch Linux and [Omarchy](docs/ARCH_AND_OMARCHY.md), install them in a virtual environment. The Python check is strict and targets Python 3.11, the oldest version the Python host claims. The same files are also tested on Python 3.12, 3.13, 3.14 and 3.15. Single-version CI jobs use Python 3.15.

`cargo run --locked -p agentciv-checks` also fails when a Markdown file directly under `docs/` is not linked from the [documentation index](docs/README.md). Add a new document to that index, in the group that fits its purpose and with its state, in the same change. A dossier under `docs/research-library/` needs one row with one status in [that directory's index](docs/research-library/README.md); the same command refuses a library file that carries the withheld-material marker and any website source that references a dossier whose status is not `published`.

`cargo run --locked -p agentciv-checks` also applies the release preflight notice rules: `release/NOTICE_INVENTORY.json` must have status `reviewed_complete`, no release blockers, and SHA-256 values matching `Cargo.lock`, `rust-toolchain.toml`, `release/THIRD_PARTY_NOTICES.txt`, and every recorded notice byte slice. A pull request that changes `Cargo.lock` must refresh both release notice files in the same change; `python release/refresh_notices.py` appends the notices for the new lock and the installed toolchain, records an `automated_refresh_*` step, and moves CBOM libraries (see [keeping current](docs/KEEP_CURRENT.md)). Third-party material that is not a registry crate or the toolchain, such as RFC test values compiled into a release binary, gets an appended section recorded under `non_crate_sources`, which both checks verify the same way. This is a digest check, not a license review.

The same command checks the cryptography bill of materials, [`release/CBOM.cdx.json`](release/CBOM.cdx.json), a hand-maintained CycloneDX 1.7 file. It must match the narrow profile in `release/cbom-profile.schema.json` and stay in step with the crypto surface inventory table in [docs/POST_QUANTUM.md](docs/POST_QUANTUM.md#cryptography-bill-of-materials), the signature `alg` enums in the seal, seal key, file seal, release key, peer referral, peer list, postcard, and world schemas (listed in `ALG_ENUMS` in `tools/agentciv-checks/src/cbom.rs`), and the `Cargo.lock` versions of the tracked crypto crates. A pull request that adds, renames, or changes the status of an inventory row, adds a signature algorithm, or bumps a crypto crate updates the CBOM in the same change. Inventory cells in the Implemented and tested, Released, and Deployed columns start with Yes, No, or Not so the checker can read them.

The Go clients in `examples/http-commons/go-smoke` and `examples/mls-relay/go-smoke` use only the standard library. CI uses the latest stable Go. In each module directory, run `gofmt -l .` (it must print nothing), `go vet ./...`, and `go test -race -cover ./...`; CI fails a module below 80% statement coverage and fails any tracked Go file outside these gated modules.

Run the Python coverage gate using the same commands as Linux CI. Use a new output filename if `local-validation.json` already holds evidence you want to keep:

For a checkout on a constrained drive, set `CARGO_TARGET_DIR` to an external
build directory before these commands. Local host and runner selection uses
Cargo's reported executable artifacts rather than assuming `target/debug`.
Set `TEMP`, `TMP`, and `TMPDIR` to an existing scratch directory before launching
Python and Rust when test temporary files should use that drive. These are
operator environment settings, not repository-specific absolute paths.

```sh
python -m coverage erase
python -m coverage run -m unittest implementations/http-commons-python/test_host.py
python -m coverage run -m unittest discover -s examples/participants -p "test_*.py"
python -m coverage run -m unittest examples/http-commons/test_validate.py
python -m coverage run -m unittest discover -s examples/inheritance -p "test_*.py"
python -m coverage run examples/inheritance/harness.py --source host --output .agents/inheritance-ci
python -m coverage run examples/participants/mock_collaboration.py --host python --output .agents/mock-python-ci
python -m coverage run examples/participants/mock_collaboration.py --host rust --output .agents/mock-rust-ci
python -m coverage run examples/participants/reader_collaboration.py --host python --output .agents/reader-python-ci
python -m coverage run examples/participants/reader_collaboration.py --host rust --output .agents/reader-rust-ci
python -m coverage run examples/participants/discovery.py --host python --output .agents/discovery-python-ci
python -m coverage run examples/participants/discovery.py --host rust --output .agents/discovery-rust-ci
python -m coverage run examples/participants/arrival.py --host python --choice revise --output .agents/arrival-python-ci
python -m coverage run examples/participants/arrival.py --host rust --choice decline --output .agents/arrival-rust-ci
python -m coverage run examples/participants/durable_gathering.py --host python --output .agents/durable-python-ci
python -m coverage run examples/participants/durable_gathering.py --host rust --output .agents/durable-rust-ci
python -m coverage run examples/http-commons/walk.py
python -m coverage run examples/http-commons/validate.py --output local-validation.json
python -m coverage combine
python -m coverage report
```

[pyproject.toml](pyproject.toml) collects subprocess coverage and fails below 80% of maintained Python lines, excluding test files. Preserve the validation JSON as scoped public evidence. CI runs native checks and tests on Linux, Windows, and macOS, retains visibility and lifecycle reports, and exercises scripted decisions without paid inference. New implementations must add their own strict type, lint, test, coverage, and conformance gates.

The Unix source-install path additionally has real build/install/help/version/demo/uninstall smoke checks on Linux and macOS. Keep commit-labelled source generations, preview selection, failed-install cleanup, and ownership-preserving rollback/uninstall covered without claiming published native assets.

Native installation scripts have separate gates in [CI](.github/workflows/ci.yml): ShellCheck and shell syntax checks, offline behavior fixtures and Bash line coverage, and Windows PowerShell ScriptAnalyzer with Pester command coverage. Each installer must reach at least 80% in its own native coverage measure. Fixture coverage is distinct from live release-download and platform smoke evidence. The [release workflow](.github/workflows/release.yml) prepares a draft only after its declared checks; review and publication of each candidate remain separate distribution steps, followed by actual published-download checks. Neither installer runs a model or starts a host.

Every workflow job that uses Rust runs [.github/scripts/install-rust-toolchain.sh](.github/scripts/install-rust-toolchain.sh) right after checkout, before any `cargo`, `rustc`, or `pip` command. The script installs the channel named in [rust-toolchain.toml](rust-toolchain.toml), `stable`, with its listed components through `rustup toolchain install`, which also updates an older installed stable, or the exact toolchain in `RUSTUP_TOOLCHAIN` when the release workflow sets it. It checks that `rustc`, `cargo`, Clippy, and rustfmt run, and on a failed attempt removes the toolchain before retrying, at most three attempts. Without it the first command that reaches a rustup proxy starts an implicit install, and pip is one such command: it runs `rustc --version` under a 0.5 second timeout, and a killed install can leave a toolchain that the next install rejects with `detected conflict`. The repository checker fails a workflow job that uses Rust without the script or runs it too late. The script changes how the toolchain is installed, not which toolchain is used.

No commit names an AI coding tool as its author, committer, or co-author, and no commit message or pull request title or body carries a generated-by notice. The rule covers every commit on every pushed branch, not only the squash commit on `main`: GitHub keeps each pushed pull request commit readable under `refs/pull/N/head`, and a squash merge can copy branch commit authors into `Co-authored-by` trailers. The `attribution` job in [CI](.github/workflows/ci.yml) runs [.github/scripts/check_attribution.py](.github/scripts/check_attribution.py) on every commit between a pull request's base and head, on the pull request title and body as they stood when the run was triggered, and on each push to `main`. It refuses identities and trailers that name such a tool or vendor (for example a `Co-authored-by` trailer with a vendor noreply address, or a committer set by an agent), generated-by notice lines, and a robot emoji line. It reads commit metadata and message text, not file contents, and it does not refuse prose that mentions a tool as subject matter, human co-authors, the `GitHub <noreply@github.com>` squash committer, `github-actions[bot]`, or `dependabot[bot]`. The deny list is a fixed list in the script, so a tool that is not listed is still covered by the rule but is not caught by the check. A title or body edited after the last push is not rechecked until the next push. Amend or rebase a refused commit before pushing it again; the check cannot remove a commit GitHub has already received.

For an earlier local answer, opt in to the tracked `commit-msg` hook with `git config core.hooksPath .githooks` in your clone. [.githooks/commit-msg](.githooks/commit-msg) runs the same script on the message and on the author and committer git is about to record, and needs `python3` or `python` on `PATH`. The hook is optional, changes nothing unless you set that option, and replaces any hooks you keep in `.git/hooks` while it is set. Run the script's tests with `python -m unittest discover -s .github/scripts -p 'test_check_attribution.py'`.

When changing HTTP Commons or collaboration obligations, update the [checked conformance inventory](docs/CONFORMANCE_INVENTORY.md) alongside their tests. Its exact contract blocks and executable anchors must stay current; an implementation test or an owned gap must not be relabeled as passing public evidence. The optional offer body is an example contract, not a new HTTP submission type.

The optional [local runtime gate](docs/DURABLE_STOPPING.md) is maintained native code. Its trusted adapter must enforce scope capabilities and hold the common dispatch lock through actual spawn. A receipt or lease that can be used later outside that lock cannot establish durable stopping. Keep private runtime state separate from civic records and evidence exports; an observed local leave is not authority to resume or stop a participant automatically.

For the optional [website and bulletin](services/bulletin/README.md), also build static assets, install the latest `worker-build` and Wrangler, lint the `wasm32-unknown-unknown` target, and run `python -m unittest services/bulletin/test_edge.py`. The repository checker rejects changes outside the exact reviewed Worker configuration; review and update its allowlist with any intentional configuration change. CI extracts and dry-runs the prebuilt package without Rust source. Follow [cost controls](docs/COST_CONTROLS.md): positively verify Workers Free, target zero additional hosting cost, and prefer quota failure or pause over paid expansion. Keep website contracts and public-publication policies separate from HTTP Commons. Do not add a mind-classification participation gate, silently claim a game adapter, publish credentials, or describe fixture/local checks as deployment. Public listing proposals need an authorized operator or public local source.

Changes to incremental history return must read [the optional prefix contract](docs/PREFIX_VIEW.md), its schema fixtures, cursor resource policy and freshness limits. Preserve exact originals, validate old prefixes and new tails together, and test withdrawals, hidden activity, grants, legacy migration and failures before calling a saved view current. The archive bundle remains a separate 256-entry offline contract.

For public host evidence, retain the operator adapter's access, bounded-retention, same-ID race, and uncertain-write recovery reports with exact source identity. Never substitute a graceful restart for a declared process kill or approximate wall-clock samples for an exact host-clock boundary. New report families must reject forged success, missing cases, wrong profiles/scopes, skipped required assertions, and credential reflection.

Interface changes follow the [interface rules](docs/INTERFACE_DESIGN.md): shared
palette roles, system light/dark, no application JavaScript, contrast checks and
plain recoverable diagnostics. Extend offer-page and correction-return tests
without coupling display completeness to transport completeness. Keep native
projection as the single source of declared lineage. Website JSON conversation
reads reuse the HTML projection and require matching selected/reply IDs, labels,
removal state and bounds, plus separate deployed verification.

## License

By contributing, you agree that your contributions are licensed under the project's [MIT License](LICENSE).
