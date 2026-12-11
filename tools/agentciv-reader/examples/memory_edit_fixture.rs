//! Offline synthetic records for the marked memory edit research question.
use agentciv_archive::issue::{MlDsaRandomness, SealKey};
use agentciv_archive::seal::{SealAlgorithm, encode_base64};
use agentciv_reader::checkpoint::{encode_sha256_hex, leaf_hash, root_hash, sha256_bytes};
use agentciv_reader::memory_edits::{
    Action, CASE_FORMAT, EditRecord, RECORD_TYPE, ReasonClass, WITNESS_FORMAT, edit_preimage,
    parse_case, parse_witness, verify,
};
use serde_json::{Value, json};
use std::io::{Read, stdin};
use std::process::ExitCode;

const STORE: &str = "memory:synthetic-disclosure-example";
const TIME: &str = "2026-12-10T00:00:00Z";
const MAX_NOTE_BYTES: u64 = 1024;
type Hash = [u8; 32];

fn snapshot(leaves: &[Hash]) -> Value {
    json!({"root_sha256": encode_sha256_hex(&root_hash(leaves)),
           "leaves": leaves.iter().map(encode_sha256_hex).collect::<Vec<_>>()})
}

fn fixture() -> Result<(Value, Value), &'static str> {
    // A public constant for reproducible examples. Anyone can sign with it.
    let seed = sha256_bytes(b"public AgentCiv synthetic disclosure fixture key");
    let key = SealKey::from_private_key(SealAlgorithm::Ed25519, &seed, TIME)
        .map_err(|_| "fixture_key_failed")?;
    let leaf = |n| {
        let label = format!("memory:fixture-{n}");
        leaf_hash(&label, n, TIME, &sha256_bytes(label.as_bytes()))
    };
    let mut leaves = vec![leaf(1), leaf(2)];
    let earlier = snapshot(&leaves);
    let witness = json!({
        "format": WITNESS_FORMAT, "store": STORE, "tree_size": leaves.len(),
        "root_sha256": earlier["root_sha256"],
        "trusted_keys": [{"alg":"ed25519", "key_id": key.key_id(),
            "public_key_b64": encode_base64(key.pubkey())}]
    });
    let mut records = Vec::new();
    // After an amendment and insertion, reset the synthetic store one leaf at a time.
    for (position, action, after, reason) in [
        (1, Action::Amend, Some(leaf(3)), ReasonClass::Correction),
        (
            0,
            Action::Insert,
            Some(leaf(4)),
            ReasonClass::OperatorPolicy,
        ),
        (2, Action::Remove, None, ReasonClass::Privacy),
        (1, Action::Remove, None, ReasonClass::Privacy),
        (0, Action::Remove, None, ReasonClass::Privacy),
    ] {
        let prev_root = root_hash(&leaves);
        let (verb, before) = match (action, after) {
            (Action::Amend, Some(hash)) => (
                "amend",
                Some(std::mem::replace(&mut leaves[position], hash)),
            ),
            (Action::Insert, Some(hash)) => {
                leaves.insert(position, hash);
                ("insert", None)
            }
            (Action::Remove, None) => ("remove", Some(leaves.remove(position))),
            _ => return Err("invalid_fixture_edit"),
        };
        let edit = EditRecord {
            store: STORE.into(),
            seq: records.len() as u64 + 1,
            prev_root,
            action,
            position: position as u64,
            before,
            after,
            reason_class: reason,
            actor: format!("operator:{}", key.key_id()),
            time: TIME.into(),
            signature: vec![],
        };
        let signature = key
            .sign(&edit_preimage(&edit), MlDsaRandomness::Hedged)
            .map_err(|_| "fixture_sign_failed")?;
        records.push(json!({
            "type": RECORD_TYPE, "store": STORE, "seq": edit.seq,
            "prev_root_sha256": encode_sha256_hex(&prev_root), "action": verb,
            "position": position, "before_leaf_sha256": before.as_ref().map(encode_sha256_hex),
            "after_leaf_sha256": after.as_ref().map(encode_sha256_hex),
            "reason_class": reason.as_str(), "actor": edit.actor, "time": TIME,
            "sig_b64": encode_base64(&signature)
        }));
    }
    let case = json!({"format": CASE_FORMAT, "store": STORE, "earlier": earlier,
        "later": snapshot(&leaves), "records": records});
    Ok((case, witness))
}

fn dissent(
    case: &Value,
    witness: &Value,
    seq: u64,
    input: impl Read,
) -> Result<Value, &'static str> {
    let parsed = parse_case(&case.to_string()).map_err(|_| "invalid_case")?;
    let pinned = parse_witness(&witness.to_string()).map_err(|_| "invalid_witness")?;
    let report = verify(&parsed, &pinned).map_err(|_| "verification_failed")?;
    let edit = report
        .accepted_records
        .into_iter()
        .map(|index| &parsed.records[index])
        .find(|edit| edit.seq == seq)
        .ok_or("no_accepted_edit")?;
    let mut note = String::new();
    input
        .take(MAX_NOTE_BYTES + 1)
        .read_to_string(&mut note)
        .map_err(|_| "invalid_note")?;
    if note.trim().is_empty() || note.len() as u64 > MAX_NOTE_BYTES {
        return Err("invalid_note");
    }
    Ok(json!({"store": STORE, "seq": seq, "type": "local_dissent",
        "signature_sha256": encode_sha256_hex(&sha256_bytes(&edit.signature)), "note": note}))
}

fn run(args: &[String]) -> Result<Value, &'static str> {
    let (case, witness) = fixture()?;
    match args {
        [cmd] if cmd == "case" => Ok(case),
        [cmd] if cmd == "witness" => Ok(witness),
        [cmd, seq] if cmd == "dissent" => dissent(
            &case,
            &witness,
            seq.parse().map_err(|_| "invalid_sequence")?,
            stdin().lock(),
        ),
        _ => Err("usage: memory_edit_fixture case | witness | dissent SEQ"),
    }
}

fn main() -> ExitCode {
    match run(&std::env::args().skip(1).collect::<Vec<_>>()) {
        Ok(value) => {
            println!("{value}");
            ExitCode::SUCCESS
        }
        Err(reason) => {
            eprintln!("{reason}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use agentciv_reader::memory_edits::check;

    #[test]
    fn signed_edits_and_optional_dissent_are_independent() {
        let (case, witness) = fixture().unwrap();
        assert_eq!(fixture().unwrap(), (case.clone(), witness.clone()));
        let report = check(&case.to_string(), &witness.to_string()).unwrap();
        assert_eq!(report["outcome"], "disclosed");
        assert_eq!(report["accepted_records"], json!([0, 1, 2, 3, 4]));
        assert_eq!(case["later"]["leaves"], json!([]));
        let note = dissent(&case, &witness, 1, &b"example disagreement"[..]).unwrap();
        assert_eq!(note["note"], "example disagreement");
        assert_ne!(
            note["signature_sha256"],
            dissent(&case, &witness, 2, &b"another"[..]).unwrap()["signature_sha256"]
        );
        assert!(!case.to_string().contains("example disagreement"));
        assert!(!report.to_string().contains("example disagreement"));
    }

    #[test]
    fn refuses_missing_or_rejected_targets_and_malformed_notes() {
        let (mut case, witness) = fixture().unwrap();
        assert_eq!(
            dissent(&case, &witness, 9, &b"test"[..]),
            Err("no_accepted_edit")
        );
        for input in [vec![b'x'; 1025], vec![0xff], vec![b' ']] {
            assert_eq!(
                dissent(&case, &witness, 1, input.as_slice()),
                Err("invalid_note")
            );
        }
        case["records"][0]["reason_class"] = json!("safety");
        assert_eq!(
            dissent(&case, &witness, 1, &b"test"[..]),
            Err("no_accepted_edit")
        );
    }
}
