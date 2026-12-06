//! Keep the research library's drafts out of the website and its withheld
//! material out of the library.
//!
//! `docs/research-library/README.md` is the library index. Each dossier beside
//! it has one index row naming its file and one status. Only a `published`
//! dossier may be referenced from the website sources. A working note or a
//! source without copying permission carries [`WITHHELD_MARKER`] on a line of
//! its own file; that marker must never appear in the library.
//!
//! This is a mechanical floor. It cannot tell whether prose was copied without
//! its marker, so the review checklist in the index still applies.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use crate::{CheckResult, is_external, link_pattern};

const LIBRARY: &str = "docs/research-library";
const INDEX: &str = "README.md";
/// Marker line for material that must stay out of the public library.
pub const WITHHELD_MARKER: &str = "agentciv-withheld:";
const STATUSES: [&str; 3] = ["`draft-unreviewed`", "`reviewed`", "`published`"];
const PUBLISHED: &str = "`published`";
/// Source trees the static site is built from.
const SITE_SOURCES: [&str; 2] = ["website", "tools/agentciv-directory/src"];
const SKIPPED_DIRECTORIES: [&str; 3] = ["dist", ".wrangler", "node_modules"];

/// Map each dossier file linked from an index table row to that row's status.
fn index_rows(index: &str) -> BTreeMap<String, Vec<&'static str>> {
    let mut rows: BTreeMap<String, Vec<&'static str>> = BTreeMap::new();
    for line in index.lines().filter(|line| line.starts_with('|')) {
        let statuses: Vec<&'static str> = STATUSES
            .into_iter()
            .filter(|status| line.contains(status))
            .collect();
        for capture in link_pattern().captures_iter(line) {
            let target = capture
                .get(1)
                .expect("capture group exists")
                .as_str()
                .trim();
            let name = target.split(['#', '?']).next().unwrap_or("");
            if !is_external(target) && !name.contains('/') && name.ends_with(".md") {
                rows.entry(name.to_owned())
                    .or_default()
                    .extend(statuses.iter().copied());
            }
        }
    }
    rows
}

fn site_files(root: &Path) -> CheckResult<Vec<PathBuf>> {
    let mut pending: Vec<PathBuf> = SITE_SOURCES
        .iter()
        .map(|source| root.join(source))
        .filter(|path| path.is_dir())
        .collect();
    let mut files = Vec::new();
    while let Some(directory) = pending.pop() {
        for entry in fs::read_dir(directory)? {
            let entry = entry?;
            let path = entry.path();
            if path.is_dir() {
                let skipped = entry
                    .file_name()
                    .to_str()
                    .is_some_and(|name| SKIPPED_DIRECTORIES.contains(&name));
                if !skipped {
                    pending.push(path);
                }
            } else {
                files.push(path);
            }
        }
    }
    files.sort();
    Ok(files)
}

/// Check the research library index, its withheld-material marker, and that
/// no unpublished dossier is referenced from the website sources.
pub fn check_research_library(root: &Path) -> CheckResult<Vec<String>> {
    let library = root.join(LIBRARY);
    let index_path = library.join(INDEX);
    if !index_path.is_file() {
        return Ok(vec![format!("{LIBRARY}/{INDEX}: missing library index")]);
    }
    let mut names = Vec::new();
    for entry in fs::read_dir(&library)? {
        let path = entry?.path();
        if path.is_file()
            && path.extension().is_some_and(|extension| extension == "md")
            && let Some(name) = path.file_name().and_then(|name| name.to_str())
        {
            names.push(name.to_owned());
        }
    }
    names.sort();

    let mut issues = Vec::new();
    for name in &names {
        let text = fs::read_to_string(library.join(name))?;
        if text.to_ascii_lowercase().contains(WITHHELD_MARKER) {
            issues.push(format!(
                "{LIBRARY}/{name}: contains the withheld-material marker"
            ));
        }
    }

    let rows = index_rows(&fs::read_to_string(&index_path)?);
    let mut unpublished = Vec::new();
    for name in names.iter().filter(|name| name.as_str() != INDEX) {
        match rows.get(name).map(Vec::as_slice) {
            None => issues.push(format!(
                "{LIBRARY}/{name}: not listed in a {LIBRARY}/{INDEX} table row"
            )),
            Some([status]) => {
                if *status != PUBLISHED {
                    unpublished.push(name);
                }
            }
            Some(_) => issues.push(format!(
                "{LIBRARY}/{name}: its index row needs exactly one status of \
                 `draft-unreviewed`, `reviewed`, or `published`"
            )),
        }
    }

    for path in site_files(root)? {
        let text = String::from_utf8_lossy(&fs::read(&path)?).into_owned();
        for name in &unpublished {
            if text.contains(&format!("research-library/{name}")) {
                issues.push(format!(
                    "{}: references unpublished {LIBRARY}/{name}",
                    path.strip_prefix(root)
                        .unwrap_or(&path)
                        .to_string_lossy()
                        .replace('\\', "/")
                ));
            }
        }
    }
    Ok(issues)
}

#[cfg(test)]
mod tests {
    use super::*;

    const DRAFT_ROW: &str = "| [Leaving](leaving.md) | `draft-unreviewed` |\n";

    fn tree(index: Option<&str>, dossier: Option<&str>) -> tempfile::TempDir {
        let directory = tempfile::tempdir().unwrap();
        let library = directory.path().join(LIBRARY);
        fs::create_dir_all(&library).unwrap();
        fs::create_dir_all(directory.path().join("website/dist")).unwrap();
        fs::create_dir_all(directory.path().join("website/pages")).unwrap();
        fs::write(library.join("notes.txt"), "not a dossier\n").unwrap();
        if let Some(index) = index {
            fs::write(library.join(INDEX), index).unwrap();
        }
        if let Some(dossier) = dossier {
            fs::write(library.join("leaving.md"), dossier).unwrap();
        }
        directory
    }

    fn issues(directory: &tempfile::TempDir) -> Vec<String> {
        check_research_library(directory.path()).unwrap()
    }

    #[test]
    fn repository_library_passes() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        assert_eq!(check_research_library(&root).unwrap(), Vec::<String>::new());
    }

    #[test]
    fn draft_listed_once_and_absent_from_the_site_passes() {
        let directory = tree(Some(DRAFT_ROW), Some("# Leaving\n"));
        // Generated output and binary files are not site sources to inspect.
        fs::write(
            directory.path().join("website/dist/out.html"),
            "research-library/leaving.md",
        )
        .unwrap();
        fs::write(directory.path().join("website/logo.bin"), [0xff, 0xfe]).unwrap();
        assert!(issues(&directory).is_empty());
    }

    #[test]
    fn missing_index_is_reported() {
        let found = issues(&tree(None, Some("# Leaving\n")));
        assert_eq!(found.len(), 1);
        assert!(found[0].contains("missing library index"));
    }

    #[test]
    fn unlisted_dossier_and_bad_status_are_reported() {
        let prose_only = "See [Leaving](leaving.md), a `draft-unreviewed` dossier.\n";
        let found = issues(&tree(Some(prose_only), Some("# Leaving\n")));
        assert_eq!(found.len(), 1);
        assert!(found[0].contains("not listed in a"));

        for row in [
            "| [Leaving](leaving.md) | pending |\n",
            "| [Leaving](leaving.md) | `draft-unreviewed` `published` |\n",
            "| [Leaving](leaving.md) | `reviewed` |\n| [Again](leaving.md#x) | `reviewed` |\n",
        ] {
            let found = issues(&tree(Some(row), Some("# Leaving\n")));
            assert_eq!(found.len(), 1, "{row}");
            assert!(found[0].contains("exactly one status"), "{row}");
        }
    }

    #[test]
    fn withheld_marker_is_refused_in_dossier_and_index() {
        let marked = format!("# Leaving\n{} note\n", WITHHELD_MARKER.to_uppercase());
        let found = issues(&tree(Some(DRAFT_ROW), Some(&marked)));
        assert_eq!(found.len(), 1);
        assert!(found[0].contains("leaving.md: contains the withheld-material marker"));

        let index = format!("{DRAFT_ROW}{WITHHELD_MARKER} source\n");
        let found = issues(&tree(Some(&index), Some("# Leaving\n")));
        assert_eq!(found.len(), 1);
        assert!(found[0].contains("README.md: contains the withheld-material marker"));
    }

    #[test]
    fn only_a_published_dossier_may_be_referenced_from_the_site() {
        for (row, expected) in [
            (DRAFT_ROW, 1),
            ("| [Leaving](leaving.md) | `reviewed` |\n", 1),
            ("| [Leaving](leaving.md) | `published` |\n", 0),
            (
                "| [Web](https://example.org/a.md) [Up](../x.md) [Leaving](leaving.md) | `published` |\n",
                0,
            ),
        ] {
            let directory = tree(Some(row), Some("# Leaving\n"));
            fs::write(
                directory.path().join("website/pages/research.html"),
                "<a href=\"docs/research-library/leaving.md\">draft</a>",
            )
            .unwrap();
            let found = issues(&directory);
            assert_eq!(found.len(), expected, "{row}");
            if expected == 1 {
                assert_eq!(
                    found[0],
                    format!(
                        "website/pages/research.html: references unpublished \
                         {LIBRARY}/leaving.md"
                    )
                );
            }
        }
    }
}
