//! `verify-room-key-rotations FILE [--now TIME] [--trusted-key-id HEX]... [--current-key-id HEX]...
//! [--previous FILE] [--expect-origin ORIGIN]`: offline verification of a saved room key
//! rotation document.
//!
//! `sign-room-key-rotation DRAFT KEYFILE --out FILE [--now TIME] [--previous FILE]
//! [--commit-next-key PUBKEYFILE]... [--commit-digest-alg sha256|sha3-256]`: add one signature
//! to the newest statement, check the result with the same verifier, and write a new file. With
//! `--commit-next-key`, the newest statement first commits to the room's following key set,
//! given as public keys only (each file a `room_keys` entry: `alg`, `public_key_b64`, and
//! optionally `key_id`). It prints public values only and never contacts a network.

use agentciv_archive::Result;
use agentciv_archive::SealAlgorithm;
use agentciv_archive::issue::files::{ensure_absent, read_key_file, write_new};
use agentciv_archive::issue::{MlDsaRandomness, SealKey};
use agentciv_archive::peer_list_issue::peer_list_algorithm_allowed;
use agentciv_archive::room_key_commitment::{
    CommitmentDigest, CommittedKey, MAX_COMMITTED_KEYS, NextKeyCommitment, commit_to_keys,
};
use agentciv_archive::room_key_rotation::{
    MAX_ROTATION_CALLER_KEY_IDS, MAX_ROTATIONS_BYTES, RotationError, RotationOptions,
    verify_room_key_rotations_with_default_verifier,
};
use agentciv_archive::room_key_rotation_issue::{SignRotationOptions, sign_room_key_rotation};
use agentciv_archive::timestamp::parse_utc_seconds;
use serde::Deserialize;
use serde_json::{Value, json};

/// Largest public key file `--commit-next-key` reads: one composite public key in base64 and a
/// key id fit well inside it.
const MAX_PUBLIC_KEY_FILE_BYTES: usize = 8 * 1024;
const INVALID_COMMITMENT_KEY: &str = "invalid_commitment_key";

/// A public key file for `--commit-next-key`: a world descriptor's `room_keys` entry. A key
/// file that holds a private key has other members and is refused.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PublicKeyFile {
    alg: SealAlgorithm,
    public_key_b64: String,
    key_id: Option<String>,
}

fn read_public_key(path: &str) -> Result<CommittedKey> {
    let text = super::read_bounded(path, MAX_PUBLIC_KEY_FILE_BYTES, INVALID_COMMITMENT_KEY)?;
    let file: PublicKeyFile = serde_json::from_str(&text).map_err(|_| INVALID_COMMITMENT_KEY)?;
    if !peer_list_algorithm_allowed(file.alg) {
        return Err("room_key_algorithm_not_allowed");
    }
    let key = CommittedKey {
        alg: file.alg,
        public_key_b64: file.public_key_b64,
    };
    let key_id = key.key_id().map_err(|_| INVALID_COMMITMENT_KEY)?;
    if file.key_id.is_some_and(|stated| stated != key_id) {
        return Err(INVALID_COMMITMENT_KEY);
    }
    Ok(key)
}

/// The commitment `--commit-next-key` asks for, bound to the draft's world and origin.
fn requested_commitment(
    draft: &str,
    key_paths: &[&String],
    digest: Option<&String>,
) -> Result<Option<NextKeyCommitment>> {
    if key_paths.is_empty() {
        return if digest.is_some() {
            Err(super::USAGE)
        } else {
            Ok(None)
        };
    }
    let digest = match digest {
        Some(name) => CommitmentDigest::parse(name).ok_or("unsupported_digest_algorithm")?,
        None => CommitmentDigest::Sha256,
    };
    if key_paths.len() > MAX_COMMITTED_KEYS {
        return Err("too_many_key_ids");
    }
    let keys = key_paths
        .iter()
        .map(|path| read_public_key(path))
        .collect::<Result<Vec<_>>>()?;
    // The draft is parsed only for its world and origin; the signing library checks the rest.
    let room: RoomScope =
        serde_json::from_str(draft).map_err(|_| "invalid_room_key_rotations_schema")?;
    commit_to_keys(digest, &room.world_id, &room.origin, &keys)
        .map(Some)
        .ok_or(INVALID_COMMITMENT_KEY)
}

#[derive(Deserialize)]
struct RoomScope {
    world_id: String,
    origin: String,
}

#[derive(Default)]
struct Arguments<'a> {
    file: Option<&'a str>,
    now: Option<i64>,
    trusted_key_ids: Vec<String>,
    current_key_ids: Option<Vec<String>>,
    previous: Option<&'a str>,
    expect_origin: Option<&'a str>,
}

fn is_key_id(text: &str) -> bool {
    text.len() == 64
        && text
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

fn push_key_id(ids: &mut Vec<String>, text: Option<&String>) -> Result<()> {
    let text = text.ok_or(super::USAGE)?;
    if !is_key_id(text) {
        return Err("invalid_key_id");
    }
    if ids.len() == MAX_ROTATION_CALLER_KEY_IDS {
        return Err("too_many_key_ids");
    }
    ids.push(text.clone());
    Ok(())
}

fn parse_arguments(args: &[String]) -> Result<Arguments<'_>> {
    let mut parsed = Arguments::default();
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        match arg.as_str() {
            "--now" if parsed.now.is_none() => {
                let text = rest.next().ok_or(super::USAGE)?;
                parsed.now = Some(parse_utc_seconds(text).ok_or("invalid_evaluation_time")?);
            }
            "--trusted-key-id" => push_key_id(&mut parsed.trusted_key_ids, rest.next())?,
            "--current-key-id" => push_key_id(
                parsed.current_key_ids.get_or_insert_with(Vec::new),
                rest.next(),
            )?,
            "--previous" if parsed.previous.is_none() => {
                parsed.previous = Some(rest.next().ok_or(super::USAGE)?);
            }
            "--expect-origin" if parsed.expect_origin.is_none() => {
                parsed.expect_origin = Some(rest.next().ok_or(super::USAGE)?);
            }
            flag if flag.starts_with("--") => return Err(super::USAGE),
            path if parsed.file.is_none() => parsed.file = Some(path),
            _ => return Err(super::USAGE),
        }
    }
    Ok(parsed)
}

fn failure(error: RotationError) -> (Value, bool) {
    (
        json!({"valid": false, "error": error.code(), "authority_transferred": false}),
        false,
    )
}

fn read_previous(path: Option<&str>) -> Result<Option<String>> {
    path.map(|path| {
        super::read_bounded(path, MAX_ROTATIONS_BYTES, "invalid_previous_rotations")
            .map_err(|_| "invalid_previous_rotations")
    })
    .transpose()
}

/// Run `verify-room-key-rotations`. Input errors return `Err`; a document that fails
/// verification returns a report with `valid: false` and failure status.
pub fn run(args: &[String]) -> Result<(Value, bool)> {
    let parsed = parse_arguments(args)?;
    let path = parsed.file.ok_or(super::USAGE)?;
    let now = match parsed.now {
        Some(seconds) => seconds,
        None => super::now_seconds()?,
    };
    let too_large = RotationError::TooLarge.code();
    let text = match super::read_bounded(path, MAX_ROTATIONS_BYTES, too_large) {
        Ok(text) => text,
        Err(code) if code == too_large => return Ok(failure(RotationError::TooLarge)),
        Err(code) => return Err(code),
    };
    let previous = read_previous(parsed.previous)?;
    let options = RotationOptions {
        now,
        trusted_key_ids: &parsed.trusted_key_ids,
        current_key_ids: parsed.current_key_ids.as_deref(),
        previous: previous.as_deref(),
        expect_origin: parsed.expect_origin,
        expect_world_id: None,
    };
    match verify_room_key_rotations_with_default_verifier(&text, &options) {
        Ok(report) => Ok((
            serde_json::to_value(report).map_err(|_| "serialization_failed")?,
            true,
        )),
        Err(error) => Ok(failure(error)),
    }
}

/// Run `sign-room-key-rotation`. Every failure returns `Err` with one code and writes nothing.
pub fn run_sign(args: &[String]) -> Result<(Value, bool)> {
    let mut positional = Vec::new();
    let (mut out, mut now, mut previous) = (None, None, None);
    let (mut commit_keys, mut digest) = (Vec::new(), None);
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        match arg.as_str() {
            "--out" if out.is_none() => out = Some(rest.next().ok_or(super::USAGE)?),
            "--commit-next-key" => commit_keys.push(rest.next().ok_or(super::USAGE)?),
            "--commit-digest-alg" if digest.is_none() => {
                digest = Some(rest.next().ok_or(super::USAGE)?);
            }
            "--now" if now.is_none() => {
                let text = rest.next().ok_or(super::USAGE)?;
                now = Some(parse_utc_seconds(text).ok_or("invalid_evaluation_time")?);
            }
            "--previous" if previous.is_none() => {
                previous = Some(rest.next().ok_or(super::USAGE)?);
            }
            flag if flag.starts_with("--") => return Err(super::USAGE),
            path => positional.push(path),
        }
    }
    let ([draft, key_path], Some(out)) = (positional.as_slice(), out) else {
        return Err(super::USAGE);
    };
    let out = std::path::Path::new(out);
    ensure_absent(out)?;
    let key_text = read_key_file(std::path::Path::new(key_path))?;
    let key = SealKey::parse_key_file(&key_text).map_err(|error| error.code())?;
    let draft = super::read_bounded(draft, MAX_ROTATIONS_BYTES, RotationError::TooLarge.code())?;
    let previous = read_previous(previous.map(String::as_str))?;
    let commitment = requested_commitment(&draft, &commit_keys, digest)?;
    let now = match now {
        Some(seconds) => seconds,
        None => super::now_seconds()?,
    };
    let options = SignRotationOptions {
        commitment: commitment.as_ref(),
        now,
        previous: previous.as_deref(),
        randomness: MlDsaRandomness::Hedged,
    };
    let signed = sign_room_key_rotation(&draft, &key, &options).map_err(|error| error.code())?;
    write_new(out, signed.file.as_bytes(), false)?;
    let mut report = serde_json::to_value(signed.report).map_err(|_| "serialization_failed")?;
    report["written"] = json!(out.display().to_string());
    Ok((report, true))
}
