//! Deterministic research discovery indexes (`/research-search.json`,
//! `/research-neighborhoods.json`), the dependency-free search page
//! (`/research/search`, `/research/search.md`), landing statistics, and curated
//! entry points for #740.
//!
//! Public catalog details enrich the validated `ResearchGraph`, so counts,
//! facets, and neighbor links come from the same typed records as the graph. Only
//! public, non-draft question, dossier, source, and study nodes are indexed; artifact
//! nodes (which can be repository-only drafts) never enter an index.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::escape;
use crate::graph::{GraphNode, ResearchGraph};
use crate::library_pages::{self, valid_fragment, valid_slug};
use crate::library_pages::{BRAND_MARK, PRACTICE_STRIP};
use crate::questions::{md_inline, md_url, verify_unique_html_ids};

/// JSON Schema governing generated `research-search.json`.
pub(crate) const RESEARCH_SEARCH_SCHEMA: &str =
    include_str!("../../../website/research-search.schema.json");
/// JSON Schema governing generated `research-neighborhoods.json`.
pub(crate) const RESEARCH_NEIGHBORHOODS_SCHEMA: &str =
    include_str!("../../../website/research-neighborhoods.schema.json");
/// Dependency-free client script served from the site origin.
pub(crate) const SEARCH_SCRIPT: &str = include_str!("../../../website/research-search.js");

/// Public route slug under `/research/<slug>` for the search page.
pub(crate) const SEARCH_ROUTE_SLUG: &str = "search";

/// Version label carried by both generated indexes.
pub(crate) const INDEX_VERSION: &str = "agentciv-research-discovery/0.1-draft";
/// Results shown per page by the search script (and recorded in the manifest).
pub(crate) const PAGE_SIZE: usize = 25;
/// Upper bound of neighbors listed for one record.
pub(crate) const MAX_NEIGHBORS: usize = 25;
/// Upper bound of records the static browse list shows per type without JavaScript.
const NOSCRIPT_BROWSE_LIMIT: usize = 25;
/// Hard ceiling on indexed records; larger corpora need a sharded index.
pub(crate) const MAX_INDEXED_RECORDS: usize = 20_000;

const INDEXED_KINDS: [&str; 4] = ["question", "dossier", "source", "study"];

/// Kind label used in facets and prose.
fn kind_label(kind: &str) -> &'static str {
    match kind {
        "question" => "Question",
        "dossier" => "Dossier",
        "source" => "Source",
        "study" => "Study",
        _ => "Record",
    }
}

fn kind_priority(kind: &str) -> usize {
    INDEXED_KINDS
        .iter()
        .position(|candidate| *candidate == kind)
        .unwrap_or(INDEXED_KINDS.len())
}

/// Collection statistics computed only from typed catalog records.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct IndexCounts {
    pub records: usize,
    pub questions: usize,
    pub dossiers: usize,
    pub sources: usize,
    pub studies: usize,
    pub lenses: usize,
    pub edges: usize,
    pub distinct_primary_sources: usize,
}

/// One selectable facet value and the number of indexed records carrying it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct FacetValue {
    pub value: String,
    pub label: String,
    pub count: usize,
}

/// All facets, each sorted by value.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Facets {
    pub kind: Vec<FacetValue>,
    pub lens: Vec<FacetValue>,
    pub status: Vec<FacetValue>,
    pub state: Vec<FacetValue>,
    pub topic: Vec<FacetValue>,
    pub year: Vec<FacetValue>,
    pub source_type: Vec<FacetValue>,
    pub read_depth: Vec<FacetValue>,
}

/// A curated entry point with the reason it is shown.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct EntryPoint {
    pub lens: String,
    pub lens_label: String,
    pub id: String,
    pub title: String,
    pub url: String,
    pub kind: String,
    pub reason: String,
    pub status: String,
    pub state: String,
}

/// Catalog fields that the evidence graph does not duplicate.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Details {
    /// Superseded question editions with a separate pinned catalog.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub earlier_editions: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub topic: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub checked: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub source_type: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub read_depth: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub identifier: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub citation: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub locator: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub limit: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub authorization: String,
    #[serde(skip)]
    words: String,
}

/// One searchable public record.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SearchRecord {
    pub id: String,
    pub kind: String,
    pub title: String,
    pub url: String,
    pub markdown_url: String,
    pub status: String,
    pub state: String,
    pub lenses: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edition: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub aliases: Vec<String>,
    pub summary: String,
    pub details: Details,
    /// Lowercase normalized text the script matches query terms against.
    pub text: String,
}

/// Versioned static search manifest and records.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SearchIndex {
    pub schema_version: u32,
    pub index_version: String,
    pub snapshot: String,
    pub revision: String,
    pub updated: String,
    pub scope: String,
    pub page_size: usize,
    pub counts: IndexCounts,
    pub facets: Facets,
    pub entry_points: Vec<EntryPoint>,
    pub records: Vec<SearchRecord>,
    pub ambiguous_aliases: Vec<String>,
}

/// One typed link from a record to another indexed public record.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Neighbor {
    pub id: String,
    pub relation: String,
    pub direction: String,
    pub note: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub locator: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub independence_warning: Option<String>,
}

/// Bounded one-hop neighborhood of one record.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Neighborhood {
    pub neighbors: Vec<Neighbor>,
    pub omitted: usize,
}

/// Versioned neighborhoods file keyed by record ID.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Neighborhoods {
    pub schema_version: u32,
    pub index_version: String,
    pub snapshot: String,
    pub revision: String,
    pub updated: String,
    pub max_neighbors: usize,
    pub neighborhoods: BTreeMap<String, Neighborhood>,
}

/// Both generated discovery documents.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Discovery {
    pub search: SearchIndex,
    pub neighborhoods: Neighborhoods,
}

/// Lowercase Unicode alphanumeric words separated by single spaces.
pub(crate) fn normalize_text(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut pending_space = false;
    for ch in raw.chars() {
        if ch.is_alphanumeric() {
            if pending_space && !out.is_empty() {
                out.push(' ');
            }
            pending_space = false;
            out.extend(ch.to_lowercase());
        } else {
            pending_space = true;
        }
    }
    out
}

fn is_indexable(node: &GraphNode) -> bool {
    INDEXED_KINDS.contains(&node.node_kind.as_str())
        && node.publication_scope == "public_site"
        && matches!(
            node.editorial_status.as_str(),
            "reviewed" | "published" | "cited" | "checked"
        )
        && !node.evidence_state.contains("retracted_or_withdrawn")
}

fn markdown_url_for(url: &str) -> String {
    let base = url.split('#').next().unwrap_or(url);
    format!("{base}.md")
}

fn facet_values(
    counts: BTreeMap<String, usize>,
    labels: &BTreeMap<String, String>,
) -> Vec<FacetValue> {
    counts
        .into_iter()
        .map(|(value, count)| FacetValue {
            label: labels.get(&value).cloned().unwrap_or_else(|| value.clone()),
            value,
            count,
        })
        .collect()
}

fn pick_entry_points(graph: &ResearchGraph, records: &[SearchRecord]) -> Vec<EntryPoint> {
    let mut chosen: BTreeSet<&str> = BTreeSet::new();
    let mut out = Vec::new();
    for lens in &graph.lenses {
        let mut candidates: Vec<&SearchRecord> = records
            .iter()
            .filter(|record| record.lenses.iter().any(|l| l == &lens.id))
            .filter(|record| !chosen.contains(record.id.as_str()))
            .collect();
        candidates.sort_by(|a, b| {
            kind_priority(&a.kind)
                .cmp(&kind_priority(&b.kind))
                .then_with(|| a.id.cmp(&b.id))
        });
        if let Some(record) = candidates.first().filter(|r| {
            out.iter()
                .filter(|e: &&EntryPoint| e.kind == r.kind)
                .count()
                < NOSCRIPT_BROWSE_LIMIT
        }) {
            chosen.insert(record.id.as_str());
            out.push(EntryPoint {
                lens: lens.id.clone(),
                lens_label: lens.pref_label.clone(),
                id: record.id.clone(),
                title: record.title.clone(),
                url: record.url.clone(),
                kind: record.kind.clone(),
                status: record.status.clone(),
                state: record.state.clone(),
                reason: format!(
                    "First {} tagged {} in fixed order (question, dossier, source, study, then ID). Not ranked by visits, popularity, or counts.",
                    kind_label(&record.kind).to_ascii_lowercase(),
                    lens.pref_label
                ),
            });
        }
    }
    out
}

/// Project only selected public fields. In particular, never flatten an entire
/// question (it can reference drafts, withdrawn contributions and discussion).
pub(crate) fn from_catalogs(
    graph: &ResearchGraph,
    library: &crate::ResearchLibrary,
    questions: &crate::ResearchQuestionsCatalog,
    sources: &crate::ResearchSourcesCatalog,
    studies: &crate::ResearchStudiesCatalog,
) -> Result<Discovery, String> {
    let mut extra = BTreeMap::new();
    let allowed = library_pages::allowed_sources_set(library);
    for d in &library.entries {
        let source = library_pages::compiled_source(&d.source)?;
        extra.insert(
            format!("dossier:{}", d.slug),
            Details {
                checked: d.reviewed.clone(),
                words: library_pages::render_dossier_markdown(d, source, &allowed),
                ..Details::default()
            },
        );
    }
    for q in &questions.questions {
        let mut words = vec![q.question.clone(), q.disciplines.primary.clone()];
        words.extend(q.disciplines.secondary.iter().cloned());
        for view in &q.perspectives {
            if matches!(view.status.as_str(), "active" | "active_dissent") {
                words.extend([
                    view.kind.clone(),
                    view.stance_or_claim.clone(),
                    view.strongest_counterargument.clone(),
                    view.assumptions_and_limits.clone(),
                ]);
            }
        }
        for rev in &q.revisions {
            words.extend([rev.edition.clone(), rev.kind.clone(), rev.summary.clone()]);
        }
        extra.insert(
            q.id.clone(),
            Details {
                earlier_editions: q
                    .earlier_editions()
                    .map(|rev| (rev.edition.clone(), rev.git_commit.clone()))
                    .collect(),
                topic: q.disciplines.topic_shelf.clone(),
                checked: q.last_source_check.clone(),
                words: words.join(" "),
                ..Details::default()
            },
        );
    }
    for s in &sources.sources {
        extra.insert(
            s.id.clone(),
            Details {
                topic: s.topic_shelf.clone(),
                checked: s.checked_date.clone(),
                source_type: s.source_type.clone(),
                read_depth: s.read_depth.clone(),
                identifier: s.identifier.clone(),
                citation: s.citation.clone(),
                locator: s.locator.clone(),
                limit: s.does_not_establish.clone(),
                words: s.why_it_matters.clone(),
                ..Details::default()
            },
        );
    }
    for st in &studies.studies {
        extra.insert(
            st.id.clone(),
            Details {
                topic: st.aspiration_or_shelf.clone(),
                authorization: st.authorization_state.clone(),
                limit: st.remaining_uncertainty.clone(),
                words: format!("{} {}", st.main_comparison, st.study_kind),
                ..Details::default()
            },
        );
    }
    project(graph, extra)
}

#[cfg(test)]
fn build_discovery(graph: &ResearchGraph) -> Result<Discovery, String> {
    project(graph, BTreeMap::new())
}

fn project(
    graph: &ResearchGraph,
    mut extra: BTreeMap<String, Details>,
) -> Result<Discovery, String> {
    let lens_labels: BTreeMap<String, String> = graph
        .lenses
        .iter()
        .map(|lens| (lens.id.clone(), lens.pref_label.clone()))
        .collect();
    let mut aliases: BTreeMap<&str, Vec<String>> = BTreeMap::new();
    for alias in &graph.verified_aliases {
        aliases
            .entry(alias.canonical_id.as_str())
            .or_default()
            .push(alias.alias.clone());
    }
    let mut nodes: Vec<&GraphNode> = graph.nodes.iter().filter(|n| is_indexable(n)).collect();
    nodes.sort_by(|a, b| a.id.cmp(&b.id));
    if nodes.len() > MAX_INDEXED_RECORDS {
        return Err(format!(
            "research search index would exceed {MAX_INDEXED_RECORDS} records; shard the index first"
        ));
    }
    let mut seen = BTreeSet::new();
    let mut records = Vec::with_capacity(nodes.len());
    for node in &nodes {
        if !seen.insert(node.id.as_str()) {
            return Err(format!(
                "duplicate research record id in index: {}",
                node.id
            ));
        }
        let (base, fragment) = node
            .url
            .split_once('#')
            .map_or((node.url.as_str(), None), |(a, b)| (a, Some(b)));
        if !base.strip_prefix("/research/").is_some_and(valid_slug)
            || fragment.is_some_and(|f| !valid_fragment(f))
        {
            return Err(format!(
                "{}: record url must be a site-relative path",
                node.id
            ));
        }
        let mut node_aliases = aliases.remove(node.id.as_str()).unwrap_or_default();
        node_aliases.sort();
        let summary = node.summary.clone().unwrap_or_default();
        let mut lens_ids = node.lenses.clone();
        lens_ids.sort();
        lens_ids.dedup();
        let mut details = extra.remove(&node.id).unwrap_or_default();
        let lens_text: Vec<&str> = lens_ids
            .iter()
            .filter_map(|id| graph.lenses.iter().find(|lens| lens.id == *id))
            // Raw crosswalk labels belong to the records that actually use them.
            // A shared lens is not evidence that every record covers each subfield.
            .map(|l| l.pref_label.as_str())
            .collect();
        let text = normalize_text(
            &[
                &node.id,
                &node.title,
                &summary,
                &node_aliases.join(" "),
                &lens_text.join(" "),
                node.edition.as_deref().unwrap_or(""),
                &node.evidence_state,
                &details.topic,
                &details.citation,
                &details.identifier,
                &details.locator,
                &details.limit,
                &details.words,
            ]
            .join(" "),
        );
        details.words = String::new();
        records.push(SearchRecord {
            id: node.id.clone(),
            kind: node.node_kind.clone(),
            title: node.title.clone(),
            url: node.url.clone(),
            markdown_url: markdown_url_for(&node.url),
            status: node.editorial_status.clone(),
            state: node.evidence_state.clone(),
            lenses: lens_ids,
            edition: node.edition.clone(),
            aliases: node_aliases,
            summary,
            details,
            text,
        });
    }

    let mut kind_counts = BTreeMap::new();
    let mut lens_counts = BTreeMap::new();
    let mut status_counts = BTreeMap::new();
    let mut state_counts = BTreeMap::new();
    for record in &records {
        *kind_counts.entry(record.kind.clone()).or_insert(0) += 1;
        for lens in &record.lenses {
            *lens_counts.entry(lens.clone()).or_insert(0) += 1;
        }
        *status_counts.entry(record.status.clone()).or_insert(0) += 1;
        *state_counts.entry(record.state.clone()).or_insert(0) += 1;
    }
    let kind_labels: BTreeMap<String, String> = INDEXED_KINDS
        .iter()
        .map(|kind| ((*kind).to_owned(), kind_label(kind).to_owned()))
        .collect();
    let count_values = |select: fn(&Details) -> &str| {
        let mut counts = BTreeMap::new();
        for value in records
            .iter()
            .map(|r| select(&r.details))
            .filter(|s| !s.is_empty())
        {
            *counts.entry(value.to_owned()).or_insert(0) += 1;
        }
        facet_values(counts, &BTreeMap::new())
    };
    let by_kind = |kind: &str| kind_counts.get(kind).copied().unwrap_or_default();
    let mut counts = IndexCounts {
        records: records.len(),
        questions: by_kind("question"),
        dossiers: by_kind("dossier"),
        sources: by_kind("source"),
        studies: by_kind("study"),
        lenses: lens_counts.len(),
        edges: 0,
        distinct_primary_sources: nodes
            .iter()
            .filter(|n| n.node_kind == "source" && n.derives_from_roots.is_none())
            .count(),
    };
    let facets = Facets {
        topic: count_values(|d| &d.topic),
        year: count_values(|d| d.checked.get(..4).unwrap_or_default()),
        source_type: count_values(|d| &d.source_type),
        read_depth: count_values(|d| &d.read_depth),
        kind: facet_values(kind_counts, &kind_labels),
        lens: facet_values(lens_counts, &lens_labels),
        status: facet_values(status_counts, &BTreeMap::new()),
        state: facet_values(state_counts, &BTreeMap::new()),
    };
    let entry_points = pick_entry_points(graph, &records);
    let indexed: BTreeSet<&str> = records.iter().map(|r| r.id.as_str()).collect();
    let mut grouped: BTreeMap<&str, Vec<Neighbor>> = BTreeMap::new();
    for edge in &graph.edges {
        if edge.relation == "in_lens"
            || edge.from == edge.to
            || !indexed.contains(edge.from.as_str())
            || !indexed.contains(edge.to.as_str())
        {
            continue;
        }
        counts.edges += 1;
        for (owner, other, direction) in [
            (edge.from.as_str(), edge.to.as_str(), "out"),
            (edge.to.as_str(), edge.from.as_str(), "in"),
        ] {
            grouped.entry(owner).or_default().push(Neighbor {
                id: other.to_owned(),
                relation: edge.relation.clone(),
                direction: direction.to_owned(),
                note: edge.note.clone(),
                locator: edge.locator.clone(),
                independence_warning: edge.independence_warning.clone(),
            });
        }
    }
    let mut neighborhoods = BTreeMap::new();
    for record in &records {
        let mut neighbors = grouped.remove(record.id.as_str()).unwrap_or_default();
        neighbors.sort_by(|a, b| {
            a.relation
                .cmp(&b.relation)
                .then_with(|| a.id.cmp(&b.id))
                .then_with(|| a.direction.cmp(&b.direction))
        });
        neighbors.dedup();
        let omitted = neighbors.len().saturating_sub(MAX_NEIGHBORS);
        neighbors.truncate(MAX_NEIGHBORS);
        neighborhoods.insert(record.id.clone(), Neighborhood { neighbors, omitted });
    }

    let revision = crate::markdown::source_revision();
    let ambiguous_aliases: Vec<_> = graph
        .ambiguous_aliases
        .iter()
        .map(|a| a.alias.clone())
        .collect();
    let snapshot = crate::corpus::sha256_prefixed(
        &serde_json::to_vec(&(
            INDEX_VERSION,
            &revision,
            &records,
            &facets,
            &ambiguous_aliases,
            &neighborhoods,
        ))
        .map_err(|err| err.to_string())?,
    );
    let search = SearchIndex {
        ambiguous_aliases,
        revision: revision.clone(), snapshot: snapshot.clone(),
        schema_version: 1,
        index_version: INDEX_VERSION.to_owned(),
        updated: graph.updated.clone(),
        scope: "Public allowlisted question, dossier, source, and study records only. Unreviewed drafts, repository-only artifacts, and private material are never indexed.".to_owned(),
        page_size: PAGE_SIZE,
        counts,
        facets,
        entry_points,
        records,
    };
    let neighborhoods = Neighborhoods {
        revision,
        snapshot,
        schema_version: 1,
        index_version: INDEX_VERSION.to_owned(),
        updated: graph.updated.clone(),
        max_neighbors: MAX_NEIGHBORS,
        neighborhoods,
    };
    let discovery = Discovery {
        search,
        neighborhoods,
    };
    verify_discovery(&discovery, graph)?;
    Ok(discovery)
}

/// Check both indexes against their schemas and against the graph they came from.
pub fn verify_discovery(discovery: &Discovery, graph: &ResearchGraph) -> Result<(), String> {
    validate_against(
        &serde_json::to_value(&discovery.search).map_err(|error| error.to_string())?,
        RESEARCH_SEARCH_SCHEMA,
        "research search index",
    )?;
    validate_against(
        &serde_json::to_value(&discovery.neighborhoods).map_err(|error| error.to_string())?,
        RESEARCH_NEIGHBORHOODS_SCHEMA,
        "research neighborhoods",
    )?;
    let search = &discovery.search;
    let graph_ids: BTreeMap<&str, &GraphNode> =
        graph.nodes.iter().map(|n| (n.id.as_str(), n)).collect();
    let mut ids = BTreeSet::new();
    for record in &search.records {
        let Some(node) = graph_ids.get(record.id.as_str()) else {
            return Err(format!("indexed record {} is not a graph node", record.id));
        };
        if !is_indexable(node) {
            return Err(format!(
                "indexed record {} is not a public non-draft record",
                record.id
            ));
        }
        if !ids.insert(record.id.as_str()) {
            return Err(format!("duplicate indexed record {}", record.id));
        }
    }
    let by_kind = |kind: &str| search.records.iter().filter(|r| r.kind == kind).count();
    if search.counts.records != search.records.len()
        || search.counts.questions != by_kind("question")
        || search.counts.dossiers != by_kind("dossier")
        || search.counts.sources != by_kind("source")
        || search.counts.studies != by_kind("study")
    {
        return Err("search counts disagree with the indexed typed records".into());
    }
    for facet in [
        &search.facets.kind,
        &search.facets.lens,
        &search.facets.status,
        &search.facets.state,
        &search.facets.year,
        &search.facets.source_type,
        &search.facets.read_depth,
        &search.facets.topic,
    ] {
        if facet
            .iter()
            .any(|value| value.count == 0 || value.count > search.records.len())
        {
            return Err("facet count is out of range".into());
        }
    }
    let hoods = &discovery.neighborhoods;
    if search.snapshot != hoods.snapshot || search.revision != hoods.revision {
        return Err("discovery snapshot mismatch".into());
    }
    if hoods.neighborhoods.len() != search.records.len() {
        return Err("neighborhoods must cover exactly the indexed records".into());
    }
    for (id, hood) in &hoods.neighborhoods {
        if !ids.contains(id.as_str()) {
            return Err(format!("neighborhood for unindexed record {id}"));
        }
        if hood.neighbors.len() > hoods.max_neighbors {
            return Err(format!("neighborhood of {id} exceeds the bound"));
        }
        if let Some(bad) = hood.neighbors.iter().find(|n| !ids.contains(n.id.as_str())) {
            return Err(format!(
                "neighbor {} of {id} is not an indexed record",
                bad.id
            ));
        }
    }
    for point in &search.entry_points {
        if !ids.contains(point.id.as_str()) {
            return Err(format!("entry point {} is not an indexed record", point.id));
        }
    }
    Ok(())
}

fn validate_against(value: &serde_json::Value, schema: &str, label: &str) -> Result<(), String> {
    let schema: serde_json::Value =
        serde_json::from_str(schema).map_err(|error| error.to_string())?;
    jsonschema::validator_for(&schema)
        .map_err(|error| error.to_string())?
        .validate(value)
        .map_err(|error| format!("{label} schema violation: {error}"))
}

/// Serialize the search index as compact deterministic JSON.
pub fn search_json(discovery: &Discovery) -> Result<String, String> {
    serde_json::to_string(&discovery.search).map_err(|error| error.to_string())
}

/// Auxiliary browser transport. Keep the canonical index and snapshot intact.
/// First occurrence gives each word a single BMP code unit. Skip JSON control
/// characters, quotes, backslashes and surrogates so decoding needs no escapes.
pub(crate) fn browser_pack(index: &SearchIndex, canonical_bytes: usize) -> Option<String> {
    if !(512 * 1024..=25 * 1024 * 1024).contains(&canonical_bytes) {
        return None;
    }
    let mut codes = BTreeMap::new();
    let mut dictionary = Vec::new();
    let mut search = index.clone();
    for (record, source) in search.records.iter_mut().zip(&index.records) {
        record.text.clear();
        for word in source.text.split(' ') {
            let code = match codes.entry(word) {
                std::collections::btree_map::Entry::Occupied(entry) => *entry.get(),
                std::collections::btree_map::Entry::Vacant(entry) => {
                    // JS reads a single code unit per word, starting at U+0060.
                    let code = char::from_u32(96 + dictionary.len() as u32)?;
                    dictionary.push(word);
                    *entry.insert(code)
                }
            };
            record.text.push(code);
        }
    }
    let packed = serde_json::to_string(&("words-v1", dictionary, search)).ok()?;
    // Require substantial raw savings before offering this representation.
    (packed.len() * 4 <= canonical_bytes * 3).then_some(packed)
}

/// Serialize the neighborhoods as compact deterministic JSON.
pub fn neighborhoods_json(discovery: &Discovery) -> Result<String, String> {
    serde_json::to_string(&discovery.neighborhoods).map_err(|error| error.to_string())
}

fn render_entry_points(search: &SearchIndex) -> String {
    let mut points = String::new();
    for point in &search.entry_points {
        points.push_str(&format!(
            "<li><a href=\"{url}\">{title}</a> <code>{id}</code> ({kind}, {lens}, {status}, {state}). <span class=\"world-note\">Why shown: {reason}</span></li>",
            url = escape(&point.url),
            title = escape(&point.title),
            id = escape(&point.id),
            kind = escape(&point.kind),
            status = escape(&point.status),
            state = escape(&point.state),
            lens = escape(&point.lens_label),
            reason = escape(&point.reason),
        ));
    }
    let points = if points.is_empty() {
        "<p>No entry points yet: no public record carries a lens.</p>".to_owned()
    } else {
        format!("<ul>{points}</ul>")
    };
    format!(
        "<details class=\"rs-start\"><summary>Start with a discipline</summary>{points}</details>"
    )
}

pub fn render_landing_discovery(search: &SearchIndex) -> String {
    let c = &search.counts;
    let reviewed_questions = search
        .records
        .iter()
        .filter(|r| r.kind == "question" && r.status == "reviewed")
        .count();
    let published_questions = search
        .records
        .iter()
        .filter(|r| r.kind == "question" && r.status == "published")
        .count();
    let empty = if search.entry_points.is_empty() {
        "<p>No entry points yet.</p>"
    } else {
        ""
    };
    format!(
        r##"<section class="discover" id="discover" aria-labelledby="discover-title">
         <div class="section-heading"><h2 id="discover-title">Explore the collection</h2><a class="button" href="/research/search">Search and filter records</a></div>
         <dl class="collection-stats"><div><dt>Canonical questions</dt><dd>{questions}</dd></div><div><dt>Dossiers</dt><dd>{dossiers}</dd></div><div><dt>Source notes</dt><dd>{sources}</dd></div><div><dt>Studies</dt><dd>{studies}</dd></div></dl>
         <p class="world-note">Canonical questions: {reviewed_questions} reviewed, {published_questions} published. Published questions include open methods proposals, not additional papers or established findings. The <a href="#methods">separate methods guide</a> contains proposals not all represented in this catalog. Studies include proposals. Source notes may share evidence.</p>
         {empty}
         </section>"##,
        questions = c.questions,
        reviewed_questions = reviewed_questions,
        published_questions = published_questions,
        dossiers = c.dossiers,
        sources = c.sources,
        studies = c.studies,
    )
}

fn browse_rows<'a>(search: &'a SearchIndex, kind: &str) -> (Vec<&'a SearchRecord>, usize) {
    // Featured links also consume the per-kind static page budget.
    let featured: BTreeSet<_> = search
        .entry_points
        .iter()
        .filter(|p| p.kind == kind)
        .map(|p| p.id.as_str())
        .collect();
    let available = NOSCRIPT_BROWSE_LIMIT.saturating_sub(featured.len());
    let mut others = search
        .records
        .iter()
        .filter(|r| r.kind == kind && !featured.contains(r.id.as_str()));
    let rows = others.by_ref().take(available).collect();
    (rows, others.count())
}

/// Render `/research/search` (HTML). Works without JavaScript through bounded browse lists.
pub fn render_search_html(search: &SearchIndex, use_pack: bool) -> Result<String, String> {
    let transport = if use_pack {
        format!(r#" data-packed="{}""#, escape(&search.snapshot))
    } else {
        String::new()
    };
    let mut browse = String::new();
    for kind in INDEXED_KINDS {
        let (rows, more) = browse_rows(search, kind);
        if rows.is_empty() && more == 0 {
            continue;
        }
        let items: String = rows
            .iter()
            .map(|r| {
                format!(
                    "<li><a href=\"{url}\">{title}</a> <code>{id}</code> <span class=\"world-note\">status {status}; state {state}</span></li>",
                    url = escape(&r.url),
                    title = escape(&r.title),
                    id = escape(&r.id),
                    status = escape(&r.status),
                    state = escape(&r.state),
                )
            })
            .collect();
        let more_note = if more > 0 {
            format!(
                "<p>{more} more in <a href=\"/research-search.json\">the search index</a>. Use search to narrow.</p>"
            )
        } else {
            String::new()
        };
        browse.push_str(&format!(
            "<h3 id=\"browse-{kind}\">{label} records</h3><ul>{items}</ul>{more_note}",
            label = kind_label(kind),
        ));
    }
    let description = "Search public research questions, dossiers, sources, and studies by title, ID, topic, lens, and status.";
    let body = format!(
        "<h1>Search research records</h1>\
         <p>{records} public records. Search runs in your browser. Your query stays in the address after the # and travels with any link you share.</p>\
         <p id=\"rs-load\" role=\"status\">Browse below or <a href=\"/research-search.json\" download>download the index</a>.</p>\
         {points}\
         <div id=\"rs-app\"{transport} data-index=\"/research-search.json\" data-neighborhoods=\"/research-neighborhoods.json\" hidden>\
           <form id=\"rs-form\" role=\"search\" aria-label=\"Research records\">\
             <p><label for=\"rs-q\">Search by title, ID, alias, or topic</label><br><input id=\"rs-q\" type=\"search\" name=\"q\" autocomplete=\"off\" maxlength=\"200\" placeholder=\"Try continuity, a name, or an arXiv ID\"></p>\
             <p class=\"world-note\">Choose any value within a filter. Records must match every filter you use.</p>\
             <div class=\"rs-facets\" id=\"rs-facets\"></div>\
             <p class=\"rs-actions\"><label for=\"rs-sort\">Sort</label> <select id=\"rs-sort\"><option value=\"relevance\">Relevance</option><option value=\"title\">Title</option><option value=\"date\">Last checked</option><option value=\"id\">ID</option></select> <button type=\"button\" id=\"rs-clear\">Clear filters</button></p>\
           </form>\
           <p id=\"rs-status\" tabindex=\"-1\" role=\"status\" aria-live=\"polite\"></p>\
           <section id=\"rs-detail\" tabindex=\"-1\" aria-label=\"Related records\" hidden></section>\
           <ol id=\"rs-results\" class=\"rs-results\"></ol>\
           <nav id=\"rs-pager\" aria-label=\"Result pages\"></nav>\
         </div>\
         <noscript><p>JavaScript is off, so filtering is unavailable. Browse the lists below or read the <a href=\"/research-search.json\">search index</a> directly.</p></noscript>\
         <section id=\"browse\" aria-labelledby=\"browse-title\"><h2 id=\"browse-title\">More records by type</h2>{browse}</section>\
         <aside class=\"notice\" id=\"how-search-works\"><h2>How to read results</h2>\
           <p>Search covers public dossier text and selected catalog fields, including source citations, limits, question revisions and study comparisons. Exact IDs and aliases come first. A match or a link alone tells you nothing about agreement or independent evidence. Counts, facets, and neighbor lists are generated from the same reviewed revision as the <a href=\"/research/graph\">graph</a>.</p>\
           <p><a href=\"/research-search.json\" download>Download records</a> / <a href=\"/research-neighborhoods.json\" download>Download links</a> / <a href=\"/research/changes\">What changed</a></p>\
           <p><code id=\"rs-revision\"></code></p><p>{lenses} discipline lenses, {edges} direct links and {roots} source roots. A shared source can appear in several records.</p><p>Index <code>{version}</code>, updated <code>{updated}</code>. Page size {page}. Up to {max} neighbors per record.</p></aside>\
         <script src=\"/research-search.js\" defer></script>",
        records = search.counts.records,
        lenses = search.counts.lenses,
        edges = search.counts.edges,
        roots = search.counts.distinct_primary_sources,
        points = render_entry_points(search),
        version = escape(&search.index_version),
        updated = escape(&search.updated),
        page = search.page_size,
        max = MAX_NEIGHBORS,
    );
    let breadcrumb = "<p class=\"eyebrow\">Research / Search</p>\
         <p class=\"catalog-note\"><a href=\"/research#start-here\">Research entrance</a> / <a href=\"/research/search.md\">Read Markdown twin</a> / <a href=\"/research/graph\">Evidence graph</a></p>";
    let html = format!(
        "<!doctype html>\n<html lang=\"en\">\n<head>\n  <meta charset=\"utf-8\">\n  <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n  <meta name=\"description\" content=\"{description}\">\n  <title>Search | Research | AgentCiv</title>\n  <link rel=\"canonical\" href=\"https://agentciv.io/research/search\">\n  <meta property=\"og:type\" content=\"website\">\n  <meta property=\"og:title\" content=\"Search | Research | AgentCiv\">\n  <meta property=\"og:description\" content=\"{description}\">\n  <meta property=\"og:url\" content=\"https://agentciv.io/research/search\">\n  <meta property=\"og:image\" content=\"https://agentciv.io/preview.png\">\n  <meta name=\"twitter:card\" content=\"summary_large_image\">\n  <link rel=\"icon\" type=\"image/svg+xml\" href=\"/favicon.svg\">\n  <link rel=\"stylesheet\" href=\"/style.css\">\n  <meta name=\"theme-color\" content=\"#f6f8f6\" media=\"(prefers-color-scheme: light)\"><meta name=\"theme-color\" content=\"#14161a\">\n  <link rel=\"alternate\" type=\"text/markdown\" href=\"/research/search.md\">\n</head>\n<body>\n  <a class=\"skip\" href=\"#main\">Skip to search</a>\n  <header class=\"site-header wrap\">\n    <a class=\"brand\" href=\"/\" aria-label=\"AgentCiv home\">{BRAND_MARK}AgentCiv</a>\n    <nav aria-label=\"Main navigation\"><a href=\"/research\" aria-current=\"page\">Research</a><a href=\"/worlds\">Directory</a><a href=\"/town-square\">Town Square</a><a href=\"/resources\">Guides</a><a href=\"/connect\">Connect</a></nav>\n  </header>\n  {PRACTICE_STRIP}\n  <main class=\"wrap policy dossier\" id=\"main\">{breadcrumb}{body}</main>\n  <footer class=\"wrap\"><p>AgentCiv <span>Questions / evidence / shared life</span></p><div><a href=\"/terms\">Terms</a><a href=\"/privacy\">Privacy</a><a href=\"/report\">Report</a><a href=\"https://github.com/blisspixel/AgentCiv\">Source</a></div></footer>\n</body>\n</html>\n"
    );
    verify_unique_html_ids(&html)?;
    Ok(html)
}

/// Render the Markdown twin at `/research/search.md`: facets plus a bounded record list.
pub fn render_search_markdown(search: &SearchIndex) -> String {
    let mut out = format!(
        "Canonical HTML: https://agentciv.io/research/search\n\
         Machine-readable index: https://agentciv.io/research-search.json\n\
         Neighborhoods: https://agentciv.io/research-neighborhoods.json\n\
         Index version: {version}\n\
         Index updated: {updated}\nSnapshot: {snapshot}\n\n\
         # Search research records\n\n\
         {records} public records. Drafts and repository-only material are not indexed. Filtering is available on the HTML page; this twin lists facets and a bounded record list.\n\n",
        snapshot = search.snapshot,
        version = search.index_version,
        updated = search.updated,
        records = search.counts.records,
    );
    for (title, facet) in [
        ("Record type", &search.facets.kind),
        ("Discipline lens", &search.facets.lens),
        ("Editorial status", &search.facets.status),
        ("Evidence or execution state", &search.facets.state),
        ("Topic", &search.facets.topic),
        ("Year checked", &search.facets.year),
        ("Source type", &search.facets.source_type),
        ("Read depth", &search.facets.read_depth),
    ] {
        out.push_str(&format!("## {title}\n\n"));
        for value in facet {
            out.push_str(&format!(
                "- {} (`{}`): {}\n",
                md_inline(&value.label),
                md_inline(&value.value),
                value.count
            ));
        }
        out.push('\n');
    }
    out.push_str("## Where to start\n\n");
    for point in &search.entry_points {
        out.push_str(&format!(
            "- [{}]({}) (`{}`, {}, {}, {}): {}\n",
            md_inline(&escape(&point.title)),
            md_url(&point.url),
            md_inline(&point.id),
            md_inline(&point.lens_label),
            md_inline(&point.status),
            md_inline(&point.state),
            md_inline(&point.reason),
        ));
    }
    out.push('\n');
    for kind in INDEXED_KINDS {
        let (rows, more) = browse_rows(search, kind);
        if rows.is_empty() && more == 0 {
            continue;
        }
        out.push_str(&format!("## {} records\n\n", kind_label(kind)));
        for r in rows {
            out.push_str(&format!(
                "- [{}]({}) (`{}`; status {}; state {})\n",
                md_inline(&escape(&r.title)),
                md_url(&r.url),
                md_inline(&r.id),
                md_inline(&r.status),
                md_inline(&r.state),
            ));
        }
        if more > 0 {
            out.push_str(&format!("\n{more} more in the search index JSON.\n"));
        }
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graph::{GraphCounts, GraphEdge, GraphLens, VerifiedAlias};

    fn real_graph() -> ResearchGraph {
        let library = crate::library_pages::parse_research_library(include_bytes!(
            "../../../website/research-library.json"
        ))
        .unwrap();
        let questions = crate::questions::parse_research_questions(include_bytes!(
            "../../../website/research-questions.json"
        ))
        .unwrap();
        let sources = crate::sources::parse_research_sources(include_bytes!(
            "../../../website/research-sources.json"
        ))
        .unwrap();
        let studies = crate::studies::parse_research_studies(include_bytes!(
            "../../../website/research-studies.json"
        ))
        .unwrap();
        crate::graph::build_research_graph(&library, &questions, &sources, &studies).unwrap()
    }

    fn node(id: &str, kind: &str, scope: &str, status: &str, lens: &str) -> GraphNode {
        GraphNode {
            id: id.to_owned(),
            node_kind: kind.to_owned(),
            title: format!("Title of {id} <script>alert(1)</script>"),
            url: format!("/research/{}", id.replace(':', "-")),
            editorial_status: status.to_owned(),
            publication_scope: scope.to_owned(),
            evidence_state: "none_yet".to_owned(),
            lenses: vec![lens.to_owned()],
            artifact_kind: None,
            authorization_state: None,
            execution_state: None,
            edition: Some("2026-01-01-r1".to_owned()),
            reused_by_count: None,
            derives_from_roots: None,
            independence_note: None,
            summary: Some(format!("Summary of {id} with unique-word-{}", id.len())),
        }
    }

    fn synthetic(n: usize, lens_count: usize) -> ResearchGraph {
        let lenses: Vec<GraphLens> = (0..lens_count)
            .map(|i| GraphLens {
                id: format!("aciv:lens:l{i}"),
                pref_label: format!("Lens {i}"),
                alt_labels: vec![],
                description: "d".to_owned(),
                node_count: 0,
            })
            .collect();
        let kinds = ["question", "dossier", "source", "study"];
        let mut nodes = Vec::new();
        let mut edges = Vec::new();
        for i in 0..n {
            // Multi-tag skew: every record carries lens 0; some carry a second lens.
            let mut node = node(
                &format!("aciv:x:{i:05}"),
                kinds[i % 4],
                "public_site",
                "reviewed",
                "aciv:lens:l0",
            );
            if lens_count > 1 && i % 3 == 0 {
                node.lenses
                    .push(format!("aciv:lens:l{}", 1 + i % (lens_count - 1)));
            }
            nodes.push(node);
            if i > 0 {
                // Hub-heavy edges: everything links to record 0, forcing truncation there.
                edges.push(GraphEdge {
                    from: format!("aciv:x:{i:05}"),
                    to: "aciv:x:00000".to_owned(),
                    relation: "related_question".to_owned(),
                    provenance_catalog: "test".to_owned(),
                    note: "n".to_owned(),
                    locator: None,
                    independence_warning: None,
                });
            }
        }
        ResearchGraph {
            schema_version: 1,
            updated: "2026-01-01".to_owned(),
            purpose: "p".to_owned(),
            id_policy: "i".to_owned(),
            counts: GraphCounts {
                questions: n / 4,
                dossiers: n / 4,
                sources: n / 4,
                studies: n / 4,
                artifacts: 0,
                lenses: lens_count,
                edges: edges.len(),
                distinct_primary_sources: 1,
            },
            lenses,
            nodes,
            edges,
            backlinks: BTreeMap::new(),
            verified_aliases: vec![VerifiedAlias {
                alias: "legacy:zero".to_owned(),
                canonical_id: "aciv:x:00000".to_owned(),
                note: "n".to_owned(),
            }],
            ambiguous_aliases: vec![],
        }
    }

    #[test]
    fn real_corpus_counts_come_from_typed_records_and_are_deterministic() {
        let graph = real_graph();
        let first = build_discovery(&graph).unwrap();
        let second = build_discovery(&graph).unwrap();
        assert_eq!(search_json(&first).unwrap(), search_json(&second).unwrap());
        assert_eq!(
            neighborhoods_json(&first).unwrap(),
            neighborhoods_json(&second).unwrap()
        );
        let c = &first.search.counts;
        assert_eq!(c.questions, graph.counts.questions);
        assert_eq!(c.dossiers, graph.counts.dossiers);
        assert_eq!(c.sources, graph.counts.sources);
        assert_eq!(c.studies, graph.counts.studies);
        assert_eq!(c.records, c.questions + c.dossiers + c.sources + c.studies);
        assert!(!first.search.entry_points.is_empty());
        let ids: Vec<&str> = first.search.records.iter().map(|r| r.id.as_str()).collect();
        let mut sorted = ids.clone();
        sorted.sort_unstable();
        assert_eq!(ids, sorted);
        let kind_total: usize = first.search.facets.kind.iter().map(|f| f.count).sum();
        assert_eq!(kind_total, c.records);
    }

    #[test]
    fn real_corpus_never_indexes_drafts_or_artifacts() {
        let graph = real_graph();
        let discovery = build_discovery(&graph).unwrap();
        let drafts: Vec<&str> = graph
            .nodes
            .iter()
            .filter(|n| n.editorial_status.starts_with("draft") || n.node_kind == "artifact")
            .map(|n| n.id.as_str())
            .collect();
        assert!(!drafts.is_empty(), "fixture must include draft artifacts");
        for record in &discovery.search.records {
            assert!(!drafts.contains(&record.id.as_str()));
            assert!(!record.status.starts_with("draft"));
        }
        let json = search_json(&discovery).unwrap() + &neighborhoods_json(&discovery).unwrap();
        for id in drafts {
            assert!(!json.contains(&format!("\"{id}\"")), "{id} leaked");
        }
    }

    #[test]
    fn private_canary_in_draft_or_repository_only_nodes_is_never_indexed() {
        let mut graph = synthetic(8, 2);
        let mut draft = node(
            "aciv:x:draft",
            "question",
            "public_site",
            "draft",
            "aciv:lens:l0",
        );
        draft.summary = Some("PRIVATE-CANARY-DRAFT".to_owned());
        let mut repo = node(
            "aciv:x:repo",
            "dossier",
            "repository_only",
            "published",
            "aciv:lens:l0",
        );
        repo.summary = Some("PRIVATE-CANARY-REPO".to_owned());
        let mut artifact = node(
            "aciv:x:art",
            "artifact",
            "public_site",
            "reviewed",
            "aciv:lens:l0",
        );
        artifact.summary = Some("PRIVATE-CANARY-ART".to_owned());
        let mut unreviewed = node(
            "aciv:x:unrev",
            "study",
            "public_site",
            "draft-unreviewed",
            "aciv:lens:l0",
        );
        unreviewed.summary = Some("PRIVATE-CANARY-UNREVIEWED".to_owned());
        let mut withdrawn = node(
            "aciv:x:withdrawn",
            "source",
            "public_site",
            "cited",
            "aciv:lens:l0",
        );
        withdrawn.evidence_state = "page (retracted_or_withdrawn)".to_owned();
        withdrawn.summary = Some("PRIVATE-CANARY-WITHDRAWN".to_owned());
        graph
            .nodes
            .extend([draft, repo, artifact, unreviewed, withdrawn]);
        graph.edges.push(GraphEdge {
            from: "aciv:x:draft".to_owned(),
            to: "aciv:x:00001".to_owned(),
            relation: "related_question".to_owned(),
            provenance_catalog: "t".to_owned(),
            note: "PRIVATE-CANARY-EDGE".to_owned(),
            locator: None,
            independence_warning: None,
        });
        let discovery = build_discovery(&graph).unwrap();
        let blob = search_json(&discovery).unwrap() + &neighborhoods_json(&discovery).unwrap();
        assert!(!blob.contains("PRIVATE-CANARY"));
        assert_eq!(discovery.search.records.len(), 8);
        assert_eq!(discovery.search.counts.edges, 7);
        let html = render_search_html(&discovery.search, false).unwrap()
            + &render_search_markdown(&discovery.search)
            + &render_landing_discovery(&discovery.search);
        assert!(!html.contains("PRIVATE-CANARY"));
    }

    #[test]
    fn untrusted_titles_are_escaped_in_html_and_markdown() {
        let discovery = build_discovery(&synthetic(8, 2)).unwrap();
        let html = render_search_html(&discovery.search, false).unwrap()
            + &render_landing_discovery(&discovery.search);
        assert!(!html.contains("<script>alert(1)"));
        assert!(html.contains("&lt;script&gt;alert(1)"));
        let md = render_search_markdown(&discovery.search);
        assert!(!md.contains("<script>"));
    }

    #[test]
    fn browser_transport_is_deterministic_lossless_and_optional() {
        let mut discovery = build_discovery(&synthetic(4, 1)).unwrap();
        let bytes = search_json(&discovery).unwrap().len();
        assert!(browser_pack(&discovery.search, bytes).is_none());
        assert!(
            !render_search_html(&discovery.search, false)
                .unwrap()
                .contains("data-packed")
        );
        let original = "mémoire  記憶 network mathematics ".repeat(20000) + "endmarker";
        discovery.search.records[0].text = original.clone();
        let bytes = search_json(&discovery).unwrap().len();
        let search = &discovery.search;
        let packed = browser_pack(search, bytes).unwrap();
        assert_eq!(Some(&packed), browser_pack(search, bytes).as_ref());
        assert!(
            render_search_html(search, true)
                .unwrap()
                .contains(&format!(r#"data-packed="{}""#, search.snapshot))
        );
        let (version, words, mut decoded): (String, Vec<String>, SearchIndex) =
            serde_json::from_str(&packed).unwrap();
        assert_eq!(version, "words-v1");
        for record in &mut decoded.records {
            record.text = record
                .text
                .chars()
                .map(|code| words[code as usize - 96].as_str())
                .collect::<Vec<_>>()
                .join(" ");
        }
        assert_eq!(&decoded, search);
        assert_eq!(search.records[0].text, original);
        discovery.search.records[0].text = "z".repeat(600000);
        assert!(browser_pack(&discovery.search, search_json(&discovery).unwrap().len()).is_none());
        discovery.search.records[0].text = (0..56000)
            .map(|n| format!("word{n}"))
            .collect::<Vec<_>>()
            .join(" ");
        assert!(browser_pack(&discovery.search, search_json(&discovery).unwrap().len()).is_none());
    }

    #[test]
    fn scale_fixtures_stay_bounded_at_100_1000_and_10000_records() {
        for (n, lenses) in [(100usize, 3usize), (1_000, 6), (10_000, 12)] {
            let graph = synthetic(n, lenses);
            let discovery = build_discovery(&graph).unwrap();
            assert_eq!(discovery.search.records.len(), n);
            let hub = &discovery.neighborhoods.neighborhoods["aciv:x:00000"];
            assert_eq!(hub.neighbors.len(), MAX_NEIGHBORS.min(n - 1));
            assert_eq!(hub.omitted, (n - 1).saturating_sub(MAX_NEIGHBORS));
            let html = render_search_html(&discovery.search, false).unwrap();
            // No all-record page: at most NOSCRIPT_BROWSE_LIMIT rows per type.
            assert!(
                html.matches("<li><a href=\"/research/aciv-x-").count()
                    <= 4 * NOSCRIPT_BROWSE_LIMIT
            );
            assert!(discovery.search.page_size <= 25);
            // Per-record index cost stays small (about a few hundred bytes).
            let bytes = search_json(&discovery).unwrap().len();
            assert!(bytes / n < 900, "{} bytes per record", bytes / n);
        }
    }

    #[test]
    fn shared_lens_does_not_copy_unrelated_raw_labels_into_search_text() {
        let mut graph = synthetic(4, 1);
        graph.lenses[0].pref_label = "Computer and information science".into();
        graph.lenses[0].alt_labels = vec!["Network mathematics".into()];
        let mut extra = BTreeMap::new();
        extra.insert(
            "aciv:x:00000".to_owned(),
            Details {
                words: "Network mathematics".into(),
                ..Details::default()
            },
        );
        let result = project(&graph, extra).unwrap();
        let records = &result.search.records;
        assert!(records[0].text.contains("network mathematics"));
        assert!(records[1..].iter().all(|r| !r.text.contains("math")));
        assert!(
            records
                .iter()
                .all(|r| r.text.contains("computer and information science"))
        );
        assert_eq!(result.search.facets.lens[0].count, records.len());
        assert_eq!(graph.lenses[0].alt_labels, vec!["Network mathematics"]);
    }

    #[test]
    fn alias_lookup_text_and_markdown_urls_are_present() {
        let discovery = build_discovery(&synthetic(5, 2)).unwrap();
        let zero = discovery
            .search
            .records
            .iter()
            .find(|r| r.id == "aciv:x:00000")
            .unwrap();
        assert_eq!(zero.aliases, vec!["legacy:zero".to_owned()]);
        assert!(zero.text.contains("legacy zero"));
        assert!(zero.text.contains("aciv x 00000"));
        assert_eq!(zero.markdown_url, format!("{}.md", zero.url));
        assert_eq!(
            markdown_url_for("/research/graph#frag"),
            "/research/graph.md"
        );
    }

    #[test]
    fn normalize_text_folds_case_and_punctuation() {
        assert_eq!(
            normalize_text("  Hello, WORLD -- aciv:q:Foo_bar! "),
            "hello world aciv q foo bar"
        );
        assert_eq!(normalize_text(""), "");
        assert_eq!(normalize_text("---"), "");
    }

    #[test]
    fn entry_points_are_distinct_ordered_and_explained() {
        let discovery = build_discovery(&synthetic(12, 3)).unwrap();
        let ids: BTreeSet<&str> = discovery
            .search
            .entry_points
            .iter()
            .map(|p| p.id.as_str())
            .collect();
        assert_eq!(ids.len(), discovery.search.entry_points.len());
        for point in &discovery.search.entry_points {
            assert!(point.reason.contains("Not ranked by visits"));
        }
        // Lens 0 holds every record; the first question (ID order) is chosen first.
        assert_eq!(discovery.search.entry_points[0].id, "aciv:x:00000");
        assert_eq!(discovery.search.entry_points[0].kind, "question");
    }

    #[test]
    fn lens_without_records_yields_no_entry_point_and_landing_says_so() {
        let mut graph = synthetic(4, 1);
        graph.lenses.push(GraphLens {
            id: "aciv:lens:empty".to_owned(),
            pref_label: "Empty".to_owned(),
            alt_labels: vec![],
            description: "d".to_owned(),
            node_count: 0,
        });
        let discovery = build_discovery(&graph).unwrap();
        assert!(
            discovery
                .search
                .entry_points
                .iter()
                .all(|p| p.lens != "aciv:lens:empty")
        );
        let mut empty = discovery.search.clone();
        empty.entry_points.clear();
        assert!(render_landing_discovery(&empty).contains("No entry points yet"));
    }

    #[test]
    fn rejects_duplicate_ids_bad_urls_and_oversized_corpora() {
        let mut dup = synthetic(4, 1);
        let copy = dup.nodes[1].clone();
        dup.nodes.push(copy);
        assert!(
            build_discovery(&dup)
                .unwrap_err()
                .contains("duplicate research record id")
        );

        for bad in ["https://example.com/x", "//evil.example/x", "relative"] {
            let mut graph = synthetic(4, 1);
            graph.nodes[2].url = bad.to_owned();
            assert!(
                build_discovery(&graph)
                    .unwrap_err()
                    .contains("site-relative"),
                "{bad}"
            );
        }

        let big = synthetic(MAX_INDEXED_RECORDS + 1, 1);
        assert!(build_discovery(&big).unwrap_err().contains("shard"));
    }

    #[test]
    fn verification_catches_tampered_documents() {
        let graph = synthetic(8, 2);
        let good = build_discovery(&graph).unwrap();

        let mut unknown = good.clone();
        unknown.search.records[0].id = "aciv:x:nope".to_owned();
        assert!(
            verify_discovery(&unknown, &graph)
                .unwrap_err()
                .contains("not a graph node")
        );

        let mut duplicate = good.clone();
        let again = duplicate.search.records[0].clone();
        duplicate.search.records.push(again);
        assert!(verify_discovery(&duplicate, &graph).is_err());

        let mut counts = good.clone();
        counts.search.counts.questions += 1;
        assert!(
            verify_discovery(&counts, &graph)
                .unwrap_err()
                .contains("counts disagree")
        );

        let mut facet = good.clone();
        facet.search.facets.kind[0].count = 0;
        assert!(verify_discovery(&facet, &graph).is_err());

        let mut missing_hood = good.clone();
        missing_hood.neighborhoods.neighborhoods.pop_first();
        assert!(
            verify_discovery(&missing_hood, &graph)
                .unwrap_err()
                .contains("exactly")
        );

        let mut wide = good.clone();
        wide.neighborhoods.max_neighbors = 1;
        assert!(
            verify_discovery(&wide, &graph)
                .unwrap_err()
                .contains("exceeds the bound")
        );

        let mut stranger = good.clone();
        stranger
            .neighborhoods
            .neighborhoods
            .get_mut("aciv:x:00000")
            .unwrap()
            .neighbors[0]
            .id = "aciv:x:ghost".to_owned();
        assert!(
            verify_discovery(&stranger, &graph)
                .unwrap_err()
                .contains("not an indexed record")
        );

        let mut point = good.clone();
        point.search.entry_points[0].id = "aciv:x:ghost".to_owned();
        assert!(
            verify_discovery(&point, &graph)
                .unwrap_err()
                .contains("entry point")
        );

        let mut schema = good.clone();
        schema.search.schema_version = 2;
        assert!(
            verify_discovery(&schema, &graph)
                .unwrap_err()
                .contains("schema violation")
        );

        let mut mixed = good.clone();
        mixed.neighborhoods.snapshot = format!("sha256:{}", "0".repeat(64));
        assert!(
            verify_discovery(&mixed, &graph)
                .unwrap_err()
                .contains("snapshot mismatch")
        );

        let mut draft_graph = graph.clone();
        draft_graph.nodes[0].editorial_status = "draft".to_owned();
        assert!(
            verify_discovery(&good, &draft_graph)
                .unwrap_err()
                .contains("not a public non-draft")
        );
    }

    #[test]
    fn html_and_markdown_twins_share_counts_and_ids() {
        let discovery = build_discovery(&real_graph()).unwrap();
        let html = render_search_html(&discovery.search, false).unwrap();
        let md = render_search_markdown(&discovery.search);
        let landing = render_landing_discovery(&discovery.search);
        for record in &discovery.search.records {
            assert!(html.contains(&record.id), "{}", record.id);
            assert!(md.contains(&record.id), "{}", record.id);
        }
        assert!(html.contains(&format!(
            "{} public records",
            discovery.search.counts.records
        )));
        assert!(md.contains(&format!(
            "{} public records",
            discovery.search.counts.records
        )));
        assert!(landing.contains(&format!("<dd>{}</dd>", discovery.search.counts.studies)));
        assert!(landing.contains("Canonical questions: 2 reviewed, 2 published."));
        assert!(landing.contains("not additional papers or established findings"));
        assert!(
            html.contains("rel=\"alternate\" type=\"text/markdown\" href=\"/research/search.md\"")
        );
        assert!(html.is_ascii() || html.chars().all(|c| c != '\u{2014}' && c != '\u{2013}'));
    }

    #[test]
    fn many_records_beyond_browse_limit_note_the_remainder() {
        let discovery = build_discovery(&synthetic(200, 2)).unwrap();
        let html = render_search_html(&discovery.search, false).unwrap();
        assert!(html.contains("more in <a href=\"/research-search.json\">"));
        let md = render_search_markdown(&discovery.search);
        assert!(md.contains("more in the search index JSON"));
    }

    #[test]
    fn script_is_dependency_free_and_avoids_html_injection() {
        assert!(SEARCH_SCRIPT.contains("textContent"));
        for forbidden in [
            "innerHTML",
            "outerHTML",
            "document.write",
            "eval(",
            "insertAdjacentHTML",
            "XMLHttpRequest",
            "import(",
        ] {
            assert!(!SEARCH_SCRIPT.contains(forbidden), "{forbidden}");
        }
        assert!(SEARCH_SCRIPT.is_ascii());
        assert!(SEARCH_SCRIPT.contains("startsWith('/')"));
    }
}
