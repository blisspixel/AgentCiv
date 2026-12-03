//! `verify-peer-list LIST [--now TIME] [--trusted-key-id HEX]... [--previous LIST]
//! [--expect-origin ORIGIN]`: offline verification of a saved signed peer list.

use agentciv_archive::peer_list::{
    MAX_PEER_LIST_BYTES, MAX_TRUSTED_KEY_IDS, PeerListError, PeerListOptions, verify_peer_list,
};
use agentciv_archive::timestamp::parse_utc_seconds;
use agentciv_archive::{DefaultSealVerifier, Result};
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
    };
    match verify_peer_list(&list, &options, &DefaultSealVerifier) {
        Ok(report) => Ok((
            serde_json::to_value(report).map_err(|_| "serialization_failed")?,
            true,
        )),
        Err(error) => Ok(failure(error)),
    }
}
