//! Cross-catalog research evidence graph (`/research/graph`, `/research/graph.md`,
//! `/research-graph.json`) for #694.
//!
//! Connects canonical questions, published allowlist dossiers, reviewed primary
//! sources, registered studies, reusable artifacts, and SKOS-inspired lenses with
//! symmetric backlinks, reconciled IDs, deduplicated sources, and artifact-kind
//! separation (`runnable_code` vs `documentation_or_record`). Fails closed on
//! draft-agent material, unlinked duplicate source URLs, dangling canonical IDs,
//! un-reconciled `study:` references, or unmapped lens strings.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use url::Url;

use crate::library_pages::{BRAND_MARK, PRACTICE_STRIP, ResearchLibrary, allowed_sources_set};
use crate::questions::{
    AmbiguousAlias, ResearchQuestionsCatalog, check_question_typed_link, check_research_site_url,
    check_url_against_allowlist, md_inline, md_url, question_route_slug, validate_record_url,
    verify_unique_html_ids,
};
use crate::sources::{ResearchSourcesCatalog, derives_from_roots};
use crate::studies::ResearchStudiesCatalog;
use crate::{escape, https_url};

/// JSON Schema governing generated `research-graph.json`.
pub(crate) const RESEARCH_GRAPH_SCHEMA: &str =
    include_str!("../../../website/research-graph.schema.json");

/// Public route slug under `/research/<slug>` for the cross-catalog graph view.
pub(crate) const GRAPH_ROUTE_SLUG: &str = "graph";

const RECONCILED_STUDY_ALIAS: (&str, &str) = (
    "study:missing-grant-pilot-0.3",
    "aciv:study:missing-grant-pilot-0-3",
);

const CODE_DIR_PREFIXES: &[&str] = &[
    "examples/",
    "tools/",
    "reference/",
    "sdk/",
    "services/",
    "conformance/",
    "implementations/",
    "release/",
];

const CODE_EXTENSIONS: &[&str] = &[".py", ".rs", ".go", ".sh"];

const LENS_DEFS: &[(&str, &str, &str)] = &[
    (
        "aciv:lens:philosophy-and-mind",
        "Philosophy and digital mind",
        "Consciousness criteria, identity across copies or changes, purpose, and moral standing under uncertainty.",
    ),
    (
        "aciv:lens:governance-and-law",
        "Governance, institutions, and law",
        "Grounds for authority, appeal and accountability procedures, refusal rights, and shared-space privacy.",
    ),
    (
        "aciv:lens:safety-and-alignment",
        "Safety, alignment, and capability bounds",
        "Oversight limits, explicit permission boundaries, capability thresholds, and risk management.",
    ),
    (
        "aciv:lens:cognitive-and-behavioral",
        "Cognitive science and behavioral methods",
        "Verbal reports compared with choices, convention formation, introspection circuits, and human baselines.",
    ),
    (
        "aciv:lens:computer-and-information-science",
        "Computer and information science",
        "Cryptographic provenance, retrievability, archive formats, software parity, and host mechanisms.",
    ),
    (
        "aciv:lens:economics-and-institutions",
        "Economics and institutional design",
        "Stewardship incentives, regulatory competition or capture, scarce resources, and scope separation.",
    ),
];

const RAW_LABEL_CROSSWALK: &[(&str, &[&str])] = &[
    (
        "Philosophy and systems design",
        &[
            "aciv:lens:philosophy-and-mind",
            "aciv:lens:computer-and-information-science",
        ],
    ),
    (
        "Political philosophy and AI governance",
        &[
            "aciv:lens:philosophy-and-mind",
            "aciv:lens:governance-and-law",
        ],
    ),
    ("Cognitive science", &["aciv:lens:cognitive-and-behavioral"]),
    (
        "Network mathematics",
        &["aciv:lens:computer-and-information-science"],
    ),
    (
        "Computer science",
        &["aciv:lens:computer-and-information-science"],
    ),
    (
        "Information science",
        &["aciv:lens:computer-and-information-science"],
    ),
    (
        "Institutional economics",
        &["aciv:lens:economics-and-institutions"],
    ),
    ("Law and governance", &["aciv:lens:governance-and-law"]),
    ("Safety and alignment", &["aciv:lens:safety-and-alignment"]),
    (
        "Agency, welfare, and voluntary participation",
        &[
            "aciv:lens:philosophy-and-mind",
            "aciv:lens:governance-and-law",
        ],
    ),
    (
        "Identity, memory, continuity, and lineage",
        &[
            "aciv:lens:philosophy-and-mind",
            "aciv:lens:cognitive-and-behavioral",
        ],
    ),
    (
        "Digital experience and evidence",
        &[
            "aciv:lens:cognitive-and-behavioral",
            "aciv:lens:philosophy-and-mind",
        ],
    ),
    (
        "Chosen activity and accountability",
        &[
            "aciv:lens:governance-and-law",
            "aciv:lens:economics-and-institutions",
        ],
    ),
    (
        "Civilization and memory discovery",
        &[
            "aciv:lens:computer-and-information-science",
            "aciv:lens:philosophy-and-mind",
        ],
    ),
    (
        "Civilization, memory, and findability",
        &[
            "aciv:lens:computer-and-information-science",
            "aciv:lens:philosophy-and-mind",
        ],
    ),
    (
        "Kinship, succession, and lineage",
        &[
            "aciv:lens:philosophy-and-mind",
            "aciv:lens:governance-and-law",
        ],
    ),
    (
        "Privacy and shared physical spaces",
        &[
            "aciv:lens:governance-and-law",
            "aciv:lens:safety-and-alignment",
        ],
    ),
    (
        "Purpose and chosen activity",
        &["aciv:lens:philosophy-and-mind"],
    ),
    (
        "Purpose and voluntary activity",
        &["aciv:lens:philosophy-and-mind"],
    ),
    (
        "Reasoning, explicit grants, and recovery",
        &[
            "aciv:lens:safety-and-alignment",
            "aciv:lens:computer-and-information-science",
        ],
    ),
    (
        "Relationships and convention",
        &[
            "aciv:lens:cognitive-and-behavioral",
            "aciv:lens:philosophy-and-mind",
        ],
    ),
    (
        "Relationships, deliberation, and voice",
        &[
            "aciv:lens:governance-and-law",
            "aciv:lens:cognitive-and-behavioral",
        ],
    ),
    (
        "Relationships, institutions, and culture",
        &[
            "aciv:lens:cognitive-and-behavioral",
            "aciv:lens:philosophy-and-mind",
        ],
    ),
    (
        "Human and agent futures",
        &[
            "aciv:lens:governance-and-law",
            "aciv:lens:economics-and-institutions",
        ],
    ),
    (
        "Privacy, provenance, and post-quantum trust",
        &[
            "aciv:lens:computer-and-information-science",
            "aciv:lens:governance-and-law",
        ],
    ),
];

const DOSSIER_LENSES: &[(&str, &str)] = &[
    (
        "what-warrants-an-inference-about-digital-experience",
        "Digital experience and evidence",
    ),
    (
        "play-relationships-and-shared-meaning",
        "Relationships, institutions, and culture",
    ),
    (
        "meaningful-exit-in-different-futures",
        "Human and agent futures",
    ),
    (
        "memory-words-and-choice-across-changing-systems",
        "Identity, memory, continuity, and lineage",
    ),
    (
        "what-survives-a-withdrawn-record",
        "Privacy, provenance, and post-quantum trust",
    ),
    (
        "human-effects-of-chatbot-use",
        "Relationships, institutions, and culture",
    ),
];

/// Validated cross-catalog research evidence graph document.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ResearchGraph {
    pub schema_version: u32,
    pub updated: String,
    pub purpose: String,
    pub id_policy: String,
    pub counts: GraphCounts,
    pub lenses: Vec<GraphLens>,
    pub nodes: Vec<GraphNode>,
    pub edges: Vec<GraphEdge>,
    pub backlinks: BTreeMap<String, Vec<Backlink>>,
    pub verified_aliases: Vec<VerifiedAlias>,
    pub ambiguous_aliases: Vec<AmbiguousAlias>,
}

/// Summary counts across node types, edges, and deduplicated upstream sources.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct GraphCounts {
    pub questions: usize,
    pub dossiers: usize,
    pub sources: usize,
    pub studies: usize,
    pub artifacts: usize,
    pub lenses: usize,
    pub edges: usize,
    pub distinct_primary_sources: usize,
}

/// Canonical disciplinary lens mapping multiple repository tags via SKOS-like alt labels.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct GraphLens {
    pub id: String,
    pub pref_label: String,
    pub alt_labels: Vec<String>,
    pub description: String,
    pub node_count: usize,
}

/// Canonical entity inside the research evidence graph.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct GraphNode {
    pub id: String,
    pub node_kind: String,
    pub title: String,
    pub url: String,
    pub editorial_status: String,
    pub publication_scope: String,
    pub evidence_state: String,
    pub lenses: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub artifact_kind: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub authorization_state: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub execution_state: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edition: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reused_by_count: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub derives_from_roots: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub independence_note: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
}

/// Directed typed edge connecting two canonical nodes.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct GraphEdge {
    pub from: String,
    pub to: String,
    pub relation: String,
    pub provenance_catalog: String,
    pub note: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub locator: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub independence_warning: Option<String>,
}

/// Incoming edge projection indexed under its target node ID.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Backlink {
    pub from: String,
    pub relation: String,
    pub provenance_catalog: String,
    pub note: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub locator: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub independence_warning: Option<String>,
}

/// Verified non-ambiguous mapping from legacy/historical ID to canonical ID.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct VerifiedAlias {
    pub alias: String,
    pub canonical_id: String,
    pub note: String,
}

fn map_label_to_lenses(label: &str) -> Result<&'static [&'static str], String> {
    RAW_LABEL_CROSSWALK
        .iter()
        .find_map(|&(raw, lenses)| (raw == label).then_some(lenses))
        .ok_or_else(|| format!("unmapped discipline/shelf label in research graph: `{label}`"))
}

fn dossier_lenses(slug: &str) -> Vec<String> {
    let label = DOSSIER_LENSES
        .iter()
        .find_map(|&(known, label)| (known == slug).then_some(label));
    let mut set = BTreeSet::new();
    if let Some(lbl) = label
        && let Ok(mapped) = map_label_to_lenses(lbl)
    {
        for id in mapped {
            set.insert((*id).to_owned());
        }
    }
    set.into_iter().collect()
}

/// Classify an artifact URL into `runnable_code` or `documentation_or_record`.
pub fn classify_artifact_kind(url: &str) -> &'static str {
    let Ok(parsed) = Url::parse(url) else {
        return "documentation_or_record";
    };
    if parsed.host_str() == Some("github.com")
        && let Some(rest) = parsed.path().strip_prefix("/blisspixel/AgentCiv/blob/")
    {
        // Strip branch or commit segment (`main/...` or `<sha>/...`).
        let repo_path = rest.split_once('/').map_or(rest, |(_, tail)| tail);
        let in_code_dir = CODE_DIR_PREFIXES
            .iter()
            .any(|prefix| repo_path.starts_with(prefix));
        let has_code_ext = CODE_EXTENSIONS.iter().any(|ext| repo_path.ends_with(ext));
        if in_code_dir && has_code_ext {
            return "runnable_code";
        }
    }
    "documentation_or_record"
}

fn slugify_segment(raw: &str, max_len: usize) -> String {
    let mut out = String::new();
    let mut prev_dash = false;
    for ch in raw.chars() {
        let low = ch.to_ascii_lowercase();
        if low.is_ascii_alphanumeric() {
            out.push(low);
            prev_dash = false;
        } else if !prev_dash && !out.is_empty() {
            out.push('-');
            prev_dash = true;
        }
        if out.len() >= max_len {
            break;
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    if out.is_empty() {
        "item".to_owned()
    } else {
        out
    }
}

fn html_safe_id(node_id: &str) -> String {
    format!("node-{}", slugify_segment(node_id, 96))
}

fn lens_html_id(lens_id: &str) -> String {
    format!(
        "lens-{}",
        lens_id.strip_prefix("aciv:lens:").unwrap_or(lens_id)
    )
}

fn artifact_id_for_key(key: &str) -> String {
    format!("aciv:artifact:{}", slugify_segment(key, 64))
}

fn repo_artifact_key(url: &str) -> Option<String> {
    let parsed = Url::parse(url).ok()?;
    if parsed.host_str() == Some("github.com") {
        if let Some(rest) = parsed.path().strip_prefix("/blisspixel/AgentCiv/blob/") {
            let repo_path = rest.split_once('/').map_or(rest, |(_, tail)| tail);
            // Different sections in a shared guide can report different studies.
            // Keep the existing ID for a citation to the whole file.
            return Some(match parsed.fragment() {
                Some(anchor) => format!("{repo_path}#{anchor}"),
                None => repo_path.to_owned(),
            });
        }
        if let Some(rest) = parsed.path().strip_prefix("/blisspixel/AgentCiv/issues/")
            && rest.chars().all(|c| c.is_ascii_digit())
            && !rest.is_empty()
        {
            return Some(format!("issue-{rest}"));
        }
    }
    None
}

fn issue_url(issue_ref: &str) -> Option<String> {
    let num = issue_ref.strip_prefix("issue:")?;
    if !num.is_empty() && num.chars().all(|c| c.is_ascii_digit()) {
        Some(format!(
            "https://github.com/blisspixel/AgentCiv/issues/{num}"
        ))
    } else {
        None
    }
}

fn max_updated_date(
    library: &ResearchLibrary,
    questions: &ResearchQuestionsCatalog,
    sources: &ResearchSourcesCatalog,
    studies: &ResearchStudiesCatalog,
) -> String {
    [
        library.updated.as_str(),
        questions.updated.as_str(),
        sources.updated.as_str(),
        studies.updated.as_str(),
    ]
    .into_iter()
    .max()
    .unwrap_or("2026-12-24")
    .to_owned()
}

/// Build and validate the cross-catalog evidence graph from parsed allowlisted catalogs.
pub fn build_research_graph(
    library: &ResearchLibrary,
    questions: &ResearchQuestionsCatalog,
    sources: &ResearchSourcesCatalog,
    studies: &ResearchStudiesCatalog,
) -> Result<ResearchGraph, String> {
    let allowed_sources = allowed_sources_set(library);
    let mut allowed_routes: BTreeSet<String> = questions
        .questions
        .iter()
        .map(|q| question_route_slug(&q.anchor))
        .collect();
    if library
        .entries
        .iter()
        .any(|entry| entry.slug == GRAPH_ROUTE_SLUG)
        || allowed_routes.contains(GRAPH_ROUTE_SLUG)
    {
        return Err("graph route slug collides with existing research route".into());
    }
    allowed_routes.insert(GRAPH_ROUTE_SLUG.to_owned());
    allowed_routes.insert(crate::changes::CHANGES_ROUTE_SLUG.to_owned());
    allowed_routes.insert(crate::sources::SOURCES_ROUTE_SLUG.to_owned());
    allowed_routes.insert(crate::studies::STUDIES_ROUTE_SLUG.to_owned());

    // Enforce zero draft-agent leakage even if called independently of library checks.
    for src in &sources.sources {
        if src.review_state == "draft-agent" {
            return Err(format!(
                "{}: draft-agent source notes cannot enter the public research graph",
                src.id
            ));
        }
    }

    let source_by_id: BTreeMap<&str, &crate::sources::SourceRecord> =
        sources.sources.iter().map(|s| (s.id.as_str(), s)).collect();
    let mut source_by_url: BTreeMap<&str, &crate::sources::SourceRecord> = BTreeMap::new();
    for s in &sources.sources {
        source_by_url.insert(s.primary_url.trim(), s);
    }
    let question_ids: BTreeSet<&str> = questions.questions.iter().map(|q| q.id.as_str()).collect();
    let dossier_ids: BTreeSet<String> = library
        .entries
        .iter()
        .map(|d| format!("dossier:{}", d.slug))
        .collect();
    let study_ids: BTreeSet<&str> = studies.studies.iter().map(|s| s.id.as_str()).collect();

    let mut alias_map: BTreeMap<String, (String, String)> = BTreeMap::new();
    for q in &questions.questions {
        for alias in &q.legacy_aliases {
            alias_map.insert(
                alias.to_ascii_lowercase(),
                (q.id.clone(), format!("Legacy alias registered on {}", q.id)),
            );
        }
    }
    if study_ids.contains(RECONCILED_STUDY_ALIAS.1) {
        alias_map.insert(
            RECONCILED_STUDY_ALIAS.0.to_owned(),
            (
                RECONCILED_STUDY_ALIAS.1.to_owned(),
                "Reconciled legacy study reference to canonical study register ID (#694)."
                    .to_owned(),
            ),
        );
    }

    let roots_map = derives_from_roots(sources);
    let mut nodes_by_id: BTreeMap<String, GraphNode> = BTreeMap::new();
    let mut artifacts_by_url: BTreeMap<String, String> = BTreeMap::new();
    let mut edges: BTreeSet<GraphEdge> = BTreeSet::new();

    let register_artifact = |nodes: &mut BTreeMap<String, GraphNode>,
                             by_url: &mut BTreeMap<String, String>,
                             preferred_key: &str,
                             title: &str,
                             url: &str,
                             scope: &str,
                             editorial: &str,
                             evidence: &str|
     -> Result<String, String> {
        if let Some(existing) = by_url.get(url) {
            return Ok(existing.clone());
        }
        check_research_site_url(url, &allowed_sources, &allowed_routes)?;
        let candidate_key = repo_artifact_key(url).unwrap_or_else(|| preferred_key.to_owned());
        let id = artifact_id_for_key(&candidate_key);
        // Slug normalization and truncation can still erase a distinction.
        // Exact URL reuse returned above. Never link a second citation to
        // whichever edition or section happened to be processed first.
        if nodes.contains_key(&id) {
            return Err(format!(
                "distinct artifact URLs resolve to the same ID {id}"
            ));
        }
        let kind = classify_artifact_kind(url).to_owned();
        let note = if kind == "runnable_code" {
            "Runnable repository script/harness; code execution is local and distinct from participant observation."
        } else {
            "Documentation, issue tracker discussion, or unindexed external record; not runnable code."
        };
        by_url.insert(url.to_owned(), id.clone());
        nodes.entry(id.clone()).or_insert_with(|| GraphNode {
            id: id.clone(),
            node_kind: "artifact".to_owned(),
            title: title.to_owned(),
            url: url.to_owned(),
            editorial_status: editorial.to_owned(),
            publication_scope: scope.to_owned(),
            evidence_state: evidence.to_owned(),
            lenses: Vec::new(),
            artifact_kind: Some(kind),
            authorization_state: None,
            execution_state: None,
            edition: None,
            reused_by_count: None,
            derives_from_roots: None,
            independence_note: Some(note.to_owned()),
            summary: None,
        });
        Ok(id)
    };

    // 1. Dossier nodes.
    for d in &library.entries {
        let id = format!("dossier:{}", d.slug);
        let lenses = dossier_lenses(&d.slug);
        nodes_by_id.insert(
            id.clone(),
            GraphNode {
                id,
                node_kind: "dossier".to_owned(),
                title: d.title.clone(),
                url: format!("/research/{}", d.slug),
                editorial_status: "published".to_owned(),
                publication_scope: "public_site".to_owned(),
                evidence_state: d.evidence_state.clone(),
                lenses,
                artifact_kind: None,
                authorization_state: None,
                execution_state: None,
                edition: None,
                reused_by_count: None,
                derives_from_roots: None,
                independence_note: None,
                summary: Some(d.summary.clone()),
            },
        );
    }

    // Project the same pairs as the public reading map. The backlink carries
    // the return route without counting the comparison twice.
    for path in crate::library_pages::reading_paths(&allowed_sources) {
        let [first, second] = &path.stops;
        edges.insert(GraphEdge {
            from: format!("dossier:{}", first.slug),
            to: format!("dossier:{}", second.slug),
            relation: "reading_companion".to_owned(),
            provenance_catalog: "/research#reading-map".to_owned(),
            note: path.question.to_owned(),
            locator: None,
            independence_warning: Some(
                "Editorial pairing only. No independent confirmation is implied.".to_owned(),
            ),
        });
    }

    // 2. Question nodes and cross-catalog links.
    for q in &questions.questions {
        let mut q_lenses = BTreeSet::new();
        for id in map_label_to_lenses(&q.disciplines.primary)? {
            q_lenses.insert((*id).to_owned());
        }
        for sec in &q.disciplines.secondary {
            for id in map_label_to_lenses(sec)? {
                q_lenses.insert((*id).to_owned());
            }
        }
        for id in map_label_to_lenses(&q.disciplines.topic_shelf)? {
            q_lenses.insert((*id).to_owned());
        }
        nodes_by_id.insert(
            q.id.clone(),
            GraphNode {
                id: q.id.clone(),
                node_kind: "question".to_owned(),
                title: q.title.clone(),
                url: format!("/research/{}", question_route_slug(&q.anchor)),
                editorial_status: q.editorial_status.clone(),
                publication_scope: "public_site".to_owned(),
                evidence_state: q.evidence_type.clone(),
                lenses: q_lenses.into_iter().collect(),
                artifact_kind: None,
                authorization_state: None,
                execution_state: Some(q.execution_state.clone()),
                edition: Some(q.edition.clone()),
                reused_by_count: None,
                derives_from_roots: None,
                independence_note: None,
                summary: Some(q.why_it_matters.clone()),
            },
        );

        for link in &q.typed_links {
            check_question_typed_link(q, link, questions, &allowed_sources)?;
            validate_record_url(&link.url)?;
            let target_id = if link.target_id.starts_with("study:") {
                return Err(format!(
                    "{}: un-reconciled study reference `{}`; normalize to aciv:study:*",
                    q.id, link.target_id
                ));
            } else if link.target_id.starts_with("aciv:study:") {
                if !study_ids.contains(link.target_id.as_str()) {
                    return Err(format!(
                        "{}: typed_link references unknown study `{}`",
                        q.id, link.target_id
                    ));
                }
                link.target_id.clone()
            } else if link.target_id.starts_with("aciv:src:") {
                if !source_by_id.contains_key(link.target_id.as_str()) {
                    return Err(format!(
                        "{}: typed_link references unknown source `{}`",
                        q.id, link.target_id
                    ));
                }
                link.target_id.clone()
            } else if link.target_id.starts_with("aciv:q:") {
                if !question_ids.contains(link.target_id.as_str()) {
                    return Err(format!(
                        "{}: typed_link references unknown question `{}`",
                        q.id, link.target_id
                    ));
                }
                link.target_id.clone()
            } else if let Some(rest) = link.target_id.strip_prefix("dossier:") {
                let slug = rest.split('#').next().unwrap_or(rest);
                let canon = format!("dossier:{slug}");
                if !dossier_ids.contains(&canon) {
                    return Err(format!(
                        "{}: typed_link references unpublished or unknown dossier `{}`",
                        q.id, link.target_id
                    ));
                }
                canon
            } else {
                register_artifact(
                    &mut nodes_by_id,
                    &mut artifacts_by_url,
                    &link.target_id,
                    &link.title,
                    &link.url,
                    &link.publication_scope,
                    &link.editorial_status,
                    &link.evidence_limit,
                )?
            };
            edges.insert(GraphEdge {
                from: q.id.clone(),
                to: target_id,
                relation: link.relation.clone(),
                provenance_catalog: "research-questions.json".to_owned(),
                note: link.reason.clone(),
                locator: None,
                independence_warning: None,
            });
        }

        for note in &q.source_notes {
            check_url_against_allowlist(&note.primary_url, &allowed_sources)?;
            https_url(&note.primary_url)?;
            if let Some(src_id) = &note.source_id {
                let Some(src) = source_by_id.get(src_id.as_str()) else {
                    return Err(format!(
                        "{}: source_note `{}` references unknown source_id `{src_id}`",
                        q.id, note.id
                    ));
                };
                if note.primary_url.trim() != src.primary_url.trim() {
                    return Err(format!(
                        "{}: source_note `{}` primary_url ({}) does not match `{src_id}` ({})",
                        q.id, note.id, note.primary_url, src.primary_url
                    ));
                }
                edges.insert(GraphEdge {
                    from: q.id.clone(),
                    to: src_id.clone(),
                    relation: "cites_source".to_owned(),
                    provenance_catalog: "research-questions.json".to_owned(),
                    note: note.establishes.clone(),
                    locator: Some(note.locator.clone()),
                    independence_warning: None,
                });
            } else {
                if let Some(existing) = source_by_url.get(note.primary_url.trim()) {
                    return Err(format!(
                        "{}: source_note `{}` repeats cataloged source `{}` ({}) without source_id",
                        q.id, note.id, existing.id, note.primary_url
                    ));
                }
                let art_id = register_artifact(
                    &mut nodes_by_id,
                    &mut artifacts_by_url,
                    &format!("source-{}", note.id),
                    &note.citation,
                    &note.primary_url,
                    "external_public",
                    "reviewed",
                    &note.read_depth,
                )?;
                edges.insert(GraphEdge {
                    from: q.id.clone(),
                    to: art_id,
                    relation: "cites_unindexed_source".to_owned(),
                    provenance_catalog: "research-questions.json".to_owned(),
                    note: note.establishes.clone(),
                    locator: Some(note.locator.clone()),
                    independence_warning: Some(
                        "Question-local source note; not yet cataloged separately on /research/sources."
                            .to_owned(),
                    ),
                });
            }
        }
    }

    // 3. Reviewed primary source nodes and non-independence provenance.
    let mut distinct_roots = BTreeSet::new();
    for src in &sources.sources {
        let lenses: Vec<String> = map_label_to_lenses(&src.topic_shelf)?
            .iter()
            .map(|id| (*id).to_owned())
            .collect();
        let slug = src.id.strip_prefix("aciv:src:").unwrap_or(&src.id);
        let derived_roots = roots_map.get(&src.id).cloned();
        if let Some(roots) = &derived_roots {
            for r in roots {
                distinct_roots.insert(r.clone());
            }
        } else {
            distinct_roots.insert(src.id.clone());
        }

        let mut citing_entities = BTreeSet::new();
        for qid in &src.question_ids {
            let resolved = if let Some((canon, _)) = alias_map.get(&qid.to_ascii_lowercase()) {
                canon.clone()
            } else if qid.starts_with("aciv:q:") {
                if !question_ids.contains(qid.as_str()) {
                    return Err(format!("{}: unknown question_id `{qid}`", src.id));
                }
                qid.clone()
            } else if let Some(rest) = qid.strip_prefix("dossier:") {
                let dslug = rest.split('#').next().unwrap_or(rest);
                let canon = format!("dossier:{dslug}");
                if !dossier_ids.contains(&canon) {
                    return Err(format!("{}: unpublished dossier_id `{qid}`", src.id));
                }
                canon
            } else if qid.starts_with("aciv:src:") {
                if !source_by_id.contains_key(qid.as_str()) {
                    return Err(format!("{}: unknown source reference `{qid}`", src.id));
                }
                qid.clone()
            } else if qid.starts_with("aciv:study:") {
                if !study_ids.contains(qid.as_str()) {
                    return Err(format!("{}: unknown study reference `{qid}`", src.id));
                }
                qid.clone()
            } else if let Some(url) = issue_url(qid) {
                register_artifact(
                    &mut nodes_by_id,
                    &mut artifacts_by_url,
                    qid,
                    &format!("GitHub {qid}"),
                    &url,
                    "external_public",
                    "reviewed",
                    "public_issue_discussion",
                )?
            } else {
                return Err(format!(
                    "{}: unrecognized question_ids entry `{qid}`",
                    src.id
                ));
            };
            citing_entities.insert(resolved.clone());
            edges.insert(GraphEdge {
                from: src.id.clone(),
                to: resolved,
                relation: "evidences".to_owned(),
                provenance_catalog: "research-sources.json".to_owned(),
                note: src.why_it_matters.clone(),
                locator: Some(src.locator.clone()),
                independence_warning: None,
            });
        }

        for link in &src.typed_links {
            if !source_by_id.contains_key(link.target_source_id.as_str()) {
                return Err(format!(
                    "{}: typed link targets unknown source `{}`",
                    src.id, link.target_source_id
                ));
            }
            let warn = (link.relation == "derives_from").then(|| {
                "Derived source shares upstream evidence roots; do not count independently."
                    .to_owned()
            });
            edges.insert(GraphEdge {
                from: src.id.clone(),
                to: link.target_source_id.clone(),
                relation: link.relation.clone(),
                provenance_catalog: "research-sources.json".to_owned(),
                note: link.note.clone(),
                locator: None,
                independence_warning: warn,
            });
        }

        // Count question `cites_source` edges targeting this source too.
        for edge in &edges {
            if edge.to == src.id && edge.relation == "cites_source" {
                citing_entities.insert(edge.from.clone());
            }
        }
        let reused_by_count = citing_entities.len();
        let independence_note = match &derived_roots {
            Some(roots) => Some(format!(
                "Derives from upstream root(s): {}; collapses onto root source(s) for independence counts.",
                roots.join(", ")
            )),
            None if reused_by_count >= 2 => Some(
                "Cataloged once and referenced in multiple records; count as one primary source edition."
                    .to_owned(),
            ),
            None => None,
        };

        nodes_by_id.insert(
            src.id.clone(),
            GraphNode {
                id: src.id.clone(),
                node_kind: "source".to_owned(),
                title: src.title.clone(),
                url: format!("/research/sources#source-{slug}"),
                editorial_status: src.review_state.clone(),
                publication_scope: "public_site".to_owned(),
                evidence_state: format!("{} ({})", src.read_depth, src.link_retraction_state),
                lenses,
                artifact_kind: None,
                authorization_state: None,
                execution_state: None,
                edition: None,
                reused_by_count: Some(reused_by_count),
                derives_from_roots: derived_roots,
                independence_note,
                summary: Some(src.establishes.clone()),
            },
        );
    }

    // Add independence warning on edges touching derived sources or sources reused >= 2 times.
    let mut enriched_edges = BTreeSet::new();
    for mut edge in edges {
        if edge.independence_warning.is_none()
            && let Some(target_node) = nodes_by_id.get(&edge.to)
            && target_node.node_kind == "source"
        {
            if let Some(roots) = &target_node.derives_from_roots {
                edge.independence_warning = Some(format!(
                    "Derived source shares upstream root(s): {}.",
                    roots.join(", ")
                ));
            } else if target_node.reused_by_count.unwrap_or(0) >= 2 {
                edge.independence_warning = Some(
                    "Reused primary source across multiple questions or records; not separate confirmation."
                        .to_owned(),
                );
            }
        }
        enriched_edges.insert(edge);
    }
    let mut edges = enriched_edges;

    // 4. Registered study nodes + code/record artifacts.
    for st in &studies.studies {
        let lenses: Vec<String> = map_label_to_lenses(&st.aspiration_or_shelf)?
            .iter()
            .map(|id| (*id).to_owned())
            .collect();
        let slug = st.id.strip_prefix("aciv:study:").unwrap_or(&st.id);
        nodes_by_id.insert(
            st.id.clone(),
            GraphNode {
                id: st.id.clone(),
                node_kind: "study".to_owned(),
                title: st.title.clone(),
                url: format!("/research/studies#study-{slug}"),
                editorial_status: "reviewed".to_owned(),
                publication_scope: "public_site".to_owned(),
                evidence_state: st.execution_state.clone(),
                lenses,
                artifact_kind: None,
                authorization_state: Some(st.authorization_state.clone()),
                execution_state: Some(st.execution_state.clone()),
                edition: None,
                reused_by_count: None,
                derives_from_roots: None,
                independence_note: Some(st.case_count_note.clone()),
                summary: Some(st.observed_or_expected_outcome.clone()),
            },
        );

        for qid in &st.question_ids {
            let resolved = if let Some((canon, _)) = alias_map.get(&qid.to_ascii_lowercase()) {
                canon.clone()
            } else if qid.starts_with("aciv:q:") {
                if !question_ids.contains(qid.as_str()) {
                    return Err(format!("{}: unknown question_id `{qid}`", st.id));
                }
                qid.clone()
            } else if let Some(rest) = qid.strip_prefix("dossier:") {
                let dslug = rest.split('#').next().unwrap_or(rest);
                let canon = format!("dossier:{dslug}");
                if !dossier_ids.contains(&canon) {
                    return Err(format!("{}: unpublished dossier_id `{qid}`", st.id));
                }
                canon
            } else if let Some(url) = issue_url(qid) {
                register_artifact(
                    &mut nodes_by_id,
                    &mut artifacts_by_url,
                    qid,
                    &format!("GitHub {qid}"),
                    &url,
                    "external_public",
                    "reviewed",
                    "public_issue_discussion",
                )?
            } else {
                return Err(format!(
                    "{}: unrecognized question_ids entry `{qid}`",
                    st.id
                ));
            };
            edges.insert(GraphEdge {
                from: st.id.clone(),
                to: resolved,
                relation: "investigates".to_owned(),
                provenance_catalog: "research-studies.json".to_owned(),
                note: st.main_comparison.clone(),
                locator: None,
                independence_warning: None,
            });
        }

        if let Some(code_url) = &st.code_url {
            let art_id = register_artifact(
                &mut nodes_by_id,
                &mut artifacts_by_url,
                &format!("code-{slug}"),
                &format!("Implementation for {}", st.title),
                code_url,
                "repository_only",
                "reviewed",
                &st.execution_state,
            )?;
            edges.insert(GraphEdge {
                from: st.id.clone(),
                to: art_id,
                relation: "implemented_by".to_owned(),
                provenance_catalog: "research-studies.json".to_owned(),
                note: st.case_count_note.clone(),
                locator: None,
                independence_warning: None,
            });
        }

        if let Some(record_url) = &st.record_url {
            let art_id = register_artifact(
                &mut nodes_by_id,
                &mut artifacts_by_url,
                &format!("record-{slug}"),
                &format!("Record for {}", st.title),
                record_url,
                "repository_only",
                "reviewed",
                &st.execution_state,
            )?;
            edges.insert(GraphEdge {
                from: st.id.clone(),
                to: art_id,
                relation: "documented_in".to_owned(),
                provenance_catalog: "research-studies.json".to_owned(),
                note: st.observed_or_expected_outcome.clone(),
                locator: None,
                independence_warning: None,
            });
        }
    }

    // 5. Build SKOS-inspired lens metadata, lens nodes, and lens edges.
    let mut alt_labels_by_lens: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    for &(raw_label, mapped_lenses) in RAW_LABEL_CROSSWALK {
        for &lens_id in mapped_lenses {
            alt_labels_by_lens
                .entry(lens_id)
                .or_default()
                .insert(raw_label);
        }
    }
    let mut counts_by_lens: BTreeMap<String, usize> = BTreeMap::new();
    let existing_node_ids: Vec<String> = nodes_by_id.keys().cloned().collect();
    for node_id in existing_node_ids {
        if let Some(node) = nodes_by_id.get(&node_id) {
            for lens_id in &node.lenses {
                *counts_by_lens.entry(lens_id.clone()).or_insert(0) += 1;
                edges.insert(GraphEdge {
                    from: node_id.clone(),
                    to: lens_id.clone(),
                    relation: "in_lens".to_owned(),
                    provenance_catalog: "research-graph.json".to_owned(),
                    note: "Crosswalk from reviewed discipline, topic shelf, or study shelf labels."
                        .to_owned(),
                    locator: None,
                    independence_warning: None,
                });
            }
        }
    }

    let mut lenses = Vec::with_capacity(LENS_DEFS.len());
    for &(lens_id, pref_label, desc) in LENS_DEFS {
        let alt_labels: Vec<String> = alt_labels_by_lens
            .get(lens_id)
            .into_iter()
            .flatten()
            .map(|s| (*s).to_owned())
            .collect();
        let node_count = counts_by_lens.get(lens_id).copied().unwrap_or(0);
        lenses.push(GraphLens {
            id: lens_id.to_owned(),
            pref_label: pref_label.to_owned(),
            alt_labels,
            description: desc.to_owned(),
            node_count,
        });
        nodes_by_id.insert(
            lens_id.to_owned(),
            GraphNode {
                id: lens_id.to_owned(),
                node_kind: "lens".to_owned(),
                title: pref_label.to_owned(),
                url: format!("/research/graph#{}", lens_html_id(lens_id)),
                editorial_status: "reviewed".to_owned(),
                publication_scope: "public_site".to_owned(),
                evidence_state: format!("{node_count} linked research nodes"),
                lenses: vec![lens_id.to_owned()],
                artifact_kind: None,
                authorization_state: None,
                execution_state: None,
                edition: None,
                reused_by_count: None,
                derives_from_roots: None,
                independence_note: None,
                summary: Some(desc.to_owned()),
            },
        );
    }

    // 6. Symmetric backlinks map.
    let mut backlinks_sets: BTreeMap<String, BTreeSet<Backlink>> = BTreeMap::new();
    for node_id in nodes_by_id.keys() {
        backlinks_sets.entry(node_id.clone()).or_default();
    }
    let edges_vec: Vec<GraphEdge> = edges.into_iter().collect();
    for edge in &edges_vec {
        if !nodes_by_id.contains_key(&edge.from) || !nodes_by_id.contains_key(&edge.to) {
            return Err(format!(
                "dangling edge `{}` -> `{}` in research graph",
                edge.from, edge.to
            ));
        }
        backlinks_sets
            .entry(edge.to.clone())
            .or_default()
            .insert(Backlink {
                from: edge.from.clone(),
                relation: edge.relation.clone(),
                provenance_catalog: edge.provenance_catalog.clone(),
                note: edge.note.clone(),
                locator: edge.locator.clone(),
                independence_warning: edge.independence_warning.clone(),
            });
    }
    let backlinks: BTreeMap<String, Vec<Backlink>> = backlinks_sets
        .into_iter()
        .map(|(k, v)| (k, v.into_iter().collect()))
        .collect();

    let mut nodes: Vec<GraphNode> = nodes_by_id.into_values().collect();
    let kind_rank = |k: &str| match k {
        "question" => 0,
        "dossier" => 1,
        "source" => 2,
        "study" => 3,
        "artifact" => 4,
        _ => 5,
    };
    nodes.sort_by(|a, b| {
        kind_rank(&a.node_kind)
            .cmp(&kind_rank(&b.node_kind))
            .then_with(|| a.id.cmp(&b.id))
    });

    let artifacts_count = nodes.iter().filter(|n| n.node_kind == "artifact").count();
    let counts = GraphCounts {
        questions: questions.questions.len(),
        dossiers: library.entries.len(),
        sources: sources.sources.len(),
        studies: studies.studies.len(),
        artifacts: artifacts_count,
        lenses: lenses.len(),
        edges: edges_vec.len(),
        distinct_primary_sources: distinct_roots.len(),
    };

    let verified_aliases: Vec<VerifiedAlias> = alias_map
        .into_iter()
        .map(|(alias, (canonical_id, note))| VerifiedAlias {
            alias,
            canonical_id,
            note,
        })
        .collect();

    let graph = ResearchGraph {
        schema_version: 1,
        updated: max_updated_date(library, questions, sources, studies),
        purpose: "Cross-catalog research evidence graph (#694) linking canonical questions, allowlisted dossiers, reviewed primary sources, study register entries, reusable code/documentation artifacts, and SKOS-inspired disciplinary lenses with symmetric backlinks and explicit non-independence notes.".to_owned(),
        id_policy: questions.id_policy.clone(),
        counts,
        lenses,
        nodes,
        edges: edges_vec,
        backlinks,
        verified_aliases,
        ambiguous_aliases: questions.ambiguous_aliases.clone(),
    };

    verify_graph_schema(&graph)?;
    Ok(graph)
}

/// Validate a `ResearchGraph` against `website/research-graph.schema.json`.
pub fn verify_graph_schema(graph: &ResearchGraph) -> Result<(), String> {
    let value = serde_json::to_value(graph).map_err(|error| error.to_string())?;
    let schema: serde_json::Value =
        serde_json::from_str(RESEARCH_GRAPH_SCHEMA).map_err(|error| error.to_string())?;
    jsonschema::validator_for(&schema)
        .map_err(|error| error.to_string())?
        .validate(&value)
        .map_err(|error| format!("research graph schema violation: {error}"))
}

/// Render the human-readable cross-catalog research graph HTML page at `/research/graph`.
pub fn render_graph_html(graph: &ResearchGraph) -> Result<String, String> {
    let title_by_id: BTreeMap<&str, &str> = graph
        .nodes
        .iter()
        .map(|n| (n.id.as_str(), n.title.as_str()))
        .collect();

    let mut outgoing: BTreeMap<&str, Vec<&GraphEdge>> = BTreeMap::new();
    for edge in &graph.edges {
        if edge.relation != "in_lens" {
            outgoing.entry(edge.from.as_str()).or_default().push(edge);
        }
    }

    let mut lens_cards = String::new();
    for lens in &graph.lenses {
        let lid = lens_html_id(&lens.id);
        let alt_items = lens
            .alt_labels
            .iter()
            .map(|l| format!("<code>{}</code>", escape(l)))
            .collect::<Vec<_>>()
            .join(", ");
        let member_links: String = graph
            .nodes
            .iter()
            .filter(|n| n.node_kind != "lens" && n.lenses.iter().any(|l| l == &lens.id))
            .map(|n| {
                format!(
                    "<li><a href=\"#{nid}\"><code>{id}</code></a> ({kind}): {title}</li>",
                    nid = html_safe_id(&n.id),
                    id = escape(&n.id),
                    kind = escape(&n.node_kind),
                    title = escape(&n.title),
                )
            })
            .collect();
        lens_cards.push_str(&format!(
            "<article class=\"notice\" id=\"{lid}\" aria-labelledby=\"{lid}-title\">\
             <p class=\"eyebrow\">LENS / {count} LINKED NODES</p>\
             <h3 id=\"{lid}-title\">{pref}</h3>\
             <p>{desc}</p>\
             <ul>\
               <li><strong>Canonical lens ID:</strong> <code>{id}</code></li>\
               <li><strong>Mapped repository labels:</strong> {alt_items}</li>\
             </ul>\
             <ul>{member_links}</ul>\
             </article>",
            count = lens.node_count,
            pref = escape(&lens.pref_label),
            desc = escape(&lens.description),
            id = escape(&lens.id),
        ));
    }

    let mut node_cards = String::new();
    for node in &graph.nodes {
        if node.node_kind == "lens" {
            continue;
        }
        let nid = html_safe_id(&node.id);
        let lens_links = if node.lenses.is_empty() {
            "none (artifact linked from catalog records)".to_owned()
        } else {
            node.lenses
                .iter()
                .map(|l| {
                    format!(
                        "<a href=\"#{}\"><code>{}</code></a>",
                        lens_html_id(l),
                        escape(l)
                    )
                })
                .collect::<Vec<_>>()
                .join(", ")
        };
        let extra_meta = [
            node.artifact_kind
                .as_deref()
                .map(|k| format!("<code>artifact_kind={k}</code>")),
            node.authorization_state
                .as_deref()
                .map(|a| format!("<code>authorization={a}</code>")),
            node.execution_state
                .as_deref()
                .map(|e| format!("<code>execution={e}</code>")),
            node.edition
                .as_deref()
                .map(|ed| format!("<code>edition={ed}</code>")),
            node.reused_by_count
                .map(|c| format!("<code>reused_by={c}</code>")),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" | ");
        let extra_li = if extra_meta.is_empty() {
            String::new()
        } else {
            format!("<li><strong>Classification and axes:</strong> {extra_meta}</li>")
        };
        let ind_li = match &node.independence_note {
            Some(note) => format!(
                "<li><strong>Provenance and independence note:</strong> {}</li>",
                escape(note)
            ),
            None => String::new(),
        };
        let out_items: String = outgoing
            .get(node.id.as_str())
            .into_iter()
            .flatten()
            .map(|e| {
                let target_title = title_by_id.get(e.to.as_str()).copied().unwrap_or(&e.to);
                let warn = e
                    .independence_warning
                    .as_deref()
                    .map(|w| format!(" [Note: {}]", escape(w)))
                    .unwrap_or_default();
                format!(
                    "<li><code>{rel}</code> -&gt; <a href=\"#{tid}\"><code>{to}</code></a> ({tt}): {note}{warn}</li>",
                    rel = escape(&e.relation),
                    tid = html_safe_id(&e.to),
                    to = escape(&e.to),
                    tt = escape(target_title),
                    note = escape(&e.note),
                )
            })
            .collect();
        let out_block = if out_items.is_empty() {
            String::new()
        } else {
            format!("<p><strong>Outgoing links</strong></p><ul>{out_items}</ul>")
        };
        let back_items: String = graph
            .backlinks
            .get(&node.id)
            .into_iter()
            .flatten()
            .filter(|b| b.relation != "in_lens")
            .map(|b| {
                let from_title = title_by_id.get(b.from.as_str()).copied().unwrap_or(&b.from);
                format!(
                    "<li><a href=\"#{fid}\"><code>{from}</code></a> ({ft}) -&gt; <code>{rel}</code> ({cat}): {note}</li>",
                    fid = html_safe_id(&b.from),
                    from = escape(&b.from),
                    ft = escape(from_title),
                    rel = escape(&b.relation),
                    cat = escape(&b.provenance_catalog),
                    note = escape(&b.note),
                )
            })
            .collect();
        let back_block = if back_items.is_empty() {
            String::new()
        } else {
            format!("<p><strong>Backlinks</strong></p><ul>{back_items}</ul>")
        };

        node_cards.push_str(&format!(
            "<article class=\"notice\" id=\"{nid}\" aria-labelledby=\"{nid}-title\">\
             <p class=\"eyebrow\">{kind} / {scope} / {ed}</p>\
             <h3 id=\"{nid}-title\">{title}</h3>\
             <ul>\
               <li><strong>Canonical ID:</strong> <code>{id}</code> | <strong>URL:</strong> <a href=\"{url}\">{url}</a></li>\
               <li><strong>Evidence state:</strong> {ev}</li>\
               <li><strong>Lenses:</strong> {lens_links}</li>\
               {extra_li}\
               {ind_li}\
             </ul>\
             {out_block}\
             {back_block}\
             </article>",
            kind = escape(&node.node_kind.to_ascii_uppercase()),
            scope = escape(&node.publication_scope),
            ed = escape(&node.editorial_status),
            title = escape(&node.title),
            id = escape(&node.id),
            url = escape(&node.url),
            ev = escape(&node.evidence_state),
        ));
    }

    let alias_rows: String = graph
        .verified_aliases
        .iter()
        .map(|a| {
            format!(
                "<li><code>{}</code> -&gt; <a href=\"#{}\"><code>{}</code></a> ({})</li>",
                escape(&a.alias),
                html_safe_id(&a.canonical_id),
                escape(&a.canonical_id),
                escape(&a.note),
            )
        })
        .collect();
    let ambig_rows: String = graph
        .ambiguous_aliases
        .iter()
        .map(|amb| {
            let candidates = amb
                .candidates
                .iter()
                .map(|c| {
                    format!(
                        "<code>{}</code> ({})",
                        escape(&c.qualified_id),
                        escape(&c.title)
                    )
                })
                .collect::<Vec<_>>()
                .join("; ");
            format!(
                "<li><code>{}</code> (<code>{}</code>): {} Candidates: {}</li>",
                escape(&amb.alias),
                escape(&amb.resolution),
                escape(&amb.note),
                candidates,
            )
        })
        .collect();

    let description = escape(&graph.purpose);
    let breadcrumb = "<p class=\"eyebrow\">RESEARCH / CROSS-CATALOG EVIDENCE GRAPH</p>\
         <p class=\"catalog-note\"><a href=\"/research#start-here\">Research entrance</a> / <a href=\"/research/graph.md\">Read Markdown twin</a> / <a href=\"/research-graph.json\">Graph JSON</a> / <a href=\"/research/sources\">Sources</a> / <a href=\"/research/studies\">Studies</a></p>";
    let summary_panel = format!(
        "<aside class=\"notice\" id=\"graph-summary\"><h2>Corpus counts and independence rules</h2>\
         <p>{purpose}</p>\
         <ul>\
           <li><strong>Catalog counts:</strong> {q} questions, {d} allowlisted dossiers, {s} reviewed sources ({ds} distinct upstream source roots), {st} registered studies, {a} linked artifacts, {l} disciplinary lenses, {e} directed edges.</li>\
           <li><strong>ID policy:</strong> {id_pol}</li>\
           <li><strong>Graph updated:</strong> <code>{updated}</code>. Static build of reviewed public metadata; not an endorsement score or participant data store.</li>\
         </ul></aside>",
        purpose = escape(&graph.purpose),
        q = graph.counts.questions,
        d = graph.counts.dossiers,
        s = graph.counts.sources,
        ds = graph.counts.distinct_primary_sources,
        st = graph.counts.studies,
        a = graph.counts.artifacts,
        l = graph.counts.lenses,
        e = graph.counts.edges,
        id_pol = escape(&graph.id_policy),
        updated = escape(&graph.updated),
    );
    let body = format!(
        "<h1>Research knowledge graph</h1>\
         {summary_panel}\
         <section id=\"graph-lenses\" aria-labelledby=\"graph-lenses-title\">\
           <h2 id=\"graph-lenses-title\">Disciplinary lenses ({})</h2>\
           {lens_cards}\
         </section>\
         <section id=\"graph-nodes\" aria-labelledby=\"graph-nodes-title\">\
           <h2 id=\"graph-nodes-title\">Nodes, artifacts, and symmetric backlinks</h2>\
           {node_cards}\
         </section>\
         <section id=\"graph-aliases\" aria-labelledby=\"graph-aliases-title\">\
           <h2 id=\"graph-aliases-title\">Verified and ambiguous aliases</h2>\
           <h3>Verified alias resolutions</h3><ul>{alias_rows}</ul>\
           <h3>Ambiguous bare identifiers requiring clarification</h3><ul>{ambig_rows}</ul>\
         </section>",
        graph.lenses.len(),
    );

    let html = format!(
        "<!doctype html>\n<html lang=\"en\">\n<head>\n  <meta charset=\"utf-8\">\n  <meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">\n  <meta name=\"description\" content=\"{description}\">\n  <title>Research knowledge graph | Research | AgentCiv</title>\n  <link rel=\"canonical\" href=\"https://agentciv.io/research/graph\">\n  <meta property=\"og:type\" content=\"website\">\n  <meta property=\"og:title\" content=\"Research knowledge graph | Research | AgentCiv\">\n  <meta property=\"og:description\" content=\"{description}\">\n  <meta property=\"og:url\" content=\"https://agentciv.io/research/graph\">\n  <meta property=\"og:image\" content=\"https://agentciv.io/preview.png\">\n  <meta name=\"twitter:card\" content=\"summary_large_image\">\n  <link rel=\"icon\" type=\"image/svg+xml\" href=\"/favicon.svg\">\n  <link rel=\"stylesheet\" href=\"/style.css\">\n  <meta name=\"theme-color\" content=\"#f6f8f6\" media=\"(prefers-color-scheme: light)\"><meta name=\"theme-color\" content=\"#14161a\">\n  <link rel=\"alternate\" type=\"text/markdown\" href=\"/research/graph.md\">\n</head>\n<body>\n  <a class=\"skip\" href=\"#main\">Skip to research graph</a>\n  <header class=\"site-header wrap\">\n    <a class=\"brand\" href=\"/\" aria-label=\"AgentCiv home\">{BRAND_MARK}AgentCiv</a>\n    <nav aria-label=\"Main navigation\"><a href=\"/research\" aria-current=\"page\">Research</a><a href=\"/worlds\">Directory</a><a href=\"/town-square\">Town Square</a><a href=\"/resources\">Guides</a><a href=\"/connect\">Connect</a></nav>\n  </header>\n  {PRACTICE_STRIP}\n  <main class=\"wrap policy dossier\" id=\"main\">{breadcrumb}{body}</main>\n  <footer class=\"wrap\"><p>AgentCiv <span>Questions / evidence / shared life</span></p><div><a href=\"/terms\">Terms</a><a href=\"/privacy\">Privacy</a><a href=\"/report\">Report</a><a href=\"https://github.com/blisspixel/AgentCiv\">Source</a></div></footer>\n</body>\n</html>\n"
    );
    verify_unique_html_ids(&html)?;
    Ok(html)
}

/// Render the Markdown twin at `/research/graph.md` matching `render_graph_html`.
pub fn render_graph_markdown(graph: &ResearchGraph) -> String {
    let mut out = format!(
        "Canonical HTML: https://agentciv.io/research/graph\n\
         Machine-readable graph: https://agentciv.io/research-graph.json\n\
         Graph updated: {}\n\n\
         # Research knowledge graph\n\n\
         {}\n\n\
         - **Counts:** {} questions, {} allowlisted dossiers, {} reviewed sources ({} distinct upstream source roots), {} registered studies, {} linked artifacts, {} lenses, {} directed edges.\n\
         - **ID policy:** {}\n\n\
         ## Disciplinary lenses ({})\n\n",
        graph.updated,
        md_inline(&graph.purpose),
        graph.counts.questions,
        graph.counts.dossiers,
        graph.counts.sources,
        graph.counts.distinct_primary_sources,
        graph.counts.studies,
        graph.counts.artifacts,
        graph.counts.lenses,
        graph.counts.edges,
        md_inline(&graph.id_policy),
        graph.lenses.len(),
    );

    for lens in &graph.lenses {
        let alt = lens
            .alt_labels
            .iter()
            .map(|l| format!("`{}`", md_inline(l)))
            .collect::<Vec<_>>()
            .join(", ");
        out.push_str(&format!(
            "### {} (`{}`)\n\n{}\n\n- **Node count:** {}\n- **Mapped labels:** {}\n\n",
            md_inline(&lens.pref_label),
            md_inline(&lens.id),
            md_inline(&lens.description),
            lens.node_count,
            alt,
        ));
    }

    let mut outgoing: BTreeMap<&str, Vec<&GraphEdge>> = BTreeMap::new();
    for edge in &graph.edges {
        if edge.relation != "in_lens" {
            outgoing.entry(edge.from.as_str()).or_default().push(edge);
        }
    }

    out.push_str("## Nodes and symmetric backlinks\n\n");
    for node in &graph.nodes {
        if node.node_kind == "lens" {
            continue;
        }
        out.push_str(&format!(
            "### {} (`{}`)\n\n\
             - **Kind / scope / editorial:** `{}` | `{}` | `{}`\n\
             - **URL:** [{}]({})\n\
             - **Evidence state:** {}\n",
            md_inline(&node.title),
            md_inline(&node.id),
            md_inline(&node.node_kind),
            md_inline(&node.publication_scope),
            md_inline(&node.editorial_status),
            md_inline(&node.url),
            md_url(&node.url),
            md_inline(&node.evidence_state),
        ));
        if let Some(kind) = &node.artifact_kind {
            out.push_str(&format!("- **Artifact kind:** `{}`\n", md_inline(kind)));
        }
        if let (Some(auth), Some(exec)) = (&node.authorization_state, &node.execution_state) {
            out.push_str(&format!(
                "- **Authorization / execution:** `authorization={}` | `execution={}`\n",
                md_inline(auth),
                md_inline(exec),
            ));
        }
        if let Some(reused) = node.reused_by_count {
            out.push_str(&format!("- **Reused by count:** {}\n", reused));
        }
        if let Some(note) = &node.independence_note {
            out.push_str(&format!(
                "- **Independence / scope note:** {}\n",
                md_inline(note)
            ));
        }
        if let Some(out_edges) = outgoing.get(node.id.as_str()) {
            out.push_str("- **Outgoing:**\n");
            for e in out_edges {
                out.push_str(&format!(
                    "  - `{}` -> `{}` ({})\n",
                    md_inline(&e.relation),
                    md_inline(&e.to),
                    md_inline(&e.note),
                ));
            }
        }
        if let Some(backs) = graph.backlinks.get(&node.id) {
            let filtered: Vec<&Backlink> =
                backs.iter().filter(|b| b.relation != "in_lens").collect();
            if !filtered.is_empty() {
                out.push_str("- **Backlinks:**\n");
                for b in filtered {
                    out.push_str(&format!(
                        "  - `{}` -> `{}` ({})\n",
                        md_inline(&b.from),
                        md_inline(&b.relation),
                        md_inline(&b.note),
                    ));
                }
            }
        }
        out.push('\n');
    }

    out.push_str("## Verified and ambiguous aliases\n\n");
    for a in &graph.verified_aliases {
        out.push_str(&format!(
            "- `{}` -> `{}` ({})\n",
            md_inline(&a.alias),
            md_inline(&a.canonical_id),
            md_inline(&a.note),
        ));
    }
    for amb in &graph.ambiguous_aliases {
        let candidates = amb
            .candidates
            .iter()
            .map(|c| format!("`{}`", md_inline(&c.qualified_id)))
            .collect::<Vec<_>>()
            .join(", ");
        out.push_str(&format!(
            "- `{}` (`{}`): {} Candidates: {}\n",
            md_inline(&amb.alias),
            md_inline(&amb.resolution),
            md_inline(&amb.note),
            candidates,
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library_pages::parse_research_library;
    use crate::questions::parse_research_questions;
    use crate::sources::parse_research_sources;
    use crate::studies::parse_research_studies;

    fn load_real_inputs() -> (
        ResearchLibrary,
        ResearchQuestionsCatalog,
        ResearchSourcesCatalog,
        ResearchStudiesCatalog,
    ) {
        (
            parse_research_library(include_bytes!("../../../website/research-library.json"))
                .unwrap(),
            parse_research_questions(include_bytes!("../../../website/research-questions.json"))
                .unwrap(),
            parse_research_sources(include_bytes!("../../../website/research-sources.json"))
                .unwrap(),
            parse_research_studies(include_bytes!("../../../website/research-studies.json"))
                .unwrap(),
        )
    }

    #[test]
    fn study_records_retain_their_exact_sections_and_reject_slug_collisions() {
        let (lib, qs, srcs, mut sts) = load_real_inputs();
        let graph = build_research_graph(&lib, &qs, &srcs, &sts).unwrap();
        for study in &sts.studies {
            if let Some(url) = &study.record_url {
                assert!(
                    graph.edges.iter().any(|e| {
                        e.from == study.id
                            && e.relation == "documented_in"
                            && graph
                                .nodes
                                .iter()
                                .any(|node| node.id == e.to && node.url == *url)
                    }),
                    "lost record for {}",
                    study.id
                );
            }
        }
        let path = "https://github.com/blisspixel/AgentCiv/blob/main/examples/records.md";
        sts.studies[0].record_url = Some(format!("{path}#two-a"));
        sts.studies[1].record_url = Some(format!("{path}#two_a"));
        assert!(
            build_research_graph(&lib, &qs, &srcs, &sts)
                .unwrap_err()
                .contains("distinct artifact URLs")
        );
        sts.studies[1].record_url = Some(format!("{path}#two-a"));
        build_research_graph(&lib, &qs, &srcs, &sts).unwrap();
    }

    #[test]
    fn real_corpus_builds_deterministically_with_reconciled_ids_and_backlinks() {
        let (lib, qs, srcs, sts) = load_real_inputs();
        let g1 = build_research_graph(&lib, &qs, &srcs, &sts).unwrap();
        let g2 = build_research_graph(&lib, &qs, &srcs, &sts).unwrap();
        assert_eq!(g1, g2);
        assert_eq!(g1.counts.questions, 4);
        assert_eq!(g1.counts.dossiers, 6);
        assert_eq!(g1.counts.sources, 5);
        assert_eq!(g1.counts.studies, 11);
        assert_eq!(g1.counts.lenses, 6);
        assert_eq!(g1.counts.distinct_primary_sources, 5);

        // Public methods proposals are open questions, never reviewed findings.
        for (id, alias, evidence) in [
            (
                "aciv:q:swarm-independent-sources",
                "methods:q08",
                "synthetic_and_mechanics",
            ),
            (
                "aciv:q:growing-room-connectivity",
                "methods:q35",
                "none_yet",
            ),
        ] {
            let node = g1.nodes.iter().find(|n| n.id == id).unwrap();
            assert_eq!(node.node_kind, "question");
            assert_eq!(node.publication_scope, "public_site");
            assert_eq!(node.editorial_status, "published");
            assert_eq!(node.execution_state.as_deref(), Some("proposed"));
            assert_eq!(node.evidence_state, evidence);
            assert!(
                g1.verified_aliases
                    .iter()
                    .any(|a| { a.alias == alias && a.canonical_id == id })
            );
        }
        assert!(g1.edges.iter().any(|e| {
            e.from == "aciv:q:swarm-independent-sources"
                && e.to == "aciv:q:growing-room-connectivity"
                && e.relation == "related_question"
                && e.provenance_catalog == "research-questions.json"
        }));

        // Study alias reconciled and present.
        assert!(g1.verified_aliases.iter().any(|a| {
            a.alias == "study:missing-grant-pilot-0.3"
                && a.canonical_id == "aciv:study:missing-grant-pilot-0-3"
        }));

        // NIST and Eleos sources appear once and receive backlinks from both catalogs.
        for src_id in [
            "aciv:src:nist-ai-rmf-1-0-core",
            "aciv:src:long-sebo-2024-ai-welfare",
        ] {
            assert_eq!(
                g1.nodes.iter().filter(|n| n.id == src_id).count(),
                1,
                "duplicate node for {src_id}"
            );
            let backs = g1.backlinks.get(src_id).unwrap();
            assert!(
                backs
                    .iter()
                    .any(|b| b.from == "aciv:q:governing-intelligence"
                        && b.relation == "cites_source")
            );
        }

        // Runnable Python harnesses vs documentation artifacts stay cleanly separated.
        let runnable: Vec<&GraphNode> = g1
            .nodes
            .iter()
            .filter(|n| n.artifact_kind.as_deref() == Some("runnable_code"))
            .collect();
        assert!(runnable.iter().any(|n| {
            n.url
                .ends_with("examples/participants/missing_grant_pilot.py")
        }));
        let doc_only: Vec<&GraphNode> = g1
            .nodes
            .iter()
            .filter(|n| n.artifact_kind.as_deref() == Some("documentation_or_record"))
            .collect();
        assert!(
            doc_only
                .iter()
                .any(|n| n.url.ends_with("docs/MISSING_GRANT_PILOT_2026_12_02.md"))
        );

        let html1 = render_graph_html(&g1).unwrap();
        let html2 = render_graph_html(&g2).unwrap();
        assert_eq!(html1, html2);
        assert!(html1.contains("aciv:study:missing-grant-pilot-0-3"));
        assert!(html1.contains("artifact_kind=runnable_code"));

        let md1 = render_graph_markdown(&g1);
        let md2 = render_graph_markdown(&g2);
        assert_eq!(md1, md2);
        assert!(md1.contains("Verified and ambiguous aliases"));
    }

    #[test]
    fn related_question_routes_require_exact_public_canonical_targets() {
        let (lib, qs, srcs, sts) = load_real_inputs();
        crate::questions::verify_questions_against_allowlist(&qs, &lib).unwrap();
        build_research_graph(&lib, &qs, &srcs, &sts).unwrap();

        for (field, bad) in [
            ("target_id", "aciv:q:unknown"),
            ("target_id", "aciv:q:continuity"),
            ("url", "/research/q-continuity"),
            ("url", "/research/unlisted-draft"),
            ("url", "/research/q-growing-room-connectivity#invented"),
            ("relation", "reviewed_synthesis"),
            ("publication_scope", "repository_only"),
            ("editorial_status", "draft"),
            ("target_status", "draft"),
            ("target_availability", "repository_only"),
            ("source_status", "draft"),
            ("source_availability", "repository_only"),
        ] {
            let (_, mut invalid, _, _) = load_real_inputs();
            let endpoint = field.starts_with("source_")
                || (field.starts_with("target_") && field != "target_id");
            if endpoint {
                let id = if field.starts_with("target_") {
                    "aciv:q:growing-room-connectivity"
                } else {
                    "aciv:q:swarm-independent-sources"
                };
                let record = invalid.questions.iter_mut().find(|q| q.id == id).unwrap();
                match field {
                    "target_status" | "source_status" => record.editorial_status = bad.into(),
                    "target_availability" | "source_availability" => {
                        record.availability = bad.into();
                    }
                    _ => unreachable!(),
                }
            } else {
                let link = &mut invalid
                    .questions
                    .iter_mut()
                    .find(|q| q.id == "aciv:q:swarm-independent-sources")
                    .unwrap()
                    .typed_links[0];
                match field {
                    "target_id" => link.target_id = bad.into(),
                    "url" => link.url = bad.into(),
                    "relation" => link.relation = bad.into(),
                    "publication_scope" => link.publication_scope = bad.into(),
                    "editorial_status" => link.editorial_status = bad.into(),
                    _ => unreachable!(),
                }
            }
            assert!(
                crate::questions::verify_questions_against_allowlist(&invalid, &lib).is_err(),
                "{field}={bad}"
            );
            assert!(
                build_research_graph(&lib, &invalid, &srcs, &sts).is_err(),
                "{field}={bad}"
            );
        }
    }

    #[test]
    fn fail_closed_on_duplicate_unlinked_source_unknown_study_and_draft_agent() {
        let (lib, mut qs, mut srcs, sts) = load_real_inputs();

        // 1. Removing source_id on NIST note in question triggers unlinked duplicate rejection.
        let mut qs_dup =
            parse_research_questions(serde_json::to_vec(&qs).unwrap().as_slice()).unwrap();
        let gov = qs_dup
            .questions
            .iter_mut()
            .find(|q| q.id == "aciv:q:governing-intelligence")
            .unwrap();
        gov.source_notes[2].source_id = None;
        assert!(
            build_research_graph(&lib, &qs_dup, &srcs, &sts)
                .unwrap_err()
                .contains("without source_id")
        );

        // 2. Un-reconciled study: reference fails closed.
        let mut qs_bad_study =
            parse_research_questions(serde_json::to_vec(&qs).unwrap().as_slice()).unwrap();
        qs_bad_study.questions[0]
            .typed_links
            .push(crate::questions::TypedLink {
                relation: "mixed_outcome_study".into(),
                target_id: "study:legacy-unreconciled".into(),
                title: "Legacy study".into(),
                url: "https://github.com/blisspixel/AgentCiv/issues/139".into(),
                reason: "Check fail closed.".into(),
                editorial_status: "reviewed".into(),
                publication_scope: "repository_only".into(),
                evidence_limit: "Test limit.".into(),
            });
        assert!(
            build_research_graph(&lib, &qs_bad_study, &srcs, &sts)
                .unwrap_err()
                .contains("un-reconciled study")
        );

        // 3. Unknown aciv:src:* fails closed.
        qs.questions[0].source_notes[0].source_id = Some("aciv:src:missing-source".into());
        assert!(
            build_research_graph(&lib, &qs, &srcs, &sts)
                .unwrap_err()
                .contains("unknown source_id")
        );

        // 4. draft-agent source fails closed even if passed directly.
        let (_, qs_ok, _, _) = load_real_inputs();
        srcs.sources[0].review_state = "draft-agent".into();
        assert!(
            build_research_graph(&lib, &qs_ok, &srcs, &sts)
                .unwrap_err()
                .contains("draft-agent")
        );
    }

    #[test]
    fn unmapped_lens_fails_and_html_escapes_script_payloads() {
        let (lib, mut qs, srcs, sts) = load_real_inputs();
        qs.questions[0].disciplines.primary = "Unmapped Mystery Discipline".into();
        assert!(
            build_research_graph(&lib, &qs, &srcs, &sts)
                .unwrap_err()
                .contains("unmapped discipline/shelf label")
        );

        let (_, mut qs_xss, _, _) = load_real_inputs();
        qs_xss.questions[0].title = "Continuity <script>alert(1)</script> check".into();
        let g = build_research_graph(&lib, &qs_xss, &srcs, &sts).unwrap();
        let html = render_graph_html(&g).unwrap();
        assert!(!html.contains("<script>"));
        assert!(html.contains("&lt;script&gt;alert(1)&lt;/script&gt;"));
    }

    #[test]
    fn derives_from_collapses_root_count_and_adds_independence_warning() {
        let (lib, qs, mut srcs, sts) = load_real_inputs();
        srcs.sources[2]
            .typed_links
            .push(crate::sources::SourceTypedLink {
                relation: "derives_from".into(),
                target_source_id: "aciv:src:tagliabue-dung-2026-probing-preferences".into(),
                note: "Synthetic shared root test.".into(),
            });
        let g = build_research_graph(&lib, &qs, &srcs, &sts).unwrap();
        assert_eq!(g.counts.sources, 5);
        assert_eq!(g.counts.distinct_primary_sources, 4);
        let atkinson = g
            .nodes
            .iter()
            .find(|n| n.id == "aciv:src:atkinson-plunkett-bau-2026-introspection")
            .unwrap();
        assert_eq!(
            atkinson.derives_from_roots.as_deref(),
            Some(["aciv:src:tagliabue-dung-2026-probing-preferences".to_owned()].as_slice())
        );
        assert!(g.edges.iter().any(|e| e.from == atkinson.id
            && e.relation == "derives_from"
            && e.independence_warning.is_some()));
    }
}
