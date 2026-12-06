use std::fs;
use std::path::{Path, PathBuf};

use regex::Regex;

use crate::CheckResult;

fn workflow_files(root: &Path) -> CheckResult<Vec<PathBuf>> {
    let dir = root.join(".github/workflows");
    let mut files = Vec::new();
    for entry in fs::read_dir(&dir)? {
        let path = entry?.path();
        if path.is_file()
            && path
                .extension()
                .and_then(|ext| ext.to_str())
                .is_some_and(|ext| matches!(ext, "yml" | "yaml"))
        {
            files.push(path);
        }
    }
    files.sort();
    Ok(files)
}

fn strip_yaml_comment(raw: &str) -> &str {
    let mut in_single = false;
    let mut in_double = false;
    let mut escaped = false;
    for (index, ch) in raw.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        match ch {
            '\\' if in_double => escaped = true,
            '\'' if !in_double => in_single = !in_single,
            '"' if !in_single => in_double = !in_double,
            '#' if !in_single
                && !in_double
                && (index == 0 || raw[..index].ends_with(char::is_whitespace)) =>
            {
                return raw[..index].trim();
            }
            _ => {}
        }
    }
    raw.trim()
}

fn unquote_yaml_scalar(raw: &str) -> &str {
    let cleaned = strip_yaml_comment(raw);
    if cleaned.len() >= 2
        && ((cleaned.starts_with('\'') && cleaned.ends_with('\''))
            || (cleaned.starts_with('"') && cleaned.ends_with('"')))
    {
        &cleaned[1..cleaned.len() - 1]
    } else {
        cleaned
    }
}

fn starts_block_scalar(value: &str) -> bool {
    let cleaned = strip_yaml_comment(value);
    matches!(cleaned, "|" | "|-" | "|+" | ">" | ">-" | ">+")
}

fn parse_key_value(trimmed: &str) -> Option<(&str, &str)> {
    let (key, rest) = trimmed.split_once(':')?;
    if !rest.is_empty() && !rest.starts_with(char::is_whitespace) {
        return None;
    }
    Some((key.trim(), rest.trim()))
}

struct ConcurrencyBlock {
    start_line: usize,
    indent: usize,
    has_queue_max: bool,
}

fn check_concurrency_inline(
    path: &Path,
    line_number: usize,
    value: &str,
    issues: &mut Vec<String>,
) {
    let cleaned = strip_yaml_comment(value);
    if cleaned.starts_with('{') && cleaned.ends_with('}') {
        let inner = &cleaned[1..cleaned.len() - 1];
        let mut has_queue_max = false;
        for part in inner.split(',') {
            let Some((key, raw_val)) = parse_key_value(part.trim()) else {
                continue;
            };
            if key == "cancel-in-progress" {
                let val = unquote_yaml_scalar(raw_val);
                if !val.eq_ignore_ascii_case("false") {
                    issues.push(format!(
                        "{}:{line_number}: cancel-in-progress must be false, found `{val}`",
                        path.display()
                    ));
                }
            } else if key == "queue" && unquote_yaml_scalar(raw_val).eq_ignore_ascii_case("max") {
                has_queue_max = true;
            }
        }
        if !has_queue_max {
            issues.push(format!(
                "{}:{line_number}: concurrency block must set `queue: max`",
                path.display()
            ));
        }
    } else {
        issues.push(format!(
            "{}:{line_number}: concurrency block must set `queue: max`",
            path.display()
        ));
    }
}

fn check_workflow_file(path: &Path) -> CheckResult<Vec<String>> {
    let content = fs::read_to_string(path)?;
    let mut issues = Vec::new();
    let mut block_scalar_indent: Option<usize> = None;
    let mut active_concurrency: Option<ConcurrencyBlock> = None;

    for (index, line) in content.lines().enumerate() {
        let line_number = index + 1;
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let indent = line.len() - line.trim_start_matches([' ', '\t']).len();

        if let Some(scalar_indent) = block_scalar_indent {
            if indent > scalar_indent {
                continue;
            }
            block_scalar_indent = None;
        }

        if let Some(block) = active_concurrency.as_ref()
            && indent <= block.indent
        {
            if !block.has_queue_max {
                issues.push(format!(
                    "{}:{}: concurrency block must set `queue: max`",
                    path.display(),
                    block.start_line
                ));
            }
            active_concurrency = None;
        }

        let key_line = trimmed
            .strip_prefix("- ")
            .map(str::trim_start)
            .unwrap_or(trimmed);
        let Some((key, value)) = parse_key_value(key_line) else {
            continue;
        };

        if starts_block_scalar(value) {
            block_scalar_indent = Some(indent);
            continue;
        }

        if key == "concurrency" {
            let cleaned = strip_yaml_comment(value);
            if cleaned.is_empty() {
                active_concurrency = Some(ConcurrencyBlock {
                    start_line: line_number,
                    indent,
                    has_queue_max: false,
                });
            } else {
                check_concurrency_inline(path, line_number, value, &mut issues);
            }
            continue;
        }

        if key == "cancel-in-progress" {
            let val = unquote_yaml_scalar(value);
            if !val.eq_ignore_ascii_case("false") {
                issues.push(format!(
                    "{}:{line_number}: cancel-in-progress must be false, found `{val}`",
                    path.display()
                ));
            }
            continue;
        }

        if key == "queue"
            && let Some(block) = active_concurrency.as_mut()
            && unquote_yaml_scalar(value).eq_ignore_ascii_case("max")
        {
            block.has_queue_max = true;
        }
    }

    if let Some(block) = active_concurrency
        && !block.has_queue_max
    {
        issues.push(format!(
            "{}:{}: concurrency block must set `queue: max`",
            path.display(),
            block.start_line
        ));
    }

    Ok(issues)
}

const TOOLCHAIN_INSTALLER: &str = ".github/scripts/install-rust-toolchain.sh";

struct ToolchainJob<'a> {
    name: &'a str,
    installer_line: Option<usize>,
    first_rust_line: Option<usize>,
    first_proxy_line: Option<usize>,
}

/// Check that a job which uses Rust runs the pinned toolchain installer first.
///
/// The first command that reaches a rustup proxy in a checkout holding
/// `rust-toolchain.toml` starts an implicit toolchain install. pip is one such
/// command: it runs `rustc --version` under a 0.5 second timeout, and a killed
/// install leaves a toolchain that the next install rejects with
/// `detected conflict`. So the installer must come before the first `cargo`,
/// `rustc`, `pip`, `rustup target`, `rustup component`, or source install line.
fn check_toolchain_install(path: &Path, content: &str) -> CheckResult<Vec<String>> {
    let job_header = Regex::new(r"^  ([A-Za-z0-9_-]+):\s*$")?;
    let rust_use = Regex::new(
        r"(^|[^A-Za-z0-9_./-])(cargo|rustc)([^A-Za-z0-9_-]|$)|--from-source|rustup (target|component) ",
    )?;
    let pip_use = Regex::new(r"(^|[^A-Za-z0-9_./-])pip3?([^A-Za-z0-9_-]|$)")?;
    let installer = TOOLCHAIN_INSTALLER.rsplit('/').next().unwrap_or_default();

    let mut jobs: Vec<ToolchainJob<'_>> = Vec::new();
    let mut in_jobs = false;
    for (index, line) in content.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if !line.starts_with([' ', '\t']) {
            in_jobs = strip_yaml_comment(line) == "jobs:";
            continue;
        }
        if !in_jobs {
            continue;
        }
        if let Some(found) = job_header.captures(line) {
            jobs.push(ToolchainJob {
                name: found.get(1).map_or("", |name| name.as_str()),
                installer_line: None,
                first_rust_line: None,
                first_proxy_line: None,
            });
            continue;
        }
        let Some(job) = jobs.last_mut() else {
            continue;
        };
        let line_number = index + 1;
        if line.contains(installer) {
            job.installer_line.get_or_insert(line_number);
            continue;
        }
        let uses_rust = rust_use.is_match(line);
        if uses_rust {
            job.first_rust_line.get_or_insert(line_number);
        }
        if uses_rust || pip_use.is_match(line) {
            job.first_proxy_line.get_or_insert(line_number);
        }
    }

    let mut issues = Vec::new();
    for job in jobs {
        let Some(rust_line) = job.first_rust_line else {
            continue;
        };
        match (job.installer_line, job.first_proxy_line) {
            (None, _) => issues.push(format!(
                "{}:{rust_line}: job `{}` uses Rust without running `{TOOLCHAIN_INSTALLER}` first",
                path.display(),
                job.name
            )),
            (Some(installed), Some(proxy)) if proxy < installed => issues.push(format!(
                "{}:{proxy}: job `{}` must run `{TOOLCHAIN_INSTALLER}` before its first cargo, rustc, or pip command",
                path.display(),
                job.name
            )),
            _ => {}
        }
    }
    Ok(issues)
}

/// Standard GitHub-hosted runner labels, which are free for a public
/// repository. Larger runners (labels such as `*-large`, `*-xlarge`,
/// `*-4-cores`, or a runner `group`) are billed, and a self-hosted runner would
/// run a fork's pull request on an owner machine, so neither is allowed.
const FREE_RUNNER_LABELS: &[&str] = &[
    "ubuntu-latest",
    "ubuntu-slim",
    "ubuntu-22.04",
    "ubuntu-24.04",
    "ubuntu-26.04",
    "ubuntu-22.04-arm",
    "ubuntu-24.04-arm",
    "ubuntu-26.04-arm",
    "windows-latest",
    "windows-2022",
    "windows-2025",
    "windows-11-arm",
    "macos-latest",
    "macos-14",
    "macos-15",
    "macos-15-intel",
    "macos-26",
    "macos-26-intel",
];

/// The only expression accepted as a `runs-on` value. Every `os` value in a
/// matrix is checked against the allowlist, so the expression resolves to one.
const MATRIX_OS: &str = "${{ matrix.os }}";

fn inline_list_items(value: &str) -> Option<Vec<&str>> {
    let inner = value.strip_prefix('[')?.strip_suffix(']')?;
    Some(
        inner
            .split(',')
            .map(|item| unquote_yaml_scalar(item.trim()))
            .filter(|item| !item.is_empty())
            .collect(),
    )
}

fn check_runner_label(
    path: &Path,
    line_number: usize,
    key: &str,
    label: &str,
    issues: &mut Vec<String>,
) {
    if !FREE_RUNNER_LABELS.contains(&label) {
        issues.push(format!(
            "{}:{line_number}: `{key}` value `{label}` is not a standard free GitHub-hosted runner label; self-hosted, larger (billed) runners, runner groups, and unknown labels are refused",
            path.display()
        ));
    }
}

/// Check that every `runs-on` value, and every matrix `os` value it can resolve
/// to, is a standard free GitHub-hosted runner label.
fn check_runners(path: &Path, content: &str) -> Vec<String> {
    let mut issues = Vec::new();
    let mut block_scalar_indent: Option<usize> = None;
    // An `os:` or `runs-on:` key with no inline value: its block list items follow.
    let mut list_owner: Option<(usize, &str)> = None;
    for (index, line) in content.lines().enumerate() {
        let line_number = index + 1;
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let indent = line.len() - line.trim_start_matches([' ', '\t']).len();
        if let Some(scalar_indent) = block_scalar_indent {
            if indent > scalar_indent {
                continue;
            }
            block_scalar_indent = None;
        }
        if let Some((owner_indent, key)) = list_owner {
            if indent > owner_indent || (indent == owner_indent && trimmed.starts_with("- ")) {
                if let Some(item) = trimmed.strip_prefix("- ") {
                    check_runner_label(
                        path,
                        line_number,
                        key,
                        unquote_yaml_scalar(item),
                        &mut issues,
                    );
                } else if key == "runs-on" {
                    issues.push(format!(
                        "{}:{line_number}: `runs-on` must name one standard free GitHub-hosted runner label, not a runner group or label mapping",
                        path.display()
                    ));
                }
                continue;
            }
            list_owner = None;
        }
        let key_line = trimmed
            .strip_prefix("- ")
            .map(str::trim_start)
            .unwrap_or(trimmed);
        let Some((key, value)) = parse_key_value(key_line) else {
            continue;
        };
        if starts_block_scalar(value) {
            block_scalar_indent = Some(indent);
            continue;
        }
        if key != "runs-on" && key != "os" {
            continue;
        }
        let key = if key == "os" { "os" } else { "runs-on" };
        let cleaned = strip_yaml_comment(value);
        if cleaned.is_empty() {
            list_owner = Some((indent, key));
        } else if let Some(items) = inline_list_items(cleaned) {
            for item in items {
                check_runner_label(path, line_number, key, item, &mut issues);
            }
        } else {
            let label = unquote_yaml_scalar(cleaned);
            if !(key == "runs-on" && label == MATRIX_OS) {
                check_runner_label(path, line_number, key, label, &mut issues);
            }
        }
    }
    issues
}

/// What one list item (a workflow step) says about `actions/checkout`.
#[derive(Default)]
struct CheckoutStep {
    indent: usize,
    checkout_line: Option<usize>,
    keeps_no_credentials: bool,
}

impl CheckoutStep {
    fn report(&self, path: &Path, issues: &mut Vec<String>) {
        if let Some(line_number) = self.checkout_line
            && !self.keeps_no_credentials
        {
            issues.push(format!(
                "{}:{line_number}: actions/checkout must set `persist-credentials: false`; a step that pushes passes its token to the push itself",
                path.display()
            ));
        }
    }
}

/// Check that a checkout does not leave a token in `.git/config` for the commands that run
/// after it. There is no exception for a step that passes its own `token`: a job that
/// pushes gives the credential to the push command, after the other commands have run.
fn check_checkout_credentials(path: &Path, content: &str) -> Vec<String> {
    let mut issues = Vec::new();
    let mut block_scalar_indent: Option<usize> = None;
    let mut step: Option<CheckoutStep> = None;
    for (index, line) in content.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let indent = line.len() - line.trim_start_matches([' ', '\t']).len();
        if let Some(scalar_indent) = block_scalar_indent {
            if indent > scalar_indent {
                continue;
            }
            block_scalar_indent = None;
        }
        if step.as_ref().is_some_and(|open| indent <= open.indent)
            && let Some(done) = step.take()
        {
            done.report(path, &mut issues);
        }
        if step.is_none() && trimmed.starts_with("- ") {
            step = Some(CheckoutStep {
                indent,
                ..CheckoutStep::default()
            });
        }
        let key_line = trimmed
            .strip_prefix("- ")
            .map(str::trim_start)
            .unwrap_or(trimmed);
        let Some((key, value)) = parse_key_value(key_line) else {
            continue;
        };
        if starts_block_scalar(value) {
            block_scalar_indent = Some(indent);
            continue;
        }
        let Some(open) = step.as_mut() else {
            continue;
        };
        let value = unquote_yaml_scalar(strip_yaml_comment(value));
        match key {
            "uses" if value == "actions/checkout" || value.starts_with("actions/checkout@") => {
                open.checkout_line = Some(index + 1);
            }
            "persist-credentials" => open.keeps_no_credentials = value == "false",
            _ => {}
        }
    }
    if let Some(done) = step {
        done.report(path, &mut issues);
    }
    issues
}

/// Check GitHub Actions workflows for the never-cancel concurrency policy, for
/// standard free runner labels, for an explicit toolchain install in every
/// job that uses Rust, and for checkouts that keep no credentials.
pub fn check_workflows(root: &Path) -> CheckResult<Vec<String>> {
    let files = workflow_files(root)?;
    if files.is_empty() {
        return Ok(vec![format!(
            "{}: no workflow files found",
            root.join(".github/workflows").display()
        )]);
    }
    let mut issues = Vec::new();
    let mut needs_installer = false;
    for path in files {
        issues.extend(check_workflow_file(&path)?);
        let content = fs::read_to_string(&path)?;
        issues.extend(check_runners(&path, &content));
        issues.extend(check_checkout_credentials(&path, &content));
        needs_installer |= content.contains(TOOLCHAIN_INSTALLER);
        issues.extend(check_toolchain_install(&path, &content)?);
    }
    let installer = root.join(TOOLCHAIN_INSTALLER);
    if needs_installer && !installer.is_file() {
        issues.push(format!(
            "{}: workflows run this script but it is missing",
            installer.display()
        ));
    }
    Ok(issues)
}

/// Check that every RustSec exception in `deny.toml` names an advisory or crate,
/// carries a written reason, and is preceded by a `# Review by YYYY-MM-DD.` line,
/// and that CI runs the advisories gate with the latest cargo-deny release installed
/// with `--locked`. This checks the shape of each exception, not whether its reason is true.
pub fn check_advisory_exceptions(root: &Path) -> CheckResult<Vec<String>> {
    let path = root.join("deny.toml");
    let content = fs::read_to_string(&path)?;
    let review = Regex::new(r"^# Review by \d{4}-(0[1-9]|1[0-2])-(0[1-9]|[12]\d|3[01])\.")?;
    let reason = Regex::new(r#"reason = "([^"]*)""#)?;
    let target =
        Regex::new(r#"^\{ (id = "RUSTSEC-\d{4}-\d{4}"|crate = "[A-Za-z0-9_-]+@[0-9][^"]*")"#)?;
    let mut issues = Vec::new();
    if !content.lines().any(|line| line.trim() == "[advisories]") {
        issues.push(format!("{}: missing [advisories] section", path.display()));
    }
    let mut previous = "";
    for (index, line) in content.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.starts_with('{') {
            let at = format!("{}:{}", path.display(), index + 1);
            if !target.is_match(trimmed) {
                issues.push(format!(
                    "{at}: exception must start with a RUSTSEC id or a crate@version"
                ));
            }
            if reason
                .captures(trimmed)
                .is_none_or(|found| found[1].trim().len() < 20)
            {
                issues.push(format!("{at}: exception needs a written reason"));
            }
            if !review.is_match(previous) {
                issues.push(format!(
                    "{at}: exception must follow a `# Review by YYYY-MM-DD.` comment"
                ));
            }
        }
        if !trimmed.is_empty() {
            previous = trimmed;
        }
    }
    let ci_path = root.join(".github/workflows/ci.yml");
    let ci = fs::read_to_string(&ci_path)?;
    // The latest cargo-deny release, built from its own lock file. A frozen
    // `--version` would stop the gate from reading newer advisory formats.
    if !Regex::new(r"(?m)cargo install cargo-deny --locked[ \t]*\r?$")?.is_match(&ci) {
        issues.push(format!(
            "{}: install the latest cargo-deny release with `cargo install cargo-deny --locked` and no `--version` pin",
            ci_path.display()
        ));
    }
    if !ci.contains("cargo deny --locked check advisories") {
        issues.push(format!(
            "{}: run `cargo deny --locked check advisories`",
            ci_path.display()
        ));
    }
    Ok(issues)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write_workflow(root: &Path, name: &str, body: &str) {
        let dir = root.join(".github/workflows");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join(name), body).unwrap();
    }

    #[test]
    fn real_repository_workflows_pass() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let issues = check_workflows(&root).unwrap();
        assert!(issues.is_empty(), "{issues:?}");
    }

    #[test]
    fn empty_workflows_directory_is_reported() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join(".github/workflows")).unwrap();
        let issues = check_workflows(dir.path()).unwrap();
        assert_eq!(issues.len(), 1);
        assert!(issues[0].contains("no workflow files found"));
    }

    #[test]
    fn workflow_without_concurrency_block_passes() {
        let dir = tempfile::tempdir().unwrap();
        write_workflow(
            dir.path(),
            "audit.yml",
            "name: Audit\non: workflow_dispatch\njobs:\n  run:\n    runs-on: ubuntu-24.04\n    steps:\n      - run: |\n          echo 'cancel-in-progress: true'\n          echo 'concurrency: bad'\n",
        );
        let issues = check_workflows(dir.path()).unwrap();
        assert!(issues.is_empty(), "{issues:?}");
    }

    #[test]
    fn concurrency_with_cancel_false_and_queue_max_passes() {
        let dir = tempfile::tempdir().unwrap();
        write_workflow(
            dir.path(),
            "ci.yaml",
            "name: CI\non: push\nconcurrency:\n  group: ci-${{ github.ref }}\n  cancel-in-progress: false # never cancel\n  queue: max # FIFO queue\njobs:\n  test:\n    runs-on: ubuntu-24.04\n    steps:\n      - run: echo ok\n",
        );
        let issues = check_workflows(dir.path()).unwrap();
        assert!(issues.is_empty(), "{issues:?}");
    }

    #[test]
    fn cancel_in_progress_true_fails() {
        let dir = tempfile::tempdir().unwrap();
        write_workflow(
            dir.path(),
            "ci.yml",
            "name: CI\nconcurrency:\n  group: ci\n  cancel-in-progress: true\n  queue: max\n",
        );
        let issues = check_workflows(dir.path()).unwrap();
        assert_eq!(issues.len(), 1, "{issues:?}");
        assert!(issues[0].contains("cancel-in-progress must be false"));
    }

    #[test]
    fn cancel_in_progress_expression_fails() {
        let dir = tempfile::tempdir().unwrap();
        write_workflow(
            dir.path(),
            "ci.yml",
            "name: CI\nconcurrency:\n  group: ci\n  cancel-in-progress: ${{ github.ref != 'refs/heads/main' }}\n  queue: max\n",
        );
        let issues = check_workflows(dir.path()).unwrap();
        assert_eq!(issues.len(), 1, "{issues:?}");
        assert!(issues[0].contains("cancel-in-progress must be false"));
    }

    #[test]
    fn concurrency_without_queue_max_fails_at_block_end_and_eof() {
        let dir = tempfile::tempdir().unwrap();
        write_workflow(
            dir.path(),
            "ci.yml",
            "name: CI\nconcurrency:\n  group: ci\n  cancel-in-progress: false\njobs:\n  deploy:\n    runs-on: ubuntu-24.04\n    concurrency:\n      group: deploy\n      queue: single\n",
        );
        let issues = check_workflows(dir.path()).unwrap();
        assert_eq!(issues.len(), 2, "{issues:?}");
        assert!(issues.iter().all(|issue| issue.contains("queue: max")));
    }

    #[test]
    fn scalar_and_inline_concurrency_forms_are_checked() {
        let dir = tempfile::tempdir().unwrap();
        write_workflow(
            dir.path(),
            "scalar.yml",
            "name: Scalar\nconcurrency: my-group\n",
        );
        write_workflow(
            dir.path(),
            "inline-bad.yml",
            "name: InlineBad\nconcurrency: { group: ci, cancel-in-progress: \"true\" }\n",
        );
        write_workflow(
            dir.path(),
            "inline-good.yml",
            "name: InlineGood\nconcurrency: { group: ci, cancel-in-progress: 'false', queue: 'max' }\n",
        );
        let issues = check_workflows(dir.path()).unwrap();
        assert_eq!(issues.len(), 3, "{issues:?}");
        assert!(
            issues
                .iter()
                .any(|issue| issue.contains("scalar.yml") && issue.contains("queue: max"))
        );
        assert!(issues.iter().any(|issue| {
            issue.contains("inline-bad.yml") && issue.contains("cancel-in-progress must be false")
        }));
        assert!(
            issues
                .iter()
                .any(|issue| issue.contains("inline-bad.yml") && issue.contains("queue: max"))
        );
    }

    fn write_installer(root: &Path) {
        let dir = root.join(".github/scripts");
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join("install-rust-toolchain.sh"),
            "#!/usr/bin/env bash\n",
        )
        .unwrap();
    }

    const INSTALL_STEP: &str = "      - name: Install the pinned Rust toolchain\n        shell: bash\n        run: bash .github/scripts/install-rust-toolchain.sh\n";

    fn toolchain_workflow(steps: &str) -> String {
        format!(
            "name: CI\non: push\njobs:\n  build:\n    runs-on: macos-latest\n    steps:\n      - uses: actions/checkout@v7\n        with:\n          persist-credentials: false\n{steps}"
        )
    }

    #[test]
    fn rust_job_with_the_installer_first_passes() {
        let dir = tempfile::tempdir().unwrap();
        write_installer(dir.path());
        write_workflow(
            dir.path(),
            "ci.yml",
            &toolchain_workflow(&format!(
                "{INSTALL_STEP}      - run: python -m pip install --disable-pip-version-check -r requirements-dev.txt\n      - run: cargo build --locked\n"
            )),
        );
        let issues = check_workflows(dir.path()).unwrap();
        assert!(issues.is_empty(), "{issues:?}");
    }

    #[test]
    fn jobs_without_rust_need_no_installer() {
        let dir = tempfile::tempdir().unwrap();
        write_workflow(
            dir.path(),
            "ci.yml",
            "name: CI\nenv:\n  CARGO_INCREMENTAL: '0'\non: push\njobs:\n  lint:\n    runs-on: ubuntu-24.04\n    steps:\n      # cargo is not used here\n      - name: Report on the cargo-free job\n        run: python -m pip install --disable-pip-version-check mypy\n",
        );
        let issues = check_workflows(dir.path()).unwrap();
        assert!(issues.is_empty(), "{issues:?}");
    }

    #[test]
    fn rust_job_without_the_installer_fails() {
        let dir = tempfile::tempdir().unwrap();
        write_installer(dir.path());
        for (name, step) in [
            ("cargo.yml", "      - run: cargo build --locked\n"),
            (
                "rustc.yml",
                "      - run: |\n          rustc -vV > rustc.txt\n",
            ),
            ("source.yml", "      - run: sh install.sh --from-source\n"),
            (
                "target.yml",
                "      - run: rustup target add wasm32-unknown-unknown\n",
            ),
        ] {
            write_workflow(dir.path(), name, &toolchain_workflow(step));
        }
        let issues = check_workflows(dir.path()).unwrap();
        assert_eq!(issues.len(), 4, "{issues:?}");
        assert!(issues.iter().all(|issue| {
            issue.contains("job `build` uses Rust without running")
                && issue.contains("install-rust-toolchain.sh")
        }));
        assert!(issues.iter().any(|issue| issue.contains("cargo.yml:10:")));
    }

    #[test]
    fn installer_after_pip_or_cargo_fails_per_job() {
        let dir = tempfile::tempdir().unwrap();
        write_installer(dir.path());
        let mut body = toolchain_workflow(&format!(
            "      - run: python -m pip install -r requirements-dev.txt\n{INSTALL_STEP}      - run: cargo build --locked\n"
        ));
        body.push_str(&format!(
            "  later:\n    runs-on: ubuntu-24.04\n    steps:\n      - run: cargo fmt --all -- --check\n{INSTALL_STEP}  fine:\n    runs-on: ubuntu-24.04\n    steps:\n{INSTALL_STEP}      - run: cargo test --locked\n"
        ));
        write_workflow(dir.path(), "ci.yml", &body);
        let issues = check_workflows(dir.path()).unwrap();
        assert_eq!(issues.len(), 2, "{issues:?}");
        assert!(issues[0].contains("ci.yml:10:") && issues[0].contains("job `build` must run"));
        assert!(issues[1].contains("job `later` must run"));
    }

    #[test]
    fn missing_installer_script_is_reported() {
        let dir = tempfile::tempdir().unwrap();
        write_workflow(
            dir.path(),
            "ci.yml",
            &toolchain_workflow(&format!(
                "{INSTALL_STEP}      - run: cargo build --locked\n"
            )),
        );
        let issues = check_workflows(dir.path()).unwrap();
        assert_eq!(issues.len(), 1, "{issues:?}");
        assert!(issues[0].contains("workflows run this script but it is missing"));
    }

    fn write_advisory_fixture(root: &Path, deny: &str, ci: &str) {
        fs::write(root.join("deny.toml"), deny).unwrap();
        write_workflow(root, "ci.yml", ci);
    }

    const GATE_CI: &str = "      - run: cargo install cargo-deny --locked\n      - run: cargo deny --locked check advisories\n";

    #[test]
    fn real_repository_advisory_exceptions_pass() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let issues = check_advisory_exceptions(&root).unwrap();
        assert!(issues.is_empty(), "{issues:?}");
    }

    #[test]
    fn advisory_exceptions_need_target_reason_and_review_date() {
        let dir = tempfile::tempdir().unwrap();
        write_advisory_fixture(
            dir.path(),
            concat!(
                "[advisories]\nignore = [\n",
                "    # Review by 2027-03-01. Tracks an issue.\n",
                "    { id = \"RUSTSEC-2026-0329\", reason = \"Unreachable under the only offered ciphersuite.\" },\n",
                "\n    # Review by 2027-03-01.\n",
                "    { crate = \"yoke-derive@0.8.3\", reason = \"Yanked without an advisory; lock refresh pending.\" },\n",
                "    { id = \"RUSTSEC-2026-0330\", reason = \"short\" },\n",
                "    # Review by 2027-13-01.\n",
                "    { id = \"RUSTSEC-2026-0331\" },\n",
                "    # Review by 2027-03-01.\n",
                "    { id = \"GHSA-xxxx\", reason = \"Not a RustSec identifier and no crate version.\" },\n",
                "]\n",
            ),
            GATE_CI,
        );
        let issues = check_advisory_exceptions(dir.path()).unwrap();
        assert_eq!(issues.len(), 5, "{issues:?}");
        assert!(issues[0].contains(":8:") && issues[0].contains("written reason"));
        assert!(issues[1].contains(":8:") && issues[1].contains("Review by"));
        assert!(issues[2].contains(":10:") && issues[2].contains("written reason"));
        assert!(issues[3].contains(":10:") && issues[3].contains("Review by"));
        assert!(issues[4].contains(":12:") && issues[4].contains("RUSTSEC id"));
    }

    #[test]
    fn advisory_gate_requires_section_latest_install_and_check_step() {
        let dir = tempfile::tempdir().unwrap();
        write_advisory_fixture(
            dir.path(),
            "[graph]\nall-features = true\n",
            "      - run: cargo install cargo-deny --locked --version 0.20.2\n      - run: cargo deny check\n",
        );
        let issues = check_advisory_exceptions(dir.path()).unwrap();
        assert_eq!(issues.len(), 3, "{issues:?}");
        assert!(issues[0].contains("[advisories]"));
        assert!(issues[1].contains("latest cargo-deny"));
        assert!(issues[2].contains("check advisories"));
    }

    #[test]
    fn advisory_gate_accepts_a_crlf_checkout() {
        let dir = tempfile::tempdir().unwrap();
        write_advisory_fixture(
            dir.path(),
            "[advisories]\r\n",
            &GATE_CI.replace('\n', "\r\n"),
        );
        let issues = check_advisory_exceptions(dir.path()).unwrap();
        assert!(issues.is_empty(), "{issues:?}");
    }

    #[test]
    fn advisory_gate_reports_a_missing_deny_file() {
        let dir = tempfile::tempdir().unwrap();
        assert!(check_advisory_exceptions(dir.path()).is_err());
    }

    #[test]
    fn checkout_must_drop_credentials_even_when_it_names_a_token() {
        let good = "name: Good\non: push\njobs:\n  a:\n    runs-on: ubuntu-24.04\n    steps:\n      - uses: actions/checkout@0123456789abcdef # v1\n        with:\n          persist-credentials: false # none kept\n      - name: Push checkout\n        uses: actions/checkout@0123456789abcdef\n        with:\n          ref: main\n          token: ${{ secrets.PUSH_TOKEN }}\n          persist-credentials: false\n      - with:\n          persist-credentials: 'false'\n        uses: actions/checkout@0123456789abcdef\n      - run: |\n          echo 'uses: actions/checkout@x'\n      - uses: actions/setup-python@0123456789abcdef\n";
        assert!(check_checkout_credentials(Path::new("good.yml"), good).is_empty());

        let bad = "name: Bad\non: push\njobs:\n  a:\n    runs-on: ubuntu-24.04\n    steps:\n      - uses: actions/checkout@0123456789abcdef # v1\n      - name: Kept on purpose\n        uses: actions/checkout@0123456789abcdef\n        with:\n          persist-credentials: true\n      - uses: actions/checkout@0123456789abcdef\n        with:\n          path: source\n  b:\n    runs-on: ubuntu-24.04\n    steps:\n      - run: echo ok\n        with:\n          persist-credentials: false\n      - uses: \"actions/checkout@0123456789abcdef\"\n      - name: Push checkout\n        uses: actions/checkout@0123456789abcdef\n        with:\n          token: ${{ secrets.PUSH_TOKEN }}\n";
        let issues = check_checkout_credentials(Path::new("bad.yml"), bad);
        let lines: Vec<&str> = issues
            .iter()
            .map(|issue| issue.split(": ").next().unwrap())
            .collect();
        assert_eq!(
            lines,
            [
                "bad.yml:7",
                "bad.yml:9",
                "bad.yml:12",
                "bad.yml:21",
                "bad.yml:23"
            ]
        );
        assert!(issues[0].contains("persist-credentials: false"));
    }

    #[test]
    fn a_workflow_checkout_that_keeps_credentials_fails_the_repository_check() {
        let directory = tempfile::tempdir().unwrap();
        write_workflow(
            directory.path(),
            "ci.yml",
            "name: CI\non: push\njobs:\n  test:\n    runs-on: ubuntu-24.04\n    steps:\n      - uses: actions/checkout@0123456789abcdef\n      - run: echo ok\n",
        );
        let issues = check_workflows(directory.path()).unwrap();
        assert_eq!(issues.len(), 1, "{issues:?}");
        assert!(issues[0].contains("ci.yml:7"));
    }

    #[test]
    fn standard_free_runner_labels_pass() {
        let dir = tempfile::tempdir().unwrap();
        write_workflow(
            dir.path(),
            "ci.yml",
            concat!(
                "name: CI\non: push\njobs:\n",
                "  one:\n    runs-on: ubuntu-24.04 # free\n    steps:\n      - run: echo ok\n",
                "  many:\n    runs-on: ${{ matrix.os }}\n    strategy:\n      matrix:\n",
                "        os: [ubuntu-26.04, 'macos-26', \"windows-latest\"]\n    steps:\n      - run: |\n          echo 'runs-on: self-hosted'\n",
                "  include:\n    runs-on: ${{ matrix.os }}\n    strategy:\n      matrix:\n        include:\n",
                "          - os: ubuntu-24.04-arm\n            target: aarch64\n          - os: windows-11-arm\n",
                "  block:\n    runs-on: ${{ matrix.os }}\n    strategy:\n      matrix:\n        os:\n          - macos-26-intel\n          - windows-2025\n",
            ),
        );
        let issues = check_workflows(dir.path()).unwrap();
        assert!(issues.is_empty(), "{issues:?}");
    }

    #[test]
    fn self_hosted_larger_grouped_and_unknown_runners_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        write_workflow(
            dir.path(),
            "ci.yml",
            concat!(
                "name: CI\non: push\njobs:\n",
                "  owner:\n    runs-on: self-hosted\n",
                "  labels:\n    runs-on: [self-hosted, linux, x64]\n",
                "  large:\n    runs-on: ubuntu-24.04-4-cores\n",
                "  group:\n    runs-on:\n      group: paid-runners\n",
                "  listed:\n    runs-on:\n      - ubuntu-latest-xlarge\n",
                "  expression:\n    runs-on: ${{ inputs.runner }}\n",
                "  matrix:\n    runs-on: ${{ matrix.os }}\n    strategy:\n      matrix:\n        os: [ubuntu-24.04, macos-26-xlarge]\n",
                "  include:\n    runs-on: ${{ matrix.os }}\n    strategy:\n      matrix:\n        include:\n          - os: windows-2025-large\n",
            ),
        );
        let issues = check_workflows(dir.path()).unwrap();
        let refused = [
            "`self-hosted`",
            "`linux`",
            "`x64`",
            "`ubuntu-24.04-4-cores`",
            "runner group",
            "`ubuntu-latest-xlarge`",
            "`${{ inputs.runner }}`",
            "`macos-26-xlarge`",
            "`windows-2025-large`",
        ];
        assert_eq!(issues.len(), refused.len() + 1, "{issues:?}");
        for label in refused {
            assert!(
                issues.iter().any(|issue| issue.contains(label)),
                "{label} not refused: {issues:?}"
            );
        }
        assert!(issues.iter().any(|issue| issue.contains("ci.yml:5:")));
    }
}
