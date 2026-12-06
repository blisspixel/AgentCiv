//! Seal sets: all-of verification over verifier-pinned keys, recorded conformance vectors,
//! the command line, and failure paths.
//!
//! Regenerate `conformance/vectors/archive-seal-set-vectors.json` with
//! `AGENTCIV_WRITE_SEAL_SET_VECTORS=1 cargo test -p agentciv-archive --features pq-seal
//! --test seal_set`.

use agentciv_archive::issue::{IssueOptions, MlDsaRandomness, SealKey, parse_algorithm};
use agentciv_archive::{
    DefaultSealVerifier, MAX_RENEWALS, MAX_SEAL_SET_MEMBERS, PQ_SEAL_ENABLED, RequiredSealKey,
    SealError, SealPolicy, SealSetMember, issue_seal, parse_seal_policy, verify_seal_chain,
    verify_seal_set,
};
use serde_json::{Value, json};
use std::fs;
use std::path::Path;
use std::process::{Command, Output};

const VECTORS_PATH: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../conformance/vectors/archive-seal-set-vectors.json"
);
const VECTORS: &str = include_str!("../../../conformance/vectors/archive-seal-set-vectors.json");
const CRYPTO_VECTORS: &str =
    include_str!("../../../conformance/vectors/archive-seal-crypto-vectors.json");
const RENEWAL_VECTORS: &str =
    include_str!("../../../conformance/vectors/archive-seal-renewal-vectors.json");
const FIXTURE_BUNDLE: &str =
    include_str!("../../../conformance/fixtures/valid/archive-bundle.json");
const FORMAT: &str = "agentciv-archive-seal-set-vectors/0.1";
const POLICY_VERSION: &str = "agentciv-archive-seal-policy/0.1-draft";
const SEALED_AT: &str = "2026-12-01T00:00:00Z";
const EVALUATED: &str = "2031-01-01T00:00:00Z";
const WEAK_FROM: &str = "2030-01-01T00:00:00Z";
const NOTE: &str =
    "Public test key from archive-seal-crypto-vectors; never use it to seal real records.";
const PQ: &str = "pq-seal";

fn bundle() -> String {
    FIXTURE_BUNDLE.replace("\r\n", "\n")
}

fn unhex(text: &str) -> Vec<u8> {
    (0..text.len())
        .step_by(2)
        .map(|index| u8::from_str_radix(&text[index..index + 2], 16).unwrap())
        .collect()
}

fn key(name: &str) -> SealKey {
    let vectors: Value = serde_json::from_str(CRYPTO_VECTORS).unwrap();
    let key = &vectors["keys"][name];
    let alg = parse_algorithm(key["alg"].as_str().unwrap()).unwrap();
    let hex = [
        "fips205_private_key_hex",
        "rfc10073_private_key_hex",
        "ml_dsa_65_seed_hex",
        "ed25519_secret_hex",
    ]
    .iter()
    .find_map(|field| key[*field].as_str())
    .unwrap();
    SealKey::from_private_key(alg, &unhex(hex), SEALED_AT).unwrap()
}

/// The deterministic seal file a public test key issues over the fixture bundle.
fn seal(name: &str) -> String {
    issue_seal(
        &bundle(),
        &key(name),
        &IssueOptions {
            sealed_at: SEALED_AT,
            signer_note: Some(NOTE),
            time_anchor_json: None,
            ml_dsa_randomness: MlDsaRandomness::ZeroForTestVectors,
        },
    )
    .unwrap()
    .file
}

/// A seal file with one bit of its signature flipped (canonical base64 kept).
fn flipped(file: &str) -> String {
    let mut value: Value = serde_json::from_str(file).unwrap();
    let mut signature = value["signature_b64"].as_str().unwrap().to_owned();
    let first = if signature.starts_with('A') { "B" } else { "A" };
    signature.replace_range(0..1, first);
    value["signature_b64"] = json!(signature);
    let mut text = serde_json::to_string_pretty(&value).unwrap();
    text.push('\n');
    text
}

fn required(names: &[&str]) -> Value {
    Value::Array(
        names
            .iter()
            .map(|name| {
                let key = key(name);
                json!({"alg": key.alg().as_str(), "key_id": key.key_id(),
                    "note": format!("archive-seal-crypto-vectors.json keys.{name}")})
            })
            .collect(),
    )
}

fn policy(names: &[&str], weak: &[&str]) -> Value {
    let mut policy = json!({
        "policy_version": POLICY_VERSION,
        "evaluation_time": EVALUATED,
        "required_seal_keys": required(names),
    });
    if !weak.is_empty() {
        policy["weak_algorithms"] = Value::Array(
            weak.iter()
                .map(|alg| {
                    json!({"alg": alg, "weak_after": WEAK_FROM,
                    "note": "Example only: this date is illustrative, not a forecast."})
                })
                .collect(),
        );
    }
    policy
}

fn case(
    id: &str,
    description: &str,
    requires: Option<&str>,
    policy: Value,
    members: Vec<Vec<String>>,
) -> Value {
    let text = serde_json::to_string(&policy).unwrap();
    let parsed = parse_seal_policy(&text).unwrap();
    let refs: Vec<Vec<&str>> = members
        .iter()
        .map(|member| member.iter().map(String::as_str).collect())
        .collect();
    let set: Vec<SealSetMember<'_>> = refs
        .iter()
        .map(|member| SealSetMember {
            seal: member[0],
            renewals: &member[1..],
        })
        .collect();
    let report = verify_seal_set(
        &bundle(),
        &set,
        &parsed,
        parsed.evaluation_time.unwrap(),
        &DefaultSealVerifier,
    )
    .unwrap();
    json!({
        "id": id,
        "description": description,
        "requires_feature": requires,
        "policy": policy,
        "members": members,
        "expected": {
            "policy_satisfied": report.policy_satisfied,
            "failures": report.failures,
            "strong_required_keys": report.strong_required_keys,
            "required_keys": report.required_keys.iter().map(|key| json!({
                "alg": key.alg.as_str(), "key_id": key.key_id, "status": key.status,
                "member": key.member, "link": key.link})).collect::<Vec<_>>(),
            "members": report.members.iter().map(|member| json!({
                "status": member.status, "pinned": member.pinned,
                "chain_verified": member.chain_verified, "error": member.error,
                "error_link": member.error_link})).collect::<Vec<_>>(),
        },
    })
}

fn generate() -> Vec<Value> {
    let (a, b) = (seal("ed25519_a"), seal("ed25519_b"));
    let mut cases = vec![
        case(
            "ed25519-pair-all-valid",
            "Two pinned Ed25519 keys, each with a valid seal over the bundle. Accepted.",
            None,
            policy(&["ed25519_a", "ed25519_b"], &[]),
            vec![vec![a.clone()], vec![b.clone()]],
        ),
        case(
            "ed25519-pair-one-missing",
            "Two pinned keys, but the seal under ed25519_b was stripped. The set is incomplete; a verifier that accepted any one seal would have accepted it.",
            None,
            policy(&["ed25519_a", "ed25519_b"], &[]),
            vec![vec![a.clone()]],
        ),
        case(
            "ed25519-pair-one-invalid",
            "Two pinned keys; the seal under ed25519_b has a flipped signature bit. A failing member under a pinned key fails the set, and the key has no valid seal.",
            None,
            policy(&["ed25519_a", "ed25519_b"], &[]),
            vec![vec![a.clone()], vec![flipped(&b)]],
        ),
        case(
            "ed25519-unpinned-extra-member",
            "Only ed25519_a is pinned. A valid seal under ed25519_b is reported and ignored: neither trusted nor fatal.",
            None,
            policy(&["ed25519_a"], &[]),
            vec![vec![a.clone()], vec![b.clone()]],
        ),
        case(
            "ed25519-unpinned-invalid-extra-member",
            "Only ed25519_a is pinned. An invalid seal under the unpinned ed25519_b is reported and ignored.",
            None,
            policy(&["ed25519_a"], &[]),
            vec![vec![a.clone()], vec![flipped(&b)]],
        ),
        case(
            "pinned-key-without-any-seal",
            "Two pinned keys and two seals, both under ed25519_a. Two seals under one key do not stand in for a second key.",
            None,
            policy(&["ed25519_a", "ed25519_b"], &[]),
            vec![vec![a.clone()], vec![a.clone()]],
        ),
    ];
    if PQ_SEAL_ENABLED {
        cases.extend(generate_pq(&a));
    }
    cases
}

fn generate_pq(a: &str) -> Vec<Value> {
    let (hybrid, slh) = (seal("composite_a"), seal("slh_dsa_sha2_128s_a"));
    let pinned = ["composite_a", "slh_dsa_sha2_128s_a"];
    let renewal_vectors: Value = serde_json::from_str(RENEWAL_VECTORS).unwrap();
    let acceptance = renewal_vectors["chain_cases"]
        .as_array()
        .unwrap()
        .iter()
        .find(|case| case["id"] == "acceptance-ed25519-seal-renewed-before-ed25519-became-weak")
        .unwrap();
    let chain: Vec<String> = acceptance["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|file| file.as_str().unwrap().to_owned())
        .collect();
    let original: Value = serde_json::from_str(&chain[0]).unwrap();
    let mut protected_policy = acceptance["policy"].clone();
    let mut keys = vec![json!({"alg": "ed25519", "key_id": original["key_id"],
        "note": "archive-seal-renewal-vectors.json keys.seal_ed25519"})];
    keys.extend(
        required(&["slh_dsa_sha2_128s_a"])
            .as_array()
            .unwrap()
            .clone(),
    );
    protected_policy["required_seal_keys"] = Value::Array(keys);
    vec![
        case(
            "hybrid-and-slh-dsa-all-valid",
            "The recommended pair: an RFC 10073 ed25519+ml-dsa-65 seal and an independent FIPS 205 slh-dsa-sha2-128s seal, both pinned. Accepted only because both verify.",
            Some(PQ),
            policy(&pinned, &[]),
            vec![vec![hybrid.clone()], vec![slh.clone()]],
        ),
        case(
            "hybrid-and-slh-dsa-slh-stripped",
            "The SLH-DSA member was stripped. The hybrid seal alone does not satisfy a policy that pins both keys.",
            Some(PQ),
            policy(&pinned, &[]),
            vec![vec![hybrid.clone()]],
        ),
        case(
            "hybrid-and-slh-dsa-slh-invalid",
            "The SLH-DSA member has a flipped signature bit. The set fails.",
            Some(PQ),
            policy(&pinned, &[]),
            vec![vec![hybrid.clone()], vec![flipped(&slh)]],
        ),
        case(
            "hybrid-and-slh-dsa-unpinned-extra",
            "Both pinned members are valid; an extra Ed25519 seal under an unpinned key is ignored.",
            Some(PQ),
            policy(&pinned, &[]),
            vec![vec![hybrid.clone()], vec![slh.clone()], vec![a.to_owned()]],
        ),
        case(
            "lattice-weak-hybrid-dropped-slh-carries",
            "The policy marks ed25519+ml-dsa-65 weak from 2030 (the case where module lattices fall). At evaluation in 2031 the hybrid member is dropped (dropped_weak) and the hash-based member still carries the set.",
            Some(PQ),
            policy(&pinned, &["ed25519+ml-dsa-65"]),
            vec![vec![hybrid.clone()], vec![slh.clone()]],
        ),
        case(
            "weak-member-alone-does-not-satisfy",
            "The policy marks slh-dsa-sha2-128s weak. Only the SLH-DSA seal is presented, so the pinned hybrid key, which is not weak, is missing; the weak member never satisfies the set on its own.",
            Some(PQ),
            policy(&pinned, &["slh-dsa-sha2-128s"]),
            vec![vec![slh.clone()]],
        ),
        case(
            "every-pinned-algorithm-weak",
            "The policy marks both pinned algorithms weak. Both are dropped and no strong member remains.",
            Some(PQ),
            policy(&pinned, &["ed25519+ml-dsa-65", "slh-dsa-sha2-128s"]),
            vec![vec![hybrid.clone()], vec![slh.clone()]],
        ),
        case(
            "weak-member-protected-by-renewal",
            "The renewal vectors' acceptance chain (an Ed25519 seal renewed in 2027 under ed25519+ml-dsa-65 with an ML-DSA-44 witness cosignature) pinned beside an SLH-DSA seal. With ed25519 weak from 2030, the Ed25519 key is protected_by_renewal, which is reported but not required, and the SLH-DSA key is the strong member.",
            Some(PQ),
            protected_policy,
            vec![chain, vec![slh.clone()]],
        ),
    ]
}

fn recorded() -> Value {
    serde_json::from_str(VECTORS).unwrap()
}

fn available(value: &Value) -> bool {
    PQ_SEAL_ENABLED || value["requires_feature"].is_null()
}

#[test]
fn recorded_seal_set_vectors_regenerate_byte_for_byte() {
    let generated = generate();
    let mut file = recorded();
    if std::env::var_os("AGENTCIV_WRITE_SEAL_SET_VECTORS").is_some() {
        if !PQ_SEAL_ENABLED {
            panic!("write vectors with --features pq-seal");
        }
        file["cases"] = Value::Array(generated.clone());
        let mut text = serde_json::to_string_pretty(&file).unwrap();
        text.push('\n');
        fs::write(VECTORS_PATH, text).unwrap();
    }
    assert_eq!(file["format"], FORMAT);
    let recorded: Vec<Value> = file["cases"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|case| available(case))
        .cloned()
        .collect();
    assert_eq!(recorded, generated);
    if PQ_SEAL_ENABLED {
        assert_eq!(file["cases"].as_array().unwrap().len(), 14);
    }
}

#[test]
fn recorded_outcomes_match_the_stated_rules() {
    let file = recorded();
    let outcome = |id: &str| {
        file["cases"]
            .as_array()
            .unwrap()
            .iter()
            .find(|case| case["id"] == id)
            .unwrap()["expected"]
            .clone()
    };
    let failures = |id: &str| outcome(id)["failures"].clone();
    assert_eq!(failures("ed25519-pair-all-valid"), json!([]));
    assert_eq!(
        failures("ed25519-pair-one-missing"),
        json!(["seal_set_incomplete"])
    );
    assert_eq!(
        failures("ed25519-pair-one-invalid"),
        json!(["seal_set_member_failed", "seal_set_incomplete"])
    );
    assert_eq!(
        outcome("ed25519-pair-one-invalid")["members"][1]["error"],
        "cryptographic_verification_failed"
    );
    for id in [
        "ed25519-unpinned-extra-member",
        "ed25519-unpinned-invalid-extra-member",
    ] {
        assert_eq!(outcome(id)["policy_satisfied"], true, "{id}");
        assert_eq!(outcome(id)["members"][1]["status"], "unpinned_ignored");
    }
    assert_eq!(
        failures("pinned-key-without-any-seal"),
        json!(["seal_set_incomplete"])
    );
    if !PQ_SEAL_ENABLED {
        return;
    }
    assert_eq!(failures("hybrid-and-slh-dsa-all-valid"), json!([]));
    assert_eq!(
        failures("hybrid-and-slh-dsa-slh-stripped"),
        json!(["seal_set_incomplete"])
    );
    assert_eq!(
        failures("hybrid-and-slh-dsa-slh-invalid"),
        json!(["seal_set_member_failed", "seal_set_incomplete"])
    );
    assert_eq!(failures("hybrid-and-slh-dsa-unpinned-extra"), json!([]));
    let lattice = outcome("lattice-weak-hybrid-dropped-slh-carries");
    assert_eq!(lattice["policy_satisfied"], true);
    assert_eq!(lattice["required_keys"][0]["status"], "dropped_weak");
    assert_eq!(lattice["required_keys"][1]["status"], "satisfied");
    let alone = outcome("weak-member-alone-does-not-satisfy");
    assert_eq!(alone["failures"], json!(["seal_set_incomplete"]));
    assert_eq!(alone["required_keys"][0]["status"], "missing");
    assert_eq!(alone["required_keys"][1]["status"], "dropped_weak");
    assert_eq!(
        failures("every-pinned-algorithm-weak"),
        json!(["no_strong_member"])
    );
    let protected = outcome("weak-member-protected-by-renewal");
    assert_eq!(protected["policy_satisfied"], true);
    assert_eq!(
        protected["required_keys"][0]["status"],
        "protected_by_renewal"
    );
    assert_eq!(protected["required_keys"][0]["link"], 0);
    assert_eq!(protected["strong_required_keys"], 1);
}

// ---------------------------------------------------------------------------
// Library failure paths
// ---------------------------------------------------------------------------

fn ed_policy(names: &[&str]) -> SealPolicy {
    parse_seal_policy(&policy(names, &[]).to_string()).unwrap()
}

#[test]
fn library_refuses_malformed_inputs_before_judging_members() {
    let bundle = bundle();
    let a = seal("ed25519_a");
    let one = [SealSetMember {
        seal: &a,
        renewals: &[],
    }];
    let pinned = ed_policy(&["ed25519_a"]);
    let at = pinned.evaluation_time.unwrap();
    let verify = |members: &[SealSetMember<'_>], policy: &SealPolicy, time: i64, input: &str| {
        verify_seal_set(input, members, policy, time, &DefaultSealVerifier).unwrap_err()
    };
    assert_eq!(
        verify(&one, &SealPolicy::default(), at, &bundle),
        SealError::SealSetPolicyWithoutRequiredKeys
    );
    assert_eq!(
        verify(&[], &pinned, at, &bundle),
        SealError::SealSetMemberCount
    );
    let many = vec![one[0]; MAX_SEAL_SET_MEMBERS + 1];
    assert_eq!(
        verify(&many, &pinned, at, &bundle),
        SealError::SealSetMemberCount
    );
    assert_eq!(
        verify(&one, &pinned, i64::MAX, &bundle),
        SealError::InvalidEvaluationTime
    );
    assert_eq!(verify(&one, &pinned, at, "{}").code(), "invalid_bundle");
    assert_eq!(
        SealError::SealSetPolicyWithoutRequiredKeys.to_string(),
        "seal_set_policy_without_required_keys"
    );
    assert_eq!(
        SealError::SealSetMemberCount.to_string(),
        "seal_set_member_count"
    );
    // Exactly the maximum is accepted; duplicate members are counted, not rejected.
    let most = vec![one[0]; MAX_SEAL_SET_MEMBERS];
    let report = verify_seal_set(&bundle, &most, &pinned, at, &DefaultSealVerifier).unwrap();
    assert!(report.policy_satisfied);
    assert_eq!(report.members.len(), MAX_SEAL_SET_MEMBERS);
    assert!(!report.authority_transferred);
    assert_eq!(report.source_authenticity, "key_possession_verified_only");
}

#[test]
fn unreadable_members_count_as_pinned_failures_and_long_chains_fail() {
    let bundle = bundle();
    let a = seal("ed25519_a");
    let pinned = ed_policy(&["ed25519_a"]);
    let at = pinned.evaluation_time.unwrap();
    let garbage = [
        SealSetMember {
            seal: &a,
            renewals: &[],
        },
        SealSetMember {
            seal: "not json",
            renewals: &[],
        },
    ];
    let report = verify_seal_set(&bundle, &garbage, &pinned, at, &DefaultSealVerifier).unwrap();
    assert!(!report.policy_satisfied);
    assert_eq!(report.failures, vec!["seal_set_member_failed"]);
    let member = &report.members[1];
    assert_eq!(member.link_keys, vec![None]);
    assert!(member.pinned && !member.chain_verified);
    assert_eq!(member.error.as_deref(), Some("invalid_json"));
    assert_eq!(member.error_link, Some(0));

    let renewals = vec!["{}"; MAX_RENEWALS + 1];
    let long = [SealSetMember {
        seal: &a,
        renewals: &renewals,
    }];
    let report = verify_seal_set(&bundle, &long, &pinned, at, &DefaultSealVerifier).unwrap();
    assert_eq!(
        report.members[0].error.as_deref(),
        Some("renewal_chain_too_long")
    );
    assert_eq!(
        report.failures,
        vec!["seal_set_member_failed", "seal_set_incomplete"]
    );
}

#[test]
fn chain_verification_refuses_a_seal_set_policy() {
    let bundle = bundle();
    let a = seal("ed25519_a");
    let pinned = ed_policy(&["ed25519_a"]);
    let error = verify_seal_chain(
        &bundle,
        &a,
        &[],
        &pinned,
        pinned.evaluation_time.unwrap(),
        &DefaultSealVerifier,
    )
    .unwrap_err();
    assert_eq!(
        error.error.code(),
        "seal_set_policy_requires_verify_seal_set"
    );
    assert_eq!(error.link_index, 0);
    // The same policy without required keys verifies the chain as before.
    let mut plain = pinned.clone();
    plain.required_seal_keys.clear();
    assert!(
        verify_seal_chain(
            &bundle,
            &a,
            &[],
            &plain,
            1_900_000_000,
            &DefaultSealVerifier
        )
        .unwrap()
        .policy_satisfied
    );
}

#[test]
fn policy_parsing_checks_required_seal_keys() {
    let pinned = ed_policy(&["ed25519_a", "ed25519_b"]);
    assert_eq!(pinned.required_seal_keys.len(), 2);
    assert_eq!(
        pinned.required_seal_keys[0],
        RequiredSealKey {
            alg: key("ed25519_a").alg(),
            key_id: key("ed25519_a").key_id().to_owned(),
        }
    );
    let mut duplicate = policy(&["ed25519_a"], &[]);
    let entry = duplicate["required_seal_keys"][0].clone();
    let mut renamed = entry.clone();
    renamed["note"] = json!("same key_id, different note");
    duplicate["required_seal_keys"] = json!([entry, renamed]);
    assert_eq!(
        parse_seal_policy(&duplicate.to_string()).unwrap_err(),
        SealError::InvalidPolicy
    );
    let mut empty = policy(&["ed25519_a"], &[]);
    empty["required_seal_keys"] = json!([]);
    assert_eq!(
        parse_seal_policy(&empty.to_string()).unwrap_err(),
        SealError::InvalidPolicy
    );
    let mut unknown = policy(&["ed25519_a"], &[]);
    unknown["required_seal_keys"][0]["alg"] = json!("ml-dsa-44");
    assert_eq!(
        parse_seal_policy(&unknown.to_string()).unwrap_err(),
        SealError::InvalidPolicy
    );
}

// ---------------------------------------------------------------------------
// Command line
// ---------------------------------------------------------------------------

fn cli(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_agentciv-archive"))
        .args(args)
        .output()
        .unwrap()
}

fn write(dir: &Path, name: &str, text: &str) -> String {
    let path = dir.join(name);
    fs::write(&path, text).unwrap();
    path.to_str().unwrap().to_owned()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr)
        .trim_end()
        .to_owned()
}

#[test]
fn cli_verify_seal_set_reports_every_recorded_case() {
    let dir = tempfile::tempdir().unwrap();
    let bundle = write(dir.path(), "bundle.json", &bundle());
    for (index, case) in recorded()["cases"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|case| available(case))
        .enumerate()
    {
        let policy = write(
            dir.path(),
            &format!("policy-{index}.json"),
            &case["policy"].to_string(),
        );
        let mut args = vec!["verify-seal-set".to_owned(), bundle.clone(), policy];
        for (member, files) in case["members"].as_array().unwrap().iter().enumerate() {
            args.push("--member".to_owned());
            for (link, file) in files.as_array().unwrap().iter().enumerate() {
                args.push(write(
                    dir.path(),
                    &format!("case-{index}-member-{member}-link-{link}.json"),
                    file.as_str().unwrap(),
                ));
            }
        }
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        let output = cli(&args);
        let report: Value = serde_json::from_slice(&output.stdout).unwrap();
        let expected = &case["expected"];
        assert_eq!(
            report["policy_satisfied"], expected["policy_satisfied"],
            "{}",
            case["id"]
        );
        assert_eq!(report["failures"], expected["failures"], "{}", case["id"]);
        assert_eq!(
            output.status.success(),
            expected["policy_satisfied"].as_bool().unwrap(),
            "{}",
            case["id"]
        );
        assert_eq!(report["authority_transferred"], false);
        assert_eq!(report["evaluation_time"], case["policy"]["evaluation_time"]);
    }
}

#[test]
fn cli_verify_seal_refuses_a_policy_whose_weak_dates_it_would_not_apply() {
    let dir = tempfile::tempdir().unwrap();
    let bundle = write(dir.path(), "bundle.json", &bundle());
    let a = write(dir.path(), "a.json", &seal("ed25519_a"));
    let weak_policy = write(
        dir.path(),
        "weak-policy.json",
        &json!({
            "policy_version": POLICY_VERSION, "evaluation_time": EVALUATED,
            "weak_algorithms": [{"alg": "ed25519", "weak_after": WEAK_FROM}],
        })
        .to_string(),
    );
    // One seal checked alone has no renewal to protect it, and `verify-seal` does not judge
    // weak dates. It must not report success under a policy that marks an algorithm weak.
    let output = cli(&["verify-seal", &bundle, &a, &weak_policy]);
    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
    assert_eq!(
        stderr(&output),
        "weak_algorithm_policy_requires_verify_seal_chain"
    );
    // The chain command applies the same policy and says the seal is not protected.
    let chain = cli(&["verify-seal-chain", &bundle, &weak_policy, &a]);
    assert!(!chain.status.success());
    let report: Value = serde_json::from_slice(&chain.stdout).unwrap();
    assert_eq!(report["policy_satisfied"], false);
    assert_eq!(report["links"][0]["policy_status"], "unprotected");
    // inspect-seal reports one seal's facts and judges no policy.
    assert!(
        cli(&["inspect-seal", &bundle, &a, &weak_policy])
            .status
            .success()
    );
    // A policy with no weak dates is still accepted for its trust roots.
    let plain_policy = write(
        dir.path(),
        "plain-policy.json",
        &json!({"policy_version": POLICY_VERSION, "evaluation_time": EVALUATED}).to_string(),
    );
    assert!(
        cli(&["verify-seal", &bundle, &a, &plain_policy])
            .status
            .success()
    );
}

#[test]
fn cli_refuses_set_policies_outside_verify_seal_set_and_malformed_sets() {
    let dir = tempfile::tempdir().unwrap();
    let bundle = write(dir.path(), "bundle.json", &bundle());
    let a = write(dir.path(), "a.json", &seal("ed25519_a"));
    let set_policy = write(
        dir.path(),
        "set-policy.json",
        &policy(&["ed25519_a"], &[]).to_string(),
    );
    let plain_policy = write(
        dir.path(),
        "plain-policy.json",
        &json!({"policy_version": POLICY_VERSION, "evaluation_time": EVALUATED}).to_string(),
    );
    for args in [
        vec!["verify-seal-chain", &bundle, &set_policy, &a],
        vec!["verify-seal", &bundle, &a, &set_policy],
    ] {
        let output = cli(&args);
        assert!(!output.status.success(), "{args:?}");
        assert_eq!(stderr(&output), "seal_set_policy_requires_verify_seal_set");
    }
    // inspect-seal only reports one seal's facts and still accepts the policy's trust roots.
    let inspected = cli(&["inspect-seal", &bundle, &a, &set_policy]);
    assert!(inspected.status.success());
    let output = cli(&["verify-seal-set", &bundle, &plain_policy, "--member", &a]);
    assert_eq!(stderr(&output), "seal_set_policy_without_required_keys");
    for args in [
        vec!["verify-seal-set", &bundle],
        vec!["verify-seal-set", &bundle, &set_policy],
        vec!["verify-seal-set", &bundle, &set_policy, &a],
        vec!["verify-seal-set", &bundle, &set_policy, "--member"],
        vec![
            "verify-seal-set",
            &bundle,
            &set_policy,
            "--member",
            &a,
            "--member",
        ],
        vec![
            "verify-seal-set",
            &bundle,
            &set_policy,
            "--member",
            &a,
            "--chain",
            &a,
        ],
    ] {
        let output = cli(&args);
        assert!(!output.status.success(), "{args:?}");
        assert!(stderr(&output).starts_with("usage:"), "{args:?}");
    }
    let mut many = vec!["verify-seal-set", &bundle, &set_policy];
    for _ in 0..=MAX_SEAL_SET_MEMBERS {
        many.extend(["--member", &a]);
    }
    assert_eq!(stderr(&cli(&many)), "seal_set_member_count");
    let mut long = vec!["verify-seal-set", &bundle, &set_policy, "--member"];
    for _ in 0..=MAX_RENEWALS + 1 {
        long.push(&a);
    }
    assert_eq!(stderr(&cli(&long)), "renewal_chain_too_long");
    let missing = dir.path().join("missing.json");
    let output = cli(&[
        "verify-seal-set",
        &bundle,
        &set_policy,
        "--member",
        missing.to_str().unwrap(),
    ]);
    assert_eq!(stderr(&output), "input_unreadable");
    let output = cli(&["verify-seal-set", &a, &set_policy, "--member", &a]);
    assert_eq!(stderr(&output), "invalid_bundle");
    // Without evaluation_time the current clock is used.
    let mut now_policy = policy(&["ed25519_a"], &[]);
    now_policy
        .as_object_mut()
        .unwrap()
        .remove("evaluation_time");
    let now_policy = write(dir.path(), "now-policy.json", &now_policy.to_string());
    let output = cli(&["verify-seal-set", &bundle, &now_policy, "--member", &a]);
    assert!(output.status.success(), "{}", stderr(&output));
}
