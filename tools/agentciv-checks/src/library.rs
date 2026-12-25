//! Keep the research library's drafts out of the website and its withheld
//! material out of the library.
//!
//! `docs/research-library/README.md` is the library index. Each dossier beside
//! it has one index row naming its file and one status in its Status column.
//! Only a `published` dossier may appear in `website/research-library.json` or
//! be referenced from the website or Worker sources. A working note or a source
//! without copying permission carries [`WITHHELD_MARKER`] on a line of its own
//! file; that marker must never appear anywhere in `docs/research-library/`.
//!
//! This is a mechanical floor. It cannot tell whether prose was copied without
//! its marker, so the review checklist in the index still applies.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use crate::{CheckResult, is_external, link_pattern};

const LIBRARY: &str = "docs/research-library";
const INDEX: &str = "README.md";
const ALLOWLIST: &str = "website/research-library.json";
const QUESTIONS: &str = "website/research-questions.json";
const CHANGES: &str = "website/research-changes.json";
const SOURCES: &str = "website/research-sources.json";
const STUDIES: &str = "website/research-studies.json";
const INVITATIONS: &str = "website/invitations.json";
/// Marker line for material that must stay out of the public library.
pub const WITHHELD_MARKER: &str = "agentciv-withheld:";
const STATUSES: [&str; 3] = ["`draft-unreviewed`", "`reviewed`", "`published`"];
const PUBLISHED: &str = "`published`";
/// Source trees the static site and Worker are built from.
const SITE_SOURCES: [&str; 3] = [
    "website",
    "tools/agentciv-directory/src",
    "services/bulletin/src",
];
const SKIPPED_DIRECTORIES: [&str; 4] = ["dist", ".wrangler", "node_modules", "build"];

fn table_cells(line: &str) -> Vec<&str> {
    let trimmed = line.trim();
    let inner = trimmed.strip_prefix('|').unwrap_or(trimmed);
    let inner = inner.strip_suffix('|').unwrap_or(inner);
    inner.split('|').map(str::trim).collect()
}

fn is_separator_row(cells: &[&str]) -> bool {
    !cells.is_empty()
        && cells.iter().all(|cell| {
            !cell.is_empty()
                && cell.bytes().all(|b| matches!(b, b'-' | b':' | b' '))
                && cell.contains('-')
        })
}

/// Map each dossier file linked from an index table row to the status tokens in
/// that row's Status column (or column 1 for headerless 2-column tables).
fn index_rows(index: &str) -> BTreeMap<String, Vec<&'static str>> {
    let mut rows: BTreeMap<String, Vec<&'static str>> = BTreeMap::new();
    let mut status_column: Option<usize> = None;
    for line in index.lines() {
        let trimmed = line.trim();
        if !trimmed.starts_with('|') {
            status_column = None;
            continue;
        }
        let cells = table_cells(trimmed);
        if is_separator_row(&cells) {
            continue;
        }
        if let Some(pos) = cells
            .iter()
            .position(|cell| cell.eq_ignore_ascii_case("status"))
        {
            status_column = Some(pos);
            continue;
        }
        let status_cell = status_column
            .and_then(|col| cells.get(col).copied())
            .or_else(|| cells.get(1).copied())
            .unwrap_or("");
        let statuses: Vec<&'static str> = STATUSES
            .into_iter()
            .filter(|status| status_cell.contains(status))
            .collect();
        let link_cell = cells.first().copied().unwrap_or("");
        for capture in link_pattern().captures_iter(link_cell) {
            let target = capture
                .get(1)
                .expect("capture group exists")
                .as_str()
                .trim();
            let name = target.split(['#', '?']).next().unwrap_or("");
            if !is_external(target)
                && !name.contains('/')
                && name.to_ascii_lowercase().ends_with(".md")
            {
                rows.entry(name.to_owned())
                    .or_default()
                    .extend(statuses.iter().copied());
            }
        }
    }
    rows
}

fn collect_library_files(library: &Path, issues: &mut Vec<String>) -> CheckResult<Vec<PathBuf>> {
    let mut pending = vec![library.to_path_buf()];
    let mut files = Vec::new();
    while let Some(dir) = pending.pop() {
        for entry in fs::read_dir(&dir)? {
            let entry = entry?;
            let path = entry.path();
            let file_type = entry.file_type()?;
            if file_type.is_symlink() {
                let rel = path
                    .strip_prefix(library)
                    .unwrap_or(&path)
                    .to_string_lossy()
                    .replace('\\', "/");
                issues.push(format!(
                    "{LIBRARY}/{rel}: symlinks are not allowed in the research library"
                ));
                continue;
            }
            if file_type.is_dir() {
                pending.push(path);
            } else if file_type.is_file() {
                files.push(path);
            }
        }
    }
    files.sort();
    Ok(files)
}

fn site_files(root: &Path, issues: &mut Vec<String>) -> CheckResult<Vec<PathBuf>> {
    let mut pending = Vec::new();
    for source in SITE_SOURCES {
        let path = root.join(source);
        match fs::symlink_metadata(&path) {
            Ok(meta) if meta.file_type().is_dir() && !meta.file_type().is_symlink() => {
                pending.push(path);
            }
            Ok(_) => {
                issues.push(format!(
                    "{source}: expected a real site source directory (symlinks and non-directories are refused)"
                ));
            }
            Err(_) => {
                issues.push(format!("{source}: missing expected site source directory"));
            }
        }
    }
    let mut files = Vec::new();
    while let Some(directory) = pending.pop() {
        for entry in fs::read_dir(directory)? {
            let entry = entry?;
            let file_type = entry.file_type()?;
            let path = entry.path();
            if file_type.is_symlink() {
                let rel = path
                    .strip_prefix(root)
                    .unwrap_or(&path)
                    .to_string_lossy()
                    .replace('\\', "/");
                issues.push(format!("{rel}: symlinks are not allowed in site sources"));
                continue;
            }
            if file_type.is_dir() {
                let skipped = entry
                    .file_name()
                    .to_str()
                    .is_some_and(|name| SKIPPED_DIRECTORIES.contains(&name));
                if !skipped {
                    pending.push(path);
                }
            } else if file_type.is_file() {
                files.push(path);
            }
        }
    }
    files.sort();
    Ok(files)
}

fn normalize_for_reference_scan(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut decoded_bytes = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(hi), Some(lo)) = (
                (bytes[i + 1] as char).to_digit(16),
                (bytes[i + 2] as char).to_digit(16),
            )
        {
            decoded_bytes.push(((hi << 4) | lo) as u8);
            i += 3;
            continue;
        }
        decoded_bytes.push(bytes[i]);
        i += 1;
    }
    let decoded = String::from_utf8_lossy(&decoded_bytes)
        .to_ascii_lowercase()
        .replace('\\', "/");
    let mut collapsed = String::with_capacity(decoded.len());
    let mut prev_slash = false;
    for ch in decoded.chars() {
        if ch == '/' {
            if !prev_slash {
                collapsed.push('/');
            }
            prev_slash = true;
        } else {
            collapsed.push(ch);
            prev_slash = false;
        }
    }
    while collapsed.contains("/./") {
        collapsed = collapsed.replace("/./", "/");
    }
    collapsed
}

/// Check the research library index, its withheld-material marker, the website
/// research library allowlist, and that no unpublished dossier is referenced
/// from the website or Worker sources.
pub fn check_research_library(root: &Path) -> CheckResult<Vec<String>> {
    let library = root.join(LIBRARY);
    let index_path = library.join(INDEX);
    if !index_path.is_file() {
        return Ok(vec![format!("{LIBRARY}/{INDEX}: missing library index")]);
    }
    let mut issues = Vec::new();
    let all_library_files = collect_library_files(&library, &mut issues)?;

    // Check every file in docs/research-library/ (any extension, any depth) for the withheld marker.
    for path in &all_library_files {
        let bytes = fs::read(path)?;
        let text = String::from_utf8_lossy(&bytes);
        if text.to_ascii_lowercase().contains(WITHHELD_MARKER) {
            let rel = path
                .strip_prefix(&library)
                .unwrap_or(path)
                .to_string_lossy()
                .replace('\\', "/");
            issues.push(format!(
                "{LIBRARY}/{rel}: contains the withheld-material marker"
            ));
        }
    }

    let mut names = Vec::new();
    for path in &all_library_files {
        if path
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("md"))
            && let Ok(rel) = path.strip_prefix(&library)
        {
            let rel_str = rel.to_string_lossy().replace('\\', "/");
            names.push(rel_str);
        }
    }
    names.sort();

    let rows = index_rows(&fs::read_to_string(&index_path)?);
    let mut unpublished = Vec::new();
    let mut published = Vec::new();
    for name in names
        .iter()
        .filter(|name| !name.eq_ignore_ascii_case(INDEX))
    {
        match rows.get(name).map(Vec::as_slice) {
            None => {
                issues.push(format!(
                    "{LIBRARY}/{name}: not listed in a {LIBRARY}/{INDEX} table row"
                ));
                unpublished.push(name.as_str());
            }
            Some([status]) => {
                if *status == PUBLISHED {
                    published.push(name.as_str());
                } else {
                    unpublished.push(name.as_str());
                }
            }
            Some(_) => {
                issues.push(format!(
                    "{LIBRARY}/{name}: its index row needs exactly one status of \
                     `draft-unreviewed`, `reviewed`, or `published`"
                ));
                unpublished.push(name.as_str());
            }
        }
    }

    // Validate website/research-library.json allowlist (must exist as a real regular file).
    let allowlist_path = root.join(ALLOWLIST);
    let mut parsed_allowlist = None;
    match fs::symlink_metadata(&allowlist_path) {
        Ok(meta) if meta.file_type().is_file() && !meta.file_type().is_symlink() => {
            match agentciv_directory::parse_research_library(&fs::read(&allowlist_path)?) {
                Ok(catalog) => {
                    for entry in &catalog.entries {
                        if !published.contains(&entry.source.as_str()) {
                            issues.push(format!(
                                "{ALLOWLIST}: allowlists `{}` which is not marked `published` in {LIBRARY}/{INDEX}",
                                entry.source
                            ));
                        }
                    }
                    parsed_allowlist = Some(catalog);
                }
                Err(error) => issues.push(format!("{ALLOWLIST}: {error}")),
            }
        }
        Ok(_) => issues.push(format!(
            "{ALLOWLIST}: expected a regular file (symlinks and directories are refused)"
        )),
        Err(_) => issues.push(format!("{ALLOWLIST}: missing research library allowlist")),
    }

    // Validate website/research-questions.json and ensure it links only allowlisted dossiers.
    let questions_path = root.join(QUESTIONS);
    let mut parsed_questions = None;
    match fs::symlink_metadata(&questions_path) {
        Ok(meta) if meta.file_type().is_file() && !meta.file_type().is_symlink() => {
            match agentciv_directory::parse_research_questions(&fs::read(&questions_path)?) {
                Ok(questions) => {
                    if let Some(catalog) = &parsed_allowlist
                        && let Err(error) = agentciv_directory::verify_questions_against_allowlist(
                            &questions, catalog,
                        )
                    {
                        issues.push(format!("{QUESTIONS}: {error}"));
                    }
                    parsed_questions = Some(questions);
                }
                Err(error) => issues.push(format!("{QUESTIONS}: {error}")),
            }
        }
        Ok(_) => issues.push(format!(
            "{QUESTIONS}: expected a regular file (symlinks and directories are refused)"
        )),
        Err(_) => issues.push(format!("{QUESTIONS}: missing research questions catalog")),
    }

    // Validate website/research-changes.json and ensure it links only allowlisted routes.
    let changes_path = root.join(CHANGES);
    match fs::symlink_metadata(&changes_path) {
        Ok(meta) if meta.file_type().is_file() && !meta.file_type().is_symlink() => {
            match agentciv_directory::parse_research_changes(&fs::read(&changes_path)?) {
                Ok(changes) => {
                    if let (Some(catalog), Some(questions)) = (&parsed_allowlist, &parsed_questions)
                        && let Err(error) = agentciv_directory::verify_changes_against_allowlist(
                            &changes, catalog, questions,
                        )
                    {
                        issues.push(format!("{CHANGES}: {error}"));
                    }
                }
                Err(error) => issues.push(format!("{CHANGES}: {error}")),
            }
        }
        Ok(_) => issues.push(format!(
            "{CHANGES}: expected a regular file (symlinks and directories are refused)"
        )),
        Err(_) => issues.push(format!("{CHANGES}: missing research changes catalog")),
    }

    // Validate website/research-sources.json and ensure draft-agent or draft links stay off site.
    let sources_path = root.join(SOURCES);
    let mut parsed_sources = None;
    match fs::symlink_metadata(&sources_path) {
        Ok(meta) if meta.file_type().is_file() && !meta.file_type().is_symlink() => {
            match agentciv_directory::parse_research_sources(&fs::read(&sources_path)?) {
                Ok(sources) => {
                    if let Some(catalog) = &parsed_allowlist
                        && let Err(error) =
                            agentciv_directory::verify_sources_for_publication(&sources, catalog)
                    {
                        issues.push(format!("{SOURCES}: {error}"));
                    }
                    parsed_sources = Some(sources);
                }
                Err(error) => issues.push(format!("{SOURCES}: {error}")),
            }
        }
        Ok(_) => issues.push(format!(
            "{SOURCES}: expected a regular file (symlinks and directories are refused)"
        )),
        Err(_) => issues.push(format!("{SOURCES}: missing research sources catalog")),
    }

    // Validate website/research-studies.json and ensure only allowlisted URLs appear.
    let studies_path = root.join(STUDIES);
    let mut parsed_studies = None;
    match fs::symlink_metadata(&studies_path) {
        Ok(meta) if meta.file_type().is_file() && !meta.file_type().is_symlink() => {
            match agentciv_directory::parse_research_studies(&fs::read(&studies_path)?) {
                Ok(studies) => {
                    if let (Some(catalog), Some(questions)) = (&parsed_allowlist, &parsed_questions)
                        && let Err(error) = agentciv_directory::verify_studies_against_allowlist(
                            &studies, catalog, questions,
                        )
                    {
                        issues.push(format!("{STUDIES}: {error}"));
                    }
                    parsed_studies = Some(studies);
                }
                Err(error) => issues.push(format!("{STUDIES}: {error}")),
            }
        }
        Ok(_) => issues.push(format!(
            "{STUDIES}: expected a regular file (symlinks and directories are refused)"
        )),
        Err(_) => issues.push(format!("{STUDIES}: missing research studies catalog")),
    }

    if let (Some(catalog), Some(questions), Some(sources), Some(studies)) = (
        &parsed_allowlist,
        &parsed_questions,
        &parsed_sources,
        &parsed_studies,
    ) && let Err(error) =
        agentciv_directory::build_research_graph(catalog, questions, sources, studies)
    {
        issues.push(format!("website/research-graph.json: {error}"));
    }

    // Validate website/invitations.json and ensure research links point only to published dossiers.
    let invitations_path = root.join(INVITATIONS);
    match fs::symlink_metadata(&invitations_path) {
        Ok(meta) if meta.file_type().is_file() && !meta.file_type().is_symlink() => {
            match agentciv_directory::parse_invitations(&fs::read(&invitations_path)?) {
                Ok(invitations) => {
                    if let (Some(catalog), Some(questions)) = (&parsed_allowlist, &parsed_questions)
                        && let Err(error) = agentciv_directory::verify_invitations_against_allowlist(
                            &invitations,
                            catalog,
                            questions,
                        )
                    {
                        issues.push(format!("{INVITATIONS}: {error}"));
                    }
                }
                Err(error) => issues.push(format!("{INVITATIONS}: {error}")),
            }
        }
        Ok(_) => issues.push(format!(
            "{INVITATIONS}: expected a regular file (symlinks and directories are refused)"
        )),
        Err(_) => issues.push(format!("{INVITATIONS}: missing invitations catalog")),
    }

    for path in site_files(root, &mut issues)? {
        let raw = String::from_utf8_lossy(&fs::read(&path)?).into_owned();
        let normalized = normalize_for_reference_scan(&raw);
        for name in &unpublished {
            let lower_name = name.to_ascii_lowercase();
            let stem = lower_name.strip_suffix(".md").unwrap_or(&lower_name);
            let path_needle = format!("research-library/{lower_name}");
            let route_needle = format!("/research/{stem}");
            if normalized.contains(&path_needle) || normalized.contains(&route_needle) {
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
        fs::create_dir_all(directory.path().join("tools/agentciv-directory/src")).unwrap();
        fs::create_dir_all(directory.path().join("services/bulletin/src")).unwrap();
        fs::write(
            directory.path().join(ALLOWLIST),
            r#"{"schema_version":1,"updated":"2026-12-08","purpose":"Test allowlist.","entries":[]}"#,
        )
        .unwrap();
        fs::write(
            directory.path().join(QUESTIONS),
            r#"{"schema_version":1,"updated":"2026-12-24","purpose":"Test questions.","id_policy":"Qualified.","questions":[],"ambiguous_aliases":[]}"#,
        )
        .unwrap();
        fs::write(
            directory.path().join(CHANGES),
            r#"{"schema_version":1,"updated":"2026-12-24","purpose":"Test changes.","scope_note":"Test scope.","entries":[{"id":"aciv:chg:2026-12-24-test","published":"2026-12-24","modified":"2026-12-24","change_kind":"access_state_change","delivery_state":"merged_in_main","evidence_status":"policy_or_access_notice","target_id":"site:test","target_revision":"test-r1","title":"Test change","summary":"Test summary.","canonical_url":"https://agentciv.io/","source_url":"https://github.com/blisspixel/AgentCiv","caveat":"Test caveat."}]}"#,
        )
        .unwrap();
        fs::write(
            directory.path().join(SOURCES),
            r#"{"schema_version":1,"updated":"2026-12-24","purpose":"Test sources.","editorial_policy":"Test policy.","sources":[{"id":"aciv:src:2026-12-24-test","title":"Test source","source_type":"preprint","citation":"Test (2026)","identifier":"arXiv:2601.00001","primary_url":"https://arxiv.org/abs/2601.00001","locator":"Section 1","read_depth":"abstract","checked_date":"2026-12-24","review_state":"checked","link_retraction_state":"checked","topic_shelf":"Identity, memory, continuity, and lineage","question_ids":["issue:422"],"why_it_matters":"Test.","establishes":"Establishes test.","does_not_establish":"Nothing else.","copying_scope":"CC BY 4.0.","provenance":{"drafter_kind":"human","drafter_label":"Tester","checker_kind":"human","checker_label":"Verifier","checker_read_depth":"abstract"},"typed_links":[]}]}"#,
        )
        .unwrap();
        fs::write(
            directory.path().join(STUDIES),
            r#"{"schema_version":1,"updated":"2026-12-24","purpose":"Test studies.","ethics_and_limits":"Test limits.","studies":[{"id":"aciv:study:test-614","issue_number":614,"title":"Test study","aspiration_or_shelf":"Identity, memory, continuity, and lineage","question_ids":["issue:614"],"study_kind":"proposed_design","authorization_state":"unauthorized_proposal","execution_state":"proposed","uses_model_inference":false,"disclosure_required":false,"case_count_note":"100 cases","main_comparison":"Comparison.","observed_or_expected_outcome":"Proposed.","remaining_uncertainty":"Open."}]}"#,
        )
        .unwrap();
        fs::write(
            directory.path().join(INVITATIONS),
            r#"{"schema_version":1,"updated":"2026-12-24","purpose":"Test invitations.","notice":"Test notice.","invitations":[{"id":"test-prompt","title":"Test","minutes":1,"kind":"notice","fictional_example":true,"requires_install":false,"stores_answers":false,"needs":"No tools","prompt":"Think quietly.","why_interesting":"Test.","solo":"Read.","smaller":"Pause.","worked_choices":[{"label":"Read","choice":"Quiet read.","reflection":"Valid."}],"evidence_and_limits":"Fixture.","explore_further":[{"title":"Directory","url":"/worlds","kind":"research"}]}]}"#,
        )
        .unwrap();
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
            "| Dossier | Question | Status | Notes |\n| --- | --- | --- | --- |\n| [Leaving](leaving.md) | What? | pending | not `published` |\n",
        ] {
            let found = issues(&tree(Some(row), Some("# Leaving\n")));
            assert_eq!(found.len(), 1, "{row}: {found:?}");
            assert!(found[0].contains("exactly one status"), "{row}: {found:?}");
        }
    }

    #[test]
    fn unmapped_graph_shelf_label_is_reported() {
        let directory = tree(Some(DRAFT_ROW), Some("# Leaving\n"));
        fs::write(
            directory.path().join(SOURCES),
            r#"{"schema_version":1,"updated":"2026-12-24","purpose":"Test sources.","editorial_policy":"Test policy.","sources":[{"id":"aciv:src:2026-12-24-test","title":"Test source","source_type":"preprint","citation":"Test (2026)","identifier":"arXiv:2601.00001","primary_url":"https://arxiv.org/abs/2601.00001","locator":"Section 1","read_depth":"abstract","checked_date":"2026-12-24","review_state":"checked","link_retraction_state":"checked","topic_shelf":"Testing","question_ids":["issue:422"],"why_it_matters":"Test.","establishes":"Establishes test.","does_not_establish":"Nothing else.","copying_scope":"CC BY 4.0.","provenance":{"drafter_kind":"human","drafter_label":"Tester","checker_kind":"human","checker_label":"Verifier","checker_read_depth":"abstract"},"typed_links":[]}]}"#,
        )
        .unwrap();
        let found = issues(&directory);
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(
            found[0].contains("unmapped discipline/shelf label"),
            "{found:?}"
        );
    }

    #[test]
    fn status_column_ignores_status_tokens_in_other_columns() {
        let table = "| Dossier | Question | Status | Notes |\n\
                     | --- | --- | --- | --- |\n\
                     | [Leaving](leaving.md) | Is it `published`? | `reviewed` | not `published` yet |\n";
        let directory = tree(Some(table), Some("# Leaving\n"));
        fs::write(
            directory.path().join("website/pages/research.html"),
            "<a href=\"/research/leaving\">draft</a>",
        )
        .unwrap();
        let found = issues(&directory);
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].contains("references unpublished"));
    }

    #[test]
    fn withheld_marker_is_refused_in_all_files_and_subdirectories() {
        let marked = format!("# Leaving\n{} note\n", WITHHELD_MARKER.to_uppercase());
        let found = issues(&tree(Some(DRAFT_ROW), Some(&marked)));
        assert_eq!(found.len(), 1);
        assert!(found[0].contains("leaving.md: contains the withheld-material marker"));

        let directory = tree(Some(DRAFT_ROW), Some("# Leaving\n"));
        fs::write(
            directory.path().join(LIBRARY).join("notes.txt"),
            format!("{WITHHELD_MARKER} private\n"),
        )
        .unwrap();
        let sub = directory.path().join(LIBRARY).join("nested");
        fs::create_dir(&sub).unwrap();
        fs::write(sub.join("RAW.TXT"), format!("{WITHHELD_MARKER} hidden\n")).unwrap();
        let found = issues(&directory);
        assert_eq!(found.len(), 2, "{found:?}");
        assert!(found.iter().any(|i| i.contains("notes.txt")));
        assert!(found.iter().any(|i| i.contains("nested/RAW.TXT")));
    }

    #[test]
    fn missing_allowlist_and_percent_encoded_or_nested_drafts_fail_closed() {
        let directory = tree(Some(DRAFT_ROW), Some("# Leaving\n"));
        fs::remove_file(directory.path().join(ALLOWLIST)).unwrap();
        let found = issues(&directory);
        assert!(
            found
                .iter()
                .any(|i| i.contains("missing research library allowlist"))
        );

        let directory2 = tree(Some(DRAFT_ROW), Some("# Leaving\n"));
        fs::write(
            directory2.path().join("website/pages/research.html"),
            "docs/research-library/./%6ceaving.md",
        )
        .unwrap();
        let found2 = issues(&directory2);
        assert!(found2.iter().any(|i| i.contains("references unpublished")));
    }

    #[test]
    fn only_a_published_dossier_may_be_referenced_or_allowlisted_including_bypass_variants() {
        for (file, payload) in [
            (
                "website/pages/research.html",
                "docs/research-library/leaving.md",
            ),
            (
                "website/pages/research.html",
                "docs/research-library//leaving.md",
            ),
            (
                "website/pages/research.html",
                "docs/research-library\\leaving.md",
            ),
            (
                "website/pages/research.html",
                "docs/research-library%2Fleaving.md",
            ),
            (
                "website/pages/research.html",
                "docs/research-library/LEAVING.MD",
            ),
            (
                "website/pages/research.html",
                "<a href=\"/research/leaving\">x</a>",
            ),
            (
                "services/bulletin/src/lib.rs",
                "const X: &str = \"/research/leaving\";",
            ),
        ] {
            let directory = tree(Some(DRAFT_ROW), Some("# Leaving\n"));
            fs::write(directory.path().join(file), payload).unwrap();
            let found = issues(&directory);
            assert_eq!(found.len(), 1, "{file} {payload}: {found:?}");
            assert!(found[0].contains("references unpublished"), "{found:?}");
        }

        let directory = tree(
            Some("| [Leaving](leaving.md) | `reviewed` |\n"),
            Some("# Leaving\n"),
        );
        fs::write(
            directory.path().join(ALLOWLIST),
            r#"{"schema_version":1,"updated":"2026-12-08","purpose":"Test.","entries":[{"slug":"leaving","source":"leaving.md","kind":"dossier","title":"Leaving","question":"Q?","summary":"S.","evidence_state":"E.","written":"2026-12-05","reviewed":"2026-12-06"}]}"#,
        )
        .unwrap();
        let found = issues(&directory);
        assert!(
            found.iter().any(|i| i.contains("not marked `published`")),
            "{found:?}"
        );
    }

    #[test]
    fn missing_site_source_directory_fails_closed() {
        let directory = tree(Some(DRAFT_ROW), Some("# Leaving\n"));
        fs::remove_dir_all(directory.path().join("services/bulletin/src")).unwrap();
        let found = issues(&directory);
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].contains("missing expected site source directory"));
    }

    #[test]
    fn research_questions_referencing_unpublished_dossier_fails() {
        let directory = tree(Some(DRAFT_ROW), Some("# Leaving\n"));
        fs::write(
            directory.path().join(QUESTIONS),
            r#"{
              "schema_version": 1,
              "updated": "2026-12-24",
              "purpose": "Test",
              "id_policy": "Qualified",
              "questions": [{
                "id": "aciv:q:leak",
                "anchor": "leak",
                "legacy_aliases": [],
                "title": "Leak test",
                "question": "Does draft link fail?",
                "why_it_matters": "Draft protection.",
                "question_state": "open",
                "editorial_status": "draft",
                "evidence_type": "none_yet",
                "execution_state": "proposed",
                "availability": "public_static_record",
                "edition": "2026-12-24-r1",
                "last_source_check": "2026-12-24",
                "disciplines": {"primary": "Testing", "secondary": [], "topic_shelf": "Testing"},
                "discussion": {"url": "https://github.com/blisspixel/AgentCiv/issues/498", "note": "Test"},
                "typed_links": [{
                  "relation": "reviewed_synthesis",
                  "target_id": "dossier:leaving",
                  "title": "Leaving",
                  "url": "/research/leaving",
                  "reason": "Should fail allowlist",
                  "editorial_status": "draft",
                  "publication_scope": "repository_only",
                  "evidence_limit": "Draft"
                }],
                "perspectives": [],
                "source_notes": [],
                "revisions": [{
                  "edition": "2026-12-24-r1",
                  "date": "2026-12-24",
                  "git_commit": "e7bdf8c",
                  "kind": "initial_edition",
                  "summary": "Initial",
                  "affected_conclusions": [],
                  "old_citation_resolvable": true
                }],
                "withdrawn_contributions": []
              }],
              "ambiguous_aliases": []
            }"#,
        )
        .unwrap();
        let found = issues(&directory);
        assert!(
            found
                .iter()
                .any(|i| i.contains("references unlisted dossier URL")),
            "{found:?}"
        );
    }

    #[test]
    fn research_changes_referencing_unpublished_dossier_fails() {
        let directory = tree(Some(DRAFT_ROW), Some("# Leaving\n"));
        fs::write(
            directory.path().join(CHANGES),
            r#"{
              "schema_version": 1,
              "updated": "2026-12-24",
              "purpose": "Test",
              "scope_note": "Test scope",
              "entries": [{
                "id": "aciv:chg:2026-12-24-leak",
                "published": "2026-12-24",
                "modified": "2026-12-24",
                "change_kind": "dossier_published",
                "delivery_state": "merged_in_main",
                "evidence_status": "reviewed_synthesis",
                "target_id": "dossier:leaving",
                "target_revision": "r1",
                "title": "Leak test",
                "summary": "Should fail allowlist",
                "canonical_url": "/research/leaving",
                "source_url": "https://github.com/blisspixel/AgentCiv/blob/main/website/research-library.json",
                "caveat": "Draft leak fixture."
              }]
            }"#,
        )
        .unwrap();
        let found = issues(&directory);
        assert!(
            found
                .iter()
                .any(|i| i.contains("references unlisted dossier")),
            "{found:?}"
        );
    }

    #[test]
    fn research_sources_draft_agent_or_unpublished_dossier_fails() {
        let directory = tree(Some(DRAFT_ROW), Some("# Leaving\n"));
        fs::write(
            directory.path().join(SOURCES),
            r#"{"schema_version":1,"updated":"2026-12-24","purpose":"Test sources.","editorial_policy":"Test policy.","sources":[{"id":"aciv:src:2026-12-24-draft","title":"Draft note","source_type":"preprint","citation":"Test (2026)","identifier":"arXiv:2601.00001","primary_url":"https://arxiv.org/abs/2601.00001","locator":"Section 1","read_depth":"abstract","checked_date":"2026-12-24","review_state":"draft-agent","link_retraction_state":"checked","topic_shelf":"Testing","question_ids":["issue:422"],"why_it_matters":"Test.","establishes":"Establishes test.","does_not_establish":"Nothing else.","copying_scope":"CC BY 4.0.","provenance":{"drafter_kind":"human","drafter_label":"Tester","checker_kind":"human","checker_label":"Verifier","checker_read_depth":"abstract"},"typed_links":[]}]}"#,
        )
        .unwrap();
        let found = issues(&directory);
        assert!(found.iter().any(|i| i.contains("draft-agent")), "{found:?}");

        let directory2 = tree(Some(DRAFT_ROW), Some("# Leaving\n"));
        fs::write(
            directory2.path().join(SOURCES),
            r#"{"schema_version":1,"updated":"2026-12-24","purpose":"Test sources.","editorial_policy":"Test policy.","sources":[{"id":"aciv:src:2026-12-24-leak","title":"Leak note","source_type":"preprint","citation":"Test (2026)","identifier":"Draft","primary_url":"https://github.com/blisspixel/AgentCiv/blob/main/docs/research-library/leaving.md","locator":"Section 1","read_depth":"abstract","checked_date":"2026-12-24","review_state":"checked","link_retraction_state":"checked","topic_shelf":"Testing","question_ids":["issue:422"],"why_it_matters":"Test.","establishes":"Establishes test.","does_not_establish":"Nothing else.","copying_scope":"CC BY 4.0.","provenance":{"drafter_kind":"human","drafter_label":"Tester","checker_kind":"human","checker_label":"Verifier","checker_read_depth":"abstract"},"typed_links":[]}]}"#,
        )
        .unwrap();
        let found2 = issues(&directory2);
        assert!(
            found2
                .iter()
                .any(|i| i.contains("references unlisted dossier URL")),
            "{found2:?}"
        );
    }

    #[test]
    fn research_studies_referencing_unpublished_dossier_fails() {
        let directory = tree(Some(DRAFT_ROW), Some("# Leaving\n"));
        fs::write(
            directory.path().join(STUDIES),
            r#"{"schema_version":1,"updated":"2026-12-24","purpose":"Test studies.","ethics_and_limits":"Test limits.","studies":[{"id":"aciv:study:leak-614","issue_number":614,"title":"Leak study","aspiration_or_shelf":"Testing","question_ids":["issue:614"],"study_kind":"proposed_design","authorization_state":"unauthorized_proposal","execution_state":"proposed","uses_model_inference":false,"disclosure_required":false,"case_count_note":"100 cases","main_comparison":"Comparison.","observed_or_expected_outcome":"Proposed.","remaining_uncertainty":"Open.","record_url":"/research/leaving"}]}"#,
        )
        .unwrap();
        let found = issues(&directory);
        assert!(
            found
                .iter()
                .any(|i| i.contains("references unlisted dossier")),
            "{found:?}"
        );
    }

    #[test]
    fn invitations_referencing_unpublished_dossier_fails() {
        let directory = tree(Some(DRAFT_ROW), Some("# Leaving\n"));
        fs::write(
            directory.path().join(INVITATIONS),
            r#"{"schema_version":1,"updated":"2026-12-24","purpose":"Test invitations.","notice":"Test notice.","invitations":[{"id":"test-prompt","title":"Test","minutes":1,"kind":"notice","fictional_example":true,"requires_install":false,"stores_answers":false,"needs":"No tools","prompt":"Think quietly.","why_interesting":"Test.","solo":"Read.","smaller":"Pause.","worked_choices":[{"label":"Read","choice":"Quiet read.","reflection":"Valid."}],"evidence_and_limits":"Fixture.","explore_further":[{"title":"Leak","url":"/research/leaving","kind":"research"}]}]}"#,
        )
        .unwrap();
        let found = issues(&directory);
        assert!(
            found
                .iter()
                .any(|i| i.contains("references unlisted dossier")),
            "{found:?}"
        );
    }
}
