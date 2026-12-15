//! Local-first signed narrowing-only grant credentials (`agentciv-grant-credential/0.1-draft`):
//! deterministic cross-language vectors, fixtures, domain separation, CLI round trips, and
//! refusal coverage for invariants I1 to I6.
//!
//! Every key here is a public test key from `archive-seal-crypto-vectors.json` or derived from a
//! fixed synthetic label. None is a real key, and no real authority is granted.
//!
//! Regenerate `conformance/vectors/grant-credential-vectors.json` and the matching fixtures with
//! `AGENTCIV_WRITE_GRANT_CREDENTIAL_VECTORS=1 cargo test -p agentciv-archive --features pq-seal
//! --test grant_credential`.

use agentciv_archive::grant_credential::{
    ConservedAllowance, DispatchRecord, GRANT_CHAIN_VERSION, GRANT_CREDENTIAL_VERSION,
    GRANT_LEDGER_VERSION, GRANT_PREIMAGE_VERSION, GRANT_REVOCATIONS_VERSION, GrantCaveats,
    GrantChain, GrantCredential, GrantDraft, GrantKey, GrantLedger, GrantRevocationRef,
    GrantRevocations, GrantScope, NarrowDraft, PureCaveats, ReservationRow, RevocationEntry,
    UsedRow, compute_grant_id, draft_preimage, grant_preimage, narrow_grant,
    parse_grant_credential, sign_grant, verify_grant_chain,
    verify_grant_chain_with_default_verifier,
};
use agentciv_archive::issue::{MlDsaRandomness, SealKey, parse_algorithm};
use agentciv_archive::seal::{
    SealAlgorithm, SealError, SealVerifier, build_seal_preimage, decode_base64_canonical,
    encode_base64,
};
use agentciv_archive::{DefaultSealVerifier, PQ_SEAL_ENABLED};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::process::{Command, Output};

const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");
const VECTORS: &str = include_str!("../../../conformance/vectors/grant-credential-vectors.json");
const CRYPTO_VECTORS: &str =
    include_str!("../../../conformance/vectors/archive-seal-crypto-vectors.json");
const FORMAT: &str = "agentciv-grant-credential-vectors/0.1";
const CREATED_AT: &str = "2026-12-01T00:00:00Z";
const PQ: &str = "pq-seal";
const T0: i64 = 1_798_761_600;
const DAY: i64 = 86_400;
const NOW: i64 = T0 + 300;
const REV_LOG: &str = "local:revocations";

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn sha(label: &str) -> String {
    format!("sha256:{}", hex(&Sha256::digest(label.as_bytes())))
}

fn unhex(text: &str) -> Vec<u8> {
    (0..text.len())
        .step_by(2)
        .map(|index| u8::from_str_radix(&text[index..index + 2], 16).unwrap())
        .collect()
}

fn pretty(value: &Value) -> String {
    let mut text = serde_json::to_string_pretty(value).unwrap();
    text.push('\n');
    text
}

fn crypto_key(name: &str) -> SealKey {
    let keys: Value = serde_json::from_str(CRYPTO_VECTORS).unwrap();
    let key = &keys["keys"][name];
    let alg = parse_algorithm(key["alg"].as_str().unwrap()).unwrap();
    let private = [
        "fips205_private_key_hex",
        "rfc10073_private_key_hex",
        "ml_dsa_65_seed_hex",
        "ed25519_secret_hex",
    ]
    .iter()
    .find_map(|field| key[*field].as_str())
    .unwrap();
    SealKey::from_private_key(alg, &unhex(private), CREATED_AT).unwrap()
}

fn label_ed25519_key(label: &str) -> SealKey {
    let seed = Sha256::digest(label.as_bytes());
    SealKey::from_private_key(SealAlgorithm::Ed25519, &seed, CREATED_AT).unwrap()
}

fn grant_key(key: &SealKey) -> GrantKey {
    GrantKey {
        alg: key.alg(),
        key_id: key.key_id().to_owned(),
        pubkey_b64: encode_base64(key.pubkey()),
    }
}

fn root_draft(grantee_key: &SealKey) -> GrantDraft {
    let mut conserved = BTreeMap::new();
    conserved.insert(
        "irreversible_actions".to_owned(),
        ConservedAllowance {
            max: 3,
            ledger: "local".to_owned(),
        },
    );
    GrantDraft {
        credential_version: GRANT_CREDENTIAL_VERSION.to_owned(),
        parent: None,
        grantor: "operator:alice".to_owned(),
        grantee: "agent:one".to_owned(),
        grantee_key: grant_key(grantee_key),
        seat: [
            "runtime:local".to_owned(),
            "civ:local".to_owned(),
            "agent:one".to_owned(),
            "activity:merge-docs".to_owned(),
        ],
        accountable_human: vec!["operator:alice".to_owned()],
        semantics: "delegation".to_owned(),
        scope: GrantScope {
            commands: vec!["/events/read".to_owned(), "/collaborate/submit".to_owned()],
        },
        caveats: GrantCaveats {
            pure: PureCaveats {
                nbf: T0,
                exp: T0 + DAY,
                world: "civ:local".to_owned(),
                max_body_bytes: Some(4096),
            },
            conserved,
        },
        redelegate_depth: 1,
        revocation: GrantRevocationRef {
            log: REV_LOG.to_owned(),
            rid: sha("grant-cred-rid-root"),
        },
        evidence: sha("grant-cred-autonomy-case"),
    }
}

fn child_draft(parent: &GrantCredential, child_holder: &SealKey) -> GrantDraft {
    let mut conserved = BTreeMap::new();
    conserved.insert(
        "irreversible_actions".to_owned(),
        ConservedAllowance {
            max: 1,
            ledger: "local".to_owned(),
        },
    );
    GrantDraft {
        credential_version: GRANT_CREDENTIAL_VERSION.to_owned(),
        parent: Some(parent.grant_id.clone()),
        grantor: parent.grantee.clone(),
        grantee: "agent:two".to_owned(),
        grantee_key: grant_key(child_holder),
        seat: [
            "runtime:local".to_owned(),
            "civ:local".to_owned(),
            "agent:two".to_owned(),
            "activity:merge-docs".to_owned(),
        ],
        accountable_human: vec!["operator:alice".to_owned(), "operator:bob".to_owned()],
        semantics: "delegation".to_owned(),
        scope: GrantScope {
            commands: vec!["/events/read".to_owned()],
        },
        caveats: GrantCaveats {
            pure: PureCaveats {
                nbf: T0 + 60,
                exp: T0 + 3600,
                world: "civ:local".to_owned(),
                max_body_bytes: Some(1024),
            },
            conserved,
        },
        redelegate_depth: 0,
        revocation: GrantRevocationRef {
            log: REV_LOG.to_owned(),
            rid: sha("grant-cred-rid-child"),
        },
        evidence: parent.evidence.clone(),
    }
}

fn sign(draft: &GrantDraft, key: &SealKey) -> GrantCredential {
    let json = serde_json::to_string(draft).unwrap();
    sign_grant(&json, key, MlDsaRandomness::ZeroForTestVectors)
        .unwrap()
        .credential
}

fn chain_obj(grants: Vec<GrantCredential>, seat: [String; 4], continuity: &str) -> GrantChain {
    GrantChain {
        format: GRANT_CHAIN_VERSION.to_owned(),
        grants,
        dispatch: DispatchRecord {
            seat,
            continuity: continuity.to_owned(),
        },
    }
}

fn ledger_obj(
    operator_keys: &[&SealKey],
    reservations: Vec<ReservationRow>,
    used: Vec<UsedRow>,
) -> GrantLedger {
    GrantLedger {
        format: GRANT_LEDGER_VERSION.to_owned(),
        operator_key_ids: operator_keys
            .iter()
            .map(|k| k.key_id().to_owned())
            .collect(),
        reservations,
        used,
    }
}

fn revocations_obj(log: &str, entries: Vec<RevocationEntry>) -> GrantRevocations {
    GrantRevocations {
        format: GRANT_REVOCATIONS_VERSION.to_owned(),
        log: log.to_owned(),
        entries,
    }
}

fn case_accepted(
    id: &str,
    description: &str,
    pq: bool,
    now: i64,
    chain: &GrantChain,
    ledger: &GrantLedger,
    revocations: &GrantRevocations,
) -> Value {
    let chain_json = serde_json::to_string(chain).unwrap();
    let ledger_json = serde_json::to_string(ledger).unwrap();
    let rev_json = serde_json::to_string(revocations).unwrap();
    let report =
        verify_grant_chain_with_default_verifier(&chain_json, &ledger_json, &rev_json, now)
            .unwrap_or_else(|e| panic!("{id}: unexpected refusal {}", e.code));
    let preimages: Vec<String> = chain.grants.iter().map(grant_preimage).collect();
    json!({
        "id": id,
        "description": description,
        "requires_feature": pq.then_some(PQ),
        "now": now,
        "chain": serde_json::to_value(chain).unwrap(),
        "ledger": serde_json::to_value(ledger).unwrap(),
        "revocations": serde_json::to_value(revocations).unwrap(),
        "preimages_utf8": preimages,
        "expected": {
            "outcome": "accepted",
            "leaf": report.leaf,
            "links": report.links,
            "grantee": report.grantee,
            "commands": report.commands,
            "accountable_human": report.accountable_human,
            "added_unverified_humans": report.added_unverified_humans,
            "remaining": report.remaining,
            "signatures": report.signatures
        }
    })
}

struct RefusedCase<'a> {
    id: &'a str,
    description: &'a str,
    now: i64,
    chain: Value,
    ledger: Value,
    revocations: Value,
    expected_code: &'a str,
    expected_invariant: Option<&'a str>,
    expected_index: Option<usize>,
}

fn case_refused(spec: RefusedCase<'_>) -> Value {
    let refusal = verify_grant_chain_with_default_verifier(
        &serde_json::to_string(&spec.chain).unwrap(),
        &serde_json::to_string(&spec.ledger).unwrap(),
        &serde_json::to_string(&spec.revocations).unwrap(),
        spec.now,
    )
    .unwrap_err();
    assert_eq!(refusal.code, spec.expected_code, "{}", spec.id);
    assert_eq!(refusal.invariant, spec.expected_invariant, "{}", spec.id);
    assert_eq!(refusal.index, spec.expected_index, "{}", spec.id);
    json!({
        "id": spec.id,
        "description": spec.description,
        "requires_feature": Value::Null,
        "now": spec.now,
        "chain": spec.chain,
        "ledger": spec.ledger,
        "revocations": spec.revocations,
        "expected": {
            "outcome": "refused",
            "code": spec.expected_code,
            "invariant": spec.expected_invariant,
            "index": spec.expected_index,
            "reason_code": refusal.reason_code
        }
    })
}

fn generate_vectors() -> (Value, GrantCredential) {
    let op = crypto_key("ed25519_a");
    let agent1 = crypto_key("ed25519_b");
    let agent2 = label_ed25519_key("agentciv-grant-credential-vectors agent-two ed25519");

    let root = sign(&root_draft(&agent1), &op);
    let child = sign(&child_draft(&root, &agent2), &agent1);

    let root_chain = chain_obj(vec![root.clone()], root.seat.clone(), "original");
    let two_link_chain = chain_obj(
        vec![root.clone(), child.clone()],
        child.seat.clone(),
        "original",
    );
    let base_ledger = ledger_obj(
        &[&op],
        vec![ReservationRow {
            parent: root.grant_id.clone(),
            child: child.grant_id.clone(),
            caveat: "irreversible_actions".to_owned(),
            amount: 1,
        }],
        vec![UsedRow {
            grant: root.grant_id.clone(),
            caveat: "irreversible_actions".to_owned(),
            amount: 1,
        }],
    );
    let empty_rev = revocations_obj(REV_LOG, vec![]);

    let mut cases = vec![
        case_accepted(
            "ed25519-root-accepted",
            "One Ed25519 root grant issued by a configured operator key with conserved usage and reservation within allowance.",
            false,
            NOW,
            &root_chain,
            &base_ledger,
            &empty_rev,
        ),
        case_accepted(
            "ed25519-two-link-narrowed-accepted",
            "Ed25519 root narrowed to a child signed by the parent grantee key, adding a co-accountable human (reported in added_unverified_humans).",
            false,
            NOW,
            &two_link_chain,
            &base_ledger,
            &empty_rev,
        ),
    ];

    // Forward-only revocation: accepted at revoked_at - 1, refused at revoked_at.
    let future_rev = revocations_obj(
        REV_LOG,
        vec![RevocationEntry {
            rid: child.revocation.rid.clone(),
            revoked_at: NOW + 100,
            reason_code: "current_grant_revoked".to_owned(),
        }],
    );
    cases.push(case_accepted(
        "ed25519-accepted-before-revoked-at",
        "Forward-only revocation accepts the chain before revoked_at.",
        false,
        NOW,
        &two_link_chain,
        &base_ledger,
        &future_rev,
    ));

    if PQ_SEAL_ENABLED {
        let pq_op = crypto_key("composite_a");
        let pq_agent1 = crypto_key("ml_dsa_65_a");
        let pq_root = sign(&root_draft(&pq_agent1), &pq_op);
        let pq_child = sign(&child_draft(&pq_root, &agent2), &pq_agent1);
        let pq_chain = chain_obj(
            vec![pq_root.clone(), pq_child.clone()],
            pq_child.seat.clone(),
            "original",
        );
        let pq_ledger = ledger_obj(
            &[&pq_op],
            vec![ReservationRow {
                parent: pq_root.grant_id.clone(),
                child: pq_child.grant_id.clone(),
                caveat: "irreversible_actions".to_owned(),
                amount: 1,
            }],
            vec![],
        );
        cases.push(case_accepted(
            "composite-root-mldsa65-child-accepted",
            "RFC 10073 ed25519+ml-dsa-65 operator root narrowed by an ML-DSA-65 child signer.",
            true,
            NOW,
            &pq_chain,
            &pq_ledger,
            &empty_rev,
        ));
    }

    let two_val = serde_json::to_value(&two_link_chain).unwrap();
    let ledger_val = serde_json::to_value(&base_ledger).unwrap();
    let rev_val = serde_json::to_value(&empty_rev).unwrap();

    // 1. Forged signature on root (bit flip).
    let mut forged = two_val.clone();
    let sig = forged["grants"][0]["signature_b64"].as_str().unwrap();
    let flipped = if sig.starts_with('A') { "B" } else { "A" };
    forged["grants"][0]["signature_b64"] = json!(format!("{flipped}{}", &sig[1..]));
    cases.push(case_refused(RefusedCase {
        id: "forged-root-signature",
        description: "Flipping a bit in the root signature fails cryptographic verification.",
        now: NOW,
        chain: forged,
        ledger: ledger_val.clone(),
        revocations: rev_val.clone(),
        expected_code: "cryptographic_verification_failed",
        expected_invariant: None,
        expected_index: Some(0),
    }));

    // 2. Tampered command with recomputed grant_id but old signature fails crypto verification.
    let mut tampered_draft = child_draft(&root, &agent2);
    tampered_draft.scope.commands =
        vec!["/events/read".to_owned(), "/collaborate/submit".to_owned()];
    let mut tampered = two_val.clone();
    let recomputed_pre = draft_preimage(&tampered_draft, agent1.alg(), agent1.key_id());
    tampered["grants"][1]["scope"]["commands"] = json!(["/events/read", "/collaborate/submit"]);
    tampered["grants"][1]["grant_id"] = json!(compute_grant_id(&recomputed_pre));
    cases.push(case_refused(RefusedCase {
        id: "tampered-child-recomputed-id",
        description: "Recomputing grant_id after changing commands cannot bypass the parent holder's signature.",
        now: NOW,
        chain: tampered,
        ledger: ledger_val.clone(),
        revocations: rev_val.clone(),
        expected_code: "cryptographic_verification_failed",
        expected_invariant: None,
        expected_index: Some(1),
    }));

    // 3. Root not signed by configured operator key (I5).
    let wrong_op_ledger = serde_json::to_value(ledger_obj(&[&agent1], vec![], vec![])).unwrap();
    cases.push(case_refused(RefusedCase {
        id: "root-not-operator-key",
        description: "A validly signed root whose grantor_key_id is not a configured operator key fails I5.",
        now: NOW,
        chain: serde_json::to_value(&root_chain).unwrap(),
        ledger: wrong_op_ledger,
        revocations: rev_val.clone(),
        expected_code: "root_grantor_not_operator_key",
        expected_invariant: Some("I5"),
        expected_index: Some(0),
    }));

    // 4. Child signed by wrong key (signed by operator instead of parent grantee key) (I5).
    let wrong_signer_child = sign(&child_draft(&root, &agent2), &op);
    let wrong_signer_ledger = serde_json::to_value(ledger_obj(
        &[&op],
        vec![ReservationRow {
            parent: root.grant_id.clone(),
            child: wrong_signer_child.grant_id.clone(),
            caveat: "irreversible_actions".to_owned(),
            amount: 1,
        }],
        vec![],
    ))
    .unwrap();
    cases.push(case_refused(RefusedCase {
        id: "child-signed-by-wrong-key",
        description: "A child signed by a key other than parent.grantee_key fails I5.",
        now: NOW,
        chain: serde_json::to_value(chain_obj(
            vec![root.clone(), wrong_signer_child.clone()],
            wrong_signer_child.seat.clone(),
            "original",
        ))
        .unwrap(),
        ledger: wrong_signer_ledger,
        revocations: rev_val.clone(),
        expected_code: "grantor_key_mismatch",
        expected_invariant: Some("I5"),
        expected_index: Some(1),
    }));

    // 5. Scope widened (I1).
    let mut wider_scope = child_draft(&root, &agent2);
    wider_scope.scope.commands = vec!["/events/read".to_owned(), "/admin/write".to_owned()];
    let wider_child = sign(&wider_scope, &agent1);
    let wider_ledger = serde_json::to_value(ledger_obj(
        &[&op],
        vec![ReservationRow {
            parent: root.grant_id.clone(),
            child: wider_child.grant_id.clone(),
            caveat: "irreversible_actions".to_owned(),
            amount: 1,
        }],
        vec![],
    ))
    .unwrap();
    cases.push(case_refused(RefusedCase {
        id: "scope-widened",
        description: "Child adding a command absent from parent fails I1.",
        now: NOW,
        chain: serde_json::to_value(chain_obj(
            vec![root.clone(), wider_child.clone()],
            wider_child.seat.clone(),
            "original",
        ))
        .unwrap(),
        ledger: wider_ledger,
        revocations: rev_val.clone(),
        expected_code: "scope_widened",
        expected_invariant: Some("I1"),
        expected_index: Some(1),
    }));

    // 6. Time window widened (I2).
    let mut wider_time = child_draft(&root, &agent2);
    wider_time.caveats.pure.exp = T0 + DAY + 1;
    let time_child = sign(&wider_time, &agent1);
    cases.push(case_refused(RefusedCase {
        id: "time-window-widened",
        description: "Child expiry past parent expiry fails I2.",
        now: NOW,
        chain: serde_json::to_value(chain_obj(
            vec![root.clone(), time_child.clone()],
            time_child.seat.clone(),
            "original",
        ))
        .unwrap(),
        ledger: ledger_val.clone(),
        revocations: rev_val.clone(),
        expected_code: "time_window_widened",
        expected_invariant: Some("I2"),
        expected_index: Some(1),
    }));

    // 7. Pure caveat loosened (I3).
    let mut loose_pure = child_draft(&root, &agent2);
    loose_pure.caveats.pure.max_body_bytes = Some(8192);
    let loose_child = sign(&loose_pure, &agent1);
    cases.push(case_refused(RefusedCase {
        id: "pure-caveat-loosened",
        description: "Child raising max_body_bytes above parent fails I3.",
        now: NOW,
        chain: serde_json::to_value(chain_obj(
            vec![root.clone(), loose_child.clone()],
            loose_child.seat.clone(),
            "original",
        ))
        .unwrap(),
        ledger: ledger_val.clone(),
        revocations: rev_val.clone(),
        expected_code: "pure_caveat_loosened",
        expected_invariant: Some("I3"),
        expected_index: Some(1),
    }));

    // 8. Accountable human dropped (I4).
    let mut dropped_human = child_draft(&root, &agent2);
    dropped_human.accountable_human = vec!["operator:bob".to_owned()];
    let dropped_child = sign(&dropped_human, &agent1);
    cases.push(case_refused(RefusedCase {
        id: "accountable-human-dropped",
        description: "Child dropping the root's accountable human fails I4.",
        now: NOW,
        chain: serde_json::to_value(chain_obj(
            vec![root.clone(), dropped_child.clone()],
            dropped_child.seat.clone(),
            "original",
        ))
        .unwrap(),
        ledger: ledger_val.clone(),
        revocations: rev_val.clone(),
        expected_code: "accountable_human_dropped",
        expected_invariant: Some("I4"),
        expected_index: Some(1),
    }));

    // 9. Conserved allowance exceeded across two sibling delegates (I6).
    let sibling_exceeded_ledger = serde_json::to_value(ledger_obj(
        &[&op],
        vec![
            ReservationRow {
                parent: root.grant_id.clone(),
                child: child.grant_id.clone(),
                caveat: "irreversible_actions".to_owned(),
                amount: 1,
            },
            ReservationRow {
                parent: root.grant_id.clone(),
                child: sha("sibling-grant-id"),
                caveat: "irreversible_actions".to_owned(),
                amount: 2,
            },
        ],
        vec![UsedRow {
            grant: root.grant_id.clone(),
            caveat: "irreversible_actions".to_owned(),
            amount: 1,
        }],
    ))
    .unwrap();
    cases.push(case_refused(RefusedCase {
        id: "conserved-allowance-exceeded-across-siblings",
        description: "Used (1) + child reservation (1) + sibling reservation (2) = 4 > parent max (3) fails I6.",
        now: NOW,
        chain: two_val.clone(),
        ledger: sibling_exceeded_ledger,
        revocations: rev_val.clone(),
        expected_code: "conserved_allowance_exceeded",
        expected_invariant: Some("I6"),
        expected_index: Some(0),
    }));

    // 10. Forked copy continuity refused.
    let mut forked = two_val.clone();
    forked["dispatch"]["continuity"] = json!("forked_copy");
    cases.push(case_refused(RefusedCase {
        id: "forked-copy-continuity-refused",
        description: "A valid signature from a forked copy is refused by host dispatch continuity.",
        now: NOW,
        chain: forked,
        ledger: ledger_val.clone(),
        revocations: rev_val.clone(),
        expected_code: "continuity_not_original",
        expected_invariant: None,
        expected_index: None,
    }));

    // 11. Ancestor revoked forward-only.
    let ancestor_rev = serde_json::to_value(revocations_obj(
        REV_LOG,
        vec![RevocationEntry {
            rid: root.revocation.rid.clone(),
            revoked_at: NOW,
            reason_code: "suspected_compromise".to_owned(),
        }],
    ))
    .unwrap();
    cases.push(case_refused(RefusedCase {
        id: "ancestor-revoked-forward-only",
        description: "Revoking the root invalidates the child at or after revoked_at with future_only and not_cancelled.",
        now: NOW,
        chain: two_val.clone(),
        ledger: ledger_val.clone(),
        revocations: ancestor_rev,
        expected_code: "ancestor_revoked",
        expected_invariant: None,
        expected_index: Some(0),
    }));

    // 12. Leaf revoked at revoked_at.
    cases.push(case_refused(RefusedCase {
        id: "leaf-revoked-at-revoked-at",
        description: "Forward-only revocation refuses the leaf at revoked_at.",
        now: NOW + 100,
        chain: two_val,
        ledger: ledger_val,
        revocations: serde_json::to_value(&future_rev).unwrap(),
        expected_code: "grant_revoked",
        expected_invariant: None,
        expected_index: Some(1),
    }));

    let vectors = json!({
        "format": FORMAT,
        "notes": [
            "Deterministic signed narrowing-only grant credential vectors for issue #355 (agentciv-grant-credential/0.1-draft).",
            "Every key comes from archive-seal-crypto-vectors.json or a fixed synthetic test label. None is a real key and no authority is granted.",
            "Regenerate with AGENTCIV_WRITE_GRANT_CREDENTIAL_VECTORS=1 cargo test -p agentciv-archive --features pq-seal --test grant_credential."
        ],
        "cases": cases
    });
    (vectors, root)
}

fn fixtures(root: &GrantCredential) -> Vec<(String, String)> {
    let valid_text = pretty(&serde_json::to_value(root).unwrap());
    let mutated = |edit: &dyn Fn(&mut Map<String, Value>)| {
        let mut v: Value = serde_json::from_str(&valid_text).unwrap();
        edit(v.as_object_mut().unwrap());
        pretty(&v)
    };
    let mut out = vec![(
        "conformance/fixtures/valid/grant-credential.json".to_owned(),
        valid_text.clone(),
    )];
    let mut bad = |name: &str, body: String| {
        out.push((
            format!("conformance/fixtures/invalid/grant-credential/{name}.json"),
            body,
        ));
    };
    bad(
        "impersonation",
        mutated(&|g| {
            g["semantics"] = json!("impersonation");
        }),
    );
    bad(
        "unknown-caveat",
        mutated(&|g| {
            g["caveats"]["pure"]["extra"] = json!(1);
        }),
    );
    bad(
        "conserved-in-pure",
        mutated(&|g| {
            g["caveats"]["pure"]["irreversible_actions"] = json!({"max": 1, "ledger": "local"});
        }),
    );
    bad(
        "non-local-ledger",
        mutated(&|g| {
            g["caveats"]["conserved"]["irreversible_actions"]["ledger"] = json!("remote");
        }),
    );
    bad(
        "agent-as-accountable-human",
        mutated(&|g| {
            g["accountable_human"] = json!(["agent:one"]);
        }),
    );
    bad(
        "slh-dsa-alg",
        mutated(&|g| {
            g["alg"] = json!("slh-dsa-sha2-128s");
        }),
    );
    bad(
        "wrong-signature-length",
        mutated(&|g| {
            g["signature_b64"] = json!("AAAA");
        }),
    );
    bad(
        "missing-grantee-key",
        mutated(&|g| {
            g.remove("grantee_key");
        }),
    );
    bad(
        "wildcard-command",
        mutated(&|g| {
            g["scope"]["commands"] = json!(["/events/*"]);
        }),
    );
    bad(
        "unexpected-field",
        mutated(&|g| {
            g.insert("tier".to_owned(), json!("high"));
        }),
    );
    out
}

fn available(case: &Value) -> bool {
    PQ_SEAL_ENABLED || case["requires_feature"].is_null()
}

#[test]
fn recorded_vectors_and_fixtures_regenerate_byte_for_byte() {
    let (built, root) = generate_vectors();
    let write = std::env::var_os("AGENTCIV_WRITE_GRANT_CREDENTIAL_VECTORS").is_some();
    if write {
        if !PQ_SEAL_ENABLED {
            panic!("write vectors with --features pq-seal");
        }
        fs::write(
            format!("{ROOT}/conformance/vectors/grant-credential-vectors.json"),
            pretty(&built),
        )
        .unwrap();
        for (rel, body) in fixtures(&root) {
            let path = format!("{ROOT}/{rel}");
            fs::create_dir_all(Path::new(&path).parent().unwrap()).unwrap();
            fs::write(&path, &body).unwrap();
        }
        return;
    }
    let recorded: Value = serde_json::from_str(VECTORS).unwrap();
    assert_eq!(recorded["format"], FORMAT);
    let expected_cases: Vec<Value> = recorded["cases"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| available(c))
        .cloned()
        .collect();
    assert_eq!(built["cases"].as_array().unwrap(), &expected_cases);
    for (rel, body) in fixtures(&root) {
        let path = format!("{ROOT}/{rel}");
        let disk = fs::read_to_string(&path).unwrap().replace("\r\n", "\n");
        assert_eq!(disk, body, "{rel}");
    }
}

#[test]
fn every_recorded_vector_matches_its_expected_outcome_and_preimage() {
    let recorded: Value = serde_json::from_str(VECTORS).unwrap();
    for case in recorded["cases"].as_array().unwrap() {
        let id = case["id"].as_str().unwrap();
        let chain_json = serde_json::to_string(&case["chain"]).unwrap();
        let ledger_json = serde_json::to_string(&case["ledger"]).unwrap();
        let rev_json = serde_json::to_string(&case["revocations"]).unwrap();
        let now = case["now"].as_i64().unwrap();
        if !available(case) {
            let err =
                verify_grant_chain_with_default_verifier(&chain_json, &ledger_json, &rev_json, now)
                    .unwrap_err();
            assert_eq!(err.code, "unsupported_algorithm", "{id}");
            continue;
        }
        let expected = &case["expected"];
        if expected["outcome"] == "accepted" {
            let report =
                verify_grant_chain_with_default_verifier(&chain_json, &ledger_json, &rev_json, now)
                    .unwrap_or_else(|e| panic!("{id}: {e}"));
            assert_eq!(report.leaf, expected["leaf"], "{id}");
            assert_eq!(
                report.links,
                expected["links"].as_u64().unwrap() as usize,
                "{id}"
            );
            assert_eq!(report.signatures, "cryptographically_verified", "{id}");
            assert_eq!(report.reservation, "not_made_by_this_check", "{id}");
            assert_eq!(report.authority, "none_created", "{id}");
            assert_eq!(report.outside_systems, "not_granted", "{id}");
            assert_eq!(
                serde_json::to_value(&report.added_unverified_humans).unwrap(),
                expected["added_unverified_humans"],
                "{id}"
            );
            let grants: Vec<GrantCredential> =
                serde_json::from_value(case["chain"]["grants"].clone()).unwrap();
            let preimages: Vec<String> = grants.iter().map(grant_preimage).collect();
            assert_eq!(json!(preimages), case["preimages_utf8"], "{id}");
            for (g, pre) in grants.iter().zip(&preimages) {
                assert!(pre.starts_with(&format!("{GRANT_PREIMAGE_VERSION}\n")));
                assert_eq!(g.grant_id, compute_grant_id(pre));
            }
        } else {
            let refusal =
                verify_grant_chain_with_default_verifier(&chain_json, &ledger_json, &rev_json, now)
                    .unwrap_err();
            assert_eq!(refusal.code, expected["code"], "{id}");
            assert_eq!(refusal.invariant, expected["invariant"].as_str(), "{id}");
            assert_eq!(
                refusal.index.map(|i| i as u64),
                expected["index"].as_u64(),
                "{id}"
            );
            if refusal.code == "grant_revoked" || refusal.code == "ancestor_revoked" {
                assert_eq!(refusal.effective(), Some("future_only"));
                assert_eq!(refusal.in_flight(), Some("not_cancelled"));
                assert_eq!(refusal.reason_code, expected["reason_code"].as_str());
            }
        }
    }
}

#[test]
fn domain_separation_refuses_archive_seal_signatures_as_grant_signatures() {
    let op = crypto_key("ed25519_a");
    let agent1 = crypto_key("ed25519_b");
    let root = sign(&root_draft(&agent1), &op);
    let pre = grant_preimage(&root);
    let digest = hex(&Sha256::digest(pre.as_bytes()));
    let archive_pre = build_seal_preimage(&digest, &digest, op.alg(), op.key_id(), CREATED_AT);
    let archive_sig = op
        .sign(archive_pre.as_bytes(), MlDsaRandomness::ZeroForTestVectors)
        .unwrap();
    let mut forged = root.clone();
    forged.signature_b64 = encode_base64(&archive_sig);
    let chain = chain_obj(vec![forged], root.seat.clone(), "original");
    let ledger = ledger_obj(&[&op], vec![], vec![]);
    let rev = revocations_obj(REV_LOG, vec![]);
    let err = verify_grant_chain(
        &serde_json::to_string(&chain).unwrap(),
        &serde_json::to_string(&ledger).unwrap(),
        &serde_json::to_string(&rev).unwrap(),
        NOW,
        &DefaultSealVerifier,
    )
    .unwrap_err();
    assert_eq!(err.code, SealError::CryptographicVerificationFailed.code());
    assert!(
        DefaultSealVerifier
            .verify(
                op.alg(),
                op.pubkey(),
                pre.as_bytes(),
                &decode_base64_canonical(&root.signature_b64).unwrap()
            )
            .is_ok()
    );
}

#[test]
fn structural_and_invariant_failure_paths_return_fixed_codes() {
    let op = crypto_key("ed25519_a");
    let agent1 = crypto_key("ed25519_b");
    let agent2 = label_ed25519_key("agentciv-grant-credential-vectors agent-two ed25519");
    let root = sign(&root_draft(&agent1), &op);
    let child = sign(&child_draft(&root, &agent2), &agent1);

    // Self-issued by same key even with different principal names.
    let self_key_draft = root_draft(&op);
    let err = sign_grant(
        &serde_json::to_string(&self_key_draft).unwrap(),
        &op,
        MlDsaRandomness::ZeroForTestVectors,
    )
    .unwrap_err();
    assert_eq!(err.code, "self_issued");
    assert_eq!(err.invariant, Some("I5"));

    // Duplicate JSON members and oversized grant refused.
    let root_text = serde_json::to_string(&root).unwrap();
    assert_eq!(
        parse_grant_credential(&root_text.replacen("{", "{\"semantics\":\"delegation\",", 1))
            .unwrap_err()
            .code,
        "grant_duplicate_member"
    );
    assert_eq!(
        parse_grant_credential(&" ".repeat(65 * 1024))
            .unwrap_err()
            .code,
        "grant_too_large"
    );

    // Conserved caveat dropped, reservation missing, reservation mismatch, pure caveat dropped,
    // seat outside parent, world mismatch, depth exceeded, root has parent, expired, not yet valid,
    // revocation log unavailable, restored_copy, seat_mismatch.
    let ledger = ledger_obj(
        &[&op],
        vec![ReservationRow {
            parent: root.grant_id.clone(),
            child: child.grant_id.clone(),
            caveat: "irreversible_actions".to_owned(),
            amount: 1,
        }],
        vec![],
    );
    let rev = revocations_obj(REV_LOG, vec![]);
    let ledger_s = serde_json::to_string(&ledger).unwrap();
    let rev_s = serde_json::to_string(&rev).unwrap();

    // Missing reservation
    let empty_ledger_s = serde_json::to_string(&ledger_obj(&[&op], vec![], vec![])).unwrap();
    let two_s = serde_json::to_string(&chain_obj(
        vec![root.clone(), child.clone()],
        child.seat.clone(),
        "original",
    ))
    .unwrap();
    assert_eq!(
        verify_grant_chain_with_default_verifier(&two_s, &empty_ledger_s, &rev_s, NOW)
            .unwrap_err()
            .code,
        "conserved_reservation_missing"
    );

    // Reservation amount mismatch
    let mismatch_ledger_s = serde_json::to_string(&ledger_obj(
        &[&op],
        vec![ReservationRow {
            parent: root.grant_id.clone(),
            child: child.grant_id.clone(),
            caveat: "irreversible_actions".to_owned(),
            amount: 2,
        }],
        vec![],
    ))
    .unwrap();
    assert_eq!(
        verify_grant_chain_with_default_verifier(&two_s, &mismatch_ledger_s, &rev_s, NOW)
            .unwrap_err()
            .code,
        "conserved_reservation_mismatch"
    );

    // Conserved caveat dropped
    let mut dropped_cons = child_draft(&root, &agent2);
    dropped_cons.caveats.conserved.clear();
    let dropped_cons_child = sign(&dropped_cons, &agent1);
    let dropped_cons_s = serde_json::to_string(&chain_obj(
        vec![root.clone(), dropped_cons_child.clone()],
        dropped_cons_child.seat.clone(),
        "original",
    ))
    .unwrap();
    assert_eq!(
        verify_grant_chain_with_default_verifier(&dropped_cons_s, &ledger_s, &rev_s, NOW)
            .unwrap_err()
            .code,
        "conserved_caveat_dropped"
    );

    // Pure caveat dropped
    let mut dropped_pure = child_draft(&root, &agent2);
    dropped_pure.caveats.pure.max_body_bytes = None;
    let dropped_pure_child = sign(&dropped_pure, &agent1);
    let dropped_pure_s = serde_json::to_string(&chain_obj(
        vec![root.clone(), dropped_pure_child.clone()],
        dropped_pure_child.seat.clone(),
        "original",
    ))
    .unwrap();
    assert_eq!(
        verify_grant_chain_with_default_verifier(&dropped_pure_s, &ledger_s, &rev_s, NOW)
            .unwrap_err()
            .code,
        "pure_caveat_dropped"
    );

    // Redelegation depth exceeded
    let mut deep = child_draft(&root, &agent2);
    deep.redelegate_depth = 1;
    let deep_child = sign(&deep, &agent1);
    let deep_s = serde_json::to_string(&chain_obj(
        vec![root.clone(), deep_child.clone()],
        deep_child.seat.clone(),
        "original",
    ))
    .unwrap();
    assert_eq!(
        verify_grant_chain_with_default_verifier(&deep_s, &ledger_s, &rev_s, NOW)
            .unwrap_err()
            .code,
        "redelegation_depth_exceeded"
    );

    // Seat outside parent
    let mut bad_seat = child_draft(&root, &agent2);
    bad_seat.seat[3] = "activity:other".to_owned();
    let bad_seat_child = sign(&bad_seat, &agent1);
    let bad_seat_s = serde_json::to_string(&chain_obj(
        vec![root.clone(), bad_seat_child.clone()],
        bad_seat_child.seat.clone(),
        "original",
    ))
    .unwrap();
    assert_eq!(
        verify_grant_chain_with_default_verifier(&bad_seat_s, &ledger_s, &rev_s, NOW)
            .unwrap_err()
            .code,
        "seat_outside_parent"
    );

    // Revocation log mismatch, not yet valid, expired, restored copy, seat mismatch
    let other_rev_s = serde_json::to_string(&revocations_obj("local:other", vec![])).unwrap();
    assert_eq!(
        verify_grant_chain_with_default_verifier(&two_s, &ledger_s, &other_rev_s, NOW)
            .unwrap_err()
            .code,
        "revocation_log_unavailable"
    );
    assert_eq!(
        verify_grant_chain_with_default_verifier(&two_s, &ledger_s, &rev_s, T0)
            .unwrap_err()
            .code,
        "not_yet_valid"
    );
    assert_eq!(
        verify_grant_chain_with_default_verifier(&two_s, &ledger_s, &rev_s, T0 + 3600)
            .unwrap_err()
            .code,
        "expired"
    );
    let restored_s = serde_json::to_string(&chain_obj(
        vec![root.clone(), child.clone()],
        child.seat.clone(),
        "restored_copy",
    ))
    .unwrap();
    assert_eq!(
        verify_grant_chain_with_default_verifier(&restored_s, &ledger_s, &rev_s, NOW)
            .unwrap_err()
            .code,
        "continuity_not_original"
    );
    let wrong_dispatch_s = serde_json::to_string(&chain_obj(
        vec![root.clone(), child.clone()],
        root.seat.clone(),
        "original",
    ))
    .unwrap();
    assert_eq!(
        verify_grant_chain_with_default_verifier(&wrong_dispatch_s, &ledger_s, &rev_s, NOW)
            .unwrap_err()
            .code,
        "seat_mismatch"
    );

    // Root with parent refused
    let orphan_s = serde_json::to_string(&chain_obj(
        vec![child.clone()],
        child.seat.clone(),
        "original",
    ))
    .unwrap();
    assert_eq!(
        verify_grant_chain_with_default_verifier(&orphan_s, &ledger_s, &rev_s, NOW)
            .unwrap_err()
            .code,
        "root_has_parent"
    );

    // Narrowing with wrong signer key is refused before writing any child.
    let parent_only_s = serde_json::to_string(&chain_obj(
        vec![root.clone()],
        root.seat.clone(),
        "original",
    ))
    .unwrap();
    let mut cmax = BTreeMap::new();
    cmax.insert("irreversible_actions".to_owned(), 1);
    let narrow_req_s = serde_json::to_string(&NarrowDraft {
        grantee_key: grant_key(&agent2),
        dispatch: DispatchRecord {
            seat: child.seat.clone(),
            continuity: "original".to_owned(),
        },
        commands: vec!["/events/read".to_owned()],
        rid: child.revocation.rid.clone(),
        nbf: Some(T0 + 60),
        exp: Some(T0 + 3600),
        max_body_bytes: Some(1024),
        conserved_max: cmax,
        redelegate_depth: Some(0),
        extra_accountable_humans: vec!["operator:bob".to_owned()],
    })
    .unwrap();
    assert_eq!(
        narrow_grant(
            &parent_only_s,
            &narrow_req_s,
            &op,
            &ledger_s,
            &rev_s,
            NOW,
            MlDsaRandomness::ZeroForTestVectors,
        )
        .unwrap_err()
        .code,
        "grantor_key_mismatch"
    );
    let narrowed = narrow_grant(
        &parent_only_s,
        &narrow_req_s,
        &agent1,
        &ledger_s,
        &rev_s,
        NOW,
        MlDsaRandomness::ZeroForTestVectors,
    )
    .unwrap();
    assert_eq!(narrowed.credential.grant_id, child.grant_id);
}

#[cfg(feature = "pq-seal")]
#[test]
fn hedged_pq_narrow_grant_keeps_deterministic_grant_id_matching_ledger_reservation() {
    let op = crypto_key("composite_a");
    let agent1 = crypto_key("ml_dsa_65_a");
    let agent2 = crypto_key("ed25519_a");
    let root = sign_grant(
        &serde_json::to_string(&root_draft(&agent1)).unwrap(),
        &op,
        MlDsaRandomness::Hedged,
    )
    .unwrap()
    .credential;
    let expected_child_draft = child_draft(&root, &agent2);
    let expected_pre = draft_preimage(&expected_child_draft, agent1.alg(), agent1.key_id());
    let expected_child_id = compute_grant_id(&expected_pre);
    let ledger = ledger_obj(
        &[&op],
        vec![ReservationRow {
            parent: root.grant_id.clone(),
            child: expected_child_id.clone(),
            caveat: "irreversible_actions".to_owned(),
            amount: 1,
        }],
        vec![],
    );
    let rev = revocations_obj(REV_LOG, vec![]);
    let parent_chain = chain_obj(vec![root.clone()], root.seat.clone(), "original");
    let mut conserved_max = BTreeMap::new();
    conserved_max.insert("irreversible_actions".to_owned(), 1);
    let narrow_req = NarrowDraft {
        grantee_key: grant_key(&agent2),
        dispatch: DispatchRecord {
            seat: expected_child_draft.seat.clone(),
            continuity: "original".to_owned(),
        },
        commands: vec!["/events/read".to_owned()],
        rid: expected_child_draft.revocation.rid.clone(),
        nbf: Some(T0 + 60),
        exp: Some(T0 + 3600),
        max_body_bytes: Some(1024),
        conserved_max,
        redelegate_depth: Some(0),
        extra_accountable_humans: vec!["operator:bob".to_owned()],
    };
    let issued = narrow_grant(
        &serde_json::to_string(&parent_chain).unwrap(),
        &serde_json::to_string(&narrow_req).unwrap(),
        &agent1,
        &serde_json::to_string(&ledger).unwrap(),
        &serde_json::to_string(&rev).unwrap(),
        NOW,
        MlDsaRandomness::Hedged,
    )
    .unwrap();
    assert_eq!(issued.credential.grant_id, expected_child_id);
    // Refusing SLH-DSA key for signing
    let slh = crypto_key("slh_dsa_sha2_128s_a");
    assert_eq!(
        sign_grant(
            &serde_json::to_string(&root_draft(&agent1)).unwrap(),
            &slh,
            MlDsaRandomness::Hedged,
        )
        .unwrap_err()
        .code,
        "grant_unknown_algorithm"
    );
}

fn cli(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_agentciv-archive"))
        .args(args)
        .output()
        .unwrap()
}

fn text(path: &Path) -> &str {
    path.to_str().unwrap()
}

#[test]
fn cli_sign_narrow_and_verify_grant_chain_end_to_end() {
    let dir = tempfile::tempdir().unwrap();
    let op_key_path = dir.path().join("op.key.json");
    let a1_key_path = dir.path().join("a1.key.json");
    let a2_key_path = dir.path().join("a2.key.json");
    for (p, alg) in [
        (&op_key_path, "ed25519"),
        (&a1_key_path, "ed25519"),
        (&a2_key_path, "ed25519"),
    ] {
        let out = cli(&["keygen", "--alg", alg, "--out", text(p)]);
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
    let op_key = SealKey::parse_key_file(&fs::read_to_string(&op_key_path).unwrap()).unwrap();
    let a1_key = SealKey::parse_key_file(&fs::read_to_string(&a1_key_path).unwrap()).unwrap();
    let a2_key = SealKey::parse_key_file(&fs::read_to_string(&a2_key_path).unwrap()).unwrap();

    // Sign root via CLI
    let root_draft_path = dir.path().join("root-draft.json");
    fs::write(
        &root_draft_path,
        serde_json::to_string_pretty(&root_draft(&a1_key)).unwrap(),
    )
    .unwrap();
    let root_out_path = dir.path().join("root.grant.json");
    let sign_out = cli(&[
        "sign-grant",
        text(&root_draft_path),
        text(&op_key_path),
        "--out",
        text(&root_out_path),
    ]);
    assert!(
        sign_out.status.success(),
        "{}",
        String::from_utf8_lossy(&sign_out.stderr)
    );
    let sign_report: Value = serde_json::from_slice(&sign_out.stdout).unwrap();
    assert_eq!(sign_report["outcome"], "signed");
    assert_eq!(sign_report["authority"], "none_created");
    assert!(!String::from_utf8_lossy(&sign_out.stdout).contains("private_key"));

    let root: GrantCredential =
        serde_json::from_str(&fs::read_to_string(&root_out_path).unwrap()).unwrap();
    let parent_chain_path = dir.path().join("parent-chain.json");
    fs::write(
        &parent_chain_path,
        serde_json::to_string_pretty(&chain_obj(
            vec![root.clone()],
            root.seat.clone(),
            "original",
        ))
        .unwrap(),
    )
    .unwrap();

    // Compute child_id deterministically and record ledger reservation
    let expected_child = child_draft(&root, &a2_key);
    let expected_child_id = compute_grant_id(&draft_preimage(
        &expected_child,
        a1_key.alg(),
        a1_key.key_id(),
    ));
    let ledger_path = dir.path().join("ledger.json");
    fs::write(
        &ledger_path,
        serde_json::to_string_pretty(&ledger_obj(
            &[&op_key],
            vec![ReservationRow {
                parent: root.grant_id.clone(),
                child: expected_child_id,
                caveat: "irreversible_actions".to_owned(),
                amount: 1,
            }],
            vec![],
        ))
        .unwrap(),
    )
    .unwrap();
    let rev_path = dir.path().join("revocations.json");
    fs::write(
        &rev_path,
        serde_json::to_string_pretty(&revocations_obj(REV_LOG, vec![])).unwrap(),
    )
    .unwrap();

    // Narrow via CLI
    let mut conserved_max = BTreeMap::new();
    conserved_max.insert("irreversible_actions".to_owned(), 1);
    let narrow_path = dir.path().join("narrow-draft.json");
    fs::write(
        &narrow_path,
        serde_json::to_string_pretty(&NarrowDraft {
            grantee_key: grant_key(&a2_key),
            dispatch: DispatchRecord {
                seat: expected_child.seat.clone(),
                continuity: "original".to_owned(),
            },
            commands: vec!["/events/read".to_owned()],
            rid: expected_child.revocation.rid.clone(),
            nbf: Some(T0 + 60),
            exp: Some(T0 + 3600),
            max_body_bytes: Some(1024),
            conserved_max,
            redelegate_depth: Some(0),
            extra_accountable_humans: vec!["operator:bob".to_owned()],
        })
        .unwrap(),
    )
    .unwrap();
    let child_out_path = dir.path().join("child.grant.json");
    let now_s = NOW.to_string();
    let narrow_out = cli(&[
        "narrow-grant",
        text(&parent_chain_path),
        text(&narrow_path),
        text(&a1_key_path),
        "--ledger",
        text(&ledger_path),
        "--revocations",
        text(&rev_path),
        "--now",
        &now_s,
        "--out",
        text(&child_out_path),
    ]);
    assert!(
        narrow_out.status.success(),
        "{}{}",
        String::from_utf8_lossy(&narrow_out.stdout),
        String::from_utf8_lossy(&narrow_out.stderr)
    );
    let child: GrantCredential =
        serde_json::from_str(&fs::read_to_string(&child_out_path).unwrap()).unwrap();

    // Verify full 2-link chain via CLI
    let full_chain_path = dir.path().join("full-chain.json");
    fs::write(
        &full_chain_path,
        serde_json::to_string_pretty(&chain_obj(
            vec![root, child],
            expected_child.seat,
            "original",
        ))
        .unwrap(),
    )
    .unwrap();
    let verify_out = cli(&[
        "verify-grant-chain",
        text(&full_chain_path),
        "--ledger",
        text(&ledger_path),
        "--revocations",
        text(&rev_path),
        "--now",
        &now_s,
    ]);
    assert!(
        verify_out.status.success(),
        "{}",
        String::from_utf8_lossy(&verify_out.stdout)
    );
    let report: Value = serde_json::from_slice(&verify_out.stdout).unwrap();
    assert_eq!(report["outcome"], "accepted");
    assert_eq!(report["links"], 2);
    assert_eq!(report["signatures"], "cryptographically_verified");
    assert_eq!(report["added_unverified_humans"], json!(["operator:bob"]));

    // Refusing existing output file, wrong time, and missing flags
    let overwrite = cli(&[
        "sign-grant",
        text(&root_draft_path),
        text(&op_key_path),
        "--out",
        text(&root_out_path),
    ]);
    assert!(!overwrite.status.success());
    let bad_verify = cli(&["verify-grant-chain", text(&full_chain_path)]);
    assert!(!bad_verify.status.success());
}
