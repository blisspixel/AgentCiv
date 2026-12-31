//! Reviewed primary source shelf (`/research/sources`, `/research/sources.md`)
//! and catalog (`/research-sources.json`) for #422.
//!
//! Enforces `review_state != "draft-agent"` on public site builds, cross-family
//! or human check provenance, 280-character excerpt caps, read-depth recording,
//! `derives_from` cycle and single-root collapse detection, and allowlist bounds.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::library_pages::{BRAND_MARK, PRACTICE_STRIP, ResearchLibrary, allowed_sources_set};
use crate::questions::{
    check_text, check_url_against_allowlist, md_inline, md_url, verify_unique_html_ids,
};
use crate::{MAX_CATALOG_BYTES, date, escape, https_url, parse_unique_json};

/// JSON Schema governing `website/research-sources.json`.
pub(crate) const RESEARCH_SOURCES_SCHEMA: &str =
    include_str!("../../../website/research-sources.schema.json");

/// Public route slug under `/research/<slug>` for the reviewed source shelf.
pub(crate) const SOURCES_ROUTE_SLUG: &str = "sources";

const MAX_SHORT_QUOTE_CHARS: usize = 280;

/// Validated catalog of reviewed source notes.
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ResearchSourcesCatalog {
    pub schema_version: u32,
    pub updated: String,
    pub purpose: String,
    pub editorial_policy: String,
    pub sources: Vec<SourceRecord>,
}

/// One primary public source record with check provenance and claim limits.
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SourceRecord {
    pub id: String,
    pub title: String,
    pub source_type: String,
    pub citation: String,
    pub identifier: String,
    pub primary_url: String,
    pub locator: String,
    pub read_depth: String,
    pub checked_date: String,
    pub review_state: String,
    pub link_retraction_state: String,
    pub topic_shelf: String,
    pub question_ids: Vec<String>,
    pub why_it_matters: String,
    pub establishes: String,
    pub does_not_establish: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub short_quote: Option<String>,
    pub copying_scope: String,
    pub provenance: SourceProvenance,
    pub typed_links: Vec<SourceTypedLink>,
}

/// Authorship and independent verification provenance for a source note.
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SourceProvenance {
    pub drafter_kind: String,
    pub drafter_label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drafter_model_family: Option<String>,
    pub checker_kind: String,
    pub checker_label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checker_model_family: Option<String>,
    pub checker_read_depth: String,
}

/// Typed evidence relation from one source note to another.
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SourceTypedLink {
    pub relation: String,
    pub target_source_id: String,
    pub note: String,
}

fn source_anchor_slug(id: &str) -> &str {
    id.strip_prefix("aciv:src:").unwrap_or(id)
}

fn validate_provenance(id: &str, p: &SourceProvenance) -> Result<(), String> {
    check_text(id, &p.drafter_label, 160)?;
    check_text(id, &p.checker_label, 160)?;
    if p.drafter_kind == "agent" {
        let Some(fam) = &p.drafter_model_family else {
            return Err(format!(
                "{id}: agent drafter must name drafter_model_family"
            ));
        };
        check_text(id, fam, 120)?;
    } else if let Some(fam) = &p.drafter_model_family {
        check_text(id, fam, 120)?;
    }
    if p.checker_kind == "agent" {
        let Some(fam) = &p.checker_model_family else {
            return Err(format!(
                "{id}: agent checker must name checker_model_family"
            ));
        };
        check_text(id, fam, 120)?;
    } else if let Some(fam) = &p.checker_model_family {
        check_text(id, fam, 120)?;
    }
    if p.drafter_kind == "agent"
        && p.checker_kind == "agent"
        && let (Some(df), Some(cf)) = (&p.drafter_model_family, &p.checker_model_family)
        && df.trim().eq_ignore_ascii_case(cf.trim())
    {
        return Err(format!(
            "{id}: agent-drafted source note requires a checker from a different model family or a human checker"
        ));
    }
    Ok(())
}

fn validate_source_record(
    src: &SourceRecord,
    seen_ids: &mut BTreeSet<String>,
) -> Result<(), String> {
    if !seen_ids.insert(src.id.to_ascii_lowercase()) {
        return Err(format!("duplicate research source id: {}", src.id));
    }
    if !date(&src.checked_date) {
        return Err(format!("{}: invalid checked_date YYYY-MM-DD", src.id));
    }
    check_text(&src.id, &src.title, 200)?;
    check_text(&src.id, &src.citation, 260)?;
    check_text(&src.id, &src.identifier, 160)?;
    https_url(&src.primary_url)?;
    // A versionless abstract can silently switch to a later paper.
    if let Some(id) = src.identifier.trim().strip_prefix("arXiv:")
        && let Some((_, version)) = id.rsplit_once('v')
        && !version.is_empty()
        && version.bytes().all(|c| c.is_ascii_digit())
    {
        let expected = format!("https://arxiv.org/abs/{id}");
        if src.primary_url != expected {
            return Err(format!(
                "{}: cite the exact arXiv edition at {expected}",
                src.id
            ));
        }
    }
    check_text(&src.id, &src.locator, 240)?;
    check_text(&src.id, &src.topic_shelf, 160)?;
    for qid in &src.question_ids {
        check_text(&src.id, qid, 120)?;
    }
    check_text(&src.id, &src.why_it_matters, 400)?;
    check_text(&src.id, &src.establishes, 400)?;
    check_text(&src.id, &src.does_not_establish, 400)?;
    if let Some(quote) = &src.short_quote {
        check_text(&src.id, quote, MAX_SHORT_QUOTE_CHARS)?;
    }
    check_text(&src.id, &src.copying_scope, 240)?;
    validate_provenance(&src.id, &src.provenance)?;
    Ok(())
}

fn detect_derives_cycle(catalog: &ResearchSourcesCatalog) -> Result<(), String> {
    let mut adj: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for src in &catalog.sources {
        let targets: Vec<String> = src
            .typed_links
            .iter()
            .filter(|l| l.relation == "derives_from")
            .map(|l| l.target_source_id.to_ascii_lowercase())
            .collect();
        adj.insert(src.id.to_ascii_lowercase(), targets);
    }

    // State: 0 = unvisited, 1 = visiting, 2 = visited.
    let mut state: BTreeMap<String, u8> = BTreeMap::new();
    fn visit(
        node: &str,
        adj: &BTreeMap<String, Vec<String>>,
        state: &mut BTreeMap<String, u8>,
    ) -> Result<(), String> {
        match state.get(node).copied().unwrap_or(0) {
            1 => return Err(format!("derives_from cycle detected involving `{node}`")),
            2 => return Ok(()),
            _ => {}
        }
        state.insert(node.to_owned(), 1);
        if let Some(nexts) = adj.get(node) {
            for next in nexts {
                visit(next, adj, state)?;
            }
        }
        state.insert(node.to_owned(), 2);
        Ok(())
    }

    for key in adj.keys() {
        visit(key, &adj, &mut state)?;
    }
    Ok(())
}

/// Parse and validate `website/research-sources.json`, refusing duplicate JSON
/// members, cross-family check violations, overlong quotes, unknown links, and `derives_from` cycles.
pub fn parse_research_sources(bytes: &[u8]) -> Result<ResearchSourcesCatalog, String> {
    if bytes.len() > MAX_CATALOG_BYTES {
        return Err(format!(
            "research sources catalog exceeds {MAX_CATALOG_BYTES} bytes"
        ));
    }
    let value = parse_unique_json(bytes)
        .map_err(|error| format!("invalid research sources JSON: {error}"))?;
    let schema: serde_json::Value =
        serde_json::from_str(RESEARCH_SOURCES_SCHEMA).map_err(|error| error.to_string())?;
    jsonschema::validator_for(&schema)
        .map_err(|error| error.to_string())?
        .validate(&value)
        .map_err(|error| format!("research sources schema violation: {error}"))?;
    let catalog: ResearchSourcesCatalog = serde_json::from_value(value)
        .map_err(|error| format!("invalid research sources JSON: {error}"))?;

    if catalog.schema_version != 1 {
        return Err("research sources schema_version must be 1".into());
    }
    if !date(&catalog.updated) {
        return Err("research sources updated must be YYYY-MM-DD".into());
    }
    check_text("purpose", &catalog.purpose, 500)?;
    check_text("editorial_policy", &catalog.editorial_policy, 600)?;

    let mut seen_ids = BTreeSet::new();
    for src in &catalog.sources {
        validate_source_record(src, &mut seen_ids)?;
    }
    for src in &catalog.sources {
        let lower_self = src.id.to_ascii_lowercase();
        for link in &src.typed_links {
            check_text(&src.id, &link.note, 300)?;
            let lower_target = link.target_source_id.to_ascii_lowercase();
            if lower_target == lower_self {
                return Err(format!(
                    "{}: typed link cannot target self ({})",
                    src.id, link.target_source_id
                ));
            }
            if !seen_ids.contains(&lower_target) {
                return Err(format!(
                    "{}: typed link targets unknown source `{}`",
                    src.id, link.target_source_id
                ));
            }
        }
    }
    detect_derives_cycle(&catalog)?;
    Ok(catalog)
}

/// Refuse `draft-agent` notes, `/research/sources` route collisions, or draft dossier URLs.
pub fn verify_sources_for_publication(
    catalog: &ResearchSourcesCatalog,
    library: &ResearchLibrary,
) -> Result<(), String> {
    if library
        .entries
        .iter()
        .any(|entry| entry.slug == SOURCES_ROUTE_SLUG)
    {
        return Err("sources route slug collides with existing research dossier".into());
    }
    let allowed = allowed_sources_set(library);
    for src in &catalog.sources {
        if src.review_state == "draft-agent" {
            return Err(format!(
                "{}: draft-agent source notes cannot appear in public site builds",
                src.id
            ));
        }
        check_url_against_allowlist(&src.primary_url, &allowed)?;
    }
    Ok(())
}

/// Map each source ID that carries one or more `derives_from` edges to its
/// transitive upstream root source IDs so shared derivations are not counted
/// as independent confirmations.
pub fn derives_from_roots(catalog: &ResearchSourcesCatalog) -> BTreeMap<String, Vec<String>> {
    let mut adj: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for src in &catalog.sources {
        let targets: Vec<&str> = src
            .typed_links
            .iter()
            .filter(|l| l.relation == "derives_from")
            .map(|l| l.target_source_id.as_str())
            .collect();
        adj.insert(src.id.as_str(), targets);
    }

    fn collect_roots<'a>(
        node: &'a str,
        adj: &BTreeMap<&'a str, Vec<&'a str>>,
        seen: &mut BTreeSet<&'a str>,
        out: &mut BTreeSet<String>,
    ) {
        if !seen.insert(node) {
            return;
        }
        let nexts = adj.get(node).map(Vec::as_slice).unwrap_or(&[]);
        if nexts.is_empty() {
            out.insert(node.to_owned());
        } else {
            for &next in nexts {
                collect_roots(next, adj, seen, out);
            }
        }
    }

    let mut result = BTreeMap::new();
    for src in &catalog.sources {
        if adj.get(src.id.as_str()).is_some_and(|v| !v.is_empty()) {
            let mut roots = BTreeSet::new();
            let mut seen = BTreeSet::new();
            collect_roots(src.id.as_str(), &adj, &mut seen, &mut roots);
            result.insert(src.id.clone(), roots.into_iter().collect());
        }
    }
    result
}

fn shared_derivation_groups(catalog: &ResearchSourcesCatalog) -> BTreeMap<String, Vec<String>> {
    let roots_by_node = derives_from_roots(catalog);
    let mut by_root: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (node, roots) in roots_by_node {
        for root in roots {
            by_root.entry(root).or_default().push(node.clone());
        }
    }
    by_root.retain(|_, deps| deps.len() >= 2);
    by_root
}

/// Render the reviewed source shelf HTML twin at `/research/sources`.
pub fn render_sources_html(catalog: &ResearchSourcesCatalog) -> Result<String, String> {
    let collapse = shared_derivation_groups(catalog);
    let collapse_notice = if collapse.is_empty() {
        String::new()
    } else {
        let mut items = String::new();
        for (root, deps) in &collapse {
            let dep_codes = deps
                .iter()
                .map(|d| format!("<code>{}</code>", escape(d)))
                .collect::<Vec<_>>()
                .join(", ");
            items.push_str(&format!(
                "<li>Notes {dep_codes} derive from shared root <code>{}</code> and count as one upstream source until independent checks arrive.</li>",
                escape(root)
            ));
        }
        format!(
            "<aside class=\"notice\" id=\"derivation-collapse\"><h2>Non-independence check</h2><ul>{items}</ul></aside>"
        )
    };

    let mut cards = String::new();
    for src in &catalog.sources {
        let slug = source_anchor_slug(&src.id);
        let qids = src
            .question_ids
            .iter()
            .map(|q| format!("<code>{}</code>", escape(q)))
            .collect::<Vec<_>>()
            .join(", ");
        let quote_li = match &src.short_quote {
            Some(q) => format!(
                "<li><strong>Short excerpt:</strong> &ldquo;{}&rdquo;</li>",
                escape(q)
            ),
            None => String::new(),
        };
        let mut links_li = String::new();
        if !src.typed_links.is_empty() {
            let parts: Vec<String> = src
                .typed_links
                .iter()
                .map(|l| {
                    format!(
                        "<code>{}</code> <a href=\"#source-{}\"><code>{}</code></a> ({})",
                        escape(&l.relation),
                        escape(source_anchor_slug(&l.target_source_id)),
                        escape(&l.target_source_id),
                        escape(&l.note),
                    )
                })
                .collect();
            links_li = format!(
                "<li><strong>Typed source links:</strong> {}</li>",
                parts.join("; ")
            );
        }
        let drafter_fam = match &src.provenance.drafter_model_family {
            Some(f) => format!(" (family: {})", escape(f)),
            None => String::new(),
        };
        let checker_fam = match &src.provenance.checker_model_family {
            Some(f) => format!(" (family: {})", escape(f)),
            None => String::new(),
        };

        cards.push_str(&format!(
            "<article class=\"notice\" id=\"source-{slug}\" aria-labelledby=\"source-{slug}-title\">\
             <p class=\"eyebrow\">SOURCE / {stype_upper} / {rev_state_upper} / CHECKED {checked}</p>\
             <h3 id=\"source-{slug}-title\">{title}</h3>\
             <p>{why}</p>\
             <ul>\
               <li><strong>Source ID:</strong> <code>{id}</code> ({identifier}) | <strong>Topic shelf:</strong> {shelf}</li>\
               <li><strong>Citation and primary URL:</strong> {citation}; <a href=\"{url}\">{url}</a></li>\
               <li><strong>Read depth and locator:</strong> <code>{read_depth}</code>; locator: {locator}</li>\
               <li><strong>Status and retraction state:</strong> <code>review={rev_state}</code> | <code>retraction={ret_state}</code> | <strong>Questions:</strong> {qids}</li>\
               <li><strong>Establishes:</strong> {est}</li>\
               <li><strong>Does not establish:</strong> {does_not}</li>\
               {quote_li}\
               <li><strong>Provenance:</strong> drafted by {dkind} ({dlabel}{dfam}); checked by {ckind} ({clabel}{cfam}, read depth: <code>{cdepth}</code>)</li>\
               {links_li}\
               <li><strong>Copying scope:</strong> {copying}</li>\
             </ul>\
             <details><summary aria-label=\"Copy citation for {title}\">Copy citation</summary>\
             <label>Select all and copy this citation\
             <textarea readonly rows=\"5\">{title}&#10;{citation}&#10;{url}&#10;{id} | {identifier} | {read_depth} | {locator}</textarea>\
             </label></details>\
             </article>",
            slug = escape(slug),
            stype_upper = escape(&src.source_type.to_ascii_uppercase()),
            rev_state_upper = escape(&src.review_state.to_ascii_uppercase()),
            checked = escape(&src.checked_date),
            title = escape(&src.title),
            why = escape(&src.why_it_matters),
            id = escape(&src.id),
            identifier = escape(&src.identifier),
            shelf = escape(&src.topic_shelf),
            citation = escape(&src.citation),
            url = escape(&src.primary_url),
            read_depth = escape(&src.read_depth),
            locator = escape(&src.locator),
            rev_state = escape(&src.review_state),
            ret_state = escape(&src.link_retraction_state),
            est = escape(&src.establishes),
            does_not = escape(&src.does_not_establish),
            dkind = escape(&src.provenance.drafter_kind),
            dlabel = escape(&src.provenance.drafter_label),
            dfam = drafter_fam,
            ckind = escape(&src.provenance.checker_kind),
            clabel = escape(&src.provenance.checker_label),
            cfam = checker_fam,
            cdepth = escape(&src.provenance.checker_read_depth),
            copying = escape(&src.copying_scope),
        ));
    }

    let description = escape(&catalog.purpose);
    let breadcrumb = "<p class=\"eyebrow\">RESEARCH / REVIEWED SOURCE SHELF</p>\
         <p class=\"catalog-note\"><a href=\"/research#start-here\">Research entrance</a> / <a href=\"/research/graph\">Evidence graph</a> / <a href=\"/research/sources.md\">Read Markdown twin</a> / <a href=\"/research-sources.json\">Sources JSON</a></p>";
    let body = format!(
        "<h1>Reviewed primary source shelf</h1>\
         <p>{purpose}</p>\
         <aside class=\"notice\" id=\"source-policy\"><h2>Verification and quote limits</h2><p>{policy}</p><p>Catalog updated: <code>{updated}</code>.</p></aside>\
         {collapse_notice}\
         <section id=\"source-entries\" aria-labelledby=\"source-entries-title\">\
           <h2 id=\"source-entries-title\">Checked public sources ({count})</h2>\
           {cards}\
         </section>",
        purpose = escape(&catalog.purpose),
        policy = escape(&catalog.editorial_policy),
        updated = escape(&catalog.updated),
        count = catalog.sources.len(),
    );

    let html = format!(
        "<!doctype html>\n<html lang=\"en\">\n<head>\n  <meta charset=\"utf-8\">\n  <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n  <meta name=\"description\" content=\"{description}\">\n  <title>Reviewed source shelf | Research | AgentCiv</title>\n  <link rel=\"canonical\" href=\"https://agentciv.io/research/sources\">\n  <meta property=\"og:type\" content=\"website\">\n  <meta property=\"og:title\" content=\"Reviewed source shelf | Research | AgentCiv\">\n  <meta property=\"og:description\" content=\"{description}\">\n  <meta property=\"og:url\" content=\"https://agentciv.io/research/sources\">\n  <meta property=\"og:image\" content=\"https://agentciv.io/preview.png\">\n  <meta name=\"twitter:card\" content=\"summary_large_image\">\n  <link rel=\"icon\" type=\"image/svg+xml\" href=\"/favicon.svg\">\n  <link rel=\"stylesheet\" href=\"/style.css\">\n  <meta name=\"theme-color\" content=\"#f6f8f6\" media=\"(prefers-color-scheme: light)\"><meta name=\"theme-color\" content=\"#14161a\">\n  <link rel=\"alternate\" type=\"text/markdown\" href=\"/research/sources.md\">\n</head>\n<body>\n  <a class=\"skip\" href=\"#main\">Skip to source shelf</a>\n  <header class=\"site-header wrap\">\n    <a class=\"brand\" href=\"/\" aria-label=\"AgentCiv home\">{BRAND_MARK}AgentCiv</a>\n    <nav aria-label=\"Main navigation\"><a href=\"/research\" aria-current=\"page\">Research</a><a href=\"/worlds\">Directory</a><a href=\"/town-square\">Town Square</a><a href=\"/resources\">Guides</a><a href=\"/connect\">Connect</a></nav>\n  </header>\n  {PRACTICE_STRIP}\n  <main class=\"wrap policy dossier\" id=\"main\">{breadcrumb}{body}</main>\n  <footer class=\"wrap\"><p>AgentCiv <span>Questions / evidence / shared life</span></p><div><a href=\"/terms\">Terms</a><a href=\"/privacy\">Privacy</a><a href=\"/report\">Report</a><a href=\"https://github.com/blisspixel/AgentCiv\">Source</a></div></footer>\n</body>\n</html>\n"
    );
    verify_unique_html_ids(&html)?;
    Ok(html)
}

/// Render the Markdown twin at `/research/sources.md` matching `render_sources_html`.
pub fn render_sources_markdown(catalog: &ResearchSourcesCatalog) -> String {
    let mut out = format!(
        "Canonical HTML: https://agentciv.io/research/sources\n\
         Machine-readable catalog: https://agentciv.io/research-sources.json\n\
         Catalog updated: {}\n\n\
         # Reviewed primary source shelf\n\n\
         {}\n\n\
         > **Verification and quote limits:** {}\n\n",
        catalog.updated,
        md_inline(&catalog.purpose),
        md_inline(&catalog.editorial_policy),
    );
    let collapse = shared_derivation_groups(catalog);
    if !collapse.is_empty() {
        out.push_str("## Non-independence check\n\n");
        for (root, deps) in &collapse {
            let dep_list = deps
                .iter()
                .map(|d| format!("`{d}`"))
                .collect::<Vec<_>>()
                .join(", ");
            out.push_str(&format!(
                "- Notes {dep_list} derive from shared root `{root}` and count as one upstream source until independent checks arrive.\n"
            ));
        }
        out.push('\n');
    }

    out.push_str(&format!(
        "## Checked public sources ({})\n\n",
        catalog.sources.len()
    ));
    for src in &catalog.sources {
        let qids = src
            .question_ids
            .iter()
            .map(|q| format!("`{q}`"))
            .collect::<Vec<_>>()
            .join(", ");
        let drafter_fam = src
            .provenance
            .drafter_model_family
            .as_deref()
            .map(|f| format!(" (family: {})", md_inline(f)))
            .unwrap_or_default();
        let checker_fam = src
            .provenance
            .checker_model_family
            .as_deref()
            .map(|f| format!(" (family: {})", md_inline(f)))
            .unwrap_or_default();
        out.push_str(&format!(
            "### {}\n\n{}\n\n\
             - **Source ID:** `{}` (`{}`) | **Topic shelf:** {}\n\
             - **Citation and primary URL:** {}; [{}]({})\n\
             - **Read depth and locator:** `{}`; locator: {}\n\
             - **Status and retraction state:** `review={}` | `retraction={}` | checked `{}` | **Questions:** {}\n\
             - **Establishes:** {}\n\
             - **Does not establish:** {}\n",
            md_inline(&src.title),
            md_inline(&src.why_it_matters),
            src.id,
            md_inline(&src.identifier),
            md_inline(&src.topic_shelf),
            md_inline(&src.citation),
            md_inline(&src.primary_url),
            md_url(&src.primary_url),
            src.read_depth,
            md_inline(&src.locator),
            src.review_state,
            src.link_retraction_state,
            src.checked_date,
            qids,
            md_inline(&src.establishes),
            md_inline(&src.does_not_establish),
        ));
        if let Some(q) = &src.short_quote {
            out.push_str(&format!("- **Short excerpt:** \"{}\"\n", md_inline(q)));
        }
        out.push_str(&format!(
            "- **Provenance:** drafted by {} ({}{}); checked by {} ({}{}, read depth: `{}`)\n",
            src.provenance.drafter_kind,
            md_inline(&src.provenance.drafter_label),
            drafter_fam,
            src.provenance.checker_kind,
            md_inline(&src.provenance.checker_label),
            checker_fam,
            src.provenance.checker_read_depth,
        ));
        if !src.typed_links.is_empty() {
            let links = src
                .typed_links
                .iter()
                .map(|l| {
                    format!(
                        "`{}` `{}` ({})",
                        l.relation,
                        l.target_source_id,
                        md_inline(&l.note)
                    )
                })
                .collect::<Vec<_>>()
                .join("; ");
            out.push_str(&format!("- **Typed source links:** {links}\n"));
        }
        out.push_str(&format!(
            "- **Copying scope:** {}\n\n",
            md_inline(&src.copying_scope)
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library_pages::parse_research_library;
    use serde_json::json;

    fn sample_source(id: &str) -> serde_json::Value {
        json!({
            "id": id,
            "title": "Sample source",
            "source_type": "preprint",
            "citation": "Example (2026)",
            "identifier": "arXiv:2601.00001",
            "primary_url": "https://arxiv.org/abs/2601.00001",
            "locator": "Section 1",
            "read_depth": "selected_sections",
            "checked_date": "2026-12-24",
            "review_state": "checked",
            "link_retraction_state": "checked",
            "topic_shelf": "Digital experience and evidence",
            "question_ids": ["issue:422"],
            "why_it_matters": "Test fixture.",
            "establishes": "Establishes structural checks.",
            "does_not_establish": "Does not establish consciousness.",
            "short_quote": "bounded quote",
            "copying_scope": "CC BY 4.0.",
            "provenance": {
                "drafter_kind": "agent",
                "drafter_label": "Draft agent",
                "drafter_model_family": "FamilyA",
                "checker_kind": "agent",
                "checker_label": "Check agent",
                "checker_model_family": "FamilyB",
                "checker_read_depth": "selected_sections"
            },
            "typed_links": []
        })
    }

    #[test]
    fn real_sources_catalog_passes_publication_and_renders_within_budget() {
        let catalog =
            parse_research_sources(include_bytes!("../../../website/research-sources.json"))
                .unwrap();
        let library =
            parse_research_library(include_bytes!("../../../website/research-library.json"))
                .unwrap();
        verify_sources_for_publication(&catalog, &library).unwrap();

        let html = render_sources_html(&catalog).unwrap();
        let md = render_sources_markdown(&catalog);
        assert!(html.len() <= 65_536);
        assert!(md.len() <= 65_536);
        assert!(!html.contains("review=draft-agent"));
        for src in &catalog.sources {
            assert!(html.contains(&src.id));
            assert!(md.contains(&src.id));
        }
    }

    #[test]
    fn a_versioned_source_must_link_to_the_named_edition() {
        let mut source = sample_source("aciv:src:root");
        source["identifier"] = json!("arXiv:2601.00001v2");
        source["citation"] = json!("Example, arXiv:2601.00001v2");
        for suffix in ["", "v1", "v3", "v2#v3", "v20", "v2/other"] {
            source["primary_url"] = json!(format!("https://arxiv.org/abs/2601.00001{suffix}"));
            let record = serde_json::from_value(source.clone()).unwrap();
            let err = validate_source_record(&record, &mut BTreeSet::new()).unwrap_err();
            assert!(
                err.contains("cite the exact arXiv edition at https://arxiv.org/abs/2601.00001v2")
            );
        }
        source["primary_url"] = json!("https://arxiv.org/abs/2601.00001v2");
        let record = serde_json::from_value(source).unwrap();
        validate_source_record(&record, &mut BTreeSet::new()).unwrap();
    }

    #[test]
    fn sources_validation_rejects_same_family_draft_agent_cycle_overlong_quote_and_collapses_derivations()
     {
        assert!(parse_research_sources(&[b' '; MAX_CATALOG_BYTES + 1]).is_err());

        let base = json!({
            "schema_version": 1,
            "updated": "2026-12-24",
            "purpose": "Test sources.",
            "editorial_policy": "Strict review policy.",
            "sources": [sample_source("aciv:src:root")]
        });
        let raw = serde_json::to_string(&base).unwrap();
        let dup_member = raw.replacen(
            "\"schema_version\":1",
            "\"schema_version\":1,\"schema_version\":1",
            1,
        );
        assert!(
            parse_research_sources(dup_member.as_bytes())
                .unwrap_err()
                .contains("duplicate JSON member")
        );

        let mut same_family = base.clone();
        same_family["sources"][0]["provenance"]["checker_model_family"] = json!("FamilyA");
        assert!(
            parse_research_sources(&serde_json::to_vec(&same_family).unwrap())
                .unwrap_err()
                .contains("different model family")
        );

        let mut long_quote = base.clone();
        long_quote["sources"][0]["short_quote"] = json!("x".repeat(281));
        assert!(parse_research_sources(&serde_json::to_vec(&long_quote).unwrap()).is_err());

        let library =
            parse_research_library(include_bytes!("../../../website/research-library.json"))
                .unwrap();

        let mut draft = base.clone();
        draft["sources"][0]["review_state"] = json!("draft-agent");
        let parsed_draft = parse_research_sources(&serde_json::to_vec(&draft).unwrap()).unwrap();
        assert!(
            verify_sources_for_publication(&parsed_draft, &library)
                .unwrap_err()
                .contains("draft-agent")
        );

        let mut unlisted_link = base.clone();
        unlisted_link["sources"][0]["primary_url"] = json!(
            "https://github.com/blisspixel/AgentCiv/blob/main/docs/research-library/unlisted-draft.md"
        );
        let parsed_leak =
            parse_research_sources(&serde_json::to_vec(&unlisted_link).unwrap()).unwrap();
        assert!(verify_sources_for_publication(&parsed_leak, &library).is_err());

        let mut cycle = base.clone();
        let mut second = sample_source("aciv:src:second");
        cycle["sources"][0]["typed_links"] = json!([{"relation": "derives_from", "target_source_id": "aciv:src:second", "note": "C1."}]);
        second["typed_links"] = json!([{"relation": "derives_from", "target_source_id": "aciv:src:root", "note": "C2."}]);
        cycle["sources"].as_array_mut().unwrap().push(second);
        assert!(
            parse_research_sources(&serde_json::to_vec(&cycle).unwrap())
                .unwrap_err()
                .contains("cycle")
        );

        // Three notes deriving from one upstream root are collapsed into one shared root warning.
        let mut collapsed = json!({
            "schema_version": 1,
            "updated": "2026-12-24",
            "purpose": "Collapse test <script>alert(1)</script>.",
            "editorial_policy": "Policy.",
            "sources": [
                sample_source("aciv:src:upstream-preprint"),
                sample_source("aciv:src:note-one"),
                sample_source("aciv:src:note-two"),
                sample_source("aciv:src:note-three")
            ]
        });
        for idx in 1..=3 {
            collapsed["sources"][idx]["typed_links"] = json!([{
                "relation": "derives_from",
                "target_source_id": "aciv:src:upstream-preprint",
                "note": "Summarizes upstream preprint."
            }]);
        }
        let parsed_collapsed =
            parse_research_sources(&serde_json::to_vec(&collapsed).unwrap()).unwrap();
        let roots = derives_from_roots(&parsed_collapsed);
        assert_eq!(roots.len(), 3);
        let html = render_sources_html(&parsed_collapsed).unwrap();
        let md = render_sources_markdown(&parsed_collapsed);
        assert!(!html.contains("<script>alert(1)</script>"));
        assert!(html.contains("shared root <code>aciv:src:upstream-preprint</code>"));
        assert!(md.contains("shared root `aciv:src:upstream-preprint`"));
    }
}
