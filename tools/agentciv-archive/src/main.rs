mod peer_list_cli;

use agentciv_archive::renewal::MAX_POLICY_BYTES;
use agentciv_archive::{
    DefaultSealVerifier, MAX_INPUT_BYTES, MAX_RENEWALS, MAX_SEAL_BYTES, Result, SealError,
    compute_root_digest, export, inspect, inspect_seal_with_trust, parse_seal_policy, validate,
    verify_seal_chain, verify_seal_envelope_with_trust,
};
use serde_json::{Value, json};
use std::fs::File;
use std::io::{Read, Write};
use std::process::ExitCode;
use std::time::{SystemTime, UNIX_EPOCH};

const USAGE: &str = "usage: agentciv-archive export SNAPSHOT PERMIT | validate BUNDLE | inspect BUNDLE | root-digest BUNDLE | inspect-seal BUNDLE SEAL [POLICY] | verify-seal BUNDLE SEAL [POLICY] | verify-seal-chain BUNDLE POLICY SEAL [RENEWAL...] | verify-peer-list LIST [--now TIME] [--trusted-key-id HEX]... [--previous LIST] [--expect-origin ORIGIN] | demo\nOptions: --help, --version";

fn read_bounded(path: &str, max_bytes: usize, too_large: &'static str) -> Result<String> {
    let mut bytes = Vec::new();
    File::open(path)
        .map_err(|_| "input_unreadable")?
        .take((max_bytes + 1) as u64)
        .read_to_end(&mut bytes)
        .map_err(|_| "input_unreadable")?;
    if bytes.len() > max_bytes {
        return Err(too_large);
    }
    String::from_utf8(bytes).map_err(|_| "invalid_utf8")
}

fn read(path: &str) -> Result<String> {
    read_bounded(path, MAX_INPUT_BYTES, "input_too_large")
}

fn read_seal(path: &str) -> Result<String> {
    read_bounded(path, MAX_SEAL_BYTES, SealError::SealTooLarge.code())
}

fn read_policy(path: &str) -> Result<agentciv_archive::SealPolicy> {
    let text = read_bounded(path, MAX_POLICY_BYTES, SealError::PolicyTooLarge.code())?;
    parse_seal_policy(&text).map_err(SealError::code)
}

fn now_seconds() -> Result<i64> {
    let elapsed = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| SealError::InvalidEvaluationTime.code())?;
    i64::try_from(elapsed.as_secs()).map_err(|_| SealError::InvalidEvaluationTime.code())
}

/// A command result: the JSON report and whether the process should exit successfully.
type Outcome = (Value, bool);

fn seal_report(args: &[String], strict: bool) -> Result<Outcome> {
    let (bundle, seal, policy) = match args {
        [bundle, seal] => (bundle, seal, None),
        [bundle, seal, policy] => (bundle, seal, Some(read_policy(policy)?)),
        _ => return Err(USAGE),
    };
    let trust = policy.as_ref().map(|policy| &policy.trust);
    let (bundle, seal) = (read(bundle)?, read_seal(seal)?);
    let report = if strict {
        verify_seal_envelope_with_trust(&bundle, &seal, &DefaultSealVerifier, trust)
    } else {
        inspect_seal_with_trust(&bundle, &seal, &DefaultSealVerifier, trust)
    }
    .map_err(SealError::code)?;
    Ok((
        serde_json::to_value(report).map_err(|_| "serialization_failed")?,
        true,
    ))
}

fn chain_report(args: &[String]) -> Result<Outcome> {
    let [bundle, policy, seal, renewals @ ..] = args else {
        return Err(USAGE);
    };
    if renewals.len() > MAX_RENEWALS {
        return Err(SealError::RenewalChainTooLong.code());
    }
    let policy = read_policy(policy)?;
    let evaluation_time = match policy.evaluation_time {
        Some(seconds) => seconds,
        None => now_seconds()?,
    };
    let bundle = read(bundle)?;
    let seal = read_seal(seal)?;
    let renewals = renewals
        .iter()
        .map(|path| read_seal(path))
        .collect::<Result<Vec<_>>>()?;
    let renewal_refs: Vec<&str> = renewals.iter().map(String::as_str).collect();
    match verify_seal_chain(
        &bundle,
        &seal,
        &renewal_refs,
        &policy,
        evaluation_time,
        &DefaultSealVerifier,
    ) {
        Ok(report) => {
            let satisfied = report.policy_satisfied;
            Ok((
                serde_json::to_value(report).map_err(|_| "serialization_failed")?,
                satisfied,
            ))
        }
        Err(error) => Ok((
            json!({"chain_verified": false, "error": error.error.code(),
                "error_link": error.link_index, "authority_transferred": false}),
            false,
        )),
    }
}

fn run(args: &[String]) -> Result<Outcome> {
    let ok = |value: Value| Ok((value, true));
    match args {
        [command, snapshot, permit] if command == "export" => ok(serde_json::to_value(export(
            &read(snapshot)?,
            &read(permit)?,
        )?)
        .map_err(|_| "serialization_failed")?),
        [command, input] if command == "validate" => {
            let bundle = validate(&read(input)?)?;
            ok(
                json!({"valid":true,"copy_integrity":"matched","source_authenticity":"unverified",
                "authority_transferred":false,"entries":bundle.entries.len()}),
            )
        }
        [command, input] if command == "inspect" => ok(inspect(&read(input)?)?),
        [command, input] if command == "root-digest" => {
            let summary = compute_root_digest(&read(input)?).map_err(SealError::code)?;
            ok(serde_json::to_value(summary).map_err(|_| "serialization_failed")?)
        }
        [command, rest @ ..] if command == "inspect-seal" => seal_report(rest, false),
        [command, rest @ ..] if command == "verify-seal" => seal_report(rest, true),
        [command, rest @ ..] if command == "verify-seal-chain" => chain_report(rest),
        [command, rest @ ..] if command == "verify-peer-list" => peer_list_cli::run(rest),
        [command] if command == "demo" => {
            let mut report = inspect(include_str!(
                "../../../conformance/fixtures/valid/archive-bundle.json"
            ))?;
            report["demo"] = json!({"source":"scripted_synthetic_fixture", "network_used":false,
                "files_written":false, "model_used":false});
            ok(report)
        }
        _ => Err(USAGE),
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let information = match args.as_slice() {
        [flag] if flag == "--help" || flag == "-h" => Some(USAGE.to_owned()),
        [flag] if flag == "--version" || flag == "-V" => {
            Some(format!("agentciv-archive {}", env!("CARGO_PKG_VERSION")))
        }
        _ => None,
    };
    if let Some(text) = information {
        return if writeln!(std::io::stdout().lock(), "{text}").is_ok() {
            ExitCode::SUCCESS
        } else {
            ExitCode::FAILURE
        };
    }
    match run(&args).and_then(|(value, success)| {
        let output = serde_json::to_vec_pretty(&value).map_err(|_| "serialization_failed")?;
        let mut stdout = std::io::stdout().lock();
        stdout
            .write_all(&output)
            .and_then(|()| stdout.write_all(b"\n"))
            .map_err(|_| "output_failed")?;
        Ok(success)
    }) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(code) => {
            eprintln!("{code}");
            ExitCode::FAILURE
        }
    }
}
