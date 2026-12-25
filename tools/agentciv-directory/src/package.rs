//! Reviewed website deployment configuration and bounded prebuilt packaging.
//! Configuration checks do not inspect an account, plan, usage, or invoice.

use std::fs::{self, File};
use std::io::{ErrorKind, Read};
use std::path::Path;

use crate::{CatalogInputs, Directory, build_with_resources};

// Deliberately exact: configuration changes need explicit review here as well as
// in the source service configuration. Unknown bindings cannot silently pass.
const APPROVED_CONFIG: &str = r#"name = "agentciv"
main = "build/index.js"
compatibility_date = "2026-10-08"
compatibility_flags = ["webcrypto_modern_algorithms"]
workers_dev = false

[build]
command = "worker-build --release --locked"

[assets]
directory = "../../website/dist"
binding = "ASSETS"
not_found_handling = "404-page"
run_worker_first = ["/", "/connect", "/worlds", "/resources", "/invitations", "/research", "/research/*", "/terms", "/privacy", "/theme", "/*.html", "/404", "/board", "/board/*", "/town-square", "/api/*", "/v1/*", "/report", "/report.md", "/problems", "/problems/*", "/.well-known/agentciv", "/.well-known/agent-card.json", "/.well-known/mcp.json", "/mcp", "/.well-known/mcp", "/.well-known/agent.json"]

[[durable_objects.bindings]]
name = "BOARD"
class_name = "Bulletin"

[[migrations]]
tag = "v1"
new_sqlite_classes = ["Bulletin"]
"#;
const BUILD_SECTION: &str = "[build]\ncommand = \"worker-build --release --locked\"\n\n";
const MAX_WORKER_BYTES: usize = 64 * 1024 * 1024;
const MAX_SNIPPET_FILES: usize = 64;
const MAX_SNIPPET_NAME_BYTES: usize = 128;

/// Reject every source configuration change until its exact reviewed allowlist is
/// updated. Only CRLF is normalized; this is not a general TOML validator or a
/// live billing certificate. Return the same configuration with `[build]` removed.
pub fn checked_prebuilt_config(source: &str) -> Result<String, String> {
    let normalized = source.replace("\r\n", "\n");
    if normalized != APPROVED_CONFIG {
        return Err(
            "bulletin configuration differs from the reviewed Free-only deployment allowlist"
                .to_owned(),
        );
    }
    Ok(normalized.replacen(BUILD_SECTION, "", 1))
}

fn bounded_worker_file(path: &Path, limit: usize) -> Result<Vec<u8>, String> {
    let meta = fs::symlink_metadata(path)
        .map_err(|_| "prebuilt Worker file could not be read".to_owned())?;
    if meta.file_type().is_symlink() || !meta.file_type().is_file() {
        return Err("prebuilt Worker file must be a regular non-symlink file".to_owned());
    }
    let mut bytes = Vec::new();
    File::open(path)
        .map_err(|_| "prebuilt Worker file could not be read")?
        .take(limit as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "prebuilt Worker file could not be read")?;
    if bytes.is_empty() || bytes.len() > limit {
        return Err("prebuilt Worker file is empty or exceeds its byte limit".to_owned());
    }
    Ok(bytes)
}

fn valid_snippet_dir_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_SNIPPET_NAME_BYTES
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
}

fn valid_snippet_file_name(name: &str) -> bool {
    (name.ends_with(".js") || name.ends_with(".mjs"))
        && name.len() <= MAX_SNIPPET_NAME_BYTES
        && !name.starts_with('.')
        && !name.contains("..")
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
}

fn add_worker_bytes(total: &mut usize, added: usize) -> Result<(), String> {
    let next = total
        .checked_add(added)
        .filter(|&sum| sum <= MAX_WORKER_BYTES)
        .ok_or_else(|| "prebuilt Worker modules exceed the combined byte limit".to_owned())?;
    *total = next;
    Ok(())
}

fn bounded_utf8_worker_file(path: &Path) -> Result<(Vec<u8>, String), String> {
    let bytes = bounded_worker_file(path, MAX_WORKER_BYTES)?;
    let text = std::str::from_utf8(&bytes)
        .map_err(|_| "prebuilt Worker module must be valid UTF-8".to_owned())?
        .to_owned();
    Ok((bytes, text))
}

fn collect_sorted_names(dir: &Path) -> Result<Vec<String>, String> {
    let entries = fs::read_dir(dir)
        .map_err(|_| "prebuilt Worker snippets directory could not be read".to_owned())?;
    let mut names = Vec::new();
    for entry in entries {
        let entry =
            entry.map_err(|_| "prebuilt Worker snippet entry could not be read".to_owned())?;
        let name = entry
            .file_name()
            .into_string()
            .map_err(|_| "prebuilt Worker snippet name must be UTF-8".to_owned())?;
        names.push(name);
    }
    names.sort();
    Ok(names)
}

fn collect_snippets(
    snippets_dir: &Path,
    total_bytes: &mut usize,
    out: &mut Vec<(String, Vec<u8>)>,
) -> Result<(), String> {
    let mut snippet_count = 0usize;
    for dir_name in collect_sorted_names(snippets_dir)? {
        if !valid_snippet_dir_name(&dir_name) {
            return Err("prebuilt Worker snippet directory name is invalid".to_owned());
        }
        let sub_path = snippets_dir.join(&dir_name);
        let sub_meta = fs::symlink_metadata(&sub_path)
            .map_err(|_| "prebuilt Worker snippet directory could not be inspected".to_owned())?;
        if sub_meta.file_type().is_symlink() || !sub_meta.file_type().is_dir() {
            return Err("prebuilt Worker snippet directory entry must be a real directory".into());
        }
        for file_name in collect_sorted_names(&sub_path)? {
            if !valid_snippet_file_name(&file_name) {
                return Err("prebuilt Worker snippet file name is invalid".to_owned());
            }
            snippet_count += 1;
            if snippet_count > MAX_SNIPPET_FILES {
                return Err("prebuilt Worker snippet file count exceeds limit".to_owned());
            }
            let (bytes, _) = bounded_utf8_worker_file(&sub_path.join(&file_name))?;
            add_worker_bytes(total_bytes, bytes.len())?;
            out.push((format!("snippets/{dir_name}/{file_name}"), bytes));
        }
    }
    Ok(())
}

fn collect_worker_files(worker_directory: &Path) -> Result<Vec<(String, Vec<u8>)>, String> {
    let worker_meta = fs::symlink_metadata(worker_directory)
        .map_err(|_| "prebuilt Worker directory could not be inspected".to_owned())?;
    if worker_meta.file_type().is_symlink() || !worker_meta.file_type().is_dir() {
        return Err("prebuilt Worker directory must be a real non-symlink directory".to_owned());
    }
    let mut total_bytes = 0usize;
    let (javascript, js_text) = bounded_utf8_worker_file(&worker_directory.join("index.js"))?;
    add_worker_bytes(&mut total_bytes, javascript.len())?;
    let wasm = bounded_worker_file(&worker_directory.join("index_bg.wasm"), MAX_WORKER_BYTES)?;
    if !wasm.starts_with(b"\0asm\x01\0\0\0") {
        return Err("prebuilt Worker modules are invalid".to_owned());
    }
    add_worker_bytes(&mut total_bytes, wasm.len())?;

    let mut files = vec![
        ("index.js".to_owned(), javascript),
        ("index_bg.wasm".to_owned(), wasm),
    ];

    let mut index_bg_js_text: Option<String> = None;
    let index_bg_path = worker_directory.join("index_bg.js");
    match fs::symlink_metadata(&index_bg_path) {
        Ok(_) => {
            let (bytes, text) = bounded_utf8_worker_file(&index_bg_path)?;
            add_worker_bytes(&mut total_bytes, bytes.len())?;
            index_bg_js_text = Some(text);
            files.push(("index_bg.js".to_owned(), bytes));
        }
        Err(err) if err.kind() == ErrorKind::NotFound => {
            if js_text.contains("./index_bg.js") {
                return Err("prebuilt Worker index_bg.js is missing".to_owned());
            }
        }
        Err(_) => return Err("prebuilt Worker file could not be read".to_owned()),
    }

    let package_json_path = worker_directory.join("package.json");
    match fs::symlink_metadata(&package_json_path) {
        Ok(_) => {
            let (bytes, _) = bounded_utf8_worker_file(&package_json_path)?;
            if serde_json::from_slice::<serde_json::Value>(&bytes).is_err() {
                return Err("prebuilt Worker package.json is not valid JSON".to_owned());
            }
            add_worker_bytes(&mut total_bytes, bytes.len())?;
            files.push(("package.json".to_owned(), bytes));
        }
        Err(err) if err.kind() == ErrorKind::NotFound => {}
        Err(_) => return Err("prebuilt Worker file could not be read".to_owned()),
    }

    let snippets_dir = worker_directory.join("snippets");
    match fs::symlink_metadata(&snippets_dir) {
        Ok(meta) => {
            if meta.file_type().is_symlink() || !meta.file_type().is_dir() {
                return Err("prebuilt Worker snippets path must be a real directory".to_owned());
            }
            collect_snippets(&snippets_dir, &mut total_bytes, &mut files)?;
        }
        Err(err) if err.kind() == ErrorKind::NotFound => {
            if index_bg_js_text
                .as_deref()
                .is_some_and(|text| text.contains("./snippets/"))
            {
                return Err("prebuilt Worker snippets directory is missing".to_owned());
            }
        }
        Err(_) => return Err("prebuilt Worker snippets directory could not be read".to_owned()),
    }

    Ok(files)
}

/// Package only generated public assets and the bounded Worker build files.
/// Existing destinations are never overwritten. Failed filesystem writes can leave
/// a partial destination, which is not a usable package and must not be deployed.
/// The caller supplies freshly built trusted modules; a dry run separately checks
/// their module imports and deployability without rebuilding Rust source.
pub fn package(
    directory: &Directory,
    worker_directory: &Path,
    source_config: &str,
    output: &Path,
) -> Result<(), String> {
    let inputs = CatalogInputs {
        resources: include_bytes!("../../../website/resources.json"),
        research_library: include_bytes!("../../../website/research-library.json"),
        research_questions: include_bytes!("../../../website/research-questions.json"),
        research_changes: include_bytes!("../../../website/research-changes.json"),
        research_sources: include_bytes!("../../../website/research-sources.json"),
        research_studies: include_bytes!("../../../website/research-studies.json"),
        invitations: include_bytes!("../../../website/invitations.json"),
    };
    package_with_resources(directory, &inputs, worker_directory, source_config, output)
}

pub(crate) fn package_with_resources(
    directory: &Directory,
    inputs: &CatalogInputs<'_>,
    worker_directory: &Path,
    source_config: &str,
    output: &Path,
) -> Result<(), String> {
    let config = checked_prebuilt_config(source_config)?;
    let worker_files = collect_worker_files(worker_directory)?;
    fs::create_dir(output)
        .map_err(|_| "package output must be a fresh directory with an existing parent")?;
    let service = output.join("services/bulletin");
    let build_root = service.join("build");
    fs::create_dir_all(&build_root).map_err(|_| "package directory could not be created")?;
    build_with_resources(directory, inputs, &output.join("website/dist"))?;
    fs::write(service.join("wrangler.toml"), config.as_bytes())
        .map_err(|_| "package file could not be written")?;
    for (relative_path, bytes) in worker_files {
        let destination = build_root.join(relative_path);
        if let Some(parent) = destination.parent() {
            fs::create_dir_all(parent).map_err(|_| "package directory could not be created")?;
        }
        fs::write(destination, bytes).map_err(|_| "package file could not be written")?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn directory() -> Directory {
        crate::parse(br#"{"schema_version":1,"updated":"2026-10-08","entries":[]}"#).unwrap()
    }

    fn worker(path: &Path) {
        fs::create_dir(path).unwrap();
        fs::write(
            path.join("index.js"),
            b"import wasm from './index_bg.wasm'; export default {};",
        )
        .unwrap();
        fs::write(path.join("index_bg.wasm"), b"\0asm\x01\0\0\0").unwrap();
    }

    #[test]
    fn source_config_is_reviewed_and_only_build_section_is_removed() {
        let source = include_str!("../../../services/bulletin/wrangler.toml");
        assert_eq!(source.replace("\r\n", "\n"), APPROVED_CONFIG);
        let prebuilt = checked_prebuilt_config(source).unwrap();
        assert!(!prebuilt.contains("[build]"));
        assert!(!prebuilt.contains("worker-build"));
        assert_eq!(prebuilt, APPROVED_CONFIG.replace(BUILD_SECTION, ""));
        assert_eq!(
            checked_prebuilt_config(&APPROVED_CONFIG.replace('\n', "\r\n")).unwrap(),
            prebuilt
        );
    }

    #[test]
    fn unknown_bindings_triggers_and_other_source_changes_fail_closed() {
        for change in [
            "\n[ai]\nbinding = \"AI\"\n",
            "\n[[r2_buckets]]\nbinding = \"BUCKET\"\nbucket_name = \"paid\"\n",
            "\n[triggers]\ncrons = [\"* * * * *\"]\n",
            "\nlogpush = true\n",
            "\nusage_model = \"standard\"\n",
            "\n[observability]\nenabled = true\n",
            "\n[[durable_objects.bindings]]\nname = \"OTHER\"\nclass_name = \"Other\"\n",
        ] {
            assert!(checked_prebuilt_config(&format!("{APPROVED_CONFIG}{change}")).is_err());
        }
        for original in [
            "2026-10-08",
            "webcrypto_modern_algorithms",
            "ASSETS",
            "not_found_handling = \"404-page\"",
            "BOARD",
            "new_sqlite_classes",
            "worker-build --release --locked",
        ] {
            assert!(
                checked_prebuilt_config(&APPROVED_CONFIG.replace(original, "changed")).is_err()
            );
        }
    }

    #[test]
    fn package_copies_only_named_public_inputs_and_never_overwrites() {
        let temporary = tempfile::tempdir().unwrap();
        let modules = temporary.path().join("worker");
        worker(&modules);
        fs::write(modules.join(".dev.vars"), "PRIVATE_FIXTURE_SENTINEL").unwrap();
        fs::write(modules.join("unexpected.js"), "not selected").unwrap();
        let output = temporary.path().join("package");
        package(&directory(), &modules, APPROVED_CONFIG, &output).unwrap();
        let config = output.join("services/bulletin/wrangler.toml");
        assert_eq!(
            fs::read_to_string(config).unwrap(),
            checked_prebuilt_config(APPROVED_CONFIG).unwrap()
        );
        assert_eq!(
            fs::read(output.join("services/bulletin/build/index_bg.wasm")).unwrap(),
            b"\0asm\x01\0\0\0"
        );
        assert!(
            output
                .join("website/dist/.well-known/agentciv-services")
                .is_file()
        );
        assert!(!output.join("services/bulletin/build/.dev.vars").exists());
        assert!(
            !output
                .join("services/bulletin/build/unexpected.js")
                .exists()
        );
        assert!(!output.join("Cargo.toml").exists());
        assert!(package(&directory(), &modules, APPROVED_CONFIG, &output).is_err());
        assert!(output.join("website/dist/agent.json").is_file());
    }

    #[test]
    fn invalid_or_missing_modules_fail_before_creating_a_package() {
        let temporary = tempfile::tempdir().unwrap();
        let modules = temporary.path().join("worker");
        let output = temporary.path().join("package");
        assert!(package(&directory(), &modules, APPROVED_CONFIG, &output).is_err());
        worker(&modules);
        fs::write(modules.join("index_bg.wasm"), b"not wasm").unwrap();
        assert!(package(&directory(), &modules, APPROVED_CONFIG, &output).is_err());
        fs::write(modules.join("index_bg.wasm"), b"\0asm\x01\0\0\0").unwrap();
        fs::write(modules.join("index.js"), [0xff]).unwrap();
        assert!(package(&directory(), &modules, APPROVED_CONFIG, &output).is_err());
        fs::write(modules.join("index.js"), []).unwrap();
        assert!(package(&directory(), &modules, APPROVED_CONFIG, &output).is_err());
        fs::write(modules.join("index.js"), b"12345").unwrap();
        assert_eq!(
            bounded_worker_file(&modules.join("index.js"), 4).unwrap_err(),
            "prebuilt Worker file is empty or exceeds its byte limit"
        );
        assert!(bounded_worker_file(&modules.join("index.js"), 5).is_ok());
        assert!(!output.exists());
    }

    #[test]
    fn modular_worker_build_copies_referenced_js_manifest_and_snippets() {
        let temporary = tempfile::tempdir().unwrap();
        let modules = temporary.path().join("worker");
        fs::create_dir_all(modules.join("snippets/agentciv-bulletin-abc")).unwrap();
        fs::create_dir_all(modules.join("snippets/worker-xyz")).unwrap();
        fs::write(
            modules.join("index.js"),
            b"import * as exports from \"./index_bg.js\";\nexport default {};",
        )
        .unwrap();
        fs::write(
            modules.join("index_bg.js"),
            b"import { f } from './snippets/agentciv-bulletin-abc/inline0.js';\nimport './snippets/worker-xyz/helper.mjs';",
        )
        .unwrap();
        fs::write(modules.join("index_bg.wasm"), b"\0asm\x01\0\0\0").unwrap();
        fs::write(
            modules.join("package.json"),
            br#"{"name":"agentciv-bulletin","type":"module"}"#,
        )
        .unwrap();
        fs::write(
            modules.join("snippets/agentciv-bulletin-abc/inline0.js"),
            b"export function f() {}",
        )
        .unwrap();
        fs::write(
            modules.join("snippets/worker-xyz/helper.mjs"),
            b"export const x = 1;",
        )
        .unwrap();
        fs::write(modules.join(".dev.vars"), "PRIVATE_FIXTURE_SENTINEL").unwrap();
        fs::write(modules.join("unexpected.js"), "not selected").unwrap();

        let output = temporary.path().join("package");
        package(&directory(), &modules, APPROVED_CONFIG, &output).unwrap();

        assert!(output.join("services/bulletin/build/index_bg.js").is_file());
        assert!(
            output
                .join("services/bulletin/build/package.json")
                .is_file()
        );
        assert!(
            output
                .join("services/bulletin/build/snippets/agentciv-bulletin-abc/inline0.js")
                .is_file()
        );
        assert!(
            output
                .join("services/bulletin/build/snippets/worker-xyz/helper.mjs")
                .is_file()
        );
        assert!(!output.join("services/bulletin/build/.dev.vars").exists());
        assert!(
            !output
                .join("services/bulletin/build/unexpected.js")
                .exists()
        );
    }

    #[test]
    fn modular_worker_missing_or_invalid_inputs_fail_before_creating_output() {
        // Missing index_bg.js when referenced by index.js
        let temporary = tempfile::tempdir().unwrap();
        let modules = temporary.path().join("missing-bg");
        let output = temporary.path().join("pkg-missing-bg");
        worker(&modules);
        fs::write(
            modules.join("index.js"),
            b"import * as exports from './index_bg.js';",
        )
        .unwrap();
        assert_eq!(
            package(&directory(), &modules, APPROVED_CONFIG, &output).unwrap_err(),
            "prebuilt Worker index_bg.js is missing"
        );
        assert!(!output.exists());

        // Missing snippets/ when referenced by index_bg.js
        let modules = temporary.path().join("missing-snippets");
        let output = temporary.path().join("pkg-missing-snippets");
        worker(&modules);
        fs::write(modules.join("index_bg.js"), b"import './snippets/a/b.js';").unwrap();
        assert_eq!(
            package(&directory(), &modules, APPROVED_CONFIG, &output).unwrap_err(),
            "prebuilt Worker snippets directory is missing"
        );
        assert!(!output.exists());

        // Invalid package.json JSON
        let modules = temporary.path().join("bad-pkg-json");
        let output = temporary.path().join("pkg-bad-json");
        worker(&modules);
        fs::write(modules.join("package.json"), b"{not json").unwrap();
        assert!(package(&directory(), &modules, APPROVED_CONFIG, &output).is_err());
        assert!(!output.exists());

        // Unexpected non-JS file, nested subdir, bad names, non-UTF8, and snippet count cap
        let modules = temporary.path().join("bad-snippet-ext");
        let output = temporary.path().join("pkg-bad-ext");
        worker(&modules);
        fs::create_dir_all(modules.join("snippets/mod_1")).unwrap();
        fs::write(
            modules.join("snippets/mod_1/secret.wasm"),
            b"\0asm\x01\0\0\0",
        )
        .unwrap();
        assert!(package(&directory(), &modules, APPROVED_CONFIG, &output).is_err());
        assert!(!output.exists());

        let modules = temporary.path().join("nested-snippet-dir");
        let output = temporary.path().join("pkg-nested");
        worker(&modules);
        fs::create_dir_all(modules.join("snippets/mod_1/nested")).unwrap();
        assert!(package(&directory(), &modules, APPROVED_CONFIG, &output).is_err());
        assert!(!output.exists());

        let modules = temporary.path().join("bad-snippet-dir-name");
        let output = temporary.path().join("pkg-bad-dir");
        worker(&modules);
        fs::create_dir_all(modules.join("snippets/bad.name")).unwrap();
        assert!(package(&directory(), &modules, APPROVED_CONFIG, &output).is_err());
        assert!(!output.exists());

        let modules = temporary.path().join("dot-snippet-file");
        let output = temporary.path().join("pkg-dot-file");
        worker(&modules);
        fs::create_dir_all(modules.join("snippets/mod_1")).unwrap();
        fs::write(modules.join("snippets/mod_1/.hidden.js"), b"x").unwrap();
        assert!(package(&directory(), &modules, APPROVED_CONFIG, &output).is_err());
        assert!(!output.exists());

        let modules = temporary.path().join("non-utf8-snippet");
        let output = temporary.path().join("pkg-non-utf8");
        worker(&modules);
        fs::create_dir_all(modules.join("snippets/mod_1")).unwrap();
        fs::write(modules.join("snippets/mod_1/inline0.js"), [0xff]).unwrap();
        assert!(package(&directory(), &modules, APPROVED_CONFIG, &output).is_err());
        assert!(!output.exists());

        let modules = temporary.path().join("too-many-snippets");
        let output = temporary.path().join("pkg-too-many");
        worker(&modules);
        fs::create_dir_all(modules.join("snippets/mod_1")).unwrap();
        for idx in 0..=MAX_SNIPPET_FILES {
            fs::write(
                modules.join(format!("snippets/mod_1/s{idx}.js")),
                b"export {};",
            )
            .unwrap();
        }
        assert!(package(&directory(), &modules, APPROVED_CONFIG, &output).is_err());
        assert!(!output.exists());

        // Combined byte budget check without huge allocations.
        let mut total = MAX_WORKER_BYTES - 1;
        assert!(add_worker_bytes(&mut total, 2).is_err());
        assert_eq!(total, MAX_WORKER_BYTES - 1);
    }
}
