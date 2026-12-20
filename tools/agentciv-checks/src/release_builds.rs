//! Release build checks for the native release and audit workflows.
//!
//! The archive, reader and board binaries ship with the
//! `pq-seal` feature. Each must be built and tested in its own cargo invocation
//! so cargo feature unification does not enable `pq-seal` on the copy of the
//! archive library linked into the host or the conformance runner, and each
//! built binary must be checked to report the feature on. The audit workflow
//! must build what the release ships, and the release draft notes must not carry
//! an operator checklist sentence.

use std::fs;
use std::path::Path;

use crate::CheckResult;

const RELEASE_WORKFLOW: &str = ".github/workflows/release.yml";
const AUDIT_WORKFLOW: &str = ".github/workflows/native-audit.yml";
const FEATURE: &str = "pq-seal";
/// Each package that ships with `pq-seal`, and the text its built binary must be
/// checked to print. The archive pretty-prints `inspect-seal`; the reader prints
/// its peer view compactly. Board reports the linked request signer.
const SHIPPED: [(&str, &str); 3] = [
    ("agentciv-archive", "\"pq_seal_feature_enabled\": true"),
    ("agentciv-reader", "\"pq_seal_feature_enabled\":true"),
    ("agentciv-board", "\"composite_request_signing\":true"),
];
const STALE_NOTES: &str = "Enable immutable releases";
const RECORD_PATH: &str = "docs/NATIVE_RELEASE_V";

struct CargoCommand {
    line: usize,
    subcommand: String,
    tokens: Vec<String>,
}

impl CargoCommand {
    fn packages(&self) -> Vec<&str> {
        let mut pkgs = Vec::new();
        let mut i = 0;
        while i < self.tokens.len() {
            let token = self.tokens[i].as_str();
            if (token == "-p" || token == "--package") && i + 1 < self.tokens.len() {
                pkgs.push(self.tokens[i + 1].as_str());
                i += 2;
                continue;
            }
            if let Some(val) = token
                .strip_prefix("-p=")
                .or_else(|| token.strip_prefix("--package="))
                .or_else(|| token.strip_prefix("-p").filter(|rest| !rest.is_empty()))
            {
                pkgs.push(val);
            }
            i += 1;
        }
        pkgs
    }

    fn is_workspace(&self) -> bool {
        self.tokens
            .iter()
            .any(|token| token == "--workspace" || token == "--all")
    }

    fn enables_feature(&self) -> bool {
        self.tokens
            .windows(2)
            .any(|pair| matches!(pair[0].as_str(), "--features" | "-F") && pair[1] == FEATURE)
            || self.tokens.iter().any(|token| {
                token == &format!("--features={FEATURE}")
                    || token == &format!("-F={FEATURE}")
                    || token == &format!("-F{FEATURE}")
            })
    }

    fn requests_features(&self) -> bool {
        self.tokens.iter().any(|token| {
            token == "-F"
                || token.starts_with("-F")
                || token.starts_with("--features")
                || token == "--all-features"
                || token.contains(FEATURE)
        })
    }

    fn is_native_release_build(&self) -> bool {
        self.subcommand == "build"
            && (self
                .tokens
                .windows(2)
                .any(|pair| pair[0] == "--profile" && pair[1] == "native-release")
                || self
                    .tokens
                    .iter()
                    .any(|token| token == "--profile=native-release"))
    }
}

fn is_env_assignment(token: &str) -> bool {
    let Some((name, _)) = token.split_once('=') else {
        return false;
    };
    !name.is_empty()
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
        && !name.as_bytes()[0].is_ascii_digit()
}

fn split_shell_segments(line: &str) -> Vec<&str> {
    let mut segments = Vec::new();
    let mut start = 0usize;
    let bytes = line.as_bytes();
    let mut i = 0usize;
    let mut in_single = false;
    let mut in_double = false;
    while i < bytes.len() {
        match bytes[i] {
            b'\'' if !in_double => in_single = !in_single,
            b'"' if !in_single => in_double = !in_double,
            b';' if !in_single && !in_double => {
                segments.push(&line[start..i]);
                start = i + 1;
            }
            b'&' if !in_single && !in_double && bytes.get(i + 1) == Some(&b'&') => {
                segments.push(&line[start..i]);
                i += 1;
                start = i + 1;
            }
            b'|' if !in_single && !in_double => {
                segments.push(&line[start..i]);
                if bytes.get(i + 1) == Some(&b'|') {
                    i += 1;
                }
                start = i + 1;
            }
            _ => {}
        }
        i += 1;
    }
    segments.push(&line[start..]);
    segments
}

fn cargo_commands(text: &str) -> Vec<CargoCommand> {
    let mut logical_lines: Vec<(usize, String)> = Vec::new();
    let mut current: Option<(usize, String)> = None;
    for (index, raw) in text.lines().enumerate() {
        let line_number = index + 1;
        let trimmed_end = raw.trim_end();
        if let Some(continued) = trimmed_end.strip_suffix('\\') {
            match current.as_mut() {
                Some((_, buf)) => {
                    buf.push(' ');
                    buf.push_str(continued.trim());
                }
                None => current = Some((line_number, continued.to_owned())),
            }
        } else if let Some((start_line, mut buf)) = current.take() {
            buf.push(' ');
            buf.push_str(raw.trim());
            logical_lines.push((start_line, buf));
        } else {
            logical_lines.push((line_number, raw.to_owned()));
        }
    }
    if let Some(dangling) = current {
        logical_lines.push(dangling);
    }

    let mut commands = Vec::new();
    for (line_number, logical) in logical_lines {
        let trimmed = logical.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        for segment in split_shell_segments(trimmed) {
            let mut raw_tokens = segment.split_whitespace().peekable();
            // Skip leading env assignments (`RUSTFLAGS=...`), `env`, or `run:` prefix.
            if raw_tokens.peek().is_some_and(|t| *t == "-" || *t == "run:") {
                while raw_tokens.peek().is_some_and(|t| *t == "-" || *t == "run:") {
                    raw_tokens.next();
                }
            }
            while raw_tokens
                .peek()
                .is_some_and(|t| *t == "env" || is_env_assignment(t))
            {
                raw_tokens.next();
            }
            if raw_tokens.next() != Some("cargo") {
                continue;
            }
            while raw_tokens.peek().is_some_and(|t| t.starts_with('+')) {
                raw_tokens.next();
            }
            let Some(subcommand) = raw_tokens.next() else {
                continue;
            };
            if !matches!(subcommand, "build" | "test") {
                continue;
            }
            let mut tokens = vec!["cargo".to_owned(), subcommand.to_owned()];
            tokens.extend(raw_tokens.map(str::to_owned));
            commands.push(CargoCommand {
                line: line_number,
                subcommand: subcommand.to_owned(),
                tokens,
            });
        }
    }
    commands
}

fn check_shipped_builds(name: &str, text: &str) -> Vec<String> {
    let mut issues = Vec::new();
    let mut release_build = [false; SHIPPED.len()];
    let mut tested = [false; SHIPPED.len()];
    for command in cargo_commands(text) {
        let packages = command.packages();
        let workspace = command.is_workspace();
        let mut shipped_here = false;
        for (index, (package, _)) in SHIPPED.iter().enumerate() {
            if !packages.contains(package) && !workspace {
                continue;
            }
            shipped_here = true;
            if !command.enables_feature() {
                issues.push(format!(
                    "{name}:{}: cargo {} of {package} must pass `--features {FEATURE}`",
                    command.line, command.subcommand
                ));
            }
            if workspace || packages.len() != 1 {
                issues.push(format!(
                    "{name}:{}: cargo {} of {package} must be its own invocation so other packages keep the default archive library features",
                    command.line, command.subcommand
                ));
            }
            if command.enables_feature() && !workspace && packages.len() == 1 {
                release_build[index] |= command.is_native_release_build();
                tested[index] |= command.subcommand == "test";
            }
        }
        if !shipped_here && command.requests_features() {
            issues.push(format!(
                "{name}:{}: only the separate agentciv-archive, agentciv-reader and agentciv-board invocations may request cargo features",
                command.line
            ));
        }
    }
    let active_lines: Vec<&str> = text
        .lines()
        .filter(|line| !line.trim_start().starts_with('#'))
        .collect();
    for (index, (package, assertion)) in SHIPPED.iter().enumerate() {
        if !release_build[index] {
            issues.push(format!(
                "{name}: missing a native-release cargo build of {package} alone with `--features {FEATURE}`"
            ));
        }
        if !tested[index] {
            issues.push(format!(
                "{name}: missing a cargo test of {package} alone with `--features {FEATURE}`"
            ));
        }
        if !active_lines.iter().any(|line| line.contains(assertion)) {
            issues.push(format!(
                "{name}: must assert that the built {package} reports {assertion}"
            ));
        }
    }
    issues
}

fn check_draft_notes(name: &str, text: &str) -> Vec<String> {
    let mut issues = Vec::new();
    if text.contains(STALE_NOTES) {
        issues.push(format!(
            "{name}: draft release notes must not carry the operator checklist sentence `{STALE_NOTES} ...`"
        ));
    }
    if !text.contains(RECORD_PATH) {
        issues.push(format!(
            "{name}: draft release notes must point at the release record path {RECORD_PATH}X_Y_Z.md"
        ));
    }
    issues
}

/// Check that the release and audit workflows build the archive and the reader
/// with `pq-seal` in separate invocations and that draft notes point at the
/// release record.
pub fn check_release_builds(root: &Path) -> CheckResult<Vec<String>> {
    let release = fs::read_to_string(root.join(RELEASE_WORKFLOW))?;
    let audit = fs::read_to_string(root.join(AUDIT_WORKFLOW))?;
    let mut issues = check_shipped_builds(RELEASE_WORKFLOW, &release);
    issues.extend(check_draft_notes(RELEASE_WORKFLOW, &release));
    issues.extend(check_shipped_builds(AUDIT_WORKFLOW, &audit));
    Ok(issues)
}

#[cfg(test)]
mod tests {
    use super::*;

    const GOOD_BUILD: &str = "\
          cargo test --locked --target \"$TARGET\" -p agentciv-archive --features pq-seal
          cargo test --locked --target \"$TARGET\" -p agentciv-reader --features pq-seal
          cargo build --profile native-release --locked --target \"$TARGET\" -p agentciv-archive --features pq-seal
          cargo build --profile native-release --locked --target \"$TARGET\" -p agentciv-reader --features pq-seal
          cargo build --profile native-release --locked --target \"$TARGET\" -p agentciv-host
          grep -q '\"pq_seal_feature_enabled\": true' seal.json
          grep -q '\"pq_seal_feature_enabled\":true' peers.json
          cargo test --locked --target \"$TARGET\" -p agentciv-board --features pq-seal
          cargo build --profile native-release --locked --target \"$TARGET\" -p agentciv-board --features pq-seal
          grep -q '\"composite_request_signing\":true' board-build.json
";
    const GOOD_NOTES: &str = "printf 'Release record: docs/NATIVE_RELEASE_V%s.md' \"$record\"\n";

    fn write_repo(release: &str, audit: &str) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        let workflows = dir.path().join(".github/workflows");
        fs::create_dir_all(&workflows).unwrap();
        fs::write(workflows.join("release.yml"), release).unwrap();
        fs::write(workflows.join("native-audit.yml"), audit).unwrap();
        dir
    }

    fn issues_for(release: &str, audit: &str) -> Vec<String> {
        let dir = write_repo(release, audit);
        check_release_builds(dir.path()).unwrap()
    }

    #[test]
    fn real_repository_release_workflows_pass() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let issues = check_release_builds(&root).unwrap();
        assert!(issues.is_empty(), "{issues:?}");
    }

    #[test]
    fn separate_feature_build_and_record_notes_pass() {
        let release = format!("{GOOD_BUILD}{GOOD_NOTES}");
        assert_eq!(issues_for(&release, GOOD_BUILD), Vec::<String>::new());
    }

    #[test]
    fn missing_board_checks_fail_both_workflows() {
        for (line, reason) in [
            ("cargo test", "missing a cargo test"),
            ("cargo build", "missing a native-release cargo build"),
            ("grep", "must assert"),
        ] {
            let broken = GOOD_BUILD
                .lines()
                .filter(|x| !(x.trim_start().starts_with(line) && x.contains("board")))
                .collect::<Vec<_>>()
                .join("\n");
            let issues = issues_for(&format!("{broken}\n{GOOD_NOTES}"), &broken);
            assert_eq!(issues.len(), 2, "{issues:?}");
            for workflow in ["release.yml", "native-audit.yml"] {
                assert!(
                    issues.iter().any(|i| i.contains(workflow)
                        && i.contains("agentciv-board")
                        && i.contains(reason)),
                    "{issues:?}"
                );
            }
        }
    }

    #[test]
    fn missing_workflow_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        assert!(check_release_builds(dir.path()).is_err());
    }

    #[test]
    fn combined_archive_build_without_feature_is_reported() {
        let old = "\
          cargo test --locked --target \"$TARGET\" -p agentciv-archive -p agentciv-reader
          cargo build --profile native-release --locked --target \"$TARGET\" -p agentciv-archive -p agentciv-reader -p agentciv-host
";
        let issues = issues_for(&format!("{old}{GOOD_NOTES}"), GOOD_BUILD);
        assert!(
            issues.iter().all(|i| i.contains("release.yml")),
            "{issues:?}"
        );
        for package in ["agentciv-archive", "agentciv-reader"] {
            let about = |needle: &str| {
                issues
                    .iter()
                    .filter(|i| i.contains(package) && i.contains(needle))
                    .count()
            };
            assert_eq!(about("must pass `--features pq-seal`"), 2, "{issues:?}");
            assert_eq!(about("its own invocation"), 2, "{issues:?}");
            assert_eq!(about("missing a native-release cargo build"), 1);
            assert_eq!(about("missing a cargo test"), 1);
            assert_eq!(about("must assert"), 1);
        }
    }

    #[test]
    fn reader_left_at_default_features_is_reported() {
        // Isolate a reader regression with both other feature builds intact.
        let v015 = "\
          cargo test --locked --target \"$TARGET\" -p agentciv-archive --features pq-seal
          cargo test --locked --target \"$TARGET\" -p agentciv-reader
          cargo build --profile native-release --locked --target \"$TARGET\" -p agentciv-archive --features pq-seal
          cargo build --profile native-release --locked --target \"$TARGET\" -p agentciv-reader -p agentciv-host
          grep -q '\"pq_seal_feature_enabled\": true' seal.json
          cargo test --locked --target \"$TARGET\" -p agentciv-board --features pq-seal
          cargo build --profile native-release --locked --target \"$TARGET\" -p agentciv-board --features pq-seal
          grep -q '\"composite_request_signing\":true' board-build.json
";
        let issues = issues_for(&format!("{GOOD_BUILD}{GOOD_NOTES}"), v015);
        assert!(
            issues
                .iter()
                .all(|i| i.contains("native-audit.yml") && i.contains("agentciv-reader")),
            "{issues:?}"
        );
        assert!(
            issues
                .iter()
                .any(|i| i.contains(":2:") && i.contains("must pass `--features pq-seal`"))
        );
        assert!(
            issues
                .iter()
                .any(|i| i.contains(":4:") && i.contains("its own invocation"))
        );
        assert!(
            issues
                .iter()
                .any(|i| i.contains("missing a native-release cargo build"))
        );
        assert!(issues.iter().any(|i| i.contains("missing a cargo test")));
        assert!(
            issues.iter().any(
                |i| i.contains("must assert") && i.contains("\"pq_seal_feature_enabled\":true")
            )
        );
    }

    #[test]
    fn feature_unified_with_other_packages_is_reported() {
        let unified = "\
          cargo test --locked -p agentciv-archive --features pq-seal
          cargo test --locked -p agentciv-reader --features pq-seal
          cargo build --profile native-release --locked -p agentciv-archive -p agentciv-reader --features pq-seal
          cargo build --profile native-release --locked -p agentciv-host --features agentciv-archive/pq-seal
          cargo build --profile native-release --locked -p agentciv-conformance --all-features
          \"pq_seal_feature_enabled\": true
          \"pq_seal_feature_enabled\":true
          cargo test --locked --target \"$TARGET\" -p agentciv-board --features pq-seal
          cargo build --profile native-release --locked --target \"$TARGET\" -p agentciv-board --features pq-seal
          grep -q '\"composite_request_signing\":true' board-build.json
";
        let issues = issues_for(&format!("{GOOD_BUILD}{GOOD_NOTES}"), unified);
        assert!(
            issues.iter().all(|i| i.contains("native-audit.yml")),
            "{issues:?}"
        );
        assert_eq!(
            issues
                .iter()
                .filter(|i| i.contains(":3:") && i.contains("its own invocation"))
                .count(),
            2
        );
        assert!(
            issues
                .iter()
                .any(|i| i.contains(":4:") && i.contains("may request cargo features"))
        );
        assert!(
            issues
                .iter()
                .any(|i| i.contains(":5:") && i.contains("may request cargo features"))
        );
        assert_eq!(
            issues
                .iter()
                .filter(|i| i.contains("missing a native-release cargo build"))
                .count(),
            2
        );
        assert!(!issues.iter().any(|i| i.contains("missing a cargo test")));
    }

    #[test]
    fn stale_draft_notes_sentence_and_missing_record_are_reported() {
        let release = format!(
            "{GOOD_BUILD}printf 'No OS code-signing claim. Enable immutable releases before publishing this reviewed draft.'\n"
        );
        let issues = issues_for(&release, GOOD_BUILD);
        assert_eq!(issues.len(), 2, "{issues:?}");
        assert!(issues[0].contains("operator checklist sentence"));
        assert!(issues[1].contains("release record path"));
    }

    #[test]
    fn non_cargo_lines_are_ignored() {
        let commands = cargo_commands(
            "echo cargo build -p agentciv-archive\n  cargo run -p x\n  cargo test -p y\n",
        );
        assert_eq!(commands.len(), 1);
        assert_eq!(commands[0].line, 3);
        assert_eq!(commands[0].packages(), vec!["y"]);
    }

    #[test]
    fn env_prefixed_chained_continued_equals_flags_workspace_and_commented_assertions_are_caught() {
        let tricky = "\
          RUSTFLAGS=-Dwarnings cargo +stable build --profile=native-release --locked -p=agentciv-host -F pq-seal
          cargo build --locked -pagentciv-host -Fpq-seal
          echo ok && cargo build --locked --workspace --features=pq-seal
          cargo build --locked --all --features=pq-seal
          cargo build --locked \\
            --package=agentciv-archive
          # grep -q '\"pq_seal_feature_enabled\": true' seal.json
          # grep -q '\"pq_seal_feature_enabled\":true' peers.json
";
        let issues = issues_for(&format!("{GOOD_BUILD}{GOOD_NOTES}"), tricky);
        assert!(
            issues
                .iter()
                .filter(|i| i.contains("may request cargo features"))
                .count()
                >= 2,
            "{issues:?}"
        );
        assert!(
            issues
                .iter()
                .filter(|i| i.contains("its own invocation"))
                .count()
                >= 2,
            "{issues:?}"
        );
        assert!(
            issues
                .iter()
                .any(|i| i.contains("must pass `--features pq-seal`")),
            "{issues:?}"
        );
        assert!(
            issues.iter().any(|i| i.contains("must assert")),
            "{issues:?}"
        );
    }
}
