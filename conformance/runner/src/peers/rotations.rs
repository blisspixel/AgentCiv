//! Optional `discovery.room_key_rotations` checks (`docs/PEER_LIST.md` section 16): the
//! descriptor names an unauthenticated rotation endpoint on its own origin, the served bytes are
//! a complete chain of rotation statements for this world and origin that ends at the
//! descriptor's `room_keys`, no credential changes them, and other methods are refused.
//!
//! The chain is judged by `agentciv_archive::room_key_rotation`, the workspace's one
//! implementation of those checks, with this runner's signature backend. The runner pins
//! nothing and holds no earlier document, so it cannot tell an operator's rotation from a
//! thief's, and rollback is not tested. A passing report says the chain is consistent and
//! signed, not who operates the room.
use agentciv_archive::room_key_rotation::{
    MAX_ROTATIONS_BYTES, RotationError, RotationOptions, verify_room_key_rotations_bytes,
};

use super::*;

pub const ROOM_KEY_ROTATION_CASES: [&str; 4] = [
    "peers.rotations_discovery",
    "peers.rotations_fetch",
    "peers.rotations_chain",
    "peers.rotations_access",
];
const CAPABILITY: &str = "discovery.room_key_rotations";
const ROOM_KEYS_PATH: &str = "/.well-known/agentciv-room-keys.json";
const NOT_ADVERTISED: &str =
    "discovery.room_key_rotations is not advertised; room key rotation statements were not tested";
const NO_DISCOVERY: &str = "room key rotation discovery did not pass";
const NO_FETCH: &str = "the room key rotation statements could not be fetched";

fn advertised(world: &Value) -> bool {
    world["capabilities"]
        .as_array()
        .is_some_and(|items| items.iter().any(|item| item == CAPABILITY))
}

/// The rotation endpoint and the key ids of the descriptor's room keys.
fn check_discovery(world: &Value, discovery: &Url) -> Result<(Url, Vec<String>), String> {
    let url = endpoint_url(discovery, world, "room_key_rotations")?;
    if url.path() != ROOM_KEYS_PATH || url.query().is_some() {
        return Err(format!(
            "the room_key_rotations endpoint is not {ROOM_KEYS_PATH}"
        ));
    }
    if world["authentication"]["room_key_rotations"] != "none" {
        return Err("the room_key_rotations endpoint must be declared unauthenticated".to_owned());
    }
    Ok((url, room_key_ids(world)?))
}

/// `GET` gives the document with its digest `ETag` and a bounded public cache lifetime, and
/// `HEAD` gives the same headers without a body.
fn check_fetch(client: &Client, url: &Url, fetched: &Fetched) -> Result<(), String> {
    check_representation(fetched, &fetched.body)?;
    if fetched.body.len() > MAX_ROTATIONS_BYTES {
        return Err("the rotation document exceeds 262144 bytes".to_owned());
    }
    max_age(fetched.cache.as_deref())?;
    let head = send_capped(client.head(url.clone()), MAX_ROTATIONS_BYTES)?;
    check_representation(&head, &fetched.body).map_err(|detail| format!("HEAD: {detail}"))?;
    if !head.body.is_empty() {
        return Err("HEAD returned a body".to_owned());
    }
    Ok(())
}

/// The chain verifies for this world and origin and ends at the descriptor's room keys.
fn check_chain(
    world: &Value,
    discovery: &Url,
    key_ids: &[String],
    body: &[u8],
) -> Result<Value, RotationError> {
    let report = verify_room_key_rotations_bytes(
        body,
        &RotationOptions {
            now: now_unix(),
            trusted_key_ids: &[],
            current_key_ids: Some(key_ids),
            previous: None,
            expect_origin: Some(&discovery.origin().ascii_serialization()),
            expect_world_id: world["id"].as_str(),
        },
        &RunnerVerifier,
    )?;
    Ok(json!({
        "first_sequence": report.first_sequence,
        "last_sequence": report.last_sequence,
        "head_key_ids": report.head_key_ids,
        "prerotation": report.prerotation,
        "commitments_satisfied": report.commitments_satisfied,
        "pinned": false,
        "rollback_checked": false
    }))
}

pub(crate) fn run(input: &PeersInput<'_>, cases: &mut Vec<Case>) {
    if !advertised(input.world) {
        cases.extend(ROOM_KEY_ROTATION_CASES.map(|id| Case::skipped_optional(id, NOT_ADVERTISED)));
        return;
    }
    let (url, key_ids) = match check_discovery(input.world, input.discovery) {
        Ok(found) => found,
        Err(detail) => {
            cases.push(Case::failed(ROOM_KEY_ROTATION_CASES[0], detail));
            skip_ids(cases, &ROOM_KEY_ROTATION_CASES[1..], NO_DISCOVERY);
            return;
        }
    };
    cases.push(Case::passed(ROOM_KEY_ROTATION_CASES[0]));
    let fetched = match send_capped(input.client.get(url.clone()), MAX_ROTATIONS_BYTES) {
        Ok(fetched) => fetched,
        Err(detail) => {
            cases.push(Case::failed(ROOM_KEY_ROTATION_CASES[1], detail));
            skip_ids(cases, &ROOM_KEY_ROTATION_CASES[2..], NO_FETCH);
            return;
        }
    };
    cases.push(result_case(
        ROOM_KEY_ROTATION_CASES[1],
        check_fetch(input.client, &url, &fetched),
    ));
    cases.push(
        match check_chain(input.world, input.discovery, &key_ids, &fetched.body) {
            Ok(evidence) => {
                let mut case = Case::passed(ROOM_KEY_ROTATION_CASES[2]);
                case.evidence = Some(evidence);
                case
            }
            Err(error) => Case::failed(
                ROOM_KEY_ROTATION_CASES[2],
                format!("room key rotations refused: {}", error.code()),
            ),
        },
    );
    let access = credential_independent(input, &url, &fetched, MAX_ROTATIONS_BYTES)
        .and_then(|evidence| methods(input.client, &url).map(|()| evidence));
    cases.push(match access {
        Ok(evidence) => {
            let mut case = Case::passed(ROOM_KEY_ROTATION_CASES[3]);
            case.evidence = Some(evidence);
            case
        }
        Err(detail) => Case::failed(ROOM_KEY_ROTATION_CASES[3], detail),
    });
}
