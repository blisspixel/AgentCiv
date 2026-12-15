mod grant_cli;
mod peer_list_cli;
mod referral_cli;
mod request_cli;
mod rotation_cli;

use agentciv_archive::issue::canonical_utc;
use agentciv_archive::issue::files::{
    OWNER_ONLY_ENFORCED, ensure_absent, read_key_file, write_new,
};
use agentciv_archive::issue::{
    IssueError, IssueOptions, MAX_TIME_ANCHOR_FILE_BYTES, MlDsaRandomness, RECOMMENDED_ALGORITHM,
    SealKey, parse_algorithm,
};
use agentciv_archive::release_keys::MAX_RELEASE_KEY_SET_BYTES;
use agentciv_archive::renewal::MAX_POLICY_BYTES;
use agentciv_archive::timestamp::format_utc_seconds;
use agentciv_archive::{
    DefaultSealVerifier, MAX_INPUT_BYTES, MAX_RENEWALS, MAX_SEAL_BYTES, MAX_SEAL_SET_MEMBERS,
    Result, SealError, SealSetMember, compute_root_digest, export, inspect,
    inspect_seal_with_trust, issue_renewal, issue_seal, parse_seal_policy, validate,
    verify_seal_chain, verify_seal_envelope_with_trust, verify_seal_set,
};
use agentciv_archive::{
    FileSealError, FileSealExpectation, FileSealOptions, FileSealPurpose, MAX_SUBJECT_BYTES,
    ReleaseTrustInputs, TrustResult, decide_release_trust, issue_file_seal, parse_release_key_set,
    verify_file_seal, verify_file_seal_set, verify_release_key_set,
};
use serde_json::{Value, json};
use std::fs::File;
use std::io::{Read, Write};
use std::path::Path;
use std::process::ExitCode;
use std::time::{SystemTime, UNIX_EPOCH};

const USAGE: &str = "usage: agentciv-archive export SNAPSHOT PERMIT | validate BUNDLE | inspect BUNDLE | root-digest BUNDLE | inspect-seal BUNDLE SEAL [POLICY] | verify-seal BUNDLE SEAL [POLICY] | verify-seal-chain BUNDLE POLICY SEAL [RENEWAL...] | verify-peer-list LIST [--now TIME] [--trusted-key-id HEX]... [--previous LIST] [--expect-origin ORIGIN] | sign-peer-list DRAFT KEYFILE --out LIST [--now TIME] [--previous LIST] | verify-room-key-rotations FILE [--now TIME] [--trusted-key-id HEX]... [--current-key-id HEX]... [--previous FILE] [--expect-origin ORIGIN] | sign-room-key-rotation DRAFT KEYFILE --out FILE [--now TIME] [--previous FILE] [--commit-next-key PUBKEYFILE]... [--commit-digest-alg sha256|sha3-256] | verify-referral REFERRAL --trusted-key-id HEX [--trusted-key-id HEX]... [--now TIME] [--audience NAME]... [--require-audience] [--revocations FILE] [--seen LEDGER] [--seen-out NEW_LEDGER] | sign-referral DRAFT KEYFILE --out REFERRAL [--now TIME] | revoke-referral DRAFT KEYFILE --out REVOCATIONS [--now TIME] | verify-referral-revocations FILE --trusted-key-id HEX [--trusted-key-id HEX]... [--now TIME] | verify-seal-set BUNDLE POLICY --member SEAL [RENEWAL...] [--member SEAL [RENEWAL...]]... | keygen [--alg ALG] --out KEYFILE | sign-request KEYFILE --method METHOD --url URL --world WORLD [--body FILE] [--origin ORIGIN] [--ts SECONDS] [--nonce HEX] | seal BUNDLE KEYFILE --out SEAL [ISSUE-OPTIONS] | renew BUNDLE KEYFILE PRIOR --out RENEWAL [ISSUE-OPTIONS] | seal-file FILE KEYFILE --out SEAL [FILE-OPTIONS] [--sealed-at YYYY-MM-DDTHH:MM:SSZ] [--signer-note TEXT] | verify-file-seal FILE SEAL --trusted-key-id KEYID [--trusted-key-id KEYID]... [FILE-OPTIONS] | verify-file-seal-set FILE --keys KEYSET --member SEAL [--member SEAL]... [FILE-OPTIONS] | verify-release-keys DIRECTORY | decide-release-trust FILE --key-dir DIRECTORY [--member SEAL]... [--now TIME] [--trusted-time TIME] [--keys-valid-until TIME] [--previous-keys KEYSET] [FILE-OPTIONS] | sign-grant DRAFT KEYFILE --out GRANT | narrow-grant CHAIN DRAFT KEYFILE --ledger LEDGER --revocations REVOCATIONS [--now TIME] --out CHILD | verify-grant-chain CHAIN --ledger LEDGER --revocations REVOCATIONS [--now TIME] | demo\nISSUE-OPTIONS: --sealed-at YYYY-MM-DDTHH:MM:SSZ, --signer-note TEXT, --time-anchor ANCHOR.json\nFILE-OPTIONS: --purpose agentciv-release-manifest (default) or agentciv-release-key-statement, --name NAME (default: the file name of FILE)\nALG: ed25519+ml-dsa-65 (default, needs pq-seal), ml-dsa-65 (needs pq-seal), slh-dsa-sha2-128s (needs pq-seal), ed25519\nOptions: --help, --version";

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

fn now_text() -> Result<String> {
    format_utc_seconds(now_seconds()?).ok_or(SealError::InvalidEvaluationTime.code())
}

/// Positional arguments and `--name VALUE` options for the issuing commands.
#[derive(Default)]
struct IssueArgs {
    positional: Vec<String>,
    out: Option<String>,
    alg: Option<String>,
    sealed_at: Option<String>,
    signer_note: Option<String>,
    time_anchor: Option<String>,
}

fn parse_issue_args(args: &[String], allowed: &[&str]) -> Result<IssueArgs> {
    let mut parsed = IssueArgs::default();
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        if !arg.starts_with("--") {
            parsed.positional.push(arg.clone());
            continue;
        }
        if !allowed.contains(&arg.as_str()) {
            return Err(USAGE);
        }
        let value = iter.next().ok_or(USAGE)?.clone();
        let slot = match arg.as_str() {
            "--out" => &mut parsed.out,
            "--alg" => &mut parsed.alg,
            "--sealed-at" => &mut parsed.sealed_at,
            "--signer-note" => &mut parsed.signer_note,
            _ => &mut parsed.time_anchor,
        };
        if slot.replace(value).is_some() {
            return Err(USAGE);
        }
    }
    Ok(parsed)
}

const ISSUE_FLAGS: &[&str] = &["--out", "--sealed-at", "--signer-note", "--time-anchor"];

fn keygen(args: &[String]) -> Result<Outcome> {
    let parsed = parse_issue_args(args, &["--out", "--alg"])?;
    let (Some(out), true) = (parsed.out, parsed.positional.is_empty()) else {
        return Err(USAGE);
    };
    let alg = match parsed.alg.as_deref() {
        Some(name) => parse_algorithm(name).map_err(|error| error.code())?,
        None => RECOMMENDED_ALGORITHM,
    };
    let out = Path::new(&out);
    ensure_absent(out)?;
    let key = SealKey::generate(alg, &now_text()?).map_err(|error| error.code())?;
    write_new(out, key.to_key_file().as_bytes(), true)?;
    let mut report =
        serde_json::to_value(key.public_summary()).map_err(|_| "serialization_failed")?;
    report["key_file"] = json!(out.display().to_string());
    report["key_file_permissions"] = json!(if OWNER_ONLY_ENFORCED {
        "unix_mode_0600"
    } else {
        "inherited_from_directory_not_checked"
    });
    report["private_key_printed"] = json!(false);
    Ok((report, true))
}

fn issue(args: &[String], renewal: bool) -> Result<Outcome> {
    let parsed = parse_issue_args(args, ISSUE_FLAGS)?;
    let out = parsed.out.as_deref().ok_or(USAGE)?;
    let (bundle, key_path, prior) = match (parsed.positional.as_slice(), renewal) {
        ([bundle, key], false) => (bundle, key, None),
        ([bundle, key, prior], true) => (bundle, key, Some(prior)),
        _ => return Err(USAGE),
    };
    let out = Path::new(out);
    ensure_absent(out)?;
    let key_text = read_key_file(Path::new(key_path))?;
    let key = SealKey::parse_key_file(&key_text).map_err(|error| error.code())?;
    let bundle = read(bundle)?;
    let prior = prior.map(|path| read_seal(path)).transpose()?;
    let anchor = parsed
        .time_anchor
        .as_deref()
        .map(|path| {
            read_bounded(
                path,
                MAX_TIME_ANCHOR_FILE_BYTES,
                "time_anchor_file_too_large",
            )
        })
        .transpose()?;
    let sealed_at = match parsed.sealed_at {
        Some(text) => text,
        None => now_text()?,
    };
    let options = IssueOptions {
        sealed_at: &sealed_at,
        signer_note: parsed.signer_note.as_deref(),
        time_anchor_json: anchor.as_deref(),
        ml_dsa_randomness: MlDsaRandomness::Hedged,
    };
    let issued = match prior {
        Some(prior) => issue_renewal(&bundle, &prior, &key, &options),
        None => issue_seal(&bundle, &key, &options),
    };
    let issued = match issued {
        Ok(issued) => issued,
        // Name the prior link so its failure is not mistaken for a bundle problem.
        Err(IssueError::Prior(error)) => {
            return Ok((
                json!({"issued": false, "error": error.code(), "error_link": "prior"}),
                false,
            ));
        }
        Err(error) => return Err(error.code()),
    };
    write_new(out, issued.file.as_bytes(), false)?;
    let mut report = serde_json::to_value(issued.report).map_err(|_| "serialization_failed")?;
    report["written"] = json!(out.display().to_string());
    Ok((report, true))
}

/// A command result: the JSON report and whether the process should exit successfully.
type Outcome = (Value, bool);

fn seal_report(args: &[String], strict: bool) -> Result<Outcome> {
    let (bundle, seal, policy) = match args {
        [bundle, seal] => (bundle, seal, None),
        [bundle, seal, policy] => (bundle, seal, Some(read_policy(policy)?)),
        _ => return Err(USAGE),
    };
    // Accepting one seal under a policy that pins a seal set would strip the other members.
    if strict
        && policy
            .as_ref()
            .is_some_and(|policy| !policy.required_seal_keys.is_empty())
    {
        return Err(SealError::SealSetPolicyNeedsSetVerification.code());
    }
    // This command checks one seal and never judges weak dates. Reporting success under a
    // policy that marks an algorithm weak would read as "still protected".
    if strict
        && policy
            .as_ref()
            .is_some_and(|policy| !policy.weak_algorithms.is_empty())
    {
        return Err(SealError::WeakAlgorithmPolicyNeedsChainVerification.code());
    }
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
    if !policy.required_seal_keys.is_empty() {
        return Err(SealError::SealSetPolicyNeedsSetVerification.code());
    }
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

/// `verify-seal-set BUNDLE POLICY --member SEAL [RENEWAL...] [--member SEAL [RENEWAL...]]...`
fn set_report(args: &[String]) -> Result<Outcome> {
    let [bundle, policy, rest @ ..] = args else {
        return Err(USAGE);
    };
    let mut groups: Vec<Vec<&String>> = Vec::new();
    for arg in rest {
        if arg == "--member" {
            groups.push(Vec::new());
        } else if arg.starts_with("--") {
            return Err(USAGE);
        } else {
            groups.last_mut().ok_or(USAGE)?.push(arg);
        }
    }
    if groups.is_empty() || groups.iter().any(Vec::is_empty) {
        return Err(USAGE);
    }
    if groups.len() > MAX_SEAL_SET_MEMBERS {
        return Err(SealError::SealSetMemberCount.code());
    }
    if groups.iter().any(|group| group.len() > MAX_RENEWALS + 1) {
        return Err(SealError::RenewalChainTooLong.code());
    }
    let policy = read_policy(policy)?;
    if policy.required_seal_keys.is_empty() {
        return Err(SealError::SealSetPolicyWithoutRequiredKeys.code());
    }
    let evaluation_time = match policy.evaluation_time {
        Some(seconds) => seconds,
        None => now_seconds()?,
    };
    let bundle = read(bundle)?;
    let files = groups
        .iter()
        .map(|group| group.iter().map(|path| read_seal(path)).collect())
        .collect::<Result<Vec<Vec<String>>>>()?;
    let refs: Vec<Vec<&str>> = files
        .iter()
        .map(|group| group.iter().map(String::as_str).collect())
        .collect();
    let members: Vec<SealSetMember<'_>> = refs
        .iter()
        .map(|group| SealSetMember {
            seal: group[0],
            renewals: &group[1..],
        })
        .collect();
    let report = verify_seal_set(
        &bundle,
        &members,
        &policy,
        evaluation_time,
        &DefaultSealVerifier,
    )
    .map_err(SealError::code)?;
    let satisfied = report.policy_satisfied;
    Ok((
        serde_json::to_value(report).map_err(|_| "serialization_failed")?,
        satisfied,
    ))
}

/// Positional arguments and `--name VALUE` options, where an option may repeat.
type Options = Vec<(String, String)>;

fn parse_options(args: &[String], allowed: &[&str]) -> Result<(Vec<String>, Options)> {
    let mut positional = Vec::new();
    let mut options = Vec::new();
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        if !arg.starts_with("--") {
            positional.push(arg.clone());
        } else if allowed.contains(&arg.as_str()) {
            options.push((arg.clone(), iter.next().ok_or(USAGE)?.clone()));
        } else {
            return Err(USAGE);
        }
    }
    Ok((positional, options))
}

fn values<'a>(options: &'a [(String, String)], name: &str) -> Vec<&'a str> {
    options
        .iter()
        .filter(|(option, _)| option == name)
        .map(|(_, value)| value.as_str())
        .collect()
}

/// The single value of an option that may appear at most once.
fn single<'a>(options: &'a [(String, String)], name: &str) -> Result<Option<&'a str>> {
    match values(options, name).as_slice() {
        [] => Ok(None),
        [value] => Ok(Some(value)),
        _ => Err(USAGE),
    }
}

fn read_subject(path: &str) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    File::open(path)
        .map_err(|_| "input_unreadable")?
        .take((MAX_SUBJECT_BYTES + 1) as u64)
        .read_to_end(&mut bytes)
        .map_err(|_| "input_unreadable")?;
    if bytes.len() > MAX_SUBJECT_BYTES {
        return Err(FileSealError::SubjectTooLarge.code());
    }
    Ok(bytes)
}

/// The purpose and subject name a file command expects: `--purpose` (default: the release
/// manifest) and `--name` (default: the file name of `file`).
fn file_expectation<'a>(
    file: &'a str,
    options: &'a [(String, String)],
) -> Result<(FileSealPurpose, &'a str)> {
    let purpose = match single(options, "--purpose")? {
        Some(name) => FileSealPurpose::parse(name).ok_or(FileSealError::UnknownPurpose.code())?,
        None => FileSealPurpose::ReleaseManifest,
    };
    let name = match single(options, "--name")? {
        Some(name) => name,
        None => Path::new(file)
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or(FileSealError::InvalidSubjectName.code())?,
    };
    Ok((purpose, name))
}

/// `seal-file FILE KEYFILE --out SEAL [--purpose P] [--name NAME] [--sealed-at T] [--signer-note TEXT]`
fn seal_file(args: &[String]) -> Result<Outcome> {
    let (positional, options) = parse_options(
        args,
        &[
            "--out",
            "--purpose",
            "--name",
            "--sealed-at",
            "--signer-note",
        ],
    )?;
    let [file, key_path] = positional.as_slice() else {
        return Err(USAGE);
    };
    let out = Path::new(single(&options, "--out")?.ok_or(USAGE)?);
    let (purpose, subject_name) = file_expectation(file, &options)?;
    ensure_absent(out)?;
    let key_text = read_key_file(Path::new(key_path))?;
    let key = SealKey::parse_key_file(&key_text).map_err(|error| error.code())?;
    let subject = read_subject(file)?;
    let sealed_at = match single(&options, "--sealed-at")? {
        Some(text) => text.to_owned(),
        None => now_text()?,
    };
    let issued = issue_file_seal(
        &subject,
        &key,
        &FileSealOptions {
            purpose,
            subject_name,
            sealed_at: &sealed_at,
            signer_note: single(&options, "--signer-note")?,
            randomness: MlDsaRandomness::Hedged,
        },
    )
    .map_err(FileSealError::code)?;
    write_new(out, issued.file.as_bytes(), false)?;
    let mut report = serde_json::to_value(issued.report).map_err(|_| "serialization_failed")?;
    report["written"] = json!(out.display().to_string());
    Ok((report, true))
}

/// `verify-file-seal FILE SEAL --trusted-key-id KEYID [--trusted-key-id KEYID]... [--purpose P] [--name NAME]`
fn verify_file(args: &[String]) -> Result<Outcome> {
    let (positional, options) = parse_options(args, &["--trusted-key-id", "--purpose", "--name"])?;
    let [file, seal] = positional.as_slice() else {
        return Err(USAGE);
    };
    let trusted = values(&options, "--trusted-key-id");
    let (purpose, subject_name) = file_expectation(file, &options)?;
    let report = verify_file_seal(
        &read_subject(file)?,
        &read_seal(seal)?,
        &FileSealExpectation {
            purpose,
            subject_name,
        },
        &trusted,
        &DefaultSealVerifier,
    )
    .map_err(FileSealError::code)?;
    Ok((
        serde_json::to_value(report).map_err(|_| "serialization_failed")?,
        true,
    ))
}

/// `verify-file-seal-set FILE --keys KEYSET --member SEAL [--member SEAL]... [--purpose P] [--name NAME]`
fn verify_file_set(args: &[String]) -> Result<Outcome> {
    let (positional, options) =
        parse_options(args, &["--keys", "--member", "--purpose", "--name"])?;
    let [file] = positional.as_slice() else {
        return Err(USAGE);
    };
    let keys = single(&options, "--keys")?.ok_or(USAGE)?;
    let members = values(&options, "--member");
    if members.is_empty() {
        return Err(USAGE);
    }
    if members.len() > MAX_SEAL_SET_MEMBERS {
        return Err(FileSealError::SealSetMemberCount.code());
    }
    let (purpose, subject_name) = file_expectation(file, &options)?;
    let keys = read_bounded(
        keys,
        MAX_RELEASE_KEY_SET_BYTES,
        FileSealError::InvalidReleaseKeySet.code(),
    )?;
    let keys = parse_release_key_set(&keys).map_err(FileSealError::code)?;
    let seals = members
        .iter()
        .map(|path| read_seal(path))
        .collect::<Result<Vec<_>>>()?;
    let seal_refs: Vec<&str> = seals.iter().map(String::as_str).collect();
    let report = verify_file_seal_set(
        &read_subject(file)?,
        &seal_refs,
        &keys,
        &FileSealExpectation {
            purpose,
            subject_name,
        },
        &DefaultSealVerifier,
    )
    .map_err(FileSealError::code)?;
    let satisfied = report.policy_satisfied;
    Ok((
        serde_json::to_value(report).map_err(|_| "serialization_failed")?,
        satisfied,
    ))
}

/// `verify-release-keys DIRECTORY`: check `DIRECTORY/keyset.json` and the statements and seals
/// it names.
fn release_keys(args: &[String]) -> Result<Outcome> {
    let [directory] = args else {
        return Err(USAGE);
    };
    let (keyset, load) = key_directory(Path::new(directory))?;
    let report = verify_release_key_set(&keyset, &load, &DefaultSealVerifier)
        .map_err(FileSealError::code)?;
    let valid = report.valid;
    Ok((
        serde_json::to_value(report).map_err(|_| "serialization_failed")?,
        valid,
    ))
}

/// Read `DIRECTORY/keyset.json` and return it with a loader for the files it names. The paths a
/// key set may name are fixed by its schema to plain file names under `transitions/` and
/// `revocations/`.
fn key_directory(directory: &Path) -> Result<(String, impl Fn(&str) -> Option<String> + '_)> {
    let keyset = read_bounded(
        directory
            .join("keyset.json")
            .to_str()
            .ok_or("input_unreadable")?,
        MAX_RELEASE_KEY_SET_BYTES,
        FileSealError::InvalidReleaseKeySet.code(),
    )?;
    let load = |relative: &str| {
        read_bounded(
            directory.join(relative).to_str()?,
            MAX_SEAL_BYTES,
            SealError::SealTooLarge.code(),
        )
        .ok()
    };
    Ok((keyset, load))
}

fn trust_time(options: &[(String, String)], name: &str) -> Result<Option<i64>> {
    single(options, name)?
        .map(|text| canonical_utc(text).ok_or(FileSealError::InvalidTrustTime.code()))
        .transpose()
}

/// `decide-release-trust FILE --key-dir DIRECTORY [--member SEAL]... [--now T] [--trusted-time T]
/// [--keys-valid-until T] [--previous-keys KEYSET] [--purpose P] [--name NAME]`
///
/// Every trust input comes from the command line, never from the seals or the file. Exits 0
/// only when the file is currently authorized.
fn decide_trust(args: &[String]) -> Result<Outcome> {
    let (positional, options) = parse_options(
        args,
        &[
            "--key-dir",
            "--member",
            "--now",
            "--trusted-time",
            "--keys-valid-until",
            "--previous-keys",
            "--purpose",
            "--name",
        ],
    )?;
    let [file] = positional.as_slice() else {
        return Err(USAGE);
    };
    let directory = single(&options, "--key-dir")?.ok_or(USAGE)?;
    let members = values(&options, "--member");
    if members.len() > MAX_SEAL_SET_MEMBERS {
        return Err(FileSealError::SealSetMemberCount.code());
    }
    let (purpose, subject_name) = file_expectation(file, &options)?;
    let now = match trust_time(&options, "--now")? {
        Some(seconds) => seconds,
        None => now_seconds()?,
    };
    let trusted_time = trust_time(&options, "--trusted-time")?;
    let keys_valid_until = trust_time(&options, "--keys-valid-until")?;
    let previous = single(&options, "--previous-keys")?
        .map(|path| {
            read_bounded(
                path,
                MAX_RELEASE_KEY_SET_BYTES,
                FileSealError::InvalidReleaseKeySet.code(),
            )
        })
        .transpose()?;
    let (keyset, load) = key_directory(Path::new(directory))?;
    let seals = members
        .iter()
        .map(|path| read_seal(path))
        .collect::<Result<Vec<_>>>()?;
    let seal_refs: Vec<&str> = seals.iter().map(String::as_str).collect();
    let report = decide_release_trust(
        &read_subject(file)?,
        &seal_refs,
        &FileSealExpectation {
            purpose,
            subject_name,
        },
        &ReleaseTrustInputs {
            keyset: &keyset,
            load: &load,
            previous_keyset: previous.as_deref(),
            now,
            trusted_time,
            keys_valid_until,
        },
        &DefaultSealVerifier,
    )
    .map_err(FileSealError::code)?;
    let authorized = matches!(
        report.result,
        TrustResult::ValidUnanchored
            | TrustResult::ValidAtTrustedTime
            | TrustResult::RecoveredAfterLoss
    );
    Ok((
        serde_json::to_value(report).map_err(|_| "serialization_failed")?,
        authorized,
    ))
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
        [command, rest @ ..] if command == "sign-peer-list" => peer_list_cli::run_sign(rest),
        [command, rest @ ..] if command == "verify-room-key-rotations" => rotation_cli::run(rest),
        [command, rest @ ..] if command == "sign-room-key-rotation" => rotation_cli::run_sign(rest),
        [command, rest @ ..] if command == "verify-referral" => referral_cli::run(rest),
        [command, rest @ ..] if command == "sign-referral" => referral_cli::run_sign(rest),
        [command, rest @ ..] if command == "revoke-referral" => referral_cli::run_revoke(rest),
        [command, rest @ ..] if command == "verify-referral-revocations" => {
            referral_cli::run_verify_revocations(rest)
        }
        [command, rest @ ..] if command == "verify-seal-set" => set_report(rest),
        [command, rest @ ..] if command == "keygen" => keygen(rest),
        [command, rest @ ..] if command == "sign-request" => request_cli::run(rest),
        [command, rest @ ..] if command == "seal" => issue(rest, false),
        [command, rest @ ..] if command == "renew" => issue(rest, true),
        [command, rest @ ..] if command == "seal-file" => seal_file(rest),
        [command, rest @ ..] if command == "verify-file-seal" => verify_file(rest),
        [command, rest @ ..] if command == "verify-file-seal-set" => verify_file_set(rest),
        [command, rest @ ..] if command == "verify-release-keys" => release_keys(rest),
        [command, rest @ ..] if command == "decide-release-trust" => decide_trust(rest),
        [command, rest @ ..] if command == "sign-grant" => grant_cli::run_sign(rest),
        [command, rest @ ..] if command == "narrow-grant" => grant_cli::run_narrow(rest),
        [command, rest @ ..] if command == "verify-grant-chain" => grant_cli::run_verify(rest),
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
