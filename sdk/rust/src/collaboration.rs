//! Draft collaboration profile acts (`collaboration.submit` extension on `/collaborate`).
//!
//! Collaboration acts (artifact revisions, objections, declines, withdrawals) belong strictly on
//! `endpoints.collaborate`, never on the message `/submit` endpoint. Hosts assign `revision`,
//! `id`, `sequence`, and `timestamp`; clients never send `revision` on `artifact_revision`.

use crate::sanitize::clean_single_line;
use crate::wire::SdkError;
use serde_json::{Map, Value, json};

pub const PROTOCOL_VERSION: &str = "0.1-draft";
pub const MAX_CITED_REFERENCES: usize = 16;

/// Citation pointing to an earlier author's artifact revision.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ArtifactCitation {
    pub from: String,
    pub artifact_id: String,
    pub revision: u64,
}

impl ArtifactCitation {
    pub fn to_json(&self) -> Result<Value, SdkError> {
        if !clean_single_line(&self.from, 1024)
            || !clean_single_line(&self.artifact_id, 1024)
            || self.revision == 0
        {
            return Err(SdkError::new(
                "invalid_citation",
                "Citation requires non-empty from, artifact_id, and positive revision >= 1.",
            ));
        }
        Ok(json!({
            "from": self.from,
            "artifact_id": self.artifact_id,
            "revision": self.revision,
        }))
    }
}

/// Optional continuity note on an `artifact_revision`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ContinuityNote {
    pub aim: String,
    pub resume_hint: String,
}

/// Optional room-history checkpoint basis referenced by `artifact_revision`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CheckpointBasis {
    pub checkpoint_root_sha256: String,
    pub max_sequence: u64,
}

/// Draft for a new `artifact_revision` (host assigns the revision number starting at 1).
#[derive(Clone, Debug)]
pub struct ArtifactRevisionDraft {
    pub artifact_id: String,
    pub to: Vec<String>,
    pub media_type: String,
    pub body: Map<String, Value>,
    pub id: Option<String>,
    pub continuity_note: Option<ContinuityNote>,
    pub derived_from: Option<ArtifactCitation>,
    pub supersedes: Vec<ArtifactCitation>,
    pub basis: Option<CheckpointBasis>,
    pub addresses_objection: Vec<String>,
}

/// Draft for an `objection` to a specific author's artifact revision.
#[derive(Clone, Debug)]
pub struct ObjectionDraft {
    pub artifact_id: String,
    pub target_from: String,
    pub revision: u64,
    pub to: Vec<String>,
    pub body: Map<String, Value>,
    pub id: Option<String>,
}

/// Draft for an explicit participant `decline` citing a specific artifact revision.
/// Distinct from host refusals, silence, timeouts, and withdrawals.
#[derive(Clone, Debug)]
pub struct DeclineDraft {
    pub artifact_id: String,
    pub target_from: String,
    pub revision: u64,
    pub to: Vec<String>,
    pub body: Map<String, Value>,
    pub id: Option<String>,
}

/// Draft for an author's `withdrawal` tombstone citing their own earlier revision.
#[derive(Clone, Debug)]
pub struct WithdrawalDraft {
    pub artifact_id: String,
    pub target_from: String,
    pub revision: u64,
    pub body: Option<Map<String, Value>>,
    pub id: Option<String>,
}

fn validate_recipients(to: &[String]) -> Result<(), SdkError> {
    if to.is_empty() || to.iter().any(|item| !clean_single_line(item, 1024)) {
        return Err(SdkError::new(
            "invalid_recipients",
            "Recipients (`to`) must be a non-empty list of valid principal identifiers.",
        ));
    }
    let mut seen = std::collections::BTreeSet::new();
    for item in to {
        if !seen.insert(item.as_str()) {
            return Err(SdkError::new(
                "invalid_recipients",
                "Recipients (`to`) must be distinct.",
            ));
        }
    }
    Ok(())
}

pub(crate) fn build_artifact_revision_payload(
    record_id: &str,
    world: &str,
    from: &str,
    draft: &ArtifactRevisionDraft,
) -> Result<Value, SdkError> {
    if !clean_single_line(&draft.artifact_id, 1024) || !clean_single_line(&draft.media_type, 256) {
        return Err(SdkError::new(
            "invalid_draft",
            "artifact_revision requires non-empty artifact_id and media_type.",
        ));
    }
    validate_recipients(&draft.to)?;

    let mut obj = Map::new();
    obj.insert("protocol_version".to_owned(), json!(PROTOCOL_VERSION));
    obj.insert("type".to_owned(), json!("artifact_revision"));
    obj.insert("id".to_owned(), json!(record_id));
    obj.insert("artifact_id".to_owned(), json!(draft.artifact_id));
    obj.insert("world".to_owned(), json!(world));
    obj.insert("from".to_owned(), json!(from));
    obj.insert("to".to_owned(), json!(draft.to));
    obj.insert("media_type".to_owned(), json!(draft.media_type));
    obj.insert("body".to_owned(), Value::Object(draft.body.clone()));

    if let Some(note) = &draft.continuity_note {
        if note.aim.is_empty()
            || note.aim.len() > 1024
            || note.resume_hint.is_empty()
            || note.resume_hint.len() > 1024
        {
            return Err(SdkError::new(
                "invalid_continuity_note",
                "continuity_note aim and resume_hint must be 1..=1024 bytes.",
            ));
        }
        obj.insert(
            "continuity_note".to_owned(),
            json!({ "aim": note.aim, "resume_hint": note.resume_hint }),
        );
    }
    if let Some(derived) = &draft.derived_from {
        obj.insert("derived_from".to_owned(), derived.to_json()?);
    }
    if !draft.supersedes.is_empty() {
        if draft.supersedes.len() > MAX_CITED_REFERENCES {
            return Err(SdkError::new(
                "invalid_supersedes",
                "supersedes allows at most 16 citations.",
            ));
        }
        let mut arr = Vec::with_capacity(draft.supersedes.len());
        for c in &draft.supersedes {
            arr.push(c.to_json()?);
        }
        obj.insert("supersedes".to_owned(), Value::Array(arr));
    }
    if let Some(basis) = &draft.basis {
        let valid_sha = basis.checkpoint_root_sha256.len() == 64
            && basis
                .checkpoint_root_sha256
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
        if !valid_sha || basis.max_sequence == 0 {
            return Err(SdkError::new(
                "invalid_basis",
                "basis requires 64-hex checkpoint_root_sha256 and max_sequence >= 1.",
            ));
        }
        obj.insert(
            "basis".to_owned(),
            json!({
                "checkpoint_root_sha256": basis.checkpoint_root_sha256,
                "max_sequence": basis.max_sequence,
            }),
        );
    }
    if !draft.addresses_objection.is_empty() {
        if draft.addresses_objection.len() > MAX_CITED_REFERENCES {
            return Err(SdkError::new(
                "invalid_addresses_objection",
                "addresses_objection allows at most 16 references.",
            ));
        }
        let mut refs = Vec::with_capacity(draft.addresses_objection.len());
        for event_id in &draft.addresses_objection {
            if !clean_single_line(event_id, 1024) {
                return Err(SdkError::new(
                    "invalid_addresses_objection",
                    "Every addressed objection event_id must be a valid non-empty string.",
                ));
            }
            refs.push(json!({ "event_id": event_id }));
        }
        obj.insert("addresses_objection".to_owned(), Value::Array(refs));
    }
    Ok(Value::Object(obj))
}

pub(crate) struct TargetActInput<'a> {
    pub kind: &'a str,
    pub record_id: &'a str,
    pub world: &'a str,
    pub from: &'a str,
    pub artifact_id: &'a str,
    pub target_from: &'a str,
    pub revision: u64,
    pub to: Option<&'a [String]>,
    pub body: Option<&'a Map<String, Value>>,
}

pub(crate) fn build_target_act_payload(spec: &TargetActInput<'_>) -> Result<Value, SdkError> {
    if !clean_single_line(spec.artifact_id, 1024)
        || !clean_single_line(spec.target_from, 1024)
        || spec.revision == 0
    {
        return Err(SdkError::new(
            "invalid_target",
            "Target collaboration act requires non-empty artifact_id, target_from, and revision >= 1.",
        ));
    }
    if let Some(recipients) = spec.to {
        validate_recipients(recipients)?;
    }
    let mut obj = Map::new();
    obj.insert("protocol_version".to_owned(), json!(PROTOCOL_VERSION));
    obj.insert("type".to_owned(), json!(spec.kind));
    obj.insert("id".to_owned(), json!(spec.record_id));
    obj.insert("world".to_owned(), json!(spec.world));
    obj.insert("from".to_owned(), json!(spec.from));
    if let Some(recipients) = spec.to {
        obj.insert("to".to_owned(), json!(recipients));
    }
    obj.insert("artifact_id".to_owned(), json!(spec.artifact_id));
    obj.insert("target_from".to_owned(), json!(spec.target_from));
    obj.insert("revision".to_owned(), json!(spec.revision));
    if let Some(body_map) = spec.body {
        obj.insert("body".to_owned(), Value::Object(body_map.clone()));
    }
    Ok(Value::Object(obj))
}
