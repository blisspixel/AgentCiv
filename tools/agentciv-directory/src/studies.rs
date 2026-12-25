//! Source-pinned local study register (`/research/studies`, `/research/studies.md`)
//! and catalog (`/research-studies.json`) for #612.
//!
//! Keeps non-pooled comparison units, authorization state, execution state,
//! and seven-disclosure welfare gates explicit across offline CPU audits,
//! retained loopback pilots, and open proposals.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::library_pages::{BRAND_MARK, PRACTICE_STRIP, ResearchLibrary, allowed_sources_set};
use crate::questions::{
    ResearchQuestionsCatalog, check_research_site_url, check_text, md_inline, md_url,
    question_route_slug, validate_record_url, verify_unique_html_ids,
};
use crate::{MAX_CATALOG_BYTES, date, escape, https_url, parse_unique_json};

/// JSON Schema governing `website/research-studies.json`.
pub(crate) const RESEARCH_STUDIES_SCHEMA: &str =
    include_str!("../../../website/research-studies.schema.json");

/// Public route slug under `/research/<slug>` for the local study register.
pub(crate) const STUDIES_ROUTE_SLUG: &str = "studies";

/// Validated source-pinned study register catalog.
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ResearchStudiesCatalog {
    pub schema_version: u32,
    pub updated: String,
    pub purpose: String,
    pub ethics_and_limits: String,
    pub studies: Vec<StudyRecord>,
}

/// One registered offline comparison grid, local pilot, or open study proposal.
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct StudyRecord {
    pub id: String,
    pub issue_number: u64,
    pub title: String,
    pub aspiration_or_shelf: String,
    pub question_ids: Vec<String>,
    pub study_kind: String,
    pub authorization_state: String,
    pub execution_state: String,
    pub uses_model_inference: bool,
    pub disclosure_required: bool,
    pub case_count_note: String,
    pub main_comparison: String,
    pub observed_or_expected_outcome: String,
    pub remaining_uncertainty: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub record_url: Option<String>,
}

fn study_anchor_slug(id: &str) -> &str {
    id.strip_prefix("aciv:study:").unwrap_or(id)
}

fn validate_study(s: &StudyRecord, seen_ids: &mut BTreeSet<String>) -> Result<(), String> {
    if !seen_ids.insert(s.id.to_ascii_lowercase()) {
        return Err(format!("duplicate research study id: {}", s.id));
    }
    check_text(&s.id, &s.title, 180)?;
    check_text(&s.id, &s.aspiration_or_shelf, 160)?;
    for qid in &s.question_ids {
        check_text(&s.id, qid, 120)?;
    }
    check_text(&s.id, &s.case_count_note, 200)?;
    check_text(&s.id, &s.main_comparison, 360)?;
    check_text(&s.id, &s.observed_or_expected_outcome, 500)?;
    check_text(&s.id, &s.remaining_uncertainty, 400)?;
    if let Some(code_url) = &s.code_url {
        https_url(code_url)?;
    }
    if let Some(record_url) = &s.record_url {
        validate_record_url(record_url)?;
    }
    if s.uses_model_inference && !s.disclosure_required {
        return Err(format!(
            "{}: any study proposing or running model inference must set disclosure_required=true",
            s.id
        ));
    }
    if s.authorization_state == "unauthorized_proposal"
        && s.execution_state == "observed_local_pilot"
    {
        return Err(format!(
            "{}: unauthorized_proposal cannot carry execution_state=observed_local_pilot",
            s.id
        ));
    }
    Ok(())
}

/// Parse and validate `website/research-studies.json`, enforcing unique IDs,
/// ethical disclosure invariants on model inference, and authorization consistency.
pub fn parse_research_studies(bytes: &[u8]) -> Result<ResearchStudiesCatalog, String> {
    if bytes.len() > MAX_CATALOG_BYTES {
        return Err(format!(
            "research studies catalog exceeds {MAX_CATALOG_BYTES} bytes"
        ));
    }
    let value = parse_unique_json(bytes)
        .map_err(|error| format!("invalid research studies JSON: {error}"))?;
    let schema: serde_json::Value =
        serde_json::from_str(RESEARCH_STUDIES_SCHEMA).map_err(|error| error.to_string())?;
    jsonschema::validator_for(&schema)
        .map_err(|error| error.to_string())?
        .validate(&value)
        .map_err(|error| format!("research studies schema violation: {error}"))?;
    let catalog: ResearchStudiesCatalog = serde_json::from_value(value)
        .map_err(|error| format!("invalid research studies JSON: {error}"))?;

    if catalog.schema_version != 1 {
        return Err("research studies schema_version must be 1".into());
    }
    if !date(&catalog.updated) {
        return Err("research studies updated must be YYYY-MM-DD".into());
    }
    check_text("purpose", &catalog.purpose, 500)?;
    check_text("ethics_and_limits", &catalog.ethics_and_limits, 600)?;

    let mut seen_ids = BTreeSet::new();
    for s in &catalog.studies {
        validate_study(s, &mut seen_ids)?;
    }
    Ok(catalog)
}

/// Refuse `/research/studies` route collisions and verify all URLs against
/// allowlisted published dossiers and canonical question routes.
pub fn verify_studies_against_allowlist(
    catalog: &ResearchStudiesCatalog,
    library: &ResearchLibrary,
    questions: &ResearchQuestionsCatalog,
) -> Result<(), String> {
    let allowed_sources = allowed_sources_set(library);
    let mut allowed_routes: BTreeSet<String> = questions
        .questions
        .iter()
        .map(|q| question_route_slug(&q.anchor))
        .collect();
    if library
        .entries
        .iter()
        .any(|entry| entry.slug == STUDIES_ROUTE_SLUG)
        || allowed_routes.contains(STUDIES_ROUTE_SLUG)
    {
        return Err("studies route slug collides with existing research route".into());
    }
    allowed_routes.insert(STUDIES_ROUTE_SLUG.to_owned());
    allowed_routes.insert(crate::changes::CHANGES_ROUTE_SLUG.to_owned());
    allowed_routes.insert(crate::sources::SOURCES_ROUTE_SLUG.to_owned());
    allowed_routes.insert(crate::graph::GRAPH_ROUTE_SLUG.to_owned());

    for s in &catalog.studies {
        if let Some(code_url) = &s.code_url {
            check_research_site_url(code_url, &allowed_sources, &allowed_routes)?;
        }
        if let Some(record_url) = &s.record_url {
            check_research_site_url(record_url, &allowed_sources, &allowed_routes)?;
        }
    }
    Ok(())
}

/// Render the local study register HTML page at `/research/studies`.
pub fn render_studies_html(catalog: &ResearchStudiesCatalog) -> Result<String, String> {
    let mut cards = String::new();
    for s in &catalog.studies {
        let slug = study_anchor_slug(&s.id);
        let qids = s
            .question_ids
            .iter()
            .map(|q| format!("<code>{}</code>", escape(q)))
            .collect::<Vec<_>>()
            .join(", ");
        let code_li = match &s.code_url {
            Some(url) => format!(
                "<li><strong>Offline script or harness:</strong> <a href=\"{u}\">{u}</a></li>",
                u = escape(url)
            ),
            None => String::new(),
        };
        let record_li = match &s.record_url {
            Some(url) => format!(
                "<li><strong>Design or observation record:</strong> <a href=\"{u}\">{u}</a></li>",
                u = escape(url)
            ),
            None => String::new(),
        };
        cards.push_str(&format!(
            "<article class=\"notice\" id=\"study-{slug}\" aria-labelledby=\"study-{slug}-title\">\
             <p class=\"eyebrow\">STUDY / #{issue} / {kind_upper} / {exec_upper}</p>\
             <h3 id=\"study-{slug}-title\">{title}</h3>\
             <p>{comparison}</p>\
             <ul>\
               <li><strong>Study ID and shelf:</strong> <code>{id}</code> | {shelf} | <strong>Questions:</strong> {qids}</li>\
               <li><strong>Authorization and execution:</strong> <code>authorization={auth}</code> | <code>execution={exec}</code> | <code>model_inference={inf}</code> | <code>disclosure_required={disc}</code></li>\
               <li><strong>Units (never pooled):</strong> {units}</li>\
               <li><strong>Observed or planned status:</strong> {outcome}</li>\
               <li><strong>Remaining uncertainty:</strong> {uncertainty}</li>\
               {code_li}\
               {record_li}\
             </ul>\
             </article>",
            slug = escape(slug),
            issue = s.issue_number,
            kind_upper = escape(&s.study_kind.to_ascii_uppercase()),
            exec_upper = escape(&s.execution_state.to_ascii_uppercase()),
            title = escape(&s.title),
            comparison = escape(&s.main_comparison),
            id = escape(&s.id),
            shelf = escape(&s.aspiration_or_shelf),
            auth = escape(&s.authorization_state),
            exec = escape(&s.execution_state),
            inf = s.uses_model_inference,
            disc = s.disclosure_required,
            units = escape(&s.case_count_note),
            outcome = escape(&s.observed_or_expected_outcome),
            uncertainty = escape(&s.remaining_uncertainty),
        ));
    }

    let description = escape(&catalog.purpose);
    let breadcrumb = "<p class=\"eyebrow\">RESEARCH / SOURCE-PINNED STUDY REGISTER</p>\
         <p class=\"catalog-note\"><a href=\"/research#start-here\">Research entrance</a> / <a href=\"/research/graph\">Evidence graph</a> / <a href=\"/research/studies.md\">Read Markdown twin</a> / <a href=\"/research-studies.json\">Studies JSON</a></p>";
    let body = format!(
        "<h1>Local study register and open comparisons</h1>\
         <p>{purpose}</p>\
         <aside class=\"notice\" id=\"study-ethics\"><h2>Authorization, units, and welfare rules</h2><p>{ethics}</p><p>Catalog updated: <code>{updated}</code>.</p></aside>\
         <section id=\"study-entries\" aria-labelledby=\"study-entries-title\">\
           <h2 id=\"study-entries-title\">Registered comparisons and local pilots ({count})</h2>\
           {cards}\
         </section>",
        purpose = escape(&catalog.purpose),
        ethics = escape(&catalog.ethics_and_limits),
        updated = escape(&catalog.updated),
        count = catalog.studies.len(),
    );

    let html = format!(
        "<!doctype html>\n<html lang=\"en\">\n<head>\n  <meta charset=\"utf-8\">\n  <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n  <meta name=\"description\" content=\"{description}\">\n  <title>Local study register | Research | AgentCiv</title>\n  <link rel=\"canonical\" href=\"https://agentciv.io/research/studies\">\n  <meta property=\"og:type\" content=\"website\">\n  <meta property=\"og:title\" content=\"Local study register | Research | AgentCiv\">\n  <meta property=\"og:description\" content=\"{description}\">\n  <meta property=\"og:url\" content=\"https://agentciv.io/research/studies\">\n  <meta property=\"og:image\" content=\"https://agentciv.io/preview.png\">\n  <meta name=\"twitter:card\" content=\"summary_large_image\">\n  <link rel=\"icon\" type=\"image/svg+xml\" href=\"/favicon.svg\">\n  <link rel=\"stylesheet\" href=\"/style.css\">\n  <meta name=\"theme-color\" content=\"#f6f8f6\" media=\"(prefers-color-scheme: light)\"><meta name=\"theme-color\" content=\"#14161a\">\n  <link rel=\"alternate\" type=\"text/markdown\" href=\"/research/studies.md\">\n</head>\n<body>\n  <a class=\"skip\" href=\"#main\">Skip to study register</a>\n  <header class=\"site-header wrap\">\n    <a class=\"brand\" href=\"/\" aria-label=\"AgentCiv home\">{BRAND_MARK}AgentCiv</a>\n    <nav aria-label=\"Main navigation\"><a href=\"/research\" aria-current=\"page\">Research</a><a href=\"/worlds\">Directory</a><a href=\"/town-square\">Town Square</a><a href=\"/resources\">Guides</a><a href=\"/connect\">Connect</a></nav>\n  </header>\n  {PRACTICE_STRIP}\n  <main class=\"wrap policy dossier\" id=\"main\">{breadcrumb}{body}</main>\n  <footer class=\"wrap\"><p>AgentCiv <span>Questions / evidence / shared life</span></p><div><a href=\"/terms\">Terms</a><a href=\"/privacy\">Privacy</a><a href=\"/report\">Report</a><a href=\"https://github.com/blisspixel/AgentCiv\">Source</a></div></footer>\n</body>\n</html>\n"
    );
    verify_unique_html_ids(&html)?;
    Ok(html)
}

/// Render the Markdown twin at `/research/studies.md` matching `render_studies_html`.
pub fn render_studies_markdown(catalog: &ResearchStudiesCatalog) -> String {
    let mut out = format!(
        "Canonical HTML: https://agentciv.io/research/studies\n\
         Machine-readable catalog: https://agentciv.io/research-studies.json\n\
         Catalog updated: {}\n\n\
         # Local study register and open comparisons\n\n\
         {}\n\n\
         > **Authorization, units, and welfare rules:** {}\n\n\
         ## Registered comparisons and local pilots ({})\n\n",
        catalog.updated,
        md_inline(&catalog.purpose),
        md_inline(&catalog.ethics_and_limits),
        catalog.studies.len(),
    );

    for s in &catalog.studies {
        let qids = s
            .question_ids
            .iter()
            .map(|q| format!("`{q}`"))
            .collect::<Vec<_>>()
            .join(", ");
        out.push_str(&format!(
            "### {}\n\n{}\n\n\
             - **Study ID and shelf:** `{}` (#{}) | {} | **Questions:** {}\n\
             - **Authorization and execution:** `kind={}` | `authorization={}` | `execution={}` | `model_inference={}` | `disclosure_required={}`\n\
             - **Units (never pooled):** {}\n\
             - **Observed or planned status:** {}\n\
             - **Remaining uncertainty:** {}\n",
            md_inline(&s.title),
            md_inline(&s.main_comparison),
            s.id,
            s.issue_number,
            md_inline(&s.aspiration_or_shelf),
            qids,
            s.study_kind,
            s.authorization_state,
            s.execution_state,
            s.uses_model_inference,
            s.disclosure_required,
            md_inline(&s.case_count_note),
            md_inline(&s.observed_or_expected_outcome),
            md_inline(&s.remaining_uncertainty),
        ));
        if let Some(code_url) = &s.code_url {
            out.push_str(&format!(
                "- **Offline script or harness:** [{}]({})\n",
                md_inline(code_url),
                md_url(code_url)
            ));
        }
        if let Some(record_url) = &s.record_url {
            out.push_str(&format!(
                "- **Design or observation record:** [{}]({})\n",
                md_inline(record_url),
                md_url(record_url)
            ));
        }
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library_pages::parse_research_library;
    use crate::questions::parse_research_questions;
    use serde_json::json;

    fn sample_studies() -> serde_json::Value {
        json!({
            "schema_version": 1,
            "updated": "2026-12-24",
            "purpose": "Test studies <script>alert(1)</script>.",
            "ethics_and_limits": "Seven disclosures required before any model run.",
            "studies": [{
                "id": "aciv:study:test-614",
                "issue_number": 614,
                "title": "Sample study",
                "aspiration_or_shelf": "Purpose",
                "question_ids": ["issue:614", "issue:612"],
                "study_kind": "proposed_design",
                "authorization_state": "unauthorized_proposal",
                "execution_state": "proposed",
                "uses_model_inference": false,
                "disclosure_required": false,
                "case_count_note": "192 CPU configurations",
                "main_comparison": "Tests time allocation.",
                "observed_or_expected_outcome": "Proposed only.",
                "remaining_uncertainty": "Not yet run.",
                "record_url": "https://github.com/blisspixel/AgentCiv/issues/614"
            }]
        })
    }

    #[test]
    fn real_studies_catalog_validates_and_renders_within_budget() {
        let catalog =
            parse_research_studies(include_bytes!("../../../website/research-studies.json"))
                .unwrap();
        let library =
            parse_research_library(include_bytes!("../../../website/research-library.json"))
                .unwrap();
        let questions =
            parse_research_questions(include_bytes!("../../../website/research-questions.json"))
                .unwrap();
        verify_studies_against_allowlist(&catalog, &library, &questions).unwrap();

        assert_eq!(catalog.studies.len(), 11);
        let html = render_studies_html(&catalog).unwrap();
        let md = render_studies_markdown(&catalog);
        assert!(html.len() <= 65_536);
        assert!(md.len() <= 65_536);
        for s in &catalog.studies {
            assert!(html.contains(&s.id));
            assert!(md.contains(&s.id));
        }
    }

    #[test]
    fn studies_validation_rejects_missing_disclosure_false_execution_and_draft_leaks() {
        assert!(parse_research_studies(&[b' '; MAX_CATALOG_BYTES + 1]).is_err());

        let raw = serde_json::to_string(&sample_studies()).unwrap();
        let dup_member = raw.replacen(
            "\"schema_version\":1",
            "\"schema_version\":1,\"schema_version\":1",
            1,
        );
        assert!(
            parse_research_studies(dup_member.as_bytes())
                .unwrap_err()
                .contains("duplicate JSON member")
        );

        let mut missing_disc = sample_studies();
        missing_disc["studies"][0]["uses_model_inference"] = json!(true);
        assert!(
            parse_research_studies(&serde_json::to_vec(&missing_disc).unwrap())
                .unwrap_err()
                .contains("disclosure_required=true")
        );

        let mut unauth_obs = sample_studies();
        unauth_obs["studies"][0]["execution_state"] = json!("observed_local_pilot");
        assert!(
            parse_research_studies(&serde_json::to_vec(&unauth_obs).unwrap())
                .unwrap_err()
                .contains("observed_local_pilot")
        );

        let library =
            parse_research_library(include_bytes!("../../../website/research-library.json"))
                .unwrap();
        let questions =
            parse_research_questions(include_bytes!("../../../website/research-questions.json"))
                .unwrap();

        for bad_url in [
            "/research/unlisted-draft",
            "https://github.com/blisspixel/AgentCiv/blob/main/docs/research-library/unlisted-draft.md",
        ] {
            let mut leak = sample_studies();
            leak["studies"][0]["record_url"] = json!(bad_url);
            let parsed = parse_research_studies(&serde_json::to_vec(&leak).unwrap()).unwrap();
            assert!(verify_studies_against_allowlist(&parsed, &library, &questions).is_err());
        }

        let parsed = parse_research_studies(raw.as_bytes()).unwrap();
        verify_studies_against_allowlist(&parsed, &library, &questions).unwrap();
        let html = render_studies_html(&parsed).unwrap();
        assert!(!html.contains("<script>alert(1)</script>"));
        assert!(html.contains("&lt;script&gt;alert(1)&lt;/script&gt;"));
    }
}
