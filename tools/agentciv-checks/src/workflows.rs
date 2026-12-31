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
    if cleaned.is_empty() {
        return false;
    }
    let first = cleaned.as_bytes()[0];
    if first != b'|' && first != b'>' {
        return false;
    }
    cleaned[1..]
        .bytes()
        .all(|b| matches!(b, b'-' | b'+' | b'1'..=b'9'))
}

fn unquote_yaml_key(raw: &str) -> &str {
    let trimmed = raw.trim();
    if trimmed.len() >= 2
        && ((trimmed.starts_with('\'') && trimmed.ends_with('\''))
            || (trimmed.starts_with('"') && trimmed.ends_with('"')))
    {
        &trimmed[1..trimmed.len() - 1]
    } else {
        trimmed
    }
}

fn parse_key_value(trimmed: &str) -> Option<(&str, &str)> {
    let mut in_single = false;
    let mut in_double = false;
    let mut escaped = false;
    for (index, ch) in trimmed.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        match ch {
            '\\' if in_double => escaped = true,
            '\'' if !in_double => in_single = !in_single,
            '"' if !in_single => in_double = !in_double,
            ':' if !in_single && !in_double => {
                let rest = &trimmed[index + 1..];
                if !rest.is_empty() && !rest.starts_with(char::is_whitespace) {
                    continue;
                }
                let key = unquote_yaml_key(&trimmed[..index]);
                if key.is_empty() {
                    return None;
                }
                return Some((key, rest.trim()));
            }
            _ => {}
        }
    }
    None
}

fn split_flow_entries(inner: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut start = 0usize;
    let mut in_single = false;
    let mut in_double = false;
    let mut escaped = false;
    let mut depth = 0usize;
    for (index, ch) in inner.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        match ch {
            '\\' if in_double => escaped = true,
            '\'' if !in_double => in_single = !in_single,
            '"' if !in_single => in_double = !in_double,
            '{' | '[' if !in_single && !in_double => depth += 1,
            '}' | ']' if !in_single && !in_double => depth = depth.saturating_sub(1),
            ',' if !in_single && !in_double && depth == 0 => {
                parts.push(inner[start..index].trim());
                start = index + 1;
            }
            _ => {}
        }
    }
    let tail = inner[start..].trim();
    if !tail.is_empty() {
        parts.push(tail);
    }
    parts
}

fn parse_flow_mapping(cleaned: &str) -> Option<Vec<(&str, &str)>> {
    let inner = cleaned.strip_prefix('{')?.strip_suffix('}')?;
    let mut pairs = Vec::new();
    for part in split_flow_entries(inner) {
        if let Some(kv) = parse_key_value(part) {
            pairs.push(kv);
        }
    }
    Some(pairs)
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
    if let Some(pairs) = parse_flow_mapping(cleaned) {
        let mut has_queue_max = false;
        for (key, raw_val) in pairs {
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
            if key == "concurrency" {
                issues.push(format!(
                    "{}:{line_number}: concurrency block must set `queue: max`",
                    path.display()
                ));
            } else if key == "cancel-in-progress" {
                issues.push(format!(
                    "{}:{line_number}: cancel-in-progress must be false, found block scalar `{}`",
                    path.display(),
                    strip_yaml_comment(value)
                ));
            }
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

fn line_executes_installer(command_line: &str, installer: &str) -> bool {
    let trimmed = command_line.trim();
    if trimmed.is_empty() || trimmed.starts_with('#') {
        return false;
    }
    let without_comment = strip_yaml_comment(trimmed);
    if !without_comment.contains(installer) {
        return false;
    }
    // Reject obvious no-op print statements masquerading as an installer call.
    let lower = without_comment.to_ascii_lowercase();
    !(lower.starts_with("echo ") || lower.starts_with("printf "))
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
    let job_key_pattern = Regex::new(r"^([A-Za-z0-9_-]+)$")?;
    let rust_use = Regex::new(
        r"(^|[^A-Za-z0-9_./-])(cargo|rustc)([^A-Za-z0-9_-]|$)|--from-source|rustup (target|component|default|toolchain|install|update) ",
    )?;
    let pip_use = Regex::new(r"(^|[^A-Za-z0-9_./-])pip3?([^A-Za-z0-9_-]|$)")?;
    let installer = TOOLCHAIN_INSTALLER.rsplit('/').next().unwrap_or_default();

    let mut jobs: Vec<ToolchainJob<'_>> = Vec::new();
    let mut in_jobs = false;
    let mut job_indent: Option<usize> = None;
    let mut run_block_indent: Option<usize> = None;
    for (index, line) in content.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let indent = line.len() - line.trim_start_matches([' ', '\t']).len();
        if indent == 0 {
            in_jobs = strip_yaml_comment(line) == "jobs:";
            job_indent = None;
            run_block_indent = None;
            continue;
        }
        if !in_jobs {
            continue;
        }
        if let Some(block_indent) = run_block_indent
            && indent <= block_indent
        {
            run_block_indent = None;
        }
        let target_job_indent = *job_indent.get_or_insert(indent);
        if indent == target_job_indent
            && !trimmed.starts_with('-')
            && let Some((key, rest)) = parse_key_value(trimmed)
            && strip_yaml_comment(rest).is_empty()
            && job_key_pattern.is_match(key)
        {
            jobs.push(ToolchainJob {
                name: key,
                installer_line: None,
                first_rust_line: None,
                first_proxy_line: None,
            });
            run_block_indent = None;
            continue;
        }
        let Some(job) = jobs.last_mut() else {
            continue;
        };
        let line_number = index + 1;
        let command_text = if run_block_indent.is_some() {
            Some(trimmed)
        } else {
            let key_line = trimmed
                .strip_prefix("- ")
                .map(str::trim_start)
                .unwrap_or(trimmed);
            if let Some((key, value)) = parse_key_value(key_line) {
                if key == "run" {
                    if starts_block_scalar(value) {
                        run_block_indent = Some(indent);
                        None
                    } else {
                        Some(unquote_yaml_scalar(value))
                    }
                } else {
                    None
                }
            } else {
                None
            }
        };
        if let Some(cmd) = command_text {
            if line_executes_installer(cmd, installer) {
                job.installer_line.get_or_insert(line_number);
                continue;
            }
            let uses_rust = rust_use.is_match(cmd);
            if uses_rust {
                job.first_rust_line.get_or_insert(line_number);
            }
            if uses_rust || pip_use.is_match(cmd) {
                job.first_proxy_line.get_or_insert(line_number);
            }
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
        split_flow_entries(inner)
            .into_iter()
            .map(unquote_yaml_scalar)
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

fn check_runner_value(
    path: &Path,
    line_number: usize,
    key: &str,
    cleaned: &str,
    issues: &mut Vec<String>,
) {
    if parse_flow_mapping(cleaned).is_some() {
        issues.push(format!(
            "{}:{line_number}: `{key}` must name one standard free GitHub-hosted runner label, not a runner group or label mapping",
            path.display()
        ));
    } else if let Some(items) = inline_list_items(cleaned) {
        for item in items {
            check_runner_label(path, line_number, key, item, issues);
        }
    } else {
        let label = unquote_yaml_scalar(cleaned);
        if !(key == "runs-on" && label == MATRIX_OS) {
            check_runner_label(path, line_number, key, label, issues);
        }
    }
}

fn check_flow_for_runners(
    path: &Path,
    line_number: usize,
    cleaned: &str,
    issues: &mut Vec<String>,
) {
    if let Some(pairs) = parse_flow_mapping(cleaned) {
        for (key, value) in pairs {
            let val = strip_yaml_comment(value);
            if key == "runs-on" || key == "os" {
                check_runner_value(path, line_number, key, val, issues);
            } else if val.starts_with('{') || val.starts_with('[') {
                check_flow_for_runners(path, line_number, val, issues);
            }
        }
    } else if let Some(inner) = cleaned.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
        for item in split_flow_entries(inner) {
            if item.starts_with('{') || item.starts_with('[') {
                check_flow_for_runners(path, line_number, item, issues);
            }
        }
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
            if indent > owner_indent
                || (indent == owner_indent && (trimmed == "-" || trimmed.starts_with("- ")))
            {
                if trimmed == "-" {
                    continue;
                }
                if let Some(item) = trimmed.strip_prefix("- ") {
                    let cleaned = strip_yaml_comment(item);
                    check_runner_value(path, line_number, key, cleaned, &mut issues);
                } else {
                    let cleaned = strip_yaml_comment(trimmed);
                    if parse_key_value(cleaned).is_some() {
                        issues.push(format!(
                            "{}:{line_number}: `{key}` must name one standard free GitHub-hosted runner label, not a runner group or label mapping",
                            path.display()
                        ));
                    } else {
                        check_runner_value(path, line_number, key, cleaned, &mut issues);
                    }
                }
                continue;
            }
            list_owner = None;
        }
        let key_line = trimmed
            .strip_prefix("- ")
            .map(str::trim_start)
            .unwrap_or(trimmed);
        let cleaned_line = strip_yaml_comment(key_line);
        if cleaned_line.starts_with('{') || cleaned_line.starts_with('[') {
            check_flow_for_runners(path, line_number, cleaned_line, &mut issues);
            continue;
        }
        let Some((key, value)) = parse_key_value(key_line) else {
            continue;
        };
        if starts_block_scalar(value) {
            if key == "runs-on" || key == "os" {
                issues.push(format!(
                    "{}:{line_number}: `{key}` value `{}` is not a standard free GitHub-hosted runner label; block scalars are refused",
                    path.display(),
                    strip_yaml_comment(value)
                ));
            }
            block_scalar_indent = Some(indent);
            continue;
        }
        let cleaned = strip_yaml_comment(value);
        if key != "runs-on" && key != "os" {
            if cleaned.starts_with('{') || cleaned.starts_with('[') {
                check_flow_for_runners(path, line_number, cleaned, &mut issues);
            }
            continue;
        }
        let key = if key == "os" { "os" } else { "runs-on" };
        if cleaned.is_empty() {
            list_owner = Some((indent, key));
        } else {
            check_runner_value(path, line_number, key, cleaned, &mut issues);
        }
    }
    issues
}

/// What one list item (a workflow step) says about `actions/checkout`.
#[derive(Default)]
struct CheckoutStep {
    indent: usize,
    with_indent: Option<usize>,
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

fn is_checkout_action(value: &str) -> bool {
    let lower = value.to_ascii_lowercase();
    lower == "actions/checkout" || lower.starts_with("actions/checkout@")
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
        let is_seq_item = trimmed == "-" || trimmed.starts_with("- ");
        if step.is_none() && is_seq_item {
            step = Some(CheckoutStep {
                indent,
                ..CheckoutStep::default()
            });
        }
        if trimmed == "-" {
            continue;
        }
        let key_line = trimmed
            .strip_prefix("- ")
            .map(str::trim_start)
            .unwrap_or(trimmed);
        let effective_indent = if trimmed.starts_with("- ") {
            indent + 2
        } else {
            indent
        };
        if let Some(open) = step.as_mut()
            && let Some(with_indent) = open.with_indent
            && effective_indent <= with_indent
        {
            open.with_indent = None;
        }
        let cleaned_line = strip_yaml_comment(key_line);
        if let Some(pairs) = parse_flow_mapping(cleaned_line) {
            if let Some(open) = step.as_mut() {
                for (key, value) in pairs {
                    let cleaned = strip_yaml_comment(value);
                    if key == "uses" && is_checkout_action(unquote_yaml_scalar(cleaned)) {
                        open.checkout_line = Some(index + 1);
                    } else if key == "with"
                        && let Some(with_pairs) = parse_flow_mapping(cleaned)
                    {
                        for (wk, wv) in with_pairs {
                            if wk == "persist-credentials" {
                                open.keeps_no_credentials =
                                    unquote_yaml_scalar(wv).eq_ignore_ascii_case("false");
                            }
                        }
                    }
                }
            }
            continue;
        }
        let Some((key, value)) = parse_key_value(key_line) else {
            continue;
        };
        if starts_block_scalar(value) {
            if key == "uses" {
                issues.push(format!(
                    "{}:{}: actions/checkout or `uses` must not use a block scalar",
                    path.display(),
                    index + 1
                ));
            }
            block_scalar_indent = Some(indent);
            continue;
        }
        let Some(open) = step.as_mut() else {
            continue;
        };
        let cleaned = strip_yaml_comment(value);
        match key {
            "uses" if is_checkout_action(unquote_yaml_scalar(cleaned)) => {
                open.checkout_line = Some(index + 1);
            }
            "with" => {
                if cleaned.is_empty() {
                    open.with_indent = Some(effective_indent);
                } else if let Some(with_pairs) = parse_flow_mapping(cleaned) {
                    for (wk, wv) in with_pairs {
                        if wk == "persist-credentials" {
                            open.keeps_no_credentials =
                                unquote_yaml_scalar(wv).eq_ignore_ascii_case("false");
                        }
                    }
                }
            }
            "persist-credentials" if open.with_indent.is_some() => {
                open.keeps_no_credentials =
                    unquote_yaml_scalar(cleaned).eq_ignore_ascii_case("false");
            }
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

fn check_exception_entry(
    at: &str,
    entry: &str,
    previous: &str,
    target: &Regex,
    reason: &Regex,
    review: &Regex,
    issues: &mut Vec<String>,
) {
    let trimmed = entry.trim().trim_end_matches(',').trim();
    if trimmed.is_empty() {
        return;
    }
    if trimmed.starts_with('{') {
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
    } else if trimmed.starts_with('"') || trimmed.starts_with('\'') {
        issues.push(format!(
            "{at}: bare string exception is refused; use an inline table with id/crate, a written reason, and a `# Review by YYYY-MM-DD.` comment"
        ));
    }
}

/// The steps that install the cargo-deny release crates.io reports as latest at
/// run time. `SHA` stands for a full commit hash of `taiki-e/install-action`.
/// A release newer than that action's manifest falls back to `cargo install --locked`.
const PREBUILT_DENY: [&str; 13] = [
    "- name: Find the latest cargo-deny release on crates.io",
    "id: cargo-deny",
    "shell: bash",
    "run: |",
    r#"version="$(cargo search --color never --limit 10 cargo-deny | sed -n 's/^cargo-deny = "\([0-9][0-9]*\.[0-9][0-9]*\.[0-9][0-9]*\)".*/\1/p')""#,
    r#"if [ -z "$version" ]; then echo "latest cargo-deny release not found" >&2; exit 1; fi"#,
    r#"echo "tool=cargo-deny@$version" >> "$GITHUB_OUTPUT""#,
    "- name: Install the latest cargo-deny",
    "uses: taiki-e/install-action@SHA",
    "with:",
    "tool: ${{ steps.cargo-deny.outputs.tool }}",
    "checksum: true",
    "fallback: cargo-install",
];

fn ci_has_prebuilt_deny(ci: &str) -> bool {
    let lines: Vec<&str> = ci
        .lines()
        .map(strip_yaml_comment)
        .filter(|line| !line.is_empty())
        .collect();
    lines.windows(PREBUILT_DENY.len() + 1).any(|window| {
        let (steps, next) = window.split_at(PREBUILT_DENY.len());
        next[0].starts_with("- ")
            && steps.iter().zip(PREBUILT_DENY).all(|(line, expected)| {
                match expected.strip_suffix("SHA") {
                    Some(prefix) => line.strip_prefix(prefix).is_some_and(|sha| {
                        sha.len() == 40
                            && sha.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
                    }),
                    None => *line == expected,
                }
            })
    })
}

fn ci_has_active_command(ci: &str, exact_install: bool) -> bool {
    let install_re =
        Regex::new(r"^(?:-[ \t]+)?(?:run:[ \t]*)?cargo install cargo-deny --locked[ \t]*$")
            .expect("valid regex");
    for line in ci.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let code = strip_yaml_comment(trimmed);
        if code.contains("|| true")
            || code.contains("; true")
            || code.contains("|| :")
            || code.contains("|| exit 0")
            || code.contains("set +e")
        {
            continue;
        }
        if exact_install {
            if install_re.is_match(code) {
                return true;
            }
        } else if code.contains("cargo deny --locked check advisories") {
            return true;
        }
    }
    false
}

/// Check that every RustSec exception in `deny.toml` names an advisory or crate,
/// carries a written reason, and is preceded by a `# Review by YYYY-MM-DD.` line,
/// and that CI runs the advisories gate with the latest cargo-deny release installed
/// with `--locked` or from a checksummed prebuilt binary. This checks the shape of each
/// exception, not whether its reason is true.
pub fn check_advisory_exceptions(root: &Path) -> CheckResult<Vec<String>> {
    let path = root.join("deny.toml");
    let content = fs::read_to_string(&path)?;
    let review = Regex::new(r"^# Review by \d{4}-(0[1-9]|1[0-2])-(0[1-9]|[12]\d|3[01])\.")?;
    let reason = Regex::new(r#"reason = "([^"]*)""#)?;
    let target =
        Regex::new(r#"^\{ (id = "RUSTSEC-\d{4}-\d{4}"|crate = "[A-Za-z0-9_-]+@[0-9][^"]*")"#)?;
    let mut issues = Vec::new();
    if !content
        .lines()
        .any(|line| strip_yaml_comment(line.trim()) == "[advisories]")
    {
        issues.push(format!("{}: missing [advisories] section", path.display()));
    }
    let mut in_advisories = false;
    let mut in_ignore_list = false;
    let mut previous = "";
    for (index, line) in content.lines().enumerate() {
        let trimmed = line.trim();
        let at = format!("{}:{}", path.display(), index + 1);
        let code = strip_yaml_comment(trimmed);
        if code.starts_with("[[") && code.ends_with("]]") {
            in_ignore_list = false;
            if code.replace(' ', "") == "[[advisories.ignore]]" {
                issues.push(format!(
                    "{at}: `[[advisories.ignore]]` table-array exceptions are refused; use inline table entries under `ignore = [...]` with a `# Review by YYYY-MM-DD.` comment"
                ));
            }
            in_advisories = false;
            continue;
        }
        if code.starts_with('[') && code.ends_with(']') {
            in_ignore_list = false;
            in_advisories = code == "[advisories]";
            previous = trimmed;
            continue;
        }
        if let Some((raw_key, val)) = code.split_once('=') {
            let key = raw_key.trim();
            let val = val.trim();
            let normalized_dotted = key.replace(' ', "");
            if normalized_dotted.starts_with("advisories.") {
                issues.push(format!(
                    "{at}: dotted `{key}` keys are refused; declare settings explicitly inside `[advisories]`"
                ));
            }
            if in_advisories {
                if matches!(key, "vulnerability" | "yanked")
                    && !unquote_yaml_scalar(val).eq_ignore_ascii_case("deny")
                {
                    issues.push(format!("{at}: `[advisories]` must set `{key} = \"deny\"`"));
                }
                if key == "ignore"
                    && let Some(after_open) = val.strip_prefix('[')
                {
                    if let Some(inner) = after_open.strip_suffix(']') {
                        for entry in split_flow_entries(inner) {
                            check_exception_entry(
                                &at,
                                entry,
                                previous,
                                &target,
                                &reason,
                                &review,
                                &mut issues,
                            );
                        }
                    } else {
                        in_ignore_list = true;
                        let first_part = after_open.trim();
                        if !first_part.is_empty() {
                            for entry in split_flow_entries(first_part) {
                                check_exception_entry(
                                    &at,
                                    entry,
                                    previous,
                                    &target,
                                    &reason,
                                    &review,
                                    &mut issues,
                                );
                            }
                        }
                    }
                    if !trimmed.is_empty() {
                        previous = trimmed;
                    }
                    continue;
                }
            }
        }
        if in_ignore_list {
            if code == "]" {
                in_ignore_list = false;
            } else if !code.is_empty() {
                let body = code.strip_suffix(']').unwrap_or(code);
                for entry in split_flow_entries(body) {
                    check_exception_entry(
                        &at,
                        entry,
                        previous,
                        &target,
                        &reason,
                        &review,
                        &mut issues,
                    );
                }
                if code.ends_with(']') {
                    in_ignore_list = false;
                }
            }
        } else if trimmed.starts_with('{') {
            check_exception_entry(
                &at,
                trimmed,
                previous,
                &target,
                &reason,
                &review,
                &mut issues,
            );
        }
        if !trimmed.is_empty() {
            previous = trimmed;
        }
    }
    let ci_path = root.join(".github/workflows/ci.yml");
    let ci = fs::read_to_string(&ci_path)?;
    // The latest cargo-deny release, resolved at run time. A frozen version
    // would stop the gate from reading newer advisory formats.
    if !ci_has_active_command(&ci, true) && !ci_has_prebuilt_deny(&ci) {
        issues.push(format!(
            "{}: install the latest cargo-deny release resolved at run time, with `cargo install cargo-deny --locked` or the prebuilt install-action steps, and no version pin",
            ci_path.display()
        ));
    }
    if !ci_has_active_command(&ci, false) {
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
    fn advisory_gate_accepts_only_the_latest_prebuilt_deny() {
        let sha = "0123456789abcdef0123456789abcdef01234567";
        let mut ci = String::new();
        for line in PREBUILT_DENY {
            ci.push_str("      ");
            if line.ends_with("@SHA") {
                ci.push_str(&line.replace("SHA", &format!("{sha} # v2.0.0")));
            } else {
                ci.push_str(line);
            }
            ci.push('\n');
        }
        ci.push_str("      - run: cargo deny --locked check advisories\n");
        let dir = tempfile::tempdir().unwrap();
        write_advisory_fixture(dir.path(), "[advisories]\n", &ci);
        let issues = check_advisory_exceptions(dir.path()).unwrap();
        assert!(issues.is_empty(), "{issues:?}");
        assert!(ci_has_prebuilt_deny(&ci.replace('\n', "\r\n")));

        for (from, to) in [
            ("${{ steps.cargo-deny.outputs.tool }}", "cargo-deny@0.20.2"),
            ("${{ steps.cargo-deny.outputs.tool }}", "cargo-deny"),
            ("checksum: true", "checksum: false"),
            ("fallback: cargo-install", "fallback: skip"),
            ("exit 1;", "exit 0;"),
            (sha, "v2"),
            (sha, "ZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZ"),
            (
                "fallback: cargo-install",
                "fallback: cargo-install\n        if: false",
            ),
        ] {
            let broken = ci.replace(from, to);
            assert_ne!(broken, ci);
            assert!(!ci_has_prebuilt_deny(&broken), "{to}");
        }
        assert!(!ci_has_prebuilt_deny(
            &PREBUILT_DENY.join("\n").replace("SHA", sha)
        ));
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

    #[test]
    fn yaml_parser_bypasses_for_runners_concurrency_checkout_and_toolchain_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        write_installer(dir.path());
        // Block scalars, quoted keys, flow mappings, comma inside quoted concurrency group,
        // bare-dash checkout, case-variant checkout, persist-credentials under env:, and spoofed installer name.
        write_workflow(
            dir.path(),
            "bypasses.yml",
            concat!(
                "name: Bypass\n",
                "concurrency: { group: \"ci, queue: max, x\", cancel-in-progress: false }\n",
                "jobs:\n",
                "  one: # trailing comment on job header\n",
                "    \"runs-on\": |-\n",
                "      self-hosted\n",
                "    strategy:\n",
                "      matrix:\n",
                "        include:\n",
                "          - { os: self-hosted }\n",
                "    steps:\n",
                "      -\n",
                "        \"uses\": Actions/Checkout@v4\n",
                "        env:\n",
                "          persist-credentials: false\n",
                "      - { uses: actions/checkout@v4 }\n",
                "      - name: Run install-rust-toolchain.sh\n",
                "        run: echo install-rust-toolchain.sh\n",
                "      - run: cargo test --locked\n",
            ),
        );
        let issues = check_workflows(dir.path()).unwrap();
        assert!(
            issues.iter().any(|i| i.contains("queue: max")),
            "{issues:?}"
        );
        assert!(
            issues
                .iter()
                .any(|i| i.contains("block scalars are refused")),
            "{issues:?}"
        );
        assert!(
            issues.iter().any(|i| i.contains("`self-hosted`")),
            "{issues:?}"
        );
        assert_eq!(
            issues
                .iter()
                .filter(|i| i.contains("persist-credentials: false"))
                .count(),
            2,
            "{issues:?}"
        );
        assert!(
            issues
                .iter()
                .any(|i| i.contains("job `one` uses Rust without running")),
            "{issues:?}"
        );
    }

    #[test]
    fn advisory_gate_rejects_bare_strings_table_arrays_allow_settings_and_commented_ci() {
        let dir = tempfile::tempdir().unwrap();
        write_advisory_fixture(
            dir.path(),
            concat!(
                "[advisories]\n",
                "vulnerability = \"allow\"\n",
                "yanked = \"allow\"\n",
                "ignore = [\"RUSTSEC-2026-0001\"]\n",
                "[[advisories.ignore]]\n",
                "id = \"RUSTSEC-2026-0002\"\n",
            ),
            concat!(
                "      # - run: cargo install cargo-deny --locked\n",
                "      - run: cargo deny --locked check advisories || true\n",
            ),
        );
        let issues = check_advisory_exceptions(dir.path()).unwrap();
        assert!(
            issues.iter().any(|i| i.contains("vulnerability")),
            "{issues:?}"
        );
        assert!(issues.iter().any(|i| i.contains("yanked")), "{issues:?}");
        assert!(
            issues.iter().any(|i| i.contains("bare string exception")),
            "{issues:?}"
        );
        assert!(
            issues.iter().any(|i| i.contains("[[advisories.ignore]]")),
            "{issues:?}"
        );
        assert!(
            issues.iter().any(|i| i.contains("latest cargo-deny")),
            "{issues:?}"
        );
        assert!(
            issues.iter().any(|i| i.contains("check advisories")),
            "{issues:?}"
        );

        // Warn/dotted overrides, `--version` before `--locked`, and bare `-` matrix items fail closed.
        let dir2 = tempfile::tempdir().unwrap();
        write_advisory_fixture(
            dir2.path(),
            concat!(
                "[advisories]\n",
                "yanked = \"warn\"\n",
                "advisories.vulnerability = \"allow\"\n",
            ),
            concat!(
                "      - run: cargo install --version 0.20.2 cargo-deny --locked\n",
                "      - run: cargo deny --locked check advisories || exit 0\n",
            ),
        );
        let issues2 = check_advisory_exceptions(dir2.path()).unwrap();
        assert!(issues2.iter().any(|i| i.contains("yanked")), "{issues2:?}");
        assert!(
            issues2
                .iter()
                .any(|i| i.contains("dotted `advisories.vulnerability`")),
            "{issues2:?}"
        );
        assert!(
            issues2.iter().any(|i| i.contains("latest cargo-deny")),
            "{issues2:?}"
        );
        assert!(
            issues2.iter().any(|i| i.contains("check advisories")),
            "{issues2:?}"
        );

        let bare_dash_matrix = "name: Bad\non: push\njobs:\n  a:\n    strategy:\n      matrix:\n        os:\n          -\n            self-hosted\n    runs-on: ${{ matrix.os }}\n";
        let runner_issues = check_runners(Path::new("bad.yml"), bare_dash_matrix);
        assert!(
            runner_issues.iter().any(|i| i.contains("self-hosted")),
            "{runner_issues:?}"
        );

        let early_rustup = concat!(
            "name: EarlyRustup\n",
            "on: push\n",
            "jobs:\n",
            "  arch:\n",
            "    runs-on: ubuntu-24.04\n",
            "    steps:\n",
            "      - uses: actions/checkout@abc\n",
            "        with:\n",
            "          persist-credentials: false\n",
            "      - run: |\n",
            "          rustup default stable\n",
            "          bash .github/scripts/install-rust-toolchain.sh\n",
        );
        let toolchain_issues =
            check_toolchain_install(Path::new("early.yml"), early_rustup).unwrap();
        assert!(
            !toolchain_issues.is_empty(),
            "expected rustup default before installer to fail: {toolchain_issues:?}"
        );
    }
}
