//! Release build checks for the native release and audit workflows.
//!
//! The native `agentciv-archive` binary ships with the `pq-seal` feature. It must
//! be built and tested in its own cargo invocation so cargo feature unification
//! does not enable `pq-seal` on the copy of the archive library linked into
//! `agentciv-reader`. The audit workflow must build what the release ships, and
//! the release draft notes must not carry an operator checklist sentence.

use std::fs;
use std::path::Path;

use crate::CheckResult;

const RELEASE_WORKFLOW: &str = ".github/workflows/release.yml";
const AUDIT_WORKFLOW: &str = ".github/workflows/native-audit.yml";
const ARCHIVE: &str = "agentciv-archive";
const FEATURE: &str = "pq-seal";
const FEATURE_ASSERTION: &str = "\"pq_seal_feature_enabled\": true";
const STALE_NOTES: &str = "Enable immutable releases";
const RECORD_PATH: &str = "docs/NATIVE_RELEASE_V";

struct CargoCommand<'a> {
    line: usize,
    subcommand: &'a str,
    tokens: Vec<&'a str>,
}

impl CargoCommand<'_> {
    fn packages(&self) -> Vec<&str> {
        self.tokens
            .windows(2)
            .filter(|pair| pair[0] == "-p" || pair[0] == "--package")
            .map(|pair| pair[1])
            .collect()
    }

    fn enables_archive_feature(&self) -> bool {
        self.tokens
            .windows(2)
            .any(|pair| pair[0] == "--features" && pair[1] == FEATURE)
    }

    fn requests_features(&self) -> bool {
        self.tokens.iter().any(|token| {
            token.starts_with("--features") || *token == "--all-features" || token.contains(FEATURE)
        })
    }

    fn is_native_release_build(&self) -> bool {
        self.subcommand == "build"
            && self
                .tokens
                .windows(2)
                .any(|pair| pair[0] == "--profile" && pair[1] == "native-release")
    }
}

fn cargo_commands(text: &str) -> Vec<CargoCommand<'_>> {
    text.lines()
        .enumerate()
        .filter_map(|(index, raw)| {
            let tokens: Vec<&str> = raw.split_whitespace().collect();
            match tokens.as_slice() {
                ["cargo", subcommand @ ("build" | "test"), ..] => Some(CargoCommand {
                    line: index + 1,
                    subcommand,
                    tokens,
                }),
                _ => None,
            }
        })
        .collect()
}

fn check_archive_builds(name: &str, text: &str) -> Vec<String> {
    let mut issues = Vec::new();
    let mut release_build = false;
    let mut tested = false;
    for command in cargo_commands(text) {
        let packages = command.packages();
        if packages.contains(&ARCHIVE) {
            if !command.enables_archive_feature() {
                issues.push(format!(
                    "{name}:{}: cargo {} of {ARCHIVE} must pass `--features {FEATURE}`",
                    command.line, command.subcommand
                ));
            }
            if packages.len() != 1 {
                issues.push(format!(
                    "{name}:{}: cargo {} of {ARCHIVE} must be its own invocation so other packages keep the default archive library features",
                    command.line, command.subcommand
                ));
            }
            if command.enables_archive_feature() && packages.len() == 1 {
                release_build |= command.is_native_release_build();
                tested |= command.subcommand == "test";
            }
        } else if command.requests_features() {
            issues.push(format!(
                "{name}:{}: only the separate {ARCHIVE} invocation may request cargo features",
                command.line
            ));
        }
    }
    if !release_build {
        issues.push(format!(
            "{name}: missing a native-release cargo build of {ARCHIVE} alone with `--features {FEATURE}`"
        ));
    }
    if !tested {
        issues.push(format!(
            "{name}: missing a cargo test of {ARCHIVE} alone with `--features {FEATURE}`"
        ));
    }
    if !text.contains(FEATURE_ASSERTION) {
        issues.push(format!(
            "{name}: must assert that the built archive reports {FEATURE_ASSERTION}"
        ));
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

/// Check that the release and audit workflows build the archive with `pq-seal`
/// in a separate invocation and that draft notes point at the release record.
pub fn check_release_builds(root: &Path) -> CheckResult<Vec<String>> {
    let release = fs::read_to_string(root.join(RELEASE_WORKFLOW))?;
    let audit = fs::read_to_string(root.join(AUDIT_WORKFLOW))?;
    let mut issues = check_archive_builds(RELEASE_WORKFLOW, &release);
    issues.extend(check_draft_notes(RELEASE_WORKFLOW, &release));
    issues.extend(check_archive_builds(AUDIT_WORKFLOW, &audit));
    Ok(issues)
}

#[cfg(test)]
mod tests {
    use super::*;

    const GOOD_BUILD: &str = "\
          cargo test --locked --target \"$TARGET\" -p agentciv-archive --features pq-seal
          cargo test --locked --target \"$TARGET\" -p agentciv-reader
          cargo build --profile native-release --locked --target \"$TARGET\" -p agentciv-archive --features pq-seal
          cargo build --profile native-release --locked --target \"$TARGET\" -p agentciv-reader -p agentciv-host
          grep -q '\"pq_seal_feature_enabled\": true' seal.json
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
        assert_eq!(
            issues
                .iter()
                .filter(|i| i.contains("must pass `--features pq-seal`"))
                .count(),
            2
        );
        assert_eq!(
            issues
                .iter()
                .filter(|i| i.contains("its own invocation"))
                .count(),
            2
        );
        assert!(
            issues
                .iter()
                .any(|i| i.contains("missing a native-release cargo build"))
        );
        assert!(issues.iter().any(|i| i.contains("missing a cargo test")));
        assert!(issues.iter().any(|i| i.contains("must assert")));
    }

    #[test]
    fn feature_unified_with_other_packages_is_reported() {
        let unified = "\
          cargo test --locked -p agentciv-archive --features pq-seal
          cargo build --profile native-release --locked -p agentciv-archive -p agentciv-reader --features pq-seal
          cargo build --profile native-release --locked -p agentciv-host --features agentciv-archive/pq-seal
          cargo build --profile native-release --locked -p agentciv-conformance --all-features
          \"pq_seal_feature_enabled\": true
";
        let issues = issues_for(&format!("{GOOD_BUILD}{GOOD_NOTES}"), unified);
        assert!(
            issues.iter().all(|i| i.contains("native-audit.yml")),
            "{issues:?}"
        );
        assert!(
            issues
                .iter()
                .any(|i| i.contains(":2:") && i.contains("its own invocation"))
        );
        assert!(
            issues
                .iter()
                .any(|i| i.contains(":3:") && i.contains("may request cargo features"))
        );
        assert!(
            issues
                .iter()
                .any(|i| i.contains(":4:") && i.contains("may request cargo features"))
        );
        assert!(
            issues
                .iter()
                .any(|i| i.contains("missing a native-release cargo build"))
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
}
