//! Dated public changes shelf (`/research/changes`, `/research/changes.md`),
//! machine-readable catalog (`/research-changes.json`), and RFC 4287 Atom feed
//! (`/research-changes.xml`).
//!
//! Maintained only for substantive reviewed public changes without visitor
//! tracking, commit-log churn, push delivery, or exposure of unpublished drafts.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use url::Url;

use crate::library_pages::{
    BRAND_MARK, PRACTICE_STRIP, ResearchLibrary, allowed_sources_set,
    targets_unlisted_research_draft,
};
use crate::questions::{
    ResearchQuestionsCatalog, check_text, md_inline, md_url, question_route_slug,
    validate_record_url, verify_unique_html_ids,
};
use crate::{MAX_CATALOG_BYTES, date, escape, parse_unique_json};

/// JSON Schema governing `website/research-changes.json`.
pub(crate) const RESEARCH_CHANGES_SCHEMA: &str =
    include_str!("../../../website/research-changes.schema.json");

/// Public route slug under `/research/<slug>` for the dated changes shelf.
pub(crate) const CHANGES_ROUTE_SLUG: &str = "changes";

/// Validated catalog of substantive public research and availability changes.
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ResearchChangesCatalog {
    pub schema_version: u32,
    pub updated: String,
    pub purpose: String,
    pub scope_note: String,
    pub entries: Vec<ChangeEntry>,
}

/// One dated, bounded public change or retraction entry on the changes shelf.
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ChangeEntry {
    pub id: String,
    pub published: String,
    pub modified: String,
    pub change_kind: String,
    pub delivery_state: String,
    pub evidence_status: String,
    pub target_id: String,
    pub target_revision: String,
    pub title: String,
    pub summary: String,
    pub canonical_url: String,
    pub source_url: String,
    pub caveat: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub supersedes_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retraction_note: Option<String>,
}

fn change_anchor_slug(id: &str) -> &str {
    id.strip_prefix("aciv:chg:").unwrap_or(id)
}

fn validate_entry(entry: &ChangeEntry, seen_ids: &mut BTreeSet<String>) -> Result<(), String> {
    let lower_id = entry.id.to_ascii_lowercase();
    if !seen_ids.insert(lower_id) {
        return Err(format!("duplicate research change id: {}", entry.id));
    }
    if !date(&entry.published) || !date(&entry.modified) {
        return Err(format!(
            "{}: published and modified must be valid YYYY-MM-DD calendar dates",
            entry.id
        ));
    }
    if entry.modified < entry.published {
        return Err(format!(
            "{}: modified date `{}` precedes published date `{}`",
            entry.id, entry.modified, entry.published
        ));
    }
    check_text(&entry.id, &entry.target_id, 160)?;
    check_text(&entry.id, &entry.target_revision, 160)?;
    check_text(&entry.id, &entry.title, 180)?;
    check_text(&entry.id, &entry.summary, 500)?;
    check_text(&entry.id, &entry.caveat, 400)?;
    if let Some(note) = &entry.retraction_note {
        check_text(&entry.id, note, 400)?;
    }
    if entry.change_kind == "retraction_marker" && entry.retraction_note.is_none() {
        return Err(format!(
            "{}: retraction_marker entry must include retraction_note",
            entry.id
        ));
    }
    validate_record_url(&entry.canonical_url)?;
    validate_record_url(&entry.source_url)?;
    Ok(())
}

/// Parse and validate `website/research-changes.json`, refusing duplicate JSON
/// members, invalid dates, out-of-order updates, broken supersedes links, and malformed URLs.
pub fn parse_research_changes(bytes: &[u8]) -> Result<ResearchChangesCatalog, String> {
    if bytes.len() > MAX_CATALOG_BYTES {
        return Err(format!(
            "research changes catalog exceeds {MAX_CATALOG_BYTES} bytes"
        ));
    }
    let value = parse_unique_json(bytes)
        .map_err(|error| format!("invalid research changes JSON: {error}"))?;
    let schema: serde_json::Value =
        serde_json::from_str(RESEARCH_CHANGES_SCHEMA).map_err(|error| error.to_string())?;
    jsonschema::validator_for(&schema)
        .map_err(|error| error.to_string())?
        .validate(&value)
        .map_err(|error| format!("research changes schema violation: {error}"))?;
    let catalog: ResearchChangesCatalog = serde_json::from_value(value)
        .map_err(|error| format!("invalid research changes JSON: {error}"))?;

    if catalog.schema_version != 1 {
        return Err("research changes schema_version must be 1".into());
    }
    if !date(&catalog.updated) {
        return Err("research changes updated must be YYYY-MM-DD".into());
    }
    check_text("purpose", &catalog.purpose, 500)?;
    check_text("scope_note", &catalog.scope_note, 600)?;

    let mut seen_ids = BTreeSet::new();
    for entry in &catalog.entries {
        validate_entry(entry, &mut seen_ids)?;
    }
    for entry in &catalog.entries {
        if let Some(prev) = &entry.supersedes_id {
            let lower_prev = prev.to_ascii_lowercase();
            if lower_prev == entry.id.to_ascii_lowercase() {
                return Err(format!("{}: supersedes_id cannot name itself", entry.id));
            }
            if !seen_ids.contains(&lower_prev) {
                return Err(format!(
                    "{}: supersedes_id references unknown entry `{prev}`",
                    entry.id
                ));
            }
        }
    }
    Ok(catalog)
}

fn check_change_url(
    raw: &str,
    allowed_sources: &BTreeSet<&str>,
    allowed_question_routes: &BTreeSet<String>,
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
        if allowed_sources.contains(source.as_str())
            || allowed_question_routes.contains(slug)
            || slug == CHANGES_ROUTE_SLUG
        {
            return Ok(());
        }
        return Err(format!(
            "research changes catalog references unlisted dossier or unknown /research route: {raw}"
        ));
    }

    if targets_unlisted_research_draft(&parsed, allowed_sources) {
        return Err(format!(
            "research changes catalog references unlisted dossier URL: {raw}"
        ));
    }
    Ok(())
}

/// Confirm `research/changes` does not collide with any dossier or canonical question route,
/// and verify every entry URL points only to published dossiers, canonical question pages,
/// `/research/changes`, or non-draft public URLs.
pub fn verify_changes_against_allowlist(
    catalog: &ResearchChangesCatalog,
    library: &ResearchLibrary,
    questions: &ResearchQuestionsCatalog,
) -> Result<(), String> {
    let allowed_sources = allowed_sources_set(library);
    let allowed_question_routes: BTreeSet<String> = questions
        .questions
        .iter()
        .map(|q| question_route_slug(&q.anchor))
        .collect();
    if library
        .entries
        .iter()
        .any(|entry| entry.slug == CHANGES_ROUTE_SLUG)
        || allowed_question_routes.contains(CHANGES_ROUTE_SLUG)
    {
        return Err("changes route slug collides with existing research route".into());
    }
    for entry in &catalog.entries {
        check_change_url(
            &entry.canonical_url,
            &allowed_sources,
            &allowed_question_routes,
        )?;
        check_change_url(
            &entry.source_url,
            &allowed_sources,
            &allowed_question_routes,
        )?;
    }
    Ok(())
}

fn sorted_entries(catalog: &ResearchChangesCatalog) -> Vec<&ChangeEntry> {
    let mut ordered: Vec<&ChangeEntry> = catalog.entries.iter().collect();
    ordered.sort_by(|a, b| {
        b.modified
            .cmp(&a.modified)
            .then_with(|| b.published.cmp(&a.published))
            .then_with(|| a.id.cmp(&b.id))
    });
    ordered
}

/// Render the standalone HTML changes shelf at `/research/changes`.
/// Output contains no wall-clock build timestamp so rebuilds stay identical
/// unless `research-changes.json` changes cleanly.
pub fn render_changes_html(catalog: &ResearchChangesCatalog) -> Result<String, String> {
    let ordered = sorted_entries(catalog);
    let id_to_anchor: BTreeMap<&str, &str> = catalog
        .entries
        .iter()
        .map(|e| (e.id.as_str(), change_anchor_slug(&e.id)))
        .collect();

    let mut cards = String::new();
    for entry in &ordered {
        let slug = change_anchor_slug(&entry.id);
        let supersedes_li = match &entry.supersedes_id {
            Some(prev) => {
                let target_anchor = id_to_anchor
                    .get(prev.as_str())
                    .copied()
                    .unwrap_or_else(|| change_anchor_slug(prev));
                format!(
                    "<li><strong>Supersedes:</strong> <a href=\"#change-{}\"><code>{}</code></a></li>",
                    escape(target_anchor),
                    escape(prev),
                )
            }
            None => String::new(),
        };
        let retraction_li = match &entry.retraction_note {
            Some(note) => format!(
                "<li><strong>Retraction or correction note:</strong> {}</li>",
                escape(note)
            ),
            None => String::new(),
        };
        cards.push_str(&format!(
            "<article class=\"notice\" id=\"change-{slug}\" aria-labelledby=\"change-{slug}-title\">\
             <p class=\"eyebrow\">CHANGE / {kind_upper} / MODIFIED {modified}</p>\
             <h3 id=\"change-{slug}-title\">{title}</h3>\
             <p>{summary}</p>\
             <ul>\
               <li><strong>Change ID:</strong> <code>{id}</code> (published <code>{published}</code>; modified <code>{modified}</code>)</li>\
               <li><strong>Status axes:</strong> <code>delivery={delivery}</code> | <code>evidence={evidence}</code></li>\
               <li><strong>Target and revision:</strong> <code>{target_id}</code> ({target_rev})</li>\
               {supersedes_li}\
               {retraction_li}\
               <li><strong>Caveat:</strong> {caveat}</li>\
               <li><strong>Canonical record:</strong> <a href=\"{canon_url}\">{canon_url}</a> | <strong>Source:</strong> <a href=\"{src_url}\">{src_url}</a></li>\
             </ul>\
             </article>",
            slug = escape(slug),
            kind_upper = escape(&entry.change_kind.to_ascii_uppercase()),
            modified = escape(&entry.modified),
            title = escape(&entry.title),
            summary = escape(&entry.summary),
            id = escape(&entry.id),
            published = escape(&entry.published),
            delivery = escape(&entry.delivery_state),
            evidence = escape(&entry.evidence_status),
            target_id = escape(&entry.target_id),
            target_rev = escape(&entry.target_revision),
            caveat = escape(&entry.caveat),
            canon_url = escape(&entry.canonical_url),
            src_url = escape(&entry.source_url),
        ));
    }

    let description = escape(&catalog.purpose);
    let breadcrumb = "<p class=\"eyebrow\">RESEARCH / DATED PUBLIC CHANGES</p>\
         <p class=\"catalog-note\"><a href=\"/research#start-here\">Research entrance</a> / <a href=\"/research/changes.md\">Read Markdown twin</a> / <a href=\"/research-changes.xml\">Atom feed (RFC 4287)</a> / <a href=\"/research-changes.json\">Changes JSON</a></p>";
    let body = format!(
        "<h1>What changed in public research and access</h1>\
         <p>{purpose}</p>\
         <aside class=\"notice\" id=\"scope-and-interpretation\">\
           <h2>How to read this shelf</h2>\
           <p>{scope_note}</p>\
           <p>Catalog last updated: <code>{updated}</code>. Delivery states (<code>deployed_live</code> vs <code>merged_in_main</code>) and evidence states (<code>reviewed_synthesis</code> or <code>bounded_local_observation</code> vs <code>proposed_unexecuted</code>) remain separate so a merged proposal is never mistaken for a live finding.</p>\
         </aside>\
         <section id=\"entries\" aria-labelledby=\"entries-title\">\
           <h2 id=\"entries-title\">Chronological entries ({count})</h2>\
           {cards}\
         </section>",
        purpose = escape(&catalog.purpose),
        scope_note = escape(&catalog.scope_note),
        updated = escape(&catalog.updated),
        count = ordered.len(),
    );

    let html = format!(
        "<!doctype html>\n<html lang=\"en\">\n<head>\n  <meta charset=\"utf-8\">\n  <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n  <meta name=\"description\" content=\"{description}\">\n  <title>What changed | Research | AgentCiv</title>\n  <link rel=\"canonical\" href=\"https://agentciv.io/research/changes\">\n  <meta property=\"og:type\" content=\"website\">\n  <meta property=\"og:title\" content=\"What changed | Research | AgentCiv\">\n  <meta property=\"og:description\" content=\"{description}\">\n  <meta property=\"og:url\" content=\"https://agentciv.io/research/changes\">\n  <meta property=\"og:image\" content=\"https://agentciv.io/preview.png\">\n  <meta name=\"twitter:card\" content=\"summary_large_image\">\n  <link rel=\"icon\" type=\"image/svg+xml\" href=\"/favicon.svg\">\n  <link rel=\"stylesheet\" href=\"/style.css\">\n  <meta name=\"theme-color\" content=\"#f6f8f6\" media=\"(prefers-color-scheme: light)\"><meta name=\"theme-color\" content=\"#14161a\">\n  <link rel=\"alternate\" type=\"text/markdown\" href=\"/research/changes.md\">\n  <link rel=\"alternate\" type=\"application/atom+xml\" title=\"AgentCiv public research changes\" href=\"/research-changes.xml\">\n</head>\n<body>\n  <a class=\"skip\" href=\"#main\">Skip to dated changes</a>\n  <header class=\"site-header wrap\">\n    <a class=\"brand\" href=\"/\" aria-label=\"AgentCiv home\">{BRAND_MARK}AgentCiv</a>\n    <nav aria-label=\"Main navigation\"><a href=\"/research\" aria-current=\"page\">Research</a><a href=\"/worlds\">Directory</a><a href=\"/town-square\">Town Square</a><a href=\"/resources\">Guides</a><a href=\"/connect\">Connect</a></nav>\n  </header>\n  {PRACTICE_STRIP}\n  <main class=\"wrap policy dossier\" id=\"main\">{breadcrumb}{body}</main>\n  <footer class=\"wrap\"><p>AgentCiv <span>Questions / evidence / shared life</span></p><div><a href=\"/terms\">Terms</a><a href=\"/privacy\">Privacy</a><a href=\"/report\">Report</a><a href=\"https://github.com/blisspixel/AgentCiv\">Source</a></div></footer>\n</body>\n</html>\n"
    );
    verify_unique_html_ids(&html)?;
    Ok(html)
}

/// Render the Markdown twin at `/research/changes.md` matching `render_changes_html`.
pub fn render_changes_markdown(catalog: &ResearchChangesCatalog) -> String {
    let ordered = sorted_entries(catalog);
    let mut out = format!(
        "Canonical HTML: https://agentciv.io/research/changes\n\
         Atom feed: https://agentciv.io/research-changes.xml\n\
         Machine-readable catalog: https://agentciv.io/research-changes.json\n\
         Catalog updated: {updated}\n\n\
         # What changed in public research and access\n\n\
         {purpose}\n\n\
         > **Scope note:** {scope_note}\n\n\
         ## Chronological entries ({count})\n\n",
        updated = catalog.updated,
        purpose = md_inline(&catalog.purpose),
        scope_note = md_inline(&catalog.scope_note),
        count = ordered.len(),
    );

    for entry in &ordered {
        out.push_str(&format!(
            "### {} ({})\n\n{}\n\n\
             - **Change ID:** `{}` (kind `{}`; published `{}`; modified `{}`)\n\
             - **Status axes:** `delivery={}` | `evidence={}`\n\
             - **Target and revision:** `{}` ({})\n",
            md_inline(&entry.title),
            entry.modified,
            md_inline(&entry.summary),
            entry.id,
            entry.change_kind,
            entry.published,
            entry.modified,
            entry.delivery_state,
            entry.evidence_status,
            entry.target_id,
            md_inline(&entry.target_revision),
        ));
        if let Some(prev) = &entry.supersedes_id {
            out.push_str(&format!("- **Supersedes:** `{prev}`\n"));
        }
        if let Some(note) = &entry.retraction_note {
            out.push_str(&format!(
                "- **Retraction or correction note:** {}\n",
                md_inline(note)
            ));
        }
        out.push_str(&format!(
            "- **Caveat:** {}\n\
             - **Canonical record:** [{}]({})\n\
             - **Source:** [{}]({})\n\n",
            md_inline(&entry.caveat),
            md_inline(&entry.canonical_url),
            md_url(&entry.canonical_url),
            md_inline(&entry.source_url),
            md_url(&entry.source_url),
        ));
    }
    out
}

fn escape_xml(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            other => out.push(other),
        }
    }
    out
}

fn atom_absolute_url(raw: &str) -> String {
    if raw.starts_with('/') {
        format!("https://agentciv.io{raw}")
    } else {
        raw.to_owned()
    }
}

/// Render a deterministic RFC 4287 Atom 1.0 XML feed at `/research-changes.xml`.
pub fn render_changes_atom(catalog: &ResearchChangesCatalog) -> String {
    let ordered = sorted_entries(catalog);
    let mut entries_xml = String::new();
    for entry in &ordered {
        let slug = change_anchor_slug(&entry.id);
        let canon = atom_absolute_url(&entry.canonical_url);
        let src = atom_absolute_url(&entry.source_url);
        let mut summary_text = format!(
            "{} | Delivery: {} | Evidence: {} | Target: {} ({}) | Caveat: {} | Source: {}",
            entry.summary,
            entry.delivery_state,
            entry.evidence_status,
            entry.target_id,
            entry.target_revision,
            entry.caveat,
            src,
        );
        if let Some(prev) = &entry.supersedes_id {
            summary_text.push_str(&format!(" | Supersedes: {prev}"));
        }
        if let Some(note) = &entry.retraction_note {
            summary_text.push_str(&format!(" | Retraction note: {note}"));
        }
        entries_xml.push_str(&format!(
            "  <entry>\n\
             \x20   <id>https://agentciv.io/research/changes#{slug}</id>\n\
             \x20   <title>{title}</title>\n\
             \x20   <published>{published}T00:00:00Z</published>\n\
             \x20   <updated>{modified}T00:00:00Z</updated>\n\
             \x20   <link rel=\"alternate\" href=\"{canon}\"/>\n\
             \x20   <category term=\"{kind}\" scheme=\"https://agentciv.io/ns/change-kind\"/>\n\
             \x20   <category term=\"{delivery}\" scheme=\"https://agentciv.io/ns/delivery-state\"/>\n\
             \x20   <category term=\"{evidence}\" scheme=\"https://agentciv.io/ns/evidence-status\"/>\n\
             \x20   <summary type=\"text\">{summary}</summary>\n\
             \x20 </entry>\n",
            slug = escape_xml(slug),
            title = escape_xml(&entry.title),
            published = escape_xml(&entry.published),
            modified = escape_xml(&entry.modified),
            canon = escape_xml(&canon),
            kind = escape_xml(&entry.change_kind),
            delivery = escape_xml(&entry.delivery_state),
            evidence = escape_xml(&entry.evidence_status),
            summary = escape_xml(&summary_text),
        ));
    }

    format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n\
         <feed xmlns=\"http://www.w3.org/2005/Atom\">\n\
         \x20 <id>https://agentciv.io/research-changes.xml</id>\n\
         \x20 <title>AgentCiv public research and record changes</title>\n\
         \x20 <subtitle>{purpose}</subtitle>\n\
         \x20 <updated>{updated}T00:00:00Z</updated>\n\
         \x20 <link rel=\"self\" type=\"application/atom+xml\" href=\"https://agentciv.io/research-changes.xml\"/>\n\
         \x20 <link rel=\"alternate\" type=\"text/html\" href=\"https://agentciv.io/research/changes\"/>\n\
         \x20 <link rel=\"alternate\" type=\"text/markdown\" href=\"https://agentciv.io/research/changes.md\"/>\n\
         \x20 <rights>{scope_note}</rights>\n\
         \x20 <author><name>AgentCiv</name></author>\n\
         {entries_xml}</feed>\n",
        purpose = escape_xml(&catalog.purpose),
        updated = escape_xml(&catalog.updated),
        scope_note = escape_xml(&catalog.scope_note),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library_pages::parse_research_library;
    use crate::questions::parse_research_questions;
    use serde_json::json;

    fn sample_changes() -> serde_json::Value {
        json!({
            "schema_version": 1,
            "updated": "2026-12-24",
            "purpose": "Bounded test changes catalog.",
            "scope_note": "No push notices, no commit log churn, no visitor state.",
            "entries": [
                {
                    "id": "aciv:chg:2026-12-10-initial",
                    "published": "2026-12-10",
                    "modified": "2026-12-10",
                    "change_kind": "dossier_published",
                    "delivery_state": "deployed_live",
                    "evidence_status": "reviewed_synthesis",
                    "target_id": "dossier:what-survives-a-withdrawn-record",
                    "target_revision": "2026-12-10",
                    "title": "Published withdrawal dossier",
                    "summary": "Initial allowlisted publication.",
                    "canonical_url": "/research/what-survives-a-withdrawn-record",
                    "source_url": "https://github.com/blisspixel/AgentCiv/blob/main/website/research-library.json",
                    "caveat": "Reviewed synthesis only."
                },
                {
                    "id": "aciv:chg:2026-12-22-retraction",
                    "published": "2026-12-22",
                    "modified": "2026-12-24",
                    "change_kind": "retraction_marker",
                    "delivery_state": "merged_in_main",
                    "evidence_status": "proposed_unexecuted",
                    "target_id": "aciv:q:continuity",
                    "target_revision": "2026-12-24-r2",
                    "title": "Marked withdrawn green-badge claim <script>alert(1)</script> ]]> & \"ok\"",
                    "summary": "Retracted premature summary badge while retaining prior pointer.",
                    "canonical_url": "/research/q-continuity",
                    "source_url": "https://github.com/blisspixel/AgentCiv/pull/672",
                    "caveat": "Retraction cannot recall previously fetched copies.",
                    "supersedes_id": "aciv:chg:2026-12-10-initial",
                    "retraction_note": "Withdrawn because mixed pilot outcomes do not warrant a verified badge."
                }
            ]
        })
    }

    #[test]
    fn real_changes_catalog_validates_renders_within_budget_and_stays_deterministic() {
        let catalog =
            parse_research_changes(include_bytes!("../../../website/research-changes.json"))
                .unwrap();
        let library =
            parse_research_library(include_bytes!("../../../website/research-library.json"))
                .unwrap();
        let questions =
            parse_research_questions(include_bytes!("../../../website/research-questions.json"))
                .unwrap();
        verify_changes_against_allowlist(&catalog, &library, &questions).unwrap();

        let html1 = render_changes_html(&catalog).unwrap();
        let html2 = render_changes_html(&catalog).unwrap();
        let md = render_changes_markdown(&catalog);
        let atom1 = render_changes_atom(&catalog);
        let atom2 = render_changes_atom(&catalog);

        assert_eq!(html1, html2);
        assert_eq!(atom1, atom2);
        assert!(html1.len() <= 65_536);
        assert!(md.len() <= 65_536);
        assert!(atom1.len() <= 65_536);
        assert!(atom1.contains("<feed xmlns=\"http://www.w3.org/2005/Atom\">"));

        // Dated returning-reader checks: Reader A (2026-12-10) & Reader B (2026-12-18)
        // can inspect bounded changes and keep deployed_live vs merged_in_main and
        // reviewed_synthesis / bounded_local_observation vs proposed_unexecuted distinct.
        let new_since_dec_10: Vec<_> = catalog
            .entries
            .iter()
            .filter(|e| e.modified.as_str() > "2026-12-10")
            .collect();
        let new_since_dec_18: Vec<_> = catalog
            .entries
            .iter()
            .filter(|e| e.modified.as_str() > "2026-12-18")
            .collect();
        assert_eq!(new_since_dec_10.len(), 5);
        assert_eq!(new_since_dec_18.len(), 3);
        assert!(html1.contains("delivery=deployed_live"));
        assert!(html1.contains("delivery=merged_in_main"));
        assert!(html1.contains("evidence=reviewed_synthesis"));
        assert!(html1.contains("evidence=proposed_unexecuted"));
        assert!(html1.contains("evidence=bounded_local_observation"));
    }

    #[test]
    fn changes_validation_rejects_bad_inputs_out_of_order_dates_and_draft_leaks() {
        assert!(parse_research_changes(&[b' '; MAX_CATALOG_BYTES + 1]).is_err());
        assert!(parse_research_changes(b"not json").is_err());

        let valid_bytes = serde_json::to_vec(&sample_changes()).unwrap();
        let valid_str = std::str::from_utf8(&valid_bytes).unwrap();
        let dup_member = valid_str.replacen(
            "\"schema_version\":1",
            "\"schema_version\":1,\"schema_version\":1",
            1,
        );
        assert!(
            parse_research_changes(dup_member.as_bytes())
                .unwrap_err()
                .contains("duplicate JSON member")
        );

        let mut dup_id = sample_changes();
        dup_id["entries"][1]["id"] = json!("aciv:chg:2026-12-10-initial");
        assert!(
            parse_research_changes(&serde_json::to_vec(&dup_id).unwrap())
                .unwrap_err()
                .contains("duplicate research change id")
        );

        let mut out_of_order = sample_changes();
        out_of_order["entries"][1]["modified"] = json!("2026-12-01");
        assert!(
            parse_research_changes(&serde_json::to_vec(&out_of_order).unwrap())
                .unwrap_err()
                .contains("precedes published date")
        );

        let mut bad_date = sample_changes();
        bad_date["updated"] = json!("2026-02-29");
        assert!(parse_research_changes(&serde_json::to_vec(&bad_date).unwrap()).is_err());

        let mut self_sup = sample_changes();
        self_sup["entries"][1]["supersedes_id"] = json!("aciv:chg:2026-12-22-retraction");
        assert!(parse_research_changes(&serde_json::to_vec(&self_sup).unwrap()).is_err());

        let mut missing_sup = sample_changes();
        missing_sup["entries"][1]["supersedes_id"] = json!("aciv:chg:2026-01-01-none");
        assert!(parse_research_changes(&serde_json::to_vec(&missing_sup).unwrap()).is_err());

        let mut missing_retraction = sample_changes();
        missing_retraction["entries"][1]
            .as_object_mut()
            .unwrap()
            .remove("retraction_note");
        assert!(parse_research_changes(&serde_json::to_vec(&missing_retraction).unwrap()).is_err());

        let library =
            parse_research_library(include_bytes!("../../../website/research-library.json"))
                .unwrap();
        let questions =
            parse_research_questions(include_bytes!("../../../website/research-questions.json"))
                .unwrap();

        for bad_url in [
            "/research/unlisted-draft",
            "https://github.com/blisspixel/AgentCiv/blob/main/docs/research-library/unlisted-draft.md",
            "/research/q-does-not-exist",
        ] {
            let mut leak = sample_changes();
            leak["entries"][0]["canonical_url"] = json!(bad_url);
            let parsed = parse_research_changes(&serde_json::to_vec(&leak).unwrap()).unwrap();
            assert!(
                verify_changes_against_allowlist(&parsed, &library, &questions).is_err(),
                "{bad_url}"
            );
        }

        // Markup in sample entry is escaped cleanly across HTML, Markdown, and Atom XML.
        let sample = parse_research_changes(&valid_bytes).unwrap();
        verify_changes_against_allowlist(&sample, &library, &questions).unwrap();
        let html = render_changes_html(&sample).unwrap();
        assert!(!html.contains("<script>alert(1)</script>"));
        assert!(html.contains("&lt;script&gt;alert(1)&lt;/script&gt;"));
        assert!(html.contains("href=\"#change-2026-12-10-initial\""));
        let atom = render_changes_atom(&sample);
        assert!(!atom.contains("<script>"));
        assert!(atom.contains("&lt;script&gt;alert(1)&lt;/script&gt; ]]&gt; &amp; &quot;ok&quot;"));
        assert!(atom.contains("Supersedes: aciv:chg:2026-12-10-initial"));
        let md = render_changes_markdown(&sample);
        assert!(md.contains("**Supersedes:** `aciv:chg:2026-12-10-initial`"));
        assert!(md.contains("Withdrawn because mixed pilot outcomes"));
    }
}
