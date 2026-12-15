//! Release key set and release seal workflow checks.
//!
//! `release/keys` holds public keys only. This check validates the key set against its schema,
//! refuses anything that looks like private or encrypted key material, and checks the
//! structure of every statement and statement seal the key set names: each key after the
//! genesis keys must be added by a transition statement that repeats its public fields and
//! carries a seal file from the new key and from an earlier key that is not revoked, and each
//! seal file must bind the statement's exact bytes, name, and purpose and the signer's key.
//!
//! This check does not verify signatures; it has no signature code. CI runs
//! `agentciv-archive verify-release-keys release/keys` for that, and this check fails when CI
//! drops that step. It also fails when the published-release workflow drops its seal
//! verification job or when the release workflow starts to hold or use a signing key.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::{
    CheckResult, parse_json_no_duplicate_keys, read_json, schema_registry, validate_with_registry,
};

const DIRECTORY: &str = "release/keys";
const KEYSET: &str = "keyset.json";
const README: &str = "README.md";
const NO_KEY_SENTENCE: &str = "No release key has been created yet";
const STATEMENT_PURPOSE: &str = "agentciv-release-key-statement";
const MAX_FILE_BYTES: u64 = 128 * 1024;
const FORBIDDEN: [&str; 10] = [
    "private_key",
    "age encrypted file",
    "age-encryption.org",
    "age-secret-key",
    "begin private key",
    "begin openssh private key",
    "begin rsa private key",
    "begin ec private key",
    "secret_key",
    "seed_hex",
];

const PUBLISHED_WORKFLOW: &str = ".github/workflows/native-published.yml";
const RELEASE_WORKFLOW: &str = ".github/workflows/release.yml";
const CI_WORKFLOW: &str = ".github/workflows/ci.yml";
const SEAL_JOB: &str = "release-seal";
const SEAL_JOB_NEEDLES: [&str; 9] = [
    "release/keys/keyset.json",
    "not sealed: no release key set at this commit",
    "cargo build --locked --release -p agentciv-archive --features pq-seal",
    "verify-release-keys",
    "verify-file-seal-set",
    "SHA256SUMS.$key_id.seal.json",
    ".policy_satisfied == true",
    "cmp evidence/source-built-verdict.json evidence/published-binary-verdict.json",
    "gh attestation verify downloads/SHA256SUMS",
];
const CI_NEEDLE: &str =
    "cargo run --locked -p agentciv-archive --features pq-seal -- verify-release-keys release/keys";
const RUNBOOK: &str = "docs/RELEASE_SIGNING.md";

fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// Decode standard padded base64. Returns `None` for anything else.
fn decode_base64(input: &str) -> Option<Vec<u8>> {
    let bytes = input.as_bytes();
    if bytes.is_empty() || !bytes.len().is_multiple_of(4) {
        return None;
    }
    let body = input.trim_end_matches('=');
    if input.len() - body.len() > 2 {
        return None;
    }
    let mut output = Vec::with_capacity(bytes.len() / 4 * 3);
    let (mut buffer, mut bits) = (0u32, 0u32);
    for byte in body.bytes() {
        let value = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        };
        buffer = (buffer << 6) | u32::from(value);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            output.push((buffer >> bits) as u8);
            buffer &= (1 << bits) - 1;
        }
    }
    (buffer == 0).then_some(output)
}

fn expected_pubkey_len(alg: &str) -> Option<usize> {
    match alg {
        "ed25519" => Some(32),
        "ml-dsa-65" => Some(1952),
        "ed25519+ml-dsa-65" => Some(1984),
        "slh-dsa-sha2-128s" => Some(32),
        _ => None,
    }
}

fn key_id(alg: &str, pubkey: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(alg.as_bytes());
    hasher.update(b":");
    hasher.update(pubkey);
    hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn text<'a>(value: &'a Value, field: &str) -> &'a str {
    value.get(field).and_then(Value::as_str).unwrap_or_default()
}

/// Relative paths (forward slashes) of every file in the key directory, at most one level
/// deep. Anything deeper, or any non-regular entry, is reported.
fn list_files(directory: &Path, issues: &mut Vec<String>) -> CheckResult<BTreeSet<String>> {
    let mut files = BTreeSet::new();
    for entry in fs::read_dir(directory)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let kind = entry.file_type()?;
        if kind.is_file() {
            files.insert(name);
        } else if kind.is_dir() && matches!(name.as_str(), "transitions" | "revocations") {
            for inner in fs::read_dir(entry.path())? {
                let inner = inner?;
                let inner_name = inner.file_name().to_string_lossy().into_owned();
                if inner.file_type()?.is_file() {
                    files.insert(format!("{name}/{inner_name}"));
                } else {
                    issues.push(format!(
                        "{DIRECTORY}/{name}/{inner_name}: only plain files belong here"
                    ));
                }
            }
        } else {
            issues.push(format!(
                "{DIRECTORY}/{name}: only README.md, keyset.json, transitions/, and revocations/ belong here"
            ));
        }
    }
    Ok(files)
}

struct Checker<'a> {
    directory: &'a Path,
    registry: jsonschema::Registry<'static>,
    seal_schema: Value,
    statement_schema: Value,
    files: &'a BTreeSet<String>,
    used: BTreeSet<String>,
}

impl Checker<'_> {
    fn read(&mut self, relative: &str) -> Option<Vec<u8>> {
        if !self.files.contains(relative) {
            return None;
        }
        let bytes = fs::read(self.directory.join(relative)).ok()?;
        self.used.insert(relative.to_owned());
        Some(bytes)
    }

    /// Check the seal file `signer` should have left over the statement. `Ok(false)` means no
    /// such file exists.
    fn statement_seal(
        &mut self,
        statement: &str,
        statement_bytes: &[u8],
        signer: &Value,
    ) -> Result<bool, String> {
        let stem = statement.strip_suffix(".json").unwrap_or(statement);
        let relative = format!("{stem}.{}.seal.json", text(signer, "key_id"));
        let Some(bytes) = self.read(&relative) else {
            return Ok(false);
        };
        let at = format!("{DIRECTORY}/{relative}");
        let seal: Value =
            parse_json_no_duplicate_keys(&bytes).map_err(|error| format!("{at}: {error}"))?;
        validate_with_registry(&self.seal_schema, &seal, &self.registry)
            .map_err(|error| format!("{at}: {error}"))?;
        let name = statement
            .rsplit_once('/')
            .map_or(statement, |(_, name)| name);
        let expected = [
            ("purpose", STATEMENT_PURPOSE.to_owned()),
            ("subject_name", name.to_owned()),
            ("subject_sha256", sha256_hex(statement_bytes)),
            ("alg", text(signer, "alg").to_owned()),
            ("key_id", text(signer, "key_id").to_owned()),
            ("pubkey_b64", text(signer, "pubkey_b64").to_owned()),
        ];
        for (field, value) in expected {
            if text(&seal, field) != value {
                return Err(format!(
                    "{at}: {field} does not match the statement or the signing key in the key set"
                ));
            }
        }
        if seal["subject_bytes"].as_u64() != Some(statement_bytes.len() as u64) {
            return Err(format!("{at}: subject_bytes does not match the statement"));
        }
        Ok(true)
    }

    fn mark_statement_family_used(&mut self, relative: &str) {
        let prefix = format!("{}.", relative.strip_suffix(".json").unwrap_or(relative));
        self.used.extend(
            self.files
                .iter()
                .filter(|file| file.starts_with(&prefix))
                .cloned(),
        );
    }

    /// Read a statement and check its schema and action.
    fn statement(&mut self, relative: &str, action: &str) -> Result<(Vec<u8>, Value), String> {
        let at = format!("{DIRECTORY}/{relative}");
        let bytes = self
            .read(relative)
            .ok_or_else(|| format!("{at}: statement named by the key set is missing"))?;
        let value: Value =
            parse_json_no_duplicate_keys(&bytes).map_err(|error| format!("{at}: {error}"))?;
        validate_with_registry(&self.statement_schema, &value, &self.registry)
            .map_err(|error| format!("{at}: {error}"))?;
        if text(&value, "action") != action {
            return Err(format!("{at}: expected a statement with action {action}"));
        }
        Ok((bytes, value))
    }

    fn transition(&mut self, key: &Value, earlier: &[Value]) -> Result<(), String> {
        let relative = text(key, "introduced_by").to_owned();
        let result = self.transition_inner(&relative, key, earlier);
        if result.is_err() {
            // Suppress secondary unused-seal noise only when the statement itself failed.
            self.mark_statement_family_used(&relative);
        }
        result
    }

    fn transition_inner(
        &mut self,
        relative: &str,
        key: &Value,
        earlier: &[Value],
    ) -> Result<(), String> {
        let at = format!("{DIRECTORY}/{relative}");
        let (bytes, statement) = self.statement(relative, "add")?;
        for field in ["name", "alg", "key_id", "pubkey_b64", "not_before"] {
            if statement["key"][field] != key[field] {
                return Err(format!(
                    "{at}: key.{field} differs from the key set entry `{}`",
                    text(key, "name")
                ));
            }
        }
        if !self.statement_seal(relative, &bytes, key)? {
            return Err(format!(
                "{at}: missing a seal file from the new key `{}`",
                text(key, "name")
            ));
        }
        let mut introduced = false;
        for signer in earlier
            .iter()
            .filter(|signer| text(signer, "status") != "revoked")
        {
            introduced |= self.statement_seal(relative, &bytes, signer)?;
        }
        if !introduced {
            return Err(format!(
                "{at}: an added key needs a seal file from a key listed earlier that is not revoked"
            ));
        }
        Ok(())
    }

    fn retirement(&mut self, key: &Value, all: &[Value]) -> Result<(), String> {
        let relative = text(key, "retirement").to_owned();
        if relative.is_empty() {
            if text(key, "status") == "retired" {
                return Err(format!(
                    "{DIRECTORY}/{KEYSET}: key `{}`: a retired key must name a signed retirement statement",
                    text(key, "name")
                ));
            }
            return Ok(());
        }
        let result = self.retirement_inner(&relative, key, all);
        if result.is_err() {
            self.mark_statement_family_used(&relative);
        }
        result
    }

    fn retirement_inner(
        &mut self,
        relative: &str,
        key: &Value,
        all: &[Value],
    ) -> Result<(), String> {
        let at = format!("{DIRECTORY}/{relative}");
        let (bytes, statement) = self.statement(relative, "retire")?;
        for field in ["alg", "key_id"] {
            if statement["key"][field] != key[field] {
                return Err(format!(
                    "{at}: key.{field} differs from the key set entry `{}`",
                    text(key, "name")
                ));
            }
        }
        if text(key, "status") == "retired" && statement["created_at"] != key["status_changed_at"] {
            return Err(format!(
                "{at}: created_at differs from status_changed_at of key set entry `{}`",
                text(key, "name")
            ));
        }
        if !self.statement_seal(relative, &bytes, key)? {
            return Err(format!(
                "{at}: missing a seal file from the retired key `{}`",
                text(key, "name")
            ));
        }
        for signer in all.iter().filter(|signer| {
            signer["key_id"] != key["key_id"] && text(signer, "status") != "revoked"
        }) {
            self.statement_seal(relative, &bytes, signer)?;
        }
        Ok(())
    }

    fn revocation(&mut self, key: &Value, all: &[Value]) -> Result<(), String> {
        let relative = text(key, "revocation").to_owned();
        if relative.is_empty() {
            if text(key, "status") == "revoked" {
                return Err(format!(
                    "{DIRECTORY}/{KEYSET}: key `{}`: a revoked key must name a signed revocation statement",
                    text(key, "name")
                ));
            }
            return Ok(());
        }
        let result = self.revocation_inner(&relative, key, all);
        if result.is_err() {
            self.mark_statement_family_used(&relative);
        }
        result
    }

    fn revocation_inner(
        &mut self,
        relative: &str,
        key: &Value,
        all: &[Value],
    ) -> Result<(), String> {
        let at = format!("{DIRECTORY}/{relative}");
        let (bytes, statement) = self.statement(relative, "revoke")?;
        for field in ["alg", "key_id"] {
            if statement["key"][field] != key[field] {
                return Err(format!(
                    "{at}: key.{field} differs from the key set entry `{}`",
                    text(key, "name")
                ));
            }
        }
        if !self.statement_seal(relative, &bytes, key)? {
            return Err(format!(
                "{at}: missing a seal file from the revoked key `{}`",
                text(key, "name")
            ));
        }
        for signer in all.iter().filter(|signer| {
            signer["key_id"] != key["key_id"] && text(signer, "status") != "revoked"
        }) {
            self.statement_seal(relative, &bytes, signer)?;
        }
        Ok(())
    }
}

/// Check one release key directory against the schemas in `schemas`.
pub(crate) fn check_key_directory(directory: &Path, schemas: &Path) -> CheckResult<Vec<String>> {
    let mut issues = Vec::new();
    let files = list_files(directory, &mut issues)?;
    let mut unexpected = BTreeSet::new();
    for name in &files {
        let path = directory.join(name);
        let allowed = name == README
            || name == KEYSET
            || ((name.starts_with("transitions/") || name.starts_with("revocations/"))
                && name.ends_with(".json"));
        if !allowed {
            unexpected.insert(name.clone());
            issues.push(format!(
                "{DIRECTORY}/{name}: unexpected file; this directory holds public keys, statements, and statement seals only"
            ));
        }
        if fs::metadata(&path)?.len() > MAX_FILE_BYTES {
            issues.push(format!("{DIRECTORY}/{name}: file is too large"));
            continue;
        }
        let content = String::from_utf8_lossy(&fs::read(&path)?).to_ascii_lowercase();
        if let Some(marker) = FORBIDDEN.iter().find(|marker| content.contains(*marker)) {
            issues.push(format!(
                "{DIRECTORY}/{name}: contains `{marker}`; never commit private or encrypted key material"
            ));
        }
    }
    let readme = fs::read_to_string(directory.join(README)).unwrap_or_default();
    if readme.is_empty() {
        issues.push(format!("{DIRECTORY}/{README}: missing"));
    }
    if !files.contains(KEYSET) {
        issues.push(format!("{DIRECTORY}/{KEYSET}: missing"));
        return Ok(issues);
    }
    let schema_paths = ["release-keys", "release-key-statement", "file-seal"]
        .map(|name| schemas.join(format!("{name}.schema.json")));
    let registry = schema_registry(&schema_paths)?;
    let keyset = match fs::read(directory.join(KEYSET))
        .map_err(|error| error.to_string())
        .and_then(|bytes| parse_json_no_duplicate_keys(&bytes).map_err(|error| error.to_string()))
    {
        Ok(value) => value,
        Err(error) => {
            issues.push(format!("{DIRECTORY}/{KEYSET}: {error}"));
            return Ok(issues);
        }
    };
    if let Err(error) = validate_with_registry(&read_json(&schema_paths[0])?, &keyset, &registry) {
        issues.push(format!("{DIRECTORY}/{KEYSET}: {error}"));
        return Ok(issues);
    }
    let keys = keyset["keys"].as_array().cloned().unwrap_or_default();
    let no_key = keys.is_empty();
    if no_key != readme.contains(NO_KEY_SENTENCE) {
        issues.push(format!(
            "{DIRECTORY}/{README}: must say `{NO_KEY_SENTENCE}` exactly while the key set is empty, and must not say it once a key is listed"
        ));
    }
    let mut checker = Checker {
        directory,
        registry,
        seal_schema: read_json(&schema_paths[2])?,
        statement_schema: read_json(&schema_paths[1])?,
        files: &files,
        used: BTreeSet::from([README.to_owned(), KEYSET.to_owned()]),
    };
    let (mut names, mut ids, mut statements) = (BTreeSet::new(), BTreeSet::new(), BTreeSet::new());
    let mut later = false;
    for (index, key) in keys.iter().enumerate() {
        let name = text(key, "name");
        let at = format!("{DIRECTORY}/{KEYSET}: key `{name}`");
        if !names.insert(name) || !ids.insert(text(key, "key_id")) {
            issues.push(format!("{at}: duplicate name or key_id"));
        }
        let alg = text(key, "alg");
        match decode_base64(text(key, "pubkey_b64")) {
            Some(pubkey) => {
                if expected_pubkey_len(alg).is_some_and(|expected| pubkey.len() != expected) {
                    issues.push(format!(
                        "{at}: pubkey_b64 decoded length {} does not match algorithm `{alg}`",
                        pubkey.len()
                    ));
                }
                if key_id(alg, &pubkey) != text(key, "key_id") {
                    issues.push(format!(
                        "{at}: key_id is not SHA-256(alg || \":\" || public key bytes)"
                    ));
                }
            }
            None => issues.push(format!(
                "{at}: key_id is not SHA-256(alg || \":\" || public key bytes)"
            )),
        }
        let introduced_by = text(key, "introduced_by");
        if introduced_by == "genesis" {
            if later {
                issues.push(format!(
                    "{at}: genesis keys must come before every added key"
                ));
            }
        } else {
            if index == 0 {
                issues.push(format!("{at}: the first key must be a genesis key"));
            }
            later = true;
            if !statements.insert(introduced_by) {
                issues.push(format!(
                    "{at}: each added key needs its own transition statement"
                ));
            }
            if let Err(issue) = checker.transition(key, &keys[..index]) {
                issues.push(issue);
            }
        }
        let retirement = text(key, "retirement");
        if !retirement.is_empty() && !statements.insert(retirement) {
            issues.push(format!("{at}: each statement path may be named only once"));
        }
        let revocation = text(key, "revocation");
        if !revocation.is_empty() && !statements.insert(revocation) {
            issues.push(format!("{at}: each statement path may be named only once"));
        }
        if let Err(issue) = checker.retirement(key, &keys) {
            issues.push(issue);
        }
        if let Err(issue) = checker.revocation(key, &keys) {
            issues.push(issue);
        }
    }
    for name in files
        .difference(&checker.used)
        .filter(|name| !unexpected.contains(*name))
    {
        issues.push(format!(
            "{DIRECTORY}/{name}: not named by the key set; remove it or list the key it belongs to"
        ));
    }
    Ok(issues)
}

/// The lines of one top-level job in a workflow, without its `name:` header line.
fn job_body<'a>(workflow: &'a str, job: &str) -> Option<Vec<&'a str>> {
    let mut lines = workflow.lines();
    let mut job_indent: Option<usize> = None;
    for line in &mut lines {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let indent = line.len() - line.trim_start_matches([' ', '\t']).len();
        if indent > 0 {
            let without_comment = trimmed.split('#').next().unwrap_or("").trim();
            if without_comment == format!("{job}:") {
                job_indent = Some(indent);
                break;
            }
        }
    }
    let header_indent = job_indent?;
    Some(
        lines
            .take_while(|line| {
                let trimmed = line.trim();
                trimmed.is_empty()
                    || trimmed.starts_with('#')
                    || line.len() - line.trim_start_matches([' ', '\t']).len() > header_indent
            })
            .collect(),
    )
}

fn strip_inline_comment(raw: &str) -> &str {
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
                return raw[..index].trim_end();
            }
            _ => {}
        }
    }
    raw
}

fn uncommented_lines<'a>(lines: impl IntoIterator<Item = &'a str>) -> String {
    let mut out = String::new();
    for line in lines {
        let active = strip_inline_comment(line);
        if active.trim().is_empty() {
            continue;
        }
        out.push_str(active);
        out.push('\n');
    }
    out
}

fn job_is_conditional(lines: &[&str]) -> bool {
    let mut steps_indent: Option<usize> = None;
    for line in lines {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let indent = line.len() - line.trim_start_matches([' ', '\t']).len();
        let code = strip_inline_comment(trimmed).trim();
        if steps_indent.is_none() && (code == "steps:" || code.starts_with("steps:")) {
            steps_indent = Some(indent);
            continue;
        }
        let at_job_level = match steps_indent {
            None => true,
            Some(steps) => indent <= steps,
        };
        if at_job_level
            && (code.starts_with("if:") || code.starts_with("\"if\":") || code.starts_with("'if':"))
        {
            return true;
        }
    }
    false
}

/// Check that the workflows keep the release seal verification and never hold a signing key.
pub(crate) fn check_seal_workflows(root: &Path) -> CheckResult<Vec<String>> {
    let mut issues = Vec::new();
    let published = fs::read_to_string(root.join(PUBLISHED_WORKFLOW))?;
    match job_body(&published, SEAL_JOB) {
        None => issues.push(format!(
            "{PUBLISHED_WORKFLOW}: missing the `{SEAL_JOB}` job that verifies release manifest seals"
        )),
        Some(lines) => {
            let active_body = uncommented_lines(lines.iter().copied());
            for needle in SEAL_JOB_NEEDLES {
                if !active_body.contains(needle) {
                    issues.push(format!(
                        "{PUBLISHED_WORKFLOW}: the `{SEAL_JOB}` job must contain `{needle}`"
                    ));
                }
            }
            if job_is_conditional(&lines) {
                issues.push(format!(
                    "{PUBLISHED_WORKFLOW}: the `{SEAL_JOB}` job must not be conditional"
                ));
            }
            if active_body.contains("continue-on-error")
                || active_body.contains("|| true")
                || active_body.contains("|| :")
                || active_body.contains("|| exit 0")
                || active_body.contains("; true")
                || active_body.contains("set +e")
            {
                issues.push(format!(
                    "{PUBLISHED_WORKFLOW}: the `{SEAL_JOB}` job must not ignore a failed step"
                ));
            }
        }
    }
    let release = fs::read_to_string(root.join(RELEASE_WORKFLOW))?;
    if !release.contains(RUNBOOK) {
        issues.push(format!(
            "{RELEASE_WORKFLOW}: draft release notes must point at {RUNBOOK} for seals added before publishing"
        ));
    }
    for forbidden in ["seal-file", "keygen", "private_key", ".key.json"] {
        if release.contains(forbidden) {
            issues.push(format!(
                "{RELEASE_WORKFLOW}: must not contain `{forbidden}`; release seals are made offline by the owner and no signing key belongs in a workflow"
            ));
        }
    }
    let ci = fs::read_to_string(root.join(CI_WORKFLOW))?;
    let active_ci = uncommented_lines(ci.lines());
    if !active_ci
        .lines()
        .any(|line| line.contains(CI_NEEDLE) && !line.contains("|| true"))
    {
        issues.push(format!(
            "{CI_WORKFLOW}: must run `{CI_NEEDLE}` so statement seals in {DIRECTORY} are verified cryptographically"
        ));
    }
    Ok(issues)
}

/// Check `release/keys` and the workflows that verify release seals.
pub fn check_release_keys(root: &Path) -> CheckResult<Vec<String>> {
    let mut issues = check_key_directory(&root.join(DIRECTORY), &root.join("schemas"))?;
    issues.extend(check_seal_workflows(root)?);
    Ok(issues)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;
    use std::path::PathBuf;

    const TRANSITION: &str = "transitions/0001-add-second-test-key.json";
    const RETIREMENT: &str = "transitions/0002-retire-second-test-key.json";
    const REVOCATION: &str = "revocations/0001-revoke-second-test-key.json";

    fn root() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
    }

    /// A fixture key set from the test vectors, written to a temporary directory. The keys are
    /// public test keys; nothing is written under `release/keys`.
    fn fixture(id: &str) -> (tempfile::TempDir, BTreeMap<String, String>) {
        let vectors =
            read_json(&root().join("conformance/vectors/file-seal-vectors.json")).unwrap();
        let set = vectors["key_sets"]
            .as_array()
            .unwrap()
            .iter()
            .find(|set| set["id"] == id)
            .unwrap();
        let files: BTreeMap<String, String> = serde_json::from_value(set["files"].clone()).unwrap();
        let dir = tempfile::tempdir().unwrap();
        for (path, content) in &files {
            write(dir.path(), path, content);
        }
        write(
            dir.path(),
            README,
            "Test key set. These are public test keys.\n",
        );
        (dir, files)
    }

    fn write(directory: &Path, relative: &str, content: &str) {
        let path = directory.join(relative);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
    }

    fn issues(directory: &Path) -> Vec<String> {
        check_key_directory(directory, &root().join("schemas")).unwrap()
    }

    fn one_issue(directory: &Path, needle: &str) {
        let found = issues(directory);
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].contains(needle), "{found:?}");
    }

    fn edit(directory: &Path, relative: &str, change: impl FnOnce(&mut Value)) {
        let mut value = read_json(&directory.join(relative)).unwrap();
        change(&mut value);
        write(
            directory,
            relative,
            &serde_json::to_string_pretty(&value).unwrap(),
        );
    }

    fn seal_of(files: &BTreeMap<String, String>, statement: &str, key: usize) -> String {
        let keyset: Value = serde_json::from_str(&files[KEYSET]).unwrap();
        format!(
            "{}.{}.seal.json",
            statement.strip_suffix(".json").unwrap(),
            keyset["keys"][key]["key_id"].as_str().unwrap()
        )
    }

    #[test]
    fn real_repository_ships_no_release_key_and_keeps_the_workflow_checks() {
        let issues = check_release_keys(&root()).unwrap();
        assert!(issues.is_empty(), "{issues:?}");
        let keyset = read_json(&root().join(DIRECTORY).join(KEYSET)).unwrap();
        assert_eq!(keyset["state"], "no_release_key");
        assert_eq!(keyset["keys"], serde_json::json!([]));
    }

    #[test]
    fn every_fixture_key_set_passes() {
        for id in [
            "ed25519-genesis-adds-second",
            "ed25519-second-retired",
            "ed25519-second-revoked",
            "hybrid-and-slh-dsa-genesis",
            "hybrid-adds-slh-dsa",
        ] {
            let (dir, _) = fixture(id);
            assert_eq!(issues(dir.path()), Vec::<String>::new(), "{id}");
        }
    }

    #[test]
    fn missing_files_and_state_wording_are_reported() {
        let dir = tempfile::tempdir().unwrap();
        let found = issues(dir.path());
        assert_eq!(found.len(), 2, "{found:?}");
        assert!(found[0].contains("README.md: missing"));
        assert!(found[1].contains("keyset.json: missing"));
        assert!(check_key_directory(&dir.path().join("absent"), &root().join("schemas")).is_err());

        let empty = r#"{"keyset_version":"agentciv-release-keys/0.1-draft","state":"no_release_key","keys":[]}"#;
        write(dir.path(), KEYSET, empty);
        write(dir.path(), README, "Keys are listed below.\n");
        one_issue(dir.path(), NO_KEY_SENTENCE);
        write(dir.path(), README, &format!("{NO_KEY_SENTENCE}.\n"));
        assert!(issues(dir.path()).is_empty());

        write(dir.path(), KEYSET, "not json");
        one_issue(dir.path(), "keyset.json: expected");
        write(dir.path(), KEYSET, r#"{"keyset_version":"other"}"#);
        one_issue(dir.path(), "keyset.json:");

        let (dir, _) = fixture("ed25519-genesis-adds-second");
        write(dir.path(), README, &format!("{NO_KEY_SENTENCE}.\n"));
        one_issue(dir.path(), "must not say it once a key is listed");
    }

    #[test]
    fn private_material_and_stray_files_are_reported() {
        let (dir, _) = fixture("ed25519-genesis-adds-second");
        write(dir.path(), "release.key.json", "{}");
        one_issue(dir.path(), "release.key.json: unexpected file");
        fs::remove_file(dir.path().join("release.key.json")).unwrap();

        for marker in FORBIDDEN {
            write(dir.path(), "transitions/note.json", marker);
            let found = issues(dir.path());
            assert!(
                found.iter().any(|issue| issue.contains("never commit")),
                "{found:?}"
            );
            assert!(
                found
                    .iter()
                    .any(|issue| issue.contains("not named by the key set"))
            );
        }
        fs::remove_file(dir.path().join("transitions/note.json")).unwrap();

        write(dir.path(), "transitions/readme.txt", "x");
        one_issue(dir.path(), "readme.txt: unexpected file");
        fs::remove_file(dir.path().join("transitions/readme.txt")).unwrap();

        fs::create_dir(dir.path().join("private")).unwrap();
        one_issue(dir.path(), "private: only README.md");
        fs::remove_dir(dir.path().join("private")).unwrap();
        fs::create_dir(dir.path().join("transitions/deeper")).unwrap();
        one_issue(dir.path(), "only plain files belong here");
        fs::remove_dir(dir.path().join("transitions/deeper")).unwrap();

        let big = "x".repeat(MAX_FILE_BYTES as usize + 1);
        write(dir.path(), "revocations/big.json", &big);
        let found = issues(dir.path());
        assert!(
            found.iter().any(|issue| issue.contains("too large")),
            "{found:?}"
        );
    }

    #[test]
    fn key_set_structure_rules_are_reported() {
        let (dir, _) = fixture("hybrid-and-slh-dsa-genesis");
        edit(dir.path(), KEYSET, |set| {
            set["keys"][1]["name"] = set["keys"][0]["name"].clone();
        });
        one_issue(dir.path(), "duplicate name or key_id");

        let (dir, _) = fixture("hybrid-and-slh-dsa-genesis");
        edit(dir.path(), KEYSET, |set| {
            set["keys"][1]["key_id"] = Value::from("0".repeat(64));
        });
        one_issue(dir.path(), "key_id is not SHA-256");
        edit(dir.path(), KEYSET, |set| {
            set["keys"][1]["pubkey_b64"] = Value::from(format!("{}=!=", "A".repeat(41)));
        });
        let found = issues(dir.path());
        assert!(found[0].contains("keyset.json:"), "{found:?}");

        let (dir, _) = fixture("ed25519-genesis-adds-second");
        edit(dir.path(), KEYSET, |set| {
            set["keys"].as_array_mut().unwrap().reverse();
        });
        let found = issues(dir.path());
        assert!(
            found
                .iter()
                .any(|issue| issue.contains("the first key must be a genesis key"))
        );
        assert!(
            found
                .iter()
                .any(|issue| issue.contains("genesis keys must come before"))
        );
        assert!(
            found
                .iter()
                .any(|issue| issue.contains("listed earlier that is not revoked"))
        );

        let (dir, _) = fixture("ed25519-genesis-adds-second");
        edit(dir.path(), KEYSET, |set| {
            let mut third = set["keys"][1].clone();
            third["name"] = Value::from("test-only-third");
            set["keys"].as_array_mut().unwrap().push(third);
        });
        let found = issues(dir.path());
        assert!(
            found
                .iter()
                .any(|issue| issue.contains("duplicate name or key_id"))
        );
        assert!(
            found
                .iter()
                .any(|issue| issue.contains("its own transition statement"))
        );
    }

    #[test]
    fn an_added_key_needs_a_matching_statement_and_both_seal_files() {
        let (dir, files) = fixture("ed25519-genesis-adds-second");
        let by_first = seal_of(&files, TRANSITION, 0);
        let by_second = seal_of(&files, TRANSITION, 1);

        fs::remove_file(dir.path().join(TRANSITION)).unwrap();
        one_issue(dir.path(), "statement named by the key set is missing");
        write(dir.path(), TRANSITION, &files[TRANSITION]);

        fs::remove_file(dir.path().join(&by_second)).unwrap();
        let found = issues(dir.path());
        assert!(
            found[0].contains("missing a seal file from the new key"),
            "{found:?}"
        );
        write(dir.path(), &by_second, &files[&by_second]);

        fs::remove_file(dir.path().join(&by_first)).unwrap();
        one_issue(dir.path(), "listed earlier that is not revoked");
        // The new key's own seal under the earlier key's file name names the wrong key.
        write(dir.path(), &by_first, &files[&by_second]);
        one_issue(dir.path(), "key_id does not match");
        write(dir.path(), &by_first, &files[&by_first]);
        assert!(issues(dir.path()).is_empty());

        // A revoked earlier key cannot add a key, and must name a revocation statement.
        edit(dir.path(), KEYSET, |set| {
            set["keys"][0]["status"] = Value::from("revoked");
            set["keys"][0]["status_changed_at"] = Value::from("2026-12-02T00:00:00Z");
        });
        let found = issues(dir.path());
        assert!(
            found
                .iter()
                .any(|issue| issue.contains("listed earlier that is not revoked")),
            "{found:?}"
        );
        assert!(
            found
                .iter()
                .any(|issue| issue.contains("must name a signed revocation statement")),
            "{found:?}"
        );
        write(dir.path(), KEYSET, &files[KEYSET]);

        // A statement edited after sealing no longer matches the seal files.
        write(
            dir.path(),
            TRANSITION,
            &files[TRANSITION].replace("Synthetic", "Different"),
        );
        one_issue(dir.path(), "subject_sha256 does not match");
        write(dir.path(), TRANSITION, &format!("{} ", files[TRANSITION]));
        one_issue(dir.path(), "subject_sha256 does not match");
        write(dir.path(), TRANSITION, &files[TRANSITION]);

        edit(dir.path(), TRANSITION, |statement| {
            statement["key"]["not_before"] = Value::from("2027-01-01T00:00:00Z");
        });
        one_issue(dir.path(), "key.not_before differs");

        write(dir.path(), TRANSITION, "not json");
        one_issue(dir.path(), "expected");
        write(dir.path(), TRANSITION, "{}");
        one_issue(dir.path(), TRANSITION);
        write(dir.path(), TRANSITION, &files[TRANSITION]);

        // Seal files that are malformed, off schema, or bound to something else.
        write(dir.path(), &by_first, "not json");
        one_issue(dir.path(), &by_first);
        write(dir.path(), &by_first, "{}");
        one_issue(dir.path(), &by_first);
        write(dir.path(), &by_first, &files[&by_first]);
        edit(dir.path(), &by_first, |seal| {
            seal["purpose"] = Value::from("agentciv-release-manifest");
        });
        one_issue(dir.path(), "purpose does not match");
        write(dir.path(), &by_first, &files[&by_first]);
        edit(dir.path(), &by_first, |seal| {
            seal["subject_name"] = Value::from("other.json");
        });
        one_issue(dir.path(), "subject_name does not match");
        write(dir.path(), &by_first, &files[&by_first]);
        edit(dir.path(), &by_first, |seal| {
            seal["subject_bytes"] = Value::from(1);
        });
        one_issue(dir.path(), "subject_bytes does not match");
    }

    #[test]
    fn a_published_retirement_needs_a_matching_statement_and_self_seal_file() {
        let (dir, files) = fixture("ed25519-second-retired");
        let by_second = seal_of(&files, RETIREMENT, 1);
        assert!(issues(dir.path()).is_empty());

        fs::remove_file(dir.path().join(&by_second)).unwrap();
        one_issue(dir.path(), "missing a seal file from the retired key");
        write(dir.path(), &by_second, &files[&by_second]);

        // An add statement is not a retirement.
        write(dir.path(), RETIREMENT, &files[TRANSITION]);
        one_issue(dir.path(), "expected a statement with action retire");
        write(dir.path(), RETIREMENT, &files[RETIREMENT]);

        edit(dir.path(), RETIREMENT, |statement| {
            statement["key"]["key_id"] = Value::from("0".repeat(64));
        });
        one_issue(dir.path(), "key.key_id differs");
        write(dir.path(), RETIREMENT, &files[RETIREMENT]);

        edit(dir.path(), KEYSET, |set| {
            set["keys"][1]["status_changed_at"] = Value::from("2026-12-03T00:00:00Z");
        });
        one_issue(dir.path(), "created_at differs from status_changed_at");
        write(dir.path(), KEYSET, &files[KEYSET]);

        fs::remove_file(dir.path().join(RETIREMENT)).unwrap();
        let found = issues(dir.path());
        assert!(
            found[0].contains("statement named by the key set is missing"),
            "{found:?}"
        );

        // A retired key without a published statement is refused in release/keys.
        let (dir, files) = fixture("ed25519-second-retired");
        edit(dir.path(), KEYSET, |set| {
            set["keys"][1].as_object_mut().unwrap().remove("retirement");
        });
        fs::remove_file(dir.path().join(RETIREMENT)).unwrap();
        fs::remove_file(dir.path().join(seal_of(&files, RETIREMENT, 0))).unwrap();
        fs::remove_file(dir.path().join(seal_of(&files, RETIREMENT, 1))).unwrap();
        one_issue(dir.path(), "must name a signed retirement statement");
    }

    #[test]
    fn a_published_revocation_needs_a_matching_statement_and_self_seal_file() {
        let (dir, files) = fixture("ed25519-second-revoked");
        let by_second = seal_of(&files, REVOCATION, 1);
        assert!(issues(dir.path()).is_empty());

        fs::remove_file(dir.path().join(&by_second)).unwrap();
        one_issue(dir.path(), "missing a seal file from the revoked key");
        write(dir.path(), &by_second, &files[&by_second]);

        // An add statement is not a revocation.
        write(dir.path(), REVOCATION, &files[TRANSITION]);
        one_issue(dir.path(), "expected a statement with action revoke");
        write(dir.path(), REVOCATION, &files[REVOCATION]);

        edit(dir.path(), REVOCATION, |statement| {
            statement["key"]["key_id"] = Value::from("0".repeat(64));
        });
        one_issue(dir.path(), "key.key_id differs");
        write(dir.path(), REVOCATION, &files[REVOCATION]);

        fs::remove_file(dir.path().join(REVOCATION)).unwrap();
        let found = issues(dir.path());
        assert!(
            found[0].contains("statement named by the key set is missing"),
            "{found:?}"
        );

        // A revoked key without a published statement is refused in release/keys.
        let (dir, files) = fixture("ed25519-second-revoked");
        edit(dir.path(), KEYSET, |set| {
            set["keys"][1].as_object_mut().unwrap().remove("revocation");
        });
        fs::remove_file(dir.path().join(REVOCATION)).unwrap();
        fs::remove_file(dir.path().join(seal_of(&files, REVOCATION, 1))).unwrap();
        one_issue(dir.path(), "must name a signed revocation statement");
    }

    #[test]
    fn base64_decoding_is_strict_enough_for_key_ids() {
        assert_eq!(decode_base64("AAEC"), Some(vec![0, 1, 2]));
        assert_eq!(decode_base64("AAE="), Some(vec![0, 1]));
        assert_eq!(decode_base64("AA=="), Some(vec![0]));
        for bad in ["", "AAE", "A===", "AAE!", "AB==", "AA=A"] {
            assert_eq!(decode_base64(bad), None, "{bad}");
        }
    }

    fn workflows(published: &str, release: &str, ci: &str) -> Vec<String> {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), PUBLISHED_WORKFLOW, published);
        write(dir.path(), RELEASE_WORKFLOW, release);
        write(dir.path(), CI_WORKFLOW, ci);
        check_seal_workflows(dir.path()).unwrap()
    }

    fn good_published() -> String {
        let mut text = "jobs:\n  verify:\n    steps: []\n  release-seal:\n    steps:\n".to_owned();
        for needle in SEAL_JOB_NEEDLES {
            text.push_str(&format!("      - run: {needle}\n"));
        }
        text.push_str("        if: env.SEAL_REQUIRED == 'true'\n");
        text
    }

    #[test]
    fn the_seal_verification_job_cannot_be_dropped_or_weakened() {
        let release = format!("notes: see {RUNBOOK}\n");
        let ci = format!("run: {CI_NEEDLE}\n");
        let good = good_published();
        assert_eq!(workflows(&good, &release, &ci), Vec::<String>::new());

        let found = workflows("jobs:\n  verify:\n    steps: []\n", &release, &ci);
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].contains("missing the `release-seal` job"));

        // The needles must sit inside the job, not in a later job or a comment elsewhere.
        let moved = good.replace(
            "  release-seal:",
            "  release-seal:\n    steps: []\n  other:",
        );
        assert_eq!(
            workflows(&moved, &release, &ci).len(),
            SEAL_JOB_NEEDLES.len()
        );

        for needle in SEAL_JOB_NEEDLES {
            let found = workflows(&good.replace(needle, "echo skipped"), &release, &ci);
            assert_eq!(found.len(), 1, "{needle}: {found:?}");
            assert!(found[0].contains(needle));
        }
        let conditional = good.replace(
            "    steps:\n      - run: release",
            "    if: false\n    steps:\n      - run: release",
        );
        let found = workflows(&conditional, &release, &ci);
        assert!(
            found
                .iter()
                .any(|issue| issue.contains("must not be conditional")),
            "{found:?}"
        );
        for ignore in [
            "        continue-on-error: true\n",
            "      - run: false || true\n",
        ] {
            let found = workflows(&format!("{good}{ignore}"), &release, &ci);
            assert_eq!(found.len(), 1, "{found:?}");
            assert!(found[0].contains("must not ignore a failed step"));
        }

        let found = workflows(&good, "notes: none\n", &ci);
        assert!(found[0].contains("docs/RELEASE_SIGNING.md"), "{found:?}");
        for forbidden in ["seal-file", "keygen", "private_key", ".key.json"] {
            let found = workflows(&good, &format!("{release}run: x {forbidden}\n"), &ci);
            assert_eq!(found.len(), 1, "{found:?}");
            assert!(found[0].contains("no signing key belongs in a workflow"));
        }
        let found = workflows(&good, &release, "run: cargo test\n");
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].contains("verify-release-keys release/keys"));

        let dir = tempfile::tempdir().unwrap();
        assert!(check_seal_workflows(dir.path()).is_err());
    }

    #[test]
    fn commented_seal_commands_indented_job_if_stray_seals_wrong_key_len_and_dup_keys_are_refused()
    {
        let release = format!("notes: see {RUNBOOK}\n");
        let good = good_published();
        let commented_ci = format!("      # - run: {CI_NEEDLE}\n");
        let found = workflows(&good, &release, &commented_ci);
        assert_eq!(found.len(), 1, "{found:?}");

        let commented_published = good.replace("verify-release-keys", "# verify-release-keys");
        let found = workflows(
            &commented_published,
            &release,
            &format!("run: {CI_NEEDLE}\n"),
        );
        assert!(
            found.iter().any(|i| i.contains("verify-release-keys")),
            "{found:?}"
        );

        let indented_if = good.replace("    steps:", "      if: false\n    steps:");
        let found = workflows(&indented_if, &release, &format!("run: {CI_NEEDLE}\n"));
        assert!(
            found.iter().any(|i| i.contains("must not be conditional")),
            "{found:?}"
        );

        // Stray forged seal file sharing statement stem is rejected when statement succeeds.
        let (dir, _) = fixture("ed25519-genesis-adds-second");
        write(
            dir.path(),
            "transitions/0001-add-second-test-key.forged.seal.json",
            "{}",
        );
        one_issue(dir.path(), "not named by the key set");

        // Wrong decoded pubkey length (33 bytes instead of 32 for ed25519) passes schema length
        // and matches key_id, so the decoded byte length check must catch it.
        let (dir, _) = fixture("ed25519-genesis-adds-second");
        let wrong_len_b64 = "A".repeat(44);
        let wrong_len_id = key_id("ed25519", &[0u8; 33]);
        edit(dir.path(), KEYSET, |set| {
            set["keys"][0]["pubkey_b64"] = Value::from(wrong_len_b64);
            set["keys"][0]["key_id"] = Value::from(wrong_len_id);
        });
        let found = issues(dir.path());
        assert!(
            found.iter().any(|i| i.contains("decoded length")),
            "{found:?}"
        );

        // Duplicate JSON keys in keyset.json are refused.
        let (dir, _) = fixture("ed25519-genesis-adds-second");
        let dup = r#"{"keyset_version":"agentciv-release-keys/0.1-draft","state":"no_release_key","state":"active","keys":[]}"#;
        write(dir.path(), KEYSET, dup);
        let found = issues(dir.path());
        assert!(
            found.iter().any(|i| i.contains("duplicate JSON key")),
            "{found:?}"
        );

        // Job-level `if:` placed after `steps:` and alternative shell error suppression are refused.
        let post_steps_if = format!("{good}    if: false\n");
        let found = workflows(&post_steps_if, &release, &format!("run: {CI_NEEDLE}\n"));
        assert!(
            found.iter().any(|i| i.contains("must not be conditional")),
            "{found:?}"
        );
        for suppress in ["|| :", "|| exit 0", "; true", "set +e"] {
            let suppressed = format!("{good}      - run: echo ok {suppress}\n");
            let found = workflows(&suppressed, &release, &format!("run: {CI_NEEDLE}\n"));
            assert!(
                found
                    .iter()
                    .any(|i| i.contains("must not ignore a failed step")),
                "{suppress}: {found:?}"
            );
        }
    }
}
