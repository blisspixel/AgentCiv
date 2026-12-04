//! `verify-room-key-rotations FILE [--now TIME] [--trusted-key-id HEX]... [--current-key-id HEX]...
//! [--previous FILE] [--expect-origin ORIGIN]`: offline verification of a saved room key
//! rotation document.
//!
//! `sign-room-key-rotation DRAFT KEYFILE --out FILE [--now TIME] [--previous FILE]`: add one
//! signature to the newest statement, check the result with the same verifier, and write a new
//! file. It prints public values only and never contacts a network.

use agentciv_archive::Result;
use agentciv_archive::issue::files::{ensure_absent, read_key_file, write_new};
use agentciv_archive::issue::{MlDsaRandomness, SealKey};
use agentciv_archive::room_key_rotation::{
    MAX_ROTATION_CALLER_KEY_IDS, MAX_ROTATIONS_BYTES, RotationError, RotationOptions,
    verify_room_key_rotations_with_default_verifier,
};
use agentciv_archive::room_key_rotation_issue::{SignRotationOptions, sign_room_key_rotation};
use agentciv_archive::timestamp::parse_utc_seconds;
use serde_json::{Value, json};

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
    let draft = super::read_bounded(draft, MAX_ROTATIONS_BYTES, RotationError::TooLarge.code())?;
    let previous = read_previous(previous.map(String::as_str))?;
    let now = match now {
        Some(seconds) => seconds,
        None => super::now_seconds()?,
    };
    let options = SignRotationOptions {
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
