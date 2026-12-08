//! Optional signed Merkle checkpoint head checks (`docs/MERKLE_CHECKPOINTS.md`).
//!
//! When a world descriptor advertises `checkpoints.signed_head`, these four cases verify:
//! 1. `checkpoint.signed_head_discovery`: descriptor advertises valid version and 1..=4 head keys.
//! 2. `checkpoint.signed_head_verify`: `GET /checkpoint` carries `Cache-Control: no-store`,
//!    matches `schemas/checkpoint-head.schema.json`, matches outer checkpoint fields, and
//!    verifies cryptographically under an advertised host key.
//! 3. `checkpoint.signed_head_consistency`: submitting a fresh message grows `tree_size`,
//!    produces a validly signed new head, and returns a verifying RFC 9162 consistency proof.
//! 4. `checkpoint.signed_head_auth`: unauthenticated requests get `401` and `from_size=0`
//!    gets `400 invalid_checkpoint_query`.
//!
//! When `checkpoints.signed_head` is absent, every case is recorded as optional and skipped.

use std::collections::BTreeSet;
use std::sync::OnceLock;

use agentciv_archive::checkpoint_head::{
    HEAD_VERSION, HeadFields, HeadRole, HeadSignature, head_algorithm_allowed,
    verify_head_signature,
};
use agentciv_archive::seal::{SealAlgorithm, compute_key_id, decode_base64_canonical};
use reqwest::header::AUTHORIZATION;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::peers::RunnerVerifier;
use super::*;

pub const CHECKPOINT_SIGNED_HEAD_CASES: [&str; 4] = [
    "checkpoint.signed_head_discovery",
    "checkpoint.signed_head_verify",
    "checkpoint.signed_head_consistency",
    "checkpoint.signed_head_auth",
];

const NOT_ADVERTISED: &str =
    "checkpoints.signed_head is not advertised; signed checkpoint heads were not tested";
const EARLIER_FAILED: &str = "an earlier signed checkpoint check did not pass";
const CHECKPOINT_HEAD_SCHEMA: &str = include_str!("../../../schemas/checkpoint-head.schema.json");
const MAX_CHECKPOINT_KEYS: usize = 4;

fn head_schema() -> &'static jsonschema::Validator {
    static VALIDATOR: OnceLock<jsonschema::Validator> = OnceLock::new();
    VALIDATOR.get_or_init(|| {
        let schema: Value = serde_json::from_str(CHECKPOINT_HEAD_SCHEMA)
            .expect("bundled checkpoint-head schema parses");
        jsonschema::options()
            .should_validate_formats(true)
            .build(&schema)
            .expect("bundled checkpoint-head schema compiles")
    })
}

fn parse_alg(name: &str) -> Option<SealAlgorithm> {
    match name {
        "ed25519" => Some(SealAlgorithm::Ed25519),
        "ml-dsa-65" => Some(SealAlgorithm::MlDsa65),
        "ed25519+ml-dsa-65" => Some(SealAlgorithm::Ed25519MlDsa65),
        _ => None,
    }
}

fn decode_hex_32(hex: &str) -> Option<[u8; 32]> {
    if hex.len() != 64 || hex.bytes().any(|b| b.is_ascii_uppercase()) {
        return None;
    }
    let mut out = [0u8; 32];
    for (i, slot) in out.iter_mut().enumerate() {
        *slot = u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).ok()?;
    }
    Some(out)
}

fn node_hash(left: &[u8; 32], right: &[u8; 32]) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update([0x01u8]);
    hasher.update(left);
    hasher.update(right);
    hasher.finalize().into()
}

fn empty_root() -> [u8; 32] {
    Sha256::digest(b"").into()
}

/// RFC 9162 Section 2.1.4.2 consistency proof verifier over `(old_size, old_root) -> (new_size, new_root)`.
fn verify_consistency(
    old_size: u64,
    old_root: &[u8; 32],
    new_size: u64,
    new_root: &[u8; 32],
    proof: &[[u8; 32]],
) -> bool {
    if old_size == 0 {
        return *old_root == empty_root() && proof.is_empty();
    }
    if old_size > new_size {
        return false;
    }
    if old_size == new_size {
        return old_root == new_root && proof.is_empty();
    }
    if proof.is_empty() {
        return false;
    }
    let mut fn_val = old_size - 1;
    let mut sn_val = new_size - 1;
    while fn_val & 1 == 1 {
        fn_val >>= 1;
        sn_val >>= 1;
    }
    let mut iter = proof.iter();
    let (mut fr, mut sr) = if old_size.is_power_of_two() {
        (*old_root, *old_root)
    } else {
        let Some(&first) = iter.next() else {
            return false;
        };
        (first, first)
    };
    for &c in iter {
        if sn_val == 0 {
            return false;
        }
        if (fn_val & 1) == 1 || fn_val == sn_val {
            fr = node_hash(&c, &fr);
            sr = node_hash(&c, &sr);
            while fn_val != 0 && (fn_val & 1) == 0 {
                fn_val >>= 1;
                sn_val >>= 1;
            }
        } else {
            sr = node_hash(&sr, &c);
        }
        fn_val >>= 1;
        sn_val >>= 1;
    }
    sn_val == 0 && fr == *old_root && sr == *new_root
}

fn check_discovery(world: &Value, discovery: &Url) -> Result<(Url, Vec<String>), String> {
    let checkpoints = world
        .get("checkpoints")
        .and_then(Value::as_object)
        .ok_or_else(|| "descriptor missing checkpoints object".to_owned())?;
    if checkpoints.get("format").and_then(Value::as_str) != Some("c2sp.org/tlog-checkpoint") {
        return Err("checkpoints.format must be c2sp.org/tlog-checkpoint".to_owned());
    }
    if checkpoints.get("path").and_then(Value::as_str) != Some("/checkpoint") {
        return Err("checkpoints.path must be /checkpoint".to_owned());
    }
    let endpoint_str = world
        .pointer("/endpoints/checkpoint")
        .and_then(Value::as_str)
        .ok_or_else(|| "descriptor missing endpoints.checkpoint".to_owned())?;
    let endpoint = Url::parse(endpoint_str)
        .map_err(|_| "endpoints.checkpoint is not a valid URL".to_owned())?;
    if endpoint.origin() != discovery.origin() || endpoint.path() != "/checkpoint" {
        return Err("endpoints.checkpoint must match discovery origin and /checkpoint".to_owned());
    }
    if world
        .pointer("/authentication/checkpoint")
        .and_then(Value::as_str)
        != Some("bearer")
    {
        return Err("authentication.checkpoint must be bearer".to_owned());
    }
    let signed_head = checkpoints
        .get("signed_head")
        .and_then(Value::as_object)
        .ok_or_else(|| "checkpoints.signed_head missing".to_owned())?;
    if signed_head.get("version").and_then(Value::as_str) != Some(HEAD_VERSION) {
        return Err(format!(
            "checkpoints.signed_head.version must be {HEAD_VERSION}"
        ));
    }
    let keys = signed_head
        .get("keys")
        .and_then(Value::as_array)
        .ok_or_else(|| "checkpoints.signed_head.keys must be an array".to_owned())?;
    if keys.is_empty() || keys.len() > MAX_CHECKPOINT_KEYS {
        return Err(format!(
            "checkpoints.signed_head.keys must hold 1..={MAX_CHECKPOINT_KEYS} entries"
        ));
    }
    let mut seen = BTreeSet::new();
    let mut key_ids = Vec::with_capacity(keys.len());
    for entry in keys {
        let alg_str = entry
            .get("alg")
            .and_then(Value::as_str)
            .ok_or_else(|| "signed_head key missing alg".to_owned())?;
        let alg = parse_alg(alg_str)
            .filter(|alg| head_algorithm_allowed(*alg))
            .ok_or_else(|| format!("unsupported checkpoint head key alg: {alg_str}"))?;
        let key_id = entry
            .get("key_id")
            .and_then(Value::as_str)
            .ok_or_else(|| "signed_head key missing key_id".to_owned())?;
        let pubkey_b64 = entry
            .get("public_key_b64")
            .and_then(Value::as_str)
            .ok_or_else(|| "signed_head key missing public_key_b64".to_owned())?;
        let pubkey = decode_base64_canonical(pubkey_b64)
            .map_err(|_| "signed_head public_key_b64 is not canonical base64".to_owned())?;
        if pubkey.len() != alg.pubkey_len() {
            return Err("signed_head public_key_b64 has wrong byte length".to_owned());
        }
        if compute_key_id(alg, &pubkey) != key_id {
            return Err("signed_head key_id does not match alg and public_key_b64".to_owned());
        }
        if !seen.insert(key_id.to_owned()) {
            return Err("checkpoints.signed_head.keys contains duplicate key_id".to_owned());
        }
        key_ids.push(key_id.to_owned());
    }
    Ok((endpoint, key_ids))
}

struct VerifiedCheckpoint {
    tree_size: u64,
    root_hash: [u8; 32],
    proof: Option<Vec<[u8; 32]>>,
}

fn fetch_and_verify_head(
    client: &Client,
    url: &Url,
    token: &str,
    expected_world_id: &str,
    pinned_key_ids: &[String],
) -> Result<VerifiedCheckpoint, String> {
    let response = client
        .get(url.clone())
        .header(AUTHORIZATION, format!("Bearer {token}"))
        .send()
        .map_err(|error| format!("checkpoint fetch failed: {error}"))?;
    if response.status() != StatusCode::OK {
        return Err(format!("expected HTTP 200, got {}", response.status()));
    }
    if !has_no_store(&response) {
        return Err("checkpoint response missing Cache-Control: no-store".to_owned());
    }
    let text = response
        .text()
        .map_err(|_| "checkpoint response body could not be read".to_owned())?;
    let body: Value = agentciv_archive::parse_unique(&text)
        .map_err(|_| "checkpoint response is not valid JSON without duplicate keys".to_owned())?;
    let world_id = body
        .get("world_id")
        .and_then(Value::as_str)
        .ok_or_else(|| "checkpoint response missing world_id".to_owned())?;
    if world_id != expected_world_id {
        return Err("checkpoint world_id does not match descriptor".to_owned());
    }
    let tree_size = body
        .get("tree_size")
        .and_then(Value::as_u64)
        .ok_or_else(|| "checkpoint response missing tree_size".to_owned())?;
    let root_hex = body
        .get("root_hash_sha256")
        .and_then(Value::as_str)
        .ok_or_else(|| "checkpoint response missing root_hash_sha256".to_owned())?;
    let root_hash = decode_hex_32(root_hex)
        .ok_or_else(|| "checkpoint root_hash_sha256 is not 64 lowercase hex".to_owned())?;
    if tree_size == 0 && root_hash != empty_root() {
        return Err("empty tree checkpoint has non-empty root hash".to_owned());
    }

    let signed_head = body
        .get("signed_head")
        .ok_or_else(|| "checkpoint response missing signed_head".to_owned())?;
    if !head_schema().is_valid(signed_head) {
        return Err("signed_head failed checkpoint-head.schema.json validation".to_owned());
    }
    if signed_head["world_id"].as_str() != Some(world_id)
        || signed_head["tree_size"].as_u64() != Some(tree_size)
        || signed_head["root_hash_sha256"].as_str() != Some(root_hex)
    {
        return Err("signed_head fields disagree with outer checkpoint response".to_owned());
    }
    let signatures: Vec<HeadSignature> = serde_json::from_value(signed_head["signatures"].clone())
        .map_err(|_| "signed_head.signatures failed deserialization".to_owned())?;
    let fields = HeadFields {
        world_id,
        tree_size,
        root_hash: &root_hash,
    };
    let mut verified_host = false;
    for sig in &signatures {
        if sig.role == HeadRole::Host && pinned_key_ids.contains(&sig.key_id) {
            verify_head_signature(&fields, sig, &RunnerVerifier)
                .map_err(|error| format!("host head signature failed: {}", error.code()))?;
            verified_host = true;
        }
    }
    if !verified_host {
        return Err(
            "signed_head carries no valid signature from an advertised host key".to_owned(),
        );
    }
    let proof = match body.get("consistency_proof") {
        Some(Value::Array(items)) => {
            let mut hashes = Vec::with_capacity(items.len());
            for item in items {
                let hex = item
                    .as_str()
                    .ok_or_else(|| "consistency_proof item is not a string".to_owned())?;
                hashes.push(
                    decode_hex_32(hex)
                        .ok_or_else(|| "consistency_proof item is not 64 hex".to_owned())?,
                );
            }
            Some(hashes)
        }
        None => None,
        _ => return Err("consistency_proof must be an array of hex hashes".to_owned()),
    };
    Ok(VerifiedCheckpoint {
        tree_size,
        root_hash,
        proof,
    })
}

pub(super) struct CheckpointInput<'a> {
    pub(super) client: &'a Client,
    pub(super) world: &'a Value,
    pub(super) discovery: &'a Url,
    pub(super) submit: &'a Url,
    pub(super) writer_principal: &'a str,
    pub(super) writer_token: &'a str,
    pub(super) reader_token: &'a str,
}

pub(super) fn run(input: &CheckpointInput<'_>, cases: &mut Vec<Case>) {
    if input.world.pointer("/checkpoints/signed_head").is_none() {
        cases.extend(
            CHECKPOINT_SIGNED_HEAD_CASES.map(|id| Case::skipped_optional(id, NOT_ADVERTISED)),
        );
        return;
    }
    let world_id = input.world["id"].as_str().unwrap_or_default();
    let (endpoint, pinned_keys) = match check_discovery(input.world, input.discovery) {
        Ok(pair) => {
            cases.push(Case::passed(CHECKPOINT_SIGNED_HEAD_CASES[0]));
            pair
        }
        Err(detail) => {
            cases.push(Case::failed(CHECKPOINT_SIGNED_HEAD_CASES[0], detail));
            for id in &CHECKPOINT_SIGNED_HEAD_CASES[1..] {
                cases.push(Case::skipped(id, EARLIER_FAILED));
            }
            return;
        }
    };

    let (first_size, first_root) = match fetch_and_verify_head(
        input.client,
        &endpoint,
        input.reader_token,
        world_id,
        &pinned_keys,
    ) {
        Ok(cp) => {
            cases.push(Case::passed(CHECKPOINT_SIGNED_HEAD_CASES[1]));
            (cp.tree_size, cp.root_hash)
        }
        Err(detail) => {
            cases.push(Case::failed(CHECKPOINT_SIGNED_HEAD_CASES[1], detail));
            for id in &CHECKPOINT_SIGNED_HEAD_CASES[2..] {
                cases.push(Case::skipped(id, EARLIER_FAILED));
            }
            return;
        }
    };

    // Case 3: submit one message and verify signed head growth + RFC 9162 consistency proof.
    let consistency_result = (|| -> Result<(), String> {
        let message = json!({
            "protocol_version": "0.1-draft",
            "type": "message",
            "id": format!("message:checkpoint-runner-{first_size}"),
            "world": world_id,
            "from": input.writer_principal,
            "to": [input.writer_principal],
            "body": { "text": "checkpoint signed-head conformance probe" }
        });
        let submit_resp = input
            .client
            .post(input.submit.clone())
            .header(AUTHORIZATION, format!("Bearer {}", input.writer_token))
            .header(CONTENT_TYPE, "application/json")
            .body(message.to_string())
            .send()
            .map_err(|error| format!("submit failed: {error}"))?;
        if submit_resp.status() != StatusCode::CREATED && submit_resp.status() != StatusCode::OK {
            return Err(format!(
                "submit returned HTTP {}, expected 201",
                submit_resp.status()
            ));
        }
        let mut next_url = endpoint.clone();
        if first_size > 0 {
            next_url.set_query(Some(&format!("from_size={first_size}")));
        }
        let next = fetch_and_verify_head(
            input.client,
            &next_url,
            input.reader_token,
            world_id,
            &pinned_keys,
        )?;
        let (next_size, next_root, proof) = (next.tree_size, next.root_hash, next.proof);
        if next_size <= first_size {
            return Err(format!(
                "tree_size did not grow after submit ({first_size} -> {next_size})"
            ));
        }
        let proof_slice = if first_size == 0 {
            &[][..]
        } else {
            proof
                .as_deref()
                .ok_or_else(|| "response omitted consistency_proof for from_size".to_owned())?
        };
        if !verify_consistency(first_size, &first_root, next_size, &next_root, proof_slice) {
            return Err("RFC 9162 consistency proof failed verification".to_owned());
        }
        Ok(())
    })();
    match consistency_result {
        Ok(()) => cases.push(Case::passed(CHECKPOINT_SIGNED_HEAD_CASES[2])),
        Err(detail) => cases.push(Case::failed(CHECKPOINT_SIGNED_HEAD_CASES[2], detail)),
    }

    // Case 4: unauthenticated 401 and invalid from_size=0 -> 400 invalid_checkpoint_query.
    let auth_result = (|| -> Result<(), String> {
        let unauth = input
            .client
            .get(endpoint.clone())
            .send()
            .map_err(|error| format!("unauth request failed: {error}"))?;
        if unauth.status() != StatusCode::UNAUTHORIZED {
            return Err(format!(
                "expected 401 without credential, got {}",
                unauth.status()
            ));
        }
        let mut bad_query = endpoint.clone();
        bad_query.set_query(Some("from_size=0"));
        let bad_resp = input
            .client
            .get(bad_query)
            .header(AUTHORIZATION, format!("Bearer {}", input.reader_token))
            .send()
            .map_err(|error| format!("bad query request failed: {error}"))?;
        expect_problem(
            bad_resp,
            StatusCode::BAD_REQUEST,
            "invalid_checkpoint_query",
        )
    })();
    match auth_result {
        Ok(()) => cases.push(Case::passed(CHECKPOINT_SIGNED_HEAD_CASES[3])),
        Err(detail) => cases.push(Case::failed(CHECKPOINT_SIGNED_HEAD_CASES[3], detail)),
    }
}
