use super::*;
use crate::checkpoint::{leaf_hash, sha256_bytes};
use agentciv_archive::issue::{MlDsaRandomness, SealKey};
use agentciv_archive::seal::encode_base64;
use serde_json::json;

const STORE: &str = "memory:synthetic-agent";
const TIME: &str = "2026-12-06T00:00:00Z";

fn key(label: &str) -> SealKey {
    let secret = sha256_bytes(format!("agentciv-reader memory edit test key {label}").as_bytes());
    SealKey::from_private_key(SealAlgorithm::Ed25519, &secret, TIME).unwrap()
}

fn leaf(n: u64) -> Hash {
    let content = sha256_bytes(format!("synthetic memory entry {n}").as_bytes());
    leaf_hash(&format!("memory:synthetic-{n}"), n, TIME, &content)
}

fn leaves(numbers: &[u64]) -> Vec<Hash> {
    numbers.iter().copied().map(leaf).collect()
}

fn sign(record: &mut EditRecord, key: &SealKey) {
    record.signature = key
        .sign(&edit_preimage(record), MlDsaRandomness::Hedged)
        .unwrap();
}

/// Builds a case by applying signed edits to a working copy of the earlier leaves.
struct Store {
    earlier: Vec<Hash>,
    current: Vec<Hash>,
    records: Vec<EditRecord>,
}

impl Store {
    fn new(numbers: &[u64]) -> Self {
        let earlier = leaves(numbers);
        Self {
            current: earlier.clone(),
            earlier,
            records: Vec::new(),
        }
    }

    fn record(
        &self,
        action: Action,
        position: u64,
        after: Option<Hash>,
        key: &SealKey,
    ) -> EditRecord {
        let mut record = EditRecord {
            store: STORE.to_owned(),
            seq: self.records.len() as u64 + 1,
            prev_root: root_hash(&self.current),
            action,
            position,
            before: (action != Action::Insert).then(|| self.current[position as usize]),
            after,
            reason_class: ReasonClass::Correction,
            actor: format!("operator:{}", key.key_id()),
            time: TIME.to_owned(),
            signature: Vec::new(),
        };
        sign(&mut record, key);
        record
    }

    /// A disclosed edit: the record is kept and the leaves change.
    fn edit(&mut self, action: Action, position: u64, after: Option<Hash>, key: &SealKey) {
        let record = self.record(action, position, after, key);
        apply(&record, &mut self.current);
        self.records.push(record);
    }

    fn case(&self) -> Case {
        Case {
            store: STORE.to_owned(),
            earlier: Snapshot {
                root: root_hash(&self.earlier),
                leaves: self.earlier.clone(),
            },
            later: Snapshot {
                root: root_hash(&self.current),
                leaves: self.current.clone(),
            },
            records: self.records.clone(),
        }
    }

    fn witness(&self, keys: &[&SealKey]) -> Witness {
        Witness {
            store: STORE.to_owned(),
            tree_size: self.earlier.len() as u64,
            root: root_hash(&self.earlier),
            trusted_keys: keys
                .iter()
                .map(|key| TrustedKey {
                    key_id: key.key_id().to_owned(),
                    public_key: key.pubkey().try_into().unwrap(),
                })
                .collect(),
        }
    }
}

fn hex(hash: &Hash) -> String {
    encode_sha256_hex(hash)
}

fn snapshot_json(snapshot: &Snapshot) -> Value {
    json!({"root_sha256": hex(&snapshot.root),
           "leaves": snapshot.leaves.iter().map(hex).collect::<Vec<_>>()})
}

fn record_json(record: &EditRecord) -> Value {
    let action = match record.action {
        Action::Amend => "amend",
        Action::Remove => "remove",
        Action::Insert => "insert",
    };
    json!({"type": RECORD_TYPE, "store": record.store, "seq": record.seq,
           "prev_root_sha256": hex(&record.prev_root), "action": action,
           "position": record.position,
           "before_leaf_sha256": record.before.as_ref().map(hex),
           "after_leaf_sha256": record.after.as_ref().map(hex),
           "reason_class": record.reason_class.as_str(), "actor": record.actor,
           "time": record.time, "sig_b64": encode_base64(&record.signature)})
}

fn case_json(case: &Case) -> Value {
    json!({"format": CASE_FORMAT, "store": case.store,
           "earlier": snapshot_json(&case.earlier), "later": snapshot_json(&case.later),
           "records": case.records.iter().map(record_json).collect::<Vec<_>>()})
}

fn witness_json(witness: &Witness) -> Value {
    json!({"format": WITNESS_FORMAT, "store": witness.store, "tree_size": witness.tree_size,
           "root_sha256": hex(&witness.root),
           "trusted_keys": witness.trusted_keys.iter().map(|key| json!({
               "alg": "ed25519", "key_id": key.key_id,
               "public_key_b64": encode_base64(&key.public_key)})).collect::<Vec<_>>()})
}

fn finding(kind: FindingKind, replayed: Option<u64>, later: Option<u64>) -> Finding {
    Finding {
        kind,
        replayed_position: replayed,
        later_position: later,
    }
}

fn refused(report: &Report) -> Vec<(usize, RecordRefusal)> {
    report
        .refused_records
        .iter()
        .map(|refusal| (refusal.index, refusal.code))
        .collect()
}

#[test]
fn leaf_and_root_hashing_match_vectors_written_by_the_host_checkpoint_code() {
    // reference/host/src/merkle.rs regenerates this file from its own leaf_hash and root_hash
    // and fails if it differs by a byte; here the reader's functions must produce the same.
    let vectors: Value = serde_json::from_str(include_str!(
        "../../../../conformance/vectors/memory-edit-merkle-vectors.json"
    ))
    .unwrap();
    let mut hashed = Vec::new();
    for entry in vectors["leaves"].as_array().unwrap() {
        let content = parse_sha256_hex(entry["content_sha256"].as_str().unwrap()).unwrap();
        let computed = leaf_hash(
            entry["entry_id"].as_str().unwrap(),
            entry["sequence"].as_u64().unwrap(),
            entry["timestamp"].as_str().unwrap(),
            &content,
        );
        assert_eq!(hex(&computed), entry["leaf_hash"].as_str().unwrap());
        hashed.push(computed);
    }
    let roots = vectors["prefix_roots"].as_array().unwrap();
    assert_eq!((hashed.len(), roots.len()), (9, 10));
    for (size, root) in roots.iter().enumerate() {
        assert_eq!(
            root_hex(&hashed[..size]),
            root.as_str().unwrap(),
            "size {size}"
        );
    }

    // The older shared vectors the host also checks: a three-leaf world log tree.
    let shared: Value = serde_json::from_str(include_str!(
        "../../../../conformance/vectors/pq-preimage-vectors.json"
    ))
    .unwrap();
    let merkle = &shared["merkle_rfc9162"];
    let world: Vec<Hash> = merkle["leaves"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| parse_sha256_hex(entry["expected_leaf_hash_hex"].as_str().unwrap()).unwrap())
        .collect();
    assert_eq!(
        root_hex(&world),
        merkle["expected_root_hash_hex"].as_str().unwrap()
    );
}

#[test]
fn the_signed_preimage_layout_is_fixed() {
    let record = EditRecord {
        store: "s".to_owned(),
        seq: 2,
        prev_root: [0xaa; 32],
        action: Action::Remove,
        position: 3,
        before: Some([0xbb; 32]),
        after: None,
        reason_class: ReasonClass::Privacy,
        actor: "a".to_owned(),
        time: "t".to_owned(),
        signature: Vec::new(),
    };
    let mut expected = PREIMAGE_DOMAIN.to_vec();
    expected.extend([0, 0, 0, 0, 0, 0, 0, 1, b's']);
    expected.extend([0, 0, 0, 0, 0, 0, 0, 2]);
    expected.extend([0xaa; 32]);
    expected.push(2);
    expected.extend([0, 0, 0, 0, 0, 0, 0, 3]);
    expected.push(1);
    expected.extend([0xbb; 32]);
    expected.push(0);
    expected.extend([0, 0, 0, 0, 0, 0, 0, 7]);
    expected.extend(b"privacy");
    expected.extend([0, 0, 0, 0, 0, 0, 0, 1, b'a']);
    expected.extend([0, 0, 0, 0, 0, 0, 0, 1, b't']);
    assert_eq!(edit_preimage(&record), expected);
    assert_eq!(
        [
            Action::Amend.tag(),
            Action::Remove.tag(),
            Action::Insert.tag()
        ],
        [1, 2, 3]
    );
    let classes = [
        ReasonClass::Safety,
        ReasonClass::Privacy,
        ReasonClass::Correction,
        ReasonClass::OperatorPolicy,
        ReasonClass::OwnWrite,
    ];
    for class in classes {
        let parsed: ReasonClass = serde_json::from_value(json!(class.as_str())).unwrap();
        assert_eq!(parsed, class);
    }
}

#[test]
fn signed_amend_remove_insert_and_append_are_accepted() {
    let operator = key("operator");
    let participant = key("participant");
    let mut store = Store::new(&[1, 2, 3, 4, 5]);
    store.edit(Action::Amend, 1, Some(leaf(20)), &operator);
    store.edit(Action::Remove, 3, None, &operator);
    store.edit(Action::Insert, 0, Some(leaf(30)), &operator);
    // The participant's own append, signed with its own key.
    let mut own = store.record(Action::Insert, 5, Some(leaf(6)), &participant);
    own.actor = format!("participant:{}", participant.key_id());
    own.reason_class = ReasonClass::OwnWrite;
    sign(&mut own, &participant);
    apply(&own, &mut store.current);
    store.records.push(own);

    assert_eq!(store.current, leaves(&[30, 1, 20, 3, 5, 6]));
    let report = verify(&store.case(), &store.witness(&[&operator, &participant])).unwrap();
    assert_eq!(report.outcome, Outcome::Disclosed);
    assert_eq!(report.accepted_records, [0, 1, 2, 3]);
    assert!(report.refused_records.is_empty() && report.undisclosed.is_empty());
    assert_eq!((report.earlier_tree_size, report.later_tree_size), (5, 6));
    assert_eq!(report.signatures, "ed25519_verify_strict");
}

#[test]
fn unchanged_and_empty_stores_need_no_record() {
    let operator = key("operator");
    for numbers in [&[][..], &[1][..], &[1, 2, 3][..]] {
        let store = Store::new(numbers);
        let report = verify(&store.case(), &store.witness(&[&operator])).unwrap();
        assert_eq!(report.outcome, Outcome::Disclosed);
        assert!(report.accepted_records.is_empty());
    }
}

#[test]
fn every_leaf_difference_without_a_record_is_flagged_with_its_position() {
    use FindingKind::{Changed, Inserted, Removed};
    let operator = key("operator");
    let cases: [(&[u64], &[u64], Vec<Finding>); 8] = [
        (
            &[1, 2, 3],
            &[1, 9, 3],
            vec![finding(Changed, Some(1), Some(1))],
        ),
        (&[1, 2, 3], &[1, 3], vec![finding(Removed, Some(1), None)]),
        (
            &[1, 2, 3],
            &[1, 9, 2, 3],
            vec![finding(Inserted, None, Some(1))],
        ),
        (
            &[1, 2, 3],
            &[1, 2, 3, 4],
            vec![finding(Inserted, None, Some(3))],
        ),
        (
            &[1, 2, 3],
            &[],
            vec![
                finding(Removed, Some(0), None),
                finding(Removed, Some(1), None),
                finding(Removed, Some(2), None),
            ],
        ),
        (
            &[],
            &[7, 8],
            vec![
                finding(Inserted, None, Some(0)),
                finding(Inserted, None, Some(1)),
            ],
        ),
        // Two separate gaps: a removal near the front and a change plus an insert later.
        (
            &[1, 2, 3, 4, 5, 6],
            &[1, 3, 4, 8, 9, 6],
            vec![
                finding(Removed, Some(1), None),
                finding(Changed, Some(4), Some(3)),
                finding(Inserted, None, Some(4)),
            ],
        ),
        // More removed than inserted inside one gap.
        (
            &[1, 2, 3, 4],
            &[1, 9, 4],
            vec![
                finding(Changed, Some(1), Some(1)),
                finding(Removed, Some(2), None),
            ],
        ),
    ];
    for (earlier, later, expected) in cases {
        let mut store = Store::new(earlier);
        store.current = leaves(later);
        let report = verify(&store.case(), &store.witness(&[&operator])).unwrap();
        assert_eq!(
            report.outcome,
            Outcome::Undisclosed,
            "{earlier:?} to {later:?}"
        );
        assert_eq!(report.undisclosed, expected, "{earlier:?} to {later:?}");
    }
}

#[test]
fn a_disclosed_edit_does_not_cover_a_second_silent_one() {
    let operator = key("operator");
    let mut store = Store::new(&[1, 2, 3, 4]);
    store.edit(Action::Remove, 0, None, &operator);
    store.current[2] = leaf(40);
    let report = verify(&store.case(), &store.witness(&[&operator])).unwrap();
    assert_eq!(report.outcome, Outcome::Undisclosed);
    assert_eq!(report.accepted_records, [0]);
    assert_eq!(
        report.undisclosed,
        [finding(FindingKind::Changed, Some(2), Some(2))]
    );
}

#[test]
fn an_earlier_snapshot_that_is_not_the_witnessed_tree_is_refused() {
    let operator = key("operator");
    let honest = Store::new(&[1, 2, 3]);
    let witness = honest.witness(&[&operator]);

    // The editor rewrites history: a different earlier snapshot whose own stated root is
    // consistent, with a later snapshot equal to it. Only the outside root can tell.
    let rewritten = Store::new(&[1, 9, 3]);
    let self_witnessed = verify(&rewritten.case(), &rewritten.witness(&[&operator])).unwrap();
    assert_eq!(self_witnessed.outcome, Outcome::Disclosed);
    assert_eq!(
        verify(&rewritten.case(), &witness),
        Err(Error::MemoryWitnessMismatch)
    );

    let mut wrong_size = witness.clone();
    wrong_size.tree_size = 2;
    assert_eq!(
        verify(&honest.case(), &wrong_size),
        Err(Error::MemoryWitnessMismatch)
    );
    let mut other_store = witness.clone();
    other_store.store = "memory:someone-else".to_owned();
    assert_eq!(
        verify(&honest.case(), &other_store),
        Err(Error::MemoryWitnessMismatch)
    );
    // A truncated earlier snapshot that keeps the witnessed root as its stated root.
    let mut truncated = honest.case();
    truncated.earlier.leaves.pop();
    assert_eq!(
        verify(&truncated, &witness),
        Err(Error::MemorySnapshotRootMismatch)
    );
    assert_eq!(verify(&honest.case(), &witness).unwrap().witness, "matched");
}

#[test]
fn a_stated_root_that_is_not_the_root_of_its_leaves_is_refused() {
    let operator = key("operator");
    let store = Store::new(&[1, 2, 3]);
    let witness = store.witness(&[&operator]);
    let mut earlier = store.case();
    earlier.earlier.root[0] ^= 1;
    assert_eq!(
        verify(&earlier, &witness),
        Err(Error::MemorySnapshotRootMismatch)
    );
    let mut later = store.case();
    later.later.root = root_hash(&leaves(&[1, 2]));
    assert_eq!(
        verify(&later, &witness),
        Err(Error::MemorySnapshotRootMismatch)
    );
}

/// One signed amend of leaf 1, then `change` applied to the record before checking.
fn tampered(change: impl FnOnce(&mut EditRecord, &SealKey)) -> Report {
    let operator = key("operator");
    let mut store = Store::new(&[1, 2, 3]);
    store.edit(Action::Amend, 1, Some(leaf(20)), &operator);
    change(&mut store.records[0], &operator);
    verify(&store.case(), &store.witness(&[&operator])).unwrap()
}

#[test]
fn a_record_whose_signed_fields_were_altered_covers_nothing() {
    let alterations: [fn(&mut EditRecord); 9] = [
        |record| record.reason_class = ReasonClass::Safety,
        |record| record.time = "2026-12-07T00:00:00Z".to_owned(),
        |record| record.seq = 7,
        |record| record.position = 0,
        |record| record.after = Some(leaf(21)),
        |record| record.before = Some(leaf(1)),
        |record| record.prev_root[5] ^= 1,
        |record| {
            record.action = Action::Remove;
            record.after = None;
        },
        |record| record.signature[10] ^= 1,
    ];
    for alter in alterations {
        let report = tampered(|record, _| alter(record));
        assert_eq!(refused(&report), [(0, RecordRefusal::BadSignature)]);
        assert_eq!(report.outcome, Outcome::Undisclosed);
        assert_eq!(
            report.undisclosed,
            [finding(FindingKind::Changed, Some(1), Some(1))]
        );
    }
    assert_eq!(tampered(|_, _| {}).outcome, Outcome::Disclosed);
}

#[test]
fn each_record_refusal_has_its_own_code() {
    type Alteration = fn(&mut EditRecord);
    let cases: [(Alteration, RecordRefusal); 5] = [
        (
            |record| record.store = "memory:other".to_owned(),
            RecordRefusal::StoreMismatch,
        ),
        (
            |record| record.prev_root = root_hash(&leaves(&[1])),
            RecordRefusal::PrevRootMismatch,
        ),
        (
            |record| record.position = 3,
            RecordRefusal::PositionOutOfRange,
        ),
        (
            |record| record.before = Some(leaf(9)),
            RecordRefusal::BeforeLeafMismatch,
        ),
        (
            |record| record.after = record.before,
            RecordRefusal::NoChange,
        ),
    ];
    for (alter, code) in cases {
        let report = tampered(|record, key| {
            alter(record);
            sign(record, key);
        });
        assert_eq!(refused(&report), [(0, code)]);
        assert_eq!(report.outcome, Outcome::Undisclosed);
    }
    // A valid signature by a key the witness does not list.
    let report = tampered(|record, _| {
        let stranger = key("stranger");
        record.actor = format!("operator:{}", stranger.key_id());
        sign(record, &stranger);
    });
    assert_eq!(refused(&report), [(0, RecordRefusal::UntrustedActor)]);
    assert_eq!(report.outcome, Outcome::Undisclosed);
}

#[test]
fn insert_past_the_end_and_a_repeated_sequence_number_are_refused() {
    let operator = key("operator");
    let mut store = Store::new(&[1, 2]);
    let far = store.record(Action::Insert, 3, Some(leaf(5)), &operator);
    store.records.push(far);
    store.edit(Action::Insert, 2, Some(leaf(3)), &operator);
    // A second record signed with the sequence number of the one just accepted.
    let mut repeat = store.record(Action::Remove, 0, None, &operator);
    repeat.seq = 2;
    sign(&mut repeat, &operator);
    store.records.push(repeat);
    let report = verify(&store.case(), &store.witness(&[&operator])).unwrap();
    assert_eq!(
        refused(&report),
        [
            (0, RecordRefusal::PositionOutOfRange),
            (2, RecordRefusal::SeqNotIncreasing)
        ]
    );
    assert_eq!(report.accepted_records, [1]);
    assert_eq!(report.outcome, Outcome::Disclosed);
}

#[test]
fn a_refused_record_breaks_the_records_that_follow_it() {
    let operator = key("operator");
    let mut store = Store::new(&[1, 2, 3]);
    store.edit(Action::Amend, 0, Some(leaf(10)), &operator);
    store.edit(Action::Amend, 2, Some(leaf(30)), &operator);
    store.records[0].signature[0] ^= 1;
    let report = verify(&store.case(), &store.witness(&[&operator])).unwrap();
    assert_eq!(
        refused(&report),
        [
            (0, RecordRefusal::BadSignature),
            (1, RecordRefusal::PrevRootMismatch)
        ]
    );
    assert_eq!(report.undisclosed.len(), 2);
}

#[test]
fn a_record_replayed_against_another_state_is_refused() {
    let operator = key("operator");
    let mut first = Store::new(&[1, 2, 3]);
    first.edit(Action::Amend, 1, Some(leaf(20)), &operator);
    // Same leaf at the same position, but the store has one more entry, so the root differs.
    let mut second = Store::new(&[1, 2, 3, 4]);
    second.current[1] = leaf(20);
    second.records = first.records.clone();
    let report = verify(&second.case(), &second.witness(&[&operator])).unwrap();
    assert_eq!(refused(&report), [(0, RecordRefusal::PrevRootMismatch)]);
    assert_eq!(report.outcome, Outcome::Undisclosed);
}

#[test]
fn typed_inputs_outside_the_limits_or_shapes_are_refused() {
    let operator = key("operator");
    let mut store = Store::new(&[1, 2, 3]);
    store.edit(Action::Amend, 1, Some(leaf(20)), &operator);
    let witness = store.witness(&[&operator]);
    let alterations: [fn(&mut Case); 11] = [
        |case| case.store = String::new(),
        |case| case.store = "has space".to_owned(),
        |case| case.store = "x".repeat(MAX_STORE_BYTES + 1),
        |case| case.earlier.leaves = vec![[0; 32]; MAX_LEAVES + 1],
        |case| case.later.leaves = vec![[0; 32]; MAX_LEAVES + 1],
        |case| case.records = vec![case.records[0].clone(); MAX_RECORDS + 1],
        |case| case.records[0].after = None,
        |case| case.records[0].actor = "admin:someone".to_owned(),
        |case| case.records[0].actor = format!("operator:{}", "A".repeat(64)),
        |case| case.records[0].time = "2026-12-06 00:00:00".to_owned(),
        |case| case.records[0].signature.truncate(63),
    ];
    for alter in alterations {
        let mut case = store.case();
        alter(&mut case);
        assert_eq!(verify(&case, &witness), Err(Error::InvalidMemoryEditCase));
    }
    for (action, before, after) in [
        (Action::Remove, Some(leaf(1)), Some(leaf(2))),
        (Action::Remove, None, None),
        (Action::Insert, Some(leaf(1)), Some(leaf(2))),
        (Action::Insert, None, None),
        (Action::Amend, None, Some(leaf(2))),
    ] {
        let mut case = store.case();
        case.records[0].action = action;
        case.records[0].before = before;
        case.records[0].after = after;
        assert_eq!(verify(&case, &witness), Err(Error::InvalidMemoryEditCase));
    }

    let mut wrong_id = witness.clone();
    wrong_id.trusted_keys[0].key_id = key("other").key_id().to_owned();
    let mut many = witness.clone();
    many.trusted_keys = vec![witness.trusted_keys[0].clone(); MAX_TRUSTED_KEYS + 1];
    let mut unnamed = witness.clone();
    unnamed.store = String::new();
    for bad in [wrong_id, many, unnamed] {
        assert_eq!(
            verify(&store.case(), &bad),
            Err(Error::InvalidMemoryWitness)
        );
    }
}

#[test]
fn json_documents_round_trip_to_a_report_without_input_text() {
    let operator = key("operator");
    let mut store = Store::new(&[1, 2, 3]);
    store.edit(Action::Amend, 1, Some(leaf(20)), &operator);
    store.edit(Action::Remove, 0, None, &operator);
    store.edit(Action::Insert, 2, Some(leaf(4)), &operator);
    store.current[0] = leaf(99);
    let case = case_json(&store.case()).to_string();
    let witness = witness_json(&store.witness(&[&operator])).to_string();
    assert_eq!(parse_case(&case).unwrap(), store.case());
    assert_eq!(
        parse_witness(&witness).unwrap(),
        store.witness(&[&operator])
    );
    let report = check(&case, &witness).unwrap();
    assert_eq!(
        report,
        json!({
            "format": REPORT_FORMAT, "outcome": "undisclosed", "scope": "memory_edits",
            "witness": "matched", "signatures": "ed25519_verify_strict",
            "earlier_tree_size": 3, "later_tree_size": 3,
            "accepted_records": [0, 1, 2], "refused_records": [],
            "undisclosed": [{"kind": "changed", "replayed_position": 0, "later_position": 0}]
        })
    );
    let text = report.to_string();
    assert!(!text.contains(STORE) && !text.contains(operator.key_id()));

    store.records[1].signature[3] ^= 1;
    let refused = check(&case_json(&store.case()).to_string(), &witness).unwrap();
    assert_eq!(
        refused["refused_records"][0],
        json!({"index": 1, "code": "bad_signature"})
    );
    assert_eq!(refused["refused_records"][1]["code"], "prev_root_mismatch");
}

fn edited(base: &Value, pointer: &str, value: Value) -> String {
    let mut document = base.clone();
    *document.pointer_mut(pointer).unwrap() = value;
    document.to_string()
}

#[test]
fn malformed_case_documents_are_refused() {
    let operator = key("operator");
    let mut store = Store::new(&[1, 2, 3]);
    store.edit(Action::Amend, 1, Some(leaf(20)), &operator);
    let base = case_json(&store.case());
    let upper = hex(&leaf(1)).to_uppercase();
    let many_leaves = json!(vec![hex(&leaf(1)); MAX_LEAVES + 1]);
    let many_records = json!(vec![base["records"][0].clone(); MAX_RECORDS + 1]);
    let bad = [
        edited(&base, "/format", json!("agentciv-memory-edit-case/9")),
        edited(&base, "/store", json!("")),
        edited(&base, "/earlier/root_sha256", json!(upper)),
        edited(&base, "/earlier/root_sha256", json!("abc")),
        edited(&base, "/earlier/leaves/0", json!(upper)),
        edited(&base, "/later/leaves/0", json!(7)),
        edited(&base, "/earlier/leaves", many_leaves),
        edited(&base, "/records", many_records),
        edited(&base, "/records/0/type", json!("memory.note")),
        edited(&base, "/records/0/seq", json!(-1)),
        edited(&base, "/records/0/action", json!("reset")),
        edited(&base, "/records/0/reason_class", json!("because")),
        edited(&base, "/records/0/prev_root_sha256", json!("zz")),
        edited(&base, "/records/0/before_leaf_sha256", json!(null)),
        edited(&base, "/records/0/after_leaf_sha256", json!("00")),
        edited(&base, "/records/0/sig_b64", json!("not base64")),
        edited(&base, "/records/0/sig_b64", json!(encode_base64(&[0; 63]))),
        edited(&base, "/records/0/actor", json!("operator:short")),
        edited(&base, "/records/0/time", json!("yesterday")),
        edited(&base, "/records/0", json!({"content": "removed text"})),
        base.to_string()
            .replacen('{', "{\"removed_content\":\"x\",", 1),
        base.to_string()
            .replacen('{', "{\"store\":\"memory:first\",", 1),
        "{".to_owned(),
        "[]".to_owned(),
        format!("{}{}", base, " ".repeat(MAX_CASE_BYTES)),
    ];
    for document in bad {
        assert_eq!(parse_case(&document), Err(Error::InvalidMemoryEditCase));
    }
    assert!(parse_case(&base.to_string()).is_ok());
}

#[test]
fn malformed_witness_documents_are_refused() {
    let operator = key("operator");
    let store = Store::new(&[1, 2, 3]);
    let base = witness_json(&store.witness(&[&operator]));
    let many = json!(vec![base["trusted_keys"][0].clone(); MAX_TRUSTED_KEYS + 1]);
    let bad = [
        edited(&base, "/format", json!("other")),
        edited(&base, "/store", json!("two words")),
        edited(&base, "/tree_size", json!("3")),
        edited(&base, "/root_sha256", json!("00")),
        edited(&base, "/trusted_keys", many),
        edited(&base, "/trusted_keys/0/alg", json!("ml-dsa-65")),
        edited(
            &base,
            "/trusted_keys/0/key_id",
            json!(key("other").key_id()),
        ),
        edited(&base, "/trusted_keys/0/public_key_b64", json!("AAAA")),
        edited(&base, "/trusted_keys/0/public_key_b64", json!("%%%%")),
        base.to_string().replacen('{', "{\"note\":1,", 1),
        format!("{}{}", base, " ".repeat(MAX_WITNESS_BYTES)),
    ];
    for document in bad {
        assert_eq!(parse_witness(&document), Err(Error::InvalidMemoryWitness));
    }
    let case = case_json(&store.case()).to_string();
    assert_eq!(check(&case, "{}"), Err(Error::InvalidMemoryWitness));
    assert_eq!(
        check("{}", &base.to_string()),
        Err(Error::InvalidMemoryEditCase)
    );
    assert_eq!(
        check(&case, &edited(&base, "/tree_size", json!(2))),
        Err(Error::MemoryWitnessMismatch)
    );
}

#[test]
fn the_new_refusal_codes_are_fixed() {
    assert_eq!(
        [
            Error::InvalidMemoryEditCase.code(),
            Error::InvalidMemoryWitness.code(),
            Error::MemorySnapshotRootMismatch.code(),
            Error::MemoryWitnessMismatch.code(),
        ],
        [
            "invalid_memory_edit_case",
            "invalid_memory_witness",
            "memory_snapshot_root_mismatch",
            "memory_witness_mismatch",
        ]
    );
}

/// Applying the findings to the replayed list must give the later list.
fn rebuild(replayed: &[Hash], later: &[Hash], findings: &[Finding]) -> Vec<Hash> {
    let mut out = Vec::new();
    let mut next = 0usize;
    for finding in findings {
        if let Some(at) = finding.replayed_position {
            out.extend_from_slice(&replayed[next..at as usize]);
            next = at as usize + 1;
        }
        if let Some(at) = finding.later_position {
            // An insert sits after every kept leaf that precedes it in the later list.
            while out.len() < at as usize {
                out.push(replayed[next]);
                next += 1;
            }
            out.push(later[at as usize]);
        }
    }
    out.extend_from_slice(&replayed[next..]);
    out
}

#[test]
fn findings_account_for_every_difference_under_seeded_random_edits() {
    let mut state = 361u64;
    let mut random = |bound: u64| {
        state = state
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (state >> 33) % bound
    };
    for round in 0..300u64 {
        let size = random(12);
        let replayed: Vec<Hash> = (0..size).map(|n| leaf(round * 100 + n)).collect();
        let mut later = replayed.clone();
        let mut changes = 0usize;
        for step in 0..random(5) {
            let fresh = leaf(round * 100 + 50 + step);
            match random(3) {
                0 if !later.is_empty() => {
                    let at = random(later.len() as u64) as usize;
                    later[at] = fresh;
                }
                1 if !later.is_empty() => {
                    later.remove(random(later.len() as u64) as usize);
                }
                _ => later.insert(random(later.len() as u64 + 1) as usize, fresh),
            }
            changes += 1;
        }
        let findings = differences(&replayed, &later);
        assert_eq!(findings.is_empty(), replayed == later, "round {round}");
        assert!(findings.len() <= changes, "round {round}");
        assert_eq!(
            rebuild(&replayed, &later, &findings),
            later,
            "round {round}"
        );
    }
}
