//! `verify-peer-list LIST [--now TIME] [--trusted-key-id HEX]... [--previous LIST]
//! [--expect-origin ORIGIN]`: offline verification of a saved signed peer list.
//!
//! `sign-peer-list DRAFT KEYFILE --out LIST [--now TIME] [--previous LIST]`: offline issuing.
//! It adds one signature from a local key file, checks the result with the same verifier, and
//! writes a new file. It prints public values only and never contacts a network.

use agentciv_archive::Result;
use agentciv_archive::issue::files::{ensure_absent, read_key_file, write_new};
use agentciv_archive::issue::{MlDsaRandomness, SealKey};
use agentciv_archive::peer_list::{
    MAX_PEER_LIST_BYTES, MAX_TRUSTED_KEY_IDS, PeerListError, PeerListOptions,
    verify_peer_list_with_default_verifier,
};
use agentciv_archive::peer_list_issue::{SignPeerListOptions, sign_peer_list};
use agentciv_archive::timestamp::parse_utc_seconds;
use serde_json::{Value, json};

#[derive(Default)]
struct Arguments<'a> {
    list: Option<&'a str>,
    now: Option<i64>,
    trusted_key_ids: Vec<String>,
    previous: Option<&'a str>,
    expect_origin: Option<&'a str>,
}

fn is_key_id(text: &str) -> bool {
    text.len() == 64
        && text
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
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
            "--trusted-key-id" => {
                let text = rest.next().ok_or(super::USAGE)?;
                if !is_key_id(text) {
                    return Err("invalid_trusted_key_id");
                }
                if parsed.trusted_key_ids.len() == MAX_TRUSTED_KEY_IDS {
                    return Err("too_many_trusted_key_ids");
                }
                parsed.trusted_key_ids.push(text.clone());
            }
            "--previous" if parsed.previous.is_none() => {
                parsed.previous = Some(rest.next().ok_or(super::USAGE)?);
            }
            "--expect-origin" if parsed.expect_origin.is_none() => {
                parsed.expect_origin = Some(rest.next().ok_or(super::USAGE)?);
            }
            flag if flag.starts_with("--") => return Err(super::USAGE),
            path if parsed.list.is_none() => parsed.list = Some(path),
            _ => return Err(super::USAGE),
        }
    }
    Ok(parsed)
}

fn failure(error: PeerListError) -> (Value, bool) {
    (
        json!({"valid": false, "error": error.code(), "listing_is_endorsement": false,
            "authority_transferred": false}),
        false,
    )
}

/// Run the command. Input errors (usage, unreadable file, bad option) return `Err`;
/// a list that fails verification returns a report with `valid: false` and failure status.
pub fn run(args: &[String]) -> Result<(Value, bool)> {
    let parsed = parse_arguments(args)?;
    let list_path = parsed.list.ok_or(super::USAGE)?;
    let now = match parsed.now {
        Some(seconds) => seconds,
        None => super::now_seconds()?,
    };
    let list = super::read_bounded(list_path, MAX_PEER_LIST_BYTES, "peer_list_too_large");
    let list = match list {
        Ok(text) => text,
        Err("peer_list_too_large") => return Ok(failure(PeerListError::TooLarge)),
        Err(code) => return Err(code),
    };
    let previous = match parsed.previous {
        Some(path) => Some(
            super::read_bounded(path, MAX_PEER_LIST_BYTES, "invalid_previous_list")
                .map_err(|_| "invalid_previous_list")?,
        ),
        None => None,
    };
    let options = PeerListOptions {
        now,
        trusted_key_ids: &parsed.trusted_key_ids,
        previous: previous.as_deref(),
        expect_origin: parsed.expect_origin,
        expect_world_id: None,
    };
    match verify_peer_list_with_default_verifier(&list, &options) {
        Ok(report) => Ok((
            serde_json::to_value(report).map_err(|_| "serialization_failed")?,
            true,
        )),
        Err(error) => Ok(failure(error)),
    }
}

/// Run `sign-peer-list`. Every failure returns `Err` with one code and writes nothing.
///
/// The output path is checked first, then the key file (owner-only on Unix), then the draft.
/// The key is read only from the named file and no part of it is printed.
pub fn run_sign(args: &[String]) -> Result<(Value, bool)> {
    let mut positional = Vec::new();
    let (mut out, mut now, mut previous) = (None, None, None);
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        match arg.as_str() {
            "--out" if out.is_none() => out = Some(rest.next().ok_or(super::USAGE)?),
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
    let too_large = PeerListError::TooLarge.code();
    let draft = super::read_bounded(draft, MAX_PEER_LIST_BYTES, too_large)?;
    let previous = previous
        .map(|path| {
            super::read_bounded(path, MAX_PEER_LIST_BYTES, "invalid_previous_list")
                .map_err(|_| "invalid_previous_list")
        })
        .transpose()?;
    let now = match now {
        Some(seconds) => seconds,
        None => super::now_seconds()?,
    };
    let options = SignPeerListOptions {
        now,
        previous: previous.as_deref(),
        randomness: MlDsaRandomness::Hedged,
    };
    let issued = sign_peer_list(&draft, &key, &options).map_err(|error| error.code())?;
    write_new(out, issued.file.as_bytes(), false)?;
    let mut report = serde_json::to_value(issued.report).map_err(|_| "serialization_failed")?;
    report["written"] = json!(out.display().to_string());
    Ok((report, true))
}
