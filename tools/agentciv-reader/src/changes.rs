//! Optional ordered change stream (`events.changes`, `GET /changes`) client (`#539`).
//!
//! Fetches discovery anonymously without sending credentials, reads bounded change pages with
//! `Cache-Control: no-store`, validates entries against `schemas/change-page.schema.json` and
//! `schemas/event.schema.json`, and preserves exact original UTF-8 event JSON spans.

use crate::http::{Config, endpoint, fetch_http};
use crate::{Error, Result, Traversal, peers::fetch::loopback_client, reflected};
use agentciv_archive::{MAX_INPUT_BYTES, parse_unique, validate_event};
use serde::{Deserialize, Serialize};
use serde_json::{Value, value::RawValue};
use std::collections::BTreeSet;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ChangeEntry {
    pub change: String,
    pub changed_at: String,
    pub event_id: String,
    pub sequence: u64,
    pub kind: String,
    pub actor: Option<String>,
    pub event_json: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ChangesReport {
    pub pages: usize,
    pub entries: usize,
    pub recorded: usize,
    pub withdrawn: usize,
    pub redacted: usize,
    pub response_bytes: usize,
    pub reached_end: bool,
    pub scope: &'static str,
    pub copying_permission: &'static str,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ChangesResult {
    pub world: String,
    pub changes: Vec<ChangeEntry>,
    pub next_cursor: String,
    pub report: ChangesReport,
}

#[derive(Deserialize)]
struct RawChangePage {
    changes: Vec<RawChangeItem>,
}

#[derive(Deserialize)]
struct RawChangeItem {
    change: String,
    changed_at: String,
    event: Box<RawValue>,
}

const CHANGE_SCHEMAS: &[&str] = &[
    include_str!("../../../schemas/world.schema.json"),
    include_str!("../../../schemas/change-page.schema.json"),
    include_str!("../../../schemas/event.schema.json"),
    include_str!("../../../schemas/message.schema.json"),
];

fn change_validators() -> &'static (jsonschema::Validator, jsonschema::Validator) {
    static VALIDATORS: OnceLock<(jsonschema::Validator, jsonschema::Validator)> = OnceLock::new();
    VALIDATORS.get_or_init(|| {
        let schemas: Vec<Value> = CHANGE_SCHEMAS
            .iter()
            .map(|source| serde_json::from_str(source).expect("bundled schema parses"))
            .collect();
        let mut builder = jsonschema::Registry::new();
        for schema in &schemas {
            builder = builder
                .add(schema["$id"].as_str().expect("schema id"), schema.clone())
                .expect("bundled schema registers");
        }
        let registry = builder.prepare().expect("bundled registry prepares");
        let build = |schema: &Value| {
            jsonschema::options()
                .with_registry(&registry)
                .should_validate_formats(true)
                .build(schema)
                .expect("bundled schema compiles")
        };
        (build(&schemas[0]), build(&schemas[1]))
    })
}

fn integer(value: &Value) -> Option<u64> {
    value.as_u64().or_else(|| {
        value
            .as_f64()
            .filter(|value| value.is_finite() && *value >= 0.0 && value.fract() == 0.0)
            .map(|value| value as u64)
    })
}

fn valid_cursor(value: &str) -> bool {
    !value.is_empty() && value.len() <= 8192 && !value.chars().any(char::is_control)
}

/// Read the ordered change stream from a loopback host starting optionally after `after`.
pub fn read_changes(config: &Config, after: Option<&str>) -> Result<ChangesResult> {
    let origin = config.validate()?;
    if after.is_some_and(|cursor| !valid_cursor(cursor)) {
        return Err(Error::InvalidResume);
    }
    let deadline = Instant::now() + Duration::from_secs(config.budgets.seconds);
    let client = loopback_client(Duration::from_secs(config.budgets.seconds))?;
    let discovery_url = origin
        .join("/.well-known/agentciv")
        .map_err(|_| Error::InvalidOrigin)?;
    let allowance = config
        .budgets
        .max_response_bytes
        .min(config.budgets.max_total_bytes);
    let (_, discovery_bytes) = fetch_http(
        &client,
        discovery_url,
        None,
        deadline,
        allowance,
        false,
        &[],
    )
    .map_err(|error| {
        if error == Error::ResponseLimit && allowance < config.budgets.max_response_bytes {
            Error::TotalLimit
        } else {
            error
        }
    })?;
    let raw_discovery = std::str::from_utf8(&discovery_bytes).map_err(|_| Error::InvalidUtf8)?;
    let discovery = parse_unique(raw_discovery).map_err(|_| Error::InvalidJson)?;
    if reflected(raw_discovery, &discovery, Some(&config.token)) {
        return Err(Error::CredentialReflection);
    }
    let (world_validator, page_validator) = change_validators();
    if !world_validator.is_valid(&discovery) || discovery["id"] != config.world {
        return Err(Error::InvalidDiscovery);
    }
    for value in discovery["endpoints"]
        .as_object()
        .ok_or(Error::InvalidDiscovery)?
        .values()
    {
        endpoint(value.as_str().ok_or(Error::InvalidEndpoint)?, &origin)?;
    }
    let advertises_changes = discovery["capabilities"]
        .as_array()
        .is_some_and(|items| items.iter().any(|item| item == "events.changes"));
    let changes_endpoint = discovery["endpoints"]
        .get("changes")
        .and_then(Value::as_str);
    if !advertises_changes || changes_endpoint.is_none() {
        return Err(Error::ChangesUnsupported);
    }
    let changes_url = endpoint(changes_endpoint.unwrap_or_default(), &origin)?;
    if changes_url.query_pairs().any(|(key, _)| key == "after") {
        return Err(Error::InvalidEndpoint);
    }

    let mut total_bytes = discovery_bytes.len();
    let mut cursor = after.map(str::to_owned);
    let mut seen_cursors = BTreeSet::new();
    if let Some(initial) = &cursor {
        seen_cursors.insert(initial.clone());
    }
    let mut entries = Vec::new();
    let mut recorded = 0usize;
    let mut withdrawn = 0usize;
    let mut redacted = 0usize;

    for pages in 1..=config.budgets.max_pages {
        let remaining_total = config
            .budgets
            .max_total_bytes
            .checked_sub(total_bytes)
            .filter(|left| *left > 0)
            .ok_or(Error::TotalLimit)?;
        let allowance = config.budgets.max_response_bytes.min(remaining_total);
        let mut url = changes_url.clone();
        if let Some(after_cursor) = &cursor {
            url.query_pairs_mut().append_pair("after", after_cursor);
        }
        let (status, body) = fetch_http(
            &client,
            url,
            Some(&config.token),
            deadline,
            allowance,
            true,
            &[400, 410, 429],
        )
        .map_err(|error| {
            if error == Error::ResponseLimit && allowance < config.budgets.max_response_bytes {
                Error::TotalLimit
            } else {
                error
            }
        })?;
        match status {
            200 => {}
            400 => return Err(Error::InvalidCursor),
            410 => return Err(Error::CursorExpired),
            429 => return Err(Error::CursorCapacity),
            _ => return Err(Error::Http),
        }
        total_bytes += body.len();

        let raw = std::str::from_utf8(&body).map_err(|_| Error::InvalidUtf8)?;
        let page = parse_unique(raw).map_err(|_| Error::InvalidJson)?;
        if reflected(raw, &page, Some(&config.token)) {
            return Err(Error::CredentialReflection);
        }
        if !page_validator.is_valid(&page) || page["world"] != config.world {
            return Err(Error::InvalidChangePage);
        }
        let raw_page: RawChangePage =
            serde_json::from_str(raw).map_err(|_| Error::InvalidChangePage)?;
        for item in raw_page.changes {
            if entries.len() == config.budgets.max_events {
                return Err(Error::EventLimit);
            }
            let event_json = item.event.get();
            if event_json.len() > config.budgets.max_record_bytes {
                return Err(Error::RecordLimit);
            }
            let event =
                validate_event(event_json, &config.world).map_err(|_| Error::InvalidChangePage)?;
            let is_tombstone = matches!(item.change.as_str(), "withdrawn" | "redacted");
            if is_tombstone && !event["body"].as_object().is_some_and(|b| b.is_empty()) {
                return Err(Error::InvalidChangePage);
            }
            match item.change.as_str() {
                "recorded" => recorded += 1,
                "withdrawn" => withdrawn += 1,
                "redacted" => redacted += 1,
                _ => return Err(Error::InvalidChangePage),
            }
            let event_id = event["id"]
                .as_str()
                .ok_or(Error::InvalidChangePage)?
                .to_owned();
            let sequence = integer(&event["sequence"]).ok_or(Error::InvalidChangePage)?;
            let kind = event["kind"]
                .as_str()
                .ok_or(Error::InvalidChangePage)?
                .to_owned();
            let actor = event["actor"].as_str().map(str::to_owned);
            entries.push(ChangeEntry {
                change: item.change,
                changed_at: item.changed_at,
                event_id,
                sequence,
                kind,
                actor,
                event_json: event_json.to_owned(),
            });
        }

        let next = page["next_cursor"]
            .as_str()
            .filter(|value| valid_cursor(value))
            .ok_or(Error::InvalidChangePage)?
            .to_owned();
        let has_more = page["has_more"].as_bool().ok_or(Error::InvalidChangePage)?;
        let reached_end = !has_more;
        if Instant::now() >= deadline {
            return Err(Error::Deadline);
        }
        if reached_end || config.traversal == Traversal::FirstPage {
            return Ok(ChangesResult {
                world: config.world.clone(),
                changes: entries,
                next_cursor: next,
                report: ChangesReport {
                    pages,
                    entries: recorded + withdrawn + redacted,
                    recorded,
                    withdrawn,
                    redacted,
                    response_bytes: total_bytes,
                    reached_end,
                    scope: "changes_read_only",
                    copying_permission: "not_granted",
                },
            });
        }
        if !seen_cursors.insert(next.clone()) {
            return Err(Error::CursorConflict);
        }
        cursor = Some(next);
    }

    Err(Error::PageLimit)
}

/// Resume reading changes after the saved `next_cursor` in a prior `ChangesResult` JSON document.
pub fn resume_changes(config: &Config, previous_json: &str) -> Result<ChangesResult> {
    config.validate()?;
    if previous_json.len() > MAX_INPUT_BYTES {
        return Err(Error::InputLimit);
    }
    let previous = parse_unique(previous_json).map_err(|_| Error::InvalidResume)?;
    if reflected(previous_json, &previous, Some(&config.token)) {
        return Err(Error::InvalidResume);
    }
    if previous.get("world").and_then(Value::as_str) != Some(config.world.as_str()) {
        return Err(Error::InvalidResume);
    }
    let cursor = previous
        .get("next_cursor")
        .and_then(Value::as_str)
        .filter(|value| valid_cursor(value))
        .ok_or(Error::InvalidResume)?;
    read_changes(config, Some(cursor))
}
