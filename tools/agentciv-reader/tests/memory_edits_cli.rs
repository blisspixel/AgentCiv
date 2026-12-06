use agentciv_archive::issue::{MlDsaRandomness, SealKey};
use agentciv_archive::seal::{SealAlgorithm, encode_base64};
use agentciv_reader::checkpoint::{encode_sha256_hex, leaf_hash, root_hash, sha256_bytes};
use agentciv_reader::memory_edits::{
    Action, CASE_FORMAT, EditRecord, REPORT_FORMAT, ReasonClass, WITNESS_FORMAT, edit_preimage,
};
use serde_json::{Value, json};
use std::fs;
use std::process::{Command, Output};
use tempfile::TempDir;

const STORE: &str = "memory:synthetic-cli";
const TIME: &str = "2026-12-06T00:00:00Z";

fn invoke(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_agentciv-reader"))
        .args(args)
        .output()
        .unwrap()
}

fn leaf(n: u64) -> [u8; 32] {
    let content = sha256_bytes(format!("synthetic memory entry {n}").as_bytes());
    leaf_hash(&format!("memory:synthetic-{n}"), n, TIME, &content)
}

fn snapshot(leaves: &[[u8; 32]]) -> Value {
    json!({"root_sha256": encode_sha256_hex(&root_hash(leaves)),
           "leaves": leaves.iter().map(encode_sha256_hex).collect::<Vec<_>>()})
}

/// A three-entry store whose middle entry was amended, with one signed record for it.
struct Fixture {
    directory: TempDir,
    earlier: Vec<[u8; 32]>,
    later: Vec<[u8; 32]>,
    record: Value,
    key: SealKey,
}

impl Fixture {
    fn new() -> Self {
        let secret = sha256_bytes(b"agentciv-reader memory edit cli test key");
        let key = SealKey::from_private_key(SealAlgorithm::Ed25519, &secret, TIME).unwrap();
        let earlier = vec![leaf(1), leaf(2), leaf(3)];
        let later = vec![leaf(1), leaf(20), leaf(3)];
        let mut record = EditRecord {
            store: STORE.to_owned(),
            seq: 1,
            prev_root: root_hash(&earlier),
            action: Action::Amend,
            position: 1,
            before: Some(earlier[1]),
            after: Some(later[1]),
            reason_class: ReasonClass::Privacy,
            actor: format!("operator:{}", key.key_id()),
            time: TIME.to_owned(),
            signature: Vec::new(),
        };
        record.signature = key
            .sign(&edit_preimage(&record), MlDsaRandomness::Hedged)
            .unwrap();
        let record = json!({
            "type": "memory.edit", "store": STORE, "seq": 1,
            "prev_root_sha256": encode_sha256_hex(&record.prev_root), "action": "amend",
            "position": 1, "before_leaf_sha256": encode_sha256_hex(&earlier[1]),
            "after_leaf_sha256": encode_sha256_hex(&later[1]), "reason_class": "privacy",
            "actor": record.actor, "time": TIME, "sig_b64": encode_base64(&record.signature)
        });
        Self {
            directory: TempDir::new().unwrap(),
            earlier,
            later,
            record,
            key,
        }
    }

    fn write(&self, name: &str, value: &Value) -> String {
        let path = self.directory.path().join(name);
        fs::write(&path, value.to_string()).unwrap();
        path.to_str().unwrap().to_owned()
    }

    fn case(&self, records: &[Value]) -> String {
        self.write(
            "case.json",
            &json!({"format": CASE_FORMAT, "store": STORE, "earlier": snapshot(&self.earlier),
                "later": snapshot(&self.later), "records": records}),
        )
    }

    fn witness(&self, earlier: &[[u8; 32]]) -> String {
        self.write(
            "witness.json",
            &json!({"format": WITNESS_FORMAT, "store": STORE, "tree_size": earlier.len(),
                "root_sha256": encode_sha256_hex(&root_hash(earlier)),
                "trusted_keys": [{"alg": "ed25519", "key_id": self.key.key_id(),
                    "public_key_b64": encode_base64(self.key.pubkey())}]}),
        )
    }
}

fn report(output: &Output) -> Value {
    assert!(output.status.success(), "{:?}", output.stderr);
    assert!(output.stderr.is_empty());
    serde_json::from_slice(&output.stdout).unwrap()
}

fn failed(output: &Output, code: &str) {
    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
    assert_eq!(
        serde_json::from_slice::<Value>(&output.stderr).unwrap(),
        json!({"outcome":"failed","code":code})
    );
}

#[test]
fn a_signed_edit_is_disclosed_and_the_same_change_without_its_record_is_flagged() {
    let fixture = Fixture::new();
    let witness = fixture.witness(&fixture.earlier);

    let disclosed = report(&invoke(&[
        "check-memory-edits",
        &fixture.case(std::slice::from_ref(&fixture.record)),
        &witness,
    ]));
    assert_eq!(
        disclosed,
        json!({
            "format": REPORT_FORMAT, "outcome": "disclosed", "scope": "memory_edits",
            "witness": "matched", "signatures": "ed25519_verify_strict",
            "earlier_tree_size": 3, "later_tree_size": 3,
            "accepted_records": [0], "refused_records": [], "undisclosed": []
        })
    );

    let silent = report(&invoke(&[
        "check-memory-edits",
        &fixture.case(&[]),
        &witness,
    ]));
    assert_eq!(silent["outcome"], "undisclosed");
    assert_eq!(
        silent["undisclosed"],
        json!([{"kind": "changed", "replayed_position": 1, "later_position": 1}])
    );

    let mut forged = fixture.record.clone();
    forged["reason_class"] = json!("correction");
    let relabelled = report(&invoke(&[
        "check-memory-edits",
        &fixture.case(&[forged]),
        &witness,
    ]));
    assert_eq!(relabelled["outcome"], "undisclosed");
    assert_eq!(
        relabelled["refused_records"],
        json!([{"index": 0, "code": "bad_signature"}])
    );
}

#[test]
fn a_witness_that_does_not_match_and_unusable_inputs_fail_with_fixed_codes() {
    let fixture = Fixture::new();
    let case = fixture.case(std::slice::from_ref(&fixture.record));

    // The outside root is for a different earlier store than the one the case presents.
    let other = fixture.witness(&[leaf(1), leaf(2), leaf(4)]);
    failed(
        &invoke(&["check-memory-edits", &case, &other]),
        "memory_witness_mismatch",
    );

    let witness = fixture.witness(&fixture.earlier);
    let stated = fixture.write(
        "stated.json",
        &json!({"format": CASE_FORMAT, "store": STORE, "earlier": snapshot(&fixture.earlier),
            "later": {"root_sha256": encode_sha256_hex(&root_hash(&fixture.earlier)),
                "leaves": fixture.later.iter().map(encode_sha256_hex).collect::<Vec<_>>()},
            "records": []}),
    );
    failed(
        &invoke(&["check-memory-edits", &stated, &witness]),
        "memory_snapshot_root_mismatch",
    );

    let empty = fixture.write("empty.json", &json!({}));
    failed(
        &invoke(&["check-memory-edits", &empty, &witness]),
        "invalid_memory_edit_case",
    );
    failed(
        &invoke(&["check-memory-edits", &case, &empty]),
        "invalid_memory_witness",
    );
    let missing = fixture.directory.path().join("missing.json");
    failed(
        &invoke(&["check-memory-edits", &case, missing.to_str().unwrap()]),
        "input_unavailable",
    );

    let usage = invoke(&["check-memory-edits", &case]);
    assert_eq!(usage.status.code(), Some(2));
    assert!(
        String::from_utf8(usage.stderr)
            .unwrap()
            .contains("check-memory-edits CASE WITNESS")
    );
    let help = invoke(&["--help"]);
    assert!(
        String::from_utf8(help.stdout)
            .unwrap()
            .contains("agentciv-reader check-memory-edits CASE WITNESS")
    );
}
