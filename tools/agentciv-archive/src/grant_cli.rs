//! Offline/local-first commands for signed narrowing-only grant credentials
//! (`agentciv-grant-credential/0.1-draft`):
//!
//! - `sign-grant DRAFT KEYFILE --out GRANT`
//! - `narrow-grant CHAIN DRAFT KEYFILE --ledger LEDGER --revocations REVOCATIONS [--now TIME] --out CHILD`
//! - `verify-grant-chain CHAIN --ledger LEDGER --revocations REVOCATIONS [--now TIME]`
//!
//! No command here contacts a network, mutates a ledger, creates authority, or grants access to
//! outside systems.

use agentciv_archive::Result;
use agentciv_archive::grant_credential::{
    GRANT_PREIMAGE_VERSION, MAX_GRANT_BYTES, MAX_GRANT_CHAIN_BYTES, MAX_LEDGER_BYTES,
    MAX_REVOCATIONS_BYTES, narrow_grant, sign_grant, verify_grant_chain_with_default_verifier,
};
use agentciv_archive::issue::files::{ensure_absent, read_key_file, write_new};
use agentciv_archive::issue::{MlDsaRandomness, SealKey};
use agentciv_archive::timestamp::parse_utc_seconds;
use serde_json::{Value, json};
use std::path::Path;

fn parse_now(text: &str) -> Result<i64> {
    if let Ok(seconds) = text.parse::<i64>() {
        return Ok(seconds);
    }
    parse_utc_seconds(text).ok_or("invalid_evaluation_time")
}

/// Run `verify-grant-chain`. Usage/unreadable errors return `Err`; domain refusals return a
/// structured refusal report with `outcome: "refused"` and failure exit status.
pub fn run_verify(args: &[String]) -> Result<(Value, bool)> {
    let mut chain_path: Option<&str> = None;
    let mut ledger_path: Option<&str> = None;
    let mut revocations_path: Option<&str> = None;
    let mut now: Option<i64> = None;
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        match arg.as_str() {
            "--ledger" if ledger_path.is_none() => {
                ledger_path = Some(rest.next().ok_or(super::USAGE)?);
            }
            "--revocations" if revocations_path.is_none() => {
                revocations_path = Some(rest.next().ok_or(super::USAGE)?);
            }
            "--now" if now.is_none() => {
                let text = rest.next().ok_or(super::USAGE)?;
                now = Some(parse_now(text)?);
            }
            flag if flag.starts_with("--") => return Err(super::USAGE),
            path if chain_path.is_none() => chain_path = Some(path),
            _ => return Err(super::USAGE),
        }
    }
    let (Some(chain_path), Some(ledger_path), Some(revocations_path)) =
        (chain_path, ledger_path, revocations_path)
    else {
        return Err(super::USAGE);
    };
    let now = match now {
        Some(seconds) => seconds,
        None => super::now_seconds()?,
    };
    let chain = super::read_bounded(chain_path, MAX_GRANT_CHAIN_BYTES, "chain_too_large")?;
    let ledger = super::read_bounded(ledger_path, MAX_LEDGER_BYTES, "ledger_invalid")?;
    let revocations = super::read_bounded(
        revocations_path,
        MAX_REVOCATIONS_BYTES,
        "revocation_log_invalid",
    )?;
    match verify_grant_chain_with_default_verifier(&chain, &ledger, &revocations, now) {
        Ok(report) => Ok((
            serde_json::to_value(report).map_err(|_| "serialization_failed")?,
            true,
        )),
        Err(refusal) => Ok((
            serde_json::to_value(refusal).map_err(|_| "serialization_failed")?,
            false,
        )),
    }
}

/// Run `sign-grant`. Checks output absence, key file, and draft, self-verifies, and writes the
/// signed credential without echoing secret key material.
pub fn run_sign(args: &[String]) -> Result<(Value, bool)> {
    let mut positional = Vec::new();
    let mut out: Option<&str> = None;
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        match arg.as_str() {
            "--out" if out.is_none() => out = Some(rest.next().ok_or(super::USAGE)?),
            flag if flag.starts_with("--") => return Err(super::USAGE),
            value => positional.push(value),
        }
    }
    let ([draft_path, key_path], Some(out_path)) = (positional.as_slice(), out) else {
        return Err(super::USAGE);
    };
    let out = Path::new(out_path);
    ensure_absent(out)?;
    let key_text = read_key_file(Path::new(key_path))?;
    let key = SealKey::parse_key_file(&key_text).map_err(|error| error.code())?;
    let draft = super::read_bounded(draft_path, MAX_GRANT_BYTES, "grant_too_large")?;
    let issued = match sign_grant(&draft, &key, MlDsaRandomness::Hedged) {
        Ok(issued) => issued,
        Err(refusal) => {
            return Ok((
                serde_json::to_value(refusal).map_err(|_| "serialization_failed")?,
                false,
            ));
        }
    };
    write_new(out, issued.file.as_bytes(), false)?;
    Ok((
        json!({
            "outcome": "signed",
            "grant_id": issued.credential.grant_id,
            "alg": issued.credential.alg.as_str(),
            "grantor_key_id": issued.credential.grantor_key_id,
            "grantee": issued.credential.grantee,
            "grantee_key_id": issued.credential.grantee_key.key_id,
            "preimage_version": GRANT_PREIMAGE_VERSION,
            "file": out.display().to_string(),
            "authority": "none_created",
            "outside_systems": "not_granted"
        }),
        true,
    ))
}

/// Run `narrow-grant`. Verifies the parent chain and extended chain against the caller-supplied
/// local ledger, revocation log, and clock before writing the signed narrowed child credential.
pub fn run_narrow(args: &[String]) -> Result<(Value, bool)> {
    let mut positional = Vec::new();
    let mut ledger_path: Option<&str> = None;
    let mut revocations_path: Option<&str> = None;
    let mut now: Option<i64> = None;
    let mut out: Option<&str> = None;
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        match arg.as_str() {
            "--ledger" if ledger_path.is_none() => {
                ledger_path = Some(rest.next().ok_or(super::USAGE)?);
            }
            "--revocations" if revocations_path.is_none() => {
                revocations_path = Some(rest.next().ok_or(super::USAGE)?);
            }
            "--now" if now.is_none() => {
                let text = rest.next().ok_or(super::USAGE)?;
                now = Some(parse_now(text)?);
            }
            "--out" if out.is_none() => out = Some(rest.next().ok_or(super::USAGE)?),
            flag if flag.starts_with("--") => return Err(super::USAGE),
            value => positional.push(value),
        }
    }
    let (
        [chain_path, draft_path, key_path],
        Some(ledger_path),
        Some(revocations_path),
        Some(out_path),
    ) = (positional.as_slice(), ledger_path, revocations_path, out)
    else {
        return Err(super::USAGE);
    };
    let out = Path::new(out_path);
    ensure_absent(out)?;
    let now = match now {
        Some(seconds) => seconds,
        None => super::now_seconds()?,
    };
    let key_text = read_key_file(Path::new(key_path))?;
    let key = SealKey::parse_key_file(&key_text).map_err(|error| error.code())?;
    let chain = super::read_bounded(chain_path, MAX_GRANT_CHAIN_BYTES, "chain_too_large")?;
    let draft = super::read_bounded(draft_path, MAX_GRANT_BYTES, "grant_too_large")?;
    let ledger = super::read_bounded(ledger_path, MAX_LEDGER_BYTES, "ledger_invalid")?;
    let revocations = super::read_bounded(
        revocations_path,
        MAX_REVOCATIONS_BYTES,
        "revocation_log_invalid",
    )?;
    let issued = match narrow_grant(
        &chain,
        &draft,
        &key,
        &ledger,
        &revocations,
        now,
        MlDsaRandomness::Hedged,
    ) {
        Ok(issued) => issued,
        Err(refusal) => {
            return Ok((
                serde_json::to_value(refusal).map_err(|_| "serialization_failed")?,
                false,
            ));
        }
    };
    write_new(out, issued.file.as_bytes(), false)?;
    Ok((
        json!({
            "outcome": "narrowed",
            "grant_id": issued.credential.grant_id,
            "parent": issued.credential.parent,
            "alg": issued.credential.alg.as_str(),
            "grantor_key_id": issued.credential.grantor_key_id,
            "grantee": issued.credential.grantee,
            "grantee_key_id": issued.credential.grantee_key.key_id,
            "preimage_version": GRANT_PREIMAGE_VERSION,
            "file": out.display().to_string(),
            "reservation": "not_made_by_this_check",
            "authority": "none_created",
            "outside_systems": "not_granted"
        }),
        true,
    ))
}
