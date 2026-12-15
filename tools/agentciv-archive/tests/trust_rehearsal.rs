//! Trust rehearsal (issue 194): will a fresh verifier make the same trust decision after a
//! key rotation, a retirement, a loss, or a suspected compromise?
//!
//! Every key here is a test-only key. The release keys are Ed25519 keys whose secrets are
//! SHA-256 of fixed labels, so `conformance/vectors/trust-rehearsal-vectors.json` regenerates
//! byte for byte; a second run repeats every scenario with fresh keys from the operating system
//! generator. The verifier is always the `agentciv-archive` binary in its own process, working in
//! a new scratch directory that holds only the files a verifier would hold: its own key set
//! copy, the sealed file, and the seals. Every time and refresh date is passed on its command
//! line; nothing is read from the seals. The archive scenarios reuse the recorded archive seal,
//! anchor, and seal set vectors and their test keys, which are separate from the release keys.
//!
//! Regenerate the vectors with
//! `AGENTCIV_WRITE_TRUST_REHEARSAL_VECTORS=1 cargo test -p agentciv-archive --test trust_rehearsal`.

use agentciv_archive::issue::{MlDsaRandomness, SealKey};
use agentciv_archive::release_trust::{
    AUTHORIZED, KEY_REFUSED_COMPROMISE, NOT_AUTHORIZED, NOT_EVALUATED_NO_TRUSTED_TIME,
    NOT_EVALUATED_STALE, NOT_VERIFIED_AT_TRUSTED_TIME, SUCCESSION_NOT_CHECKED, SUCCESSION_VERIFIED,
    VERIFIED_AT_TRUSTED_TIME,
};
use agentciv_archive::{
    DefaultSealVerifier, FileSealError, FileSealExpectation, FileSealOptions, FileSealPurpose,
    KEY_STATEMENT_VERSION, PQ_SEAL_ENABLED, RELEASE_KEYS_VERSION, ReleaseTrustInputs,
    SealAlgorithm, TrustResult, decide_release_trust, encode_base64, issue_file_seal,
};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");
const VECTORS: &str = include_str!("../../../conformance/vectors/trust-rehearsal-vectors.json");
const RENEWAL_VECTORS: &str =
    include_str!("../../../conformance/vectors/archive-seal-renewal-vectors.json");
const SET_VECTORS: &str =
    include_str!("../../../conformance/vectors/archive-seal-set-vectors.json");
const FIXTURE_BUNDLE: &str =
    include_str!("../../../conformance/fixtures/valid/archive-bundle.json");
const FIXTURE_SEAL: &str = include_str!("../../../conformance/fixtures/valid/archive-seal.json");
const FORMAT: &str = "agentciv-trust-rehearsal-vectors/0.1";
const SUBJECT_NAME: &str = "SHA256SUMS";

/// The rehearsal timeline. All of it is fictional.
const GENESIS: &str = "2027-01-01T00:00:00Z";
const V1_SEALED: &str = "2027-02-01T00:00:00Z";
const TRUSTED: &str = "2027-02-02T00:00:00Z";
const OLD_COPY_REFRESH: &str = "2027-04-01T00:00:00Z";
const CHANGE: &str = "2027-05-01T00:00:00Z";
const V2_SEALED: &str = "2027-06-01T00:00:00Z";
const NOW: &str = "2027-07-01T00:00:00Z";
const FRESH_COPY_REFRESH: &str = "2027-10-01T00:00:00Z";
const NOTE: &str = "Test-only key for the trust rehearsal; not a project key.";

const RELEASE_KEYS: [&str; 5] = [
    "release-a",
    "release-b",
    "release-c",
    "release-d",
    "release-e",
];

type Tree = BTreeMap<String, String>;

fn sha256(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn pretty(value: &Value) -> String {
    let mut text = serde_json::to_string_pretty(value).unwrap();
    text.push('\n');
    text
}

fn secret_label(name: &str) -> String {
    format!("agentciv trust rehearsal test-only {name}")
}

/// Recorded keys: Ed25519 secrets are SHA-256 of a fixed label.
fn recorded_keys() -> BTreeMap<&'static str, SealKey> {
    RELEASE_KEYS
        .iter()
        .map(|name| {
            let secret = Sha256::digest(secret_label(name).as_bytes());
            let key = SealKey::from_private_key(SealAlgorithm::Ed25519, &secret, GENESIS).unwrap();
            (*name, key)
        })
        .collect()
}

/// Fresh keys from the operating system generator: the recommended hybrid when this build can
/// issue it, otherwise Ed25519.
fn fresh_keys() -> BTreeMap<&'static str, SealKey> {
    let alg = if PQ_SEAL_ENABLED {
        SealAlgorithm::Ed25519MlDsa65
    } else {
        SealAlgorithm::Ed25519
    };
    RELEASE_KEYS
        .iter()
        .map(|name| (*name, SealKey::generate(alg, GENESIS).unwrap()))
        .collect()
}

/// A synthetic manifest in the `SHA256SUMS` layout. It names no real release asset.
fn manifest(version: &str) -> String {
    [
        "agentciv-archive-synthetic-test-target",
        "SOURCE_COMMIT",
        "VERSION",
    ]
    .iter()
    .map(|asset| {
        let content = format!("trust rehearsal synthetic {version} {asset}\n");
        format!("{}  {asset}\n", sha256(content.as_bytes()))
    })
    .collect()
}

/// The `VERSION` asset the inaccurate manifest describes, and the different bytes it claims.
const ACTUAL_VERSION: &str = "v0.0.1-synthetic\n";
const CLAIMED_VERSION: &str = "v9.9.9-synthetic\n";

/// A manifest whose `VERSION` line is wrong: it lists the digest of bytes the release does not
/// contain. Sealing it is still sealing these exact bytes.
fn inaccurate_manifest() -> String {
    format!("{}  VERSION\n", sha256(CLAIMED_VERSION.as_bytes()))
}

fn subjects() -> BTreeMap<&'static str, String> {
    BTreeMap::from([
        ("v1", manifest("v1")),
        ("v2", manifest("v2")),
        ("inaccurate", inaccurate_manifest()),
    ])
}

struct Builder<'a> {
    keys: &'a BTreeMap<&'static str, SealKey>,
    randomness: MlDsaRandomness,
}

impl Builder<'_> {
    fn key(&self, name: &str) -> &SealKey {
        &self.keys[name]
    }

    fn seal(
        &self,
        bytes: &[u8],
        signer: &str,
        purpose: FileSealPurpose,
        name: &str,
        at: &str,
    ) -> String {
        issue_file_seal(
            bytes,
            self.key(signer),
            &FileSealOptions {
                purpose,
                subject_name: name,
                sealed_at: at,
                signer_note: Some(NOTE),
                randomness: self.randomness,
            },
        )
        .unwrap()
        .file
    }

    fn manifest_seal(&self, subject: &str, signer: &str, at: &str) -> String {
        self.seal(
            subject.as_bytes(),
            signer,
            FileSealPurpose::ReleaseManifest,
            SUBJECT_NAME,
            at,
        )
    }

    fn entry(&self, name: &str, introduced_by: &str, not_before: &str) -> Value {
        let key = self.key(name);
        json!({"name": name, "alg": key.alg().as_str(), "key_id": key.key_id(),
            "pubkey_b64": encode_base64(key.pubkey()), "not_before": not_before,
            "status": "active", "introduced_by": introduced_by})
    }

    /// Add `statement` at `path` to `tree`, sealed by each of `signers`.
    fn statement(
        &self,
        tree: &mut Tree,
        path: &str,
        statement: &Value,
        signers: &[&str],
        at: &str,
    ) {
        let text = pretty(statement);
        let file = path.rsplit_once('/').unwrap().1;
        let stem = path.strip_suffix(".json").unwrap();
        for signer in signers {
            let seal = self.seal(
                text.as_bytes(),
                signer,
                FileSealPurpose::ReleaseKeyStatement,
                file,
                at,
            );
            tree.insert(
                format!("{stem}.{}.seal.json", self.key(signer).key_id()),
                seal,
            );
        }
        tree.insert(path.to_owned(), text);
    }

    fn add(&self, tree: &mut Tree, name: &str, path: &str, signers: &[&str]) -> Value {
        let key = self.key(name);
        let statement = json!({"statement_version": KEY_STATEMENT_VERSION, "action": "add",
            "key": {"name": name, "alg": key.alg().as_str(), "key_id": key.key_id(),
                "pubkey_b64": encode_base64(key.pubkey()), "not_before": CHANGE},
            "created_at": CHANGE});
        self.statement(tree, path, &statement, signers, CHANGE);
        self.entry(name, path, CHANGE)
    }

    fn retire(&self, tree: &mut Tree, name: &str, signers: &[&str], made: &str) -> &'static str {
        let path = "transitions/0002-retire-release-a.json";
        let key = self.key(name);
        let statement = json!({"statement_version": KEY_STATEMENT_VERSION, "action": "retire",
            "key": {"alg": key.alg().as_str(), "key_id": key.key_id()},
            "created_at": made});
        self.statement(tree, path, &statement, signers, made);
        path
    }

    fn revoke(
        &self,
        tree: &mut Tree,
        name: &str,
        reason: &str,
        signers: &[&str],
        made: &str,
    ) -> &'static str {
        let path = "revocations/0001-revoke-release-a.json";
        let key = self.key(name);
        let statement = json!({"statement_version": KEY_STATEMENT_VERSION, "action": "revoke",
            "key": {"alg": key.alg().as_str(), "key_id": key.key_id()},
            "created_at": made, "reason": reason});
        self.statement(tree, path, &statement, signers, made);
        path
    }

    fn finish(mut tree: Tree, keys: Vec<Value>) -> Tree {
        let set = json!({"keyset_version": RELEASE_KEYS_VERSION, "state": "keys_published",
            "keys": keys});
        tree.insert("keyset.json".to_owned(), pretty(&set));
        tree
    }

    /// The key set copies a verifier may hold or be offered during refresh.
    fn key_sets(&self) -> BTreeMap<&'static str, Tree> {
        let genesis = || {
            vec![
                self.entry("release-a", "genesis", GENESIS),
                self.entry("release-b", "genesis", GENESIS),
            ]
        };
        let mut sets = BTreeMap::new();
        sets.insert("genesis", Self::finish(Tree::new(), genesis()));

        // Planned rotation: release-c replaces release-a, which retires with its own signed statement.
        let mut tree = Tree::new();
        let mut keys = genesis();
        let added = self.add(
            &mut tree,
            "release-c",
            "transitions/0001-add-release-c.json",
            &["release-c", "release-a", "release-b"],
        );
        let retirement = self.retire(&mut tree, "release-a", &["release-a", "release-b"], CHANGE);
        keys[0]["status"] = json!("retired");
        keys[0]["status_changed_at"] = json!(CHANGE);
        keys[0]["retirement"] = json!(retirement);
        keys.push(added);
        sets.insert("rotated", Self::finish(tree, keys));

        // The same rotation without a signed retirement statement (refused on succession).
        let mut tree = Tree::new();
        let mut keys = genesis();
        let added = self.add(
            &mut tree,
            "release-c",
            "transitions/0001-add-release-c.json",
            &["release-c", "release-a", "release-b"],
        );
        keys[0]["status"] = json!("retired");
        keys[0]["status_changed_at"] = json!(CHANGE);
        keys.push(added);
        sets.insert("rotated-unsigned", Self::finish(tree, keys));

        // The same rotation, but release-a's write grant is revoked as superseded.
        let mut tree = Tree::new();
        let mut keys = genesis();
        let added = self.add(
            &mut tree,
            "release-c",
            "transitions/0001-add-release-c.json",
            &["release-c", "release-a", "release-b"],
        );
        let revocation = self.revoke(
            &mut tree,
            "release-a",
            "superseded",
            &["release-a", "release-b"],
            CHANGE,
        );
        keys[0]["status"] = json!("revoked");
        keys[0]["status_changed_at"] = json!(CHANGE);
        keys[0]["revocation"] = json!(revocation);
        keys.push(added);
        sets.insert("superseded", Self::finish(tree, keys));

        // release-a may be compromised: revoked with release-a's own seal (plus release-b), replaced by release-e.
        let mut tree = Tree::new();
        let mut keys = genesis();
        let added = self.add(
            &mut tree,
            "release-e",
            "transitions/0001-add-release-e.json",
            &["release-e", "release-b"],
        );
        let revocation = self.revoke(
            &mut tree,
            "release-a",
            "key_compromise",
            &["release-a", "release-b"],
            CHANGE,
        );
        keys[0]["status"] = json!("revoked");
        keys[0]["status_changed_at"] = json!(CHANGE);
        keys[0]["revocation"] = json!(revocation);
        keys.push(added);
        sets.insert("compromised", Self::finish(tree, keys));

        // Hostile substitution: only release-b (one sibling key) seals a revocation of release-a.
        // Refused on succession so one compromised key cannot drop another required key.
        let mut tree = Tree::new();
        let mut keys = genesis();
        let added = self.add(
            &mut tree,
            "release-e",
            "transitions/0001-add-release-e.json",
            &["release-e", "release-b"],
        );
        let revocation = self.revoke(
            &mut tree,
            "release-a",
            "key_compromise",
            &["release-b"],
            CHANGE,
        );
        keys[0]["status"] = json!("revoked");
        keys[0]["status_changed_at"] = json!(CHANGE);
        keys[0]["revocation"] = json!(revocation);
        keys.push(added);
        sets.insert("compromised-sibling-only", Self::finish(tree, keys));

        // release-a was lost: its revocation statement was made and sealed at genesis, as the
        // runbook asks, and release-d is added by release-b.
        let mut tree = Tree::new();
        let mut keys = genesis();
        let added = self.add(
            &mut tree,
            "release-d",
            "transitions/0001-add-release-d.json",
            &["release-d", "release-b"],
        );
        let revocation = self.revoke(
            &mut tree,
            "release-a",
            "key_loss",
            &["release-a", "release-b"],
            GENESIS,
        );
        keys[0]["status"] = json!("revoked");
        keys[0]["status_changed_at"] = json!(CHANGE);
        keys[0]["revocation"] = json!(revocation);
        keys.push(added);
        sets.insert("lost", Self::finish(tree, keys));
        sets
    }

    fn seals(&self) -> BTreeMap<String, String> {
        let subjects = subjects();
        let mut seals = BTreeMap::new();
        for signer in ["release-a", "release-b"] {
            seals.insert(
                format!("v1.{signer}"),
                self.manifest_seal(&subjects["v1"], signer, V1_SEALED),
            );
            seals.insert(
                format!("inaccurate.{signer}"),
                self.manifest_seal(&subjects["inaccurate"], signer, V1_SEALED),
            );
        }
        for signer in ["release-b", "release-c", "release-d", "release-e"] {
            seals.insert(
                format!("v2.{signer}"),
                self.manifest_seal(&subjects["v2"], signer, V2_SEALED),
            );
        }
        // Whoever holds release-a after a compromise can claim any time: this seal over v2
        // claims the v1 date.
        seals.insert(
            "v2.release-a-backdated".to_owned(),
            self.manifest_seal(&subjects["v2"], "release-a", V1_SEALED),
        );
        let mut damaged: Value = serde_json::from_str(&seals["v1.release-a"]).unwrap();
        let signature = damaged["signature_b64"].as_str().unwrap();
        let flipped = if signature.starts_with('A') { "B" } else { "A" };
        damaged["signature_b64"] = json!(format!("{flipped}{}", &signature[1..]));
        seals.insert("v1.release-a-damaged".to_owned(), pretty(&damaged));
        seals
    }
}

/// One rehearsal scenario: the inputs a verifier supplies and the decision it must reach.
struct Scenario {
    id: &'static str,
    scenario: &'static str,
    description: &'static str,
    subject: &'static str,
    key_set: &'static str,
    previous_key_set: Option<&'static str>,
    members: &'static [&'static str],
    trusted_time: Option<&'static str>,
    keys_valid_until: Option<&'static str>,
    /// `(result, current_authorization, historical_verification, succession)`, or an error code.
    expected: Result<(TrustResult, &'static str, &'static str, &'static str), &'static str>,
}

fn scenarios() -> Vec<Scenario> {
    use TrustResult::*;
    let s =
        |id, scenario, description, subject, key_set, members, trusted_time, expected| Scenario {
            id,
            scenario,
            description,
            subject,
            key_set,
            previous_key_set: None,
            members,
            trusted_time,
            keys_valid_until: None,
            expected: Ok(expected),
        };
    vec![
        s(
            "unsigned",
            "unsigned",
            "A manifest with no seal, checked against the genesis key set.",
            "v1",
            "genesis",
            &[],
            None,
            (
                Unsigned,
                NOT_AUTHORIZED,
                NOT_EVALUATED_NO_TRUSTED_TIME,
                SUCCESSION_NOT_CHECKED,
            ),
        ),
        s(
            "valid-unanchored",
            "valid but unanchored",
            "Both active keys sealed v1. No trusted time is stated, so only the signer-claimed sealed_at speaks to time.",
            "v1",
            "genesis",
            &["v1.release-a", "v1.release-b"],
            None,
            (
                ValidUnanchored,
                AUTHORIZED,
                NOT_EVALUATED_NO_TRUSTED_TIME,
                SUCCESSION_NOT_CHECKED,
            ),
        ),
        s(
            "valid-at-trusted-time",
            "trusted time stated by the verifier",
            "As valid-unanchored, with a trusted time the verifier states from its own record of the seal digests.",
            "v1",
            "genesis",
            &["v1.release-a", "v1.release-b"],
            Some(TRUSTED),
            (
                ValidAtTrustedTime,
                AUTHORIZED,
                VERIFIED_AT_TRUSTED_TIME,
                SUCCESSION_NOT_CHECKED,
            ),
        ),
        s(
            "required-signer-missing",
            "required signer missing",
            "Only release-a sealed v1; release-b is active and required.",
            "v1",
            "genesis",
            &["v1.release-a"],
            None,
            (
                RequiredSignerMissing,
                NOT_AUTHORIZED,
                NOT_EVALUATED_NO_TRUSTED_TIME,
                SUCCESSION_NOT_CHECKED,
            ),
        ),
        Scenario {
            keys_valid_until: Some(OLD_COPY_REFRESH),
            expected: Ok((
                StaleTrustPolicy,
                NOT_EVALUATED_STALE,
                NOT_EVALUATED_STALE,
                SUCCESSION_NOT_CHECKED,
            )),
            ..s(
                "stale-trust-policy",
                "stale trust policy",
                "A verifier still holding the genesis copy, whose stated refresh date has passed, is shown v2 sealed after the rotation. It makes no decision.",
                "v2",
                "genesis",
                &["v2.release-b", "v2.release-c"],
                None,
                (Unsigned, "", "", ""),
            )
        },
        s(
            "stale-copy-without-refresh-date",
            "stale trust policy, not detected",
            "The same verifier without a refresh date reaches a wrong answer: it requires the retired release-a. This is why a key set copy needs a refresh date.",
            "v2",
            "genesis",
            &["v2.release-b", "v2.release-c"],
            None,
            (
                RequiredSignerMissing,
                NOT_AUTHORIZED,
                NOT_EVALUATED_NO_TRUSTED_TIME,
                SUCCESSION_NOT_CHECKED,
            ),
        ),
        Scenario {
            previous_key_set: Some("genesis"),
            keys_valid_until: Some(FRESH_COPY_REFRESH),
            ..s(
                "fresh-copy-after-rotation",
                "fresh verifier after rotation",
                "The verifier refreshes to the rotated key set, checks that it extends its genesis copy, and accepts v2.",
                "v2",
                "rotated",
                &["v2.release-b", "v2.release-c"],
                None,
                (
                    ValidUnanchored,
                    AUTHORIZED,
                    NOT_EVALUATED_NO_TRUSTED_TIME,
                    SUCCESSION_VERIFIED,
                ),
            )
        },
        s(
            "planned-retirement",
            "planned retirement",
            "v1 was sealed by release-a and release-b before release-a was retired. It verifies at the trusted time; it is not currently authorized, because release-c, active now, never sealed it.",
            "v1",
            "rotated",
            &["v1.release-a", "v1.release-b"],
            Some(TRUSTED),
            (
                PlannedRetirement,
                NOT_AUTHORIZED,
                VERIFIED_AT_TRUSTED_TIME,
                SUCCESSION_NOT_CHECKED,
            ),
        ),
        s(
            "current-grant-revoked",
            "historically valid signer whose current write grant is revoked",
            "As planned-retirement, but release-a was revoked as superseded. Historical verification at the trusted time holds; current authorization does not.",
            "v1",
            "superseded",
            &["v1.release-a", "v1.release-b"],
            Some(TRUSTED),
            (
                CurrentGrantRevoked,
                NOT_AUTHORIZED,
                VERIFIED_AT_TRUSTED_TIME,
                SUCCESSION_NOT_CHECKED,
            ),
        ),
        s(
            "suspected-compromise",
            "suspected compromise",
            "Whoever holds the compromised release-a sealed v2 and backdated sealed_at to the v1 date. The seal verifies as bytes and counts for nothing.",
            "v2",
            "compromised",
            &["v2.release-a-backdated"],
            None,
            (
                SuspectedCompromise,
                NOT_AUTHORIZED,
                NOT_EVALUATED_NO_TRUSTED_TIME,
                SUCCESSION_NOT_CHECKED,
            ),
        ),
        s(
            "suspected-compromise-earlier-release",
            "suspected compromise, earlier release",
            "v1, sealed before the compromise was found, is refused even at the trusted time: the compromise may predate the recorded change.",
            "v1",
            "compromised",
            &["v1.release-a", "v1.release-b"],
            Some(TRUSTED),
            (
                SuspectedCompromise,
                NOT_AUTHORIZED,
                NOT_VERIFIED_AT_TRUSTED_TIME,
                SUCCESSION_NOT_CHECKED,
            ),
        ),
        s(
            "signer-lost",
            "loss",
            "release-a was lost and revoked with its pre-made statement. v1 still verifies at the trusted time and is not currently authorized.",
            "v1",
            "lost",
            &["v1.release-a", "v1.release-b"],
            Some(TRUSTED),
            (
                SignerLost,
                NOT_AUTHORIZED,
                VERIFIED_AT_TRUSTED_TIME,
                SUCCESSION_NOT_CHECKED,
            ),
        ),
        s(
            "recovered-after-loss",
            "recovery after loss",
            "v2 is sealed by release-b and by release-d, which release-b added after the loss.",
            "v2",
            "lost",
            &["v2.release-b", "v2.release-d"],
            None,
            (
                RecoveredAfterLoss,
                AUTHORIZED,
                NOT_EVALUATED_NO_TRUSTED_TIME,
                SUCCESSION_NOT_CHECKED,
            ),
        ),
        s(
            "inaccurate-claim-bytes-only",
            "inaccurate claim in authentic bytes",
            "The manifest lists a VERSION digest for bytes the release does not contain. Both seals verify: the decision covers the sealed bytes, not whether what they say is true.",
            "inaccurate",
            "genesis",
            &["inaccurate.release-a", "inaccurate.release-b"],
            None,
            (
                ValidUnanchored,
                AUTHORIZED,
                NOT_EVALUATED_NO_TRUSTED_TIME,
                SUCCESSION_NOT_CHECKED,
            ),
        ),
        s(
            "seal-invalid",
            "damaged seal",
            "One bit of release-a's signature over v1 is changed.",
            "v1",
            "genesis",
            &["v1.release-a-damaged", "v1.release-b"],
            None,
            (
                SealInvalid,
                NOT_AUTHORIZED,
                NOT_EVALUATED_NO_TRUSTED_TIME,
                SUCCESSION_NOT_CHECKED,
            ),
        ),
        Scenario {
            previous_key_set: Some("rotated"),
            expected: Err("release_key_set_not_a_successor"),
            ..s(
                "not-a-successor",
                "refused key set refresh",
                "A verifier holding the rotated copy is offered the compromised copy, which drops release-c. The refresh is refused before any decision.",
                "v2",
                "compromised",
                &["v2.release-b", "v2.release-e"],
                None,
                (Unsigned, "", "", ""),
            )
        },
        Scenario {
            previous_key_set: Some("genesis"),
            keys_valid_until: Some(FRESH_COPY_REFRESH),
            ..s(
                "fresh-copy-after-compromise",
                "fresh verifier after compromise",
                "The verifier refreshes from genesis to the compromised copy, where release-a's revocation carries release-a's own seal, and accepts v2.",
                "v2",
                "compromised",
                &["v2.release-b", "v2.release-e"],
                None,
                (
                    ValidUnanchored,
                    AUTHORIZED,
                    NOT_EVALUATED_NO_TRUSTED_TIME,
                    SUCCESSION_VERIFIED,
                ),
            )
        },
        Scenario {
            previous_key_set: Some("genesis"),
            keys_valid_until: Some(FRESH_COPY_REFRESH),
            ..s(
                "fresh-copy-after-loss",
                "fresh verifier after loss",
                "The verifier refreshes from genesis to the lost copy, where release-a's pre-made revocation carries release-a's own seal, and accepts v2.",
                "v2",
                "lost",
                &["v2.release-b", "v2.release-d"],
                None,
                (
                    RecoveredAfterLoss,
                    AUTHORIZED,
                    NOT_EVALUATED_NO_TRUSTED_TIME,
                    SUCCESSION_VERIFIED,
                ),
            )
        },
        Scenario {
            previous_key_set: Some("genesis"),
            expected: Err("release_key_set_not_a_successor"),
            ..s(
                "unsigned-retirement-refused",
                "refused unsigned retirement",
                "A verifier holding genesis is offered a copy that retires release-a with no signed retirement statement. Succession refuses it.",
                "v2",
                "rotated-unsigned",
                &["v2.release-b", "v2.release-c"],
                None,
                (Unsigned, "", "", ""),
            )
        },
        Scenario {
            previous_key_set: Some("genesis"),
            expected: Err("release_key_set_not_a_successor"),
            ..s(
                "sibling-only-revocation-refused",
                "refused sibling-only revocation",
                "A verifier holding genesis is offered a copy where only release-b sealed a revocation of release-a. Succession refuses it so one compromised key cannot drop another required key.",
                "v2",
                "compromised-sibling-only",
                &["v2.release-b", "v2.release-e"],
                None,
                (Unsigned, "", "", ""),
            )
        },
    ]
}

fn scenario_value(scenario: &Scenario) -> Value {
    let expected = match scenario.expected {
        Ok((result, current, historical, succession)) => json!({"result": result.code(),
            "current_authorization": current, "historical_verification": historical,
            "succession": succession, "exit_success": matches!(result,
                TrustResult::ValidUnanchored | TrustResult::ValidAtTrustedTime | TrustResult::RecoveredAfterLoss)}),
        Err(code) => json!({"error": code}),
    };
    json!({"id": scenario.id, "scenario": scenario.scenario, "description": scenario.description,
        "subject": scenario.subject, "key_set": scenario.key_set,
        "previous_key_set": scenario.previous_key_set, "members": scenario.members,
        "now": NOW, "trusted_time": scenario.trusted_time,
        "keys_valid_until": scenario.keys_valid_until, "expected": expected})
}

fn build_vectors(keys: &BTreeMap<&'static str, SealKey>, randomness: MlDsaRandomness) -> Value {
    let builder = Builder { keys, randomness };
    let key_values: Map<String, Value> = keys
        .iter()
        .map(|(name, key)| {
            let secret = Sha256::digest(secret_label(name).as_bytes());
            (
                (*name).to_owned(),
                json!({"alg": key.alg().as_str(), "key_id": key.key_id(),
                "pubkey_b64": encode_base64(key.pubkey()), "secret_label": secret_label(name),
                "ed25519_secret_hex": hex(&secret)}),
            )
        })
        .collect();
    json!({
        "format": FORMAT,
        "notes": [
            "Trust rehearsal for issue 194: each scenario is a verifier decision with agentciv-archive decide-release-trust (docs/RELEASE_SIGNING.md, section 10).",
            "Every key is a test-only Ed25519 key whose secret is SHA-256 of secret_label. None is a project key. No AgentCiv release key exists and no release has been sealed.",
            "The subjects are synthetic files in the SHA256SUMS layout. They name no real release asset. The timeline (2027) is fictional.",
            "Trust inputs are supplied by the verifier: key_set is its key set copy, previous_key_set an earlier copy it already trusted, now the decision time, trusted_time a time it states from its own record, keys_valid_until the time its copy must be refreshed. Nothing is read from a seal.",
            "key_sets maps a copy name to the files of its directory, by path relative to that directory. seals maps <subject>.<signer> to the exact file seal text.",
            "Regenerate with AGENTCIV_WRITE_TRUST_REHEARSAL_VECTORS=1 cargo test -p agentciv-archive --test trust_rehearsal."
        ],
        "keys": key_values,
        "subjects": subjects(),
        "actual_version_asset": ACTUAL_VERSION,
        "key_sets": builder.key_sets(),
        "seals": builder.seals(),
        "scenarios": scenarios().iter().map(scenario_value).collect::<Vec<_>>(),
    })
}

fn recorded() -> Value {
    serde_json::from_str(VECTORS).unwrap()
}

#[test]
fn recorded_vectors_regenerate_byte_for_byte_from_fixed_labels() {
    let built = pretty(&build_vectors(
        &recorded_keys(),
        MlDsaRandomness::ZeroForTestVectors,
    ));
    if std::env::var_os("AGENTCIV_WRITE_TRUST_REHEARSAL_VECTORS").is_some() {
        fs::write(
            Path::new(ROOT).join("conformance/vectors/trust-rehearsal-vectors.json"),
            &built,
        )
        .unwrap();
        return;
    }
    assert_eq!(VECTORS.replace("\r\n", "\n"), built);
}

// ---------------------------------------------------------------------------
// The scratch verifier
// ---------------------------------------------------------------------------

fn cli(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_agentciv-archive"))
        .args(args)
        .output()
        .unwrap()
}

fn text(path: &Path) -> &str {
    path.to_str().unwrap()
}

/// Write `files` under `directory`, creating subdirectories.
fn materialize(directory: &Path, files: &Map<String, Value>) {
    for (path, content) in files {
        let target = directory.join(path);
        fs::create_dir_all(target.parent().unwrap()).unwrap();
        fs::write(target, content.as_str().unwrap()).unwrap();
    }
}

/// Run one scenario in a new scratch directory holding only what a verifier holds, and return
/// the parsed report (or the error code) and whether the process succeeded.
fn run_scenario(vectors: &Value, scenario: &Value) -> (Result<Value, String>, bool) {
    let scratch = tempfile::tempdir().unwrap();
    let keys = scratch.path().join("trusted-keys");
    materialize(
        &keys,
        vectors["key_sets"][scenario["key_set"].as_str().unwrap()]
            .as_object()
            .unwrap(),
    );
    let subject = scratch.path().join(SUBJECT_NAME);
    fs::write(
        &subject,
        vectors["subjects"][scenario["subject"].as_str().unwrap()]
            .as_str()
            .unwrap(),
    )
    .unwrap();
    let mut args: Vec<String> = vec![
        "decide-release-trust".into(),
        text(&subject).into(),
        "--key-dir".into(),
        text(&keys).into(),
        "--now".into(),
        scenario["now"].as_str().unwrap().into(),
    ];
    for (index, member) in scenario["members"].as_array().unwrap().iter().enumerate() {
        let path = scratch.path().join(format!("member-{index}.seal.json"));
        fs::write(
            &path,
            vectors["seals"][member.as_str().unwrap()].as_str().unwrap(),
        )
        .unwrap();
        args.extend(["--member".into(), text(&path).into()]);
    }
    for (field, flag) in [
        ("trusted_time", "--trusted-time"),
        ("keys_valid_until", "--keys-valid-until"),
    ] {
        if let Some(value) = scenario[field].as_str() {
            args.extend([flag.into(), value.into()]);
        }
    }
    if let Some(previous) = scenario["previous_key_set"].as_str() {
        let path = scratch.path().join("previous-keyset.json");
        fs::write(
            &path,
            vectors["key_sets"][previous]["keyset.json"]
                .as_str()
                .unwrap(),
        )
        .unwrap();
        args.extend(["--previous-keys".into(), text(&path).into()]);
    }
    let refs: Vec<&str> = args.iter().map(String::as_str).collect();
    let output = cli(&refs);
    let success = output.status.success();
    if output.stdout.is_empty() {
        let code = String::from_utf8_lossy(&output.stderr)
            .trim_end()
            .to_owned();
        return (Err(code), success);
    }
    (Ok(serde_json::from_slice(&output.stdout).unwrap()), success)
}

fn check_scenarios(vectors: &Value) {
    let scenarios = vectors["scenarios"].as_array().unwrap();
    assert!(scenarios.len() >= 16);
    for scenario in scenarios {
        let id = &scenario["id"];
        let expected = &scenario["expected"];
        let (report, success) = run_scenario(vectors, scenario);
        if let Some(code) = expected["error"].as_str() {
            assert_eq!(report.unwrap_err(), code, "{id}");
            assert!(!success, "{id}");
            continue;
        }
        let report = report.unwrap_or_else(|code| panic!("{id}: {code}"));
        assert_eq!(report["result"], expected["result"], "{id}");
        assert_eq!(
            report["current_authorization"]["status"], expected["current_authorization"],
            "{id}"
        );
        assert_eq!(
            report["historical_verification"]["status"], expected["historical_verification"],
            "{id}"
        );
        assert_eq!(
            report["trust_inputs"]["succession"], expected["succession"],
            "{id}"
        );
        assert_eq!(success, expected["exit_success"].as_bool().unwrap(), "{id}");
        // A valid seal never speaks for more than the bytes and the key.
        assert_eq!(report["content_truth"], "not_established", "{id}");
        assert_eq!(report["publication_consent"], "not_established", "{id}");
        assert_eq!(
            report["build_provenance"], "not_established_by_a_file_seal",
            "{id}"
        );
        assert_eq!(report["sealed_at_basis"], "signer_claimed", "{id}");
        assert_eq!(report["authority_transferred"], false, "{id}");
        assert_eq!(report["trust_inputs"]["supplied_by"], "verifier", "{id}");
        let basis = if scenario["trusted_time"].is_null() {
            Value::Null
        } else {
            json!("stated_by_verifier")
        };
        assert_eq!(
            report["historical_verification"]["trusted_time_basis"], basis,
            "{id}"
        );
    }
    let results: std::collections::BTreeSet<&str> = scenarios
        .iter()
        .filter_map(|scenario| scenario["expected"]["result"].as_str())
        .collect();
    assert_eq!(results.len(), 11, "{results:?}");
}

#[test]
fn every_recorded_scenario_reaches_its_decision_in_a_fresh_verifier() {
    check_scenarios(&recorded());
}

#[test]
fn fresh_random_keys_reach_the_same_decisions() {
    let keys = fresh_keys();
    let vectors = build_vectors(&keys, MlDsaRandomness::Hedged);
    let recorded = recorded();
    assert_ne!(vectors["keys"], recorded["keys"]);
    assert_eq!(vectors["scenarios"], recorded["scenarios"]);
    check_scenarios(&vectors);
}

#[test]
fn compromise_details_are_reported_per_key() {
    let vectors = recorded();
    let scenario = vectors["scenarios"]
        .as_array()
        .unwrap()
        .iter()
        .find(|scenario| scenario["id"] == "suspected-compromise-earlier-release")
        .unwrap();
    let (report, _) = run_scenario(&vectors, scenario);
    let report = report.unwrap();
    let historical = report["historical_verification"]["required_keys"]
        .as_array()
        .unwrap();
    let outcomes: Vec<(&str, &str)> = historical
        .iter()
        .map(|key| {
            (
                key["name"].as_str().unwrap(),
                key["outcome"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        outcomes,
        [
            ("release-a", KEY_REFUSED_COMPROMISE),
            ("release-b", "satisfied")
        ]
    );
    let members = report["members"].as_array().unwrap();
    assert_eq!(members[0]["verified"], true);
    assert_eq!(members[0]["key_status"], "revoked");
    assert_eq!(members[0]["revocation_reason"], "key_compromise");
    let current = report["current_authorization"]["required_keys"]
        .as_array()
        .unwrap();
    let names: Vec<&str> = current
        .iter()
        .map(|key| key["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["release-b", "release-e"]);
    assert_eq!(current[1]["outcome"], "missing");
}

#[test]
fn the_inaccurate_manifest_is_wrong_about_the_release_it_describes() {
    let vectors = recorded();
    let listed = vectors["subjects"]["inaccurate"].as_str().unwrap();
    let actual = vectors["actual_version_asset"].as_str().unwrap();
    // The asset check (sha256sum --check) is separate from the seal check, and it fails.
    assert!(!listed.starts_with(&sha256(actual.as_bytes())));
    assert!(listed.starts_with(&sha256(CLAIMED_VERSION.as_bytes())));
}

#[test]
fn originals_are_kept_byte_for_byte_across_every_key_set_change() {
    let vectors = recorded();
    let sets = vectors["key_sets"].as_object().unwrap();
    let genesis: Value =
        serde_json::from_str(sets["genesis"]["keyset.json"].as_str().unwrap()).unwrap();
    for (name, files) in sets {
        let set: Value = serde_json::from_str(files["keyset.json"].as_str().unwrap()).unwrap();
        for (old, new) in genesis["keys"]
            .as_array()
            .unwrap()
            .iter()
            .zip(set["keys"].as_array().unwrap())
        {
            for field in [
                "name",
                "alg",
                "key_id",
                "pubkey_b64",
                "not_before",
                "introduced_by",
            ] {
                assert_eq!(old[field], new[field], "{name} {field}");
            }
        }
    }
    // A key set change adds files; the same statement in two copies is the same bytes.
    let rotated = sets["rotated"].as_object().unwrap();
    let superseded = sets["superseded"].as_object().unwrap();
    for (path, text) in rotated {
        if path.starts_with("transitions/0001-add-release-c") {
            assert_eq!(superseded[path], *text, "{path}");
        }
    }
    // Every seal over v1 verifies under every copy that still lists its key with any status.
    for seal in ["v1.release-a", "v1.release-b"] {
        let file: Value = serde_json::from_str(vectors["seals"][seal].as_str().unwrap()).unwrap();
        assert_eq!(file["sealed_at"], V1_SEALED);
    }
}

#[test]
fn release_and_archive_test_keys_are_separate() {
    let vectors = recorded();
    let release: Vec<&str> = vectors["keys"]
        .as_object()
        .unwrap()
        .values()
        .map(|key| key["key_id"].as_str().unwrap())
        .collect();
    for archive in [RENEWAL_VECTORS, SET_VECTORS, FIXTURE_SEAL] {
        for key_id in &release {
            assert!(!archive.contains(key_id));
        }
    }
    // A release key's manifest seal is not an archive seal, and the reverse.
    let scratch = tempfile::tempdir().unwrap();
    let bundle = scratch.path().join("bundle.json");
    fs::write(&bundle, FIXTURE_BUNDLE.replace("\r\n", "\n")).unwrap();
    let release_seal = scratch.path().join("release.seal.json");
    fs::write(
        &release_seal,
        vectors["seals"]["v1.release-a"].as_str().unwrap(),
    )
    .unwrap();
    let output = cli(&["verify-seal", text(&bundle), text(&release_seal)]);
    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
}

// ---------------------------------------------------------------------------
// Archive scenarios: the existing verifier already distinguishes these
// ---------------------------------------------------------------------------

fn archive_policy(scratch: &Path, policy: &Value) -> PathBuf {
    let path = scratch.join("policy.json");
    fs::write(&path, pretty(policy)).unwrap();
    path
}

fn json_report(output: &Output) -> Value {
    serde_json::from_slice(&output.stdout)
        .unwrap_or_else(|_| panic!("{}", String::from_utf8_lossy(&output.stderr)))
}

/// The recorded trust roots: test-only log, witness, and Roughtime keys.
fn trusted_policy() -> Value {
    let renewal: Value = serde_json::from_str(RENEWAL_VECTORS).unwrap();
    renewal["chain_cases"]
        .as_array()
        .unwrap()
        .iter()
        .find(|case| case["id"] == "ed25519-renewal-with-tlog-anchor-no-weak-algorithms")
        .unwrap()["policy"]
        .clone()
}

fn anchored_seal() -> String {
    let renewal: Value = serde_json::from_str(RENEWAL_VECTORS).unwrap();
    renewal["anchor_cases"]
        .as_array()
        .unwrap()
        .iter()
        .find(|case| case["id"] == "tlog-anchor-verified")
        .unwrap()["seal"]
        .as_str()
        .unwrap()
        .to_owned()
}

fn archive_seal_report(seal: &str, policy: &Value) -> (Value, bool) {
    let scratch = tempfile::tempdir().unwrap();
    let bundle = scratch.path().join("bundle.json");
    fs::write(&bundle, FIXTURE_BUNDLE.replace("\r\n", "\n")).unwrap();
    let seal_path = scratch.path().join("seal.json");
    fs::write(&seal_path, seal).unwrap();
    let policy = archive_policy(scratch.path(), policy);
    let output = cli(&[
        "verify-seal",
        text(&bundle),
        text(&seal_path),
        text(&policy),
    ]);
    (json_report(&output), output.status.success())
}

#[test]
fn archive_seal_valid_but_unanchored() {
    let (report, success) = archive_seal_report(FIXTURE_SEAL, &trusted_policy());
    assert!(success);
    assert_eq!(report["cryptographic_verification"], "verified");
    assert_eq!(report["time_anchor_verification"], "not_present");
    assert_eq!(report["time_anchor_cryptographically_verified"], false);
    assert_eq!(
        report["source_authenticity"],
        "key_possession_verified_only"
    );
}

#[test]
fn archive_seal_with_a_trusted_anchor() {
    let (report, success) = archive_seal_report(&anchored_seal(), &trusted_policy());
    assert!(success);
    assert_eq!(report["cryptographic_verification"], "verified");
    assert_eq!(report["time_anchor_verification"], "verified");
    assert_eq!(report["time_anchor_cryptographically_verified"], true);
    assert_eq!(
        report["time_anchor_attestations"][0]["existed_no_later_than"],
        "2027-01-01T00:00:00Z"
    );
}

#[test]
fn archive_anchor_from_an_authority_the_verifier_did_not_supply_is_not_trusted() {
    let mut policy = trusted_policy();
    policy["time_anchor_trust"] = json!({"checkpoint_vkeys": [], "roughtime_servers": []});
    let (report, success) = archive_seal_report(&anchored_seal(), &policy);
    assert!(success);
    assert_eq!(report["time_anchor_verification"], "authority_untrusted");
    assert_eq!(report["time_anchor_cryptographically_verified"], false);
}

#[test]
fn archive_seal_set_with_a_required_signer_missing() {
    let sets: Value = serde_json::from_str(SET_VECTORS).unwrap();
    let case = sets["cases"]
        .as_array()
        .unwrap()
        .iter()
        .find(|case| case["id"] == "ed25519-pair-one-missing")
        .unwrap();
    let scratch = tempfile::tempdir().unwrap();
    let bundle = scratch.path().join("bundle.json");
    fs::write(&bundle, FIXTURE_BUNDLE.replace("\r\n", "\n")).unwrap();
    let policy = archive_policy(scratch.path(), &case["policy"]);
    let mut args = vec![
        "verify-seal-set".to_owned(),
        text(&bundle).to_owned(),
        text(&policy).to_owned(),
    ];
    for (index, member) in case["members"].as_array().unwrap().iter().enumerate() {
        args.push("--member".into());
        for (link, file) in member.as_array().unwrap().iter().enumerate() {
            let path = scratch.path().join(format!("member-{index}-{link}.json"));
            fs::write(&path, file.as_str().unwrap()).unwrap();
            args.push(text(&path).to_owned());
        }
    }
    let refs: Vec<&str> = args.iter().map(String::as_str).collect();
    let output = cli(&refs);
    assert!(!output.status.success());
    let report = json_report(&output);
    assert_eq!(report["policy_satisfied"], false);
    assert_eq!(report["failures"], json!(["seal_set_incomplete"]));
}

/// A renewal re-signs the earlier link's exact bytes under a newer algorithm with a time
/// anchor: RFC 4998 timestamp renewal. Every link still rests on SHA-256, so a weak hash would
/// need a hash-tree renewal, which is not built. The original seal file is unchanged.
#[test]
fn archive_timestamp_renewal_keeps_the_original_and_protects_it() {
    let renewal: Value = serde_json::from_str(RENEWAL_VECTORS).unwrap();
    let id = if PQ_SEAL_ENABLED {
        "acceptance-ed25519-seal-renewed-before-ed25519-became-weak"
    } else {
        "ed25519-weak-and-ed25519-anchor-cannot-rescue"
    };
    let case = renewal["chain_cases"]
        .as_array()
        .unwrap()
        .iter()
        .find(|case| case["id"] == id)
        .unwrap();
    let files = case["files"].as_array().unwrap();
    let scratch = tempfile::tempdir().unwrap();
    let bundle = scratch.path().join("bundle.json");
    fs::write(&bundle, FIXTURE_BUNDLE.replace("\r\n", "\n")).unwrap();
    let policy = archive_policy(scratch.path(), &case["policy"]);
    let mut args = vec![
        "verify-seal-chain".to_owned(),
        text(&bundle).to_owned(),
        text(&policy).to_owned(),
    ];
    for (index, file) in files.iter().enumerate() {
        let path = scratch.path().join(format!("link-{index}.json"));
        fs::write(&path, file.as_str().unwrap()).unwrap();
        args.push(text(&path).to_owned());
    }
    let refs: Vec<&str> = args.iter().map(String::as_str).collect();
    let output = cli(&refs);
    let report = json_report(&output);
    let original = files[0].as_str().unwrap();
    assert_eq!(
        report["links"][0]["file_sha256"],
        sha256(original.as_bytes())
    );
    assert_eq!(
        report["links"][1]["prior_seal_sha256"],
        sha256(original.as_bytes())
    );
    if PQ_SEAL_ENABLED {
        assert!(output.status.success());
        assert_eq!(report["links"][0]["policy_status"], "protected_by_renewal");
        assert_eq!(report["links"][1]["time_anchor_verification"], "verified");
    } else {
        assert!(!output.status.success());
        assert_eq!(
            report["links"][0]["policy_failure"],
            "time_anchor_algorithm_weak"
        );
    }
}

// ---------------------------------------------------------------------------
// Library failure paths
// ---------------------------------------------------------------------------

fn decide(
    vectors: &Value,
    key_set: &str,
    members: &[&str],
    previous: Option<&str>,
    now: i64,
    trusted_time: Option<i64>,
) -> Result<agentciv_archive::ReleaseTrustReport, FileSealError> {
    let files = vectors["key_sets"][key_set].clone();
    let load = move |path: &str| files[path].as_str().map(str::to_owned);
    let keyset = vectors["key_sets"][key_set]["keyset.json"]
        .as_str()
        .unwrap();
    let seals: Vec<&str> = members
        .iter()
        .map(|member| vectors["seals"][*member].as_str().unwrap())
        .collect();
    decide_release_trust(
        vectors["subjects"]["v1"].as_str().unwrap().as_bytes(),
        &seals,
        &FileSealExpectation {
            purpose: FileSealPurpose::ReleaseManifest,
            subject_name: SUBJECT_NAME,
        },
        &ReleaseTrustInputs {
            keyset,
            load: &load,
            previous_keyset: previous,
            now,
            trusted_time,
            keys_valid_until: None,
        },
        &DefaultSealVerifier,
    )
}

fn seconds(text: &str) -> i64 {
    agentciv_archive::issue::canonical_utc(text).unwrap()
}

#[test]
fn unusable_trust_inputs_are_errors_not_decisions() {
    let vectors = recorded();
    let now = seconds(NOW);
    let error = |result: Result<_, FileSealError>| result.unwrap_err().code();
    assert_eq!(
        error(decide(&vectors, "genesis", &[], None, now, Some(now + 1))),
        "invalid_trust_time"
    );
    assert_eq!(
        error(decide(&vectors, "genesis", &[], Some("{}"), now, None)),
        "invalid_release_key_set"
    );
    // An earlier copy with no key is a first contact, not a succession.
    let empty =
        json!({"keyset_version": RELEASE_KEYS_VERSION, "state": "no_release_key", "keys": []})
            .to_string();
    assert_eq!(
        error(decide(
            &vectors,
            "genesis",
            &[],
            Some(empty.as_str()),
            now,
            None
        )),
        "release_key_set_not_a_successor"
    );
    // A copy that reverses a status change is not a successor.
    let rotated = vectors["key_sets"]["rotated"]["keyset.json"]
        .as_str()
        .unwrap();
    assert_eq!(
        error(decide(&vectors, "genesis", &[], Some(rotated), now, None)),
        "release_key_set_not_a_successor"
    );
    // A copy whose statement seals are missing is unverified.
    let mut broken = vectors.clone();
    let files = broken["key_sets"]["rotated"].as_object_mut().unwrap();
    files.retain(|path, _| !path.ends_with(".seal.json"));
    assert_eq!(
        error(decide(&broken, "rotated", &[], None, now, None)),
        "release_key_set_unverified"
    );
    let too_many = ["v1.release-a"; 17];
    assert_eq!(
        error(decide(&vectors, "genesis", &too_many, None, now, None)),
        "seal_set_member_count"
    );
    assert_eq!(
        error(decide(&vectors, "genesis", &[], None, i64::MAX, None)),
        "invalid_trust_time"
    );
}

#[test]
fn edge_decisions() {
    let vectors = recorded();
    let now = seconds(NOW);
    // A key set with no key at all decides nothing, even with seals.
    let mut empty = vectors.clone();
    empty["key_sets"]["genesis"]["keyset.json"] = json!(
        json!({"keyset_version": RELEASE_KEYS_VERSION, "state": "no_release_key", "keys": []})
            .to_string()
    );
    let report = decide(&empty, "genesis", &["v1.release-a"], None, now, None).unwrap();
    assert_eq!(report.result, TrustResult::NoTrustedKey);
    assert_eq!(report.current_authorization.status, "no_active_key");
    // An archive seal offered as a member cannot be read as a file seal.
    let mut foreign = vectors.clone();
    foreign["seals"]["archive"] = json!(FIXTURE_SEAL);
    let report = decide(
        &foreign,
        "genesis",
        &["archive", "v1.release-b"],
        None,
        now,
        None,
    )
    .unwrap();
    assert_eq!(report.result, TrustResult::SealInvalid);
    assert_eq!(
        report.members[0].error.as_deref(),
        Some("invalid_file_seal_schema")
    );
    // A trusted time before the seals were claimed: they cannot have existed by then.
    let report = decide(
        &vectors,
        "genesis",
        &["v1.release-a", "v1.release-b"],
        None,
        now,
        Some(seconds(GENESIS)),
    )
    .unwrap();
    assert_eq!(report.result, TrustResult::ValidUnanchored);
    assert_eq!(
        report.historical_verification.status,
        NOT_VERIFIED_AT_TRUSTED_TIME
    );
    // A trusted time before any key was in force: nothing was required, nothing verified.
    let report = decide(
        &vectors,
        "genesis",
        &["v1.release-a"],
        None,
        now,
        Some(seconds("2026-01-01T00:00:00Z")),
    )
    .unwrap();
    assert!(report.historical_verification.required_keys.is_empty());
    assert_eq!(
        report.historical_verification.status,
        NOT_VERIFIED_AT_TRUSTED_TIME
    );
    // A seal from a key the copy does not list is ignored, not fatal.
    let report = decide(
        &vectors,
        "genesis",
        &["v2.release-c", "v1.release-a", "v1.release-b"],
        None,
        now,
        None,
    )
    .unwrap();
    assert_eq!(report.result, TrustResult::ValidUnanchored);
    assert_eq!(report.members[0].key_name, None);
    // Every key retired or revoked: nothing is active.
    let mut retired = vectors.clone();
    let mut set: Value = serde_json::from_str(
        vectors["key_sets"]["rotated"]["keyset.json"]
            .as_str()
            .unwrap(),
    )
    .unwrap();
    for key in set["keys"].as_array_mut().unwrap() {
        key["status"] = json!("retired");
        key["status_changed_at"] = json!(CHANGE);
    }
    retired["key_sets"]["rotated"]["keyset.json"] = json!(pretty(&set));
    let report = decide(
        &retired,
        "rotated",
        &["v1.release-a", "v1.release-b"],
        None,
        now,
        Some(seconds(TRUSTED)),
    )
    .unwrap();
    assert_eq!(report.result, TrustResult::PlannedRetirement);
    assert_eq!(report.current_authorization.status, "no_active_key");
    assert_eq!(
        report.historical_verification.status,
        VERIFIED_AT_TRUSTED_TIME
    );
}

#[test]
fn a_revocation_without_a_statement_is_treated_as_suspected_compromise() {
    let vectors = recorded();
    let mut altered = vectors.clone();
    let mut set: Value = serde_json::from_str(
        vectors["key_sets"]["superseded"]["keyset.json"]
            .as_str()
            .unwrap(),
    )
    .unwrap();
    set["keys"][0].as_object_mut().unwrap().remove("revocation");
    altered["key_sets"]["superseded"]["keyset.json"] = json!(pretty(&set));
    let report = decide(
        &altered,
        "superseded",
        &["v1.release-a", "v1.release-b"],
        None,
        seconds(NOW),
        Some(seconds(TRUSTED)),
    )
    .unwrap();
    assert_eq!(report.result, TrustResult::SuspectedCompromise);
    assert_eq!(
        report.historical_verification.status,
        NOT_VERIFIED_AT_TRUSTED_TIME
    );
}

#[test]
fn unsigned_or_unauthorized_status_changes_are_refused_by_succession() {
    let vectors = recorded();
    let now = seconds(NOW);
    let genesis = vectors["key_sets"]["genesis"]["keyset.json"]
        .as_str()
        .unwrap();
    let rotated = vectors["key_sets"]["rotated"]["keyset.json"]
        .as_str()
        .unwrap();
    let error = |result: Result<_, FileSealError>| result.unwrap_err().code();

    // 1. Unsigned active -> retired is refused by succession.
    assert_eq!(
        error(decide(
            &vectors,
            "rotated-unsigned",
            &["v2.release-b", "v2.release-c"],
            Some(genesis),
            now,
            None,
        )),
        "release_key_set_not_a_successor"
    );

    // 2. Active -> retired sealed only by the sibling key is refused as unverified.
    let mut sibling_retire = vectors.clone();
    let release_a_id = vectors["keys"]["release-a"]["key_id"].as_str().unwrap();
    let self_retire_seal = format!("transitions/0002-retire-release-a.{release_a_id}.seal.json");
    sibling_retire["key_sets"]["rotated"]
        .as_object_mut()
        .unwrap()
        .remove(&self_retire_seal);
    assert_eq!(
        error(decide(
            &sibling_retire,
            "rotated",
            &["v2.release-b", "v2.release-c"],
            Some(genesis),
            now,
            None,
        )),
        "release_key_set_unverified"
    );

    // 3. Unsigned active -> revoked (revocation field removed) is refused by succession.
    let mut unsigned_revoke = vectors.clone();
    let mut set: Value = serde_json::from_str(
        vectors["key_sets"]["superseded"]["keyset.json"]
            .as_str()
            .unwrap(),
    )
    .unwrap();
    set["keys"][0].as_object_mut().unwrap().remove("revocation");
    unsigned_revoke["key_sets"]["superseded"]["keyset.json"] = json!(pretty(&set));
    assert_eq!(
        error(decide(
            &unsigned_revoke,
            "superseded",
            &["v2.release-b", "v2.release-c"],
            Some(genesis),
            now,
            None,
        )),
        "release_key_set_not_a_successor"
    );

    // 4. Sibling-only active -> revoked is refused by succession.
    assert_eq!(
        error(decide(
            &vectors,
            "compromised-sibling-only",
            &["v2.release-b", "v2.release-e"],
            Some(genesis),
            now,
            None,
        )),
        "release_key_set_not_a_successor"
    );

    // 5. Backdating status_changed_at on a retired key breaks the signed retirement binding.
    let mut backdated = vectors.clone();
    let mut set: Value = serde_json::from_str(rotated).unwrap();
    set["keys"][0]["status_changed_at"] = json!(GENESIS);
    backdated["key_sets"]["rotated"]["keyset.json"] = json!(pretty(&set));
    assert_eq!(
        error(decide(
            &backdated,
            "rotated",
            &["v2.release-b", "v2.release-c"],
            Some(genesis),
            now,
            None,
        )),
        "release_key_set_unverified"
    );

    // 6. retired -> revoked succeeds when revocation is self-sealed and prior retirement is kept,
    //    and fails if the prior retirement is dropped or if revocation lacks the key's own seal.
    let mut retired_then_revoked = vectors.clone();
    let compromised_files = vectors["key_sets"]["compromised"].as_object().unwrap();
    let rotated_files = retired_then_revoked["key_sets"]["rotated"]
        .as_object_mut()
        .unwrap();
    for (path, text) in compromised_files {
        if path.starts_with("revocations/") {
            rotated_files.insert(path.clone(), text.clone());
        }
    }
    let mut set: Value = serde_json::from_str(rotated).unwrap();
    set["keys"][0]["status"] = json!("revoked");
    set["keys"][0]["status_changed_at"] = json!("2027-05-15T00:00:00Z");
    set["keys"][0]["revocation"] = json!("revocations/0001-revoke-release-a.json");
    rotated_files.insert("keyset.json".to_owned(), json!(pretty(&set)));
    let report = decide(
        &retired_then_revoked,
        "rotated",
        &["v1.release-a", "v1.release-b"],
        Some(rotated),
        now,
        Some(seconds(TRUSTED)),
    )
    .unwrap();
    assert_eq!(report.trust_inputs.succession, SUCCESSION_VERIFIED);
    assert_eq!(report.result, TrustResult::SuspectedCompromise);

    // Dropping the prior retirement path on retired -> revoked is refused.
    let mut dropped_retirement = retired_then_revoked.clone();
    let mut set: Value = serde_json::from_str(
        retired_then_revoked["key_sets"]["rotated"]["keyset.json"]
            .as_str()
            .unwrap(),
    )
    .unwrap();
    set["keys"][0].as_object_mut().unwrap().remove("retirement");
    dropped_retirement["key_sets"]["rotated"]["keyset.json"] = json!(pretty(&set));
    assert_eq!(
        error(decide(
            &dropped_retirement,
            "rotated",
            &["v1.release-a", "v1.release-b"],
            Some(rotated),
            now,
            None,
        )),
        "release_key_set_not_a_successor"
    );

    // Sibling-only revocation on retired -> revoked is refused.
    let mut sibling_retired_revoke = retired_then_revoked.clone();
    let self_revoke_seal = format!("revocations/0001-revoke-release-a.{release_a_id}.seal.json");
    sibling_retired_revoke["key_sets"]["rotated"]
        .as_object_mut()
        .unwrap()
        .remove(&self_revoke_seal);
    assert_eq!(
        error(decide(
            &sibling_retired_revoke,
            "rotated",
            &["v1.release-a", "v1.release-b"],
            Some(rotated),
            now,
            None,
        )),
        "release_key_set_not_a_successor"
    );

    // 7. A newly added key that is already retired or revoked without a signed statement is refused.
    let mut skipped_snapshot = vectors.clone();
    let mut set: Value = serde_json::from_str(rotated).unwrap();
    set["keys"][2]["status"] = json!("retired");
    set["keys"][2]["status_changed_at"] = json!(CHANGE);
    skipped_snapshot["key_sets"]["rotated"]["keyset.json"] = json!(pretty(&set));
    assert_eq!(
        error(decide(
            &skipped_snapshot,
            "rotated",
            &["v2.release-b"],
            Some(genesis),
            now,
            None,
        )),
        "release_key_set_not_a_successor"
    );

    // 8. Two-step collusion attack: one compromised key (release-b) adds attacker key (release-e),
    //    then both release-b and release-e cosign a revocation of honest release-a.
    //    Step 1 still requires release-a, and Step 2 is refused because release-a never signed.
    let keys = recorded_keys();
    let builder = Builder {
        keys: &keys,
        randomness: MlDsaRandomness::ZeroForTestVectors,
    };
    let mut step1_tree = Tree::new();
    let mut step1_keys = vec![
        builder.entry("release-a", "genesis", GENESIS),
        builder.entry("release-b", "genesis", GENESIS),
    ];
    let added = builder.add(
        &mut step1_tree,
        "release-e",
        "transitions/0001-add-release-e.json",
        &["release-e", "release-b"],
    );
    step1_keys.push(added);
    let step1_tree = Builder::finish(step1_tree, step1_keys.clone());
    let step1_keyset = step1_tree["keyset.json"].clone();

    let mut step2_tree = step1_tree;
    let revocation = builder.revoke(
        &mut step2_tree,
        "release-a",
        "key_compromise",
        &["release-b", "release-e"],
        CHANGE,
    );
    let mut step2_keys = step1_keys;
    step2_keys[0]["status"] = json!("revoked");
    step2_keys[0]["status_changed_at"] = json!(CHANGE);
    step2_keys[0]["revocation"] = json!(revocation);
    let step2_tree = Builder::finish(step2_tree, step2_keys);
    let step2_keyset = step2_tree["keyset.json"].clone();
    let load_step2 = move |path: &str| step2_tree.get(path).cloned();
    assert_eq!(
        error(decide_release_trust(
            vectors["subjects"]["v2"].as_str().unwrap().as_bytes(),
            &[
                vectors["seals"]["v2.release-b"].as_str().unwrap(),
                vectors["seals"]["v2.release-e"].as_str().unwrap(),
            ],
            &FileSealExpectation {
                purpose: FileSealPurpose::ReleaseManifest,
                subject_name: SUBJECT_NAME,
            },
            &ReleaseTrustInputs {
                keyset: &step2_keyset,
                load: &load_step2,
                previous_keyset: Some(&step1_keyset),
                now,
                trusted_time: None,
                keys_valid_until: None,
            },
            &DefaultSealVerifier,
        )),
        "release_key_set_not_a_successor"
    );
}

#[test]
fn decision_cli_usage_and_input_errors() {
    let vectors = recorded();
    let scratch = tempfile::tempdir().unwrap();
    let keys = scratch.path().join("keys");
    materialize(&keys, vectors["key_sets"]["genesis"].as_object().unwrap());
    let subject = scratch.path().join(SUBJECT_NAME);
    fs::write(&subject, vectors["subjects"]["v1"].as_str().unwrap()).unwrap();
    let base = [
        "decide-release-trust",
        text(&subject),
        "--key-dir",
        text(&keys),
    ];
    let run = |extra: &[&str]| {
        let mut args = base.to_vec();
        args.extend_from_slice(extra);
        cli(&args)
    };
    let fails_with = |output: Output, code: &str| {
        assert!(!output.status.success());
        assert!(output.stdout.is_empty());
        assert_eq!(String::from_utf8_lossy(&output.stderr).trim_end(), code);
    };
    fails_with(run(&["--now", "yesterday"]), "invalid_trust_time");
    fails_with(
        run(&["--trusted-time", "2027-02-02T00:00:00+00:00"]),
        "invalid_trust_time",
    );
    fails_with(
        run(&["--previous-keys", text(&scratch.path().join("absent.json"))]),
        "input_unreadable",
    );
    let usage = |output: Output| {
        assert!(!output.status.success());
        assert!(String::from_utf8_lossy(&output.stderr).starts_with("usage: agentciv-archive"));
    };
    usage(cli(&["decide-release-trust", text(&subject)]));
    usage(run(&["--now", NOW, "--now", NOW]));
    usage(run(&["--unknown", "x"]));
    usage(cli(&["decide-release-trust", "--key-dir", text(&keys)]));
    let many: Vec<String> = (0..17)
        .flat_map(|_| ["--member".to_owned(), text(&subject).to_owned()])
        .collect();
    let mut args: Vec<&str> = base.to_vec();
    args.extend(many.iter().map(String::as_str));
    fails_with(cli(&args), "seal_set_member_count");
    // Without --now the system clock is the decision time; an unsigned file is still unsigned.
    let output = run(&[]);
    assert!(!output.status.success());
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["result"], "unsigned");
}

#[test]
fn backdated_status_changed_at_is_refused_in_key_set_and_succession() {
    use agentciv_archive::{parse_release_key_set, verify_release_key_set};

    let keys = recorded_keys();
    let builder = Builder {
        keys: &keys,
        randomness: MlDsaRandomness::ZeroForTestVectors,
    };
    let sets = builder.key_sets();
    let now = agentciv_archive::timestamp::parse_utc_seconds(NOW).unwrap();
    let trusted = agentciv_archive::timestamp::parse_utc_seconds(TRUSTED).unwrap();
    let subject = subjects()["v1"].clone();
    let seals_map = builder.seals();

    // 1. status_changed_at earlier than not_before is structurally invalid.
    let mut pre_birth: Value = serde_json::from_str(&sets["compromised"]["keyset.json"]).unwrap();
    pre_birth["keys"][0]["status_changed_at"] = json!("2026-12-31T00:00:00Z");
    assert_eq!(
        parse_release_key_set(&pretty(&pre_birth)),
        Err(FileSealError::InvalidReleaseKeySet)
    );

    // 2. Backdating status_changed_at on a key_compromise revocation before created_at (CHANGE)
    //    cannot hide the compromised key from historical verification at TRUSTED.
    let mut backdated_comp = sets["compromised"].clone();
    let mut ks: Value = serde_json::from_str(&backdated_comp["keyset.json"]).unwrap();
    ks["keys"][0]["status_changed_at"] = json!(GENESIS);
    backdated_comp.insert("keyset.json".to_owned(), pretty(&ks));
    let load_comp = |path: &str| backdated_comp.get(path).cloned();
    let ks_report = verify_release_key_set(
        &backdated_comp["keyset.json"],
        &load_comp,
        &DefaultSealVerifier,
    )
    .expect("parses");
    assert!(!ks_report.valid);
    assert_eq!(
        ks_report.keys[0].error.as_deref(),
        Some("revocation_statement_mismatch")
    );
    assert_eq!(
        decide_release_trust(
            subject.as_bytes(),
            &[&seals_map["v1.release-a"], &seals_map["v1.release-b"]],
            &FileSealExpectation {
                purpose: FileSealPurpose::ReleaseManifest,
                subject_name: SUBJECT_NAME,
            },
            &ReleaseTrustInputs {
                keyset: &backdated_comp["keyset.json"],
                load: &load_comp,
                previous_keyset: None,
                now,
                trusted_time: Some(trusted),
                keys_valid_until: None,
            },
            &DefaultSealVerifier,
        )
        .unwrap_err()
        .code(),
        "release_key_set_unverified"
    );

    // 3. Backdating status_changed_at on a superseded revocation before created_at is also refused.
    let mut backdated_sup = sets["superseded"].clone();
    let mut ks_sup: Value = serde_json::from_str(&backdated_sup["keyset.json"]).unwrap();
    ks_sup["keys"][0]["status_changed_at"] = json!(GENESIS);
    backdated_sup.insert("keyset.json".to_owned(), pretty(&ks_sup));
    let load_sup = |path: &str| backdated_sup.get(path).cloned();
    let sup_report = verify_release_key_set(
        &backdated_sup["keyset.json"],
        &load_sup,
        &DefaultSealVerifier,
    )
    .expect("parses");
    assert!(!sup_report.valid);
    assert_eq!(
        sup_report.keys[0].error.as_deref(),
        Some("revocation_statement_mismatch")
    );

    // 4. Moving status_changed_at backwards across Retired -> Revoked succession fails succession.
    let prev_keyset = sets["rotated"]["keyset.json"].clone();
    let mut moved_back = sets["rotated"].clone();
    let rev_path = builder.revoke(
        &mut moved_back,
        "release-a",
        "key_loss",
        &["release-a", "release-b"],
        GENESIS,
    );
    let mut ks_moved: Value = serde_json::from_str(&moved_back["keyset.json"]).unwrap();
    ks_moved["keys"][0]["status"] = json!("revoked");
    ks_moved["keys"][0]["status_changed_at"] = json!(V1_SEALED); // earlier than rotated's CHANGE!
    ks_moved["keys"][0]["revocation"] = json!(rev_path);
    moved_back.insert("keyset.json".to_owned(), pretty(&ks_moved));
    let load_moved = |path: &str| moved_back.get(path).cloned();
    assert_eq!(
        decide_release_trust(
            subject.as_bytes(),
            &[&seals_map["v1.release-a"], &seals_map["v1.release-b"]],
            &FileSealExpectation {
                purpose: FileSealPurpose::ReleaseManifest,
                subject_name: SUBJECT_NAME,
            },
            &ReleaseTrustInputs {
                keyset: &moved_back["keyset.json"],
                load: &load_moved,
                previous_keyset: Some(&prev_keyset),
                now,
                trusted_time: Some(trusted),
                keys_valid_until: None,
            },
            &DefaultSealVerifier,
        )
        .unwrap_err()
        .code(),
        "release_key_set_not_a_successor"
    );
}
