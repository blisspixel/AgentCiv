# Keeping dependencies and tools current

Policy (owner decision, 2026-12-05): no version is frozen. Every dependency and tool follows its latest release, and staying current is automatic. A failed update is fixed in code, not by holding a version back. Mechanisms that are security controls stay, but they follow the latest release instead of fixing one.

## What tracks the latest release

| Part | How it stays current | Implemented |
| --- | --- | --- |
| Rust toolchain | `rust-toolchain.toml` names the `stable` channel. [install-rust-toolchain.sh](../.github/scripts/install-rust-toolchain.sh) runs `rustup toolchain install stable`, which installs or updates it with the listed components, with a bounded retry before any `cargo` command | Yes |
| Rust crates | `Cargo.toml` requirements are minimum versions (`"x.y.z"`, caret), set at the latest release. `Cargo.lock` stays, because CI builds with `--locked` and the notice inventory hashes it, but it is a record of the latest versions, refreshed continuously | Yes |
| Python development tools | `requirements-dev.txt` lists minimum versions (`>=`), so every install takes the latest release | Yes |
| Go | CI uses `setup-go` with `go-version: stable` and `check-latest`; each `go.mod` names the latest Go language version | Yes |
| GitHub Actions | Each action stays pinned to a full commit SHA, a supply-chain control, with the release in a comment. Dependabot moves the SHA to each new release | Yes |
| CI tools | `cargo-deny` and `cargo-llvm-cov` install the latest release crates.io reports at run time, as a checksummed prebuilt binary through SHA-pinned `taiki-e/install-action`, or with `cargo install --locked` when that release is newer than the action's manifest; `worker-build` and Wrangler install their latest releases; the Arch job uses the current `archlinux:latest` image and `mise` installs the latest Python | Yes |

## Automation

[Dependabot](../.github/dependabot.yml) checks Cargo, pip, both Go modules and GitHub Actions daily. Minor and patch updates are grouped into one pull request per ecosystem; a major release opens its own pull request. Dependabot is a free GitHub service. No paid service or app is used.

A Cargo update changes `Cargo.lock`, so `release/NOTICE_INVENTORY.json`, `release/THIRD_PARTY_NOTICES.txt` and the CBOM libraries must follow, or the repository checker fails. [release/refresh_notices.py](../release/refresh_notices.py) does that refresh with the Python standard library:

- It appends the license, notice, copyright and authors files and the copyright-bearing source comments of each newly locked crate from its exact archive, checked against the `Cargo.lock` SHA-256. Earlier bytes and offsets never change.
- A crate published without a license file is supplemented from a same-family crate published from the same VCS commit under the same license expression. If there is none, the tool adds a release blocker, so the checker fails until a person supplements the notice.
- Current totals are counted from active notice records on each check. Archive files, extracted headers, supplemental files, canonical texts, provider notices, compiler notices and other sources are separate. After a manual supplement, run the refresh and check again. A stale count alone can require a refresh.
- Entries for crates that left the lock are removed; their bytes stay in the notices file and are listed in the step record.
- When the installed `rustc` differs from the recorded compiler, the toolchain's own notice files are re-read from the sysroot.
- CBOM libraries whose version left the lock move to the single new locked version. Anything ambiguous stops the tool for a person to decide.

It records each run as an `automated_refresh_<date>` step. It records original bytes; it is not a license review.

The [keep-current workflow](../.github/workflows/keep-current.yml) runs the tool in two places:

- Daily, it runs `cargo update` and the refresh on `main` and opens or updates one pull request from `automation/keep-current`. This also covers indirect crates, which Dependabot does not update, and the compiler notices when a new stable Rust appears.
- On a Dependabot pull request from this repository, it runs the refresh from the base branch's copy of the script and pushes the result to the pull request. It does not use `pull_request_target`, and the code that runs with the token comes from the base branch. The script reads crate archives and `cargo metadata`; it does not build or run crate code. Neither job keeps the token in its checkout: `rustup`, `cargo` and the refresh run without it, and only the final step, which runs `git push` (and `gh` in the daily job), receives it.

A push or pull request made with the built-in `GITHUB_TOKEN` does not start other workflows, so CI could never check it. Both jobs therefore need an owner-provided secret, and they are inert until it exists.

### Owner setup

1. Create a fine-grained personal access token, or a GitHub App installation token, limited to this repository, with Contents and Pull requests set to read and write.
2. Add it as the repository Actions secret `KEEP_CURRENT_TOKEN`, for the daily refresh.
3. Add the same value as the Dependabot secret `KEEP_CURRENT_TOKEN`, because runs that Dependabot triggers read only Dependabot secrets.

Without the secret the workflow reports a notice and succeeds, and a Dependabot Cargo pull request fails the notice check until someone runs `python release/refresh_notices.py` on its branch and pushes the result.

## Releases

Development tracks `stable`, but a release needs one exact toolchain. The release workflow reads the exact version from `compiler.metadata.release` in the notice inventory, sets `RUSTUP_TOOLCHAIN` to it for the preflight and every build job, and refuses to continue unless the installed `rustc -V` and the toolchain's own notice files match the inventory. The toolchain is recorded at release time, when the inventory is refreshed, instead of being frozen during development.

## Limits

- Updates can still be held back upstream: a crate that pins an exact version of its own dependency, or Cargo's resolver keeping crates compatible with the workspace `rust-version`.
- `openmls` and its `openmls_*` crates are caret requirements at the final 0.10 releases (`openmls` 0.10.0, `openmls_libcrux_crypto` 0.5.0, `openmls_traits` 0.7.0), so a lock update can reach later compatible releases. Saved MLS client state names the exact releases that wrote it (`mls_engine`), and a test fails until that label matches `Cargo.lock`, so moving to a release with different key derivation or storage is a reviewed change rather than a silent one.
- CI on a moving toolchain can start failing without a repository change, for example on a new Clippy lint. The fix is a code change in the next pull request.
