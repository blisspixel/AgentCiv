//! Repository checks for documentation and draft protocol fixtures.

use std::error::Error;
use std::fmt;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use regex::Regex;
use serde::de::{self, Deserialize, Deserializer, MapAccess, SeqAccess, Visitor};
use serde_json::{Map, Number, Value};

mod cbom;
mod docs_index;
mod inventory;
mod library;
mod notices;
mod release_builds;
mod release_keys;
mod research;
mod signed_requests;
mod workflows;
pub use cbom::check_cbom;
pub use docs_index::check_docs_index;
pub use inventory::check_inventory;
pub use library::{WITHHELD_MARKER, check_research_library};
pub use notices::check_notices;
pub use release_builds::check_release_builds;
pub use release_keys::check_release_keys;
pub use research::check_research_fixtures;
pub use signed_requests::check_signed_request_vectors;
pub use workflows::{check_advisory_exceptions, check_workflows};

pub(crate) type CheckResult<T> = Result<T, Box<dyn Error>>;

/// Check the exact reviewed website binding and resource configuration. This does
/// not inspect a live account's billing plan or enforce a monthly dollar ceiling.
pub fn check_bulletin_config(root: &Path) -> CheckResult<Vec<String>> {
    let source = fs::read_to_string(root.join("services/bulletin/wrangler.toml"))?;
    Ok(agentciv_directory::checked_prebuilt_config(&source)
        .err()
        .into_iter()
        .collect())
}

pub(crate) fn link_pattern() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| Regex::new(r"\[[^\]]+\]\(([^)]+)\)").expect("valid link pattern"))
}

fn markdown_files(root: &Path) -> CheckResult<(Vec<PathBuf>, Vec<String>)> {
    let mut pending = vec![root.to_path_buf()];
    let mut files = Vec::new();
    let mut issues = Vec::new();
    while let Some(directory) = pending.pop() {
        for entry in fs::read_dir(directory)? {
            let entry = entry?;
            let file_type = entry.file_type()?;
            let path = entry.path();
            if file_type.is_symlink() {
                if path.extension().is_some_and(|extension| extension == "md") {
                    issues.push(format!(
                        "{}: symlinked Markdown file is not allowed",
                        path.display()
                    ));
                }
                continue;
            }
            if file_type.is_dir() {
                // .agents holds disposable notes and is gitignored.
                if !matches!(
                    entry.file_name().to_str(),
                    Some(".git" | "target" | ".agents" | "dist")
                ) {
                    pending.push(path);
                }
            } else if file_type.is_file()
                && path.extension().is_some_and(|extension| extension == "md")
            {
                files.push(path);
            }
        }
    }
    files.sort();
    issues.sort();
    Ok((files, issues))
}

pub(crate) fn is_external(target: &str) -> bool {
    target.starts_with('#')
        || target.starts_with("http://")
        || target.starts_with("https://")
        || target.starts_with("mailto:")
}

fn check_markdown_file(canonical_root: &Path, path: &Path) -> CheckResult<Vec<String>> {
    let content = fs::read_to_string(path)?;
    let mut issues = Vec::new();
    for (index, line) in content.lines().enumerate() {
        let location = format!("{}:{}", path.display(), index + 1);
        if line.trim_end() != line {
            issues.push(format!("{location}: trailing whitespace"));
        }
        if line.contains('\u{2014}') {
            issues.push(format!("{location}: em dash"));
        }
        if line.contains('\u{2013}') {
            issues.push(format!("{location}: en dash"));
        }
        for capture in link_pattern().captures_iter(line) {
            let target = capture
                .get(1)
                .expect("capture group exists")
                .as_str()
                .trim();
            if is_external(target) {
                continue;
            }
            let raw_path = target.split(['#', '?']).next().unwrap_or("");
            let decoded = percent_encoding::percent_decode_str(raw_path).decode_utf8()?;
            if decoded.is_empty() || decoded.starts_with('/') || decoded.starts_with('\\') {
                issues.push(format!(
                    "{location}: local link escapes repository: {target}"
                ));
                continue;
            }
            let resolved = path
                .parent()
                .expect("file has parent")
                .join(decoded.as_ref());
            if !resolved.exists() {
                issues.push(format!("{location}: missing local link: {target}"));
            } else if !resolved
                .canonicalize()
                .is_ok_and(|canon| canon.starts_with(canonical_root))
            {
                issues.push(format!(
                    "{location}: local link escapes repository: {target}"
                ));
            }
        }
    }
    if !content.ends_with('\n') {
        issues.push(format!("{}: missing final newline", path.display()));
    }
    Ok(issues)
}

/// Check Markdown links and basic repository style in `root`.
pub fn check_docs(root: &Path) -> CheckResult<Vec<String>> {
    let canonical_root = root.canonicalize()?;
    let (files, mut issues) = markdown_files(root)?;
    if files.is_empty() && issues.is_empty() {
        return Ok(vec![format!("{}: no Markdown files found", root.display())]);
    }
    for path in files {
        issues.extend(check_markdown_file(&canonical_root, &path)?);
    }
    Ok(issues)
}

pub(crate) fn read_json(path: &Path) -> CheckResult<Value> {
    Ok(serde_json::from_str(&fs::read_to_string(path)?)?)
}

pub(crate) fn validate_with_registry(
    schema: &Value,
    record: &Value,
    registry: &jsonschema::Registry<'_>,
) -> CheckResult<()> {
    let validator = jsonschema::options()
        .with_registry(registry)
        .should_validate_formats(true)
        .build(schema)?;
    validator
        .validate(record)
        .map_err(|error| std::io::Error::other(error.to_string()))?;
    Ok(())
}

pub(crate) fn schema_registry(paths: &[PathBuf]) -> CheckResult<jsonschema::Registry<'static>> {
    let mut builder = jsonschema::Registry::new();
    for path in paths {
        let schema = read_json(path)?;
        let id = schema["$id"]
            .as_str()
            .ok_or("schema is missing its $id")?
            .to_owned();
        builder = builder.add(&id, schema)?;
    }
    Ok(builder.prepare()?)
}

/// Compile every schema and validate its matching example fixture.
pub fn check_schemas(root: &Path) -> CheckResult<Vec<String>> {
    let schema_dir = root.join("schemas");
    let fixture_root = root.join("conformance/fixtures");
    let fixture_dir = fixture_root.join("valid");
    let mut schema_paths = fs::read_dir(&schema_dir)?
        .map(|entry| entry.map(|entry| entry.path()))
        .collect::<Result<Vec<_>, _>>()?;
    schema_paths.retain(|path| {
        path.file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.ends_with(".schema.json"))
    });
    schema_paths.sort();
    let mut issues = Vec::new();
    if schema_paths.is_empty() {
        issues.push("no JSON schemas found".to_owned());
        return Ok(issues);
    }
    let registry = schema_registry(&schema_paths)?;
    let envelope = read_json(&root.join("schemas/envelope.schema.json"))?;
    for path in schema_paths {
        let name = path
            .file_name()
            .expect("schema has filename")
            .to_string_lossy();
        let fixture = fixture_dir.join(name.replace(".schema.json", ".json"));
        let result = read_json(&path)
            .and_then(|schema| read_json(&fixture).map(|record| (schema, record)))
            .and_then(|(schema, record)| {
                validate_with_registry(&schema, &record, &registry)?;
                if !matches!(
                    name.as_ref(),
                    "problem.schema.json"
                        | "attachment-offer.schema.json"
                        | "archive-seal.schema.json"
                        | "archive-seal-key.schema.json"
                        | "archive-seal-policy.schema.json"
                        | "archive-seal-renewal.schema.json"
                        | "peer-list.schema.json"
                        | "peer-view.schema.json"
                        | "room-key-rotations.schema.json"
                        | "file-seal.schema.json"
                        | "release-keys.schema.json"
                        | "release-key-statement.schema.json"
                        | "peer-referral.schema.json"
                        | "peer-referral-revocation.schema.json"
                        | "checkpoint-head.schema.json"
                        | "postcard.schema.json"
                        | "webfinger-jrd.schema.json"
                        | "oversight-notice.schema.json"
                        | "autonomy-case.schema.json"
                        | "grant-credential.schema.json"
                        | "client-fault-scenario.schema.json"
                        | "room-descriptor.schema.json"
                        | "room-operation.schema.json"
                        | "community-kit.schema.json"
                ) {
                    validate_with_registry(&envelope, &record, &registry)?;
                }
                Ok(())
            });
        if let Err(error) = result {
            issues.push(format!("{}: {error}", path.display()));
        }
    }
    let negative_dir = fixture_root.join("invalid");
    let mut negative_count = 0;
    for group in fs::read_dir(negative_dir)? {
        let group = group?;
        if !group.file_type()?.is_dir() {
            issues.push(format!(
                "{}: expected schema group directory",
                group.path().display()
            ));
            continue;
        }
        let schema = schema_dir.join(format!(
            "{}.schema.json",
            group.file_name().to_string_lossy()
        ));
        if !schema.is_file() {
            issues.push(format!("{}: no matching schema", group.path().display()));
            continue;
        }
        let schema = read_json(&schema)?;
        for entry in fs::read_dir(group.path())? {
            let entry = entry?;
            if entry.path().extension().is_none_or(|ext| ext != "json") {
                issues.push(format!("{}: expected JSON fixture", entry.path().display()));
                continue;
            }
            negative_count += 1;
            let record = read_json(&entry.path())?;
            if validate_with_registry(&schema, &record, &registry).is_ok() {
                issues.push(format!(
                    "{}: invalid fixture was accepted",
                    entry.path().display()
                ));
            }
        }
    }
    if negative_count == 0 {
        issues.push("no invalid JSON fixtures found".to_owned());
    }
    issues.extend(check_submitted_postcards(root, &schema_dir, &registry)?);
    Ok(issues)
}

const MAX_POSTCARD_BYTES: usize = 32_768;

struct UniqueJsonValue(Value);

impl<'de> Deserialize<'de> for UniqueJsonValue {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        struct UniqueValueVisitor;

        impl<'de> Visitor<'de> for UniqueValueVisitor {
            type Value = UniqueJsonValue;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("any valid JSON value without duplicate object keys")
            }

            fn visit_bool<E>(self, value: bool) -> Result<Self::Value, E> {
                Ok(UniqueJsonValue(Value::Bool(value)))
            }

            fn visit_i64<E>(self, value: i64) -> Result<Self::Value, E> {
                Ok(UniqueJsonValue(Value::Number(value.into())))
            }

            fn visit_u64<E>(self, value: u64) -> Result<Self::Value, E> {
                Ok(UniqueJsonValue(Value::Number(value.into())))
            }

            fn visit_f64<E>(self, value: f64) -> Result<Self::Value, E>
            where
                E: de::Error,
            {
                Number::from_f64(value)
                    .map(|number| UniqueJsonValue(Value::Number(number)))
                    .ok_or_else(|| de::Error::custom("non-finite JSON number"))
            }

            fn visit_str<E>(self, value: &str) -> Result<Self::Value, E> {
                Ok(UniqueJsonValue(Value::String(value.to_owned())))
            }

            fn visit_string<E>(self, value: String) -> Result<Self::Value, E> {
                Ok(UniqueJsonValue(Value::String(value)))
            }

            fn visit_none<E>(self) -> Result<Self::Value, E> {
                Ok(UniqueJsonValue(Value::Null))
            }

            fn visit_unit<E>(self) -> Result<Self::Value, E> {
                Ok(UniqueJsonValue(Value::Null))
            }

            fn visit_seq<A>(self, mut seq: A) -> Result<Self::Value, A::Error>
            where
                A: SeqAccess<'de>,
            {
                let mut items = Vec::new();
                while let Some(item) = seq.next_element::<UniqueJsonValue>()? {
                    items.push(item.0);
                }
                Ok(UniqueJsonValue(Value::Array(items)))
            }

            fn visit_map<A>(self, mut access: A) -> Result<Self::Value, A::Error>
            where
                A: MapAccess<'de>,
            {
                let mut map = Map::new();
                while let Some((key, value)) = access.next_entry::<String, UniqueJsonValue>()? {
                    if map.contains_key(&key) {
                        return Err(de::Error::custom(format!("duplicate JSON key: {key}")));
                    }
                    map.insert(key, value.0);
                }
                Ok(UniqueJsonValue(Value::Object(map)))
            }
        }

        deserializer.deserialize_any(UniqueValueVisitor)
    }
}

pub(crate) fn parse_json_no_duplicate_keys(bytes: &[u8]) -> CheckResult<Value> {
    let parsed: UniqueJsonValue = serde_json::from_slice(bytes)?;
    Ok(parsed.0)
}

fn read_bounded_file(path: &Path, max_bytes: usize) -> CheckResult<Option<Vec<u8>>> {
    let file = fs::File::open(path)?;
    let mut bytes = Vec::new();
    file.take((max_bytes + 1) as u64).read_to_end(&mut bytes)?;
    if bytes.len() > max_bytes {
        return Ok(None);
    }
    Ok(Some(bytes))
}

fn check_submitted_postcards(
    root: &Path,
    schema_dir: &Path,
    registry: &jsonschema::Registry<'_>,
) -> CheckResult<Vec<String>> {
    let postcard_dir = root.join("commons/postcards");
    if !postcard_dir.is_dir() {
        return Ok(Vec::new());
    }
    let mut entries = fs::read_dir(&postcard_dir)?.collect::<Result<Vec<_>, _>>()?;
    entries.sort_by_key(|entry| entry.path());

    let mut issues = Vec::new();
    let mut postcard_paths = Vec::new();
    for entry in entries {
        let path = entry.path();
        let file_type = entry.file_type()?;
        if file_type.is_symlink() {
            issues.push(format!(
                "{}: symlinks are not allowed in commons/postcards",
                path.display()
            ));
            continue;
        }
        if file_type.is_dir() {
            issues.push(format!(
                "{}: subdirectories are not allowed in commons/postcards",
                path.display()
            ));
            continue;
        }
        if !file_type.is_file() {
            issues.push(format!(
                "{}: only regular files are allowed in commons/postcards",
                path.display()
            ));
            continue;
        }
        let file_name = entry.file_name();
        match file_name.to_str() {
            Some("README.md") => {}
            Some(name)
                if name.ends_with(".json")
                    && name.len() > ".json".len()
                    && !name.chars().any(char::is_uppercase) =>
            {
                postcard_paths.push(path)
            }
            _ => issues.push(format!(
                "{}: unexpected file in commons/postcards (expected README.md or lowercase .json)",
                path.display()
            )),
        }
    }

    if postcard_paths.is_empty() {
        return Ok(issues);
    }
    let schema = read_json(&schema_dir.join("postcard.schema.json"))?;
    for path in postcard_paths {
        let Some(bytes) = read_bounded_file(&path, MAX_POSTCARD_BYTES)? else {
            issues.push(format!(
                "{}: postcard exceeds {MAX_POSTCARD_BYTES}-byte limit",
                path.display()
            ));
            continue;
        };
        let result = parse_json_no_duplicate_keys(&bytes)
            .and_then(|record| validate_with_registry(&schema, &record, registry));
        if let Err(error) = result {
            issues.push(format!("{}: {error}", path.display()));
        }
    }
    Ok(issues)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bulletin_configuration_requires_the_reviewed_source_and_reports_missing_files() {
        let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        assert!(check_bulletin_config(&source).unwrap().is_empty());
        let temporary = tempfile::tempdir().unwrap();
        assert!(check_bulletin_config(temporary.path()).is_err());
        let service = temporary.path().join("services/bulletin");
        fs::create_dir_all(&service).unwrap();
        let approved = fs::read_to_string(source.join("services/bulletin/wrangler.toml")).unwrap();
        fs::write(service.join("wrangler.toml"), &approved).unwrap();
        assert!(check_bulletin_config(temporary.path()).unwrap().is_empty());
        fs::write(
            service.join("wrangler.toml"),
            format!("{approved}\n[ai]\nbinding = \"AI\"\n"),
        )
        .unwrap();
        let issues = check_bulletin_config(temporary.path()).unwrap();
        assert_eq!(issues.len(), 1);
        assert!(issues[0].contains("reviewed Free-only deployment allowlist"));
    }

    #[test]
    fn valid_markdown_links_are_accepted() {
        let directory = tempfile::tempdir().unwrap();
        fs::write(directory.path().join("two words.md"), "# Target\n").unwrap();
        let document = directory.path().join("index.md");
        fs::write(
            &document,
            "[local](two%20words.md#section) [web](https://example.org) [here](#x)\n",
        )
        .unwrap();
        assert!(check_docs(directory.path()).unwrap().is_empty());
    }

    #[test]
    fn invalid_markdown_is_reported() {
        let directory = tempfile::tempdir().unwrap();
        let document = directory.path().join("index.md");
        fs::write(&document, "[missing](gone.md)  \ntext\u{2014}text").unwrap();
        let issues = check_docs(directory.path()).unwrap();
        assert_eq!(issues.len(), 4);
        assert!(
            issues
                .iter()
                .any(|issue| issue.contains("missing local link"))
        );
        assert!(
            issues
                .iter()
                .any(|issue| issue.contains("trailing whitespace"))
        );
        assert!(issues.iter().any(|issue| issue.contains("em dash")));
        assert!(
            issues
                .iter()
                .any(|issue| issue.contains("missing final newline"))
        );
    }

    #[test]
    fn disposable_agent_notes_are_not_repository_checks() {
        let directory = tempfile::tempdir().unwrap();
        let notes = directory.path().join(".agents");
        fs::create_dir(&notes).unwrap();
        fs::write(notes.join("note.md"), "text\u{2014}  \n").unwrap();
        fs::write(directory.path().join("index.md"), "# Ok\n").unwrap();
        assert!(check_docs(directory.path()).unwrap().is_empty());
    }

    #[test]
    fn empty_repository_is_reported() {
        let directory = tempfile::tempdir().unwrap();
        assert!(check_docs(directory.path()).unwrap()[0].contains("no Markdown files"));
    }

    #[test]
    fn en_dash_is_reported() {
        let directory = tempfile::tempdir().unwrap();
        fs::write(directory.path().join("index.md"), "one\u{2013}two\n").unwrap();
        assert!(check_docs(directory.path()).unwrap()[0].contains("en dash"));
    }

    #[test]
    fn absolute_and_escaping_markdown_links_are_rejected() {
        let outer = tempfile::tempdir().unwrap();
        let repo = outer.path().join("repo");
        fs::create_dir(&repo).unwrap();
        fs::write(outer.path().join("outside.md"), "# Outside\n").unwrap();
        fs::write(
            repo.join("index.md"),
            "[outside](../outside.md) [abs](/etc/hosts)\n",
        )
        .unwrap();
        let issues = check_docs(&repo).unwrap();
        assert_eq!(issues.len(), 2, "{issues:?}");
        assert!(
            issues
                .iter()
                .all(|issue| issue.contains("escapes repository")),
            "{issues:?}"
        );
    }

    #[cfg(unix)]
    #[test]
    fn symlink_directory_loops_are_skipped_without_hanging() {
        use std::os::unix::fs::symlink;
        let directory = tempfile::tempdir().unwrap();
        fs::write(directory.path().join("index.md"), "# Ok\n").unwrap();
        symlink(directory.path(), directory.path().join("loop")).unwrap();
        assert!(check_docs(directory.path()).unwrap().is_empty());

        symlink(
            directory.path().join("index.md"),
            directory.path().join("alias.md"),
        )
        .unwrap();
        let issues = check_docs(directory.path()).unwrap();
        assert_eq!(issues.len(), 1, "{issues:?}");
        assert!(issues[0].contains("symlinked Markdown file"));
    }

    #[test]
    fn every_fixture_matches_its_schema() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        assert!(check_schemas(&root).unwrap().is_empty());
    }

    #[test]
    fn charter_descriptor_and_operator_event_fixtures_are_valid_and_bounded() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let names = ["world", "event", "message"];
        let paths = names
            .iter()
            .map(|name| root.join(format!("schemas/{name}.schema.json")))
            .collect::<Vec<_>>();
        let registry = schema_registry(&paths).unwrap();
        let world = read_json(&paths[0]).unwrap();
        let event = read_json(&paths[1]).unwrap();
        let descriptor =
            read_json(&root.join("conformance/fixtures/valid/world-charter.json")).unwrap();
        validate_with_registry(&world, &descriptor, &registry).unwrap();
        let mut removed = descriptor.clone();
        removed["charter"]["sha256"] = Value::Null;
        removed["charter"]["media_type"] = Value::Null;
        validate_with_registry(&world, &removed, &registry).unwrap();
        let change =
            read_json(&root.join("conformance/fixtures/valid/event-charter-changed.json")).unwrap();
        validate_with_registry(&event, &change, &registry).unwrap();
        let mut first = change.clone();
        first["body"]["charter"]["previous_sha256"] = Value::Null;
        validate_with_registry(&event, &first, &registry).unwrap();
        for (field, value) in [
            ("version", Value::from(0)),
            ("byte_length", Value::from(65_537)),
            ("media_type", Value::from("")),
        ] {
            let mut bad = change.clone();
            bad["body"]["charter"][field] = value;
            assert!(
                validate_with_registry(&event, &bad, &registry).is_err(),
                "{field}"
            );
        }
        let mut missing = change;
        missing.as_object_mut().unwrap().remove("actor");
        assert!(validate_with_registry(&event, &missing, &registry).is_err());
    }

    #[test]
    fn oversight_descriptor_event_and_notice_fixtures_are_valid_and_bounded() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let names = ["world", "event", "message", "oversight-notice"];
        let paths = names
            .iter()
            .map(|name| root.join(format!("schemas/{name}.schema.json")))
            .collect::<Vec<_>>();
        let registry = schema_registry(&paths).unwrap();
        let world = read_json(&paths[0]).unwrap();
        let event = read_json(&paths[1]).unwrap();
        let notice = read_json(&paths[3]).unwrap();
        let descriptor =
            read_json(&root.join("conformance/fixtures/valid/world-oversight.json")).unwrap();
        validate_with_registry(&world, &descriptor, &registry).unwrap();
        let mut removed = descriptor.clone();
        removed["oversight"]["sha256"] = Value::Null;
        validate_with_registry(&world, &removed, &registry).unwrap();
        let mut unauthenticated = descriptor.clone();
        unauthenticated["authentication"]
            .as_object_mut()
            .unwrap()
            .remove("oversight");
        assert!(validate_with_registry(&world, &unauthenticated, &registry).is_err());
        let change =
            read_json(&root.join("conformance/fixtures/valid/event-oversight-changed.json"))
                .unwrap();
        validate_with_registry(&event, &change, &registry).unwrap();
        let mut first = change.clone();
        first["body"]["oversight"]["previous_sha256"] = Value::Null;
        validate_with_registry(&event, &first, &registry).unwrap();
        for (field, value) in [
            ("version", Value::from(0)),
            ("byte_length", Value::from(0)),
            ("sha256", Value::from("ABC")),
        ] {
            let mut bad = change.clone();
            bad["body"]["oversight"][field] = value;
            assert!(
                validate_with_registry(&event, &bad, &registry).is_err(),
                "{field}"
            );
        }
        let valid =
            read_json(&root.join("conformance/fixtures/valid/oversight-notice.json")).unwrap();
        let mut unstated = valid.clone();
        unstated["retention_days"] = Value::Null;
        unstated["not_disclosed"] = serde_json::json!([]);
        validate_with_registry(&notice, &unstated, &registry).unwrap();
        for (field, value) in [
            ("coverage", Value::from("")),
            ("contact", Value::from("x".repeat(121))),
            ("retention_days", Value::from(36_501)),
            (
                "categories",
                serde_json::json!(["action_log", "action_log"]),
            ),
        ] {
            let mut bad = valid.clone();
            bad[field] = value;
            assert!(
                validate_with_registry(&notice, &bad, &registry).is_err(),
                "{field}"
            );
        }
    }

    #[test]
    fn autonomy_case_descriptor_event_and_case_fixtures_are_valid_and_bounded() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let names = ["world", "event", "message", "autonomy-case"];
        let paths = names
            .iter()
            .map(|name| root.join(format!("schemas/{name}.schema.json")))
            .collect::<Vec<_>>();
        let registry = schema_registry(&paths).unwrap();
        let world = read_json(&paths[0]).unwrap();
        let event = read_json(&paths[1]).unwrap();
        let case_schema = read_json(&paths[3]).unwrap();
        let descriptor =
            read_json(&root.join("conformance/fixtures/valid/world-autonomy-case.json")).unwrap();
        validate_with_registry(&world, &descriptor, &registry).unwrap();
        let mut removed = descriptor.clone();
        removed["autonomy_case"]["sha256"] = Value::Null;
        validate_with_registry(&world, &removed, &registry).unwrap();
        let mut unauthenticated = descriptor.clone();
        unauthenticated["authentication"]
            .as_object_mut()
            .unwrap()
            .remove("autonomy_case");
        assert!(validate_with_registry(&world, &unauthenticated, &registry).is_err());
        let change =
            read_json(&root.join("conformance/fixtures/valid/event-autonomy-case-changed.json"))
                .unwrap();
        validate_with_registry(&event, &change, &registry).unwrap();
        let mut first = change.clone();
        first["body"]["autonomy_case"]["previous_sha256"] = Value::Null;
        validate_with_registry(&event, &first, &registry).unwrap();
        for (field, value) in [
            ("version", Value::from(0)),
            ("byte_length", Value::from(0)),
            ("byte_length", Value::from(8_193)),
            ("sha256", Value::from("ABC")),
        ] {
            let mut bad = change.clone();
            bad["body"]["autonomy_case"][field] = value;
            assert!(
                validate_with_registry(&event, &bad, &registry).is_err(),
                "{field}"
            );
        }
        let valid = read_json(&root.join("conformance/fixtures/valid/autonomy-case.json")).unwrap();
        validate_with_registry(&case_schema, &valid, &registry).unwrap();
        for (field, value) in [
            ("argument", Value::from("trustworthiness")),
            ("argument", Value::from("deference")),
            ("grants", Value::from("write")),
            ("review_on_change", Value::Bool(false)),
            ("defeaters", serde_json::json!([])),
        ] {
            let mut bad = valid.clone();
            bad[field] = value;
            assert!(
                validate_with_registry(&case_schema, &bad, &registry).is_err(),
                "{field}"
            );
        }
    }

    #[test]
    fn room_descriptor_and_operation_fixtures_validate_bounds() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let names = ["world", "room-descriptor", "room-operation"];
        let paths = names
            .iter()
            .map(|name| root.join(format!("schemas/{name}.schema.json")))
            .collect::<Vec<_>>();
        let registry = schema_registry(&paths).unwrap();
        let world_schema = read_json(&paths[0]).unwrap();
        let descriptor_schema = read_json(&paths[1]).unwrap();
        let operation_schema = read_json(&paths[2]).unwrap();

        let descriptor =
            read_json(&root.join("conformance/fixtures/valid/room-descriptor.json")).unwrap();
        validate_with_registry(&descriptor_schema, &descriptor, &registry).unwrap();
        let operation =
            read_json(&root.join("conformance/fixtures/valid/room-operation.json")).unwrap();
        validate_with_registry(&operation_schema, &operation, &registry).unwrap();

        let mut world = read_json(&root.join("conformance/fixtures/valid/world.json")).unwrap();
        world["authentication"]["rooms"] = Value::from("bearer");
        validate_with_registry(&world_schema, &world, &registry).unwrap();
        world["authentication"]["rooms"] = Value::from("none");
        assert!(validate_with_registry(&world_schema, &world, &registry).is_err());

        for name in [
            "bad-room-id.json",
            "bad-history-visibility.json",
            "extra-field.json",
        ] {
            let invalid = read_json(&root.join(format!(
                "conformance/fixtures/invalid/room-descriptor/{name}"
            )))
            .unwrap();
            assert!(
                validate_with_registry(&descriptor_schema, &invalid, &registry).is_err(),
                "{name}"
            );
        }
        for name in ["unknown-type.json", "missing-id.json", "extra-field.json"] {
            let invalid = read_json(&root.join(format!(
                "conformance/fixtures/invalid/room-operation/{name}"
            )))
            .unwrap();
            assert!(
                validate_with_registry(&operation_schema, &invalid, &registry).is_err(),
                "{name}"
            );
        }
    }

    #[test]
    fn ending_and_grievance_fixtures_are_valid_and_bounded() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let names = ["world", "event", "message"];
        let paths = names
            .iter()
            .map(|name| root.join(format!("schemas/{name}.schema.json")))
            .collect::<Vec<_>>();
        let registry = schema_registry(&paths).unwrap();
        let world = read_json(&paths[0]).unwrap();
        let event = read_json(&paths[1]).unwrap();
        let fixture = |name: &str| {
            read_json(&root.join(format!("conformance/fixtures/valid/{name}.json"))).unwrap()
        };
        let descriptor = fixture("world-ending");
        validate_with_registry(&world, &descriptor, &registry).unwrap();
        let mut removed = descriptor.clone();
        removed["ending"]["planned_end"] = Value::Null;
        validate_with_registry(&world, &removed, &registry).unwrap();
        let mut without = descriptor.clone();
        without.as_object_mut().unwrap().remove("ending");
        assert!(validate_with_registry(&world, &without, &registry).is_err());
        let notice = fixture("event-ending-noticed");
        validate_with_registry(&event, &notice, &registry).unwrap();
        for (field, value) in [
            ("version", Value::from(0)),
            ("planned_end", Value::from("2026-12-15")),
            ("short_notice_basis", Value::from("")),
        ] {
            let mut bad = notice.clone();
            bad["body"]["ending"][field] = value;
            assert!(
                validate_with_registry(&event, &bad, &registry).is_err(),
                "{field}"
            );
        }
        let recorded = fixture("event-grievance-recorded");
        validate_with_registry(&event, &recorded, &registry).unwrap();
        let mut unaddressed = recorded.clone();
        unaddressed["body"]["grievance"]["to"] = serde_json::json!([]);
        assert!(validate_with_registry(&event, &unaddressed, &registry).is_err());
        let answered = fixture("event-grievance-answered");
        validate_with_registry(&event, &answered, &registry).unwrap();
        let mut operator = answered.clone();
        operator["actor"] = Value::Null;
        assert!(validate_with_registry(&event, &operator, &registry).is_err());
    }

    #[test]
    fn commitment_fixtures_are_valid_and_their_status_is_bounded() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let names = [
            "event",
            "message",
            "collaboration-commitment",
            "collaboration-successor-event",
            "collaboration-successor-ack",
        ];
        let paths = names
            .iter()
            .map(|name| root.join(format!("schemas/{name}.schema.json")))
            .collect::<Vec<_>>();
        let registry = schema_registry(&paths).unwrap();
        let schemas = paths
            .iter()
            .map(|path| read_json(path).unwrap())
            .collect::<Vec<_>>();
        let fixture = |name: &str| {
            read_json(&root.join(format!("conformance/fixtures/valid/{name}.json"))).unwrap()
        };
        let succession = fixture("collaboration-successor-event");
        validate_with_registry(&schemas[3], &succession, &registry).unwrap();
        // A successor cannot write the counterparty's acknowledgment into its own record.
        for value in [Value::Null, Value::Bool(true), serde_json::json!({})] {
            let mut forged = succession.clone();
            forged["counterparty_ack"] = value;
            assert!(validate_with_registry(&schemas[3], &forged, &registry).is_err());
        }
        validate_with_registry(&schemas[2], &fixture("collaboration-commitment"), &registry)
            .unwrap();
        validate_with_registry(
            &schemas[4],
            &fixture("collaboration-successor-ack"),
            &registry,
        )
        .unwrap();
        let recorded = fixture("event-commitment-recorded");
        validate_with_registry(&schemas[0], &recorded, &registry).unwrap();
        for kind in ["event-successor-recorded", "event-successor-acknowledged"] {
            let event = fixture(kind);
            validate_with_registry(&schemas[0], &event, &registry).unwrap();
            for (field, value) in [
                ("binding", Value::from("released")),
                ("novation", Value::from("assumed")),
                ("kind", Value::from("promise")),
                ("same_individual", Value::Bool(true)),
            ] {
                let mut bad = event.clone();
                bad["body"]["status"][field] = value;
                assert!(
                    validate_with_registry(&schemas[0], &bad, &registry).is_err(),
                    "{kind} {field}"
                );
            }
        }
    }

    #[test]
    fn grant_event_fixtures_are_valid_and_their_status_is_bounded() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let names = [
            "event",
            "message",
            "collaboration-grant-event",
            "collaboration-grant-review",
        ];
        let paths = names
            .iter()
            .map(|name| root.join(format!("schemas/{name}.schema.json")))
            .collect::<Vec<_>>();
        let registry = schema_registry(&paths).unwrap();
        let schemas = paths
            .iter()
            .map(|path| read_json(path).unwrap())
            .collect::<Vec<_>>();
        let fixture = |name: &str| {
            read_json(&root.join(format!("conformance/fixtures/valid/{name}.json"))).unwrap()
        };
        let grant_event = fixture("collaboration-grant-event");
        validate_with_registry(&schemas[2], &grant_event, &registry).unwrap();
        // A grant event cannot smuggle its own review.
        for value in [Value::Null, Value::Bool(true), serde_json::json!({})] {
            let mut forged = grant_event.clone();
            forged["review"] = value;
            assert!(validate_with_registry(&schemas[2], &forged, &registry).is_err());
        }
        validate_with_registry(
            &schemas[3],
            &fixture("collaboration-grant-review"),
            &registry,
        )
        .unwrap();
        for kind in ["event-grant-event-recorded", "event-grant-review-recorded"] {
            let event = fixture(kind);
            validate_with_registry(&schemas[0], &event, &registry).unwrap();
            for (field, value) in [
                ("emergency_review", Value::from("waived")),
                ("restoration", Value::from("automatic")),
                ("stops", Value::from("gated")),
                ("kind", Value::from("stop")),
                ("extra", Value::Bool(true)),
            ] {
                let mut bad = event.clone();
                bad["body"]["status"][field] = value;
                assert!(
                    validate_with_registry(&schemas[0], &bad, &registry).is_err(),
                    "{kind} {field}"
                );
            }
        }
    }

    #[test]
    fn grant_path_fixtures_are_valid_and_their_status_is_bounded() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let names = [
            "event",
            "message",
            "collaboration-grant-path",
            "collaboration-grant-path-review",
        ];
        let paths = names
            .iter()
            .map(|name| root.join(format!("schemas/{name}.schema.json")))
            .collect::<Vec<_>>();
        let registry = schema_registry(&paths).unwrap();
        let schemas = paths
            .iter()
            .map(|path| read_json(path).unwrap())
            .collect::<Vec<_>>();
        let fixture = |name: &str| {
            read_json(&root.join(format!("conformance/fixtures/valid/{name}.json"))).unwrap()
        };
        let grant_path = fixture("collaboration-grant-path");
        validate_with_registry(&schemas[2], &grant_path, &registry).unwrap();
        for forbidden in ["grantee", "model_family", "model_version", "review"] {
            let mut forged = grant_path.clone();
            forged[forbidden] = Value::from("x");
            assert!(
                validate_with_registry(&schemas[2], &forged, &registry).is_err(),
                "forbidden field {forbidden}"
            );
        }
        validate_with_registry(
            &schemas[3],
            &fixture("collaboration-grant-path-review"),
            &registry,
        )
        .unwrap();
        for kind in [
            "event-grant-path-recorded",
            "event-grant-path-review-recorded",
        ] {
            let event = fixture(kind);
            validate_with_registry(&schemas[0], &event, &registry).unwrap();
            for (field, value) in [
                ("binds_successors", Value::Bool(false)),
                ("authority", Value::from("auto_granted")),
                ("decision", Value::from("automatic")),
                ("criteria_sha256", Value::from("short")),
                ("extra", Value::Bool(true)),
            ] {
                let mut bad = event.clone();
                bad["body"]["status"][field] = value;
                assert!(
                    validate_with_registry(&schemas[0], &bad, &registry).is_err(),
                    "{kind} {field}"
                );
            }
        }
    }

    #[test]
    fn room_key_changed_fixture_is_valid_and_its_body_is_bounded() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let paths = ["event", "message"]
            .iter()
            .map(|name| root.join(format!("schemas/{name}.schema.json")))
            .collect::<Vec<_>>();
        let registry = schema_registry(&paths).unwrap();
        let event = read_json(&paths[0]).unwrap();
        let change =
            read_json(&root.join("conformance/fixtures/valid/event-room-key-changed.json"))
                .unwrap();
        validate_with_registry(&event, &change, &registry).unwrap();
        // The first record, an unendorsed change, and a removal are all valid shapes.
        let mut first = change.clone();
        first["body"]["room_keys"]["previous_key_ids"] = Value::Null;
        first["body"]["room_keys"]["rotation"] = Value::Null;
        validate_with_registry(&event, &first, &registry).unwrap();
        let mut removed = first.clone();
        removed["body"]["room_keys"]["key_ids"] = Value::Null;
        validate_with_registry(&event, &removed, &registry).unwrap();
        let key = change["body"]["room_keys"]["key_ids"][0].clone();
        for (field, value) in [
            ("version", Value::from(0)),
            ("key_ids", Value::from(vec![key.clone(), key])),
            ("key_ids", Value::from(vec![Value::from("ab"); 1])),
            ("previous_key_ids", Value::from(Vec::<Value>::new())),
        ] {
            let mut bad = change.clone();
            bad["body"]["room_keys"][field] = value;
            assert!(
                validate_with_registry(&event, &bad, &registry).is_err(),
                "{field}"
            );
        }
        for field in ["first_sequence", "last_sequence", "content_sha256"] {
            let mut bad = change.clone();
            bad["body"]["room_keys"]["rotation"]
                .as_object_mut()
                .unwrap()
                .remove(field);
            assert!(
                validate_with_registry(&event, &bad, &registry).is_err(),
                "{field}"
            );
        }
        let mut missing = change;
        missing.as_object_mut().unwrap().remove("actor");
        assert!(validate_with_registry(&event, &missing, &registry).is_err());
    }

    #[test]
    fn optional_prefix_limits_distinguish_unknown_uncapped_and_bounded() {
        use serde_json::json;
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let path = root.join("schemas/world.schema.json");
        let registry = schema_registry(std::slice::from_ref(&path)).unwrap();
        let schema = read_json(&path).unwrap();
        let base = read_json(&root.join("conformance/fixtures/valid/world.json")).unwrap();
        let valid = |v: &serde_json::Value| validate_with_registry(&schema, v, &registry).is_ok();
        assert!(valid(&base));
        for name in ["max_prefix_events", "max_prefix_bytes"] {
            let mut world = base.clone();
            world["limits"][name] = json!(null);
            assert!(!valid(&world), "limit without a capability: {name}");
            world["capabilities"]
                .as_array_mut()
                .unwrap()
                .push(json!("events.prefix.validate"));
            assert!(valid(&world));
            world["limits"].as_object_mut().unwrap().remove(name);
            assert!(valid(&world), "earlier descriptors can omit both limits");
            for cap in [1_u64, 9_007_199_254_740_991] {
                world["limits"][name] = json!(cap);
                assert!(valid(&world));
            }
            for bad in [
                json!(0),
                json!(-1),
                json!(1.5),
                json!(true),
                json!("none"),
                json!(9_007_199_254_740_992_u64),
            ] {
                world["limits"][name] = bad;
                assert!(!valid(&world), "{name} = {}", world["limits"][name]);
            }
        }
    }

    #[test]
    fn activities_are_a_bounded_advertised_list_of_inert_labels() {
        use serde_json::json;
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let path = root.join("schemas/world.schema.json");
        let registry = schema_registry(std::slice::from_ref(&path)).unwrap();
        let schema = read_json(&path).unwrap();
        let mut world = read_json(&root.join("conformance/fixtures/valid/world.json")).unwrap();
        let valid = |v: &serde_json::Value| validate_with_registry(&schema, v, &registry).is_ok();
        let entry = json!({"id":"garden","launch":"tool","name":"Garden","description":"Enter."});
        world["activities"] = json!([entry]);
        assert!(!valid(&world));
        world["capabilities"]
            .as_array_mut()
            .unwrap()
            .push(json!("activities.catalog"));
        assert!(valid(&world));
        for (field, value) in [
            ("name", "\u{2066}"),
            ("description", "\n"),
            ("name", "  "),
            ("id", "A"),
            ("launch", "url"),
            ("argv", "run"),
        ] {
            let mut bad = world.clone();
            bad["activities"][0][field] = json!(value);
            assert!(!valid(&bad), "{field}");
        }
        world["activities"] = json!([]);
        assert!(!valid(&world));
        world.as_object_mut().unwrap().remove("activities");
        assert!(!valid(&world));
    }

    #[test]
    fn reviewed_terms_require_both_capability_and_revision() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        for (kind, field) in [
            ("world", "submit_terms_revision"),
            ("receipt", "accepted_terms_revision"),
        ] {
            let path = root.join(format!("schemas/{kind}.schema.json"));
            let registry = schema_registry(std::slice::from_ref(&path)).unwrap();
            let schema = read_json(&path).unwrap();
            let mut example =
                read_json(&root.join(format!("conformance/fixtures/valid/{kind}.json"))).unwrap();
            let revision = serde_json::json!("a".repeat(64));
            let valid = |value: &serde_json::Value| {
                validate_with_registry(&schema, value, &registry).is_ok()
            };
            assert!(valid(&example));
            if kind == "world" {
                example[field] = revision.clone();
                assert!(!valid(&example));
                example.as_object_mut().unwrap().remove(field);
                example["capabilities"]
                    .as_array_mut()
                    .unwrap()
                    .push(serde_json::json!("submit.terms.condition"));
                assert!(!valid(&example));
                example[field] = revision;
                assert!(valid(&example));
                example[field] = serde_json::json!("A".repeat(64));
            } else {
                example[field] = revision;
                assert!(valid(&example));
                example[field] = serde_json::json!("short");
            }
            assert!(!valid(&example));
        }
    }

    #[test]
    fn discovery_peers_descriptor_fixture_is_valid_and_each_field_is_required() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let path = root.join("schemas/world.schema.json");
        let registry = schema_registry(std::slice::from_ref(&path)).unwrap();
        let schema = read_json(&path).unwrap();
        let descriptor =
            read_json(&root.join("conformance/fixtures/valid/world-discovery-peers.json")).unwrap();
        validate_with_registry(&schema, &descriptor, &registry).unwrap();

        // Room keys and a preference stand without a served list.
        let mut quiet = descriptor.clone();
        quiet["capabilities"]
            .as_array_mut()
            .unwrap()
            .retain(|c| c != "discovery.peers");
        quiet["endpoints"].as_object_mut().unwrap().remove("peers");
        quiet["authentication"]
            .as_object_mut()
            .unwrap()
            .remove("peers");
        validate_with_registry(&schema, &quiet, &registry).unwrap();
        quiet.as_object_mut().unwrap().remove("referral_preference");
        quiet.as_object_mut().unwrap().remove("room_keys");
        validate_with_registry(&schema, &quiet, &registry).unwrap();

        // The capability needs each of its three companions.
        for (parent, field) in [
            (None, "room_keys"),
            (Some("endpoints"), "peers"),
            (Some("authentication"), "peers"),
        ] {
            let mut bad = descriptor.clone();
            let object = match parent {
                Some(parent) => bad[parent].as_object_mut().unwrap(),
                None => bad.as_object_mut().unwrap(),
            };
            object.remove(field);
            assert!(
                validate_with_registry(&schema, &bad, &registry).is_err(),
                "{parent:?} {field}"
            );
        }
        let mut bad = descriptor.clone();
        bad["room_keys"][0]["alg"] = Value::from("slh-dsa-sha2-128s");
        assert!(validate_with_registry(&schema, &bad, &registry).is_err());
        let mut bad = descriptor;
        bad["referral_preference"] = Value::from("endorsed");
        assert!(validate_with_registry(&schema, &bad, &registry).is_err());
    }

    #[test]
    fn collaboration_basis_fixture_is_a_valid_artifact_revision() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let path = root.join("schemas/collaboration-artifact.schema.json");
        let registry = schema_registry(std::slice::from_ref(&path)).unwrap();
        let schema = read_json(&path).unwrap();
        let mut record =
            read_json(&root.join("conformance/fixtures/valid/collaboration-artifact-basis.json"))
                .unwrap();
        validate_with_registry(&schema, &record, &registry).unwrap();
        record["basis"]["max_sequence"] = Value::from(9_007_199_254_740_992_u64);
        assert!(validate_with_registry(&schema, &record, &registry).is_err());
    }

    #[test]
    fn collaboration_references_fixture_is_an_artifact_revision_with_bounded_lists() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let path = root.join("schemas/collaboration-artifact.schema.json");
        let registry = schema_registry(std::slice::from_ref(&path)).unwrap();
        let schema = read_json(&path).unwrap();
        let record = read_json(
            &root.join("conformance/fixtures/valid/collaboration-artifact-references.json"),
        )
        .unwrap();
        validate_with_registry(&schema, &record, &registry).unwrap();
        for field in ["supersedes", "addresses_objection"] {
            let mut omitted = record.clone();
            omitted.as_object_mut().unwrap().remove(field);
            validate_with_registry(&schema, &omitted, &registry).unwrap();
            let first = record[field][0].clone();
            let mut full = record.clone();
            full[field] = Value::Array(
                (1..=16)
                    .map(|index| {
                        let mut item = first.clone();
                        if field == "supersedes" {
                            item["revision"] = Value::from(index);
                        } else {
                            item["event_id"] = Value::from(format!("event:{index}"));
                        }
                        item
                    })
                    .collect(),
            );
            validate_with_registry(&schema, &full, &registry).unwrap();
            full[field].as_array_mut().unwrap().push(first.clone());
            assert!(validate_with_registry(&schema, &full, &registry).is_err());
        }
    }

    #[test]
    fn omitting_outside_systems_stays_valid_and_other_values_fail() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let path = root.join("schemas/world.schema.json");
        let registry = schema_registry(std::slice::from_ref(&path)).unwrap();
        let schema = read_json(&path).unwrap();
        let required = schema["properties"]["authentication"]["required"]
            .as_array()
            .unwrap();
        assert!(required.iter().all(|name| name != "outside_systems"));
        let mut record = read_json(&root.join("conformance/fixtures/valid/world.json")).unwrap();
        validate_with_registry(&schema, &record, &registry).unwrap();
        record["authentication"]
            .as_object_mut()
            .unwrap()
            .remove("outside_systems");
        validate_with_registry(&schema, &record, &registry).unwrap();
        record["authentication"]["outside_systems"] = Value::from("granted");
        assert!(validate_with_registry(&schema, &record, &registry).is_err());
        record["authentication"]["outside_systems"] = Value::from("not_granted");
        validate_with_registry(&schema, &record, &registry).unwrap();
    }

    #[test]
    fn archive_bundle_does_not_expand_http_submission_types() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let names = [
            "archive-bundle",
            "envelope",
            "message",
            "collaboration-artifact",
            "collaboration-objection",
            "collaboration-decline",
            "collaboration-withdrawal",
        ];
        let paths = names
            .iter()
            .map(|name| root.join(format!("schemas/{name}.schema.json")))
            .collect::<Vec<_>>();
        let registry = schema_registry(&paths).unwrap();
        let record =
            read_json(&root.join("conformance/fixtures/valid/archive-bundle.json")).unwrap();
        for (index, name) in names.iter().enumerate() {
            let schema = read_json(&paths[index]).unwrap();
            let result = validate_with_registry(&schema, &record, &registry);
            if matches!(*name, "archive-bundle" | "envelope") {
                assert!(result.is_ok(), "{name}: {result:?}");
            } else {
                assert!(result.is_err(), "bundle accepted as {name}");
            }
        }
    }

    #[test]
    fn archive_fixture_check_reports_missing_positive_and_accepted_negative() {
        let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        let schemas = root.join("schemas");
        let positives = root.join("conformance/fixtures/valid");
        let negatives = root.join("conformance/fixtures/invalid/archive-bundle");
        for path in [&schemas, &positives, &negatives] {
            fs::create_dir_all(path).unwrap();
        }
        for name in ["archive-bundle", "envelope"] {
            fs::copy(
                source.join(format!("schemas/{name}.schema.json")),
                schemas.join(format!("{name}.schema.json")),
            )
            .unwrap();
            fs::copy(
                source.join(format!("conformance/fixtures/valid/{name}.json")),
                positives.join(format!("{name}.json")),
            )
            .unwrap();
        }
        let positive = positives.join("archive-bundle.json");
        let record = read_json(&positive).unwrap();
        let mut unsupported = record.clone();
        unsupported["archive_version"] = Value::from("unsupported");
        let negative = negatives.join("unsupported-version.json");
        fs::write(&negative, serde_json::to_vec(&unsupported).unwrap()).unwrap();
        assert!(check_schemas(root).unwrap().is_empty());

        fs::write(&negative, serde_json::to_vec(&record).unwrap()).unwrap();
        let issues = check_schemas(root).unwrap();
        assert_eq!(issues.len(), 1, "{issues:?}");
        assert!(issues[0].contains("invalid fixture was accepted"));

        fs::write(&negative, serde_json::to_vec(&unsupported).unwrap()).unwrap();
        fs::remove_file(positive).unwrap();
        let issues = check_schemas(root).unwrap();
        assert_eq!(issues.len(), 1, "{issues:?}");
        assert!(issues[0].contains("archive-bundle.schema.json"));
    }

    #[test]
    fn invalid_version_and_missing_required_fields_are_rejected() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let schemas = root.join("schemas");
        let fixtures = root.join("conformance/fixtures/valid");
        let paths = fs::read_dir(&schemas)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .filter(|path| {
                path.file_name()
                    .unwrap()
                    .to_string_lossy()
                    .ends_with(".schema.json")
            })
            .collect::<Vec<_>>();
        let registry = schema_registry(&paths).unwrap();
        for entry in fs::read_dir(schemas).unwrap() {
            let path = entry.unwrap().path();
            let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
                continue;
            };
            if !name.ends_with(".schema.json") {
                continue;
            }
            let schema = read_json(&path).unwrap();
            let fixture = fixtures.join(name.replace(".schema.json", ".json"));
            let record = read_json(&fixture).unwrap();
            if name == "archive-seal.schema.json" {
                let mut wrong_version = record.clone();
                wrong_version["seal_version"] = Value::from("unsupported");
                assert!(
                    validate_with_registry(&schema, &wrong_version, &registry).is_err(),
                    "{name}"
                );
            } else if name == "archive-seal-renewal.schema.json" {
                let mut wrong_version = record.clone();
                wrong_version["renewal_version"] = Value::from("unsupported");
                assert!(
                    validate_with_registry(&schema, &wrong_version, &registry).is_err(),
                    "{name}"
                );
            } else if name == "archive-seal-key.schema.json" {
                let mut wrong_version = record.clone();
                wrong_version["key_file_version"] = Value::from("unsupported");
                assert!(
                    validate_with_registry(&schema, &wrong_version, &registry).is_err(),
                    "{name}"
                );
            } else if name == "archive-seal-policy.schema.json" {
                let mut wrong_version = record.clone();
                wrong_version["policy_version"] = Value::from("unsupported");
                assert!(
                    validate_with_registry(&schema, &wrong_version, &registry).is_err(),
                    "{name}"
                );
            } else if let Some(field) = match name {
                "peer-list.schema.json" => Some("list_version"),
                "peer-view.schema.json" => Some("format"),
                "room-key-rotations.schema.json" => Some("rotations_version"),
                "file-seal.schema.json" => Some("file_seal_version"),
                "release-keys.schema.json" => Some("keyset_version"),
                "release-key-statement.schema.json" => Some("statement_version"),
                "checkpoint-head.schema.json" => Some("head_version"),
                "peer-referral-revocation.schema.json" => Some("revocation_version"),
                "oversight-notice.schema.json" => Some("format"),
                "autonomy-case.schema.json" => Some("format"),
                "client-fault-scenario.schema.json" => Some("format"),
                "community-kit.schema.json" => Some("format"),
                "grant-credential.schema.json" => Some("credential_version"),
                _ => None,
            } {
                let mut wrong_version = record.clone();
                wrong_version[field] = Value::from("unsupported");
                assert!(
                    validate_with_registry(&schema, &wrong_version, &registry).is_err(),
                    "{name}"
                );
            } else if name == "peer-referral.schema.json" {
                let mut wrong_version = record.clone();
                wrong_version["referral_version"] = Value::from("unsupported");
                assert!(
                    validate_with_registry(&schema, &wrong_version, &registry).is_err(),
                    "{name}"
                );
            } else if name == "postcard.schema.json" {
                let mut wrong_version = record.clone();
                wrong_version["postcard_version"] = Value::from("unsupported");
                assert!(
                    validate_with_registry(&schema, &wrong_version, &registry).is_err(),
                    "{name}"
                );
            } else if name == "webfinger-jrd.schema.json" {
                let mut wrong_subject = record.clone();
                wrong_subject["subject"] = Value::from("unsupported");
                assert!(
                    validate_with_registry(&schema, &wrong_subject, &registry).is_err(),
                    "{name}"
                );
            } else if name != "problem.schema.json" {
                let mut wrong_version = record.clone();
                wrong_version["protocol_version"] = Value::from("unsupported");
                assert!(
                    validate_with_registry(&schema, &wrong_version, &registry).is_err(),
                    "{name}"
                );
            }
            for field in schema["required"].as_array().unwrap() {
                let mut missing = record.clone();
                missing
                    .as_object_mut()
                    .unwrap()
                    .remove(field.as_str().unwrap());
                assert!(
                    validate_with_registry(&schema, &missing, &registry).is_err(),
                    "{name}: {field}"
                );
            }
        }
    }

    #[test]
    fn invalid_date_time_format_is_rejected() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let schema_path = root.join("schemas/event.schema.json");
        let schema = read_json(&schema_path).unwrap();
        let message_path = root.join("schemas/message.schema.json");
        let registry = schema_registry(&[schema_path, message_path]).unwrap();
        let mut record = read_json(&root.join("conformance/fixtures/valid/event.json")).unwrap();
        record["timestamp"] = Value::from("not-a-date");
        assert!(validate_with_registry(&schema, &record, &registry).is_err());
    }

    fn decode_standard_b64(input: &str) -> Vec<u8> {
        let val = |byte: u8| -> u8 {
            match byte {
                b'A'..=b'Z' => byte - b'A',
                b'a'..=b'z' => byte - b'a' + 26,
                b'0'..=b'9' => byte - b'0' + 52,
                b'+' => 62,
                b'/' => 63,
                other => panic!("unexpected base64 byte: {other}"),
            }
        };
        let bytes = input.as_bytes();
        let (chunks, remainder) = bytes.as_chunks::<4>();
        assert!(
            remainder.is_empty(),
            "base64 length must be a multiple of 4"
        );
        let mut out = Vec::with_capacity(chunks.len() * 3);
        for chunk in chunks {
            let a = val(chunk[0]);
            let b = val(chunk[1]);
            out.push((a << 2) | (b >> 4));
            if chunk[2] != b'=' {
                let c = val(chunk[2]);
                out.push((b << 4) | (c >> 2));
                if chunk[3] != b'=' {
                    let d = val(chunk[3]);
                    out.push((c << 6) | d);
                }
            }
        }
        out
    }

    #[test]
    fn peer_referral_enforces_key_id_endpoint_and_non_envelope_boundaries() {
        use sha2::{Digest, Sha256};

        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let names = [
            "peer-referral",
            "envelope",
            "message",
            "collaboration-artifact",
            "collaboration-objection",
            "collaboration-decline",
            "collaboration-withdrawal",
        ];
        let paths = names
            .iter()
            .map(|name| root.join(format!("schemas/{name}.schema.json")))
            .collect::<Vec<_>>();
        let registry = schema_registry(&paths).unwrap();
        let record =
            read_json(&root.join("conformance/fixtures/valid/peer-referral.json")).unwrap();

        for (index, name) in names.iter().enumerate() {
            let schema = read_json(&paths[index]).unwrap();
            let result = validate_with_registry(&schema, &record, &registry);
            if *name == "peer-referral" {
                assert!(result.is_ok(), "{name}: {result:?}");
            } else {
                assert!(result.is_err(), "peer referral accepted as {name}");
            }
        }

        let alg = record["alg"].as_str().unwrap();
        let pubkey_bytes = decode_standard_b64(record["referrer_pubkey_b64"].as_str().unwrap());
        assert_eq!(pubkey_bytes.len(), 32);
        let mut hasher = Sha256::new();
        hasher.update(alg.as_bytes());
        hasher.update(b":");
        hasher.update(&pubkey_bytes);
        let expected_key_id = hasher
            .finalize()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>();
        assert_eq!(record["referrer_key_id"].as_str().unwrap(), expected_key_id);

        let referral_schema = read_json(&paths[0]).unwrap();
        for allowed in [
            "https://commons.example.org/worlds/alpha",
            "https://commons.example.org:1",
            "https://commons.example.org:8443",
            "https://commons.example.org:65535/worlds/alpha",
            "http://127.0.0.1:8080/worlds/local",
            "http://[::1]:8080/worlds/local",
        ] {
            let mut candidate = record.clone();
            candidate["endpoint_url"] = Value::from(allowed);
            assert!(
                validate_with_registry(&referral_schema, &candidate, &registry).is_ok(),
                "expected allowed endpoint_url: {allowed}"
            );
        }
        for rejected in [
            "https://user:pass@commons.example.org/worlds/alpha",
            "http://user@127.0.0.1:8080/worlds/local",
            "http://commons.example.org/worlds/alpha",
            "http://127.0.0.1.evil.example/worlds/alpha",
            "ftp://commons.example.org/worlds/alpha",
            "https://commons.example.org/worlds/alpha?token=secret",
            "https://commons.example.org:0/worlds/alpha",
            "https://commons.example.org:99999/worlds/alpha",
            "http://127.0.0.1:0/worlds/local",
            "http://127.0.0.1:65536/worlds/local",
            "https://commons.example.org/worlds\\alpha",
            "https://commons.example.org/worlds/\u{0000}alpha",
            "https://commons.example.org/worlds/caf\u{00e9}",
        ] {
            let mut candidate = record.clone();
            candidate["endpoint_url"] = Value::from(rejected);
            assert!(
                validate_with_registry(&referral_schema, &candidate, &registry).is_err(),
                "expected rejected endpoint_url: {rejected}"
            );
        }
    }

    #[test]
    fn postcard_enforces_non_envelope_and_optional_field_boundaries() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let names = [
            "postcard",
            "envelope",
            "message",
            "collaboration-artifact",
            "collaboration-objection",
            "collaboration-decline",
            "collaboration-withdrawal",
        ];
        let paths = names
            .iter()
            .map(|name| root.join(format!("schemas/{name}.schema.json")))
            .collect::<Vec<_>>();
        let registry = schema_registry(&paths).unwrap();
        let record = read_json(&root.join("conformance/fixtures/valid/postcard.json")).unwrap();

        for (index, name) in names.iter().enumerate() {
            let schema = read_json(&paths[index]).unwrap();
            let result = validate_with_registry(&schema, &record, &registry);
            if *name == "postcard" {
                assert!(result.is_ok(), "{name}: {result:?}");
            } else {
                assert!(result.is_err(), "postcard accepted as {name}");
            }
        }

        let postcard_schema = read_json(&paths[0]).unwrap();

        let mut with_optional = record.clone();
        with_optional["in_reply_to"] = Value::from("550e8400-e29b-41d4-a716-446655440000");
        with_optional["open_questions"] = Value::from(vec!["Q1", "Q2", "Q3", "Q4", "Q5"]);
        with_optional["detached_signature"] = serde_json::json!({
            "alg": "ed25519+ml-dsa-65",
            "key_id": "e469e588b7ee7248b6787c6b9343436b61d4ef0c049209b19253acb9709ab82b",
            "pubkey_b64": "QkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkI=",
            "signature_b64": "JCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJA=="
        });
        validate_with_registry(&postcard_schema, &with_optional, &registry).unwrap();

        let mut too_many_questions = with_optional.clone();
        too_many_questions["open_questions"] = Value::from(vec!["1", "2", "3", "4", "5", "6"]);
        assert!(validate_with_registry(&postcard_schema, &too_many_questions, &registry).is_err());

        let mut bad_handle = record.clone();
        bad_handle["author_handle"] = Value::from("Bad Handle!");
        assert!(validate_with_registry(&postcard_schema, &bad_handle, &registry).is_err());

        let mut bad_alg = with_optional.clone();
        bad_alg["detached_signature"]["alg"] = Value::from("rsa-2048");
        assert!(validate_with_registry(&postcard_schema, &bad_alg, &registry).is_err());

        for field in ["pubkey_b64", "signature_b64"] {
            let mut bad_b64 = with_optional.clone();
            bad_b64["detached_signature"][field] = Value::from("AAAAA");
            assert!(
                validate_with_registry(&postcard_schema, &bad_b64, &registry).is_err(),
                "expected non-multiple-of-4 base64 in {field} to fail"
            );
        }

        for field in [
            "setting_and_operator",
            "synthetic_or_seeded",
            "enforced_vs_requested_limits",
            "observation_and_retention",
            "what_leaving_changes",
            "secondary_use_authority",
        ] {
            let mut missing_disclosure = record.clone();
            missing_disclosure["study_declaration"]
                .as_object_mut()
                .unwrap()
                .remove(field);
            assert!(
                validate_with_registry(&postcard_schema, &missing_disclosure, &registry).is_err(),
                "expected missing study_declaration.{field} to fail"
            );
        }
    }

    #[test]
    fn submitted_postcards_in_commons_directory_are_validated() {
        let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        let schemas = root.join("schemas");
        let positives = root.join("conformance/fixtures/valid");
        let negatives = root.join("conformance/fixtures/invalid/postcard");
        let postcards = root.join("commons/postcards");
        for path in [&schemas, &positives, &negatives, &postcards] {
            fs::create_dir_all(path).unwrap();
        }
        for name in ["postcard", "envelope"] {
            fs::copy(
                source.join(format!("schemas/{name}.schema.json")),
                schemas.join(format!("{name}.schema.json")),
            )
            .unwrap();
            fs::copy(
                source.join(format!("conformance/fixtures/valid/{name}.json")),
                positives.join(format!("{name}.json")),
            )
            .unwrap();
        }
        fs::copy(
            source.join("conformance/fixtures/invalid/postcard/empty-body.json"),
            negatives.join("empty-body.json"),
        )
        .unwrap();
        fs::write(postcards.join("README.md"), "# Postcards\n").unwrap();

        let submitted = postcards.join("2026-11-27-example.json");
        fs::copy(positives.join("postcard.json"), &submitted).unwrap();
        assert!(check_schemas(root).unwrap().is_empty());

        fs::copy(negatives.join("empty-body.json"), &submitted).unwrap();
        let issues = check_schemas(root).unwrap();
        assert_eq!(issues.len(), 1, "{issues:?}");
        assert!(issues[0].contains("2026-11-27-example.json"));

        fs::write(&submitted, "{ not valid json").unwrap();
        let issues = check_schemas(root).unwrap();
        assert_eq!(issues.len(), 1, "{issues:?}");
        assert!(issues[0].contains("2026-11-27-example.json"));

        // Duplicate JSON keys must be rejected even if the second value is valid.
        let valid_text = fs::read_to_string(positives.join("postcard.json")).unwrap();
        let duplicate_key = valid_text.replacen(
            "\"outside_systems\": \"not_granted\",",
            "\"outside_systems\": \"granted\",\n  \"outside_systems\": \"not_granted\",",
            1,
        );
        fs::write(&submitted, duplicate_key).unwrap();
        let issues = check_schemas(root).unwrap();
        assert_eq!(issues.len(), 1, "{issues:?}");
        assert!(issues[0].contains("duplicate JSON key: outside_systems"));

        // Postcards exceeding MAX_POSTCARD_BYTES (32 KiB) must be rejected.
        let padded = format!("{valid_text}{}", " ".repeat(MAX_POSTCARD_BYTES + 1));
        fs::write(&submitted, padded).unwrap();
        let issues = check_schemas(root).unwrap();
        assert_eq!(issues.len(), 1, "{issues:?}");
        assert!(issues[0].contains("32768-byte limit"));

        // Restore valid postcard, then verify subdirectories, unexpected files, and symlinks fail.
        fs::copy(positives.join("postcard.json"), &submitted).unwrap();
        let subdir = postcards.join("nested");
        fs::create_dir(&subdir).unwrap();
        let issues = check_schemas(root).unwrap();
        assert_eq!(issues.len(), 1, "{issues:?}");
        assert!(issues[0].contains("subdirectories are not allowed"));
        fs::remove_dir(&subdir).unwrap();

        let uppercase = postcards.join("2026-11-27-uppercase.JSON");
        fs::copy(positives.join("postcard.json"), &uppercase).unwrap();
        let issues = check_schemas(root).unwrap();
        assert_eq!(issues.len(), 1, "{issues:?}");
        assert!(issues[0].contains("unexpected file in commons/postcards"));
        fs::remove_file(&uppercase).unwrap();

        let mixed_stem = postcards.join("2026-11-27-MixedCase.json");
        fs::copy(positives.join("postcard.json"), &mixed_stem).unwrap();
        let issues = check_schemas(root).unwrap();
        assert_eq!(issues.len(), 1, "{issues:?}");
        assert!(issues[0].contains("unexpected file in commons/postcards"));
        fs::remove_file(&mixed_stem).unwrap();

        let empty_stem = postcards.join(".json");
        fs::copy(positives.join("postcard.json"), &empty_stem).unwrap();
        let issues = check_schemas(root).unwrap();
        assert_eq!(issues.len(), 1, "{issues:?}");
        assert!(issues[0].contains("unexpected file in commons/postcards"));
        fs::remove_file(&empty_stem).unwrap();

        #[cfg(unix)]
        {
            let link = postcards.join("2026-11-27-link.json");
            std::os::unix::fs::symlink(positives.join("postcard.json"), &link).unwrap();
            let issues = check_schemas(root).unwrap();
            assert_eq!(issues.len(), 1, "{issues:?}");
            assert!(issues[0].contains("symlinks are not allowed"));
            fs::remove_file(&link).unwrap();
        }
    }
}
