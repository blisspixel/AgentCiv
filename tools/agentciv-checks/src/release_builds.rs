//! Release build checks for the native release and audit workflows.
//!
//! The native `agentciv-archive` and `agentciv-reader` binaries ship with the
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
/// its peer view compactly.
const SHIPPED: [(&str, &str); 2] = [
    ("agentciv-archive", "\"pq_seal_feature_enabled\": true"),
    ("agentciv-reader", "\"pq_seal_feature_enabled\":true"),
];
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

    fn enables_feature(&self) -> bool {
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

fn check_shipped_builds(name: &str, text: &str) -> Vec<String> {
    let mut issues = Vec::new();
    let mut release_build = [false; SHIPPED.len()];
    let mut tested = [false; SHIPPED.len()];
    for command in cargo_commands(text) {
        let packages = command.packages();
        let mut shipped_here = false;
        for (index, (package, _)) in SHIPPED.iter().enumerate() {
            if !packages.contains(package) {
                continue;
            }
            shipped_here = true;
            if !command.enables_feature() {
                issues.push(format!(
                    "{name}:{}: cargo {} of {package} must pass `--features {FEATURE}`",
                    command.line, command.subcommand
                ));
            }
            if packages.len() != 1 {
                issues.push(format!(
                    "{name}:{}: cargo {} of {package} must be its own invocation so other packages keep the default archive library features",
                    command.line, command.subcommand
                ));
            }
            if command.enables_feature() && packages.len() == 1 {
                release_build[index] |= command.is_native_release_build();
                tested[index] |= command.subcommand == "test";
            }
        }
        if !shipped_here && command.requests_features() {
            issues.push(format!(
                "{name}:{}: only the separate agentciv-archive and agentciv-reader invocations may request cargo features",
                command.line
            ));
        }
    }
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
        if !text.contains(assertion) {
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
        // The v0.1.5 shape: the archive alone with pq-seal, the reader without it.
        let v015 = "\
          cargo test --locked --target \"$TARGET\" -p agentciv-archive --features pq-seal
          cargo test --locked --target \"$TARGET\" -p agentciv-reader
          cargo build --profile native-release --locked --target \"$TARGET\" -p agentciv-archive --features pq-seal
          cargo build --profile native-release --locked --target \"$TARGET\" -p agentciv-reader -p agentciv-host
          grep -q '\"pq_seal_feature_enabled\": true' seal.json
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
}
