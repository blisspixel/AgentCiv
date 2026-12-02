//! Keep `docs/README.md` a complete index of the top-level documentation files.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use crate::{CheckResult, is_external, link_pattern};

const INDEX: &str = "README.md";

/// Return the file names that `index` links to in its own directory.
fn indexed_names(index: &str) -> CheckResult<BTreeSet<String>> {
    let mut names = BTreeSet::new();
    for capture in link_pattern().captures_iter(index) {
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
        let name = decoded.strip_prefix("./").unwrap_or(&decoded);
        if !name.is_empty() && !name.contains('/') {
            names.insert(name.to_owned());
        }
    }
    Ok(names)
}

/// Report every `docs/*.md` file that `docs/README.md` does not link to.
///
/// Only files directly under `docs/` are required. Links to other paths are
/// allowed and are checked separately by the ordinary local-link rule.
pub fn check_docs_index(root: &Path) -> CheckResult<Vec<String>> {
    let docs = root.join("docs");
    if !docs.is_dir() {
        return Ok(vec![format!("{}: missing docs directory", docs.display())]);
    }
    let index_path = docs.join(INDEX);
    if !index_path.is_file() {
        return Ok(vec![format!(
            "{}: missing documentation index",
            index_path.display()
        )]);
    }
    let indexed = indexed_names(&fs::read_to_string(&index_path)?)?;
    let mut documents = Vec::new();
    for entry in fs::read_dir(&docs)? {
        let path = entry?.path();
        if path.is_file()
            && path.extension().is_some_and(|extension| extension == "md")
            && let Some(name) = path.file_name().and_then(|name| name.to_str())
            && name != INDEX
        {
            documents.push(name.to_owned());
        }
    }
    documents.sort();
    Ok(documents
        .into_iter()
        .filter(|name| !indexed.contains(name))
        .map(|name| format!("docs/{name}: not listed in docs/{INDEX}"))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn docs_tree(files: &[(&str, &str)]) -> tempfile::TempDir {
        let directory = tempfile::tempdir().unwrap();
        let docs = directory.path().join("docs");
        fs::create_dir(&docs).unwrap();
        for (name, content) in files {
            fs::write(docs.join(name), content).unwrap();
        }
        directory
    }

    #[test]
    fn repository_index_lists_every_document() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        assert_eq!(check_docs_index(&root).unwrap(), Vec::<String>::new());
    }

    #[test]
    fn complete_index_with_anchors_encoding_and_other_links_passes() {
        let directory = docs_tree(&[
            (
                "README.md",
                "[a](A.md#part) [b](./two%20words.md) [web](https://example.org/C.md) \
                 [up](../README.md) [here](#top) [img](images/x.png)\n",
            ),
            ("A.md", "# A\n"),
            ("two words.md", "# B\n"),
            ("notes.txt", "not markdown\n"),
        ]);
        fs::create_dir(directory.path().join("docs/images")).unwrap();
        fs::write(directory.path().join("docs/images/x.md"), "# nested\n").unwrap();
        assert!(check_docs_index(directory.path()).unwrap().is_empty());
    }

    #[test]
    fn unlisted_documents_are_reported_in_name_order() {
        let directory = docs_tree(&[
            (
                "README.md",
                "[a](A.md) [external](https://example.org/B.md)\n",
            ),
            ("A.md", "# A\n"),
            ("C.md", "# C\n"),
            ("B.md", "# B\n"),
        ]);
        assert_eq!(
            check_docs_index(directory.path()).unwrap(),
            vec![
                "docs/B.md: not listed in docs/README.md".to_owned(),
                "docs/C.md: not listed in docs/README.md".to_owned(),
            ]
        );
    }

    #[test]
    fn missing_index_and_missing_directory_are_reported() {
        let directory = docs_tree(&[("A.md", "# A\n")]);
        let issues = check_docs_index(directory.path()).unwrap();
        assert_eq!(issues.len(), 1);
        assert!(issues[0].contains("missing documentation index"));

        let empty = tempfile::tempdir().unwrap();
        let issues = check_docs_index(empty.path()).unwrap();
        assert_eq!(issues.len(), 1);
        assert!(issues[0].contains("missing docs directory"));
    }

    #[test]
    fn invalid_percent_encoding_in_the_index_is_an_error() {
        let directory = docs_tree(&[("README.md", "[bad](%FF.md)\n")]);
        assert!(check_docs_index(directory.path()).is_err());
    }
}
