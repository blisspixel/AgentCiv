//! CLI-facing operations for signed Merkle checkpoint heads (`docs/MERKLE_CHECKPOINTS.md`):
//!
//! - `verify-checkpoint-head`: verify one saved signed head against caller-pinned host and
//!   witness keys, offline.
//! - `compare-checkpoint-heads`: compare two saved signed heads with an optional RFC 9162
//!   consistency proof and report `split_view` evidence (both signed heads) if inconsistent.
//! - `fetch-checkpoint`: fetch a signed head from a loopback HTTP Commons host (`GET /checkpoint`)
//!   or loopback MLS relay (`GET /mls/v1/groups/{group_id}/checkpoint`), verify against pinned
//!   keys, and optionally verify consistency against a previously saved signed head.
//!
//! No command here establishes witness independence, proves that a split view is impossible, or
//! inspects room events.

use crate::checkpoint::{
    HeadPolicy, HeadRelation, MAX_SIGNED_HEAD_BYTES, SignedHead, SignedHeadError,
    SplitViewEvidence, SplitViewKind, compare_signed_heads, encode_sha256_hex, parse_sha256_hex,
    parse_signed_head, verify_consistency, verify_signed_head_with_default_verifier,
};
use crate::peers::loopback_origin;
use crate::{Error, Result};
use agentciv_archive::checkpoint_head::{HeadScope, valid_world_id};
use agentciv_archive::timestamp::{format_utc_seconds, parse_utc_seconds};
use agentciv_archive::{DefaultSealVerifier, PQ_SEAL_ENABLED};
use reqwest::blocking::Client;
use reqwest::header::{AUTHORIZATION, CACHE_CONTROL, CONTENT_TYPE};
use serde::Deserialize;
use serde_json::{Value, json};
use std::io::Read as _;
use std::time::Duration;

pub const MAX_HEAD_POLICY_BYTES: usize = 16 * 1024;
pub const MAX_PROOF_BYTES: usize = 64 * 1024;
pub const MAX_FETCH_CHECKPOINT_CONFIG_BYTES: usize = 16 * 1024;
pub const MAX_CHECKPOINT_RESPONSE_BYTES: usize = 256 * 1024;
const DEFAULT_TIMEOUT_SECONDS: u64 = 10;
const MAX_TIMEOUT_SECONDS: u64 = 60;

/// Trusted caller policy file for `verify-checkpoint-head` and `compare-checkpoint-heads`.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HeadPolicyFile {
    pub world_id: String,
    #[serde(default)]
    pub scope: HeadScope,
    pub host_key_ids: Vec<String>,
    #[serde(default)]
    pub witness_key_ids: Vec<String>,
    #[serde(default)]
    pub witness_threshold: usize,
    #[serde(default)]
    pub now: Option<String>,
    #[serde(default)]
    pub max_age_seconds: Option<i64>,
}

/// Trusted caller configuration for `fetch-checkpoint` (loopback only).
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FetchCheckpointConfig {
    pub origin: String,
    pub world_id: String,
    #[serde(default)]
    pub scope: HeadScope,
    #[serde(default)]
    pub token: Option<String>,
    pub host_key_ids: Vec<String>,
    #[serde(default)]
    pub witness_key_ids: Vec<String>,
    #[serde(default)]
    pub witness_threshold: usize,
    #[serde(default)]
    pub now: Option<String>,
    #[serde(default)]
    pub max_age_seconds: Option<i64>,
    #[serde(default)]
    pub timeout_seconds: Option<u64>,
}

struct ParsedPolicy {
    world_id: String,
    scope: HeadScope,
    host_key_ids: Vec<String>,
    witness_key_ids: Vec<String>,
    witness_threshold: usize,
    now: Option<i64>,
    max_age_seconds: Option<i64>,
}

impl ParsedPolicy {
    fn from_fields(
        world_id: String,
        scope: HeadScope,
        host_key_ids: Vec<String>,
        witness_key_ids: Vec<String>,
        witness_threshold: usize,
        now: Option<String>,
        max_age_seconds: Option<i64>,
    ) -> Result<Self> {
        let now = match now {
            Some(text) => Some(parse_utc_seconds(&text).ok_or(Error::Configuration)?),
            None => None,
        };
        Ok(Self {
            world_id,
            scope,
            host_key_ids,
            witness_key_ids,
            witness_threshold,
            now,
            max_age_seconds,
        })
    }

    fn as_policy(&self) -> HeadPolicy<'_> {
        HeadPolicy {
            world_id: &self.world_id,
            scope: self.scope,
            host_key_ids: &self.host_key_ids,
            witness_key_ids: &self.witness_key_ids,
            witness_threshold: self.witness_threshold,
            now: self.now,
            max_age_seconds: self.max_age_seconds,
        }
    }
}

fn parse_policy_file(input: &str) -> Result<ParsedPolicy> {
    if input.len() > MAX_HEAD_POLICY_BYTES {
        return Err(Error::InputLimit);
    }
    let value = agentciv_archive::parse_unique(input).map_err(|_| Error::InvalidJson)?;
    let file: HeadPolicyFile = serde_json::from_value(value).map_err(|_| Error::Configuration)?;
    ParsedPolicy::from_fields(
        file.world_id,
        file.scope,
        file.host_key_ids,
        file.witness_key_ids,
        file.witness_threshold,
        file.now,
        file.max_age_seconds,
    )
}

fn parse_proof_hex(input: &str) -> Result<Vec<[u8; 32]>> {
    if input.len() > MAX_PROOF_BYTES {
        return Err(Error::InputLimit);
    }
    let value = agentciv_archive::parse_unique(input).map_err(|_| Error::InvalidJson)?;
    let list: Vec<String> = match value {
        Value::Array(items) => items
            .into_iter()
            .map(|item| item.as_str().map(str::to_owned).ok_or(Error::InvalidQuery))
            .collect::<Result<Vec<_>>>()?,
        Value::Object(mut map) => {
            let Some(Value::Array(items)) = map.remove("consistency_proof") else {
                return Err(Error::InvalidQuery);
            };
            items
                .into_iter()
                .map(|item| item.as_str().map(str::to_owned).ok_or(Error::InvalidQuery))
                .collect::<Result<Vec<_>>>()?
        }
        _ => return Err(Error::InvalidQuery),
    };
    let mut hashes = Vec::with_capacity(list.len());
    for hex in list {
        if hex.bytes().any(|byte| byte.is_ascii_uppercase()) {
            return Err(Error::InvalidQuery);
        }
        hashes.push(parse_sha256_hex(&hex).map_err(|_| Error::InvalidQuery)?);
    }
    Ok(hashes)
}

fn refusal_report(error: SignedHeadError) -> (Value, bool) {
    match error {
        SignedHeadError::SplitView(evidence) => {
            let self_proving = evidence.self_proving();
            (
                json!({
                    "valid": false,
                    "outcome": "split_view",
                    "code": "split_view",
                    "split_view_detected": true,
                    "self_proving": self_proving,
                    "evidence": evidence,
                    "intent_attributed": false,
                    "pq_seal_feature_enabled": PQ_SEAL_ENABLED
                }),
                false,
            )
        }
        other => (
            json!({
                "valid": false,
                "outcome": "refused",
                "code": other.code(),
                "split_view_detected": false,
                "pq_seal_feature_enabled": PQ_SEAL_ENABLED
            }),
            false,
        ),
    }
}

/// Offline `verify-checkpoint-head HEAD_FILE POLICY_FILE`.
pub fn verify_head_command(head_text: &str, policy_text: &str) -> Result<(Value, bool)> {
    let parsed_policy = parse_policy_file(policy_text)?;
    let head = match parse_signed_head(head_text) {
        Ok(head) => head,
        Err(error) => return Ok(refusal_report(error)),
    };
    let policy = parsed_policy.as_policy();
    match verify_signed_head_with_default_verifier(&head, &policy) {
        Ok(verified) => Ok((
            json!({
                "valid": true,
                "outcome": "verified",
                "scope": policy.scope.as_str(),
                "world_id": head.world_id,
                "origin": verified.checkpoint.origin,
                "tree_size": verified.checkpoint.tree_size,
                "root_hash_sha256": encode_sha256_hex(&verified.checkpoint.root_hash),
                "host_key_id": verified.host_key_id,
                "host_signed_at": format_utc_seconds(verified.host_signed_at),
                "witness_key_ids": verified.witness_key_ids,
                "unpinned_signatures": verified.unpinned_signatures,
                "pq_seal_feature_enabled": PQ_SEAL_ENABLED,
                "split_view_impossible": false,
                "witness_independence_verified": false,
                "events_verified": false
            }),
            true,
        )),
        Err(error) => Ok(refusal_report(error)),
    }
}

/// Offline `compare-checkpoint-heads FIRST_HEAD SECOND_HEAD POLICY_FILE [PROOF_FILE]`.
pub fn compare_heads_command(
    first_text: &str,
    second_text: &str,
    policy_text: &str,
    proof_text: Option<&str>,
) -> Result<(Value, bool)> {
    let parsed_policy = parse_policy_file(policy_text)?;
    let first = match parse_signed_head(first_text) {
        Ok(head) => head,
        Err(error) => return Ok(refusal_report(error)),
    };
    let second = match parse_signed_head(second_text) {
        Ok(head) => head,
        Err(error) => return Ok(refusal_report(error)),
    };
    let proof = proof_text.map(parse_proof_hex).transpose()?;
    let policy = parsed_policy.as_policy();
    match compare_signed_heads(
        &first,
        &second,
        proof.as_deref(),
        &policy,
        &DefaultSealVerifier,
    ) {
        Ok(relation) => {
            let relation_str = match relation {
                HeadRelation::Same => "same",
                HeadRelation::Extends => "extends",
            };
            Ok((
                json!({
                    "valid": true,
                    "outcome": "consistent",
                    "relation": relation_str,
                    "scope": policy.scope.as_str(),
                    "world_id": first.world_id,
                    "first_tree_size": first.tree_size,
                    "second_tree_size": second.tree_size,
                    "split_view_detected": false,
                    "split_view_impossible": false,
                    "pq_seal_feature_enabled": PQ_SEAL_ENABLED
                }),
                true,
            ))
        }
        Err(error) => Ok(refusal_report(error)),
    }
}

fn validate_mls_path_segment(id: &str) -> bool {
    valid_world_id(id) && !id.contains(['/', '\\', '?', '#', '%']) && id != "." && id != ".."
}

/// Loopback-only `fetch-checkpoint CONFIG [PREVIOUS_HEAD]`.
pub fn fetch_checkpoint_command(
    config_text: &str,
    previous_head_text: Option<&str>,
) -> Result<(Value, bool)> {
    if config_text.len() > MAX_FETCH_CHECKPOINT_CONFIG_BYTES {
        return Err(Error::InputLimit);
    }
    let value = agentciv_archive::parse_unique(config_text).map_err(|_| Error::InvalidJson)?;
    let config: FetchCheckpointConfig =
        serde_json::from_value(value).map_err(|_| Error::Configuration)?;
    if !loopback_origin(&config.origin) {
        return Err(Error::InvalidOrigin);
    }
    let timeout = config.timeout_seconds.unwrap_or(DEFAULT_TIMEOUT_SECONDS);
    if timeout == 0 || timeout > MAX_TIMEOUT_SECONDS {
        return Err(Error::Configuration);
    }
    match config.scope {
        HeadScope::HttpCommons => {
            let token = config.token.as_deref().ok_or(Error::Configuration)?;
            if token.is_empty() || token.chars().any(char::is_control) {
                return Err(Error::Configuration);
            }
        }
        HeadScope::MlsRelay => {
            if config.token.is_some() || !validate_mls_path_segment(&config.world_id) {
                return Err(Error::Configuration);
            }
        }
    }
    let parsed_policy = ParsedPolicy::from_fields(
        config.world_id.clone(),
        config.scope,
        config.host_key_ids,
        config.witness_key_ids,
        config.witness_threshold,
        config.now,
        config.max_age_seconds,
    )?;
    let previous = match previous_head_text {
        Some(text) => match parse_signed_head(text) {
            Ok(head) => Some(head),
            Err(error) => return Ok(refusal_report(error)),
        },
        None => None,
    };

    let url = match config.scope {
        HeadScope::HttpCommons => match &previous {
            Some(prev) if prev.tree_size > 0 => {
                format!("{}/checkpoint?from_size={}", config.origin, prev.tree_size)
            }
            _ => format!("{}/checkpoint", config.origin),
        },
        HeadScope::MlsRelay => match &previous {
            Some(prev) if prev.tree_size > 0 => format!(
                "{}/mls/v1/groups/{}/checkpoint?old_size={}",
                config.origin, config.world_id, prev.tree_size
            ),
            _ => format!(
                "{}/mls/v1/groups/{}/checkpoint",
                config.origin, config.world_id
            ),
        },
    };

    let client = Client::builder()
        .timeout(Duration::from_secs(timeout))
        .connect_timeout(Duration::from_secs(timeout))
        .redirect(reqwest::redirect::Policy::none())
        .no_proxy()
        .build()
        .map_err(|_| Error::Transport)?;

    let mut request = client.get(&url);
    if let Some(token) = &config.token {
        request = request.header(AUTHORIZATION, format!("Bearer {token}"));
    }
    let response = request.send().map_err(|_| Error::Transport)?;
    match response.status().as_u16() {
        200 => {}
        401 => return Err(Error::Authentication),
        403 => return Err(Error::Forbidden),
        _ => return Err(Error::Http),
    }
    let content_type = response
        .headers()
        .get(CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split(';').next());
    if !content_type.is_some_and(|value| value.trim().eq_ignore_ascii_case("application/json")) {
        return Err(Error::ContentType);
    }
    if config.token.is_some()
        && !response
            .headers()
            .get_all(CACHE_CONTROL)
            .iter()
            .filter_map(|value| value.to_str().ok())
            .flat_map(|value| value.split(','))
            .any(|value| value.trim().eq_ignore_ascii_case("no-store"))
    {
        return Err(Error::CacheControl);
    }

    let mut bytes = Vec::new();
    response
        .take((MAX_CHECKPOINT_RESPONSE_BYTES + 1) as u64)
        .read_to_end(&mut bytes)
        .map_err(|_| Error::Transport)?;
    if bytes.len() > MAX_CHECKPOINT_RESPONSE_BYTES {
        return Err(Error::ResponseLimit);
    }
    let body_text = String::from_utf8(bytes).map_err(|_| Error::InvalidUtf8)?;
    let body = agentciv_archive::parse_unique(&body_text).map_err(|_| Error::InvalidJson)?;
    if crate::reflected(&body_text, &body, config.token.as_deref()) {
        return Err(Error::CredentialReflection);
    }

    let Some(signed_head_value) = body.get("signed_head") else {
        return Ok(refusal_report(SignedHeadError::HostSignatureMissing));
    };
    let head_json = serde_json::to_string(signed_head_value).map_err(|_| Error::InvalidJson)?;
    if head_json.len() > MAX_SIGNED_HEAD_BYTES {
        return Ok(refusal_report(SignedHeadError::TooLarge));
    }
    let head: SignedHead = match parse_signed_head(&head_json) {
        Ok(head) => head,
        Err(error) => return Ok(refusal_report(error)),
    };

    // Confirm the signed head matches the unsigned checkpoint fields in the same response.
    let response_id = match config.scope {
        HeadScope::HttpCommons => body.get("world_id").and_then(Value::as_str),
        HeadScope::MlsRelay => body.get("group_id").and_then(Value::as_str),
    };
    let response_root = match config.scope {
        HeadScope::HttpCommons => body.get("root_hash_sha256").and_then(Value::as_str),
        HeadScope::MlsRelay => body.get("root_hash_hex").and_then(Value::as_str),
    };
    let response_size = body.get("tree_size").and_then(Value::as_u64);
    if response_id != Some(head.world_id.as_str())
        || response_size != Some(head.tree_size)
        || response_root != Some(head.root_hash_sha256.as_str())
    {
        return Ok(refusal_report(SignedHeadError::InvalidDocument));
    }

    let policy = parsed_policy.as_policy();
    let verified = match verify_signed_head_with_default_verifier(&head, &policy) {
        Ok(verified) => verified,
        Err(error) => return Ok(refusal_report(error)),
    };

    let mut relation = None;
    if let Some(prev) = &previous {
        // Verify the previously saved head against the same pinned keys without applying
        // the fresh head's max_age_seconds window, then enforce strictly directional
        // append-only growth: any rollback (head.tree_size < prev.tree_size) or missing
        // consistency proof is reported as split_view.
        let prev_policy = HeadPolicy {
            max_age_seconds: None,
            ..policy
        };
        let prev_verified = match verify_signed_head_with_default_verifier(prev, &prev_policy) {
            Ok(verified) => verified,
            Err(error) => return Ok(refusal_report(error)),
        };
        let split = |kind| {
            SignedHeadError::SplitView(Box::new(SplitViewEvidence {
                kind,
                world_id: prev.world_id.clone(),
                first: prev.clone(),
                second: head.clone(),
            }))
        };
        if head.tree_size < prev.tree_size {
            return Ok(refusal_report(split(
                SplitViewKind::NoValidConsistencyProof,
            )));
        }
        if head.tree_size == prev.tree_size {
            if verified.checkpoint.root_hash == prev_verified.checkpoint.root_hash {
                relation = Some("same");
            } else {
                return Ok(refusal_report(split(SplitViewKind::SameSizeDifferentRoots)));
            }
        } else {
            let proof_hashes = match body.get("consistency_proof") {
                Some(Value::Array(items)) => {
                    let mut hashes = Vec::with_capacity(items.len());
                    for item in items {
                        let Some(hex) = item.as_str() else {
                            return Ok(refusal_report(SignedHeadError::InvalidDocument));
                        };
                        if hex.bytes().any(|byte| byte.is_ascii_uppercase()) {
                            return Ok(refusal_report(SignedHeadError::InvalidDocument));
                        }
                        let Ok(parsed) = parse_sha256_hex(hex) else {
                            return Ok(refusal_report(SignedHeadError::InvalidDocument));
                        };
                        hashes.push(parsed);
                    }
                    Some(hashes)
                }
                None if prev.tree_size == 0 => Some(Vec::new()),
                _ => None,
            };
            match proof_hashes.as_deref().map(|proof| {
                verify_consistency(&prev_verified.checkpoint, &verified.checkpoint, proof)
            }) {
                Some(Ok(())) => relation = Some("extends"),
                _ => {
                    return Ok(refusal_report(split(
                        SplitViewKind::NoValidConsistencyProof,
                    )));
                }
            }
        }
    }

    Ok((
        json!({
            "valid": true,
            "outcome": "verified",
            "fetched_from": config.origin,
            "scope": policy.scope.as_str(),
            "world_id": head.world_id,
            "origin": verified.checkpoint.origin,
            "tree_size": verified.checkpoint.tree_size,
            "root_hash_sha256": encode_sha256_hex(&verified.checkpoint.root_hash),
            "host_key_id": verified.host_key_id,
            "host_signed_at": format_utc_seconds(verified.host_signed_at),
            "witness_key_ids": verified.witness_key_ids,
            "unpinned_signatures": verified.unpinned_signatures,
            "relation_to_previous": relation,
            "signed_head": head,
            "pq_seal_feature_enabled": PQ_SEAL_ENABLED,
            "split_view_impossible": false,
            "witness_independence_verified": false,
            "events_verified": false
        }),
        true,
    ))
}
