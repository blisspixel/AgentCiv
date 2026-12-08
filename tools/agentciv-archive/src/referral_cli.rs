//! `verify-referral REFERRAL --trusted-key-id HEX [--trusted-key-id HEX]... [--now TIME]
//! [--audience NAME]... [--require-audience] [--seen LEDGER] [--seen-out NEW_LEDGER]`: offline
//! verification of one saved signed peer referral against key ids the caller already pins.
//!
//! `sign-referral DRAFT KEYFILE --out REFERRAL [--now TIME]`: offline issuing. It signs a draft
//! with a local key file, checks the result with the same verifier, and writes a new file.
//!
//! Both print public values only and never contact a network or the named room. A verified
//! referral is still an untrusted claim about where a room is: it grants no access and
//! establishes no identity or authority.

use agentciv_archive::Result;
use agentciv_archive::issue::files::{ensure_absent, read_key_file, write_new};
use agentciv_archive::issue::{MlDsaRandomness, SealKey};
use agentciv_archive::referral::{
    MAX_AUDIENCES, MAX_REFERRAL_BYTES, MAX_SEEN_LEDGER_BYTES, MAX_TRUSTED_KEY_IDS, ReferralError,
    ReferralOptions, SignReferralOptions, record_seen, sign_referral,
    verify_referral_with_default_verifier,
};
use agentciv_archive::referral_revocation::{
    MAX_REVOCATION_BYTES, RevocationError, RevocationOptions, SignRevocationOptions,
    sign_referral_revocation, verify_referral_revocation_with_default_verifier,
};
use agentciv_archive::timestamp::parse_utc_seconds;
use serde_json::{Value, json};
use std::path::Path;

#[derive(Default)]
struct Arguments<'a> {
    referral: Option<&'a str>,
    now: Option<i64>,
    trusted_key_ids: Vec<String>,
    audiences: Vec<String>,
    require_audience: bool,
    seen: Option<&'a str>,
    seen_out: Option<&'a str>,
    revocations: Option<&'a str>,
}

fn is_key_id(text: &str) -> bool {
    text.len() == 64
        && text
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

fn is_audience(text: &str) -> bool {
    (1..=128).contains(&text.len()) && text.bytes().all(|byte| byte.is_ascii_graphic())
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
            "--audience" => {
                let text = rest.next().ok_or(super::USAGE)?;
                if !is_audience(text) {
                    return Err("invalid_audience");
                }
                if parsed.audiences.len() == MAX_AUDIENCES {
                    return Err("too_many_audiences");
                }
                parsed.audiences.push(text.clone());
            }
            "--require-audience" if !parsed.require_audience => parsed.require_audience = true,
            "--seen" if parsed.seen.is_none() => {
                parsed.seen = Some(rest.next().ok_or(super::USAGE)?);
            }
            "--seen-out" if parsed.seen_out.is_none() => {
                parsed.seen_out = Some(rest.next().ok_or(super::USAGE)?);
            }
            "--revocations" if parsed.revocations.is_none() => {
                parsed.revocations = Some(rest.next().ok_or(super::USAGE)?);
            }
            flag if flag.starts_with("--") => return Err(super::USAGE),
            path if parsed.referral.is_none() => parsed.referral = Some(path),
            _ => return Err(super::USAGE),
        }
    }
    Ok(parsed)
}

fn failure(error: ReferralError) -> (Value, bool) {
    (
        json!({"valid": false, "error": error.code(), "content_trust": "untrusted_peer_referral",
            "outside_systems": "not_granted", "referral_is_endorsement": false,
            "access_granted": false, "identity_established": false,
            "authority_transferred": false, "endpoint_contacted": false}),
        false,
    )
}

/// Run `verify-referral`. Input errors (usage, unreadable file, bad option, no pinned key)
/// return `Err`; a referral that is refused returns a report with `valid: false` and failure
/// status. With `--seen-out`, an accepted referral is added to a new ledger file; the ledger
/// named by `--seen` is never changed.
pub fn run(args: &[String]) -> Result<(Value, bool)> {
    let parsed = parse_arguments(args)?;
    let path = parsed.referral.ok_or(super::USAGE)?;
    if parsed.trusted_key_ids.is_empty() {
        return Err(ReferralError::PinRequired.code());
    }
    let seen_out = parsed.seen_out.map(Path::new);
    if let Some(out) = seen_out {
        ensure_absent(out)?;
    }
    let now = match parsed.now {
        Some(seconds) => seconds,
        None => super::now_seconds()?,
    };
    let too_large = ReferralError::TooLarge.code();
    let referral = match super::read_bounded(path, MAX_REFERRAL_BYTES, too_large) {
        Ok(text) => text,
        Err(code) if code == too_large => return Ok(failure(ReferralError::TooLarge)),
        Err(code) => return Err(code),
    };
    let invalid_ledger = ReferralError::InvalidSeenLedger.code();
    let seen = parsed
        .seen
        .map(|path| {
            super::read_bounded(path, MAX_SEEN_LEDGER_BYTES, invalid_ledger)
                .map_err(|_| invalid_ledger)
        })
        .transpose()?;
    let invalid_revocations = ReferralError::InvalidRevocationList.code();
    let revocations = parsed
        .revocations
        .map(|path| {
            super::read_bounded(path, MAX_REVOCATION_BYTES, invalid_revocations)
                .map_err(|_| invalid_revocations)
        })
        .transpose()?;
    let options = ReferralOptions {
        now,
        trusted_key_ids: &parsed.trusted_key_ids,
        audiences: &parsed.audiences,
        require_audience: parsed.require_audience,
        seen: seen.as_deref(),
        revocations: revocations.as_deref(),
    };
    let report = match verify_referral_with_default_verifier(&referral, &options) {
        Ok(report) => report,
        Err(error) => return Ok(failure(error)),
    };
    let ledger = match seen_out {
        Some(_) => match record_seen(seen.as_deref(), &report.seen_entry, now) {
            Ok(text) => Some(text),
            Err(error) => return Ok(failure(error)),
        },
        None => None,
    };
    let mut value = serde_json::to_value(report).map_err(|_| "serialization_failed")?;
    if let (Some(out), Some(text)) = (seen_out, ledger) {
        write_new(out, text.as_bytes(), false)?;
        value["seen_ledger_written"] = json!(out.display().to_string());
    }
    Ok((value, true))
}

/// Run `sign-referral`. Every failure returns `Err` with one code and writes nothing.
///
/// The output path is checked first, then the key file (owner-only on Unix), then the draft.
/// The key is read only from the named file and no part of it is printed.
pub fn run_sign(args: &[String]) -> Result<(Value, bool)> {
    let mut positional = Vec::new();
    let (mut out, mut now) = (None, None);
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        match arg.as_str() {
            "--out" if out.is_none() => out = Some(rest.next().ok_or(super::USAGE)?),
            "--now" if now.is_none() => {
                let text = rest.next().ok_or(super::USAGE)?;
                now = Some(parse_utc_seconds(text).ok_or("invalid_evaluation_time")?);
            }
            flag if flag.starts_with("--") => return Err(super::USAGE),
            path => positional.push(path),
        }
    }
    let ([draft, key_path], Some(out)) = (positional.as_slice(), out) else {
        return Err(super::USAGE);
    };
    let out = Path::new(out);
    ensure_absent(out)?;
    let key_text = read_key_file(Path::new(key_path))?;
    let key = SealKey::parse_key_file(&key_text).map_err(|error| error.code())?;
    let draft = super::read_bounded(draft, MAX_REFERRAL_BYTES, ReferralError::TooLarge.code())?;
    let now = match now {
        Some(seconds) => seconds,
        None => super::now_seconds()?,
    };
    let options = SignReferralOptions {
        now,
        randomness: MlDsaRandomness::Hedged,
    };
    let issued = sign_referral(&draft, &key, &options).map_err(|error| error.code())?;
    write_new(out, issued.file.as_bytes(), false)?;
    let mut report = serde_json::to_value(issued.report).map_err(|_| "serialization_failed")?;
    report["issued"] = json!(true);
    report["self_verified"] = json!(true);
    report["written"] = json!(out.display().to_string());
    Ok((report, true))
}

/// Run `revoke-referral DRAFT KEYFILE --out REVOCATIONS [--now TIME]`.
pub fn run_revoke(args: &[String]) -> Result<(Value, bool)> {
    let mut positional = Vec::new();
    let (mut out, mut now) = (None, None);
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        match arg.as_str() {
            "--out" if out.is_none() => out = Some(rest.next().ok_or(super::USAGE)?),
            "--now" if now.is_none() => {
                let text = rest.next().ok_or(super::USAGE)?;
                now = Some(parse_utc_seconds(text).ok_or("invalid_evaluation_time")?);
            }
            flag if flag.starts_with("--") => return Err(super::USAGE),
            path => positional.push(path),
        }
    }
    let ([draft, key_path], Some(out)) = (positional.as_slice(), out) else {
        return Err(super::USAGE);
    };
    let out = Path::new(out);
    ensure_absent(out)?;
    let key_text = read_key_file(Path::new(key_path))?;
    let key = SealKey::parse_key_file(&key_text).map_err(|error| error.code())?;
    let draft = super::read_bounded(
        draft,
        MAX_REVOCATION_BYTES,
        RevocationError::TooLarge.code(),
    )?;
    let now = match now {
        Some(seconds) => seconds,
        None => super::now_seconds()?,
    };
    let options = SignRevocationOptions {
        now,
        randomness: MlDsaRandomness::Hedged,
    };
    let issued = sign_referral_revocation(&draft, &key, &options).map_err(|error| error.code())?;
    write_new(out, issued.file.as_bytes(), false)?;
    let mut report = serde_json::to_value(issued.report).map_err(|_| "serialization_failed")?;
    report["issued"] = json!(true);
    report["self_verified"] = json!(true);
    report["written"] = json!(out.display().to_string());
    Ok((report, true))
}

/// Run `verify-referral-revocations FILE --trusted-key-id HEX... [--now TIME]`.
pub fn run_verify_revocations(args: &[String]) -> Result<(Value, bool)> {
    let mut file_path: Option<&str> = None;
    let mut now = None;
    let mut trusted_key_ids = Vec::new();
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        match arg.as_str() {
            "--now" if now.is_none() => {
                let text = rest.next().ok_or(super::USAGE)?;
                now = Some(parse_utc_seconds(text).ok_or("invalid_evaluation_time")?);
            }
            "--trusted-key-id" => {
                let text = rest.next().ok_or(super::USAGE)?;
                if !is_key_id(text) {
                    return Err("invalid_trusted_key_id");
                }
                if trusted_key_ids.len() == MAX_TRUSTED_KEY_IDS {
                    return Err("too_many_trusted_key_ids");
                }
                trusted_key_ids.push(text.clone());
            }
            flag if flag.starts_with("--") => return Err(super::USAGE),
            path if file_path.is_none() => file_path = Some(path),
            _ => return Err(super::USAGE),
        }
    }
    let path = file_path.ok_or(super::USAGE)?;
    if trusted_key_ids.is_empty() {
        return Err(RevocationError::PinRequired.code());
    }
    let now = match now {
        Some(seconds) => seconds,
        None => super::now_seconds()?,
    };
    let too_large = RevocationError::TooLarge.code();
    let text = match super::read_bounded(path, MAX_REVOCATION_BYTES, too_large) {
        Ok(text) => text,
        Err(code) if code == too_large => {
            return Ok((
                json!({"valid": false, "error": too_large,
                    "content_trust": "untrusted_peer_referral_revocation",
                    "outside_systems": "not_granted", "access_granted": false,
                    "identity_established": false, "authority_transferred": false,
                    "recalls_existing_copies": false}),
                false,
            ));
        }
        Err(code) => return Err(code),
    };
    match verify_referral_revocation_with_default_verifier(
        &text,
        &RevocationOptions {
            now,
            trusted_key_ids: &trusted_key_ids,
        },
    ) {
        Ok(report) => Ok((
            serde_json::to_value(report).map_err(|_| "serialization_failed")?,
            true,
        )),
        Err(error) => Ok((
            json!({"valid": false, "error": error.code(),
                "content_trust": "untrusted_peer_referral_revocation",
                "outside_systems": "not_granted", "access_granted": false,
                "identity_established": false, "authority_transferred": false,
                "recalls_existing_copies": false}),
            false,
        )),
    }
}
