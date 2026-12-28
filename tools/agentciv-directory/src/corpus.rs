//! Deterministic SHA-256 digest over the built static served text corpus (#430).
//!
//! Hashes every served HTML page, Markdown twin (including allowlisted research
//! dossiers), `llms.txt`, and `robots.txt` in sorted POSIX relative-path order
//! with explicit length-prefixed framing. Refuses symlinks, oversized files,
//! non-UTF-8 text files, and incomplete build directories.

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};

use serde::Serialize;
use sha2::{Digest, Sha256};

const CORPUS_FORMAT: &str = "agentciv-served-corpus-hash/0.1-draft";
const CORPUS_DOMAIN: &[u8] = b"agentciv-served-corpus-v1\n";
const MAX_DEPTH: usize = 8;
const MAX_FILES: usize = 1_024;
const MAX_WALK_ENTRIES: usize = 4_096;
const MAX_FILE_BYTES: usize = 4 * 1024 * 1024;
const REQUIRED_FILES: &[&str] = &["index.html", "llms.txt", "robots.txt"];

/// Per-file digest entry inside a served text corpus report.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CorpusFileEntry {
    pub path: String,
    pub bytes: usize,
    pub sha256: String,
}

/// Deterministic digest report over a built `website/dist` directory.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CorpusHashReport {
    pub format: String,
    pub served_corpus_sha256: String,
    pub file_count: usize,
    pub total_bytes: usize,
    pub files: Vec<CorpusFileEntry>,
}

fn is_served_text_corpus_path(rel_path: &str) -> bool {
    rel_path.ends_with(".html")
        || rel_path.ends_with(".md")
        || rel_path == "llms.txt"
        || rel_path == "robots.txt"
}

fn hex_lower(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

pub(super) fn sha256_prefixed(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    format!("sha256:{}", hex_lower(&digest))
}

fn read_regular_bounded(path: &Path) -> Result<Vec<u8>, String> {
    let meta = fs::symlink_metadata(path)
        .map_err(|error| format!("cannot inspect {}: {error}", path.display()))?;
    if meta.file_type().is_symlink() || !meta.file_type().is_file() {
        return Err(format!("refusing non-regular file: {}", path.display()));
    }
    let mut bytes = Vec::new();
    File::open(path)
        .map_err(|error| format!("cannot open {}: {error}", path.display()))?
        .take(MAX_FILE_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| format!("cannot read {}: {error}", path.display()))?;
    if bytes.len() > MAX_FILE_BYTES {
        return Err(format!(
            "corpus file exceeds {MAX_FILE_BYTES} bytes: {}",
            path.display()
        ));
    }
    Ok(bytes)
}

fn collect_corpus_paths(
    root: &Path,
    current: &Path,
    prefix: &str,
    depth: usize,
    visited_entries: &mut usize,
    collected: &mut BTreeMap<String, PathBuf>,
) -> Result<(), String> {
    if depth > MAX_DEPTH {
        return Err(format!(
            "directory nesting exceeds depth limit {MAX_DEPTH}: {}",
            current.display()
        ));
    }
    let mut entries: Vec<_> = fs::read_dir(current)
        .map_err(|error| format!("cannot read directory {}: {error}", current.display()))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| format!("cannot list directory {}: {error}", current.display()))?;
    entries.sort_by_key(|entry| entry.file_name());
    for entry in entries {
        *visited_entries += 1;
        if *visited_entries > MAX_WALK_ENTRIES {
            return Err(format!(
                "served corpus directory exceeds {MAX_WALK_ENTRIES} total entries"
            ));
        }
        let path = entry.path();
        let meta = fs::symlink_metadata(&path)
            .map_err(|error| format!("cannot inspect {}: {error}", path.display()))?;
        if meta.file_type().is_symlink() {
            return Err(format!(
                "refusing symlink in served corpus directory: {}",
                path.display()
            ));
        }
        let name = entry
            .file_name()
            .into_string()
            .map_err(|_| format!("non-UTF-8 file name in {}", root.display()))?;
        let rel = if prefix.is_empty() {
            name
        } else {
            format!("{prefix}/{name}")
        };
        if meta.file_type().is_dir() {
            collect_corpus_paths(root, &path, &rel, depth + 1, visited_entries, collected)?;
        } else if meta.file_type().is_file() && is_served_text_corpus_path(&rel) {
            if collected.len() >= MAX_FILES {
                return Err(format!("served corpus exceeds {MAX_FILES} text files"));
            }
            collected.insert(rel, path);
        }
    }
    Ok(())
}

/// Compute the deterministic served-corpus SHA-256 over a built static site directory.
pub fn compute_corpus_hash(dir: &Path) -> Result<CorpusHashReport, String> {
    let meta = fs::symlink_metadata(dir)
        .map_err(|error| format!("cannot inspect {}: {error}", dir.display()))?;
    if meta.file_type().is_symlink() || !meta.file_type().is_dir() {
        return Err(format!(
            "corpus directory must be a real non-symlink directory: {}",
            dir.display()
        ));
    }
    let mut collected = BTreeMap::new();
    let mut visited_entries = 0usize;
    collect_corpus_paths(dir, dir, "", 0, &mut visited_entries, &mut collected)?;
    for required in REQUIRED_FILES {
        if !collected.contains_key(*required) {
            return Err(format!(
                "served corpus directory is missing required file {required}"
            ));
        }
    }
    let mut aggregate = Sha256::new();
    aggregate.update(CORPUS_DOMAIN);
    let mut files = Vec::with_capacity(collected.len());
    let mut total_bytes = 0usize;
    for (rel_path, path) in collected {
        let bytes = read_regular_bounded(&path)?;
        if std::str::from_utf8(&bytes).is_err() {
            return Err(format!(
                "served corpus text file is not valid UTF-8: {rel_path}"
            ));
        }
        total_bytes = total_bytes
            .checked_add(bytes.len())
            .ok_or_else(|| "served corpus byte total overflowed".to_owned())?;
        aggregate.update(format!("{}:{}\n", rel_path.len(), rel_path).as_bytes());
        aggregate.update(format!("{}:", bytes.len()).as_bytes());
        aggregate.update(&bytes);
        aggregate.update(b"\n");
        files.push(CorpusFileEntry {
            path: rel_path,
            bytes: bytes.len(),
            sha256: sha256_prefixed(&bytes),
        });
    }
    let digest = aggregate.finalize();
    Ok(CorpusHashReport {
        format: CORPUS_FORMAT.to_owned(),
        served_corpus_sha256: format!("sha256:{}", hex_lower(&digest)),
        file_count: files.len(),
        total_bytes,
        files,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn corpus_hash_is_deterministic_and_detects_single_byte_edits() {
        let temp = tempfile::tempdir().unwrap();
        let site = temp.path().join("dist");
        let directory = crate::parse(include_bytes!("../../../website/directory.json")).unwrap();
        crate::build(&directory, &site).unwrap();

        let first = compute_corpus_hash(&site).unwrap();
        let second = compute_corpus_hash(&site).unwrap();
        assert_eq!(first, second);
        assert!(first.served_corpus_sha256.starts_with("sha256:"));
        assert_eq!(first.served_corpus_sha256.len(), 7 + 64);
        assert!(first.files.iter().any(|f| f.path == "llms.txt"));
        assert!(first.files.iter().any(|f| f.path == "robots.txt"));
        assert!(first.files.iter().any(|f| f.path == "index.html"));
        assert!(
            first
                .files
                .iter()
                .any(|f| f.path.starts_with("research/") && f.path.ends_with(".md"))
        );
        // Binary/style assets are excluded from the served text corpus hash
        assert!(!first.files.iter().any(|f| f.path == "preview.png"));
        assert!(!first.files.iter().any(|f| f.path == "style.css"));

        // Modifying any served text file changes the aggregate corpus hash
        let llms = site.join("llms.txt");
        let original = fs::read_to_string(&llms).unwrap();
        fs::write(&llms, format!("{original}\n")).unwrap();
        let modified = compute_corpus_hash(&site).unwrap();
        assert_ne!(first.served_corpus_sha256, modified.served_corpus_sha256);
    }

    #[test]
    fn corpus_hash_rejects_incomplete_or_non_utf8_directories() {
        let temp = tempfile::tempdir().unwrap();
        let empty = temp.path().join("empty");
        fs::create_dir(&empty).unwrap();
        assert!(
            compute_corpus_hash(&empty)
                .unwrap_err()
                .contains("missing required file")
        );

        fs::write(empty.join("index.html"), "<html></html>").unwrap();
        fs::write(empty.join("llms.txt"), "ok").unwrap();
        fs::write(empty.join("robots.txt"), [0xff, 0xfe]).unwrap();
        assert!(compute_corpus_hash(&empty).unwrap_err().contains("UTF-8"));
    }

    #[cfg(unix)]
    #[test]
    fn corpus_hash_refuses_symlinks() {
        use std::os::unix::fs::symlink;

        let temp = tempfile::tempdir().unwrap();
        let site = temp.path().join("dist");
        fs::create_dir(&site).unwrap();
        let outside = temp.path().join("outside.txt");
        fs::write(&outside, "secret").unwrap();
        symlink(&outside, site.join("llms.txt")).unwrap();
        fs::write(site.join("index.html"), "ok").unwrap();
        fs::write(site.join("robots.txt"), "ok").unwrap();
        assert!(compute_corpus_hash(&site).unwrap_err().contains("symlink"));
    }
}
