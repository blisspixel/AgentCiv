//! Canonical research question records, qualified reference resolution, and
//! allowlist-safe rendering for `/research` and `/research-questions.json`.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};
use url::Url;

use crate::library_pages::{
    BRAND_MARK, PRACTICE_STRIP, ResearchLibrary, allowed_sources_set,
    targets_unlisted_research_draft, valid_fragment, valid_plain_text, valid_slug,
};
use crate::{MAX_CATALOG_BYTES, date, escape, https_url, parse_unique_json};

/// JSON Schema governing `website/research-questions.json`.
pub(crate) const RESEARCH_QUESTIONS_SCHEMA: &str =
    include_str!("../../../website/research-questions.schema.json");

const METHODS_DOC_BASE: &str =
    "https://github.com/blisspixel/AgentCiv/blob/main/docs/QUESTIONS_IN_PRACTICE.md";

/// Validated canonical research questions catalog.
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ResearchQuestionsCatalog {
    pub schema_version: u32,
    pub updated: String,
    pub purpose: String,
    pub id_policy: String,
    pub questions: Vec<QuestionRecord>,
    pub ambiguous_aliases: Vec<AmbiguousAlias>,
}

/// One canonical research question with orthogonal axes, links, and history.
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct QuestionRecord {
    pub id: String,
    pub anchor: String,
    pub legacy_aliases: Vec<String>,
    pub title: String,
    pub question: String,
    pub why_it_matters: String,
    pub question_state: String,
    pub editorial_status: String,
    pub evidence_type: String,
    pub execution_state: String,
    pub availability: String,
    pub edition: String,
    pub last_source_check: String,
    pub disciplines: Disciplines,
    pub discussion: DiscussionLink,
    pub typed_links: Vec<TypedLink>,
    pub perspectives: Vec<Perspective>,
    pub source_notes: Vec<SourceNote>,
    pub revisions: Vec<QuestionRevision>,
    pub withdrawn_contributions: Vec<WithdrawnContribution>,
}

/// Disciplinary lenses and research-library shelf for a question.
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Disciplines {
    pub primary: String,
    pub secondary: Vec<String>,
    pub topic_shelf: String,
}

/// Public GitHub discussion pointer for a question.
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct DiscussionLink {
    pub url: String,
    pub note: String,
}

/// Typed link connecting a question to a dossier, working paper, study, or code.
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct TypedLink {
    pub relation: String,
    pub target_id: String,
    pub title: String,
    pub url: String,
    pub reason: String,
    pub editorial_status: String,
    pub publication_scope: String,
    pub evidence_limit: String,
}

/// Attributed perspective or pinned objection on a question.
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Perspective {
    pub id: String,
    pub kind: String,
    pub attribution: String,
    pub stance_or_claim: String,
    pub strongest_counterargument: String,
    pub assumptions_and_limits: String,
    pub status: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_edition: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub synthetic_fixture: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_url: Option<String>,
}

/// Source check note grounding or bounding claims on a question.
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SourceNote {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_id: Option<String>,
    pub citation: String,
    pub primary_url: String,
    pub locator: String,
    pub read_depth: String,
    pub checked_date: String,
    pub establishes: String,
    pub does_not_establish: String,
    pub copying_scope: String,
}

/// Immutable dated edition or correction entry for a question.
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct QuestionRevision {
    pub edition: String,
    pub date: String,
    pub git_commit: String,
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub supersedes_edition: Option<String>,
    pub summary: String,
    pub affected_conclusions: Vec<String>,
    pub old_citation_resolvable: bool,
}

impl QuestionRecord {
    /// A correction demo can name two editions in a single Git snapshot.
    /// Only its last edition has text there. Keep older entries as metadata.
    pub(crate) fn earlier_editions(&self) -> impl Iterator<Item = &QuestionRevision> {
        self.revisions
            .iter()
            .enumerate()
            .filter_map(|(index, rev)| {
                let later = &self.revisions[index + 1..];
                (rev.old_citation_resolvable
                    && rev.git_commit.len() == 40
                    && !later.iter().any(|r| r.git_commit == rev.git_commit)
                    && later
                        .iter()
                        .any(|r| r.supersedes_edition.as_deref() == Some(&rev.edition)))
                .then_some(rev)
            })
    }
}

impl QuestionRevision {
    fn catalog_url(&self) -> String {
        format!(
            "https://github.com/blisspixel/AgentCiv/blob/{}/website/research-questions.json",
            self.git_commit
        )
    }
}

/// Rejected or withdrawn contribution recorded transparently without erasing history.
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct WithdrawnContribution {
    pub id: String,
    pub date: String,
    pub proposal: String,
    pub status: String,
    pub reason: String,
    pub synthetic_fixture: bool,
}

/// Bare legacy identifier that collides across series and must prompt clarification.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct AmbiguousAlias {
    pub alias: String,
    pub resolution: String,
    pub note: String,
    pub candidates: Vec<AliasCandidate>,
}

/// Qualified destination for an ambiguous legacy alias.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct AliasCandidate {
    pub qualified_id: String,
    pub series: String,
    pub title: String,
    pub url: String,
    pub summary: String,
}

/// Outcome of resolving a canonical ID, qualified alias, or bare colliding alias.
#[derive(Debug)]
pub enum ReferenceResolution<'a> {
    Exact(&'a QuestionRecord),
    Ambiguous(&'a AmbiguousAlias),
    NotFound,
}

pub(crate) fn validate_record_url(value: &str) -> Result<(), String> {
    if value.contains('\\')
        || value
            .chars()
            .any(|ch| ch.is_whitespace() || ch.is_control())
    {
        return Err(format!(
            "question record URL contains forbidden whitespace or backslash: {value}"
        ));
    }
    if let Some(rest) = value.strip_prefix("/research/") {
        let (path_part, frag_part) = match rest.split_once('#') {
            Some((path, frag)) => (path, Some(frag)),
            None => (rest, None),
        };
        let slug = path_part
            .strip_suffix(".md")
            .or_else(|| path_part.strip_suffix(".html"))
            .unwrap_or(path_part);
        if !valid_slug(slug) {
            return Err(format!("invalid internal research dossier path: {value}"));
        }
        if let Some(frag) = frag_part
            && !valid_fragment(frag)
        {
            return Err(format!("invalid fragment on research dossier URL: {value}"));
        }
        return Ok(());
    }
    if value.starts_with('/') {
        return Err(format!(
            "relative question record URL must target /research/<slug>: {value}"
        ));
    }
    https_url(value)
}

pub(crate) fn check_text(label: &str, value: &str, max_chars: usize) -> Result<(), String> {
    if !valid_plain_text(value, max_chars) {
        return Err(format!(
            "{label}: must be nonempty plain text within {max_chars} chars"
        ));
    }
    Ok(())
}

fn validate_question(
    q: &QuestionRecord,
    seen_ids: &mut BTreeSet<String>,
    seen_anchors: &mut BTreeSet<String>,
    seen_aliases: &mut BTreeSet<String>,
) -> Result<(), String> {
    let lower_id = q.id.to_ascii_lowercase();
    if !seen_ids.insert(lower_id.clone()) {
        return Err(format!("duplicate canonical question ID: {}", q.id));
    }
    if !valid_slug(&q.anchor) || !seen_anchors.insert(q.anchor.clone()) {
        return Err(format!(
            "invalid or duplicate question anchor: {}",
            q.anchor
        ));
    }
    for alias in &q.legacy_aliases {
        if !alias.contains(':') || alias.to_ascii_lowercase().starts_with("aciv:q:") {
            return Err(format!(
                "{}: legacy alias `{alias}` must be series-qualified and not canonical",
                q.id
            ));
        }
        let lower_alias = alias.to_ascii_lowercase();
        if !seen_aliases.insert(lower_alias) {
            return Err(format!("duplicate legacy alias: {alias}"));
        }
    }
    check_text(&q.id, &q.title, 180)?;
    check_text(&q.id, &q.question, 360)?;
    check_text(&q.id, &q.why_it_matters, 800)?;
    if !date(&q.last_source_check) {
        return Err(format!("{}: invalid last_source_check date", q.id));
    }
    check_text(&q.id, &q.disciplines.primary, 120)?;
    check_text(&q.id, &q.disciplines.topic_shelf, 160)?;
    for secondary in &q.disciplines.secondary {
        check_text(&q.id, secondary, 120)?;
    }
    https_url(&q.discussion.url)?;
    check_text(&q.id, &q.discussion.note, 400)?;

    let mut seen_editions = BTreeSet::new();
    for rev in &q.revisions {
        if !date(&rev.date) {
            return Err(format!("{}: invalid revision date {}", q.id, rev.edition));
        }
        if rev.git_commit.bytes().all(|b| b == b'0') {
            return Err(format!(
                "{}: placeholder revision commit {}",
                q.id, rev.edition
            ));
        }
        check_text(&q.id, &rev.summary, 500)?;
        for conclusion in &rev.affected_conclusions {
            check_text(&q.id, conclusion, 300)?;
        }
        if let Some(prev) = &rev.supersedes_edition
            && !seen_editions.contains(prev.as_str())
        {
            return Err(format!(
                "{}: revision `{}` supersedes unknown or later edition `{prev}`",
                q.id, rev.edition
            ));
        }
        if !seen_editions.insert(rev.edition.as_str()) {
            return Err(format!(
                "{}: duplicate revision edition `{}`",
                q.id, rev.edition
            ));
        }
    }
    if q.revisions.last().map(|r| r.edition.as_str()) != Some(q.edition.as_str()) {
        return Err(format!(
            "{}: edition `{}` must match the latest revision entry",
            q.id, q.edition
        ));
    }

    for link in &q.typed_links {
        check_text(&q.id, &link.target_id, 160)?;
        check_text(&q.id, &link.title, 200)?;
        check_text(&q.id, &link.reason, 400)?;
        check_text(&q.id, &link.evidence_limit, 400)?;
        validate_record_url(&link.url)?;
    }

    let mut seen_perspectives = BTreeSet::new();
    for p in &q.perspectives {
        if !seen_perspectives.insert(p.id.as_str()) {
            return Err(format!("{}: duplicate perspective id `{}`", q.id, p.id));
        }
        check_text(&q.id, &p.attribution, 200)?;
        check_text(&q.id, &p.stance_or_claim, 600)?;
        check_text(&q.id, &p.strongest_counterargument, 600)?;
        check_text(&q.id, &p.assumptions_and_limits, 500)?;
        if let Some(target_ed) = &p.target_edition
            && !seen_editions.contains(target_ed.as_str())
        {
            return Err(format!(
                "{}: perspective `{}` targets unknown edition `{target_ed}`",
                q.id, p.id
            ));
        }
        if let Some(source_url) = &p.source_url {
            validate_record_url(source_url)?;
        }
    }

    let mut seen_notes = BTreeSet::new();
    for note in &q.source_notes {
        if !seen_notes.insert(note.id.as_str()) {
            return Err(format!("{}: duplicate source_note id `{}`", q.id, note.id));
        }
        if let Some(source_id) = &note.source_id {
            check_text(&q.id, source_id, 89)?;
            if !source_id.starts_with("aciv:src:") {
                return Err(format!(
                    "{}: source_note `{}` source_id `{source_id}` must start with aciv:src:",
                    q.id, note.id
                ));
            }
        }
        if !date(&note.checked_date) {
            return Err(format!("{}: invalid source note checked_date", q.id));
        }
        check_text(&q.id, &note.citation, 260)?;
        check_text(&q.id, &note.locator, 240)?;
        check_text(&q.id, &note.read_depth, 160)?;
        check_text(&q.id, &note.establishes, 400)?;
        check_text(&q.id, &note.does_not_establish, 400)?;
        check_text(&q.id, &note.copying_scope, 240)?;
        https_url(&note.primary_url)?;
    }

    let mut seen_withdrawn = BTreeSet::new();
    for w in &q.withdrawn_contributions {
        if !seen_withdrawn.insert(w.id.as_str()) {
            return Err(format!(
                "{}: duplicate withdrawn contribution id `{}`",
                q.id, w.id
            ));
        }
        if !date(&w.date) {
            return Err(format!("{}: invalid withdrawn contribution date", q.id));
        }
        check_text(&q.id, &w.proposal, 300)?;
        check_text(&q.id, &w.reason, 400)?;
    }
    Ok(())
}

/// Parse and validate `website/research-questions.json`, refusing duplicate JSON
/// members, invalid dates/URLs, colliding aliases, or broken edition chains.
pub fn parse_research_questions(bytes: &[u8]) -> Result<ResearchQuestionsCatalog, String> {
    if bytes.len() > MAX_CATALOG_BYTES {
        return Err(format!(
            "research questions catalog exceeds {MAX_CATALOG_BYTES} bytes"
        ));
    }
    let value = parse_unique_json(bytes)
        .map_err(|error| format!("invalid research questions JSON: {error}"))?;
    let schema: serde_json::Value =
        serde_json::from_str(RESEARCH_QUESTIONS_SCHEMA).map_err(|error| error.to_string())?;
    jsonschema::validator_for(&schema)
        .map_err(|error| error.to_string())?
        .validate(&value)
        .map_err(|error| format!("research questions schema violation: {error}"))?;
    let catalog: ResearchQuestionsCatalog = serde_json::from_value(value)
        .map_err(|error| format!("invalid research questions JSON: {error}"))?;

    if catalog.schema_version != 1 {
        return Err("research questions schema_version must be 1".into());
    }
    if !date(&catalog.updated) {
        return Err("research questions updated must be YYYY-MM-DD".into());
    }
    check_text("purpose", &catalog.purpose, 500)?;
    check_text("id_policy", &catalog.id_policy, 600)?;

    let mut seen_ids = BTreeSet::new();
    let mut seen_anchors = BTreeSet::new();
    let mut seen_aliases = BTreeSet::new();
    for question in &catalog.questions {
        validate_question(
            question,
            &mut seen_ids,
            &mut seen_anchors,
            &mut seen_aliases,
        )?;
    }
    for alias in &seen_aliases {
        if seen_ids.contains(alias) {
            return Err(format!("legacy alias `{alias}` collides with canonical ID"));
        }
    }

    let mut seen_ambiguous = BTreeSet::new();
    for entry in &catalog.ambiguous_aliases {
        let lower_alias = entry.alias.to_ascii_lowercase();
        if !seen_ambiguous.insert(lower_alias.clone()) {
            return Err(format!("duplicate ambiguous alias: {}", entry.alias));
        }
        if seen_aliases.contains(&lower_alias) || seen_ids.contains(&lower_alias) {
            return Err(format!(
                "ambiguous alias `{}` collides with non-ambiguous alias or ID",
                entry.alias
            ));
        }
        if entry.resolution != "clarification_required" {
            return Err(format!(
                "ambiguous alias `{}` must require clarification",
                entry.alias
            ));
        }
        check_text(&entry.alias, &entry.note, 400)?;
        if entry.candidates.len() < 2 {
            return Err(format!(
                "ambiguous alias `{}` needs at least two candidates",
                entry.alias
            ));
        }
        let mut seen_candidates = BTreeSet::new();
        for candidate in &entry.candidates {
            if !seen_candidates.insert(candidate.qualified_id.to_ascii_lowercase()) {
                return Err(format!(
                    "ambiguous alias `{}` repeats candidate `{}`",
                    entry.alias, candidate.qualified_id
                ));
            }
            check_text(&entry.alias, &candidate.series, 120)?;
            check_text(&entry.alias, &candidate.title, 180)?;
            check_text(&entry.alias, &candidate.summary, 300)?;
            validate_record_url(&candidate.url)?;
        }
    }
    Ok(catalog)
}

pub(crate) fn check_url_against_allowlist(
    raw: &str,
    allowed_sources: &BTreeSet<&str>,
) -> Result<(), String> {
    let parsed = if raw.starts_with('/') {
        Url::parse(&format!("https://agentciv.io{raw}"))
    } else {
        Url::parse(raw)
    }
    .map_err(|error| format!("invalid URL `{raw}`: {error}"))?;
    if targets_unlisted_research_draft(&parsed, allowed_sources) {
        return Err(format!(
            "research questions catalog references unlisted dossier URL: {raw}"
        ));
    }
    Ok(())
}

/// Validate a URL against published dossiers (`allowed_sources`), non-dossier
/// static routes under `/research/<slug>` (`allowed_routes`), and draft-path rules.
pub(crate) fn check_research_site_url(
    raw: &str,
    allowed_sources: &BTreeSet<&str>,
    allowed_routes: &BTreeSet<String>,
) -> Result<(), String> {
    let parsed = if raw.starts_with('/') {
        Url::parse(&format!("https://agentciv.io{raw}"))
    } else {
        Url::parse(raw)
    }
    .map_err(|error| format!("invalid URL `{raw}`: {error}"))?;

    if parsed
        .host_str()
        .is_some_and(|host| host.eq_ignore_ascii_case("agentciv.io"))
        && let Some(rest) = parsed.path().strip_prefix("/research/")
    {
        let slug = rest
            .strip_suffix(".md")
            .or_else(|| rest.strip_suffix(".html"))
            .unwrap_or(rest);
        let source = format!("{slug}.md");
        if allowed_sources.contains(source.as_str()) || allowed_routes.contains(slug) {
            return Ok(());
        }
        return Err(format!(
            "catalog references unlisted dossier or unknown /research route: {raw}"
        ));
    }

    if targets_unlisted_research_draft(&parsed, allowed_sources) {
        return Err(format!("catalog references unlisted dossier URL: {raw}"));
    }
    Ok(())
}

/// Return the static site route slug (`/research/<slug>`) for a canonical question anchor.
pub(crate) fn question_route_slug(anchor: &str) -> String {
    format!("q-{anchor}")
}

/// Validate a typed canonical question link without treating a question as a dossier.
/// All other link types retain the existing dossier and draft-path allowlist.
pub(crate) fn check_question_typed_link(
    source: &QuestionRecord,
    link: &TypedLink,
    catalog: &ResearchQuestionsCatalog,
    allowed_sources: &BTreeSet<&str>,
) -> Result<(), String> {
    if !link.target_id.starts_with("aciv:q:") {
        return check_url_against_allowlist(&link.url, allowed_sources);
    }
    let Some(target) = catalog.questions.iter().find(|q| q.id == link.target_id) else {
        return Err(format!(
            "typed_link references unknown question `{}`",
            link.target_id
        ));
    };
    if link.relation != "related_question"
        || link.publication_scope != "public_site"
        || !matches!(link.editorial_status.as_str(), "reviewed" | "published")
        || source.availability != "public_static_record"
        || !matches!(source.editorial_status.as_str(), "reviewed" | "published")
        || target.availability != "public_static_record"
        || !matches!(target.editorial_status.as_str(), "reviewed" | "published")
    {
        return Err(format!(
            "typed_link to `{}` requires a public related_question between public question records",
            link.target_id
        ));
    }
    let slug = question_route_slug(&target.anchor);
    if link.url != format!("/research/{slug}")
        || allowed_sources.contains(format!("{slug}.md").as_str())
    {
        return Err(format!(
            "typed_link to `{}` must use its exact canonical question route: {}",
            link.target_id, link.url
        ));
    }
    validate_record_url(&link.url)
}

/// Confirm question catalog URLs point only to allowlisted published dossiers or
/// strictly verified related canonical question routes; generated question route
/// slugs (`q-<anchor>`) must never collide with dossier slugs.
pub fn verify_questions_against_allowlist(
    catalog: &ResearchQuestionsCatalog,
    library: &ResearchLibrary,
) -> Result<(), String> {
    let allowed = allowed_sources_set(library);
    let dossier_slugs: BTreeSet<&str> = library
        .entries
        .iter()
        .map(|entry| entry.slug.as_str())
        .collect();
    for q in &catalog.questions {
        let route_slug = question_route_slug(&q.anchor);
        if dossier_slugs.contains(route_slug.as_str()) {
            return Err(format!(
                "{}: question route slug `{route_slug}` collides with research library dossier",
                q.id
            ));
        }
        check_url_against_allowlist(&q.discussion.url, &allowed)?;
        for link in &q.typed_links {
            check_question_typed_link(q, link, catalog, &allowed)?;
        }
        for p in &q.perspectives {
            if let Some(url) = &p.source_url {
                check_url_against_allowlist(url, &allowed)?;
            }
        }
        for note in &q.source_notes {
            check_url_against_allowlist(&note.primary_url, &allowed)?;
        }
        // Diagnose unlisted links even when the containing record is itself a draft.
        if !matches!(q.editorial_status.as_str(), "reviewed" | "published")
            || q.availability != "public_static_record"
        {
            return Err(format!(
                "{}: public question catalog requires a reviewed or published public_static_record",
                q.id
            ));
        }
    }
    for alias in &catalog.ambiguous_aliases {
        for candidate in &alias.candidates {
            check_url_against_allowlist(&candidate.url, &allowed)?;
        }
    }
    Ok(())
}

/// Resolve a canonical ID, series-qualified alias, or bare colliding alias.
/// Colliding bare aliases return `ReferenceResolution::Ambiguous` rather than guessing.
pub fn resolve_reference<'a>(
    catalog: &'a ResearchQuestionsCatalog,
    query: &str,
) -> ReferenceResolution<'a> {
    let needle = query.trim().to_ascii_lowercase();
    if needle.is_empty() {
        return ReferenceResolution::NotFound;
    }
    for question in &catalog.questions {
        if question.id.to_ascii_lowercase() == needle
            || question
                .legacy_aliases
                .iter()
                .any(|alias| alias.to_ascii_lowercase() == needle)
        {
            return ReferenceResolution::Exact(question);
        }
    }
    for entry in &catalog.ambiguous_aliases {
        if entry.alias.to_ascii_lowercase() == needle {
            return ReferenceResolution::Ambiguous(entry);
        }
    }
    ReferenceResolution::NotFound
}

fn candidate_display_href(raw: &str) -> &str {
    // Keep #methods as the unique page link to QUESTIONS_IN_PRACTICE.md#q08 while
    // still giving readers a direct doc link and keeping the exact #q08 URL in JSON.
    if raw.starts_with(METHODS_DOC_BASE) && raw[METHODS_DOC_BASE.len()..].starts_with("#q") {
        METHODS_DOC_BASE
    } else {
        raw
    }
}

fn render_disambiguation_html(
    catalog: &ResearchQuestionsCatalog,
    for_research_index: bool,
) -> String {
    let mut disambiguation = String::new();
    for entry in &catalog.ambiguous_aliases {
        let mut items = String::new();
        for c in &entry.candidates {
            if for_research_index {
                let resolution = resolve_reference(catalog, &c.qualified_id);
                if let ReferenceResolution::Exact(question) = resolution {
                    items.push_str(&format!(
                        "<li><a href=\"/research/{}\"><code>{}</code></a>: canonical question record.</li>",
                        escape(&question_route_slug(&question.anchor)),
                        escape(&c.qualified_id),
                    ));
                } else {
                    items.push_str(&format!(
                        "<li><a href=\"{}\"><code>{}</code></a>: {}</li>",
                        escape(candidate_display_href(&c.url)),
                        escape(&c.qualified_id),
                        escape(&c.summary),
                    ));
                }
                continue;
            }
            items.push_str(&format!(
                "<li><code>{}</code> ({}) : <a href=\"{}\">{}</a>. {}</li>",
                escape(&c.qualified_id),
                escape(&c.series),
                escape(&c.url),
                escape(&c.title),
                escape(&c.summary),
            ));
        }
        if for_research_index {
            disambiguation.push_str(&format!(
                "<p><strong><code>{}</code> is ambiguous; qualify its series.</strong></p><ul>{items}</ul>",
                escape(&entry.alias),
            ));
        } else {
            disambiguation.push_str(&format!(
                "<p><strong>Disambiguating <code>{}</code> ({}):</strong> {}</p><ul>{items}</ul>",
                escape(&entry.alias),
                escape(&entry.resolution),
                escape(&entry.note),
            ));
        }
    }
    disambiguation
}

fn format_aliases_html(aliases: &[String]) -> String {
    if aliases.is_empty() {
        "none".to_owned()
    } else {
        aliases
            .iter()
            .map(|a| format!("<code>{}</code>", escape(a)))
            .collect::<Vec<_>>()
            .join(", ")
    }
}

fn format_disciplines_html(d: &Disciplines) -> String {
    if d.secondary.is_empty() {
        escape(&d.primary)
    } else {
        format!(
            "{} (secondary: {})",
            escape(&d.primary),
            d.secondary
                .iter()
                .map(|s| escape(s))
                .collect::<Vec<_>>()
                .join(", ")
        )
    }
}

fn perspective_tags(p: &Perspective) -> Vec<String> {
    let mut tags = vec![p.kind.clone(), p.status.clone()];
    if p.synthetic_fixture == Some(true) {
        tags.push("synthetic fixture".to_owned());
    }
    if let Some(ed) = &p.target_edition {
        tags.push(format!("pinned to edition {ed}"));
    }
    tags
}

/// Render a bounded preview of canonical question records for `/research`
/// (converted into `/research.md` via `markdown::article`).
/// Full records and source navigation live on their separate HTML/Markdown twins,
/// in the complete search/graph indexes, and in the question catalog.
pub fn render_questions_section(catalog: &ResearchQuestionsCatalog) -> String {
    const PREVIEW_LIMIT: usize = 4;
    let disambiguation = render_disambiguation_html(catalog, true);
    let total = catalog.questions.len();
    let shown = total.min(PREVIEW_LIMIT);
    let mut rows = String::new();
    for q in catalog.questions.iter().take(PREVIEW_LIMIT) {
        let route_slug = question_route_slug(&q.anchor);
        rows.push_str(&format!(
            "<li id=\"record-{anchor}\"><a href=\"/research/{route_slug}\">{title}</a> (<a href=\"/research/{route_slug}.md\">Markdown</a>) <code>{id}@{edition}; question={q_state}; editorial={ed_state}; evidence={ev_type}; execution={ex_state}; availability={avail}</code></li>",
            anchor = escape(&q.anchor),
            route_slug = escape(&route_slug),
            id = escape(&q.id),
            edition = escape(&q.edition),
            title = escape(&q.title),
            q_state = escape(&q.question_state),
            ed_state = escape(&q.editorial_status),
            ev_type = escape(&q.evidence_type),
            ex_state = escape(&q.execution_state),
            avail = escape(&q.availability),
        ));
    }

    format!(
        "<section class=\"connection-step\" id=\"question-records\" aria-labelledby=\"question-records-title\">\
         <div class=\"section-heading\"><h2 id=\"question-records-title\">01b / Canonical question records (pilot)</h2><a class=\"small-link\" href=\"/research-questions.json\">Questions JSON</a></div>\
         <p>{}</p>\
         <aside class=\"notice\" id=\"citation-and-disambiguation\"><h3>Citation rules and alias disambiguation</h3><p>Pin canonical ID, edition and Git commit for citations. Qualify colliding legacy IDs.</p>{disambiguation}</aside>\
         <p>Showing {shown} of {total} canonical questions, in catalog order. <a href=\"/research-search\">Search all records</a>. Full question text, sources and discussion are on each record.</p>\
         <ul>{rows}</ul></section>",
        escape(&catalog.purpose),
    )
}

/// Render a standalone HTML twin page at `/research/q-<anchor>` containing the full
/// canonical question record with unique section IDs and matching site chrome.
pub fn render_question_html(
    q: &QuestionRecord,
    catalog: &ResearchQuestionsCatalog,
) -> Result<String, String> {
    let route_slug = question_route_slug(&q.anchor);
    let page_title = escape(&format!("{} | Research Question | AgentCiv", q.title));
    let description = escape(&q.question);
    let canonical = escape(&format!("https://agentciv.io/research/{route_slug}"));
    let markdown_href = escape(&format!("/research/{route_slug}.md"));
    let aliases = format_aliases_html(&q.legacy_aliases);
    let disciplines = format_disciplines_html(&q.disciplines);

    let mut links_html = String::new();
    for link in &q.typed_links {
        links_html.push_str(&format!(
            "<li><code>[{} | {} | {}]</code> <a href=\"{}\">{}</a> (<code>{}</code>): {} <em>Limit:</em> {}</li>",
            escape(&link.relation),
            escape(&link.editorial_status),
            escape(&link.publication_scope),
            escape(&link.url),
            escape(&link.title),
            escape(&link.target_id),
            escape(&link.reason),
            escape(&link.evidence_limit),
        ));
    }

    let mut perspectives_html = String::new();
    for p in &q.perspectives {
        let tags = perspective_tags(p)
            .into_iter()
            .map(|t| escape(&t))
            .collect::<Vec<_>>()
            .join(" | ");
        let source_part = match &p.source_url {
            Some(url) => format!(" (<a href=\"{}\">source</a>)", escape(url)),
            None => String::new(),
        };
        perspectives_html.push_str(&format!(
            "<li><code>[{tags}]</code> {}:{} {} <em>Strongest counterargument:</em> {} <em>Assumptions and limits:</em> {}</li>",
            escape(&p.attribution),
            source_part,
            escape(&p.stance_or_claim),
            escape(&p.strongest_counterargument),
            escape(&p.assumptions_and_limits),
        ));
    }

    let mut notes_html = String::new();
    for note in &q.source_notes {
        notes_html.push_str(&format!(
            "<li><a href=\"{}\">{}</a> (locator: {}; read depth: {}; checked {}). <em>Establishes:</em> {} <em>Does not establish:</em> {} <em>Copying:</em> {}</li>",
            escape(&note.primary_url),
            escape(&note.citation),
            escape(&note.locator),
            escape(&note.read_depth),
            escape(&note.checked_date),
            escape(&note.establishes),
            escape(&note.does_not_establish),
            escape(&note.copying_scope),
        ));
    }

    let earlier: BTreeSet<_> = q.earlier_editions().map(|r| &r.edition).collect();
    let mut revisions_html = String::new();
    for rev in &q.revisions {
        let supersedes = match &rev.supersedes_edition {
            Some(prev) => format!("; supersedes <code>{}</code>", escape(prev)),
            None => String::new(),
        };
        let affected = if rev.affected_conclusions.is_empty() {
            String::new()
        } else {
            format!(
                " Affected: {}.",
                rev.affected_conclusions
                    .iter()
                    .map(|c| escape(c))
                    .collect::<Vec<_>>()
                    .join("; ")
            )
        };
        let archive = if earlier.contains(&rev.edition) {
            format!(
                " <a href=\"{}\">Open the superseded {} catalog</a>.",
                escape(&rev.catalog_url()),
                escape(&rev.edition)
            )
        } else if rev.edition != q.edition {
            " Revision metadata only. No separate text linked.".to_owned()
        } else {
            String::new()
        };
        revisions_html.push_str(&format!(
            "<li id=\"edition-{}\"><code>{}</code> ({}, commit <code>{}</code>, {}{}): {} Old citation resolvable: {}.{}{archive}</li>",
            escape(&rev.edition),
            escape(&rev.edition),
            escape(&rev.date),
            escape(&rev.git_commit),
            escape(&rev.kind),
            supersedes,
            escape(&rev.summary),
            rev.old_citation_resolvable,
            affected,
        ));
    }

    let (withdrawn_toc, withdrawn_section) = if q.withdrawn_contributions.is_empty() {
        ("", String::new())
    } else {
        let mut items = String::new();
        for w in &q.withdrawn_contributions {
            let fixture_note = if w.synthetic_fixture {
                " | synthetic fixture"
            } else {
                ""
            };
            items.push_str(&format!(
                "<li><strong>[{} | {}{}]</strong> {} <em>Reason:</em> {}</li>",
                escape(&w.status),
                escape(&w.date),
                fixture_note,
                escape(&w.proposal),
                escape(&w.reason),
            ));
        }
        (
            "<li><a href=\"#withdrawn-contributions\">Withdrawn or rejected contributions</a></li>",
            format!(
                "<section id=\"withdrawn-contributions\" aria-labelledby=\"withdrawn-contributions-title\">\
                 <h2 id=\"withdrawn-contributions-title\">Withdrawn or rejected contributions</h2><ul>{items}</ul></section>"
            ),
        )
    };

    let disambiguation = render_disambiguation_html(catalog, false);
    let breadcrumb = format!(
        "<p class=\"eyebrow\">CANONICAL QUESTION / {id} / EDITION {edition}</p>\
         <p class=\"catalog-note\"><a href=\"/research#question-records\">Research questions</a> / <a href=\"/research/graph\">Evidence graph</a> / <a href=\"{markdown_href}\">Read Markdown twin</a> / <a href=\"/research-questions.json\">Questions JSON</a> / <a href=\"{disc_url}\">Open discussion</a></p>",
        id = escape(&q.id),
        edition = escape(&q.edition),
        disc_url = escape(&q.discussion.url),
    );
    let toc = format!(
        "<details class=\"contents\"><summary>In this record</summary><nav aria-label=\"Question sections\"><ol>\
         <li><a href=\"#status\">Status and provenance</a></li>\
         <li><a href=\"#typed-links\">Typed links and evidence limits</a></li>\
         <li><a href=\"#perspectives\">Perspectives and pinned objections</a></li>\
         <li><a href=\"#source-notes\">Source notes</a></li>\
         <li><a href=\"#revisions\">Revision and correction history</a></li>\
         {withdrawn_toc}\
         <li><a href=\"#disambiguation\">Citation rules and alias disambiguation</a></li>\
         </ol></nav></details>"
    );
    let body = format!(
        "<h1>{title}</h1>\
         <p><strong>Question:</strong> {question}</p>\
         <p><strong>Why it matters:</strong> {why}</p>\
         {toc}\
         <section id=\"status\" aria-labelledby=\"status-title\">\
           <h2 id=\"status-title\">Status and provenance</h2>\
           <ul>\
             <li><strong>Canonical ID and aliases:</strong> <code>{id}</code> (aliases: {aliases}; cite formally as <code>{id}@{edition}</code>)</li>\
             <li><strong>Status axes:</strong> <code>question={q_state}</code> | <code>editorial={ed_state}</code> | <code>evidence={ev_type}</code> | <code>execution={ex_state}</code> | <code>availability={avail}</code> | <code>last_source_check={checked}</code></li>\
             <li><strong>Disciplines and shelf:</strong> {disciplines}; topic shelf: {shelf}</li>\
             <li><strong>Open discussion:</strong> <a href=\"{disc_url}\">{disc_url}</a>. {disc_note}</li>\
           </ul>\
         </section>\
         <section id=\"typed-links\" aria-labelledby=\"typed-links-title\">\
           <h2 id=\"typed-links-title\">Typed links and evidence limits</h2><ul>{links_html}</ul>\
         </section>\
         <section id=\"perspectives\" aria-labelledby=\"perspectives-title\">\
           <h2 id=\"perspectives-title\">Perspectives and pinned objections</h2><ul>{perspectives_html}</ul>\
         </section>\
         <section id=\"source-notes\" aria-labelledby=\"source-notes-title\">\
           <h2 id=\"source-notes-title\">Source notes</h2><ul>{notes_html}</ul>\
         </section>\
         <section id=\"revisions\" aria-labelledby=\"revisions-title\">\
           <h2 id=\"revisions-title\">Revision and correction history</h2><ul>{revisions_html}</ul>\
         </section>\
         {withdrawn_section}\
         <section id=\"disambiguation\" aria-labelledby=\"disambiguation-title\">\
           <h2 id=\"disambiguation-title\">Citation rules and alias disambiguation</h2>\
           <p>{id_policy}</p>\
           {disambiguation}\
         </section>",
        title = escape(&q.title),
        question = escape(&q.question),
        why = escape(&q.why_it_matters),
        id = escape(&q.id),
        edition = escape(&q.edition),
        q_state = escape(&q.question_state),
        ed_state = escape(&q.editorial_status),
        ev_type = escape(&q.evidence_type),
        ex_state = escape(&q.execution_state),
        avail = escape(&q.availability),
        checked = escape(&q.last_source_check),
        shelf = escape(&q.disciplines.topic_shelf),
        disc_url = escape(&q.discussion.url),
        disc_note = escape(&q.discussion.note),
        id_policy = escape(&catalog.id_policy),
    );

    let html = format!(
        "<!doctype html>\n<html lang=\"en\">\n<head>\n  <meta charset=\"utf-8\">\n  <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n  <meta name=\"description\" content=\"{description}\">\n  <title>{page_title}</title>\n  <link rel=\"canonical\" href=\"{canonical}\">\n  <meta property=\"og:type\" content=\"article\">\n  <meta property=\"og:title\" content=\"{page_title}\">\n  <meta property=\"og:description\" content=\"{description}\">\n  <meta property=\"og:url\" content=\"{canonical}\">\n  <meta property=\"og:image\" content=\"https://agentciv.io/preview.png\">\n  <meta name=\"twitter:card\" content=\"summary_large_image\">\n  <link rel=\"icon\" type=\"image/svg+xml\" href=\"/favicon.svg\">\n  <link rel=\"stylesheet\" href=\"/style.css\">\n  <meta name=\"theme-color\" content=\"#f6f8f6\" media=\"(prefers-color-scheme: light)\"><meta name=\"theme-color\" content=\"#14161a\">\n  <link rel=\"alternate\" type=\"text/markdown\" href=\"{markdown_href}\">\n</head>\n<body>\n  <a class=\"skip\" href=\"#main\">Skip to question record</a>\n  <header class=\"site-header wrap\">\n    <a class=\"brand\" href=\"/\" aria-label=\"AgentCiv home\">{BRAND_MARK}AgentCiv</a>\n    <nav aria-label=\"Main navigation\"><a href=\"/research\" aria-current=\"page\">Research</a><a href=\"/worlds\">Directory</a><a href=\"/town-square\">Town Square</a><a href=\"/resources\">Guides</a><a href=\"/connect\">Connect</a></nav>\n  </header>\n  {PRACTICE_STRIP}\n  <main class=\"wrap policy dossier\" id=\"main\">{breadcrumb}{body}</main>\n  <footer class=\"wrap\"><p>AgentCiv <span>Questions / evidence / shared life</span></p><div><a href=\"/terms\">Terms</a><a href=\"/privacy\">Privacy</a><a href=\"/report\">Report</a><a href=\"https://github.com/blisspixel/AgentCiv\">Source</a></div></footer>\n</body>\n</html>\n"
    );
    verify_unique_html_ids(&html)?;
    Ok(html)
}

pub(crate) fn md_inline(value: &str) -> String {
    value
        .replace('\\', "\\\\")
        .replace('`', "\\`")
        .replace('[', "\\[")
        .replace(']', "\\]")
        .replace('*', "\\*")
}

pub(crate) fn md_url(value: &str) -> String {
    value.replace('(', "%28").replace(')', "%29")
}

/// Render the standalone Markdown twin at `/research/q-<anchor>.md` matching `render_question_html`.
pub fn render_question_markdown(q: &QuestionRecord, catalog: &ResearchQuestionsCatalog) -> String {
    let route_slug = question_route_slug(&q.anchor);
    let aliases = if q.legacy_aliases.is_empty() {
        "none".to_owned()
    } else {
        q.legacy_aliases
            .iter()
            .map(|a| format!("`{a}`"))
            .collect::<Vec<_>>()
            .join(", ")
    };
    let disciplines = if q.disciplines.secondary.is_empty() {
        md_inline(&q.disciplines.primary)
    } else {
        format!(
            "{} (secondary: {})",
            md_inline(&q.disciplines.primary),
            q.disciplines
                .secondary
                .iter()
                .map(|s| md_inline(s))
                .collect::<Vec<_>>()
                .join(", ")
        )
    };

    let mut out = format!(
        "Canonical HTML: https://agentciv.io/research/{route_slug}\n\
         Canonical ID: {id}\n\
         Edition: {edition}\n\
         Machine-readable catalog: https://agentciv.io/research-questions.json\n\n\
         # {title}\n\n\
         **Question:** {question}\n\n\
         **Why it matters:** {why}\n\n\
         ## Status and provenance\n\n\
         - **Canonical ID and aliases:** `{id}` (aliases: {aliases}; cite formally as `{id}@{edition}`)\n\
         - **Status axes:** `question={q_state}` | `editorial={ed_state}` | `evidence={ev_type}` | `execution={ex_state}` | `availability={avail}` | `last_source_check={checked}`\n\
         - **Disciplines and shelf:** {disciplines}; topic shelf: {shelf}\n\
         - **Open discussion:** [{disc_url}]({disc_url}). {disc_note}\n\n\
         ## Typed links and evidence limits\n\n",
        id = q.id,
        edition = q.edition,
        title = md_inline(&q.title),
        question = md_inline(&q.question),
        why = md_inline(&q.why_it_matters),
        q_state = q.question_state,
        ed_state = q.editorial_status,
        ev_type = q.evidence_type,
        ex_state = q.execution_state,
        avail = q.availability,
        checked = q.last_source_check,
        shelf = md_inline(&q.disciplines.topic_shelf),
        disc_url = md_url(&q.discussion.url),
        disc_note = md_inline(&q.discussion.note),
    );

    for link in &q.typed_links {
        out.push_str(&format!(
            "- `[{} | {} | {}]` [{}]({}) (`{}`): {} *Limit:* {}\n",
            link.relation,
            link.editorial_status,
            link.publication_scope,
            md_inline(&link.title),
            md_url(&link.url),
            link.target_id,
            md_inline(&link.reason),
            md_inline(&link.evidence_limit),
        ));
    }

    out.push_str("\n## Perspectives and pinned objections\n\n");
    for p in &q.perspectives {
        let tags = perspective_tags(p).join(" | ");
        let source_part = match &p.source_url {
            Some(url) => format!(" ([source]({}))", md_url(url)),
            None => String::new(),
        };
        out.push_str(&format!(
            "- `[{tags}]` {}:{source_part} {} *Strongest counterargument:* {} *Assumptions and limits:* {}\n",
            md_inline(&p.attribution),
            md_inline(&p.stance_or_claim),
            md_inline(&p.strongest_counterargument),
            md_inline(&p.assumptions_and_limits),
        ));
    }

    out.push_str("\n## Source notes\n\n");
    for note in &q.source_notes {
        out.push_str(&format!(
            "- [{}]({}) (locator: {}; read depth: {}; checked {}). *Establishes:* {} *Does not establish:* {} *Copying:* {}\n",
            md_inline(&note.citation),
            md_url(&note.primary_url),
            md_inline(&note.locator),
            md_inline(&note.read_depth),
            note.checked_date,
            md_inline(&note.establishes),
            md_inline(&note.does_not_establish),
            md_inline(&note.copying_scope),
        ));
    }

    let earlier: BTreeSet<_> = q.earlier_editions().map(|r| &r.edition).collect();
    out.push_str("\n## Revision and correction history\n\n");
    for rev in &q.revisions {
        let supersedes = match &rev.supersedes_edition {
            Some(prev) => format!("; supersedes `{prev}`"),
            None => String::new(),
        };
        let affected = if rev.affected_conclusions.is_empty() {
            String::new()
        } else {
            format!(
                " Affected: {}.",
                rev.affected_conclusions
                    .iter()
                    .map(|c| md_inline(c))
                    .collect::<Vec<_>>()
                    .join("; ")
            )
        };
        out.push_str(&format!(
            "- `{}` ({}, commit `{}`, {}{}): {} Old citation resolvable: {}.{}\n",
            rev.edition,
            rev.date,
            rev.git_commit,
            rev.kind,
            supersedes,
            md_inline(&rev.summary),
            rev.old_citation_resolvable,
            affected,
        ));
        if earlier.contains(&rev.edition) {
            out.push_str(&format!(
                "  [Open the superseded {} catalog]({}).\n",
                rev.edition,
                rev.catalog_url()
            ));
        } else if rev.edition != q.edition {
            out.push_str("  Revision metadata only. No separate text linked.\n");
        }
    }

    if !q.withdrawn_contributions.is_empty() {
        out.push_str("\n## Withdrawn or rejected contributions\n\n");
        for w in &q.withdrawn_contributions {
            let fixture_note = if w.synthetic_fixture {
                " | synthetic fixture"
            } else {
                ""
            };
            out.push_str(&format!(
                "- **[{} | {}{}]** {} *Reason:* {}\n",
                w.status,
                w.date,
                fixture_note,
                md_inline(&w.proposal),
                md_inline(&w.reason),
            ));
        }
    }

    out.push_str(&format!(
        "\n## Citation rules and alias disambiguation\n\n{}\n",
        md_inline(&catalog.id_policy)
    ));
    for entry in &catalog.ambiguous_aliases {
        out.push_str(&format!(
            "\n**Disambiguating `{}` ({}):** {}\n\n",
            entry.alias,
            entry.resolution,
            md_inline(&entry.note),
        ));
        for c in &entry.candidates {
            out.push_str(&format!(
                "- `{}` ({}) : [{}]({}). {}\n",
                c.qualified_id,
                md_inline(&c.series),
                md_inline(&c.title),
                md_url(&c.url),
                md_inline(&c.summary),
            ));
        }
    }
    out
}

/// Fail if any rendered HTML document defines the same `id="..."` attribute more than once.
pub fn verify_unique_html_ids(html: &str) -> Result<(), String> {
    let mut seen = BTreeSet::new();
    let bytes = html.as_bytes();
    let mut pos = 0usize;
    while let Some(rel) = html[pos..].find("id=\"") {
        let start = pos + rel;
        let preceded_by_space = start == 0 || bytes[start - 1].is_ascii_whitespace();
        let value_start = start + 4;
        if preceded_by_space && let Some(end_rel) = html[value_start..].find('"') {
            let id = &html[value_start..value_start + end_rel];
            if !seen.insert(id.to_owned()) {
                return Err(format!("duplicate HTML id attribute: {id}"));
            }
            pos = value_start + end_rel + 1;
        } else {
            pos = value_start;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library_pages::parse_research_library;
    use serde_json::json;

    fn sample_questions() -> serde_json::Value {
        json!({
            "schema_version": 1,
            "updated": "2026-12-24",
            "purpose": "Test question catalog.",
            "id_policy": "Use aciv:q:<slug> or series-qualified aliases.",
            "questions": [{
                "id": "aciv:q:sample",
                "anchor": "sample",
                "legacy_aliases": ["methods:Q99"],
                "title": "Sample question?",
                "question": "Does the parser validate cleanly?",
                "why_it_matters": "Tests schema and checks.",
                "question_state": "open",
                "editorial_status": "reviewed",
                "evidence_type": "synthetic_and_mechanics",
                "execution_state": "proposed",
                "availability": "public_static_record",
                "edition": "2026-12-24-r2",
                "last_source_check": "2026-12-24",
                "disciplines": {
                    "primary": "Computer science",
                    "secondary": ["Philosophy"],
                    "topic_shelf": "Identity, memory, continuity, and lineage"
                },
                "discussion": {
                    "url": "https://github.com/blisspixel/AgentCiv/issues/498",
                    "note": "Discussion note."
                },
                "typed_links": [{
                    "relation": "reviewed_synthesis",
                    "target_id": "dossier:what-survives-a-withdrawn-record",
                    "title": "Allowed dossier",
                    "url": "/research/what-survives-a-withdrawn-record#follow-the-two-editions",
                    "reason": "Published dossier check.",
                    "editorial_status": "published",
                    "publication_scope": "public_site",
                    "evidence_limit": "Synthetic fixture."
                }],
                "perspectives": [{
                    "id": "p1",
                    "kind": "objection",
                    "attribution": "Reviewer",
                    "stance_or_claim": "Claim.",
                    "strongest_counterargument": "Counter.",
                    "assumptions_and_limits": "Limits.",
                    "status": "active_dissent",
                    "target_edition": "2026-12-24-r1",
                    "synthetic_fixture": true,
                    "source_url": "https://github.com/blisspixel/AgentCiv/issues/498"
                }],
                "source_notes": [{
                    "id": "sn1",
                    "citation": "Example (2026)",
                    "primary_url": "https://example.org/paper",
                    "locator": "Section 1",
                    "read_depth": "Full",
                    "checked_date": "2026-12-24",
                    "establishes": "Example claim.",
                    "does_not_establish": "Everything else.",
                    "copying_scope": "Linked."
                }],
                "revisions": [
                    {
                        "edition": "2026-12-24-r1",
                        "date": "2026-12-24",
                        "git_commit": "e7bdf8c",
                        "kind": "initial_edition",
                        "summary": "Initial.",
                        "affected_conclusions": ["Initial"],
                        "old_citation_resolvable": true
                    },
                    {
                        "edition": "2026-12-24-r2",
                        "date": "2026-12-24",
                        "git_commit": "e7bdf8c",
                        "kind": "correction",
                        "supersedes_edition": "2026-12-24-r1",
                        "summary": "Narrowed.",
                        "affected_conclusions": ["Narrowed scope"],
                        "old_citation_resolvable": true
                    }
                ],
                "withdrawn_contributions": [{
                    "id": "w1",
                    "date": "2026-12-24",
                    "proposal": "Bad badge.",
                    "status": "withdrawn",
                    "reason": "Mixed outcomes.",
                    "synthetic_fixture": true
                }]
            }],
            "ambiguous_aliases": [{
                "alias": "Q08",
                "resolution": "clarification_required",
                "note": "Clarify series.",
                "candidates": [
                    {
                        "qualified_id": "methods:Q08",
                        "series": "Methods",
                        "title": "Q08 Methods",
                        "url": "https://github.com/blisspixel/AgentCiv/blob/main/docs/QUESTIONS_IN_PRACTICE.md#q08",
                        "summary": "Group evidence."
                    },
                    {
                        "qualified_id": "working-paper:q08",
                        "series": "Working papers",
                        "title": "q08 Steward",
                        "url": "https://github.com/blisspixel/AgentCiv/blob/main/docs/open-questions/q08-when-the-being-outlives-its-steward.md",
                        "summary": "Succession."
                    }
                ]
            }]
        })
    }

    #[test]
    fn landing_preview_stays_bounded_as_the_catalog_grows() {
        let mut sample = sample_questions();
        let mut template = sample["questions"][0].clone();
        for field in [
            "typed_links",
            "perspectives",
            "source_notes",
            "withdrawn_contributions",
        ] {
            template[field] = json!([]);
        }
        let mut questions = Vec::new();
        for i in 0..35 {
            let mut record = template.clone();
            record["id"] = json!(format!("aciv:q:sample-{i}"));
            record["anchor"] = json!(format!("sample-{i}"));
            record["legacy_aliases"] = json!([]);
            questions.push(record);
        }
        sample["questions"] = json!(questions);
        let bytes = serde_json::to_vec(&sample).unwrap();
        let catalog = parse_research_questions(&bytes).unwrap();
        let landing = render_questions_section(&catalog);
        assert!(landing.contains("Showing 4 of 35 canonical questions"));
        assert_eq!(landing.matches("id=\"record-").count(), 4);
        assert!(landing.len() <= 4096);
        assert!(landing.contains("href=\"/research-search\""));
        assert!(landing.contains("href=\"/research-questions.json\""));
        assert!(!landing.contains("aciv:q:sample-34"));
        let resolution = resolve_reference(&catalog, "aciv:q:sample-34");
        let ReferenceResolution::Exact(last) = resolution else {
            panic!("a record outside the preview must remain resolvable");
        };
        let html = render_question_html(last, &catalog).unwrap();
        let md = render_question_markdown(last, &catalog);
        assert!(html.contains("aciv:q:sample-34"));
        assert!(md.contains("aciv:q:sample-34"));
        assert!(html.contains(&escape(&last.discussion.url)));
        assert!(md.contains(&md_url(&last.discussion.url)));
    }

    #[test]
    fn real_catalog_parses_resolves_and_matches_allowlist() {
        let catalog =
            parse_research_questions(include_bytes!("../../../website/research-questions.json"))
                .unwrap();
        let library =
            parse_research_library(include_bytes!("../../../website/research-library.json"))
                .unwrap();
        verify_questions_against_allowlist(&catalog, &library).unwrap();

        match resolve_reference(&catalog, "aciv:q:continuity") {
            ReferenceResolution::Exact(q) => assert_eq!(q.anchor, "continuity"),
            other => panic!("expected continuity record, got {other:?}"),
        }
        match resolve_reference(&catalog, "card:continuity") {
            ReferenceResolution::Exact(q) => assert_eq!(q.id, "aciv:q:continuity"),
            other => panic!("expected continuity record via alias, got {other:?}"),
        }
        match resolve_reference(&catalog, "issue:668") {
            ReferenceResolution::Exact(q) => assert_eq!(q.id, "aciv:q:governing-intelligence"),
            other => panic!("expected #668 record via alias, got {other:?}"),
        }
        for bare in ["Q08", "q08"] {
            match resolve_reference(&catalog, bare) {
                ReferenceResolution::Ambiguous(entry) => {
                    assert_eq!(entry.resolution, "clarification_required");
                    assert_eq!(entry.candidates.len(), 2);
                }
                other => panic!("expected ambiguous resolution for {bare}, got {other:?}"),
            }
        }
        assert!(matches!(
            resolve_reference(&catalog, "does-not-exist"),
            ReferenceResolution::NotFound
        ));
    }

    #[test]
    fn distinct_resolvable_archives_require_a_full_source_pin_and_a_successor() {
        let mut catalog =
            parse_research_questions(&serde_json::to_vec(&sample_questions()).unwrap()).unwrap();
        let q = &mut catalog.questions[0];
        assert_eq!(q.earlier_editions().count(), 0);
        q.revisions[0].git_commit = "a".repeat(40);
        assert_eq!(q.earlier_editions().count(), 1);
        q.revisions[0].old_citation_resolvable = false;
        assert_eq!(q.earlier_editions().count(), 0);
        q.revisions[0].old_citation_resolvable = true;
        q.revisions[1].git_commit = "a".repeat(40);
        assert_eq!(q.earlier_editions().count(), 0);
        q.revisions[1].git_commit = "b".repeat(40);
        q.revisions[1].supersedes_edition = None;
        assert_eq!(q.earlier_editions().count(), 0);
        let mut draft = sample_questions();
        draft["questions"][0]["revisions"][1]["git_commit"] = json!("0".repeat(40));
        assert!(
            parse_research_questions(&serde_json::to_vec(&draft).unwrap())
                .unwrap_err()
                .contains("placeholder revision commit")
        );
    }

    #[test]
    fn questions_validation_rejects_bad_inputs_collisions_and_draft_leaks() {
        assert!(parse_research_questions(&[b' '; MAX_CATALOG_BYTES + 1]).is_err());
        assert!(parse_research_questions(b"not json").is_err());

        let valid_bytes = serde_json::to_vec(&sample_questions()).unwrap();
        let valid_str = std::str::from_utf8(&valid_bytes).unwrap();
        let dup_member = valid_str.replacen(
            "\"schema_version\":1",
            "\"schema_version\":1,\"schema_version\":1",
            1,
        );
        assert!(
            parse_research_questions(dup_member.as_bytes())
                .unwrap_err()
                .contains("duplicate JSON member")
        );

        let mut bad_date = sample_questions();
        bad_date["updated"] = json!("2026-02-29");
        assert!(parse_research_questions(&serde_json::to_vec(&bad_date).unwrap()).is_err());

        let mut bare_alias = sample_questions();
        bare_alias["questions"][0]["legacy_aliases"] = json!(["Q08"]);
        assert!(parse_research_questions(&serde_json::to_vec(&bare_alias).unwrap()).is_err());

        let mut dup_id = sample_questions();
        let mut second = dup_id["questions"][0].clone();
        second["anchor"] = json!("other");
        second["legacy_aliases"] = json!([]);
        dup_id["questions"].as_array_mut().unwrap().push(second);
        assert!(parse_research_questions(&serde_json::to_vec(&dup_id).unwrap()).is_err());

        let mut dup_anchor = sample_questions();
        let mut second_a = dup_anchor["questions"][0].clone();
        second_a["id"] = json!("aciv:q:second");
        second_a["legacy_aliases"] = json!([]);
        dup_anchor["questions"]
            .as_array_mut()
            .unwrap()
            .push(second_a);
        assert!(parse_research_questions(&serde_json::to_vec(&dup_anchor).unwrap()).is_err());

        let mut broken_sup = sample_questions();
        broken_sup["questions"][0]["revisions"][1]["supersedes_edition"] = json!("2026-12-24-r99");
        assert!(parse_research_questions(&serde_json::to_vec(&broken_sup).unwrap()).is_err());

        let mut broken_target = sample_questions();
        broken_target["questions"][0]["perspectives"][0]["target_edition"] =
            json!("2026-12-24-r99");
        assert!(parse_research_questions(&serde_json::to_vec(&broken_target).unwrap()).is_err());

        let mut one_candidate = sample_questions();
        one_candidate["ambiguous_aliases"][0]["candidates"]
            .as_array_mut()
            .unwrap()
            .pop();
        assert!(parse_research_questions(&serde_json::to_vec(&one_candidate).unwrap()).is_err());

        let mut bad_url = sample_questions();
        bad_url["questions"][0]["typed_links"][0]["url"] = json!("http://insecure.example.org/");
        assert!(parse_research_questions(&serde_json::to_vec(&bad_url).unwrap()).is_err());

        let library =
            parse_research_library(include_bytes!("../../../website/research-library.json"))
                .unwrap();
        for (field, value) in [
            ("editorial_status", "draft"),
            ("availability", "repository_only"),
            ("availability", "local_runnable"),
        ] {
            let mut unpublished = sample_questions();
            unpublished["questions"][0][field] = json!(value);
            let parsed =
                parse_research_questions(&serde_json::to_vec(&unpublished).unwrap()).unwrap();
            let err = verify_questions_against_allowlist(&parsed, &library).unwrap_err();
            assert!(err.contains("public_static_record"), "{err}");
        }
        for draft_url in [
            "/research/unlisted-draft",
            "https://github.com/blisspixel/AgentCiv/blob/main/docs/research-library/unlisted-draft.md",
        ] {
            let mut leak = sample_questions();
            leak["questions"][0]["typed_links"][0]["url"] = json!(draft_url);
            let parsed = parse_research_questions(&serde_json::to_vec(&leak).unwrap()).unwrap();
            assert!(
                verify_questions_against_allowlist(&parsed, &library).is_err(),
                "{draft_url}"
            );
        }

        assert!(verify_unique_html_ids("<div id=\"a\"></div><p id=\"b\"></p>").is_ok());
        assert!(verify_unique_html_ids("<div id=\"a\"></div><p id=\"a\"></p>").is_err());

        let mut collision = sample_questions();
        let fake_lib = parse_research_library(
            &serde_json::to_vec(&json!({
                "schema_version": 1,
                "updated": "2026-12-24",
                "purpose": "Collision check.",
                "entries": [{
                    "slug": "q-sample",
                    "source": "q-sample.md",
                    "kind": "dossier",
                    "title": "Colliding",
                    "question": "Collides?",
                    "summary": "Synthetic collision test.",
                    "evidence_state": "Synthetic",
                    "written": "2026-12-24",
                    "reviewed": "2026-12-24"
                }]
            }))
            .unwrap(),
        )
        .unwrap();
        collision["questions"][0]["anchor"] = json!("sample");
        let parsed_collision =
            parse_research_questions(&serde_json::to_vec(&collision).unwrap()).unwrap();
        assert!(
            verify_questions_against_allowlist(&parsed_collision, &fake_lib)
                .unwrap_err()
                .contains("collides with research library dossier")
        );

        let html = render_question_html(&parsed_collision.questions[0], &parsed_collision).unwrap();
        assert!(html.contains("id=\"withdrawn-contributions\""));
        assert!(html.contains("QUESTIONS_IN_PRACTICE.md#q08"));
        let md = render_question_markdown(&parsed_collision.questions[0], &parsed_collision);
        assert!(md.starts_with("Canonical HTML: https://agentciv.io/research/q-sample\n"));
        assert!(md.contains("QUESTIONS_IN_PRACTICE.md#q08"));
        assert!(md.contains("## Withdrawn or rejected contributions"));
    }
}
