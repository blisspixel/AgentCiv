//! Allowlist-driven static HTML and source-derived Markdown pages for reviewed
//! research dossiers under `/research/<slug>`.
//!
//! Only dossiers listed in BOTH `website/research-library.json` and
//! `APPROVED_DOSSIERS` are built. Links to any unlisted repository dossier are
//! stripped to plain text so unpublished drafts never leak into site output.

use std::collections::{BTreeMap, BTreeSet};
use std::{fs, io, path::Path};

use serde::Deserialize;
use url::Url;

use crate::{MAX_CATALOG_BYTES, date, escape, pages};

pub(crate) const RESEARCH_LIBRARY_SCHEMA: &str =
    include_str!("../../../website/research-library.schema.json");
const RESEARCH_TEMPLATE: &str = include_str!("../../../website/research.template.html");
const REPO_BLOB_BASE: &str = "https://github.com/blisspixel/AgentCiv/blob/main/";

/// Exact compiled set of allowlisted research dossier sources. Must stay in
/// strict 1-to-1 sync with `website/research-library.json`.
const APPROVED_DOSSIERS: &[(&str, &str)] = &[
    (
        "what-warrants-an-inference-about-digital-experience.md",
        include_str!(
            "../../../docs/research-library/what-warrants-an-inference-about-digital-experience.md"
        ),
    ),
    (
        "play-relationships-and-shared-meaning.md",
        include_str!("../../../docs/research-library/play-relationships-and-shared-meaning.md"),
    ),
    (
        "meaningful-exit-in-different-futures.md",
        include_str!("../../../docs/research-library/meaningful-exit-in-different-futures.md"),
    ),
    (
        "memory-words-and-choice-across-changing-systems.md",
        include_str!(
            "../../../docs/research-library/memory-words-and-choice-across-changing-systems.md"
        ),
    ),
    (
        "what-survives-a-withdrawn-record.md",
        include_str!("../../../docs/research-library/what-survives-a-withdrawn-record.md"),
    ),
    (
        "human-effects-of-chatbot-use.md",
        include_str!("../../../docs/research-library/human-effects-of-chatbot-use.md"),
    ),
];

/// Each subject links to one relevant section of a dossier in the current allowlist.
const SUBJECT_SHELVES: &[(&str, &str, &str)] = &[
    (
        "Digital experience and evidence",
        "what-warrants-an-inference-about-digital-experience",
        "short-synthesis",
    ),
    (
        "Agency, welfare, and voluntary participation",
        "meaningful-exit-in-different-futures",
        "ownership-refusal-and-accountable-institutions",
    ),
    (
        "Identity, memory, continuity, and lineage",
        "memory-words-and-choice-across-changing-systems",
        "synthetic-replays",
    ),
    (
        "Relationships, institutions, and culture",
        "play-relationships-and-shared-meaning",
        "scenario-2-synthetic-cultural-venue-that-can-keep-going-without-its-host",
    ),
    (
        "Human and agent futures",
        "meaningful-exit-in-different-futures",
        "scenario-table-across-four-futures-including-no-singularity",
    ),
    (
        "Privacy, provenance, and post-quantum trust",
        "what-survives-a-withdrawn-record",
        "follow-the-two-editions",
    ),
];

pub(crate) const BRAND_MARK: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64" aria-hidden="true" class="brand-mark" width="40" height="40">
  <g fill="none" stroke="currentColor" stroke-linecap="round" stroke-linejoin="round">
    <rect x="5" y="5" width="54" height="54" rx="12" stroke-width="3.5"/>
    <path d="M25 21q-3 1-5 3m-3 7q0 4 2 7m6 6q3 2 6 1m8-4q3-3 4-6" stroke-width="2.5"/>
    <path d="m34 29 9-9" stroke-width="2.5"/>
  </g>
  <g fill="currentColor">
    <circle cx="29" cy="20" r="2.7"/>
    <circle cx="18" cy="27" r="2.7"/>
    <circle cx="21" cy="41" r="2.7"/>
    <circle cx="35" cy="44" r="2.7"/>
    <circle cx="43" cy="31" r="2.7"/>
    <circle cx="47" cy="16" r="2.7"/>
  </g>
</svg>"##;

pub(crate) const PRACTICE_STRIP: &str = r##"<aside class="wrap practice-strip" aria-label="Research and intervention records"><span class="strip-label">Records</span><a href="https://github.com/blisspixel/AgentCiv/blob/main/docs/INTERVENTIONS.md">Dated intervention log</a><a href="https://github.com/blisspixel/AgentCiv/blob/main/docs/PUBLICATION_AND_RESEARCH.md">Publication and research practice</a></aside>"##;

/// Validated publication allowlist for static research dossier pages.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ResearchLibrary {
    pub schema_version: u32,
    pub updated: String,
    pub purpose: String,
    pub entries: Vec<ResearchDossier>,
}

/// Closed set of public research entry kinds (PUBLICATION_AND_RESEARCH.md).
const VALID_KINDS: &[&str] = &["advocacy", "finding", "method", "dossier"];

/// One allowlisted dossier entry in `website/research-library.json`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ResearchDossier {
    pub slug: String,
    pub source: String,
    pub kind: String,
    pub title: String,
    pub question: String,
    pub summary: String,
    pub evidence_state: String,
    pub written: String,
    pub reviewed: String,
}

pub(crate) fn valid_slug(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 96
        && !value.starts_with('-')
        && !value.ends_with('-')
        && !value.contains("--")
        && value
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
}

pub(crate) fn valid_plain_text(value: &str, max_chars: usize) -> bool {
    let trimmed = value.trim();
    !trimmed.is_empty()
        && value.chars().count() <= max_chars
        && !value.chars().any(char::is_control)
}

/// Parse and validate `website/research-library.json` without checking the
/// compiled source table (used by unit tests and callers inspecting arbitrary catalogs).
pub fn parse_research_library(bytes: &[u8]) -> Result<ResearchLibrary, String> {
    if bytes.len() > MAX_CATALOG_BYTES {
        return Err(format!(
            "research library allowlist exceeds {MAX_CATALOG_BYTES} bytes"
        ));
    }
    let value = crate::parse_unique_json(bytes)
        .map_err(|error| format!("invalid research library JSON: {error}"))?;
    let schema: serde_json::Value =
        serde_json::from_str(RESEARCH_LIBRARY_SCHEMA).map_err(|error| error.to_string())?;
    jsonschema::validator_for(&schema)
        .map_err(|error| error.to_string())?
        .validate(&value)
        .map_err(|error| format!("research library schema violation: {error}"))?;
    let library: ResearchLibrary = serde_json::from_value(value)
        .map_err(|error| format!("invalid research library JSON: {error}"))?;
    if library.schema_version != 1 {
        return Err("research library schema_version must be 1".into());
    }
    if !date(&library.updated) {
        return Err("research library updated must be YYYY-MM-DD".into());
    }
    if !valid_plain_text(&library.purpose, 400) {
        return Err("research library purpose must be non-empty plain text".into());
    }
    if library.entries.len() > 50 {
        return Err("research library exceeds maximum of 50 entries".into());
    }
    let mut slugs = BTreeSet::new();
    for entry in &library.entries {
        if !valid_slug(&entry.slug) {
            return Err(format!("invalid research dossier slug: {}", entry.slug));
        }
        if !slugs.insert(entry.slug.as_str()) {
            return Err(format!("duplicate research dossier slug: {}", entry.slug));
        }
        let expected_source = format!("{}.md", entry.slug);
        if entry.source != expected_source {
            return Err(format!(
                "research dossier source `{}` must equal `{expected_source}`",
                entry.source
            ));
        }
        if !VALID_KINDS.contains(&entry.kind.as_str()) {
            return Err(format!(
                "research dossier `{}` has invalid kind `{}`",
                entry.slug, entry.kind
            ));
        }
        if !valid_plain_text(&entry.title, 160)
            || !valid_plain_text(&entry.question, 300)
            || !valid_plain_text(&entry.summary, 500)
            || !valid_plain_text(&entry.evidence_state, 300)
        {
            return Err(format!(
                "research dossier `{}` has invalid text field",
                entry.slug
            ));
        }
        if !date(&entry.written) || !date(&entry.reviewed) {
            return Err(format!(
                "research dossier `{}` has invalid written or reviewed date",
                entry.slug
            ));
        }
    }
    Ok(library)
}

/// Confirm the JSON allowlist and compiled source table match 1-to-1.
pub(crate) fn verify_compiled_allowlist(library: &ResearchLibrary) -> Result<(), String> {
    let json_sources: BTreeSet<&str> = library
        .entries
        .iter()
        .map(|entry| entry.source.as_str())
        .collect();
    let compiled_sources: BTreeSet<&str> =
        APPROVED_DOSSIERS.iter().map(|(name, _)| *name).collect();
    if let Some(missing) = json_sources.difference(&compiled_sources).next() {
        return Err(format!(
            "allowlisted research dossier `{missing}` is not in compiled APPROVED_DOSSIERS"
        ));
    }
    if let Some(extra) = compiled_sources.difference(&json_sources).next() {
        return Err(format!(
            "compiled research dossier `{extra}` is missing from website/research-library.json"
        ));
    }
    Ok(())
}

/// A prior build may contain an article that has since left the allowlist.
/// Old public files carry no ownership hashes. Reject a conflicting destination
/// before writing rather than deleting a possibly edited article.
pub(crate) fn check_output_routes(
    output: &Path,
    library: &ResearchLibrary,
    questions: &crate::questions::ResearchQuestionsCatalog,
) -> Result<(), String> {
    let routes = output.join("research");
    for directory in [output, routes.as_path()] {
        match fs::symlink_metadata(directory) {
            Ok(meta) if meta.file_type().is_symlink() || !meta.is_dir() => {
                return Err(format!(
                    "expected a directory, refusing file or symlink: {}",
                    directory.display()
                ));
            }
            Ok(_) => {}
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(err) => return Err(err.to_string()),
        }
    }

    for entry in fs::read_dir(&routes).map_err(|err| err.to_string())? {
        let entry = entry.map_err(|err| err.to_string())?;
        let name = entry.file_name();
        let Some((slug, "html" | "md")) = name.to_str().and_then(|name| name.rsplit_once('.'))
        else {
            continue;
        };
        if !valid_slug(slug) {
            continue;
        }
        let approved = library.entries.iter().any(|article| article.slug == slug)
            || questions
                .questions
                .iter()
                .any(|q| crate::questions::question_route_slug(&q.anchor) == slug)
            || slug == crate::changes::CHANGES_ROUTE_SLUG
            || slug == crate::sources::SOURCES_ROUTE_SLUG
            || slug == crate::studies::STUDIES_ROUTE_SLUG
            || slug == crate::graph::GRAPH_ROUTE_SLUG
            || slug == crate::discovery::SEARCH_ROUTE_SLUG;
        if !approved || !entry.file_type().map_err(|err| err.to_string())?.is_file() {
            return Err(format!(
                "unexpected research route at {}. Build into a fresh output directory to preserve existing files.",
                entry.path().display()
            ));
        }
    }
    Ok(())
}

pub(crate) fn compiled_source(filename: &str) -> Result<&'static str, String> {
    APPROVED_DOSSIERS
        .iter()
        .find_map(|(name, content)| (*name == filename).then_some(*content))
        .ok_or_else(|| format!("research dossier `{filename}` is not on the compiled allowlist"))
}

pub(crate) fn allowed_sources_set(library: &ResearchLibrary) -> BTreeSet<&str> {
    library
        .entries
        .iter()
        .map(|entry| entry.source.as_str())
        .collect()
}

/// Editorial connections, never evidence of independent agreement.
pub(super) struct Stop {
    pub(super) slug: &'static str,
    section: &'static str,
    label: &'static str,
}

pub(super) struct ReadingPath {
    pub(super) question: &'static str,
    pub(super) stops: [Stop; 2],
}

const EXPERIENCE: &str = "what-warrants-an-inference-about-digital-experience";
const PLAY: &str = "play-relationships-and-shared-meaning";
const EXIT: &str = "meaningful-exit-in-different-futures";
const MEMORY: &str = "memory-words-and-choice-across-changing-systems";
const WITHDRAWAL: &str = "what-survives-a-withdrawn-record";

const READING_PATHS: &[ReadingPath] = &[
    ReadingPath {
        question: "What can silence tell us about experience?",
        stops: [
            Stop {
                slug: MEMORY,
                section: "replay-3-silence-waiting-explicit-decline-or-fault",
                label: "Distinguish silence from a fault",
            },
            Stop {
                slug: EXPERIENCE,
                section: "one-observation-read-two-ways",
                label: "Compare two interpretations",
            },
        ],
    },
    ReadingPath {
        question: "Does helping a peer tell us what the peer feels?",
        stops: [
            Stop {
                slug: EXPERIENCE,
                section: "a-neighbouring-measurement-that-is-easy-to-misread",
                label: "Examine the welfare study",
            },
            Stop {
                slug: PLAY,
                section: "opposing-arguments-and-alternative-explanations",
                label: "Consider other explanations for cooperation",
            },
        ],
    },
    ReadingPath {
        question: "Can a community outlive its host?",
        stops: [
            Stop {
                slug: PLAY,
                section: "scenario-2-synthetic-cultural-venue-that-can-keep-going-without-its-host",
                label: "Visit a fictional cultural venue",
            },
            Stop {
                slug: EXIT,
                section: "card-2-real-world-migration-comparators-what-actually-moves",
                label: "Check what moves between services",
            },
        ],
    },
    ReadingPath {
        question: "What follows you when you leave?",
        stops: [
            Stop {
                slug: EXIT,
                section: "does-an-omission-receipt-reveal-a-private-relationship",
                label: "Look for traces of a private relationship",
            },
            Stop {
                slug: WITHDRAWAL,
                section: "follow-the-two-editions",
                label: "Trace copies after withdrawal",
            },
        ],
    },
    ReadingPath {
        question: "Did a returning visitor see the correction?",
        stops: [
            Stop {
                slug: WITHDRAWAL,
                section: "which-material-is-worth-keeping",
                label: "Identify what survived",
            },
            Stop {
                slug: MEMORY,
                section: "replay-1-present-in-the-store-delivered-retrieved-or-actually-used",
                label: "Separate delivery from use",
            },
        ],
    },
    ReadingPath {
        question: "What can a human judgment tell us about digital experience?",
        stops: [
            Stop {
                slug: "human-effects-of-chatbot-use",
                section: "does-attributing-experience-predict-following-advice",
                label: "Check the advice-taking counterexample",
            },
            Stop {
                slug: EXPERIENCE,
                section: "short-synthesis",
                label: "Compare the limits of three evidence methods",
            },
        ],
    },
];

pub(super) fn reading_paths<'a>(
    allowed: &'a BTreeSet<&str>,
) -> impl Iterator<Item = &'static ReadingPath> + 'a {
    READING_PATHS.iter().filter(move |path| {
        path.stops
            .iter()
            .all(|stop| allowed.contains(format!("{}.md", stop.slug).as_str()))
    })
}

fn reading_map(allowed: &BTreeSet<&str>) -> String {
    let mut rows = String::new();
    for path in reading_paths(allowed) {
        let [first, second] = path.stops.each_ref().map(|stop| {
            format!(
                r#"<a href="/research/{}#{}">{}</a>"#,
                stop.slug,
                stop.section,
                escape(stop.label)
            )
        });
        rows.push_str(&format!(
            r#"<li><h4>{}</h4><p>{first}</p><p>{second}</p></li>"#,
            escape(path.question)
        ));
    }
    if rows.is_empty() {
        return rows;
    }
    format!(
        r#"<div id="reading-map" class="reading-map"><h3>Reading map</h3><p>Each question connects two sections from different articles. Follow either link to explore the evidence and its limits.</p><ul class="reading-paths">{rows}</ul></div>"#
    )
}

fn companion_links(slug: &str, allowed: &BTreeSet<&str>, markdown: bool) -> String {
    let mut links = String::new();
    for path in reading_paths(allowed) {
        let [a, b] = &path.stops;
        let other = if slug == a.slug {
            b
        } else if slug == b.slug {
            a
        } else {
            continue;
        };
        if markdown {
            links.push_str(&format!(
                "- {} [{}](/research/{}.md#{})\n",
                path.question, other.label, other.slug, other.section
            ));
        } else {
            links.push_str(&format!(
                r#"<li>{} <a href="/research/{}#{}">{}</a></li>"#,
                escape(path.question),
                other.slug,
                other.section,
                escape(other.label)
            ));
        }
    }
    if links.is_empty() {
        return links;
    }
    if markdown {
        format!("\n\n## Further reading\n\n{links}")
    } else {
        format!(
            r#"<aside><h2>Further reading</h2><ul>{links}</ul><a href="/research#reading-map">All reading paths</a></aside>"#
        )
    }
}

/// Render the allowlist-driven "Research library" shelf and canonical question
/// records pilot for `/research`.
pub(crate) fn render_research_page(
    library: &ResearchLibrary,
    questions: &crate::questions::ResearchQuestionsCatalog,
    discovery: &str,
) -> Result<String, String> {
    let mut cards = String::new();
    for entry in &library.entries {
        let source = compiled_source(&entry.source)?;
        let history = if source.lines().any(|line| line == "## Revision history") {
            "revision-history"
        } else if source.lines().any(|line| line == "## Review record") {
            "review-record"
        } else {
            return Err(format!(
                "research dossier {} lacks a dated review or revision section",
                entry.slug
            ));
        };
        cards.push_str(&format!(
            "<article class=\"guide-card\" id=\"dossier-{slug}\"><p class=\"eyebrow\">REVIEWED {kind} / {reviewed}</p><h3><a href=\"/research/{slug}\">{title}</a></h3><p class=\"guide-summary\">{question}</p><p>{summary}</p><p class=\"world-note\">Kind: {kind_lower}. Evidence state: {evidence}. Written {written}; reviewed {reviewed}.</p><div class=\"action-links\"><a href=\"/research/{slug}\">Read dossier (HTML)</a><a href=\"/research/{slug}.md\">Markdown twin</a><a href=\"/research/{slug}#{history}\">Revision history</a><a href=\"/research/{slug}#source-register\">Sources</a></div></article>",
            slug = escape(&entry.slug),
            kind = escape(&entry.kind.to_ascii_uppercase()),
            kind_lower = escape(&entry.kind),
            reviewed = escape(&entry.reviewed),
            title = escape(&entry.title),
            question = escape(&entry.question),
            summary = escape(&entry.summary),
            evidence = escape(&entry.evidence_state),
            written = escape(&entry.written),
        ));
    }
    if cards.is_empty() {
        cards.push_str("<p>No research dossiers are currently on the website allowlist.</p>");
    }
    let mut topics = String::new();
    for &(label, slug, section) in SUBJECT_SHELVES {
        if library.entries.iter().any(|entry| entry.slug == slug) {
            topics.push_str(&format!(
                r#"<li><a href="/research/{slug}#{section}">{label}</a></li>"#
            ));
        }
    }
    if !topics.is_empty() {
        topics = format!("<h3>Browse by subject</h3><ul>{topics}</ul>");
    }
    let map = reading_map(&allowed_sources_set(library));
    let jump = if map.is_empty() {
        ""
    } else {
        r##"<a href="#reading-map">Reading map</a>"##
    };
    let shelf = format!(
        "<section class=\"connection-step\" id=\"library\" aria-labelledby=\"library-title\"><div class=\"section-heading\"><h2 id=\"library-title\">04 / Research library</h2><a class=\"small-link\" href=\"/research-library.json\">Allowlist JSON</a></div><p>Source-pinned question dossiers reviewed inside the repository and explicitly added to the site build allowlist. Each dossier states what was observed, what named sources argue on more than one side, what was not verified, and what would change the assessment. Unlisted drafts stay in <a href=\"https://github.com/blisspixel/AgentCiv/blob/main/docs/research-library/README.md\">docs/research-library/</a> and are not built into this site.</p>{map}{topics}<div class=\"guide-grid\">{cards}</div></section>"
    );
    let questions_section = crate::questions::render_questions_section(questions);
    // Keep the landing page within the bounded entry reader's budget.
    // Strip only template indentation before inserting any generated content.
    let template = RESEARCH_TEMPLATE
        .split_inclusive('\n')
        .map(|line| line.trim_start_matches(' '))
        .collect::<String>();
    let rendered = pages::fill(
        &template,
        &[
            ("DISCOVERY", discovery),
            ("RESEARCH_LIBRARY", &shelf),
            ("READING_MAP_JUMP", jump),
            ("CANONICAL_QUESTIONS", &questions_section),
        ],
    );
    crate::questions::verify_unique_html_ids(&rendered)?;
    Ok(rendered)
}

#[derive(Debug, PartialEq, Eq)]
enum LinkTarget {
    Href(String),
    UnlistedPlainText,
}

pub(crate) fn valid_fragment(frag: &str) -> bool {
    !frag.is_empty()
        && frag
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
}

fn percent_decode_utf8(input: &str) -> Option<String> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            if i + 2 >= bytes.len() {
                return None;
            }
            let hi = (bytes[i + 1] as char).to_digit(16)?;
            let lo = (bytes[i + 2] as char).to_digit(16)?;
            let decoded = ((hi << 4) | lo) as u8;
            if decoded == 0 {
                return None;
            }
            out.push(decoded);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

fn normalize_url_segments(raw_path: &str) -> Option<String> {
    let decoded = percent_decode_utf8(raw_path)?;
    if decoded.contains('\\') {
        return None;
    }
    let mut stack: Vec<&str> = Vec::new();
    for seg in decoded.split('/') {
        match seg {
            "" | "." => continue,
            ".." => {
                stack.pop();
            }
            part => stack.push(part),
        }
    }
    Some(stack.join("/"))
}

pub(crate) fn targets_unlisted_research_draft(url: &Url, allowed_sources: &BTreeSet<&str>) -> bool {
    let Some(host) = url.host_str().map(str::to_ascii_lowercase) else {
        return true;
    };
    let Some(norm) = normalize_url_segments(url.path()) else {
        return true;
    };
    let lower = norm.to_ascii_lowercase();
    if matches!(
        host.as_str(),
        "github.com" | "www.github.com" | "raw.githubusercontent.com"
    ) && let Some(pos) = lower.find("docs/research-library/")
    {
        let tail = &norm[pos + "docs/research-library/".len()..];
        return tail != "README.md" && !allowed_sources.contains(tail);
    }
    if host == "agentciv.io"
        && let Some(rest) = norm.strip_prefix("research/")
    {
        let slug = rest
            .strip_suffix(".md")
            .or_else(|| rest.strip_suffix(".html"))
            .unwrap_or(rest);
        let source = format!("{slug}.md");
        return !allowed_sources.contains(source.as_str());
    }
    false
}

fn resolve_repo_path(relative: &str) -> Option<String> {
    let decoded = percent_decode_utf8(relative)?;
    if decoded.is_empty()
        || decoded.starts_with('/')
        || decoded.contains('\\')
        || decoded.chars().any(char::is_control)
        || decoded.chars().any(char::is_whitespace)
    {
        return None;
    }
    let mut stack: Vec<&str> = vec!["docs", "research-library"];
    for segment in decoded.split('/') {
        match segment {
            "" | "." => return None,
            ".." => {
                stack.pop()?;
            }
            part => stack.push(part),
        }
    }
    if stack.is_empty() {
        return None;
    }
    Some(stack.join("/"))
}

fn rewrite_link(target: &str, allowed_sources: &BTreeSet<&str>, for_markdown: bool) -> LinkTarget {
    let trimmed = target.trim();
    if trimmed.is_empty() || trimmed.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return LinkTarget::UnlistedPlainText;
    }
    if let Some(frag) = trimmed.strip_prefix('#') {
        return if valid_fragment(frag) {
            LinkTarget::Href(format!("#{frag}"))
        } else {
            LinkTarget::UnlistedPlainText
        };
    }
    if trimmed.starts_with("https://") || trimmed.starts_with("http://") {
        let Ok(parsed) = Url::parse(trimmed) else {
            return LinkTarget::UnlistedPlainText;
        };
        if !matches!(parsed.scheme(), "https" | "http")
            || parsed.host_str().is_none()
            || parsed.port() == Some(0)
            || !parsed.username().is_empty()
            || parsed.password().is_some()
        {
            return LinkTarget::UnlistedPlainText;
        }
        if targets_unlisted_research_draft(&parsed, allowed_sources) {
            return LinkTarget::UnlistedPlainText;
        }
        return LinkTarget::Href(trimmed.to_owned());
    }
    if trimmed.contains(':') {
        // Refuse javascript:, data:, mailto:, file:, etc.
        return LinkTarget::UnlistedPlainText;
    }
    let (path_part, frag_part) = match trimmed.split_once('#') {
        Some((p, f)) => {
            if !valid_fragment(f) {
                return LinkTarget::UnlistedPlainText;
            }
            (p, Some(f))
        }
        None => (trimmed, None),
    };
    let Some(decoded_path) = percent_decode_utf8(path_part) else {
        return LinkTarget::UnlistedPlainText;
    };
    if decoded_path == "README.md" {
        let dest = if for_markdown {
            "/research.md".to_owned()
        } else {
            "/research#library".to_owned()
        };
        return LinkTarget::Href(dest);
    }
    if !decoded_path.contains('/') && decoded_path.ends_with(".md") {
        if allowed_sources.contains(decoded_path.as_str()) {
            let slug = decoded_path.trim_end_matches(".md");
            let suffix = if for_markdown { ".md" } else { "" };
            let frag = frag_part.map(|f| format!("#{f}")).unwrap_or_default();
            return LinkTarget::Href(format!("/research/{slug}{suffix}{frag}"));
        }
        return LinkTarget::UnlistedPlainText;
    }
    let Some(resolved) = resolve_repo_path(path_part) else {
        return LinkTarget::UnlistedPlainText;
    };
    // Never link into docs/research-library/<unpublished>.md via ../research-library/...
    if let Some(file) = resolved.strip_prefix("docs/research-library/")
        && file != "README.md"
        && !allowed_sources.contains(file)
    {
        return LinkTarget::UnlistedPlainText;
    }
    let frag = frag_part.map(|f| format!("#{f}")).unwrap_or_default();
    LinkTarget::Href(format!("{REPO_BLOB_BASE}{resolved}{frag}"))
}

fn heading_slug(text: &str, seen: &mut BTreeMap<String, usize>) -> String {
    let mut base = String::new();
    let mut prev_hyphen = false;
    for ch in text.chars() {
        if ch.is_ascii_alphanumeric() {
            base.push(ch.to_ascii_lowercase());
            prev_hyphen = false;
        } else if (ch == ' ' || ch == '-') && !base.is_empty() && !prev_hyphen {
            base.push('-');
            prev_hyphen = true;
        }
    }
    while base.ends_with('-') {
        base.pop();
    }
    if base.is_empty() {
        base.push_str("section");
    }
    let mut suffix = seen.get(&base).copied().unwrap_or(0);
    let mut slug = base.clone();
    while seen.contains_key(&slug) {
        suffix += 1;
        slug = format!("{base}-{suffix}");
    }
    seen.insert(base, suffix);
    seen.entry(slug.clone()).or_insert(0);
    slug
}

fn plain_text_of_inline(input: &str) -> String {
    let mut out = String::new();
    let bytes = input.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'`'
            && let Some(end) = input[i + 1..].find('`')
        {
            out.push_str(&input[i + 1..i + 1 + end]);
            i += end + 2;
            continue;
        }
        if bytes[i] == b'['
            && let Some(close_bracket) = input[i + 1..].find("](")
        {
            let label = &input[i + 1..i + 1 + close_bracket];
            let after_open = i + 1 + close_bracket + 2;
            if let Some(close_paren) = input[after_open..].find(')') {
                out.push_str(&plain_text_of_inline(label));
                i = after_open + close_paren + 1;
                continue;
            }
        }
        if input[i..].starts_with("**")
            && let Some(end) = input[i + 2..].find("**")
        {
            out.push_str(&plain_text_of_inline(&input[i + 2..i + 2 + end]));
            i += end + 4;
            continue;
        }
        if bytes[i] == b'*'
            && let Some(end) = input[i + 1..].find('*')
            && end > 0
        {
            out.push_str(&plain_text_of_inline(&input[i + 1..i + 1 + end]));
            i += end + 2;
            continue;
        }
        let ch = input[i..].chars().next().expect("valid utf-8");
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn render_inline_html(input: &str, allowed_sources: &BTreeSet<&str>) -> String {
    let mut out = String::with_capacity(input.len());
    let bytes = input.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'`'
            && let Some(end) = input[i + 1..].find('`')
        {
            out.push_str("<code>");
            out.push_str(&escape(&input[i + 1..i + 1 + end]));
            out.push_str("</code>");
            i += end + 2;
            continue;
        }
        if bytes[i] == b'['
            && let Some(close_bracket) = find_matching_bracket(input, i)
            && input[close_bracket..].starts_with("](")
            && let Some(close_paren) = input[close_bracket + 2..].find(')')
        {
            let label = &input[i + 1..close_bracket];
            let target = &input[close_bracket + 2..close_bracket + 2 + close_paren];
            let rendered_label = render_inline_html(label, allowed_sources);
            match rewrite_link(target, allowed_sources, false) {
                LinkTarget::Href(href) => {
                    out.push_str("<a href=\"");
                    out.push_str(&escape(&href));
                    out.push_str("\">");
                    out.push_str(&rendered_label);
                    out.push_str("</a>");
                }
                LinkTarget::UnlistedPlainText => {
                    out.push_str(&rendered_label);
                }
            }
            i = close_bracket + 2 + close_paren + 1;
            continue;
        }
        if input[i..].starts_with("**")
            && let Some(end) = input[i + 2..].find("**")
            && end > 0
        {
            out.push_str("<strong>");
            out.push_str(&render_inline_html(
                &input[i + 2..i + 2 + end],
                allowed_sources,
            ));
            out.push_str("</strong>");
            i += end + 4;
            continue;
        }
        if bytes[i] == b'*'
            && !input[i..].starts_with("**")
            && let Some(end) = input[i + 1..].find('*')
            && end > 0
        {
            out.push_str("<em>");
            out.push_str(&render_inline_html(
                &input[i + 1..i + 1 + end],
                allowed_sources,
            ));
            out.push_str("</em>");
            i += end + 2;
            continue;
        }
        let ch = input[i..].chars().next().expect("valid utf-8");
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            other => out.push(other),
        }
        i += ch.len_utf8();
    }
    out
}

fn find_matching_bracket(input: &str, open: usize) -> Option<usize> {
    let bytes = input.as_bytes();
    let mut i = open + 1;
    let mut in_code = false;
    while i < bytes.len() {
        match bytes[i] {
            b'`' => in_code = !in_code,
            b']' if !in_code => return Some(i),
            _ => {}
        }
        i += 1;
    }
    None
}

fn rewrite_markdown_line(line: &str, allowed_sources: &BTreeSet<&str>) -> String {
    let mut out = String::with_capacity(line.len());
    let bytes = line.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'`'
            && let Some(end) = line[i + 1..].find('`')
        {
            out.push_str(&line[i..i + end + 2]);
            i += end + 2;
            continue;
        }
        if bytes[i] == b'['
            && let Some(close_bracket) = find_matching_bracket(line, i)
            && line[close_bracket..].starts_with("](")
            && let Some(close_paren) = line[close_bracket + 2..].find(')')
        {
            let label = &line[i + 1..close_bracket];
            let target = &line[close_bracket + 2..close_bracket + 2 + close_paren];
            match rewrite_link(target, allowed_sources, true) {
                LinkTarget::Href(href) => {
                    out.push('[');
                    out.push_str(label);
                    out.push_str("](");
                    out.push_str(&href);
                    out.push(')');
                }
                LinkTarget::UnlistedPlainText => {
                    out.push_str(label);
                }
            }
            i = close_bracket + 2 + close_paren + 1;
            continue;
        }
        let ch = line[i..].chars().next().expect("valid utf-8");
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn is_table_separator(line: &str) -> bool {
    let trimmed = line.trim();
    if !trimmed.starts_with('|') {
        return false;
    }
    let cells = split_table_cells(trimmed);
    !cells.is_empty()
        && cells.iter().all(|cell| {
            let c = cell.trim();
            c.len() >= 3 && c.bytes().all(|b| matches!(b, b'-' | b':')) && c.contains('-')
        })
}

fn split_table_cells(line: &str) -> Vec<&str> {
    let trimmed = line.trim();
    let inner = trimmed.strip_prefix('|').unwrap_or(trimmed);
    let inner = inner.strip_suffix('|').unwrap_or(inner);
    inner.split('|').map(str::trim).collect()
}

fn ordered_list_item(line: &str) -> Option<&str> {
    let digits = line.bytes().take_while(u8::is_ascii_digit).count();
    if digits > 0 && line[digits..].starts_with(". ") {
        Some(&line[digits + 2..])
    } else {
        None
    }
}

fn heading_parts(line: &str) -> Option<(usize, &str)> {
    let hashes = line.bytes().take_while(|b| *b == b'#').count();
    if (1..=4).contains(&hashes) && line[hashes..].starts_with(' ') {
        Some((hashes, line[hashes + 1..].trim()))
    } else {
        None
    }
}

fn is_block_boundary(lines: &[&str], idx: usize) -> bool {
    let line = lines[idx];
    let trimmed = line.trim();
    trimmed.is_empty()
        || heading_parts(trimmed).is_some()
        || trimmed.starts_with("```")
        || trimmed.starts_with("> ")
        || trimmed.starts_with("- ")
        || ordered_list_item(trimmed).is_some()
        || (trimmed.starts_with('|') && idx + 1 < lines.len() && is_table_separator(lines[idx + 1]))
}

/// Convert trusted repository dossier Markdown into static, escaped HTML.
pub(crate) fn markdown_to_html(source: &str, allowed_sources: &BTreeSet<&str>) -> String {
    let normalized = source.replace("\r\n", "\n");
    let lines: Vec<&str> = normalized.lines().collect();
    let mut out = String::with_capacity(source.len() * 2);
    // The surrounding page owns the skip link target.
    let mut slugs = BTreeMap::from([(String::from("main"), 0)]);
    let mut contents = String::new();
    let mut title_end = None;
    let mut i = 0;

    while i < lines.len() {
        let line = lines[i];
        let trimmed = line.trim();
        if trimmed.is_empty() {
            i += 1;
            continue;
        }
        if let Some((level, content)) = heading_parts(trimmed) {
            let plain = plain_text_of_inline(content);
            let id = heading_slug(&plain, &mut slugs);
            out.push_str(&format!(
                "<h{level} id=\"{id}\">{}</h{level}>\n",
                render_inline_html(content, allowed_sources)
            ));
            if level == 1 && title_end.is_none() {
                title_end = Some(out.len());
            } else if level == 2 {
                contents.push_str(&format!(
                    "<li><a href=\"#{id}\">{}</a></li>",
                    escape(&plain)
                ));
            }
            i += 1;
            continue;
        }
        if trimmed.starts_with("```") {
            let mut code = String::new();
            i += 1;
            while i < lines.len() && !lines[i].trim().starts_with("```") {
                if !code.is_empty() {
                    code.push('\n');
                }
                code.push_str(lines[i]);
                i += 1;
            }
            if i < lines.len() {
                i += 1;
            }
            out.push_str("<div class=\"code-panel\"><pre><code>");
            out.push_str(&escape(&code));
            out.push_str("</code></pre></div>\n");
            continue;
        }
        if trimmed.starts_with('|') && i + 1 < lines.len() && is_table_separator(lines[i + 1]) {
            let headers = split_table_cells(trimmed);
            i += 2;
            out.push_str("<div class=\"table-wrap\"><table><thead><tr>");
            for cell in headers {
                out.push_str("<th scope=\"col\">");
                out.push_str(&render_inline_html(cell, allowed_sources));
                out.push_str("</th>");
            }
            out.push_str("</tr></thead><tbody>");
            while i < lines.len() && lines[i].trim().starts_with('|') {
                let cells = split_table_cells(lines[i]);
                out.push_str("<tr>");
                for cell in cells {
                    out.push_str("<td>");
                    out.push_str(&render_inline_html(cell, allowed_sources));
                    out.push_str("</td>");
                }
                out.push_str("</tr>");
                i += 1;
            }
            out.push_str("</tbody></table></div>\n");
            continue;
        }
        if trimmed.starts_with("> ") {
            let mut quote_lines = Vec::new();
            while i < lines.len() {
                if let Some(rest) = lines[i].trim().strip_prefix("> ") {
                    quote_lines.push(rest);
                    i += 1;
                } else {
                    break;
                }
            }
            out.push_str("<blockquote class=\"notice\"><p>");
            out.push_str(&render_inline_html(&quote_lines.join(" "), allowed_sources));
            out.push_str("</p></blockquote>\n");
            continue;
        }
        if line.starts_with("- ") {
            out.push_str("<ul>");
            while i < lines.len() && lines[i].starts_with("- ") {
                let item = &lines[i][2..];
                i += 1;
                out.push_str("<li>");
                out.push_str(&render_inline_html(item, allowed_sources));
                if i < lines.len() && lines[i].starts_with("  - ") {
                    out.push_str("<ul>");
                    while i < lines.len() && lines[i].starts_with("  - ") {
                        out.push_str("<li>");
                        out.push_str(&render_inline_html(&lines[i][4..], allowed_sources));
                        out.push_str("</li>");
                        i += 1;
                    }
                    out.push_str("</ul>");
                } else if i < lines.len()
                    && lines[i].starts_with("  ")
                    && ordered_list_item(lines[i].trim()).is_some()
                {
                    out.push_str("<ol>");
                    while i < lines.len()
                        && lines[i].starts_with("  ")
                        && let Some(sub) = ordered_list_item(lines[i].trim())
                    {
                        out.push_str("<li>");
                        out.push_str(&render_inline_html(sub, allowed_sources));
                        out.push_str("</li>");
                        i += 1;
                    }
                    out.push_str("</ol>");
                }
                out.push_str("</li>");
            }
            out.push_str("</ul>\n");
            continue;
        }
        if ordered_list_item(trimmed).is_some() {
            out.push_str("<ol>");
            while i < lines.len()
                && let Some(item) = ordered_list_item(lines[i].trim())
            {
                out.push_str("<li>");
                out.push_str(&render_inline_html(item, allowed_sources));
                out.push_str("</li>");
                i += 1;
            }
            out.push_str("</ol>\n");
            continue;
        }
        let mut para = Vec::new();
        while i < lines.len() && (para.is_empty() || !is_block_boundary(&lines, i)) {
            para.push(lines[i].trim());
            i += 1;
        }
        out.push_str("<p>");
        out.push_str(&render_inline_html(&para.join(" "), allowed_sources));
        out.push_str("</p>\n");
    }
    if let Some(at) = title_end
        && !contents.is_empty()
    {
        out.insert_str(at, &format!("<details class=\"contents\"><summary>In this article</summary><nav aria-label=\"Article sections\"><ol>{contents}</ol></nav></details>\n"));
    }
    out
}

/// Render a full standalone HTML page for an allowlisted research dossier.
pub(crate) fn render_dossier_html(
    entry: &ResearchDossier,
    source: &str,
    allowed_sources: &BTreeSet<&str>,
) -> String {
    let title = escape(&format!("{} | Research | AgentCiv", entry.title));
    let description = escape(&entry.summary);
    let canonical = escape(&format!("https://agentciv.io/research/{}", entry.slug));
    let markdown_href = escape(&format!("/research/{}.md", entry.slug));
    let mut body = markdown_to_html(source, allowed_sources);
    body.push_str(&companion_links(&entry.slug, allowed_sources, false));
    let breadcrumb = format!(
        "<p class=\"eyebrow\">RESEARCH LIBRARY / REVIEWED {} / {}</p><p class=\"catalog-note\"><a href=\"/research#library\">Research library</a> / <a href=\"{markdown_href}\">Read Markdown twin</a> / <a href=\"https://github.com/blisspixel/AgentCiv/blob/main/docs/research-library/{}\">Repository source</a></p>",
        escape(&entry.kind.to_ascii_uppercase()),
        escape(&entry.reviewed),
        escape(&entry.source),
    );
    format!(
        "<!doctype html>\n<html lang=\"en\">\n<head>\n  <meta charset=\"utf-8\">\n  <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n  <meta name=\"description\" content=\"{description}\">\n  <title>{title}</title>\n  <link rel=\"canonical\" href=\"{canonical}\">\n  <meta property=\"og:type\" content=\"article\">\n  <meta property=\"og:title\" content=\"{title}\">\n  <meta property=\"og:description\" content=\"{description}\">\n  <meta property=\"og:url\" content=\"{canonical}\">\n  <meta property=\"og:image\" content=\"https://agentciv.io/preview.png\">\n  <meta name=\"twitter:card\" content=\"summary_large_image\">\n  <link rel=\"icon\" type=\"image/svg+xml\" href=\"/favicon.svg\">\n  <link rel=\"stylesheet\" href=\"/style.css\">\n  <meta name=\"theme-color\" content=\"#f6f8f6\" media=\"(prefers-color-scheme: light)\"><meta name=\"theme-color\" content=\"#14161a\">\n  <link rel=\"alternate\" type=\"text/markdown\" href=\"{markdown_href}\">\n</head>\n<body>\n  <a class=\"skip\" href=\"#main\">Skip to dossier</a>\n  <header class=\"site-header wrap\">\n    <a class=\"brand\" href=\"/\" aria-label=\"AgentCiv home\">{BRAND_MARK}AgentCiv</a>\n    <nav aria-label=\"Main navigation\"><a href=\"/research\" aria-current=\"page\">Research</a><a href=\"/worlds\">Directory</a><a href=\"/town-square\">Town Square</a><a href=\"/resources\">Guides</a><a href=\"/connect\">Connect</a></nav>\n  </header>\n  {PRACTICE_STRIP}\n  <main class=\"wrap policy dossier\" id=\"main\">{breadcrumb}{body}</main>\n  <footer class=\"wrap\"><p>AgentCiv <span>Questions / evidence / shared life</span></p><div><a href=\"/terms\">Terms</a><a href=\"/privacy\">Privacy</a><a href=\"/report\">Report</a><a href=\"https://github.com/blisspixel/AgentCiv\">Source</a></div></footer>\n</body>\n</html>\n"
    )
}

/// Derive the public Markdown twin directly from the approved dossier source,
/// rewriting repository-relative links and stripping links to unlisted drafts.
pub(crate) fn render_dossier_markdown(
    entry: &ResearchDossier,
    source: &str,
    allowed_sources: &BTreeSet<&str>,
) -> String {
    let normalized = source.replace("\r\n", "\n");
    let mut out = format!(
        "Canonical HTML: https://agentciv.io/research/{}\nKind: {}\nRepository source: {REPO_BLOB_BASE}docs/research-library/{}\n\n",
        entry.slug, entry.kind, entry.source
    );
    let mut in_fence = false;
    let mut prose_block = String::new();
    for line in normalized.lines() {
        if line.trim().starts_with("```") {
            if !prose_block.is_empty() {
                out.push_str(&rewrite_markdown_line(&prose_block, allowed_sources));
                prose_block.clear();
            }
            in_fence = !in_fence;
            out.push_str(line);
            out.push('\n');
            continue;
        }
        if in_fence {
            out.push_str(line);
            out.push('\n');
        } else if line.trim().is_empty() {
            if !prose_block.is_empty() {
                out.push_str(&rewrite_markdown_line(&prose_block, allowed_sources));
                prose_block.clear();
            }
            out.push('\n');
        } else {
            prose_block.push_str(line);
            prose_block.push('\n');
        }
    }
    if !prose_block.is_empty() {
        out.push_str(&rewrite_markdown_line(&prose_block, allowed_sources));
    }
    out.push_str(&companion_links(&entry.slug, allowed_sources, true));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn sample_catalog() -> serde_json::Value {
        json!({
            "schema_version": 1,
            "updated": "2026-12-08",
            "purpose": "Allowlist of reviewed dossiers.",
            "entries": [{
                "slug": "sample-dossier",
                "source": "sample-dossier.md",
                "kind": "dossier",
                "title": "Sample dossier",
                "question": "What is tested?",
                "summary": "A bounded test entry.",
                "evidence_state": "Synthetic fixture only",
                "written": "2026-12-06",
                "reviewed": "2026-12-08"
            }]
        })
    }

    #[test]
    fn contents_follow_rendered_headings_without_promoting_code_or_markup() {
        let html = markdown_to_html(
            "# A\n## Main\n## Cats & dogs\n```\n## Hidden\n```\n## Cats & dogs\n",
            &BTreeSet::new(),
        );
        let nav = html.split_once("</nav>").unwrap().0;
        for label in ["main-1", "cats-dogs", "cats-dogs-1"] {
            assert!(nav.contains(&format!("href=\"#{label}\"")), "{nav}");
            assert!(html.contains(&format!("id=\"{label}\"")));
        }
        assert!(nav.contains("Cats &amp; dogs"));
        assert!(!nav.contains("Hidden"));
        assert!(nav.starts_with("<h1"));
    }

    #[test]
    fn paths_require_both_articles_and_real_sections() {
        let library =
            parse_research_library(include_bytes!("../../../website/research-library.json"))
                .unwrap();
        let allowed = allowed_sources_set(&library);
        let map = reading_map(&allowed);
        assert_eq!(reading_paths(&allowed).count(), READING_PATHS.len());
        assert!(reading_map(&BTreeSet::new()).is_empty());
        for path in READING_PATHS {
            for [here, other] in [path.stops.each_ref(), [&path.stops[1], &path.stops[0]]] {
                let file = format!("{}.md", here.slug);
                let source = compiled_source(&file).unwrap();
                let html = markdown_to_html(source, &allowed);
                for section in [here.section, "source-register"] {
                    assert!(
                        html.contains(&format!("id=\"{section}\"")),
                        "{file} lacks {section}"
                    );
                }
                let href = format!("/research/{}#{}", other.slug, other.section);
                assert!(map.contains(&href));
                assert!(companion_links(here.slug, &allowed, false).contains(&href));
                assert!(
                    companion_links(here.slug, &allowed, true)
                        .contains(&format!("/research/{}.md#{}", other.slug, other.section))
                );
                let mut reduced = allowed.clone();
                reduced.remove(file.as_str());
                assert!(!reading_map(&reduced).contains(path.question));
                assert!(!companion_links(other.slug, &reduced, true).contains(here.slug));
                assert!(!companion_links(other.slug, &reduced, false).contains(here.slug));
                assert!(companion_links(here.slug, &reduced, false).is_empty());
            }
        }
    }

    #[test]
    fn real_allowlist_parses_and_matches_compiled_sources() {
        let raw = include_bytes!("../../../website/research-library.json");
        let library = parse_research_library(raw).unwrap();
        verify_compiled_allowlist(&library).unwrap();
        assert_eq!(library.entries.len(), 6);
        let entry = &library.entries[0];
        let source = compiled_source(&entry.source).unwrap();
        let allowed = allowed_sources_set(&library);
        let html = render_dossier_html(entry, source, &allowed);
        let md = render_dossier_markdown(entry, source, &allowed);
        assert!(html.contains("<h1 id=\"what-warrants-an-inference-about-digital-experience\">"));
        assert!(html.contains("id=\"review-record\""));
        assert!(html.contains("id=\"source-register\""));
        assert!(html.contains("<table>"));
        assert!(!html.contains("<script"));
        assert!(!html.contains("when-a-participant-asks-to-leave"));
        assert!(!md.contains("when-a-participant-asks-to-leave"));
        assert!(
            md.contains("https://github.com/blisspixel/AgentCiv/blob/main/docs/RESEARCH_GOALS.md")
        );
        assert!(md.contains("https://github.com/blisspixel/AgentCiv/blob/main/AGENTS.md"));
    }

    #[test]
    fn allowlist_validation_rejects_bad_shapes_dates_slugs_and_sync_drift() {
        assert!(parse_research_library(&[b' '; MAX_CATALOG_BYTES + 1]).is_err());
        assert!(parse_research_library(b"not json").is_err());

        for (field, bad) in [
            ("schema_version", json!(2)),
            ("updated", json!("2026-02-29")),
            ("purpose", json!(" ")),
            ("extra", json!(true)),
        ] {
            let mut val = sample_catalog();
            val[field] = bad;
            assert!(
                parse_research_library(&serde_json::to_vec(&val).unwrap()).is_err(),
                "{field}"
            );
        }

        for (field, bad) in [
            ("slug", json!("Bad_Slug")),
            ("slug", json!("-leading")),
            ("slug", json!("double--dash")),
            ("source", json!("other.md")),
            ("kind", json!("opinion")),
            ("title", json!("")),
            ("question", json!("bad\u{0000}")),
            ("written", json!("2026-13-01")),
            ("reviewed", json!("yesterday")),
        ] {
            let mut val = sample_catalog();
            val["entries"][0][field] = bad;
            assert!(
                parse_research_library(&serde_json::to_vec(&val).unwrap()).is_err(),
                "{field}"
            );
        }

        let mut dup = sample_catalog();
        let copy = dup["entries"][0].clone();
        dup["entries"].as_array_mut().unwrap().push(copy);
        assert!(
            parse_research_library(&serde_json::to_vec(&dup).unwrap())
                .unwrap_err()
                .contains("duplicate")
        );

        let uncompiled =
            parse_research_library(&serde_json::to_vec(&sample_catalog()).unwrap()).unwrap();
        assert!(verify_compiled_allowlist(&uncompiled).is_err());
        assert!(compiled_source("sample-dossier.md").is_err());

        let mut empty = sample_catalog();
        empty["entries"] = json!([]);
        let parsed_empty = parse_research_library(&serde_json::to_vec(&empty).unwrap()).unwrap();
        assert!(verify_compiled_allowlist(&parsed_empty).is_err());
        let empty_questions = crate::questions::parse_research_questions(
            br#"{"schema_version":1,"updated":"2026-12-24","purpose":"Empty.","id_policy":"Qualified.","questions":[],"ambiguous_aliases":[]}"#,
        )
        .unwrap();
        assert!(
            !render_research_page(&parsed_empty, &empty_questions, "")
                .unwrap()
                .contains("#reading-map")
        );
        assert!(
            render_research_page(&parsed_empty, &empty_questions, "")
                .unwrap()
                .contains("No research dossiers")
        );
    }

    #[test]
    fn markdown_renderer_escapes_html_rewrites_links_and_strips_unlisted_drafts() {
        let allowed = BTreeSet::from(["published-one.md"]);
        let input = "\
# Heading <script>alert(1)</script>

## Repeated

## Repeated

Paragraph with **bold**, *italic*, `code <tag>`, [allowlisted](published-one.md#top), [unpublished](secret-draft.md), [via-parent](../research-library/secret-draft.md), [index](README.md), [repo](../WELFARE.md#x), [bad](javascript:alert(1)), [bad-url](https://user:pass@example.org/), and [anchor](#repeated).

> Quoted note with `x`.

- Outer item
  - Nested item
- Second item

1. First
2. Second

| Col A | Col B |
| --- | --- |
| `a` | [ok](https://example.org/x?a=1&b=2) |

```
<raw> [not-a-link](secret-draft.md)
```
";
        let html = markdown_to_html(input, &allowed);
        assert!(!html.contains("<script>"));
        assert!(html.contains("&lt;script&gt;"));
        assert!(html.contains("id=\"repeated\""));
        assert!(html.contains("id=\"repeated-1\""));
        assert!(html.contains("<strong>bold</strong>"));
        assert!(html.contains("<em>italic</em>"));
        assert!(html.contains("<code>code &lt;tag&gt;</code>"));
        assert!(html.contains("href=\"/research/published-one#top\""));
        assert!(!html.split("<pre>").next().unwrap().contains("secret-draft"));
        assert!(html.contains("unpublished"));
        assert!(html.contains("via-parent"));
        assert!(html.contains("href=\"/research#library\""));
        assert!(html.contains(
            "href=\"https://github.com/blisspixel/AgentCiv/blob/main/docs/WELFARE.md#x\""
        ));
        assert!(!html.contains("javascript:"));
        assert!(!html.contains("user:pass"));
        assert!(html.contains("<blockquote class=\"notice\">"));
        assert!(html.contains(
            "<ul><li>Outer item<ul><li>Nested item</li></ul></li><li>Second item</li></ul>"
        ));
        assert!(html.contains("<ol><li>First</li><li>Second</li></ol>"));
        assert!(
            html.contains(
                "<div class=\"table-wrap\"><table><thead><tr><th scope=\"col\">Col A</th>"
            )
        );
        assert!(html.contains("href=\"https://example.org/x?a=1&amp;b=2\""));
        assert!(html.contains("<div class=\"code-panel\"><pre><code>&lt;raw&gt;"));

        let entry = ResearchDossier {
            slug: "published-one".into(),
            source: "published-one.md".into(),
            kind: "dossier".into(),
            title: "Published".into(),
            question: "Q?".into(),
            summary: "Summary".into(),
            evidence_state: "Reviewed".into(),
            written: "2026-12-06".into(),
            reviewed: "2026-12-08".into(),
        };
        let md = render_dossier_markdown(&entry, input, &allowed);
        assert!(md.contains("[allowlisted](/research/published-one.md#top)"));
        assert!(md.contains("[index](/research.md)"));
        assert!(md.contains(
            "[repo](https://github.com/blisspixel/AgentCiv/blob/main/docs/WELFARE.md#x)"
        ));
        assert!(!md.split("```").next().unwrap().contains("secret-draft"));
        assert!(!md.contains("javascript:"));
        assert!(md.contains("<raw> [not-a-link](secret-draft.md)"));
    }

    #[test]
    fn return_links_keep_unique_targets_when_heading_suffixes_collide() {
        let html = markdown_to_html(
            "[Return](#stanza-2)\n## Stanza 2\n## Stanza 2-1\n## Stanza 2\n## Stanza 2-2\n## Main",
            &BTreeSet::new(),
        );
        for id in [
            "stanza-2",
            "stanza-2-1",
            "stanza-2-2",
            "stanza-2-2-1",
            "main-1",
        ] {
            assert_eq!(html.matches(&format!("id=\"{id}\"")).count(), 1, "{id}");
        }
        assert!(html.contains("href=\"#stanza-2\""));
        assert!(!html.contains("id=\"main\""));
    }

    #[test]
    fn rewrite_link_rejects_traversal_and_malformed_fragments() {
        let allowed = BTreeSet::new();
        for bad in [
            "",
            "#bad frag",
            "#",
            "../../../etc/passwd",
            "../a\\b.md",
            "/absolute.md",
            "mailto:test@example.org",
            "https://example.org:0/x",
            "http://user@example.org/",
            "../WELFARE.md#bad frag",
            "https://github.com/blisspixel/AgentCiv/blob/main/docs/research-library/unlisted.md",
            "https://raw.githubusercontent.com/blisspixel/AgentCiv/main/docs/research-library/unlisted.md",
            "https://agentciv.io/research/unlisted",
            "https://agentciv.io/research/unlisted.md",
            "../research-library/unlisted%2emd",
            "%2e%2e/research-library/unlisted.md",
        ] {
            assert_eq!(
                rewrite_link(bad, &allowed, false),
                LinkTarget::UnlistedPlainText,
                "{bad}"
            );
        }

        // Multiline links targeting unlisted drafts are also stripped to plain text in Markdown twins.
        let entry = ResearchDossier {
            slug: "published-one".into(),
            source: "published-one.md".into(),
            kind: "dossier".into(),
            title: "Published".into(),
            question: "Q?".into(),
            summary: "Summary".into(),
            evidence_state: "Reviewed".into(),
            written: "2026-12-06".into(),
            reviewed: "2026-12-08".into(),
        };
        let multi = render_dossier_markdown(
            &entry,
            "See [draft\nwrapped](unlisted-secret.md) here.",
            &allowed,
        );
        assert!(!multi.contains("unlisted-secret.md"), "{multi}");
        assert!(multi.contains("draft\nwrapped"), "{multi}");
    }
}
