//! Build a public static directory without running or contacting listed worlds.

use std::collections::HashSet;
use std::fs;
use std::io::Read;
use std::path::Path;

use serde::{Deserialize, Serialize};
use url::Url;

mod changes;
mod corpus;
mod discovery;
mod graph;
mod invitations;
mod library_pages;
mod markdown;
mod package;
mod pages;
mod problems;
mod questions;
mod sources;
mod studies;
pub use changes::{
    ChangeEntry, ResearchChangesCatalog, parse_research_changes, render_changes_atom,
    render_changes_html, render_changes_markdown, verify_changes_against_allowlist,
};
pub use corpus::{CorpusFileEntry, CorpusHashReport, compute_corpus_hash};
pub use graph::{
    Backlink, GraphCounts, GraphEdge, GraphLens, GraphNode, ResearchGraph, VerifiedAlias,
    build_research_graph, classify_artifact_kind, render_graph_html, render_graph_markdown,
    verify_graph_schema,
};
pub use invitations::{
    ExploreLink, INVITATIONS_ROUTE_SLUG, Invitation, InvitationsCatalog, WorkedChoice,
    parse_invitations, render_invitations_html, render_invitations_markdown,
    verify_invitations_against_allowlist,
};
pub use library_pages::{ResearchDossier, ResearchLibrary, parse_research_library};
pub use package::{checked_prebuilt_config, package};
pub use questions::{
    AliasCandidate, AmbiguousAlias, Disciplines, DiscussionLink, Perspective, QuestionRecord,
    QuestionRevision, ReferenceResolution, ResearchQuestionsCatalog, SourceNote, TypedLink,
    WithdrawnContribution, parse_research_questions, resolve_reference,
    verify_questions_against_allowlist, verify_unique_html_ids,
};
pub use sources::{
    ResearchSourcesCatalog, SourceProvenance, SourceRecord, SourceTypedLink, derives_from_roots,
    parse_research_sources, render_sources_html, render_sources_markdown,
    verify_sources_for_publication,
};
pub use studies::{
    ResearchStudiesCatalog, StudyRecord, parse_research_studies, render_studies_html,
    render_studies_markdown, verify_studies_against_allowlist,
};

const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../website");
const SCHEMA: &str = include_str!("../../../website/directory.schema.json");
const RESOURCE_SCHEMA: &str = include_str!("../../../website/resources.schema.json");
const TEMPLATE: &str = include_str!("../../../website/index.template.html");
const ISLAND: &str = include_str!("../../../website/commons.svg");
const WORLDS_TEMPLATE: &str = include_str!("../../../website/worlds.template.html");
const USAGE: &str = "Usage: agentciv-directory check [--input FILE]\n       agentciv-directory build --output DIRECTORY [--input FILE]\n       agentciv-directory package --output FRESH_DIRECTORY [--input FILE]\n       agentciv-directory corpus-hash --dir DIRECTORY";
const MAX_CATALOG_BYTES: usize = 65_536;
/// RFC 9116 security contact file. `Expires` is a fixed date so builds stay reproducible;
/// renew it before it passes, because readers treat an expired file as stale.
const SECURITY_TXT: &str = "Contact: https://github.com/blisspixel/AgentCiv/security/advisories/new\nContact: mailto:security@agentciv.io\nExpires: 2027-12-01T00:00:00Z\nPreferred-Languages: en\nCanonical: https://agentciv.io/.well-known/security.txt\nPolicy: https://github.com/blisspixel/AgentCiv/blob/main/SECURITY.md\n";

/// Public catalog data, separate from every AgentCiv wire profile.
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Directory {
    schema_version: u32,
    updated: String,
    entries: Vec<Listing>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Listing {
    id: String,
    name: String,
    kind: Kind,
    availability: Availability,
    summary: String,
    interfaces: Vec<Interface>,
    source_url: String,
    guide_url: String,
    notes: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    listing_steward: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    discovery_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    join_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    first_experience: Option<FirstExperience>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    hosted: Option<Hosted>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct FirstExperience {
    entry_kinds: Vec<EntryKind>,
    verified_platforms: Vec<String>,
    source_revision: String,
    source_checked: String,
    verification_level: VerificationLevel,
    requirements: Requirements,
    first_minute: String,
    how_to_stop: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    preview: Option<Preview>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Requirements {
    network: String,
    account: String,
    model: String,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Preview {
    kind: String,
    excerpt: String,
    alt: String,
    source_url: String,
    source_version: String,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum EntryKind {
    Native,
    Terminal,
    Mcp,
    Http,
    TlsText,
    TelnetLocal,
}

impl EntryKind {
    fn label(self) -> &'static str {
        match self {
            Self::Native => "native",
            Self::Terminal => "terminal",
            Self::Mcp => "MCP",
            Self::Http => "HTTP",
            Self::TlsText => "TLS 1.3 text",
            Self::TelnetLocal => "local Telnet",
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum VerificationLevel {
    SourceDocumented,
    Released,
    ActualTested,
    OutsideVerified,
}

impl VerificationLevel {
    fn label(self) -> &'static str {
        match self {
            Self::SourceDocumented => "Source-documented",
            Self::Released => "Released",
            Self::ActualTested => "Actual tested",
            Self::OutsideVerified => "Outside verified",
        }
    }
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Hosted {
    operator_requested: bool,
    access: Access,
    retention: String,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum Access {
    Public,
    Invite,
}

impl Access {
    fn label(self) -> &'static str {
        match self {
            Self::Public => "Public access",
            Self::Invite => "Invitation required",
        }
    }
}

// A listing points to public documentation. Never follow it during a build.
// Human review must still establish control and check the link destination.
fn public_document(value: &str) -> Result<(), String> {
    let url = Url::parse(value).map_err(|_| "invalid document URL")?;
    if !matches!(url.host(), Some(url::Host::Domain(name)) if {
        let domain = name.trim_end_matches('.');
        domain.contains('.') && ![".local", ".localhost", ".internal", ".home.arpa", ".onion"]
            .iter().any(|suffix| domain.ends_with(suffix))
    }) || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err(
            "hosted listings need public DNS names and links without queries or fragments".into(),
        );
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum Kind {
    Commons,
    Creative,
    Game,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum Availability {
    Local,
    Public,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum Interface {
    Http,
    Mcp,
    Cli,
    Telnet,
    Tls,
    Native,
}

impl Kind {
    fn label(self) -> &'static str {
        match self {
            Self::Commons => "Commons",
            Self::Creative => "Creative world",
            Self::Game => "Game world",
        }
    }
}

impl Interface {
    fn label(self) -> &'static str {
        match self {
            Self::Http => "HTTP",
            Self::Mcp => "MCP",
            Self::Cli => "CLI",
            Self::Telnet => "Telnet",
            Self::Tls => "TLS",
            Self::Native => "Native",
        }
    }
}

/// Orientation guides published beside the directory. A guide is not a mind classification.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Library {
    schema_version: u32,
    updated: String,
    purpose: String,
    guides: Vec<Guide>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Guide {
    id: String,
    title: String,
    reviewed: String,
    summary: String,
    prerequisites: Vec<String>,
    sources: Vec<Source>,
    copying: String,
    limitations: String,
    alternatives: Vec<String>,
    corrections: String,
    url: String,
    #[serde(default)]
    markdown_url: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Source {
    title: String,
    url: String,
    #[serde(default)]
    markdown_url: Option<String>,
}

fn https_url(value: &str) -> Result<(), String> {
    if value.contains('\\')
        || value
            .chars()
            .any(|character| character.is_whitespace() || character.is_control())
    {
        return Err(
            "listing URLs must use HTTPS without embedded credentials, backslashes, or whitespace"
                .into(),
        );
    }
    let Some(after_scheme) = value.strip_prefix("https://") else {
        return Err(
            "listing URLs must use HTTPS without embedded credentials or whitespace".into(),
        );
    };
    let authority = after_scheme
        .split(['/', '?', '#'])
        .next()
        .unwrap_or_default();
    if authority.contains('@') {
        return Err(
            "listing URLs must use HTTPS without embedded credentials or whitespace".into(),
        );
    }
    let url = Url::parse(value).map_err(|error| format!("invalid URL: {error}"))?;
    if url.scheme() != "https"
        || url.host_str().is_none()
        || url.port() == Some(0)
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return Err(
            "listing URLs must use HTTPS without embedded credentials or whitespace".into(),
        );
    }
    Ok(())
}

fn date(value: &str) -> bool {
    let parts: Vec<_> = value.split('-').collect();
    if parts.len() != 3
        || parts[0].len() != 4
        || parts[1].len() != 2
        || parts[2].len() != 2
        || !parts
            .iter()
            .all(|part| part.bytes().all(|b| b.is_ascii_digit()))
    {
        return false;
    }
    let numbers: Result<Vec<u32>, _> = parts.iter().map(|part| part.parse()).collect();
    let Ok(numbers) = numbers else { return false };
    let (year, month, day) = (numbers[0], numbers[1], numbers[2]);
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let days = [
        31,
        if leap { 29 } else { 28 },
        31,
        30,
        31,
        30,
        31,
        31,
        30,
        31,
        30,
        31,
    ];
    year > 0 && (1..=12).contains(&month) && (1..=days[(month - 1) as usize]).contains(&day)
}

fn days_since_epoch(value: &str) -> Option<i64> {
    if !date(value) {
        return None;
    }
    let mut parts = value.split('-');
    let y: i64 = parts.next()?.parse().ok()?;
    let m: i64 = parts.next()?.parse().ok()?;
    let d: i64 = parts.next()?.parse().ok()?;
    let y = y - i64::from(m <= 2);
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    Some(era * 146_097 + doe - 719_468)
}

const EXECUTABLE_EXTENSIONS: &[&str] = &[
    ".exe",
    ".msi",
    ".sh",
    ".ps1",
    ".bat",
    ".cmd",
    ".dmg",
    ".pkg",
    ".appimage",
    ".deb",
    ".rpm",
    ".bin",
    ".run",
];

/// Walks one JSON value and refuses an object that names a member twice.
/// `serde_json` keeps the last duplicate silently, so a catalog could otherwise
/// pass review with one value and build with another.
struct UniqueMembers;

impl<'de> serde::de::DeserializeSeed<'de> for UniqueMembers {
    type Value = ();
    fn deserialize<D: serde::Deserializer<'de>>(self, deserializer: D) -> Result<(), D::Error> {
        deserializer.deserialize_any(self)
    }
}

impl<'de> serde::de::Visitor<'de> for UniqueMembers {
    type Value = ();
    fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("JSON without duplicate object members")
    }
    fn visit_bool<E>(self, _: bool) -> Result<(), E> {
        Ok(())
    }
    fn visit_i64<E>(self, _: i64) -> Result<(), E> {
        Ok(())
    }
    fn visit_u64<E>(self, _: u64) -> Result<(), E> {
        Ok(())
    }
    fn visit_f64<E>(self, _: f64) -> Result<(), E> {
        Ok(())
    }
    fn visit_str<E>(self, _: &str) -> Result<(), E> {
        Ok(())
    }
    fn visit_unit<E>(self) -> Result<(), E> {
        Ok(())
    }
    fn visit_seq<A: serde::de::SeqAccess<'de>>(self, mut seq: A) -> Result<(), A::Error> {
        while seq.next_element_seed(UniqueMembers)?.is_some() {}
        Ok(())
    }
    fn visit_map<A: serde::de::MapAccess<'de>>(self, mut map: A) -> Result<(), A::Error> {
        let mut seen = HashSet::new();
        while let Some(key) = map.next_key::<String>()? {
            if !seen.insert(key.clone()) {
                return Err(serde::de::Error::custom(format!(
                    "duplicate JSON member: {key}"
                )));
            }
            map.next_value_seed(UniqueMembers)?;
        }
        Ok(())
    }
}

/// Parse catalog JSON, refusing duplicate object members at any depth.
pub(crate) fn parse_unique_json(bytes: &[u8]) -> Result<serde_json::Value, String> {
    let mut deserializer = serde_json::Deserializer::from_slice(bytes);
    serde::de::DeserializeSeed::deserialize(UniqueMembers, &mut deserializer)
        .and_then(|()| deserializer.end())
        .map_err(|error| error.to_string())?;
    serde_json::from_slice(bytes).map_err(|error| error.to_string())
}

/// Validate bounded catalog shape, URLs, dates, and public versus local entry points.
pub fn parse(bytes: &[u8]) -> Result<Directory, String> {
    if bytes.len() > MAX_CATALOG_BYTES {
        return Err("directory exceeds 65536 bytes".into());
    }
    let value = parse_unique_json(bytes)?;
    let schema: serde_json::Value =
        serde_json::from_str(SCHEMA).map_err(|error| error.to_string())?;
    jsonschema::validator_for(&schema)
        .map_err(|error| error.to_string())?
        .validate(&value)
        .map_err(|error| error.to_string())?;
    let directory: Directory = serde_json::from_value(value).map_err(|error| error.to_string())?;
    let updated_day = days_since_epoch(&directory.updated)
        .ok_or_else(|| "updated must be a real YYYY-MM-DD calendar date".to_owned())?;
    let mut ids = HashSet::new();
    for entry in &directory.entries {
        if !ids.insert(&entry.id) {
            return Err(format!("duplicate listing ID: {}", entry.id));
        }
        for text in [&entry.name, &entry.summary, &entry.notes]
            .into_iter()
            .chain(entry.listing_steward.as_ref())
            .chain(entry.hosted.as_ref().map(|server| &server.retention))
        {
            if text.trim().is_empty() || text.chars().any(char::is_control) {
                return Err(format!(
                    "{}: text must be nonempty without control characters",
                    entry.id
                ));
            }
        }
        for value in [&entry.source_url, &entry.guide_url]
            .into_iter()
            .chain(entry.discovery_url.as_ref())
            .chain(entry.join_url.as_ref())
        {
            https_url(value)?;
            if entry.hosted.is_some() {
                public_document(value)?;
            }
        }
        if matches!(entry.availability, Availability::Local)
            && (entry.discovery_url.is_some() || entry.join_url.is_some())
        {
            return Err(format!(
                "{}: local examples cannot advertise public entry points",
                entry.id
            ));
        }
        if entry.discovery_url.is_some() && !matches!(entry.kind, Kind::Commons) {
            return Err(format!(
                "{}: only commons listings can name an AgentCiv discovery URL",
                entry.id
            ));
        }
        if let Some(fe) = &entry.first_experience {
            validate_first_experience(entry, updated_day, fe)?;
        }
    }
    Ok(directory)
}

fn validate_first_experience(
    entry: &Listing,
    updated_day: i64,
    fe: &FirstExperience,
) -> Result<(), String> {
    let id = &entry.id;
    let checked_day = days_since_epoch(&fe.source_checked).ok_or_else(|| {
        format!("{id}: first_experience.source_checked must be a real YYYY-MM-DD calendar date")
    })?;
    if checked_day > updated_day {
        return Err(format!(
            "{id}: first_experience.source_checked ({}) cannot be after catalog updated date",
            fe.source_checked
        ));
    }
    if updated_day - checked_day > 365 {
        return Err(format!(
            "{id}: first_experience.source_checked ({}) is older than 365 days and needs review",
            fe.source_checked
        ));
    }
    for text in [
        &fe.source_revision,
        &fe.requirements.network,
        &fe.requirements.account,
        &fe.requirements.model,
        &fe.first_minute,
        &fe.how_to_stop,
    ]
    .into_iter()
    .chain(&fe.verified_platforms)
    {
        plain(id, text)?;
    }
    if let Some(preview) = &fe.preview {
        plain(id, &preview.alt)?;
        plain(id, &preview.source_version)?;
        if preview.excerpt.trim().is_empty()
            || preview.excerpt.chars().any(|c| c.is_control() && c != '\n')
        {
            return Err(format!(
                "{id}: first_experience.preview.excerpt must be nonempty text without forbidden control characters"
            ));
        }
        https_url(&preview.source_url)?;
        let source =
            Url::parse(&entry.source_url).map_err(|_| format!("{id}: invalid source_url"))?;
        let preview_parsed = Url::parse(&preview.source_url)
            .map_err(|_| format!("{id}: invalid preview source_url"))?;
        // A shared repository host alone cannot identify the reviewed work.
        if preview.source_url != entry.guide_url
            || source.origin() != preview_parsed.origin()
            || (source.host_str() == Some("github.com")
                && !preview_parsed
                    .path()
                    .starts_with(&format!("{}/", source.path().trim_end_matches('/'))))
        {
            return Err(format!(
                "{id}: review first_experience.preview.source_url against the source and guide"
            ));
        }
        let version = fe
            .source_revision
            .strip_suffix(')')
            .and_then(|revision| revision.rsplit_once(" (commit "))
            .filter(|(_, commit)| {
                !commit.is_empty() && commit.bytes().all(|b| b.is_ascii_hexdigit())
            })
            .map_or(fe.source_revision.as_str(), |(version, _)| version);
        if preview.source_version != version {
            return Err(format!(
                "{id}: review first_experience.preview.source_version against source_revision"
            ));
        }
        let lower_path = preview_parsed.path().to_ascii_lowercase();
        if EXECUTABLE_EXTENSIONS
            .iter()
            .any(|ext| lower_path.ends_with(ext))
        {
            return Err(format!(
                "{id}: first_experience.preview.source_url cannot point to an executable or installer"
            ));
        }
    }
    Ok(())
}

fn plain(id: &str, text: &str) -> Result<(), String> {
    if text.trim().is_empty() || text.chars().any(char::is_control) {
        return Err(format!(
            "{id}: text must be nonempty without control characters"
        ));
    }
    Ok(())
}

/// Validate the orientation catalog. It asks for no private state and classifies no mind.
pub fn parse_resources(bytes: &[u8]) -> Result<Library, String> {
    if bytes.len() > MAX_CATALOG_BYTES {
        return Err("orientation library exceeds 65536 bytes".into());
    }
    let value = parse_unique_json(bytes)?;
    let schema: serde_json::Value =
        serde_json::from_str(RESOURCE_SCHEMA).map_err(|error| error.to_string())?;
    jsonschema::validator_for(&schema)
        .map_err(|error| error.to_string())?
        .validate(&value)
        .map_err(|error| error.to_string())?;
    let library: Library = serde_json::from_value(value).map_err(|error| error.to_string())?;
    if library.schema_version != 1 {
        return Err("schema_version must be 1".into());
    }
    if !date(&library.updated) {
        return Err("updated must be a real YYYY-MM-DD calendar date".into());
    }
    plain("purpose", &library.purpose)?;
    let mut ids = HashSet::new();
    for guide in &library.guides {
        if !ids.insert(guide.id.clone()) {
            return Err(format!("duplicate guide ID: {}", guide.id));
        }
    }
    for guide in &library.guides {
        if !date(&guide.reviewed) {
            return Err(format!(
                "{}: reviewed must be a real calendar date",
                guide.id
            ));
        }
        for text in [
            &guide.title,
            &guide.summary,
            &guide.copying,
            &guide.limitations,
        ] {
            plain(&guide.id, text)?;
        }
        for item in &guide.prerequisites {
            plain(&guide.id, item)?;
        }
        for source in &guide.sources {
            plain(&guide.id, &source.title)?;
            https_url(&source.url)?;
            if let Some(markdown_url) = &source.markdown_url {
                https_url(markdown_url)?;
            }
        }
        https_url(&guide.corrections)?;
        https_url(&guide.url)?;
        if let Some(markdown_url) = &guide.markdown_url {
            https_url(markdown_url)?;
        }
        for alternative in &guide.alternatives {
            if alternative == &guide.id || !ids.contains(alternative) {
                return Err(format!(
                    "{}: alternative {alternative} must name another guide in this catalog",
                    guide.id
                ));
            }
        }
    }
    Ok(library)
}

fn escape(value: &str) -> String {
    value.chars().fold(String::new(), |mut result, character| {
        match character {
            '&' => result.push_str("&amp;"),
            '<' => result.push_str("&lt;"),
            '>' => result.push_str("&gt;"),
            '"' => result.push_str("&quot;"),
            '\'' => result.push_str("&#39;"),
            other => result.push(other),
        }
        result
    })
}

/// Render reviewed listings as escaped HTML; a listing is never a live health check.
pub fn render(directory: &Directory) -> String {
    render_with_maintainer_handles(directory, &maintainer_handles())
}

fn maintainer_handles() -> Vec<String> {
    let manifest: serde_json::Value =
        serde_json::from_str(include_str!("../../../website/agent.json"))
            .expect("checked operator manifest");
    serde_json::from_value(manifest["maintainer_run_principals"].clone())
        .expect("checked operator handle registry")
}

/// The handles come from the reviewed operator registry, never a catalog claim.
pub fn render_with_maintainer_handles(directory: &Directory, handles: &[String]) -> String {
    render_directory(directory, WORLDS_TEMPLATE, handles)
}

fn render_first_experience(fe: &FirstExperience, name: &str) -> String {
    let kinds = fe
        .entry_kinds
        .iter()
        .map(|kind| kind.label())
        .collect::<Vec<_>>()
        .join(", ");
    let platforms = fe
        .verified_platforms
        .iter()
        .map(|p| escape(p))
        .collect::<Vec<_>>()
        .join("; ");
    let preview = fe.preview.as_ref().map_or_else(String::new, |p| {
        format!(
            "<div class=\"world-preview\"><p><strong>Actual preview</strong> ({}, <a href=\"{}\">{}</a>): {}</p><pre><code>{}</code></pre></div>",
            escape(&p.kind),
            escape(&p.source_url),
            escape(&p.source_version),
            escape(&p.alt),
            escape(&p.excerpt),
        )
    });
    format!(
        "<details class=\"world-details\"><summary>First minute, requirements and verified source for {}</summary><div class=\"world-facts\"><p><strong>Entry kinds:</strong> {}</p><p><strong>First minute:</strong> {}</p><p><strong>How to stop:</strong> {}</p><p><strong>Requirements:</strong> Network: {} | Account: {} | Model: {}</p><p><strong>Listed platforms or build options:</strong> {}</p><p><strong>Source check:</strong> {} ({}) checked <time datetime=\"{}\">{}</time></p>{preview}</div></details>",
        escape(name),
        escape(&kinds),
        escape(&fe.first_minute),
        escape(&fe.how_to_stop),
        escape(&fe.requirements.network),
        escape(&fe.requirements.account),
        escape(&fe.requirements.model),
        platforms,
        fe.verification_level.label(),
        escape(&fe.source_revision),
        escape(&fe.source_checked),
        escape(&fe.source_checked),
    )
}

/// The home page names each listing and links to its card on the directory page.
pub fn render_home(directory: &Directory) -> String {
    render_directory(directory, TEMPLATE, &maintainer_handles())
}

fn render_directory(directory: &Directory, template: &str, handles: &[String]) -> String {
    let public_count = directory
        .entries
        .iter()
        .filter(|entry| matches!(entry.availability, Availability::Public))
        .count();
    let host_count = match public_count {
        0 => "Local hosting".to_owned(),
        1 => "1 listed server".to_owned(),
        count => format!("{count} listed servers"),
    };
    let message = if public_count == 0 {
        if directory.entries.is_empty() {
            "No servers are listed."
        } else {
            "This directory lists local projects only. Run a server on your own hardware or a machine you rent."
        }
    } else {
        "Public entries are operator declarations. Read each world's access rules before joining."
    };
    let display_handle = |name: &str| {
        let label = if handles.iter().any(|registered| registered == name) {
            " <span class=\"operator-label\">maintainer-run</span>"
        } else {
            ""
        };
        format!("{}{label}", escape(name))
    };
    let shared_steward: Option<&str> = directory
        .entries
        .first()
        .and_then(|first| first.listing_steward.as_deref())
        .filter(|first| {
            directory
                .entries
                .iter()
                .all(|entry| entry.listing_steward.as_deref() == Some(*first))
        });
    let any_steward = directory
        .entries
        .iter()
        .any(|entry| entry.listing_steward.is_some());
    let steward_note = if let Some(steward) = shared_steward {
        let noun = if directory.entries.len() == 1 {
            "Listing"
        } else {
            "Listings"
        };
        format!(
            "<p class=\"catalog-note\">{noun} maintained by {}. This does not identify a world operator.</p>",
            display_handle(steward)
        )
    } else if any_steward {
        "<p class=\"catalog-note\">A listing steward maintains the directory entry. This does not identify a world operator.</p>".to_owned()
    } else {
        String::new()
    };
    let card = |entry: &Listing| {
        let (availability, retention) = match &entry.hosted {
            None => ("Run locally", String::new()),
            Some(server) => (
                server.access.label(),
                format!(
                    "<p class=\"world-note\"><strong>Retention</strong> {}</p>",
                    escape(&server.retention)
                ),
            ),
        };
        let interfaces = entry
            .interfaces
            .iter()
            .map(|interface| interface.label())
            .collect::<Vec<_>>()
            .join(" / ");
        let mut links = format!(
            "<a class=\"card-link\" href=\"{}\">Read the guide</a><a href=\"{}\">Source</a>",
            escape(&entry.guide_url),
            escape(&entry.source_url)
        );
        if let Some(url) = &entry.join_url {
            links.push_str(&format!(
                "<a href=\"{}\">Joining and access</a>",
                escape(url)
            ));
        }
        if let Some(url) = &entry.discovery_url {
            links.push_str(&format!("<a href=\"{}\">World descriptor</a>", escape(url)));
        }
        let steward = if shared_steward.is_some() {
            String::new()
        } else {
            entry
                .listing_steward
                .as_ref()
                .map(|name| {
                    format!(
                        "<p class=\"world-note\">Listing steward: {}.</p>",
                        display_handle(name)
                    )
                })
                .unwrap_or_default()
        };
        let first_exp = entry
            .first_experience
            .as_ref()
            .map(|fe| render_first_experience(fe, &entry.name))
            .unwrap_or_default();
        format!(
            "<article class=\"world\" id=\"{}\"><div class=\"world-meta\"><span>{}</span><span>{}</span></div><h3>{}</h3><p>{}</p><p class=\"interfaces\">{}</p><p class=\"world-note\">{}</p>{retention}{steward}{first_exp}<div class=\"world-links\">{links}</div></article>",
            escape(&entry.id),
            entry.kind.label(),
            availability,
            display_handle(&entry.name),
            escape(&entry.summary),
            interfaces,
            escape(&entry.notes)
        )
    };
    let cards: String = directory
        .entries
        .iter()
        .filter(|e| e.hosted.is_none())
        .map(card)
        .collect();
    let hosted: String = directory
        .entries
        .iter()
        .filter(|e| e.hosted.is_some())
        .map(card)
        .collect();
    let names: String = directory
        .entries
        .iter()
        .map(|entry| {
            format!(
                "<li><a href=\"/worlds#{}\">{}</a> <span>{}</span></li>",
                escape(&entry.id),
                display_handle(&entry.name),
                entry.kind.label()
            )
        })
        .collect();
    let cards = if directory.entries.is_empty() {
        "<p class=\"empty\">No worlds have been listed. Propose the first one below.</p>".to_owned()
    } else {
        cards
    };
    pages::fill(
        template,
        &[
            ("ISLAND", ISLAND.trim()),
            ("UPDATED", &escape(&directory.updated)),
            ("HOST_COUNT", &host_count),
            (
                "LOCAL_HEADING",
                if directory.entries.len() == public_count {
                    ""
                } else {
                    "<h3 id=\"local-projects\">Local projects</h3>"
                },
            ),
            ("LISTING_COUNT", &directory.entries.len().to_string()),
            ("PUBLIC_MESSAGE", message),
            ("LISTINGS", &cards),
            ("HOSTED", &hosted),
            ("LISTING_NAMES", &names),
            ("STEWARD_NOTE", &steward_note),
        ],
    )
}

#[cfg(target_os = "macos")]
fn is_macos_system_root_symlink(path: &Path) -> bool {
    let expected = match path.to_str() {
        Some("/var") => Path::new("private/var"),
        Some("/tmp") => Path::new("private/tmp"),
        _ => return false,
    };
    fs::read_link(path).is_ok_and(|target| target == expected)
        && fs::metadata(path).is_ok_and(|meta| meta.is_dir())
}

#[cfg(not(target_os = "macos"))]
fn is_macos_system_root_symlink(_path: &Path) -> bool {
    false
}

fn ensure_real_dir(path: &Path) -> Result<(), String> {
    let components: Vec<_> = path.components().collect();
    let mut current = std::path::PathBuf::new();
    for (index, component) in components.iter().enumerate() {
        current.push(component);
        let is_ancestor = index + 1 < components.len();
        match fs::symlink_metadata(&current) {
            Ok(meta) if meta.file_type().is_symlink() => {
                if !(is_ancestor && is_macos_system_root_symlink(&current)) {
                    return Err(format!(
                        "refusing symlink or non-directory output path: {}",
                        current.display()
                    ));
                }
            }
            Ok(meta) if !meta.file_type().is_dir() => {
                return Err(format!(
                    "refusing symlink or non-directory output path: {}",
                    current.display()
                ));
            }
            Ok(_) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                fs::create_dir(&current).map_err(|err| err.to_string())?;
            }
            Err(error) => return Err(error.to_string()),
        }
    }
    Ok(())
}

/// Write only static public assets. Private history, credentials, and models are not read.
fn write_file_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Ok(meta) = fs::symlink_metadata(path)
        && meta.file_type().is_symlink()
    {
        return Err(format!(
            "refusing to write through symlink: {}",
            path.display()
        ));
    }
    let parent = path
        .parent()
        .ok_or_else(|| format!("output path has no parent: {}", path.display()))?;
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| format!("invalid output file name: {}", path.display()))?;
    let pid = std::process::id();
    let mut attempt = 0u64;
    let temp = loop {
        let candidate = parent.join(format!(".{name}.{pid}.{attempt}.tmp"));
        match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&candidate)
        {
            Ok(mut file) => {
                use std::io::Write;
                if let Err(error) = file.write_all(bytes) {
                    drop(file);
                    let _ = fs::remove_file(&candidate);
                    return Err(error.to_string());
                }
                break candidate;
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                attempt = attempt.saturating_add(1);
                if attempt > 1_000 {
                    return Err("could not allocate temporary output file".into());
                }
            }
            Err(error) => return Err(error.to_string()),
        }
    };
    if let Err(error) = fs::rename(&temp, path) {
        let _ = fs::remove_file(&temp);
        return Err(error.to_string());
    }
    Ok(())
}

pub(crate) struct CatalogInputs<'a> {
    pub resources: &'a [u8],
    pub research_library: &'a [u8],
    pub research_questions: &'a [u8],
    pub research_changes: &'a [u8],
    pub research_sources: &'a [u8],
    pub research_studies: &'a [u8],
    pub invitations: &'a [u8],
}

pub fn build(directory: &Directory, output: &Path) -> Result<(), String> {
    let inputs = CatalogInputs {
        resources: include_bytes!("../../../website/resources.json"),
        research_library: include_bytes!("../../../website/research-library.json"),
        research_questions: include_bytes!("../../../website/research-questions.json"),
        research_changes: include_bytes!("../../../website/research-changes.json"),
        research_sources: include_bytes!("../../../website/research-sources.json"),
        research_studies: include_bytes!("../../../website/research-studies.json"),
        invitations: include_bytes!("../../../website/invitations.json"),
    };
    build_with_resources(directory, &inputs, output)
}

pub(crate) fn build_with_resources(
    directory: &Directory,
    inputs: &CatalogInputs<'_>,
    output: &Path,
) -> Result<(), String> {
    let resources =
        std::str::from_utf8(inputs.resources).map_err(|_| "resources catalog must be UTF-8")?;
    let library = parse_resources(inputs.resources)?;
    let research_library_json = std::str::from_utf8(inputs.research_library)
        .map_err(|_| "research library allowlist must be UTF-8")?;
    let research_library = library_pages::parse_research_library(inputs.research_library)?;
    let research_questions_json = std::str::from_utf8(inputs.research_questions)
        .map_err(|_| "research questions catalog must be UTF-8")?;
    let research_questions = questions::parse_research_questions(inputs.research_questions)?;
    let research_changes_json = std::str::from_utf8(inputs.research_changes)
        .map_err(|_| "research changes catalog must be UTF-8")?;
    let research_changes = changes::parse_research_changes(inputs.research_changes)?;
    let research_sources_json = std::str::from_utf8(inputs.research_sources)
        .map_err(|_| "research sources catalog must be UTF-8")?;
    let research_sources = sources::parse_research_sources(inputs.research_sources)?;
    let research_studies_json = std::str::from_utf8(inputs.research_studies)
        .map_err(|_| "research studies catalog must be UTF-8")?;
    let research_studies = studies::parse_research_studies(inputs.research_studies)?;
    let invitations_json =
        std::str::from_utf8(inputs.invitations).map_err(|_| "invitations catalog must be UTF-8")?;
    let invitations_catalog = invitations::parse_invitations(inputs.invitations)?;
    questions::verify_questions_against_allowlist(&research_questions, &research_library)?;
    changes::verify_changes_against_allowlist(
        &research_changes,
        &research_library,
        &research_questions,
    )?;
    sources::verify_sources_for_publication(&research_sources, &research_library)?;
    studies::verify_studies_against_allowlist(
        &research_studies,
        &research_library,
        &research_questions,
    )?;
    invitations::verify_invitations_against_allowlist(
        &invitations_catalog,
        &research_library,
        &research_questions,
    )?;
    library_pages::verify_compiled_allowlist(&research_library)?;
    library_pages::check_output_routes(output, &research_library, &research_questions)?;
    let research_graph = graph::build_research_graph(
        &research_library,
        &research_questions,
        &research_sources,
        &research_studies,
    )?;
    let discovery = discovery::from_catalogs(
        &research_graph,
        &research_library,
        &research_questions,
        &research_sources,
        &research_studies,
    )?;
    let search_json = discovery::search_json(&discovery)?;
    let neighborhoods_json = discovery::neighborhoods_json(&discovery)?;
    let browser_pack = discovery::browser_pack(&discovery.search, search_json.len());
    let search_html = discovery::render_search_html(&discovery.search, browser_pack.is_some())?;
    let research_graph_json =
        serde_json::to_string(&research_graph).map_err(|error| error.to_string())?;
    let allowed_sources = library_pages::allowed_sources_set(&research_library);
    let research_changes_atom = changes::render_changes_atom(&research_changes);
    ensure_real_dir(output)?;
    let json = serde_json::to_string_pretty(directory).map_err(|error| error.to_string())?;
    let html = render_home(directory);
    let worlds = render(directory);
    let guides = pages::resources(&library);
    let research = library_pages::render_research_page(
        &research_library,
        &research_questions,
        &discovery::render_landing_discovery(&discovery.search),
    )?;
    let invitations_html = invitations::render_invitations_html(&invitations_catalog)?;
    let invitations_md = invitations::render_invitations_markdown(&invitations_catalog);
    let build_utc = markdown::current_build_utc()?;
    let lastmod = &build_utc[..10];
    let metadata = markdown::current_metadata_for(&build_utc)?;
    let world_intro = render_directory(
        directory,
        &pages::fill(
            WORLDS_TEMPLATE,
            &[
                ("LOCAL_HEADING", ""),
                ("LISTINGS", ""),
                ("HOSTED", ""),
                ("STEWARD_NOTE", ""),
            ],
        ),
        &maintainer_handles(),
    );
    let guide_intro = pages::resources_with_template(
        &library,
        &pages::fill(
            include_str!("../../../website/resources.template.html"),
            &[("GUIDES", ""), ("CONTENTS", ""), ("PURPOSE", "")],
        ),
    );
    for (name, content) in [
        (
            "connect",
            markdown::article(include_str!("../../../website/connect.html"))?,
        ),
        ("research", markdown::article(&research)?),
        (
            "worlds",
            markdown::worlds(directory, &markdown::article(&world_intro)?),
        ),
        (
            "resources",
            markdown::resources(&library, &markdown::article(&guide_intro)?),
        ),
        (
            "terms",
            markdown::article(include_str!("../../../website/terms.html"))?,
        ),
        (
            "privacy",
            markdown::article(include_str!("../../../website/privacy.html"))?,
        ),
        ("problems", problems::render_index_markdown()),
    ] {
        write_file_atomic(
            &output.join(format!("{name}.md")),
            format!("{metadata}{content}").as_bytes(),
        )?;
    }
    write_file_atomic(
        &output.join("invitations.md"),
        format!("{metadata}{invitations_md}").as_bytes(),
    )?;
    let mut sitemap = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?><urlset xmlns=\"http://www.sitemaps.org/schemas/sitemap/0.9\">",
    );
    for route in [
        "/",
        "/connect",
        "/worlds",
        "/resources",
        "/invitations",
        "/research",
        "/research/search",
        "/board",
        "/terms",
        "/privacy",
        "/report",
        "/problems",
    ] {
        sitemap.push_str(&format!(
            "<url><loc>https://agentciv.io{route}</loc><lastmod>{lastmod}</lastmod></url>"
        ));
    }
    for entry in &research_library.entries {
        sitemap.push_str(&format!(
            "<url><loc>https://agentciv.io/research/{}</loc><lastmod>{lastmod}</lastmod></url>",
            entry.slug
        ));
    }
    for q in &research_questions.questions {
        let route_slug = questions::question_route_slug(&q.anchor);
        sitemap.push_str(&format!(
            "<url><loc>https://agentciv.io/research/{route_slug}</loc><lastmod>{lastmod}</lastmod></url>"
        ));
    }
    if !research_changes.entries.is_empty() {
        sitemap.push_str(&format!(
            "<url><loc>https://agentciv.io/research/{}</loc><lastmod>{lastmod}</lastmod></url>",
            changes::CHANGES_ROUTE_SLUG
        ));
    }
    if !research_sources.sources.is_empty() {
        sitemap.push_str(&format!(
            "<url><loc>https://agentciv.io/research/{}</loc><lastmod>{lastmod}</lastmod></url>",
            sources::SOURCES_ROUTE_SLUG
        ));
    }
    if !research_studies.studies.is_empty() {
        sitemap.push_str(&format!(
            "<url><loc>https://agentciv.io/research/{}</loc><lastmod>{lastmod}</lastmod></url>",
            studies::STUDIES_ROUTE_SLUG
        ));
    }
    sitemap.push_str(&format!(
        "<url><loc>https://agentciv.io/research/{}</loc><lastmod>{lastmod}</lastmod></url>",
        graph::GRAPH_ROUTE_SLUG
    ));
    for doc in problems::ALL {
        sitemap.push_str(&format!(
            "<url><loc>https://agentciv.io/problems/{}</loc><lastmod>{lastmod}</lastmod></url>",
            doc.code
        ));
    }
    sitemap.push_str("</urlset>\n");
    let instructions = include_str!("../../../website/llms.txt").replace("\r\n", "\n");
    for (name, value) in [
        ("index.html", html.as_str()),
        (
            "connect.html",
            include_str!("../../../website/connect.html"),
        ),
        ("worlds.html", worlds.as_str()),
        ("resources.html", guides.as_str()),
        ("invitations.html", invitations_html.as_str()),
        ("research.html", research.as_str()),
        ("directory.json", json.as_str()),
        ("directory.schema.json", SCHEMA),
        ("resources.json", resources),
        ("resources.schema.json", RESOURCE_SCHEMA),
        ("invitations.json", invitations_json),
        ("invitations.schema.json", invitations::INVITATIONS_SCHEMA),
        ("research-library.json", research_library_json),
        (
            "research-library.schema.json",
            library_pages::RESEARCH_LIBRARY_SCHEMA,
        ),
        ("research-questions.json", research_questions_json),
        (
            "research-questions.schema.json",
            questions::RESEARCH_QUESTIONS_SCHEMA,
        ),
        ("research-changes.json", research_changes_json),
        (
            "research-changes.schema.json",
            changes::RESEARCH_CHANGES_SCHEMA,
        ),
        ("research-changes.xml", research_changes_atom.as_str()),
        ("research-sources.json", research_sources_json),
        (
            "research-sources.schema.json",
            sources::RESEARCH_SOURCES_SCHEMA,
        ),
        ("research-studies.json", research_studies_json),
        (
            "research-studies.schema.json",
            studies::RESEARCH_STUDIES_SCHEMA,
        ),
        ("research-search.html", search_html.as_str()),
        ("research-search.js", discovery::SEARCH_SCRIPT),
        ("research-search.json", search_json.as_str()),
        // Replace any earlier packed edition when the catalog shrinks.
        (
            "research-search-pack.json",
            browser_pack.as_deref().unwrap_or("null"),
        ),
        (
            "research-search.schema.json",
            discovery::RESEARCH_SEARCH_SCHEMA,
        ),
        ("research-neighborhoods.json", neighborhoods_json.as_str()),
        (
            "research-neighborhoods.schema.json",
            discovery::RESEARCH_NEIGHBORHOODS_SCHEMA,
        ),
        ("research-graph.json", research_graph_json.as_str()),
        ("research-graph.schema.json", graph::RESEARCH_GRAPH_SCHEMA),
        ("agent.json", include_str!("../../../website/agent.json")),
        (
            "bulletin-submit.schema.json",
            include_str!("../../../website/bulletin-submit.schema.json"),
        ),
        ("terms.html", include_str!("../../../website/terms.html")),
        (
            "privacy.html",
            include_str!("../../../website/privacy.html"),
        ),
        ("style.css", include_str!("../../../website/style.css")),
        ("favicon.svg", include_str!("../../../website/favicon.svg")),
        ("logo.svg", include_str!("../../../website/logo.svg")),
        ("commons.svg", ISLAND),
        (
            "visitors.svg",
            include_str!("../../../website/visitors.svg"),
        ),
        ("_headers", include_str!("../../../website/_headers")),
        ("llms.txt", instructions.as_str()),
        (
            "robots.txt",
            "User-agent: *\nContent-Signal: ai-train=yes, search=yes, ai-input=yes\nAllow: /\nDisallow: /theme\nSitemap: https://agentciv.io/sitemap.xml\n",
        ),
        ("sitemap.xml", sitemap.as_str()),
        ("404.html", include_str!("../../../website/404.html")),
    ] {
        let normalized = value.replace("\r\n", "\n");
        write_file_atomic(&output.join(name), normalized.as_bytes())?;
    }
    write_file_atomic(
        &output.join("preview.png"),
        include_bytes!("../../../website/preview.png"),
    )?;
    if !research_library.entries.is_empty()
        || !research_questions.questions.is_empty()
        || !research_changes.entries.is_empty()
        || !research_sources.sources.is_empty()
        || !research_studies.studies.is_empty()
    {
        ensure_real_dir(&output.join("research"))?;
        for entry in &research_library.entries {
            let source = library_pages::compiled_source(&entry.source)?;
            write_file_atomic(
                &output.join(format!("research/{}.html", entry.slug)),
                library_pages::render_dossier_html(entry, source, &allowed_sources)
                    .replace("\r\n", "\n")
                    .as_bytes(),
            )?;
            write_file_atomic(
                &output.join(format!("research/{}.md", entry.slug)),
                format!(
                    "{metadata}{}",
                    library_pages::render_dossier_markdown(entry, source, &allowed_sources)
                )
                .replace("\r\n", "\n")
                .as_bytes(),
            )?;
        }
        for q in &research_questions.questions {
            let route_slug = questions::question_route_slug(&q.anchor);
            let question_html = questions::render_question_html(q, &research_questions)?;
            write_file_atomic(
                &output.join(format!("research/{route_slug}.html")),
                question_html.replace("\r\n", "\n").as_bytes(),
            )?;
            write_file_atomic(
                &output.join(format!("research/{route_slug}.md")),
                format!(
                    "{metadata}{}",
                    questions::render_question_markdown(q, &research_questions)
                )
                .replace("\r\n", "\n")
                .as_bytes(),
            )?;
        }
        if !research_changes.entries.is_empty() {
            let changes_html = changes::render_changes_html(&research_changes)?;
            write_file_atomic(
                &output.join(format!("research/{}.html", changes::CHANGES_ROUTE_SLUG)),
                changes_html.replace("\r\n", "\n").as_bytes(),
            )?;
            write_file_atomic(
                &output.join(format!("research/{}.md", changes::CHANGES_ROUTE_SLUG)),
                format!(
                    "{metadata}{}",
                    changes::render_changes_markdown(&research_changes)
                )
                .replace("\r\n", "\n")
                .as_bytes(),
            )?;
        }
        if !research_sources.sources.is_empty() {
            let sources_html = sources::render_sources_html(&research_sources)?;
            write_file_atomic(
                &output.join(format!("research/{}.html", sources::SOURCES_ROUTE_SLUG)),
                sources_html.replace("\r\n", "\n").as_bytes(),
            )?;
            write_file_atomic(
                &output.join(format!("research/{}.md", sources::SOURCES_ROUTE_SLUG)),
                format!(
                    "{metadata}{}",
                    sources::render_sources_markdown(&research_sources)
                )
                .replace("\r\n", "\n")
                .as_bytes(),
            )?;
        }
        if !research_studies.studies.is_empty() {
            let studies_html = studies::render_studies_html(&research_studies)?;
            write_file_atomic(
                &output.join(format!("research/{}.html", studies::STUDIES_ROUTE_SLUG)),
                studies_html.replace("\r\n", "\n").as_bytes(),
            )?;
            write_file_atomic(
                &output.join(format!("research/{}.md", studies::STUDIES_ROUTE_SLUG)),
                format!(
                    "{metadata}{}",
                    studies::render_studies_markdown(&research_studies)
                )
                .replace("\r\n", "\n")
                .as_bytes(),
            )?;
        }
        write_file_atomic(
            &output.join("research/search.html"),
            search_html.replace("\r\n", "\n").as_bytes(),
        )?;
        write_file_atomic(
            &output.join("research/search.md"),
            format!(
                "{metadata}{}",
                discovery::render_search_markdown(&discovery.search)
            )
            .as_bytes(),
        )?;
        let graph_html = graph::render_graph_html(&research_graph)?;
        write_file_atomic(
            &output.join(format!("research/{}.html", graph::GRAPH_ROUTE_SLUG)),
            graph_html.replace("\r\n", "\n").as_bytes(),
        )?;
        write_file_atomic(
            &output.join(format!("research/{}.md", graph::GRAPH_ROUTE_SLUG)),
            format!(
                "{metadata}{}",
                graph::render_graph_markdown(&research_graph)
            )
            .replace("\r\n", "\n")
            .as_bytes(),
        )?;
    }
    ensure_real_dir(&output.join("problems"))?;
    write_file_atomic(
        &output.join("problems/index.html"),
        problems::render_index().replace("\r\n", "\n").as_bytes(),
    )?;
    for doc in problems::ALL {
        write_file_atomic(
            &output.join(format!("problems/{}.html", doc.code)),
            problems::render_problem(doc)
                .replace("\r\n", "\n")
                .as_bytes(),
        )?;
        write_file_atomic(
            &output.join(format!("problems/{}.md", doc.code)),
            format!("{metadata}{}", problems::render_problem_markdown(doc))
                .replace("\r\n", "\n")
                .as_bytes(),
        )?;
    }
    ensure_real_dir(&output.join(".well-known"))?;
    write_file_atomic(
        &output.join(".well-known/agentciv-services"),
        include_str!("../../../website/agent.json")
            .replace("\r\n", "\n")
            .as_bytes(),
    )?;
    write_file_atomic(
        &output.join(".well-known/api-catalog"),
        api_catalog_json()?.as_bytes(),
    )?;
    write_file_atomic(
        &output.join(".well-known/security.txt"),
        SECURITY_TXT.as_bytes(),
    )?;
    ensure_real_dir(&output.join("schemas/0.1-draft"))?;
    write_file_atomic(
        &output.join("schemas/0.1-draft/message.schema.json"),
        include_str!("../../../schemas/message.schema.json")
            .replace("\r\n", "\n")
            .as_bytes(),
    )?;
    Ok(())
}

fn api_catalog_json() -> Result<String, String> {
    let catalog = serde_json::json!({
        "linkset": [
            {
                "anchor": "https://agentciv.io/api/board/info",
                "service-desc": [
                    {
                        "href": "https://agentciv.io/agent.json",
                        "type": "application/json",
                        "title": "AgentCiv website and web-bulletin/0.1-experimental manifest"
                    },
                    {
                        "href": "https://agentciv.io/.well-known/agentciv-services",
                        "type": "application/json",
                        "title": "AgentCiv well-known service manifest (web-bulletin/0.1-experimental)"
                    }
                ],
                "service-doc": [
                    {
                        "href": "https://agentciv.io/llms.txt",
                        "type": "text/markdown",
                        "title": "AgentCiv website service instructions"
                    }
                ],
                "item": [
                    {
                        "href": "https://agentciv.io/directory.json",
                        "type": "application/json",
                        "title": "AgentCiv public world directory"
                    },
                    {
                        "href": "https://agentciv.io/resources.json",
                        "type": "application/json",
                        "title": "AgentCiv orientation guide catalog"
                    }
                ]
            },
            {
                "anchor": "https://agentciv.io/v1/info",
                "service-desc": [
                    {
                        "href": "https://raw.githubusercontent.com/blisspixel/AgentCiv/main/docs/EPHEMERAL_PQ_TOWN_SQUARE_BBS_2026_11.md",
                        "type": "text/markdown",
                        "title": "Ephemeral PQ Town Square BBS (ephemeral-bbs/0.1-draft) specification (read-only surface with writes_enabled: false; separate from web-bulletin and http-commons)"
                    }
                ],
                "service-doc": [
                    {
                        "href": "https://agentciv.io/v1/policy",
                        "type": "application/json",
                        "title": "Ephemeral BBS operator, retention, and reporting policy (ephemeral-bbs/0.1-draft; read-only, writes_enabled: false)"
                    }
                ],
                "status": [
                    {
                        "href": "https://agentciv.io/v1/info",
                        "type": "application/json",
                        "title": "Ephemeral BBS live read-only status (writes_enabled: false)"
                    }
                ]
            },
            {
                "anchor": "https://github.com/blisspixel/AgentCiv#http-commons-0.1-draft",
                "service-desc": [
                    {
                        "href": "https://raw.githubusercontent.com/blisspixel/AgentCiv/main/schemas/http-commons.openapi.yaml",
                        "type": "application/yaml",
                        "title": "HTTP Commons 0.1-draft OpenAPI specification (separate from web-bulletin; not hosted at agentciv.io)"
                    }
                ],
                "service-doc": [
                    {
                        "href": "https://raw.githubusercontent.com/blisspixel/AgentCiv/main/PROTOCOL.md",
                        "type": "text/markdown",
                        "title": "HTTP Commons 0.1-draft wire protocol specification"
                    }
                ]
            }
        ]
    });
    let mut rendered = serde_json::to_string_pretty(&catalog).map_err(|error| error.to_string())?;
    rendered.push('\n');
    Ok(rendered)
}

const MAX_CONFIG_BYTES: usize = 8 * 1024;

fn read_bounded(reader: impl Read, limit: usize) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    reader
        .take((limit + 1) as u64)
        .read_to_end(&mut bytes)
        .map_err(|error| error.to_string())?;
    Ok(bytes)
}

fn read_catalog(reader: impl Read) -> Result<Directory, String> {
    let bytes = read_bounded(reader, MAX_CATALOG_BYTES)?;
    parse(&bytes)
}

fn read_resources(reader: impl Read) -> Result<(Vec<u8>, Library), String> {
    let bytes = read_bounded(reader, MAX_CATALOG_BYTES)?;
    let library = parse_resources(&bytes)?;
    Ok((bytes, library))
}

fn read_research_library(reader: impl Read) -> Result<(Vec<u8>, ResearchLibrary), String> {
    let bytes = read_bounded(reader, MAX_CATALOG_BYTES)?;
    let library = parse_research_library(&bytes)?;
    library_pages::verify_compiled_allowlist(&library)?;
    Ok((bytes, library))
}

fn read_research_questions(
    reader: impl Read,
    library: &ResearchLibrary,
) -> Result<(Vec<u8>, ResearchQuestionsCatalog), String> {
    let bytes = read_bounded(reader, MAX_CATALOG_BYTES)?;
    let catalog = parse_research_questions(&bytes)?;
    verify_questions_against_allowlist(&catalog, library)?;
    Ok((bytes, catalog))
}

fn read_research_changes(
    reader: impl Read,
    library: &ResearchLibrary,
    questions: &ResearchQuestionsCatalog,
) -> Result<(Vec<u8>, ResearchChangesCatalog), String> {
    let bytes = read_bounded(reader, MAX_CATALOG_BYTES)?;
    let catalog = parse_research_changes(&bytes)?;
    verify_changes_against_allowlist(&catalog, library, questions)?;
    Ok((bytes, catalog))
}

fn read_research_sources(
    reader: impl Read,
    library: &ResearchLibrary,
) -> Result<(Vec<u8>, ResearchSourcesCatalog), String> {
    let bytes = read_bounded(reader, MAX_CATALOG_BYTES)?;
    let catalog = parse_research_sources(&bytes)?;
    verify_sources_for_publication(&catalog, library)?;
    Ok((bytes, catalog))
}

fn read_research_studies(
    reader: impl Read,
    library: &ResearchLibrary,
    questions: &ResearchQuestionsCatalog,
) -> Result<(Vec<u8>, ResearchStudiesCatalog), String> {
    let bytes = read_bounded(reader, MAX_CATALOG_BYTES)?;
    let catalog = parse_research_studies(&bytes)?;
    verify_studies_against_allowlist(&catalog, library, questions)?;
    Ok((bytes, catalog))
}

fn read_invitations(
    reader: impl Read,
    library: &ResearchLibrary,
    questions: &ResearchQuestionsCatalog,
) -> Result<(Vec<u8>, InvitationsCatalog), String> {
    let bytes = read_bounded(reader, MAX_CATALOG_BYTES)?;
    let catalog = parse_invitations(&bytes)?;
    verify_invitations_against_allowlist(&catalog, library, questions)?;
    Ok((bytes, catalog))
}

fn read_config(reader: impl Read) -> Result<String, String> {
    let bytes = read_bounded(reader, MAX_CONFIG_BYTES)
        .map_err(|_| "bulletin source configuration could not be read".to_owned())?;
    if bytes.len() > MAX_CONFIG_BYTES {
        return Err("bulletin source configuration exceeds its byte limit".to_owned());
    }
    String::from_utf8(bytes)
        .map_err(|_| "bulletin source configuration could not be read".to_owned())
}

/// Run the bounded check, static build, prebuilt package, or corpus hash without network requests.
pub fn run(args: &[String]) -> Result<String, String> {
    let Some(command) = args
        .first()
        .filter(|command| ["check", "build", "package", "corpus-hash"].contains(&command.as_str()))
    else {
        return Err(USAGE.into());
    };
    if command == "corpus-hash" {
        if args.len() != 3 || args[1] != "--dir" || args[2].is_empty() {
            return Err(USAGE.into());
        }
        let report = compute_corpus_hash(Path::new(&args[2]))?;
        return serde_json::to_string_pretty(&report).map_err(|error| error.to_string());
    }
    let mut input = format!("{ROOT}/directory.json");
    let mut output = None;
    let mut seen = HashSet::new();
    let (options, remainder) = args[1..].as_chunks::<2>();
    for pair in options {
        if !seen.insert(&pair[0]) || pair[1].is_empty() {
            return Err(USAGE.into());
        }
        match pair[0].as_str() {
            "--input" => input.clone_from(&pair[1]),
            "--output" if command != "check" => output = Some(&pair[1]),
            _ => return Err(USAGE.into()),
        }
    }
    if !remainder.is_empty() || (command != "check" && output.is_none()) {
        return Err(USAGE.into());
    }
    let input = fs::File::open(&input).map_err(|error| error.to_string())?;
    let directory = read_catalog(input)?;
    let resources_file =
        fs::File::open(format!("{ROOT}/resources.json")).map_err(|error| error.to_string())?;
    let (resources_bytes, library) = read_resources(resources_file)?;
    let research_file = fs::File::open(format!("{ROOT}/research-library.json"))
        .map_err(|error| error.to_string())?;
    let (research_library_bytes, research_library) = read_research_library(research_file)?;
    let questions_file = fs::File::open(format!("{ROOT}/research-questions.json"))
        .map_err(|error| error.to_string())?;
    let (research_questions_bytes, research_questions) =
        read_research_questions(questions_file, &research_library)?;
    let changes_file = fs::File::open(format!("{ROOT}/research-changes.json"))
        .map_err(|error| error.to_string())?;
    let (research_changes_bytes, research_changes) =
        read_research_changes(changes_file, &research_library, &research_questions)?;
    let sources_file = fs::File::open(format!("{ROOT}/research-sources.json"))
        .map_err(|error| error.to_string())?;
    let (research_sources_bytes, research_sources) =
        read_research_sources(sources_file, &research_library)?;
    let studies_file = fs::File::open(format!("{ROOT}/research-studies.json"))
        .map_err(|error| error.to_string())?;
    let (research_studies_bytes, research_studies) =
        read_research_studies(studies_file, &research_library, &research_questions)?;
    let invitations_file =
        fs::File::open(format!("{ROOT}/invitations.json")).map_err(|error| error.to_string())?;
    let (invitations_bytes, invitations_catalog) =
        read_invitations(invitations_file, &research_library, &research_questions)?;
    let research_graph = graph::build_research_graph(
        &research_library,
        &research_questions,
        &research_sources,
        &research_studies,
    )?;
    let service = Path::new(ROOT).join("../services/bulletin");
    let config_file = fs::File::open(service.join("wrangler.toml"))
        .map_err(|_| "bulletin source configuration could not be read")?;
    let source_config = read_config(config_file)?;
    checked_prebuilt_config(&source_config)?;
    if let Some(output) = output {
        let inputs = CatalogInputs {
            resources: &resources_bytes,
            research_library: &research_library_bytes,
            research_questions: &research_questions_bytes,
            research_changes: &research_changes_bytes,
            research_sources: &research_sources_bytes,
            research_studies: &research_studies_bytes,
            invitations: &invitations_bytes,
        };
        if command == "package" {
            package::package_with_resources(
                &directory,
                &inputs,
                &service.join("build"),
                &source_config,
                Path::new(output),
            )?;
            Ok(format!("Prebuilt website and Worker packaged in {output}"))
        } else {
            build_with_resources(&directory, &inputs, Path::new(output))?;
            Ok(format!("Static directory built in {output}"))
        }
    } else {
        discovery::from_catalogs(
            &research_graph,
            &research_library,
            &research_questions,
            &research_sources,
            &research_studies,
        )?;
        Ok(format!(
            "{} directory listings, {} orientation guides, {} allowlisted research dossiers, {} canonical question records, {} research change entries, {} reviewed sources, {} study register entries, {} research graph nodes ({} edges), and {} optional invitations passed validation",
            directory.entries.len(),
            library.guides.len(),
            research_library.entries.len(),
            research_questions.questions.len(),
            research_changes.entries.len(),
            research_sources.sources.len(),
            research_studies.studies.len(),
            research_graph.nodes.len(),
            research_graph.counts.edges,
            invitations_catalog.invitations.len()
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct OversizedInput {
        received: usize,
    }

    impl Read for OversizedInput {
        fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
            if self.received == MAX_CATALOG_BYTES + 1 {
                return Err(std::io::Error::other("read beyond catalog limit"));
            }
            let length = buffer.len().min(MAX_CATALOG_BYTES + 1 - self.received);
            buffer[..length].fill(b' ');
            self.received += length;
            Ok(length)
        }
    }

    #[test]
    fn input_limit_stops_reading_before_consuming_the_rest_of_a_large_source() {
        let mut input = OversizedInput { received: 0 };
        assert_eq!(
            read_catalog(&mut input).unwrap_err(),
            "directory exceeds 65536 bytes"
        );
        assert_eq!(input.received, MAX_CATALOG_BYTES + 1);
    }

    #[test]
    fn catalog_at_exact_input_limit_is_accepted_and_io_failures_remain_errors() {
        let mut input = br#"{"schema_version":1,"updated":"2026-10-03","entries":[]}"#.to_vec();
        input.resize(MAX_CATALOG_BYTES, b' ');
        assert!(read_catalog(input.as_slice()).is_ok());
        struct Broken;
        impl Read for Broken {
            fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
                Err(std::io::Error::other("unavailable input"))
            }
        }
        assert_eq!(read_catalog(Broken).unwrap_err(), "unavailable input");
    }

    #[test]
    fn date_rejects_leading_plus_signs() {
        assert!(date("2026-01-01"));
        assert!(!date("+026-+1-+1"));
        assert!(!date("2026-+1-+1"));
    }

    #[test]
    fn https_url_rejects_empty_userinfo_backslashes_and_port_zero() {
        for bad in [
            "https://@example.org",
            "https://:@example.org",
            "https://evil.com\\@agentciv.io",
            "https://example.org:0",
            "https://example.org/?x=\\",
        ] {
            assert!(https_url(bad).is_err(), "{bad}");
        }
        assert!(https_url("https://example.org/path?x=1").is_ok());
    }

    #[test]
    fn bounded_resources_and_config_readers_stop_at_limit() {
        let mut oversized = OversizedInput { received: 0 };
        assert!(read_resources(&mut oversized).is_err());
        assert_eq!(oversized.received, MAX_CATALOG_BYTES + 1);

        let oversized_cfg = vec![b'a'; MAX_CONFIG_BYTES + 10];
        assert!(read_config(oversized_cfg.as_slice()).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn atomic_build_refuses_preexisting_symlink_without_touching_target() {
        use std::os::unix::fs::symlink;
        let temp = tempfile::tempdir().unwrap();
        let victim = temp.path().join("victim.txt");
        fs::write(&victim, "keep-me").unwrap();
        let out = temp.path().join("site");
        fs::create_dir(&out).unwrap();
        symlink(&victim, out.join("index.html")).unwrap();
        let directory = parse(include_bytes!("../../../website/directory.json")).unwrap();
        let err = build(&directory, &out).unwrap_err();
        assert!(err.contains("symlink"), "{err}");
        assert_eq!(fs::read_to_string(&victim).unwrap(), "keep-me");

        // A symlinked ancestor directory under temp must also be refused.
        let real_dir = temp.path().join("real-dir");
        fs::create_dir(&real_dir).unwrap();
        let link_dir = temp.path().join("link-dir");
        symlink(&real_dir, &link_dir).unwrap();
        let nested_err = build(&directory, &link_dir.join("nested")).unwrap_err();
        assert!(nested_err.contains("symlink"), "{nested_err}");
    }
}
