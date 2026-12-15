//! Release notice inventory freshness check.
//!
//! This mirrors the release preflight in `.github/workflows/release.yml` so a
//! change to `Cargo.lock`, `rust-toolchain.toml`, or the aggregate notice file
//! that leaves `release/NOTICE_INVENTORY.json` stale fails ordinary CI and the
//! local checker instead of failing only when a release is attempted. It checks
//! recorded digests and byte slices; it is not a license review.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Component, Path};

use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::{CheckResult, parse_json_no_duplicate_keys};

const INVENTORY: &str = "release/NOTICE_INVENTORY.json";
const NOTICES: &str = "release/THIRD_PARTY_NOTICES.txt";
const REGISTRY_SOURCE: &str = "registry+https://github.com/rust-lang/crates.io-index";

const REFRESH_HINT: &str = "refresh release/NOTICE_INVENTORY.json and release/THIRD_PARTY_NOTICES.txt for the exact lock: add or remove entries[] and their notice byte slices for changed registry packages, recompute byte offsets and slice sha256 values, then update counts, scope, source_lock_sha256, toolchain_file_sha256, notices_sha256, and a maintenance delta block, following the existing maintenance_v0_1_* records";

fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn check_digest(
    issues: &mut Vec<String>,
    inventory: &Value,
    field: &str,
    file: &str,
    actual: &str,
) {
    match inventory.get(field).and_then(Value::as_str) {
        Some(recorded) if recorded == actual => {}
        Some(recorded) => issues.push(format!(
            "{INVENTORY}: {field} is {recorded} but sha256({file}) is {actual}; {file} changed without a notice inventory refresh; {REFRESH_HINT}"
        )),
        None => issues.push(format!("{INVENTORY}: {field} must be a string")),
    }
}

fn safe_repo_file(root: &Path, canonical_root: &Path, relative: &str) -> Result<Vec<u8>, String> {
    if relative.is_empty() || relative.contains('\\') || relative.chars().any(char::is_control) {
        return Err("filename must be a safe repository-relative path".into());
    }
    let path = Path::new(relative);
    if !path
        .components()
        .all(|component| matches!(component, Component::Normal(_)))
    {
        return Err("filename must not be absolute or contain `..` traversal".into());
    }
    let full = root.join(path);
    let meta = fs::symlink_metadata(&full).map_err(|error| error.to_string())?;
    if meta.file_type().is_symlink() || !meta.file_type().is_file() {
        return Err(
            "original provider document must be a regular file, not a symlink or special device"
                .into(),
        );
    }
    let canonical = full.canonicalize().map_err(|error| error.to_string())?;
    if !canonical.starts_with(canonical_root) {
        return Err("original provider document escapes repository root".into());
    }
    fs::read(&canonical).map_err(|error| error.to_string())
}

fn parse_lock_registry_packages(lock_text: &str) -> BTreeMap<(String, String), String> {
    let mut result = BTreeMap::new();
    let mut name: Option<String> = None;
    let mut version: Option<String> = None;
    let mut source: Option<String> = None;
    let mut checksum: Option<String> = None;

    let flush = |result: &mut BTreeMap<(String, String), String>,
                 name: &mut Option<String>,
                 version: &mut Option<String>,
                 source: &mut Option<String>,
                 checksum: &mut Option<String>| {
        if source.as_deref() == Some(REGISTRY_SOURCE)
            && let (Some(n), Some(v)) = (name.take(), version.take())
        {
            result.insert((n, v), checksum.take().unwrap_or_default());
        } else {
            *name = None;
            *version = None;
            *checksum = None;
        }
        *source = None;
    };

    for raw_line in lock_text.lines() {
        let line = raw_line.trim();
        if line == "[[package]]" {
            flush(
                &mut result,
                &mut name,
                &mut version,
                &mut source,
                &mut checksum,
            );
            continue;
        }
        if let Some((key, val)) = line.split_once('=') {
            let key = key.trim();
            let val = val.trim();
            if val.starts_with('"') && val.ends_with('"') && val.len() >= 2 {
                let unquoted = val[1..val.len() - 1].to_owned();
                match key {
                    "name" => name = Some(unquoted),
                    "version" => version = Some(unquoted),
                    "source" => source = Some(unquoted),
                    "checksum" => checksum = Some(unquoted),
                    _ => {}
                }
            }
        }
    }
    flush(
        &mut result,
        &mut name,
        &mut version,
        &mut source,
        &mut checksum,
    );
    result
}

fn check_slice(
    root: &Path,
    canonical_root: &Path,
    aggregate: &[u8],
    label: &str,
    notice: &Value,
    issues: &mut Vec<String>,
) {
    let offset = notice.get("byte_offset").and_then(Value::as_u64);
    let length = notice.get("byte_length").and_then(Value::as_u64);
    let (Some(offset), Some(length)) = (offset, length) else {
        issues.push(format!(
            "{INVENTORY}: {label}: invalid notice slice bounds (byte_offset and byte_length must be non-negative integers)"
        ));
        return;
    };
    let end = offset.checked_add(length);
    if length == 0 || end.is_none_or(|end| end > aggregate.len() as u64) {
        issues.push(format!(
            "{INVENTORY}: {label}: invalid notice slice bounds {offset}+{length} for {NOTICES} of {} bytes; {REFRESH_HINT}",
            aggregate.len()
        ));
        return;
    }
    let Some(expected) = notice.get("sha256").and_then(Value::as_str) else {
        issues.push(format!("{INVENTORY}: {label}: sha256 must be a string"));
        return;
    };
    // Both bounds were checked against the in-memory length above.
    let slice = &aggregate[offset as usize..(offset + length) as usize];
    let actual = sha256_hex(slice);
    if actual != expected {
        issues.push(format!(
            "{INVENTORY}: {label}: notice slice hash mismatch at {offset}+{length} (recorded {expected}, actual {actual}); {REFRESH_HINT}"
        ));
    }
    if let Some(original) = notice
        .get("original_document_sha256")
        .filter(|value| !value.is_null())
    {
        let Some(original) = original.as_str() else {
            issues.push(format!(
                "{INVENTORY}: {label}: original_document_sha256 must be a string"
            ));
            return;
        };
        let Some(filename) = notice.get("filename").and_then(Value::as_str) else {
            issues.push(format!(
                "{INVENTORY}: {label}: filename must be a string when original_document_sha256 is present"
            ));
            return;
        };
        match safe_repo_file(root, canonical_root, filename) {
            Ok(bytes) if sha256_hex(&bytes) == original => {}
            Ok(_) => issues.push(format!(
                "{INVENTORY}: {label}: original provider document hash mismatch for {filename}"
            )),
            Err(error) => issues.push(format!(
                "{INVENTORY}: {label}: cannot read original provider document {filename}: {error}"
            )),
        }
    }
}

fn is_sha256_hex(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

/// Check the release notice inventory against the exact lock, toolchain file,
/// and aggregate notice bytes, with the same rules as the release preflight.
pub fn check_notices(root: &Path) -> CheckResult<Vec<String>> {
    let canonical_root = root.canonicalize()?;
    let inventory: Value = parse_json_no_duplicate_keys(&fs::read(root.join(INVENTORY))?)?;
    let aggregate = fs::read(root.join(NOTICES))?;
    let lock = fs::read(root.join("Cargo.lock"))?;
    let toolchain = fs::read(root.join("rust-toolchain.toml"))?;
    let mut issues = Vec::new();

    if inventory.get("status").and_then(Value::as_str) != Some("reviewed_complete") {
        issues.push(format!(
            "{INVENTORY}: status must be \"reviewed_complete\" for a releasable inventory"
        ));
    }
    match inventory.get("release_blockers").and_then(Value::as_array) {
        Some(blockers) if blockers.is_empty() => {}
        Some(blockers) => issues.push(format!(
            "{INVENTORY}: release_blockers must be empty, found {} entries",
            blockers.len()
        )),
        None => issues.push(format!("{INVENTORY}: release_blockers must be an array")),
    }
    check_digest(
        &mut issues,
        &inventory,
        "source_lock_sha256",
        "Cargo.lock",
        &sha256_hex(&lock),
    );
    check_digest(
        &mut issues,
        &inventory,
        "toolchain_file_sha256",
        "rust-toolchain.toml",
        &sha256_hex(&toolchain),
    );
    check_digest(
        &mut issues,
        &inventory,
        "notices_sha256",
        NOTICES,
        &sha256_hex(&aggregate),
    );

    let lock_packages = parse_lock_registry_packages(&String::from_utf8_lossy(&lock));
    if lock_packages.is_empty() {
        issues.push(format!(
            "{INVENTORY}: Cargo.lock contains zero registry packages; refusing unverified lock file"
        ));
    }
    for ((pkg_name, pkg_version), checksum) in &lock_packages {
        if !is_sha256_hex(checksum) {
            issues.push(format!(
                "{INVENTORY}: Cargo.lock registry package {pkg_name} {pkg_version} is missing a valid 64-hex checksum"
            ));
        }
    }
    let mut groups = Vec::new();
    match inventory.get("entries").and_then(Value::as_array) {
        Some(entries) => {
            let mut seen_packages = BTreeMap::new();
            for (index, entry) in entries.iter().enumerate() {
                let name = entry.get("name").and_then(Value::as_str).unwrap_or("?");
                let label = format!("entries[{index}] ({name})");
                if let Some(version) = entry.get("version").and_then(Value::as_str) {
                    let key = (name.to_owned(), version.to_owned());
                    if seen_packages.insert(key.clone(), index).is_some() {
                        issues.push(format!(
                            "{INVENTORY}: {label}: duplicate registry package entry {name} {version}"
                        ));
                    }
                    if !lock_packages.is_empty() {
                        match lock_packages.get(&key) {
                            None => issues.push(format!(
                                "{INVENTORY}: {label}: package {name} {version} is not in Cargo.lock"
                            )),
                            Some(expected_checksum) => {
                                let recorded = entry
                                    .get("registry_archive_sha256")
                                    .and_then(Value::as_str)
                                    .unwrap_or("");
                                if is_sha256_hex(expected_checksum) && recorded != expected_checksum
                                {
                                    issues.push(format!(
                                        "{INVENTORY}: {label}: registry_archive_sha256 does not match Cargo.lock checksum for {name} {version}"
                                    ));
                                }
                            }
                        }
                    }
                } else {
                    issues.push(format!("{INVENTORY}: {label}: version must be a string"));
                }
                groups.push((label, entry, true));
            }
            for (pkg_name, pkg_version) in lock_packages.keys() {
                if !seen_packages.contains_key(&(pkg_name.clone(), pkg_version.clone())) {
                    issues.push(format!(
                        "{INVENTORY}: Cargo.lock registry package {pkg_name} {pkg_version} is missing from entries[]"
                    ));
                }
            }
        }
        None => issues.push(format!("{INVENTORY}: entries must be an array")),
    }
    match inventory.get("compiler") {
        Some(compiler) => groups.push(("compiler".to_owned(), compiler, true)),
        None => issues.push(format!("{INVENTORY}: compiler must be present")),
    }
    // Optional notices for material that is not a registry crate or the
    // toolchain, such as RFC code components embedded in a release binary.
    match inventory.get("non_crate_sources") {
        None => {}
        Some(Value::Array(sources)) => {
            for (index, source) in sources.iter().enumerate() {
                let name = source.get("name").and_then(Value::as_str).unwrap_or("?");
                groups.push((format!("non_crate_sources[{index}] ({name})"), source, true));
            }
        }
        Some(_) => issues.push(format!(
            "{INVENTORY}: non_crate_sources must be an array when present"
        )),
    }
    let mut count = 0usize;
    for (label, group, require_non_empty) in groups {
        let Some(notices) = group.get("source_notices").and_then(Value::as_array) else {
            issues.push(format!(
                "{INVENTORY}: {label}: source_notices must be an array"
            ));
            continue;
        };
        if require_non_empty && notices.is_empty() {
            issues.push(format!(
                "{INVENTORY}: {label}: source_notices must not be empty"
            ));
        }
        for (index, notice) in notices.iter().enumerate() {
            check_slice(
                root,
                &canonical_root,
                &aggregate,
                &format!("{label}.source_notices[{index}]"),
                notice,
                &mut issues,
            );
            count += 1;
        }
    }
    if count == 0 {
        issues.push(format!("{INVENTORY}: notice inventory empty"));
    }
    Ok(issues)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const NOTICE_A: &[u8] = b"MIT License\nCopyright example\n";
    const NOTICE_B: &[u8] = b"Apache License 2.0 text\n";
    const ORIGINAL: &[u8] = b"original provider bytes";

    const SAMPLE_CHECKSUM: &str =
        "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    const SAMPLE_LOCK: &[u8] = b"[[package]]\nname = \"example\"\nversion = \"0.1.0\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\nchecksum = \"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\"\n";

    fn fixture() -> (tempfile::TempDir, Value) {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        fs::create_dir_all(root.join("release/sources")).unwrap();
        fs::write(root.join("Cargo.lock"), SAMPLE_LOCK).unwrap();
        fs::write(root.join("rust-toolchain.toml"), b"[toolchain]\n").unwrap();
        fs::write(root.join("release/sources/original.docx"), ORIGINAL).unwrap();
        let aggregate = [NOTICE_A, NOTICE_B].concat();
        fs::write(root.join(NOTICES), &aggregate).unwrap();
        let inventory = json!({
            "status": "reviewed_complete",
            "release_blockers": [],
            "source_lock_sha256": sha256_hex(SAMPLE_LOCK),
            "toolchain_file_sha256": sha256_hex(b"[toolchain]\n"),
            "notices_sha256": sha256_hex(&aggregate),
            "entries": [{
                "name": "example",
                "version": "0.1.0",
                "registry_archive_sha256": SAMPLE_CHECKSUM,
                "source_notices": [{
                    "filename": "LICENSE",
                    "sha256": sha256_hex(NOTICE_A),
                    "byte_offset": 0,
                    "byte_length": NOTICE_A.len(),
                }],
            }],
            "compiler": {
                "source_notices": [{
                    "filename": "release/sources/original.docx",
                    "sha256": sha256_hex(NOTICE_B),
                    "byte_offset": NOTICE_A.len(),
                    "byte_length": NOTICE_B.len(),
                    "original_document_sha256": sha256_hex(ORIGINAL),
                }],
            },
        });
        write_inventory(root, &inventory);
        (temp, inventory)
    }

    fn write_inventory(root: &Path, inventory: &Value) {
        fs::write(
            root.join(INVENTORY),
            serde_json::to_vec_pretty(inventory).unwrap(),
        )
        .unwrap();
    }

    fn issues_with(mutate: impl FnOnce(&Path, &mut Value)) -> Vec<String> {
        let (temp, mut inventory) = fixture();
        mutate(temp.path(), &mut inventory);
        write_inventory(temp.path(), &inventory);
        check_notices(temp.path()).unwrap()
    }

    #[test]
    fn real_repository_inventory_matches_lock_toolchain_and_notices() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        assert_eq!(check_notices(&root).unwrap(), Vec::<String>::new());
    }

    #[test]
    fn consistent_fixture_passes() {
        assert!(issues_with(|_, _| {}).is_empty());
    }

    #[test]
    fn missing_files_are_errors() {
        let temp = tempfile::tempdir().unwrap();
        assert!(check_notices(temp.path()).is_err());
        let (temp, _) = fixture();
        fs::remove_file(temp.path().join("Cargo.lock")).unwrap();
        assert!(check_notices(temp.path()).is_err());
    }

    #[test]
    fn changed_lock_without_refresh_names_what_to_refresh() {
        let issues = issues_with(|root, _| {
            let mut changed = SAMPLE_LOCK.to_vec();
            changed.extend_from_slice(b"# lock with a comment\n");
            fs::write(root.join("Cargo.lock"), changed).unwrap();
        });
        assert_eq!(issues.len(), 1, "{issues:?}");
        assert!(issues[0].contains("source_lock_sha256"));
        assert!(issues[0].contains("Cargo.lock changed without a notice inventory refresh"));
        assert!(issues[0].contains("entries[]"));
    }

    #[test]
    fn changed_toolchain_and_notices_are_reported() {
        let issues = issues_with(|root, _| {
            fs::write(
                root.join("rust-toolchain.toml"),
                b"[toolchain]\nchannel=\"x\"\n",
            )
            .unwrap();
            let mut bytes = fs::read(root.join(NOTICES)).unwrap();
            bytes[0] = b'X';
            fs::write(root.join(NOTICES), bytes).unwrap();
        });
        assert!(issues.iter().any(|i| i.contains("toolchain_file_sha256")));
        assert!(issues.iter().any(|i| i.contains("notices_sha256")));
        assert!(
            issues
                .iter()
                .any(|i| i.contains("notice slice hash mismatch"))
        );
    }

    #[test]
    fn status_blockers_and_digest_types_are_checked() {
        let issues = issues_with(|_, inventory| {
            inventory["status"] = json!("in_review");
            inventory["release_blockers"] = json!(["pending review"]);
            inventory["source_lock_sha256"] = json!(1);
        });
        assert!(issues.iter().any(|i| i.contains("status must be")));
        assert!(
            issues
                .iter()
                .any(|i| i.contains("release_blockers must be empty"))
        );
        assert!(
            issues
                .iter()
                .any(|i| i.contains("source_lock_sha256 must be a string"))
        );

        let issues = issues_with(|_, inventory| {
            inventory["release_blockers"] = json!(null);
        });
        assert!(
            issues
                .iter()
                .any(|i| i.contains("release_blockers must be an array"))
        );
    }

    #[test]
    fn slice_bounds_are_strict() {
        for (offset, length) in [
            (json!(-1), json!(4)),
            (json!(0), json!(0)),
            (json!(0.5), json!(4)),
            (json!(true), json!(4)),
            (json!(0), json!(10_000)),
            (json!(u64::MAX), json!(2)),
        ] {
            let issues = issues_with(|_, inventory| {
                inventory["entries"][0]["source_notices"][0]["byte_offset"] = offset.clone();
                inventory["entries"][0]["source_notices"][0]["byte_length"] = length.clone();
            });
            assert!(
                issues
                    .iter()
                    .any(|i| i.contains("invalid notice slice bounds")),
                "{offset} {length}: {issues:?}"
            );
        }
    }

    #[test]
    fn slice_hash_and_shape_errors_are_reported() {
        let issues = issues_with(|_, inventory| {
            inventory["entries"][0]["source_notices"][0]["sha256"] = json!("00");
        });
        assert!(issues.iter().any(
            |i| i.contains("entries[0] (example)") && i.contains("notice slice hash mismatch")
        ));

        let issues = issues_with(|_, inventory| {
            inventory["entries"][0]["source_notices"][0]
                .as_object_mut()
                .unwrap()
                .remove("sha256");
        });
        assert!(issues.iter().any(|i| i.contains("sha256 must be a string")));

        let issues = issues_with(|_, inventory| {
            inventory["entries"][0]["source_notices"] = json!({});
        });
        assert!(
            issues
                .iter()
                .any(|i| i.contains("source_notices must be an array"))
        );
    }

    #[test]
    fn original_provider_documents_are_hashed() {
        let issues = issues_with(|root, _| {
            fs::write(root.join("release/sources/original.docx"), b"changed").unwrap();
        });
        assert!(
            issues
                .iter()
                .any(|i| i.contains("original provider document hash mismatch"))
        );

        let issues = issues_with(|root, _| {
            fs::remove_file(root.join("release/sources/original.docx")).unwrap();
        });
        assert!(
            issues
                .iter()
                .any(|i| i.contains("cannot read original provider document"))
        );

        let issues = issues_with(|_, inventory| {
            inventory["compiler"]["source_notices"][0]["original_document_sha256"] = json!(5);
        });
        assert!(
            issues
                .iter()
                .any(|i| i.contains("original_document_sha256 must be a string"))
        );

        let issues = issues_with(|_, inventory| {
            inventory["compiler"]["source_notices"][0]
                .as_object_mut()
                .unwrap()
                .remove("filename");
        });
        assert!(
            issues
                .iter()
                .any(|i| i.contains("filename must be a string"))
        );
    }

    #[test]
    fn non_crate_sources_are_checked_when_present() {
        let issues = issues_with(|_, inventory| {
            inventory["non_crate_sources"] = json!([{
                "name": "rfc",
                "source_notices": [{
                    "filename": "RFC code components",
                    "sha256": sha256_hex(NOTICE_B),
                    "byte_offset": NOTICE_A.len(),
                    "byte_length": NOTICE_B.len(),
                }],
            }]);
        });
        assert_eq!(issues, Vec::<String>::new());

        let issues = issues_with(|_, inventory| {
            inventory["non_crate_sources"] = json!([{
                "name": "rfc",
                "source_notices": [{
                    "filename": "RFC code components",
                    "sha256": sha256_hex(NOTICE_A),
                    "byte_offset": NOTICE_A.len(),
                    "byte_length": NOTICE_B.len(),
                }],
            }]);
        });
        assert!(
            issues
                .iter()
                .any(|i| i.contains("non_crate_sources[0] (rfc)")
                    && i.contains("notice slice hash mismatch"))
        );

        let issues = issues_with(|_, inventory| {
            inventory["non_crate_sources"] = json!([{"name": "rfc"}]);
        });
        assert!(
            issues
                .iter()
                .any(|i| i.contains("non_crate_sources[0] (rfc)")
                    && i.contains("source_notices must be an array"))
        );

        let issues = issues_with(|_, inventory| {
            inventory["non_crate_sources"] = json!({});
        });
        assert!(
            issues
                .iter()
                .any(|i| i.contains("non_crate_sources must be an array when present"))
        );
    }

    #[test]
    fn empty_or_missing_groups_are_reported() {
        let issues = issues_with(|_, inventory| {
            inventory["entries"] = json!([]);
            inventory["compiler"]["source_notices"] = json!([]);
        });
        assert!(issues.iter().any(|i| i.contains("notice inventory empty")));

        let issues = issues_with(|_, inventory| {
            let object = inventory.as_object_mut().unwrap();
            object.remove("entries");
            object.remove("compiler");
        });
        assert!(
            issues
                .iter()
                .any(|i| i.contains("entries must be an array"))
        );
        assert!(
            issues
                .iter()
                .any(|i| i.contains("compiler must be present"))
        );
        assert!(issues.iter().any(|i| i.contains("notice inventory empty")));
    }

    #[test]
    fn provider_path_traversal_lock_drift_empty_notices_and_duplicate_keys_are_refused() {
        for bad_path in [
            "/etc/passwd",
            "../outside.txt",
            "release\\sources\\original.docx",
        ] {
            let issues = issues_with(|_, inventory| {
                inventory["compiler"]["source_notices"][0]["filename"] = json!(bad_path);
            });
            assert!(
                issues
                    .iter()
                    .any(|i| i.contains("cannot read original provider document")),
                "{bad_path}: {issues:?}"
            );
        }

        // Empty source_notices on an entry is refused.
        let issues = issues_with(|_, inventory| {
            inventory["entries"][0]["source_notices"] = json!([]);
        });
        assert!(
            issues
                .iter()
                .any(|i| i.contains("source_notices must not be empty")),
            "{issues:?}"
        );

        // Cargo.lock 1-to-1 registry package & checksum enforcement.
        let lock_body = format!(
            "[[package]]\nname = \"example\"\nversion = \"1.0.0\"\nsource = \"{REGISTRY_SOURCE}\"\nchecksum = \"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\"\n[[package]]\nname = \"missing-crate\"\nversion = \"2.0.0\"\nsource = \"{REGISTRY_SOURCE}\"\nchecksum = \"bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb\"\n"
        );
        let issues = issues_with(|root, inventory| {
            fs::write(root.join("Cargo.lock"), lock_body.as_bytes()).unwrap();
            inventory["source_lock_sha256"] = json!(sha256_hex(lock_body.as_bytes()));
            inventory["entries"][0]["version"] = json!("1.0.0");
            inventory["entries"][0]["registry_archive_sha256"] = json!("wrong");
        });
        assert!(
            issues
                .iter()
                .any(|i| i.contains("registry_archive_sha256 does not match")),
            "{issues:?}"
        );
        assert!(
            issues
                .iter()
                .any(|i| i.contains("missing-crate 2.0.0 is missing")),
            "{issues:?}"
        );

        // Empty Cargo.lock (0 registry packages), missing checksum, and empty compiler notices fail closed.
        let empty_lock = "version = 4\n";
        let issues = issues_with(|root, inventory| {
            fs::write(root.join("Cargo.lock"), empty_lock).unwrap();
            inventory["source_lock_sha256"] = json!(sha256_hex(empty_lock.as_bytes()));
        });
        assert!(
            issues
                .iter()
                .any(|i| i.contains("Cargo.lock contains zero registry packages")),
            "{issues:?}"
        );

        let no_checksum_lock = format!(
            "[[package]]\nname = \"example\"\nversion = \"0.1.0\"\nsource = \"{REGISTRY_SOURCE}\"\n"
        );
        let issues = issues_with(|root, inventory| {
            fs::write(root.join("Cargo.lock"), &no_checksum_lock).unwrap();
            inventory["source_lock_sha256"] = json!(sha256_hex(no_checksum_lock.as_bytes()));
        });
        assert!(
            issues
                .iter()
                .any(|i| i.contains("is missing a valid 64-hex checksum")),
            "{issues:?}"
        );

        let issues = issues_with(|_, inventory| {
            inventory["compiler"]["source_notices"] = json!([]);
        });
        assert!(
            issues
                .iter()
                .any(|i| i.contains("compiler: source_notices must not be empty")),
            "{issues:?}"
        );

        // Duplicate JSON keys in NOTICE_INVENTORY.json fail parsing.
        let (temp, _) = fixture();
        fs::write(
            temp.path().join(INVENTORY),
            r#"{"status":"reviewed_complete","status":"draft"}"#,
        )
        .unwrap();
        assert!(check_notices(temp.path()).is_err());
    }
}
