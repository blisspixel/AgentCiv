//! JSON Schema checks for submitted messages. Schemas in the repository stay authoritative.

use serde::de::{self, MapAccess, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer};
use serde_json::{Map, Number, Value, value::RawValue};
use std::collections::BTreeMap;
use std::fmt;
use std::sync::OnceLock;

struct UniqueJson(Value);

impl<'de> Deserialize<'de> for UniqueJson {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct JsonVisitor;
        impl<'de> Visitor<'de> for JsonVisitor {
            type Value = UniqueJson;
            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("JSON without duplicate object keys")
            }
            fn visit_bool<E: de::Error>(self, value: bool) -> Result<UniqueJson, E> {
                Ok(UniqueJson(Value::Bool(value)))
            }
            fn visit_i64<E: de::Error>(self, value: i64) -> Result<UniqueJson, E> {
                Ok(UniqueJson(Value::Number(value.into())))
            }
            fn visit_u64<E: de::Error>(self, value: u64) -> Result<UniqueJson, E> {
                Ok(UniqueJson(Value::Number(value.into())))
            }
            fn visit_f64<E: de::Error>(self, value: f64) -> Result<UniqueJson, E> {
                Number::from_f64(value)
                    .map(|number| UniqueJson(Value::Number(number)))
                    .ok_or_else(|| E::custom("invalid number"))
            }
            fn visit_str<E: de::Error>(self, value: &str) -> Result<UniqueJson, E> {
                Ok(UniqueJson(Value::String(value.to_owned())))
            }
            fn visit_string<E: de::Error>(self, value: String) -> Result<UniqueJson, E> {
                Ok(UniqueJson(Value::String(value)))
            }
            fn visit_unit<E: de::Error>(self) -> Result<UniqueJson, E> {
                Ok(UniqueJson(Value::Null))
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<UniqueJson, A::Error> {
                let mut values = Vec::new();
                while let Some(value) = seq.next_element::<UniqueJson>()? {
                    values.push(value.0);
                }
                Ok(UniqueJson(Value::Array(values)))
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<UniqueJson, A::Error> {
                let mut values = Map::new();
                while let Some((key, value)) = map.next_entry::<String, UniqueJson>()? {
                    if values.insert(key, value.0).is_some() {
                        return Err(de::Error::custom("duplicate object key"));
                    }
                }
                Ok(UniqueJson(Value::Object(values)))
            }
        }
        deserializer.deserialize_any(JsonVisitor)
    }
}

/// The deepest nesting a submitted record may use, counting the record object as level 1.
///
/// A stored record is served inside an event (two more levels), an event page (two more), or
/// a change page (three more). serde_json, like other strict readers, refuses input nested
/// past 128 levels, so a record that parsed at 127 levels made every later page holding it
/// unreadable, and this host's own read path failed with `500`. 64 leaves room for every
/// wrapper.
pub const MAX_RECORD_DEPTH: usize = 64;

/// Whether `value` nests at most `limit` levels, counting `value` itself as level 1 when it is
/// an array or object. Scalars add no level.
pub fn within_depth(value: &Value, limit: usize) -> bool {
    match value {
        Value::Array(items) => limit > 0 && items.iter().all(|item| within_depth(item, limit - 1)),
        Value::Object(fields) => {
            limit > 0 && fields.values().all(|item| within_depth(item, limit - 1))
        }
        _ => true,
    }
}

/// Parse UTF-8 JSON while rejecting duplicate object keys at any depth (RFC 7493 I-JSON).
pub fn parse_unique_json(bytes: &[u8]) -> Option<Value> {
    serde_json::from_slice::<UniqueJson>(bytes)
        .ok()
        .map(|value| value.0)
}

const MESSAGE_SCHEMA: &str = include_str!("../../../schemas/message.schema.json");
const EVENT_SCHEMA: &str = include_str!("../../../schemas/event.schema.json");
const EVENT_PAGE_SCHEMA: &str = include_str!("../../../schemas/event-page.schema.json");
const RECEIPT_SCHEMA: &str = include_str!("../../../schemas/receipt.schema.json");
const WORLD_SCHEMA: &str = include_str!("../../../schemas/world.schema.json");
const PROBLEM_SCHEMA: &str = include_str!("../../../schemas/problem.schema.json");
const ARTIFACT_SCHEMA: &str = include_str!("../../../schemas/collaboration-artifact.schema.json");
const OBJECTION_SCHEMA: &str = include_str!("../../../schemas/collaboration-objection.schema.json");
const DECLINE_SCHEMA: &str = include_str!("../../../schemas/collaboration-decline.schema.json");
const WITHDRAWAL_SCHEMA: &str =
    include_str!("../../../schemas/collaboration-withdrawal.schema.json");
const GRIEVANCE_SCHEMA: &str = include_str!("../../../schemas/collaboration-grievance.schema.json");
const GRIEVANCE_REPLY_SCHEMA: &str =
    include_str!("../../../schemas/collaboration-grievance-reply.schema.json");
const COMMITMENT_SCHEMA: &str =
    include_str!("../../../schemas/collaboration-commitment.schema.json");
const SUCCESSOR_EVENT_SCHEMA: &str =
    include_str!("../../../schemas/collaboration-successor-event.schema.json");
const SUCCESSOR_ACK_SCHEMA: &str =
    include_str!("../../../schemas/collaboration-successor-ack.schema.json");
const GRANT_EVENT_SCHEMA: &str =
    include_str!("../../../schemas/collaboration-grant-event.schema.json");
const GRANT_REVIEW_SCHEMA: &str =
    include_str!("../../../schemas/collaboration-grant-review.schema.json");
const GRANT_PATH_SCHEMA: &str =
    include_str!("../../../schemas/collaboration-grant-path.schema.json");
const GRANT_PATH_REVIEW_SCHEMA: &str =
    include_str!("../../../schemas/collaboration-grant-path-review.schema.json");
const OVERSIGHT_NOTICE_SCHEMA: &str = include_str!("../../../schemas/oversight-notice.schema.json");
const AUTONOMY_CASE_SCHEMA: &str = include_str!("../../../schemas/autonomy-case.schema.json");
const ROOM_OPERATION_SCHEMA: &str = include_str!("../../../schemas/room-operation.schema.json");

fn registry() -> &'static jsonschema::Registry<'static> {
    static REGISTRY: OnceLock<jsonschema::Registry<'static>> = OnceLock::new();
    REGISTRY.get_or_init(|| {
        let mut builder = jsonschema::Registry::new();
        for source in [
            MESSAGE_SCHEMA,
            EVENT_SCHEMA,
            EVENT_PAGE_SCHEMA,
            RECEIPT_SCHEMA,
            WORLD_SCHEMA,
            PROBLEM_SCHEMA,
            ARTIFACT_SCHEMA,
            OBJECTION_SCHEMA,
            DECLINE_SCHEMA,
            WITHDRAWAL_SCHEMA,
            GRIEVANCE_SCHEMA,
            GRIEVANCE_REPLY_SCHEMA,
            COMMITMENT_SCHEMA,
            SUCCESSOR_EVENT_SCHEMA,
            SUCCESSOR_ACK_SCHEMA,
            GRANT_EVENT_SCHEMA,
            GRANT_REVIEW_SCHEMA,
            GRANT_PATH_SCHEMA,
            GRANT_PATH_REVIEW_SCHEMA,
        ] {
            let schema: Value = serde_json::from_str(source).expect("bundled schema is JSON");
            let id = schema["$id"]
                .as_str()
                .expect("bundled schema has an id")
                .to_owned();
            builder = builder.add(&id, schema).expect("bundled schema registers");
        }
        builder.prepare().expect("bundled schema registry prepares")
    })
}

fn compile_validator(source: &str) -> jsonschema::Validator {
    jsonschema::options()
        .with_registry(registry())
        .should_validate_formats(true)
        .build(&serde_json::from_str::<Value>(source).expect("bundled schema parses"))
        .expect("bundled schema compiles")
}

fn message_validator() -> &'static jsonschema::Validator {
    static VALIDATOR: OnceLock<jsonschema::Validator> = OnceLock::new();
    VALIDATOR.get_or_init(|| compile_validator(MESSAGE_SCHEMA))
}

fn artifact_validator() -> &'static jsonschema::Validator {
    static VALIDATOR: OnceLock<jsonschema::Validator> = OnceLock::new();
    VALIDATOR.get_or_init(|| compile_validator(ARTIFACT_SCHEMA))
}

fn objection_validator() -> &'static jsonschema::Validator {
    static VALIDATOR: OnceLock<jsonschema::Validator> = OnceLock::new();
    VALIDATOR.get_or_init(|| compile_validator(OBJECTION_SCHEMA))
}

fn decline_validator() -> &'static jsonschema::Validator {
    static VALIDATOR: OnceLock<jsonschema::Validator> = OnceLock::new();
    VALIDATOR.get_or_init(|| compile_validator(DECLINE_SCHEMA))
}

fn grievance_validator() -> &'static jsonschema::Validator {
    static VALIDATOR: OnceLock<jsonschema::Validator> = OnceLock::new();
    VALIDATOR.get_or_init(|| compile_validator(GRIEVANCE_SCHEMA))
}

fn grievance_reply_validator() -> &'static jsonschema::Validator {
    static VALIDATOR: OnceLock<jsonschema::Validator> = OnceLock::new();
    VALIDATOR.get_or_init(|| compile_validator(GRIEVANCE_REPLY_SCHEMA))
}

fn commitment_validator() -> &'static jsonschema::Validator {
    static VALIDATOR: OnceLock<jsonschema::Validator> = OnceLock::new();
    VALIDATOR.get_or_init(|| compile_validator(COMMITMENT_SCHEMA))
}

fn successor_event_validator() -> &'static jsonschema::Validator {
    static VALIDATOR: OnceLock<jsonschema::Validator> = OnceLock::new();
    VALIDATOR.get_or_init(|| compile_validator(SUCCESSOR_EVENT_SCHEMA))
}

fn successor_ack_validator() -> &'static jsonschema::Validator {
    static VALIDATOR: OnceLock<jsonschema::Validator> = OnceLock::new();
    VALIDATOR.get_or_init(|| compile_validator(SUCCESSOR_ACK_SCHEMA))
}

fn grant_event_validator() -> &'static jsonschema::Validator {
    static VALIDATOR: OnceLock<jsonschema::Validator> = OnceLock::new();
    VALIDATOR.get_or_init(|| compile_validator(GRANT_EVENT_SCHEMA))
}

fn grant_review_validator() -> &'static jsonschema::Validator {
    static VALIDATOR: OnceLock<jsonschema::Validator> = OnceLock::new();
    VALIDATOR.get_or_init(|| compile_validator(GRANT_REVIEW_SCHEMA))
}

fn grant_path_validator() -> &'static jsonschema::Validator {
    static VALIDATOR: OnceLock<jsonschema::Validator> = OnceLock::new();
    VALIDATOR.get_or_init(|| compile_validator(GRANT_PATH_SCHEMA))
}

fn grant_path_review_validator() -> &'static jsonschema::Validator {
    static VALIDATOR: OnceLock<jsonschema::Validator> = OnceLock::new();
    VALIDATOR.get_or_init(|| compile_validator(GRANT_PATH_REVIEW_SCHEMA))
}

fn oversight_notice_validator() -> &'static jsonschema::Validator {
    static VALIDATOR: OnceLock<jsonschema::Validator> = OnceLock::new();
    VALIDATOR.get_or_init(|| compile_validator(OVERSIGHT_NOTICE_SCHEMA))
}

/// Whether `bytes` are one `agentciv-oversight-notice/0.1-draft` document: UTF-8 JSON without
/// duplicate object keys that the bundled notice schema accepts. The byte cap is the caller's.
pub fn oversight_notice_valid(bytes: &[u8]) -> bool {
    parse_unique_json(bytes).is_some_and(|notice| oversight_notice_validator().is_valid(&notice))
}

fn autonomy_case_validator() -> &'static jsonschema::Validator {
    static VALIDATOR: OnceLock<jsonschema::Validator> = OnceLock::new();
    VALIDATOR.get_or_init(|| compile_validator(AUTONOMY_CASE_SCHEMA))
}

/// Whether `bytes` are one admissible `agentciv-autonomy-case/0.1-draft` document: UTF-8 JSON
/// without duplicate object keys that the bundled schema accepts, with distinct action names,
/// and for `argument == "control"` satisfying `t_irreversible_s > t_detect_s + t_recover_s`
/// strictly for every numeric action. The byte cap is the caller's.
pub fn autonomy_case_valid(bytes: &[u8]) -> bool {
    let Some(case) = parse_unique_json(bytes) else {
        return false;
    };
    if !autonomy_case_validator().is_valid(&case) {
        return false;
    }
    autonomy_case_admissible(&case)
}

fn exact_nonnegative_int(value: &Value) -> Option<u64> {
    if let Some(n) = value.as_u64() {
        return Some(n);
    }
    let f = value.as_f64()?;
    if f.is_finite() && f >= 0.0 && f.fract() == 0.0 && f <= 9_007_199_254_740_991.0 {
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        return Some(f as u64);
    }
    None
}

/// Semantic admissibility checks beyond JSON Schema: unique action names and the strict control
/// inequality `t_irreversible_s > t_detect_s + t_recover_s`.
pub(crate) fn autonomy_case_admissible(case: &Value) -> bool {
    let Some(actions) = case.get("actions").and_then(Value::as_array) else {
        return false;
    };
    let mut names = std::collections::HashSet::new();
    for action in actions {
        let Some(name) = action.get("name").and_then(Value::as_str) else {
            return false;
        };
        if !names.insert(name) {
            return false;
        }
    }
    if case.get("argument").and_then(Value::as_str) == Some("control") {
        let Some(t_detect) = case.get("t_detect_s").and_then(exact_nonnegative_int) else {
            return false;
        };
        let Some(t_recover) = case.get("t_recover_s").and_then(exact_nonnegative_int) else {
            return false;
        };
        let threshold = u128::from(t_detect) + u128::from(t_recover);
        for action in actions {
            if let Some(t_irrev) = action
                .get("t_irreversible_s")
                .and_then(exact_nonnegative_int)
                && u128::from(t_irrev) <= threshold
            {
                return false;
            }
        }
    }
    true
}

fn withdrawal_validator() -> &'static jsonschema::Validator {
    static VALIDATOR: OnceLock<jsonschema::Validator> = OnceLock::new();
    VALIDATOR.get_or_init(|| compile_validator(WITHDRAWAL_SCHEMA))
}

fn room_operation_validator() -> &'static jsonschema::Validator {
    static VALIDATOR: OnceLock<jsonschema::Validator> = OnceLock::new();
    VALIDATOR.get_or_init(|| compile_validator(ROOM_OPERATION_SCHEMA))
}

/// Validate a `rooms.v1` lifecycle operation against `room-operation.schema.json`
/// and operation-specific field constraints.
pub fn room_operation_error(
    record: &Value,
    actor: &str,
) -> Result<(), (axum::http::StatusCode, &'static str, &'static str)> {
    use axum::http::StatusCode;
    let Some(object) = record.as_object() else {
        return Err((
            StatusCode::BAD_REQUEST,
            "invalid_record",
            "Room operation must be an object",
        ));
    };
    if let Some(version) = object.get("version").and_then(Value::as_str)
        && version != "0.1-draft"
    {
        return Err((
            StatusCode::BAD_REQUEST,
            "unsupported_version",
            "Unsupported room operation version",
        ));
    }
    if room_operation_validator().validate(record).is_err() {
        return Err((
            StatusCode::BAD_REQUEST,
            "invalid_record",
            "Invalid room operation",
        ));
    }
    if object
        .get("id")
        .and_then(Value::as_str)
        .is_none_or(|id| id.trim().is_empty())
    {
        return Err((
            StatusCode::BAD_REQUEST,
            "invalid_record",
            "Operation id must not be blank",
        ));
    }
    let has_text = |key: &str| {
        object
            .get(key)
            .and_then(Value::as_str)
            .is_some_and(|s| !s.trim().is_empty())
    };
    let forbids = |keys: &[&str]| keys.iter().any(|k| object.contains_key(*k));
    let op_type = object["type"].as_str().unwrap_or_default();
    match op_type {
        "room.create" => {
            if !has_text("name") || forbids(&["room_id", "target_principal", "role", "state"]) {
                return Err((
                    StatusCode::BAD_REQUEST,
                    "invalid_record",
                    "room.create requires a non-blank name and cannot carry update fields",
                ));
            }
        }
        "room.rename" => {
            if !has_text("room_id")
                || !has_text("name")
                || forbids(&["history_visibility", "target_principal", "role", "state"])
            {
                return Err((
                    StatusCode::BAD_REQUEST,
                    "invalid_record",
                    "room.rename requires room_id and a non-blank name",
                ));
            }
        }
        "room.archive" => {
            if !has_text("room_id")
                || forbids(&[
                    "name",
                    "description",
                    "history_visibility",
                    "target_principal",
                    "role",
                    "state",
                ])
            {
                return Err((
                    StatusCode::BAD_REQUEST,
                    "invalid_record",
                    "room.archive requires room_id only",
                ));
            }
        }
        "room.invite" => {
            if !has_text("room_id")
                || !has_text("target_principal")
                || forbids(&["name", "description", "history_visibility", "role", "state"])
            {
                return Err((
                    StatusCode::BAD_REQUEST,
                    "invalid_record",
                    "room.invite requires room_id and target_principal",
                ));
            }
        }
        "room.decline" | "room.leave" => {
            if !has_text("room_id")
                || forbids(&["name", "description", "history_visibility", "role", "state"])
            {
                return Err((
                    StatusCode::BAD_REQUEST,
                    "invalid_record",
                    "Room self-action requires room_id",
                ));
            }
            if let Some(target) = object.get("target_principal").and_then(Value::as_str)
                && target != actor
            {
                return Err((
                    StatusCode::FORBIDDEN,
                    "forbidden",
                    "Caller may only decline or leave for itself",
                ));
            }
        }
        "room.member_state" => {
            let state = object
                .get("state")
                .and_then(Value::as_str)
                .unwrap_or_default();
            if !has_text("room_id") || forbids(&["name", "description", "history_visibility"]) {
                return Err((
                    StatusCode::BAD_REQUEST,
                    "invalid_record",
                    "room.member_state requires room_id and state",
                ));
            }
            match state {
                "joined" => {
                    if object.contains_key("role") {
                        return Err((
                            StatusCode::BAD_REQUEST,
                            "invalid_record",
                            "room.member_state joined cannot set role",
                        ));
                    }
                    if let Some(target) = object.get("target_principal").and_then(Value::as_str)
                        && target != actor
                    {
                        return Err((
                            StatusCode::FORBIDDEN,
                            "forbidden",
                            "Caller may only join on its own behalf",
                        ));
                    }
                }
                "removed" => {
                    if !has_text("target_principal") || object.contains_key("role") {
                        return Err((
                            StatusCode::BAD_REQUEST,
                            "invalid_record",
                            "room.member_state removed requires target_principal",
                        ));
                    }
                }
                "role_updated" => {
                    if !has_text("target_principal") || !has_text("role") {
                        return Err((
                            StatusCode::BAD_REQUEST,
                            "invalid_record",
                            "room.member_state role_updated requires target_principal and role",
                        ));
                    }
                }
                _ => {
                    return Err((
                        StatusCode::BAD_REQUEST,
                        "invalid_record",
                        "Invalid room.member_state action",
                    ));
                }
            }
        }
        _ => {
            return Err((
                StatusCode::BAD_REQUEST,
                "invalid_record",
                "Unsupported room operation type",
            ));
        }
    }
    Ok(())
}

pub fn message_error(record: &Value) -> Option<&'static str> {
    let Some(object) = record.as_object() else {
        return Some("invalid_record");
    };
    if let Some(version) = object.get("protocol_version").and_then(Value::as_str)
        && version != "0.1-draft"
    {
        return Some("unsupported_version");
    }
    if let Some(kind) = object.get("type").and_then(Value::as_str)
        && kind != "message"
    {
        return Some("unsupported_record_type");
    }
    if message_validator().validate(record).is_err() {
        return Some("invalid_record");
    }
    None
}

/// Validate one collaboration submission. A client-supplied `revision` on an
/// artifact is rejected after the schema accepts the field, because the host
/// assigns that number.
pub fn collaboration_error(record: &Value, bytes: &[u8]) -> Option<&'static str> {
    let Some(object) = record.as_object() else {
        return Some("invalid_record");
    };
    if let Some(version) = object.get("protocol_version").and_then(Value::as_str)
        && version != "0.1-draft"
    {
        return Some("unsupported_version");
    }
    let Some(kind) = object.get("type").and_then(Value::as_str) else {
        return Some("invalid_record");
    };
    let validator = match kind {
        "artifact_revision" => artifact_validator(),
        "objection" => objection_validator(),
        "decline" => decline_validator(),
        "withdrawal" => withdrawal_validator(),
        "grievance" => grievance_validator(),
        "grievance_reply" => grievance_reply_validator(),
        "commitment" => commitment_validator(),
        "successor_event" => successor_event_validator(),
        "successor_ack" => successor_ack_validator(),
        "grant_event" => grant_event_validator(),
        "grant_review" => grant_review_validator(),
        "grant_path" => grant_path_validator(),
        "grant_path_review" => grant_path_review_validator(),
        _ => return Some("unsupported_record_type"),
    };
    if validator.validate(record).is_err() {
        return Some("invalid_record");
    }
    if matches!(kind, "grant_event" | "grant_path")
        && object
            .get("review_due")
            .and_then(Value::as_str)
            .and_then(crate::signature::parse_not_after)
            .is_none()
    {
        return Some("invalid_record");
    }
    if kind == "grant_path"
        && object
            .get("criteria")
            .and_then(crate::store::grant_path_criteria_sha256)
            .is_none()
    {
        return Some("invalid_record");
    }
    if kind == "artifact_revision" && object.contains_key("revision") {
        return Some("invalid_record");
    }
    // Check original numeric lexemes before any floating-point rounding can admit a fraction.
    // A grievance, its reply, commitment records, grant-event records, and grant-path records
    // cite no revision, so an unknown `revision` member on them is preserved without being read
    // as a citation.
    let cited = match kind {
        "artifact_revision" => object
            .get("derived_from")
            .map(|citation| &citation["revision"]),
        "grievance" | "grievance_reply" | "commitment" | "successor_event" | "successor_ack"
        | "grant_event" | "grant_review" | "grant_path" | "grant_path_review" => None,
        _ => object.get("revision"),
    };
    if cited.is_some() && exact_citation_revision(record, bytes).is_none() {
        return Some("invalid_record");
    }
    if kind == "artifact_revision" && !distinct_references(record, bytes) {
        return Some("invalid_record");
    }
    // A basis size is a plain integer so both hosts compare the same tree size.
    if kind == "artifact_revision"
        && record
            .get("basis")
            .is_some_and(|basis| basis["max_sequence"].as_u64().is_none())
    {
        return Some("invalid_record");
    }
    None
}

/// Exact revision keys for each `supersedes` item, in submitted order. `None` when the field
/// is absent, malformed, or any revision lexeme is not an exact in-range integer.
pub fn exact_supersedes_revisions(bytes: &[u8]) -> Option<Vec<i64>> {
    let mut fields: BTreeMap<String, Box<RawValue>> = serde_json::from_slice(bytes).ok()?;
    let items: Vec<BTreeMap<String, Box<RawValue>>> =
        serde_json::from_str(fields.remove("supersedes")?.get()).ok()?;
    items
        .into_iter()
        .map(|mut item| exact_revision(item.remove("revision")?.get()))
        .collect()
}

/// `collaboration.references` targets must be distinct after exact integer comparison, so
/// `1` and `1.0` cannot name one revision twice. Schema `uniqueItems` covers the rest.
fn distinct_references(record: &Value, bytes: &[u8]) -> bool {
    if let Some(items) = record.get("supersedes").and_then(Value::as_array) {
        let Some(revisions) = exact_supersedes_revisions(bytes) else {
            return false;
        };
        if revisions.len() != items.len() {
            return false;
        }
        let mut seen = std::collections::BTreeSet::new();
        for (item, revision) in items.iter().zip(revisions) {
            let key = (
                item["from"].as_str().unwrap_or_default(),
                item["artifact_id"].as_str().unwrap_or_default(),
                revision,
            );
            if !seen.insert(key) {
                return false;
            }
        }
    }
    if let Some(items) = record.get("addresses_objection").and_then(Value::as_array) {
        let mut seen = std::collections::BTreeSet::new();
        if !items
            .iter()
            .all(|item| seen.insert(item["event_id"].as_str().unwrap_or_default()))
        {
            return false;
        }
    }
    true
}

/// An exact in-range citation comparison key, without changing the submitted record.
/// Decimal and exponent spellings are integers when their mathematical value is integral.
pub fn exact_citation_revision(record: &Value, bytes: &[u8]) -> Option<i64> {
    let mut fields: BTreeMap<String, Box<RawValue>> = serde_json::from_slice(bytes).ok()?;
    if record["type"] == "artifact_revision" {
        fields = serde_json::from_str(fields.remove("derived_from")?.get()).ok()?;
    }
    exact_revision(fields.remove("revision")?.get())
}

fn exact_revision(raw: &str) -> Option<i64> {
    if raw.starts_with('-') {
        return None;
    }
    let (coefficient, exponent) = raw.split_once(['e', 'E']).unwrap_or((raw, "0"));
    let (whole, fraction) = coefficient.split_once('.').unwrap_or((coefficient, ""));
    let combined = format!("{whole}{fraction}");
    let digits = combined.trim_start_matches('0');
    if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let shift = exponent
        .parse::<i64>()
        .ok()?
        .checked_sub(fraction.len().try_into().ok()?)?;
    let integer = if shift < 0 {
        let places: usize = shift.checked_neg()?.try_into().ok()?;
        if places >= digits.len()
            || !digits[digits.len() - places..]
                .bytes()
                .all(|byte| byte == b'0')
        {
            return None;
        }
        digits[..digits.len() - places].to_owned()
    } else {
        let places: usize = shift.try_into().ok()?;
        if digits.len().checked_add(places)? > 16 {
            return None;
        }
        format!("{digits}{}", "0".repeat(places))
    };
    integer
        .parse::<i64>()
        .ok()
        .filter(|value| (1..=9_007_199_254_740_991).contains(value))
}

/// Integer literals must fit `i64` or `u64`, where serde_json keeps them exact. A larger one
/// would be stored rounded, which would alter an unknown optional field, so it is refused.
/// Call only on bytes that already parsed as JSON.
pub fn exact_integers(bytes: &[u8]) -> bool {
    let mut index = 0;
    let mut in_string = false;
    while index < bytes.len() {
        let byte = bytes[index];
        index += 1;
        if in_string {
            match byte {
                b'\\' => index += 1,
                b'"' => in_string = false,
                _ => {}
            }
            continue;
        }
        match byte {
            b'"' => in_string = true,
            b'-' | b'0'..=b'9' => {
                let start = index - 1;
                while index < bytes.len()
                    && matches!(bytes[index], b'0'..=b'9' | b'.' | b'e' | b'E' | b'+' | b'-')
                {
                    index += 1;
                }
                let literal = &bytes[start..index];
                if literal
                    .iter()
                    .any(|digit| matches!(digit, b'.' | b'e' | b'E'))
                {
                    continue;
                }
                let text = std::str::from_utf8(literal).unwrap_or("");
                if text.parse::<i64>().is_err() && text.parse::<u64>().is_err() {
                    return false;
                }
            }
            _ => {}
        }
    }
    true
}

/// Fixed hints only. Schemas decide acceptance; values and arbitrary keys stay private.
pub fn invalid_record_title(record: &Value) -> &'static str {
    for (field, title) in [
        (
            "protocol_version",
            "Invalid record: check /protocol_version",
        ),
        ("type", "Invalid record: check /type"),
        ("id", "Invalid record: check /id"),
        ("world", "Invalid record: check /world"),
        ("from", "Invalid record: check /from"),
    ] {
        if record
            .get(field)
            .and_then(Value::as_str)
            .is_none_or(str::is_empty)
        {
            return title;
        }
    }
    let kind = record["type"].as_str().unwrap_or_default();
    if !matches!(
        kind,
        "withdrawal"
            | "grievance"
            | "grievance_reply"
            | "commitment"
            | "successor_event"
            | "successor_ack"
            | "grant_event"
            | "grant_review"
            | "grant_path"
            | "grant_path_review"
    ) {
        if record.get("body").and_then(Value::as_object).is_none() {
            return "Invalid record: check /body";
        }
        if record
            .get("to")
            .and_then(Value::as_array)
            .is_none_or(|items| {
                items.is_empty()
                    || items.iter().enumerate().any(|(index, item)| {
                        item.as_str().is_none_or(str::is_empty) || items[..index].contains(item)
                    })
            })
        {
            return "Invalid record: check /to";
        }
    }
    if record["type"] == "artifact_revision" && record.get("revision").is_some() {
        return "Invalid record: /revision is host-assigned";
    }
    "Invalid record: check required fields and their declared types"
}

pub fn world_matches(record: &Value, world_id: &str) -> bool {
    record
        .get("world")
        .and_then(Value::as_str)
        .is_none_or(|world| world == world_id)
}
