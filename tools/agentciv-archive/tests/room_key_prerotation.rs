//! Pre-rotation commitments (`docs/PEER_LIST.md` section 16): the commitment digest, signing a
//! statement that commits, the failure paths of the signing library and `sign-room-key-rotation
//! --commit-next-key`, and verification of a document still being signed.
//!
//! The recorded vectors, including the pre-rotation cases, are checked by
//! `tests/room_key_rotation.rs`; this file reads them for keys and documents.

use agentciv_archive::issue::files::write_new;
use agentciv_archive::issue::{MlDsaRandomness, SealKey};
use agentciv_archive::room_key_commitment::{
    COMMITMENT_PREIMAGE_VERSION, CommitmentDigest, CommittedKey, NextKeyCommitment, commit_to_keys,
    commitment_preimage,
};
use agentciv_archive::room_key_rotation::{
    RotationOptions, verify_room_key_rotations_with_default_verifier,
};
use agentciv_archive::room_key_rotation_issue::{
    RotationIssueError, SignRotationOptions, sign_room_key_rotation,
};
use agentciv_archive::timestamp::parse_utc_seconds;
use agentciv_archive::{SealAlgorithm, SealError, encode_base64};
use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const VECTORS: &str = include_str!("../../../conformance/vectors/room-key-rotation-vectors.json");
const CREATED_AT: &str = "2026-11-01T00:00:00Z";
const NOW: &str = "2026-12-03T00:00:00Z";
const WORLD: &str = "civ:example-commons.01";
const ORIGIN: &str = "https://commons.example.org";

fn vectors() -> Value {
    serde_json::from_str(VECTORS).unwrap()
}

fn unhex(text: &str) -> Vec<u8> {
    (0..text.len())
        .step_by(2)
        .map(|index| u8::from_str_radix(&text[index..index + 2], 16).unwrap())
        .collect()
}

/// An Ed25519 public test key of the recorded vectors.
fn key(name: &str) -> SealKey {
    let file = vectors();
    let secret = unhex(file["keys"][name]["ed25519_secret_hex"].as_str().unwrap());
    SealKey::from_private_key(SealAlgorithm::Ed25519, &secret, CREATED_AT).unwrap()
}

fn public(key: &SealKey) -> CommittedKey {
    CommittedKey {
        alg: key.alg(),
        public_key_b64: encode_base64(key.pubkey()),
    }
}

fn commit(digest: CommitmentDigest, keys: &[&SealKey]) -> NextKeyCommitment {
    let keys: Vec<CommittedKey> = keys.iter().map(|key| public(key)).collect();
    commit_to_keys(digest, WORLD, ORIGIN, &keys).unwrap()
}

fn case_text(id: &str) -> String {
    let file = vectors();
    let case = file["cases"]
        .as_array()
        .unwrap()
        .iter()
        .find(|case| case["id"] == id)
        .unwrap()
        .clone();
    case["document_json"].as_str().unwrap().to_owned()
}

fn now() -> i64 {
    parse_utc_seconds(NOW).unwrap()
}

fn options(commitment: Option<&NextKeyCommitment>) -> SignRotationOptions<'_> {
    SignRotationOptions {
        commitment,
        now: now(),
        previous: None,
        randomness: MlDsaRandomness::ZeroForTestVectors,
    }
}

/// A draft: `document`'s statements with the newest one's signatures (and, with `strip`, its
/// commitment) removed.
fn draft_of(document: &str, strip_commitment: bool) -> String {
    let mut value: Value = serde_json::from_str(document).unwrap();
    let head = value["rotations"]
        .as_array_mut()
        .unwrap()
        .last_mut()
        .unwrap()
        .as_object_mut()
        .unwrap();
    head.remove("signatures");
    if strip_commitment {
        head.remove("next_key_commitment");
    }
    value.to_string()
}

#[test]
fn digests_match_published_known_answers() {
    // FIPS 180-4 and FIPS 202 example values for the ASCII message "abc".
    assert_eq!(
        CommitmentDigest::Sha256.hex(b"abc"),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    assert_eq!(
        CommitmentDigest::Sha3_256.hex(b"abc"),
        "3a985da74fe225b2045c172d6bd390bd855f086e3e9d525b46bfe24511431532"
    );
    for digest in [CommitmentDigest::Sha256, CommitmentDigest::Sha3_256] {
        assert_eq!(CommitmentDigest::parse(digest.as_str()), Some(digest));
    }
    for unknown in ["SHA256", "sha-256", "sha3_256", "blake3", ""] {
        assert_eq!(CommitmentDigest::parse(unknown), None);
    }
}

#[test]
fn the_preimage_orders_keys_by_key_id_and_binds_world_and_origin() {
    let (e3, e4) = (key("key_e3"), key("key_e4"));
    let forward = commit(CommitmentDigest::Sha256, &[&e3, &e4]);
    let backward = commit(CommitmentDigest::Sha256, &[&e4, &e3]);
    assert_eq!(forward, backward);
    assert_eq!(forward.key_count, 2);
    let pairs = vec![
        (e4.key_id().to_owned(), public(&e4)),
        (e3.key_id().to_owned(), public(&e3)),
    ];
    let preimage = commitment_preimage(CommitmentDigest::Sha256, WORLD, ORIGIN, &pairs);
    let lines: Vec<&str> = preimage.lines().collect();
    assert_eq!(
        lines[..5],
        [COMMITMENT_PREIMAGE_VERSION, "sha256", WORLD, ORIGIN, "2"]
    );
    let mut ordered = [e3.key_id(), e4.key_id()];
    ordered.sort_unstable();
    let first = if ordered[0] == e3.key_id() { &e3 } else { &e4 };
    assert_eq!(
        lines[5],
        format!("ed25519 {}", encode_base64(first.pubkey()))
    );
    assert!(preimage.ends_with('\n'));
    assert_eq!(
        CommitmentDigest::Sha256.hex(preimage.as_bytes()),
        forward.digest_hex
    );
    let keys = [public(&e3)];
    let elsewhere = commit_to_keys(CommitmentDigest::Sha256, "civ:other.01", ORIGIN, &keys);
    let other_origin = commit_to_keys(
        CommitmentDigest::Sha256,
        WORLD,
        "https://other.example.org",
        &keys,
    );
    let sha3 = commit_to_keys(CommitmentDigest::Sha3_256, WORLD, ORIGIN, &keys);
    let here = commit(CommitmentDigest::Sha256, &[&e3]);
    for different in [elsewhere, other_origin, sha3] {
        assert_ne!(different.unwrap().digest_hex, here.digest_hex);
    }
}

#[test]
fn committing_refuses_bad_key_sets() {
    let e3 = key("key_e3");
    let commit_keys =
        |keys: &[CommittedKey]| commit_to_keys(CommitmentDigest::Sha256, WORLD, ORIGIN, keys);
    assert!(commit_keys(&[]).is_none());
    assert!(commit_keys(&[public(&e3), public(&e3)]).is_none());
    let five: Vec<CommittedKey> = ["key_e1", "key_e2", "key_e3", "key_e4", "key_e5"]
        .iter()
        .map(|name| public(&key(name)))
        .collect();
    assert!(commit_keys(&five).is_none());
    assert!(commit_keys(&five[..4]).is_some());
    let short = CommittedKey {
        alg: SealAlgorithm::Ed25519,
        public_key_b64: "AAAA".to_owned(),
    };
    assert_eq!(short.key_id(), Err(SealError::InvalidPubkeyLength));
    assert!(commit_keys(&[short]).is_none());
    let padded = CommittedKey {
        alg: SealAlgorithm::Ed25519,
        public_key_b64: "AAB=".to_owned(),
    };
    assert_eq!(padded.key_id(), Err(SealError::InvalidBase64));
}

#[test]
fn signing_a_committing_statement_reproduces_the_recorded_vector() {
    let recorded = case_text("valid-committed-chain");
    let committed = commit(CommitmentDigest::Sha3_256, &[&key("key_e4")]);
    let mut text = draft_of(&recorded, true);
    let mut reports = Vec::new();
    for (index, name) in ["key_e2", "key_e3"].iter().enumerate() {
        // The commitment is added before the first signature and kept on the second.
        let signed = sign_room_key_rotation(&text, &key(name), &options(Some(&committed)))
            .unwrap_or_else(|error| panic!("{name}: {error}"));
        assert_eq!(
            signed.report.next_key_commitment.as_ref(),
            Some(&committed),
            "{index}"
        );
        reports.push(signed.report.prior_commitment.clone());
        text = signed.file;
    }
    // e3 is the committed key: until it signs, its public key is unknown.
    assert_eq!(reports, ["pending", "satisfied"]);
    assert_eq!(text, format!("{recorded}\n"));
    // Without the option, an already committed draft signs as written.
    let signed =
        sign_room_key_rotation(&draft_of(&recorded, false), &key("key_e2"), &options(None))
            .unwrap();
    assert_eq!(signed.report.next_key_commitment, Some(committed));
}

#[test]
fn signing_refuses_a_conflicting_dropped_or_unsatisfied_commitment() {
    let recorded = case_text("valid-committed-chain");
    let committed = commit(CommitmentDigest::Sha3_256, &[&key("key_e4")]);
    let other = commit(CommitmentDigest::Sha256, &[&key("key_e5")]);
    let refused = |draft: &str, name: &str, commitment: Option<&NextKeyCommitment>| {
        sign_room_key_rotation(draft, &key(name), &options(commitment))
            .unwrap_err()
            .code()
    };
    // A different commitment than the draft carries.
    assert_eq!(
        refused(&draft_of(&recorded, false), "key_e2", Some(&other)),
        "rotation_commitment_conflict"
    );
    // A commitment added after a signature was made over content without it.
    let once = sign_room_key_rotation(&draft_of(&recorded, true), &key("key_e2"), &options(None));
    assert_eq!(
        once.unwrap_err().code(),
        "rotation_commitment_dropped",
        "statement 1 commits, so statement 2 must too"
    );
    let uncommitted_first = case_text("valid-first-rotation");
    let half = sign_room_key_rotation(
        &draft_of(&uncommitted_first, false),
        &key("key_e1"),
        &options(None),
    )
    .unwrap()
    .file;
    assert_eq!(
        refused(&half, "key_e2", Some(&committed)),
        "rotation_commitment_conflict"
    );
    assert_eq!(
        RotationIssueError::CommitmentConflict.to_string(),
        "rotation_commitment_conflict"
    );
    // A thief holding e2 drafts a move to e5: e2 can sign (the committed key has not), and the
    // statement is refused once e5 signs and its public key shows it is not the committed one.
    let stolen = case_text("commitment-mismatch");
    let half =
        sign_room_key_rotation(&draft_of(&stolen, false), &key("key_e2"), &options(None)).unwrap();
    assert_eq!(half.report.prior_commitment, "pending");
    assert!(!half.report.complete);
    assert_eq!(
        refused(&half.file, "key_e5", None),
        "rotation_commitment_mismatch"
    );
}

#[test]
fn a_verified_report_names_the_head_commitment() {
    let report = verify_room_key_rotations_with_default_verifier(
        &case_text("valid-inception-commitment"),
        &RotationOptions {
            now: now(),
            ..RotationOptions::default()
        },
    )
    .unwrap();
    assert_eq!(report.prerotation, "committed");
    assert_eq!(report.commitments_satisfied, 1);
    assert_eq!(
        report.statements[0].previous_key_ids,
        report.statements[0].next_key_ids
    );
    let value = serde_json::to_value(&report).unwrap();
    assert_eq!(value["statements"][1]["prior_commitment"], "satisfied");
    assert_eq!(
        value["statements"][1]["next_key_commitment"]["digest_alg"],
        "sha256"
    );
    // A report without commitments has no commitment member at all.
    let plain = verify_room_key_rotations_with_default_verifier(
        &case_text("valid-ed25519-chain"),
        &RotationOptions {
            now: now(),
            ..RotationOptions::default()
        },
    )
    .unwrap();
    let value = serde_json::to_value(&plain).unwrap();
    assert!(value["statements"][0].get("next_key_commitment").is_none());
    assert_eq!(value["prerotation"], "none");
    // A first statement past sequence 1 with nothing earlier to compare is not_visible.
    let pruned = verify_room_key_rotations_with_default_verifier(
        &case_text("valid-pruned-chain"),
        &RotationOptions {
            now: now(),
            ..RotationOptions::default()
        },
    )
    .unwrap();
    assert_eq!(pruned.statements[0].prior_commitment, "not_visible");
}

#[test]
fn a_previous_document_without_the_earlier_statement_binds_nothing() {
    // The caller accepted the committed chain; the operator now serves statement 2 alone. The
    // caller's document has statement 1, so statement 2 is held to its commitment.
    let previous = case_text("valid-committed-first");
    let pruned = case_text("valid-committed-pruned");
    let options = RotationOptions {
        now: now(),
        previous: Some(&previous),
        ..RotationOptions::default()
    };
    let report = verify_room_key_rotations_with_default_verifier(&pruned, &options).unwrap();
    assert_eq!(report.statements[0].prior_commitment, "satisfied");
    // A previous document that holds only later statements has nothing to say about the first.
    let chain = case_text("valid-committed-chain");
    let options = RotationOptions {
        now: now(),
        previous: Some(&pruned),
        ..RotationOptions::default()
    };
    let report = verify_room_key_rotations_with_default_verifier(&chain, &options).unwrap();
    assert_eq!(report.statements[0].prior_commitment, "none");
}

// ---------------------------------------------------------------------------
// The command
// ---------------------------------------------------------------------------

fn cli(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_agentciv-archive"))
        .args(args)
        .output()
        .unwrap()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).trim().to_owned()
}

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "agentciv-prerotation-{name}-{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn write(dir: &Path, name: &str, text: &str) -> String {
    let path = dir.join(name);
    fs::write(&path, text).unwrap();
    path.display().to_string()
}

fn write_key(dir: &Path, name: &str) -> String {
    let path = dir.join(format!("{name}.key.json"));
    write_new(&path, key(name).to_key_file().as_bytes(), true).unwrap();
    path.display().to_string()
}

fn write_public(dir: &Path, name: &str, with_id: bool) -> String {
    let key = key(name);
    let mut entry = json!({"alg": "ed25519", "public_key_b64": encode_base64(key.pubkey())});
    if with_id {
        entry["key_id"] = json!(key.key_id());
    }
    write(dir, &format!("{name}.pub.json"), &entry.to_string())
}

#[test]
fn sign_command_commits_to_public_keys_and_refuses_with_fixed_codes() {
    let dir = scratch("sign");
    let recorded = case_text("valid-committed-chain");
    let draft = write(&dir, "draft.json", &draft_of(&recorded, true));
    let e2 = write_key(&dir, "key_e2");
    let e3 = write_key(&dir, "key_e3");
    let e4_pub = write_public(&dir, "key_e4", true);
    let half = dir.join("half.json").display().to_string();
    let output = cli(&[
        "sign-room-key-rotation",
        &draft,
        &e2,
        "--out",
        &half,
        "--now",
        NOW,
        "--commit-next-key",
        &e4_pub,
        "--commit-digest-alg",
        "sha3-256",
    ]);
    assert!(output.status.success(), "{}", stderr(&output));
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["next_key_commitment"]["digest_alg"], "sha3-256");
    assert_eq!(report["prior_commitment"], "pending");
    let full = dir.join("full.json").display().to_string();
    let output = cli(&[
        "sign-room-key-rotation",
        &half,
        &e3,
        "--out",
        &full,
        "--now",
        NOW,
    ]);
    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(fs::read_to_string(&full).unwrap(), format!("{recorded}\n"));

    // SHA-256 is the default digest.
    let e4_bare = write_public(&dir, "key_e4", false);
    let sha2 = dir.join("sha2.json").display().to_string();
    let output = cli(&[
        "sign-room-key-rotation",
        &draft,
        &e2,
        "--out",
        &sha2,
        "--now",
        NOW,
        "--commit-next-key",
        &e4_bare,
    ]);
    assert!(output.status.success(), "{}", stderr(&output));
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["next_key_commitment"]["digest_alg"], "sha256");

    let other = dir.join("other.json").display().to_string();
    let wrong_id = write(
        &dir,
        "wrong-id.pub.json",
        &json!({"alg": "ed25519", "public_key_b64": encode_base64(key("key_e4").pubkey()),
            "key_id": key("key_e5").key_id()})
        .to_string(),
    );
    let short = write(
        &dir,
        "short.pub.json",
        &json!({"alg": "ed25519", "public_key_b64": "AAAA"}).to_string(),
    );
    let not_room = write(
        &dir,
        "slh.pub.json",
        &json!({"alg": "slh-dsa-sha2-128s", "public_key_b64": "AAAA"}).to_string(),
    );
    let e5_pub = write_public(&dir, "key_e5", false);
    let mut five = Vec::new();
    for _ in 0..5 {
        five.extend(["--commit-next-key", e4_pub.as_str()]);
    }
    let base = [
        "sign-room-key-rotation",
        draft.as_str(),
        e2.as_str(),
        "--out",
        other.as_str(),
        "--now",
        NOW,
    ];
    let with = |extra: &[&str]| -> Vec<String> {
        base.iter()
            .chain(extra)
            .map(|text| (*text).to_owned())
            .collect()
    };
    for (args, code) in [
        // A key file with a private key is not a public key file.
        (with(&["--commit-next-key", &e2]), "invalid_commitment_key"),
        (
            with(&["--commit-next-key", &wrong_id]),
            "invalid_commitment_key",
        ),
        (
            with(&["--commit-next-key", &short]),
            "invalid_commitment_key",
        ),
        (
            with(&["--commit-next-key", "/nonexistent.pub.json"]),
            "input_unreadable",
        ),
        (
            with(&["--commit-next-key", &not_room]),
            "room_key_algorithm_not_allowed",
        ),
        (
            with(&["--commit-next-key", &e4_pub, "--commit-next-key", &e4_pub]),
            "invalid_commitment_key",
        ),
        (with(&five), "too_many_key_ids"),
        (
            with(&["--commit-next-key", &e4_pub, "--commit-digest-alg", "md5"]),
            "unsupported_digest_algorithm",
        ),
        (with(&["--commit-digest-alg", "sha256"]), "usage"),
        (with(&["--commit-next-key"]), "usage"),
        (
            with(&[
                "--commit-next-key",
                &e4_pub,
                "--commit-digest-alg",
                "sha256",
                "--commit-digest-alg",
                "sha256",
            ]),
            "usage",
        ),
    ] {
        let refs: Vec<&str> = args.iter().map(String::as_str).collect();
        let output = cli(&refs);
        assert!(!output.status.success(), "{args:?}");
        assert!(
            stderr(&output).contains(code),
            "{args:?}: {}",
            stderr(&output)
        );
    }
    // A commitment to e5 on a draft that already commits to e4 conflicts.
    let committed_draft = write(&dir, "committed.json", &draft_of(&recorded, false));
    let output = cli(&[
        "sign-room-key-rotation",
        &committed_draft,
        &e2,
        "--out",
        &other,
        "--now",
        NOW,
        "--commit-next-key",
        &e5_pub,
    ]);
    assert!(stderr(&output).contains("rotation_commitment_conflict"));
    // A draft that is not JSON is refused.
    let garbage = write(&dir, "garbage.json", "not json");
    let output = cli(&[
        "sign-room-key-rotation",
        &garbage,
        &e2,
        "--out",
        &other,
        "--commit-next-key",
        &e4_pub,
    ]);
    assert!(stderr(&output).contains("invalid_room_key_rotations_schema"));
    assert!(!Path::new(&other).exists());
    let _ = fs::remove_dir_all(&dir);
}
