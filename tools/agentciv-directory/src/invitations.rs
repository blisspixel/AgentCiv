//! Reviewed shelf of 3-4 brief, no-install fictional invitations (`/invitations`,
//! `/invitations.md`, `/invitations.json`) derived from audited side-quest and
//! research material without visitor tracking, scoring, or live chat simulation.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::changes::CHANGES_ROUTE_SLUG;
use crate::library_pages::{ResearchLibrary, allowed_sources_set, valid_plain_text, valid_slug};
use crate::markdown::text as md_text;
use crate::questions::{
    ResearchQuestionsCatalog, check_research_site_url, check_text, md_url, question_route_slug,
    verify_unique_html_ids,
};
use crate::sources::SOURCES_ROUTE_SLUG;
use crate::studies::STUDIES_ROUTE_SLUG;
use crate::{MAX_CATALOG_BYTES, date, escape, https_url, pages, parse_unique_json};

/// JSON Schema governing `website/invitations.json`.
pub(crate) const INVITATIONS_SCHEMA: &str =
    include_str!("../../../website/invitations.schema.json");
const INVITATIONS_TEMPLATE: &str = include_str!("../../../website/invitations.template.html");

/// Public route slug for the optional invitations shelf.
pub const INVITATIONS_ROUTE_SLUG: &str = "invitations";

/// Validated catalog of brief, optional, non-stored public invitations.
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct InvitationsCatalog {
    pub schema_version: u32,
    pub updated: String,
    pub purpose: String,
    pub notice: String,
    pub invitations: Vec<Invitation>,
}

/// One self-contained fictional invitation on the public shelf.
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Invitation {
    pub id: String,
    pub title: String,
    pub minutes: u32,
    pub kind: String,
    pub fictional_example: bool,
    pub requires_install: bool,
    pub stores_answers: bool,
    pub needs: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub side_quest_source_id: Option<String>,
    pub prompt: String,
    pub why_interesting: String,
    pub solo: String,
    pub smaller: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shared: Option<String>,
    pub worked_choices: Vec<WorkedChoice>,
    pub evidence_and_limits: String,
    pub explore_further: Vec<ExploreLink>,
}

/// Static worked example choice rendered as reference material, never submitted.
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct WorkedChoice {
    pub label: String,
    pub choice: String,
    pub reflection: String,
}

/// Link to a public repository source, local experiment, or allowlisted research page.
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ExploreLink {
    pub title: String,
    pub url: String,
    pub kind: String,
}

fn validate_explore_url(id: &str, value: &str) -> Result<(), String> {
    if value.contains('\\')
        || value
            .chars()
            .any(|ch| ch.is_whitespace() || ch.is_control())
    {
        return Err(format!(
            "{id}: explore_further URL contains forbidden characters"
        ));
    }
    if value.starts_with('/') {
        let allowed = matches!(
            value,
            "/worlds" | "/resources" | "/town-square" | "/connect" | "/research"
        ) || value.strip_prefix("/research/").is_some_and(valid_slug);
        if !allowed {
            return Err(format!(
                "{id}: relative explore_further URL is not an allowed public route: {value}"
            ));
        }
        return Ok(());
    }
    https_url(value)
}

fn validate_invitation(item: &Invitation, seen_ids: &mut BTreeSet<String>) -> Result<(), String> {
    if !valid_slug(&item.id) {
        return Err(format!("invalid invitation slug: {}", item.id));
    }
    if !seen_ids.insert(item.id.clone()) {
        return Err(format!("duplicate invitation id: {}", item.id));
    }
    if !item.fictional_example || item.requires_install || item.stores_answers {
        return Err(format!(
            "{}: public invitations must be fictional, no-install, and store no answers",
            item.id
        ));
    }
    if !(1..=5).contains(&item.minutes) {
        return Err(format!("{}: minutes must be between 1 and 5", item.id));
    }
    check_text(&item.id, &item.title, 120)?;
    check_text(&item.id, &item.needs, 120)?;
    check_text(&item.id, &item.prompt, 400)?;
    check_text(&item.id, &item.why_interesting, 500)?;
    check_text(&item.id, &item.solo, 300)?;
    check_text(&item.id, &item.smaller, 240)?;
    if let Some(shared) = &item.shared {
        check_text(&item.id, shared, 300)?;
    }
    if let Some(source_id) = &item.side_quest_source_id
        && (!valid_plain_text(source_id, 40) || !valid_slug(source_id))
    {
        return Err(format!("{}: invalid side_quest_source_id", item.id));
    }
    check_text(&item.id, &item.evidence_and_limits, 500)?;
    if item.worked_choices.is_empty() || item.worked_choices.len() > 4 {
        return Err(format!("{}: expected 1 to 4 worked_choices", item.id));
    }
    for worked in &item.worked_choices {
        check_text(&item.id, &worked.label, 80)?;
        check_text(&item.id, &worked.choice, 300)?;
        check_text(&item.id, &worked.reflection, 300)?;
    }
    if item.explore_further.is_empty() || item.explore_further.len() > 4 {
        return Err(format!(
            "{}: expected 1 to 4 explore_further links",
            item.id
        ));
    }
    for link in &item.explore_further {
        check_text(&item.id, &link.title, 120)?;
        validate_explore_url(&item.id, &link.url)?;
    }
    Ok(())
}

/// Parse and validate `website/invitations.json`, refusing duplicate JSON members,
/// unsafe flags (storing answers or requiring install), invalid dates, or malformed URLs.
pub fn parse_invitations(bytes: &[u8]) -> Result<InvitationsCatalog, String> {
    if bytes.len() > MAX_CATALOG_BYTES {
        return Err(format!(
            "invitations catalog exceeds {MAX_CATALOG_BYTES} bytes"
        ));
    }
    let value =
        parse_unique_json(bytes).map_err(|error| format!("invalid invitations JSON: {error}"))?;
    let schema: serde_json::Value =
        serde_json::from_str(INVITATIONS_SCHEMA).map_err(|error| error.to_string())?;
    jsonschema::validator_for(&schema)
        .map_err(|error| error.to_string())?
        .validate(&value)
        .map_err(|error| format!("invitations schema violation: {error}"))?;
    let catalog: InvitationsCatalog = serde_json::from_value(value)
        .map_err(|error| format!("invalid invitations JSON: {error}"))?;

    if catalog.schema_version != 1 {
        return Err("invitations schema_version must be 1".into());
    }
    if !date(&catalog.updated) {
        return Err("invitations updated must be YYYY-MM-DD".into());
    }
    check_text("purpose", &catalog.purpose, 500)?;
    check_text("notice", &catalog.notice, 400)?;

    let mut seen_ids = BTreeSet::new();
    for item in &catalog.invitations {
        validate_invitation(item, &mut seen_ids)?;
    }
    Ok(catalog)
}

/// Verify every research link on every invitation targets an allowlisted
/// published dossier or a known reviewed `/research/<slug>` route.
pub fn verify_invitations_against_allowlist(
    catalog: &InvitationsCatalog,
    library: &ResearchLibrary,
    questions: &ResearchQuestionsCatalog,
) -> Result<(), String> {
    let allowed_sources = allowed_sources_set(library);
    let mut allowed_routes: BTreeSet<String> = questions
        .questions
        .iter()
        .map(|q| question_route_slug(&q.anchor))
        .collect();
    allowed_routes.insert(CHANGES_ROUTE_SLUG.to_owned());
    allowed_routes.insert(SOURCES_ROUTE_SLUG.to_owned());
    allowed_routes.insert(STUDIES_ROUTE_SLUG.to_owned());
    allowed_routes.insert(crate::graph::GRAPH_ROUTE_SLUG.to_owned());

    for item in &catalog.invitations {
        for link in &item.explore_further {
            check_research_site_url(&link.url, &allowed_sources, &allowed_routes)?;
        }
    }
    Ok(())
}

/// Render `/invitations` HTML page with unique deep anchors and static worked choices.
pub fn render_invitations_html(catalog: &InvitationsCatalog) -> Result<String, String> {
    let mut contents = String::new();
    let mut cards = String::new();
    for item in &catalog.invitations {
        let unit = if item.minutes == 1 {
            "minute"
        } else {
            "minutes"
        };
        contents.push_str(&format!(
            "<li><a href=\"#{}\">{}</a> ({} {}, {})</li>",
            escape(&item.id),
            escape(&item.title),
            item.minutes,
            unit,
            escape(&item.kind),
        ));
        let shared = item.shared.as_ref().map_or_else(String::new, |s| {
            format!("<li><strong>With company:</strong> {}</li>", escape(s))
        });
        let worked: String = item
            .worked_choices
            .iter()
            .map(|w| {
                format!(
                    "<li><strong>{}:</strong> {} ({})</li>",
                    escape(&w.label),
                    escape(&w.choice),
                    escape(&w.reflection),
                )
            })
            .collect();
        let links: String = item
            .explore_further
            .iter()
            .map(|l| {
                format!(
                    "<li><a href=\"{}\">{}</a> ({})</li>",
                    escape(&l.url),
                    escape(&l.title),
                    escape(&l.kind),
                )
            })
            .collect();
        cards.push_str(&format!(
            "<article class=\"invitation-card\" id=\"{id}\"><p class=\"world-meta\"><span>Fictional example</span><span>{minutes} {unit} / {kind} / {needs}</span></p><h3>{title}</h3><p class=\"guide-summary\">{prompt}</p><p>{why}</p><ul class=\"invitation-forms\"><li><strong>On your own:</strong> {solo}</li><li><strong>Smaller version:</strong> {smaller}</li>{shared}</ul><details class=\"worked-choices\"><summary>Static worked choices and further reading</summary><ul>{worked}</ul><p class=\"guide-limit\"><strong>Evidence and limits:</strong> {limits}</p><ul>{links}</ul></details></article>",
            id = escape(&item.id),
            minutes = item.minutes,
            unit = unit,
            kind = escape(&item.kind),
            needs = escape(&item.needs),
            title = escape(&item.title),
            prompt = escape(&item.prompt),
            why = escape(&item.why_interesting),
            solo = escape(&item.solo),
            smaller = escape(&item.smaller),
            worked = worked,
            limits = escape(&item.evidence_and_limits),
            links = links,
        ));
    }
    let html = pages::fill(
        INVITATIONS_TEMPLATE,
        &[
            ("UPDATED", &escape(&catalog.updated)),
            ("PURPOSE", &escape(&catalog.purpose)),
            ("NOTICE", &escape(&catalog.notice)),
            ("INVITATION_COUNT", &catalog.invitations.len().to_string()),
            ("CONTENTS", &contents),
            ("INVITATIONS", &cards),
        ],
    );
    verify_unique_html_ids(&html)?;
    Ok(html)
}

/// Render `/invitations.md` twin matching the JSON and HTML content.
pub fn render_invitations_markdown(catalog: &InvitationsCatalog) -> String {
    let mut out = format!(
        "# Optional invitations\n\nupdated: {}\n\nfictional_example_shelf: true (no install, account, reply, tracking, or stored answers)\n\npurpose\n: {}\n\nnotice\n: {}\n\n| id | title | minutes | kind | needs |\n| --- | --- | --- | --- | --- |\n",
        md_text(&catalog.updated),
        md_text(&catalog.purpose),
        md_text(&catalog.notice),
    );
    for item in &catalog.invitations {
        out.push_str(&format!(
            "| {} | {} | {} | {} | {} |\n",
            md_text(&item.id),
            md_text(&item.title),
            item.minutes,
            md_text(&item.kind),
            md_text(&item.needs),
        ));
    }
    for item in &catalog.invitations {
        out.push_str(&format!(
            "\n## {} ({})\n\nfictional_example: {}\nrequires_install: {}\nstores_answers: {}\n\nprompt\n: {}\n\nwhy_interesting\n: {}\n\nsolo\n: {}\n\nsmaller\n: {}\n",
            md_text(&item.title),
            md_text(&item.id),
            item.fictional_example,
            item.requires_install,
            item.stores_answers,
            md_text(&item.prompt),
            md_text(&item.why_interesting),
            md_text(&item.solo),
            md_text(&item.smaller),
        ));
        if let Some(shared) = &item.shared {
            out.push_str(&format!("\nshared\n: {}\n", md_text(shared)));
        }
        if let Some(source_id) = &item.side_quest_source_id {
            out.push_str(&format!(
                "\nside_quest_source_id\n: {}\n",
                md_text(source_id)
            ));
        }
        out.push_str("\nworked_choices\n");
        for w in &item.worked_choices {
            out.push_str(&format!(
                ": {}: {} ({})\n",
                md_text(&w.label),
                md_text(&w.choice),
                md_text(&w.reflection),
            ));
        }
        out.push_str(&format!(
            "\nevidence_and_limits\n: {}\n\nexplore_further\n",
            md_text(&item.evidence_and_limits),
        ));
        for l in &item.explore_further {
            out.push_str(&format!(
                ": [{}](<{}>) ({})\n",
                md_text(&l.title),
                md_url(&l.url),
                md_text(&l.kind),
            ));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library_pages::parse_research_library;
    use crate::questions::parse_research_questions;

    #[test]
    fn repo_invitations_parse_verify_and_render_safely() {
        let catalog =
            parse_invitations(include_bytes!("../../../website/invitations.json")).unwrap();
        let library =
            parse_research_library(include_bytes!("../../../website/research-library.json"))
                .unwrap();
        let questions =
            parse_research_questions(include_bytes!("../../../website/research-questions.json"))
                .unwrap();
        verify_invitations_against_allowlist(&catalog, &library, &questions).unwrap();
        assert_eq!(catalog.invitations.len(), 4);
        let html = render_invitations_html(&catalog).unwrap();
        assert!(!html.contains("<script"));
        assert!(html.contains("Fictional examples only"));
        for item in &catalog.invitations {
            assert!(html.contains(&format!("id=\"{}\"", item.id)));
            assert!(html.contains(&item.title));
        }
        let md = render_invitations_markdown(&catalog);
        assert!(md.contains("fictional_example_shelf: true"));
        assert!(md.contains("six-reports-ancestry"));
    }

    #[test]
    fn rejects_stored_answers_duplicate_keys_and_unlisted_research_links() {
        let dup = br#"{"schema_version":1,"schema_version":1,"updated":"2026-12-24","purpose":"P","notice":"N","invitations":[]}"#;
        assert!(parse_invitations(dup).is_err());

        let mut value: serde_json::Value =
            serde_json::from_slice(include_bytes!("../../../website/invitations.json")).unwrap();
        value["invitations"][0]["stores_answers"] = serde_json::json!(true);
        assert!(parse_invitations(&serde_json::to_vec(&value).unwrap()).is_err());

        let mut leak_value: serde_json::Value =
            serde_json::from_slice(include_bytes!("../../../website/invitations.json")).unwrap();
        leak_value["invitations"][0]["explore_further"][0]["url"] =
            serde_json::json!("/research/unlisted-draft");
        let leak_catalog = parse_invitations(&serde_json::to_vec(&leak_value).unwrap()).unwrap();
        let library =
            parse_research_library(include_bytes!("../../../website/research-library.json"))
                .unwrap();
        let questions =
            parse_research_questions(include_bytes!("../../../website/research-questions.json"))
                .unwrap();
        assert!(verify_invitations_against_allowlist(&leak_catalog, &library, &questions).is_err());
    }

    #[test]
    fn rejects_bad_urls_and_escapes_html_and_markdown_text() {
        let mut catalog =
            parse_invitations(include_bytes!("../../../website/invitations.json")).unwrap();
        catalog.invitations[0].title = "<script>&\"'Title".into();
        let html = render_invitations_html(&catalog).unwrap();
        assert!(!html.contains("<script>&\"'Title"));
        assert!(html.contains("&lt;script&gt;&amp;&quot;&#39;Title"));
        let md = render_invitations_markdown(&catalog);
        assert!(md.contains("&lt;script&gt;"));

        let mut bad: serde_json::Value =
            serde_json::from_slice(include_bytes!("../../../website/invitations.json")).unwrap();
        bad["invitations"][0]["explore_further"][0]["url"] =
            serde_json::json!("http://insecure.example/x");
        assert!(parse_invitations(&serde_json::to_vec(&bad).unwrap()).is_err());
    }
}
