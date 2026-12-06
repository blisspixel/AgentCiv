//! Renewal seal chains, the caller-supplied weak-algorithm policy, and cryptographic time
//! anchors (c2sp.org/tlog-proof checkpoints with cosignatures, RFC 10049 Roughtime).
//!
//! Every key is a public test key derived from a fixed ASCII label with SHA-256, and every
//! signature is deterministic, so `conformance/vectors/archive-seal-renewal-vectors.json`
//! regenerates byte for byte. Regenerate it with
//! `AGENTCIV_WRITE_SEAL_RENEWAL_VECTORS=1 cargo test -p agentciv-archive --features pq-seal
//! --test seal_renewal`. The RFC 10049 section is preserved verbatim when writing.

use agentciv_archive::renewal::{
    FAILURE_AFTER_WEAK_DATE, FAILURE_ANCHOR_ALGORITHM_WEAK, FAILURE_NO_LATER_RENEWAL,
    FAILURE_NOT_ANCHORED, FAILURE_RENEWAL_ALGORITHM_WEAK, LinkEvidence, POLICY_NOT_WEAK,
    POLICY_PROTECTED, POLICY_UNPROTECTED, evaluate_renewal_policy,
};
use agentciv_archive::time_anchor::{
    AttestationAlgorithm, NOTE_TYPE_COSIGNATURE_ED25519, NOTE_TYPE_ED25519,
    ROUGHTIME_DELEGATION_CONTEXT, ROUGHTIME_RESPONSE_CONTEXT, TimeAttestation,
    ed25519_cosignature_message, encode_roughtime_message, encode_roughtime_packet, encode_vkey,
    note_key_id, parse_checkpoint, parse_tlog_proof, rfc9162_leaf_hash, roughtime_leaf,
    roughtime_node, roughtime_srv, roughtime_tag, verify_checkpoint_signatures,
    verify_rfc9162_inclusion, verify_roughtime_proof,
};
use agentciv_archive::timestamp::{format_utc_seconds, parse_utc_seconds};
use agentciv_archive::{
    ArchiveSeal, ArchiveSealRenewal, DefaultSealVerifier, MAX_RENEWALS, PQ_SEAL_ENABLED,
    PREIMAGE_VERSION, RENEWAL_PREIMAGE_VERSION, RENEWAL_VERSION, SEAL_VERSION, SealAlgorithm,
    SealError, SealPolicy, TimeAnchor, TimeAnchorKind, build_renewal_preimage, build_seal_preimage,
    compute_key_id, compute_root_digest, compute_seal_preimage_sha256, decode_base64_canonical,
    encode_base64, inspect_seal_with_trust, parse_seal_policy, seal_file_sha256, verify_seal_chain,
    verify_seal_envelope_with_trust,
};
use ed25519_dalek::Signer;
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use std::fs;
use std::process::{Command, Output};

const VECTORS_PATH: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../conformance/vectors/archive-seal-renewal-vectors.json"
);
const VECTORS: &str =
    include_str!("../../../conformance/vectors/archive-seal-renewal-vectors.json");
const FIXTURE_BUNDLE: &str =
    include_str!("../../../conformance/fixtures/valid/archive-bundle.json");
const FORMAT: &str = "agentciv-archive-seal-renewal-vectors/0.1";
#[cfg(feature = "pq-seal")]
const PQ: &str = "pq-seal";

const LOG_ORIGIN: &str = "log.example/agentciv-archive-test";
const SECOND_LOG: &str = "log.example/second";
const UNKNOWN_LOG: &str = "log.example/unknown";
const WITNESS_ED: &str = "witness-ed25519.example";
#[cfg(feature = "pq-seal")]
const WITNESS_PQ: &str = "witness-ml-dsa-44.example";
const ROUGHTIME_NAME: &str = "roughtime.example";

const SEALED_AT: &str = "2026-12-01T00:00:00Z";
const RENEWED_AT: &str = "2027-01-01T00:00:00Z";
const LATE: &str = "2030-06-01T00:00:00Z";
const WEAK_ED25519: &str = "2030-01-01T00:00:00Z";
const EVALUATED: &str = "2031-01-01T00:00:00Z";

fn bundle() -> String {
    FIXTURE_BUNDLE.replace("\r\n", "\n")
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn seed(name: &str) -> [u8; 32] {
    Sha256::digest(label(name).as_bytes()).into()
}

fn label(name: &str) -> String {
    format!("{FORMAT} {name}")
}

fn secs(text: &str) -> i64 {
    parse_utc_seconds(text).unwrap()
}

fn digest_of(preimage: &str) -> [u8; 32] {
    Sha256::digest(preimage.as_bytes()).into()
}

fn ed_public(secret: &[u8; 32]) -> [u8; 32] {
    ed25519_dalek::SigningKey::from_bytes(secret)
        .verifying_key()
        .to_bytes()
}

fn ed_sign(secret: &[u8; 32], message: &[u8]) -> Vec<u8> {
    ed25519_dalek::SigningKey::from_bytes(secret)
        .sign(message)
        .to_bytes()
        .to_vec()
}

fn file_text(value: &impl serde::Serialize) -> String {
    let mut text = serde_json::to_string_pretty(value).unwrap();
    text.push('\n');
    text
}

fn cli(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_agentciv-archive"))
        .args(args)
        .output()
        .unwrap()
}

#[cfg(feature = "pq-seal")]
mod pq {
    use ml_dsa::{MlDsa44, MlDsa65, Seed, SigningKey};

    pub fn public_65(seed: &[u8; 32]) -> Vec<u8> {
        SigningKey::<MlDsa65>::from_seed(&Seed::from(*seed))
            .expanded_key()
            .verifying_key()
            .encode()
            .to_vec()
    }

    pub fn sign_65(seed: &[u8; 32], message: &[u8], ctx: &[u8]) -> Vec<u8> {
        SigningKey::<MlDsa65>::from_seed(&Seed::from(*seed))
            .expanded_key()
            .sign_deterministic(message, ctx)
            .expect("deterministic ML-DSA-65 signature")
            .encode()
            .to_vec()
    }

    pub fn public_44(seed: &[u8; 32]) -> Vec<u8> {
        SigningKey::<MlDsa44>::from_seed(&Seed::from(*seed))
            .expanded_key()
            .verifying_key()
            .encode()
            .to_vec()
    }

    pub fn sign_44(seed: &[u8; 32], message: &[u8]) -> Vec<u8> {
        SigningKey::<MlDsa44>::from_seed(&Seed::from(*seed))
            .expanded_key()
            .sign_deterministic(message, b"")
            .expect("deterministic ML-DSA-44 signature")
            .encode()
            .to_vec()
    }
}

// ---------------------------------------------------------------------------
// Signing keys
// ---------------------------------------------------------------------------

#[derive(Clone, Copy)]
enum SealKey {
    Ed25519(&'static str),
    #[cfg(feature = "pq-seal")]
    MlDsa65(&'static str),
    #[cfg(feature = "pq-seal")]
    Composite(&'static str),
}

impl SealKey {
    fn alg(self) -> SealAlgorithm {
        match self {
            Self::Ed25519(_) => SealAlgorithm::Ed25519,
            #[cfg(feature = "pq-seal")]
            Self::MlDsa65(_) => SealAlgorithm::MlDsa65,
            #[cfg(feature = "pq-seal")]
            Self::Composite(_) => SealAlgorithm::Ed25519MlDsa65,
        }
    }

    fn public(self) -> Vec<u8> {
        match self {
            Self::Ed25519(name) => ed_public(&seed(name)).to_vec(),
            #[cfg(feature = "pq-seal")]
            Self::MlDsa65(name) => pq::public_65(&seed(name)),
            #[cfg(feature = "pq-seal")]
            Self::Composite(name) => {
                let mut key = pq::public_65(&seed(&format!("{name} ml-dsa-65")));
                key.extend_from_slice(&ed_public(&seed(&format!("{name} ed25519"))));
                key
            }
        }
    }

    fn sign(self, message: &[u8]) -> Vec<u8> {
        match self {
            Self::Ed25519(name) => ed_sign(&seed(name), message),
            #[cfg(feature = "pq-seal")]
            Self::MlDsa65(name) => pq::sign_65(&seed(name), message, b""),
            #[cfg(feature = "pq-seal")]
            Self::Composite(name) => {
                use agentciv_archive::seal_crypto::{
                    COMPOSITE_LABEL_MLDSA65_ED25519_SHA512, composite_message_representative,
                };
                let representative = composite_message_representative(message, b"").unwrap();
                let mut signature = pq::sign_65(
                    &seed(&format!("{name} ml-dsa-65")),
                    &representative,
                    COMPOSITE_LABEL_MLDSA65_ED25519_SHA512,
                );
                signature.extend(ed_sign(&seed(&format!("{name} ed25519")), &representative));
                signature
            }
        }
    }

    fn describe(self) -> Value {
        match self {
            Self::Ed25519(name) => json!({
                "alg": "ed25519",
                "derivation": format!("ed25519_secret = SHA-256(ASCII {:?})", label(name)),
                "pubkey_b64": encode_base64(&self.public()),
            }),
            #[cfg(feature = "pq-seal")]
            Self::MlDsa65(name) => json!({
                "alg": "ml-dsa-65",
                "derivation": format!("ml_dsa_65_seed_xi = SHA-256(ASCII {:?})", label(name)),
                "pubkey_b64": encode_base64(&self.public()),
            }),
            #[cfg(feature = "pq-seal")]
            Self::Composite(name) => json!({
                "alg": "ed25519+ml-dsa-65",
                "derivation": format!(
                    "ml_dsa_65_seed_xi = SHA-256(ASCII {:?}); ed25519_secret = SHA-256(ASCII {:?})",
                    label(&format!("{name} ml-dsa-65")),
                    label(&format!("{name} ed25519"))
                ),
                "pubkey_b64": encode_base64(&self.public()),
            }),
        }
    }
}

const SEAL_KEY: SealKey = SealKey::Ed25519("seal ed25519 key");
const RENEW_KEY: SealKey = SealKey::Ed25519("renewal ed25519 key");
#[cfg(feature = "pq-seal")]
const SEAL_ML_KEY: SealKey = SealKey::MlDsa65("seal ml-dsa-65 key");
#[cfg(feature = "pq-seal")]
const RENEW_COMPOSITE: SealKey = SealKey::Composite("renewal composite key");
const TEST_NOTE: &str =
    "Public test key from archive-seal-renewal-vectors; never use it to seal real records.";

// ---------------------------------------------------------------------------
// Seal and renewal files
// ---------------------------------------------------------------------------

struct Built {
    text: String,
    preimage: String,
}

fn seal_preimage(bundle: &str, key: SealKey) -> String {
    let summary = compute_root_digest(bundle).unwrap();
    build_seal_preimage(
        &summary.bundle_sha256,
        &summary.root_digest_sha256,
        key.alg(),
        &compute_key_id(key.alg(), &key.public()),
        SEALED_AT,
    )
}

fn make_seal(bundle: &str, key: SealKey, anchor: Option<TimeAnchor>) -> Built {
    let summary = compute_root_digest(bundle).unwrap();
    let preimage = seal_preimage(bundle, key);
    let seal = ArchiveSeal {
        seal_version: SEAL_VERSION.to_owned(),
        bundle_sha256: summary.bundle_sha256,
        root_digest_sha256: summary.root_digest_sha256,
        preimage_version: PREIMAGE_VERSION.to_owned(),
        alg: key.alg(),
        key_id: compute_key_id(key.alg(), &key.public()),
        pubkey_b64: encode_base64(&key.public()),
        signature_b64: encode_base64(&key.sign(preimage.as_bytes())),
        sealed_at: SEALED_AT.to_owned(),
        signer_note: Some(TEST_NOTE.to_owned()),
        time_anchor: anchor,
    };
    Built {
        text: file_text(&seal),
        preimage,
    }
}

struct RenewalSpec<'a> {
    bundle: &'a str,
    prior: &'a str,
    key: SealKey,
    sealed_at: &'a str,
}

impl RenewalSpec<'_> {
    fn preimage(&self) -> String {
        let summary = compute_root_digest(self.bundle).unwrap();
        build_renewal_preimage(
            &summary.bundle_sha256,
            &summary.root_digest_sha256,
            &seal_file_sha256(self.prior),
            self.key.alg(),
            &compute_key_id(self.key.alg(), &self.key.public()),
            self.sealed_at,
        )
    }

    fn document(&self, anchor: Option<TimeAnchor>, signature: Vec<u8>) -> ArchiveSealRenewal {
        let summary = compute_root_digest(self.bundle).unwrap();
        ArchiveSealRenewal {
            renewal_version: RENEWAL_VERSION.to_owned(),
            bundle_sha256: summary.bundle_sha256,
            root_digest_sha256: summary.root_digest_sha256,
            preimage_version: RENEWAL_PREIMAGE_VERSION.to_owned(),
            prior_seal_sha256: seal_file_sha256(self.prior),
            alg: self.key.alg(),
            key_id: compute_key_id(self.key.alg(), &self.key.public()),
            pubkey_b64: encode_base64(&self.key.public()),
            signature_b64: encode_base64(&signature),
            sealed_at: self.sealed_at.to_owned(),
            signer_note: Some(TEST_NOTE.to_owned()),
            time_anchor: anchor,
        }
    }

    /// Sign and attach an anchor produced from the renewal preimage digest.
    fn build(&self, anchor: impl FnOnce(&[u8; 32]) -> Option<TimeAnchor>) -> Built {
        let preimage = self.preimage();
        let anchor = anchor(&digest_of(&preimage));
        let signature = self.key.sign(preimage.as_bytes());
        Built {
            text: file_text(&self.document(anchor, signature)),
            preimage,
        }
    }
}

// ---------------------------------------------------------------------------
// Transparency log anchors (c2sp.org/tlog-proof@v1)
// ---------------------------------------------------------------------------

const TREE_SIZE: usize = 5;
const OUR_INDEX: usize = 3;

fn node(left: &[u8; 32], right: &[u8; 32]) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update([1u8]);
    hasher.update(left);
    hasher.update(right);
    hasher.finalize().into()
}

fn split_point(n: usize) -> usize {
    let mut k = 1;
    while k * 2 < n {
        k *= 2;
    }
    k
}

fn tree_root(leaves: &[[u8; 32]]) -> [u8; 32] {
    if leaves.len() == 1 {
        return leaves[0];
    }
    let k = split_point(leaves.len());
    node(&tree_root(&leaves[..k]), &tree_root(&leaves[k..]))
}

fn tree_path(leaves: &[[u8; 32]], index: usize) -> Vec<[u8; 32]> {
    if leaves.len() <= 1 {
        return Vec::new();
    }
    let k = split_point(leaves.len());
    if index < k {
        let mut path = tree_path(&leaves[..k], index);
        path.push(tree_root(&leaves[k..]));
        path
    } else {
        let mut path = tree_path(&leaves[k..], index - k);
        path.push(tree_root(&leaves[..k]));
        path
    }
}

#[derive(Clone, Copy)]
enum Line {
    Log(&'static str),
    WitnessEd(u64),
    #[cfg(feature = "pq-seal")]
    WitnessPq(u64),
    ForgedWitnessEd(u64),
}

struct TlogSpec {
    origin: &'static str,
    lines: Vec<Line>,
    index_override: Option<usize>,
    path_flip: bool,
    header: &'static str,
}

impl TlogSpec {
    fn new(lines: Vec<Line>) -> Self {
        Self {
            origin: LOG_ORIGIN,
            lines,
            index_override: None,
            path_flip: false,
            header: "c2sp.org/tlog-proof@v1",
        }
    }
}

fn log_secret(name: &str) -> [u8; 32] {
    seed(&format!("log key {name}"))
}

fn signature_line(name: &str, signature_type: u8, public: &[u8], value: &[u8]) -> String {
    let mut raw = note_key_id(name, signature_type, public).to_vec();
    raw.extend_from_slice(value);
    format!("\u{2014} {name} {}\n", encode_base64(&raw))
}

fn tlog_proof(digest: &[u8; 32], spec: &TlogSpec) -> Vec<u8> {
    let mut leaves: Vec<[u8; 32]> = (0..TREE_SIZE)
        .map(|index| rfc9162_leaf_hash(Sha256::digest(format!("filler entry {index}")).as_slice()))
        .collect();
    leaves[OUR_INDEX] = rfc9162_leaf_hash(digest);
    let root = tree_root(&leaves);
    let mut path = tree_path(&leaves, OUR_INDEX);
    if spec.path_flip {
        path[0][0] ^= 1;
    }
    let text = format!("{}\n{TREE_SIZE}\n{}\n", spec.origin, encode_base64(&root));
    let mut note = format!("{text}\n");
    for line in &spec.lines {
        note.push_str(&match *line {
            Line::Log(name) => {
                let secret = log_secret(name);
                signature_line(
                    name,
                    NOTE_TYPE_ED25519,
                    &ed_public(&secret),
                    &ed_sign(&secret, text.as_bytes()),
                )
            }
            Line::WitnessEd(time) | Line::ForgedWitnessEd(time) => {
                let secret = seed("witness ed25519 key");
                let mut value = time.to_be_bytes().to_vec();
                let mut signature = ed_sign(&secret, &ed25519_cosignature_message(time, &text));
                if matches!(line, Line::ForgedWitnessEd(_)) {
                    signature[0] ^= 1;
                }
                value.extend(signature);
                signature_line(
                    WITNESS_ED,
                    NOTE_TYPE_COSIGNATURE_ED25519,
                    &ed_public(&secret),
                    &value,
                )
            }
            #[cfg(feature = "pq-seal")]
            Line::WitnessPq(time) => {
                use agentciv_archive::time_anchor::{
                    NOTE_TYPE_COSIGNATURE_ML_DSA_44, ml_dsa_44_cosigned_subtree,
                };
                let pq_seed = seed("witness ml-dsa-44 seed");
                let message = ml_dsa_44_cosigned_subtree(
                    WITNESS_PQ,
                    time,
                    spec.origin,
                    TREE_SIZE as u64,
                    &root,
                )
                .unwrap();
                let mut value = time.to_be_bytes().to_vec();
                value.extend(pq::sign_44(&pq_seed, &message));
                signature_line(
                    WITNESS_PQ,
                    NOTE_TYPE_COSIGNATURE_ML_DSA_44,
                    &pq::public_44(&pq_seed),
                    &value,
                )
            }
        });
    }
    let mut proof = format!(
        "{}\nindex {}\n",
        spec.header,
        spec.index_override.unwrap_or(OUR_INDEX)
    );
    for hash in &path {
        proof.push_str(&encode_base64(hash));
        proof.push('\n');
    }
    proof.push('\n');
    proof.push_str(&note);
    proof.into_bytes()
}

fn anchor(
    kind: TimeAnchorKind,
    digest: &[u8; 32],
    observed_at: &str,
    authority: &str,
    proof: &[u8],
) -> TimeAnchor {
    TimeAnchor {
        kind,
        anchored_digest_sha256: hex(digest),
        observed_at: observed_at.to_owned(),
        authority: authority.to_owned(),
        proof_base64: encode_base64(proof),
    }
}

fn tlog_anchor(digest: &[u8; 32], observed_at: &str, spec: &TlogSpec) -> TimeAnchor {
    anchor(
        TimeAnchorKind::TransparencyLogInclusion,
        digest,
        observed_at,
        spec.origin,
        &tlog_proof(digest, spec),
    )
}

fn at(text: &str) -> u64 {
    u64::try_from(secs(text)).unwrap()
}

// ---------------------------------------------------------------------------
// Roughtime anchors (RFC 10049)
// ---------------------------------------------------------------------------

const RADIUS: u32 = 10;

struct RoughtimeSpec {
    nonce: [u8; 32],
    midpoint: u64,
    min_time: u64,
    max_time: u64,
    delegation_signer: &'static str,
    srv_key: &'static str,
    flip_response_signature: bool,
    flip_path: bool,
}

impl RoughtimeSpec {
    fn new(nonce: [u8; 32], midpoint: u64) -> Self {
        Self {
            nonce,
            midpoint,
            min_time: midpoint - 86_400,
            max_time: midpoint + 86_400,
            delegation_signer: "roughtime long-term key",
            srv_key: "roughtime long-term key",
            flip_response_signature: false,
            flip_path: false,
        }
    }
}

fn request_packet(nonce: &[u8; 32], srv_key: &str) -> Vec<u8> {
    let srv = roughtime_srv(&ed_public(&seed(srv_key)));
    encode_roughtime_packet(&encode_roughtime_message(&[
        (roughtime_tag(b"VER"), &1u32.to_le_bytes()),
        (roughtime_tag(b"NONC"), nonce),
        (roughtime_tag(b"TYPE"), &0u32.to_le_bytes()),
        (roughtime_tag(b"SRV"), &srv),
        (roughtime_tag(b"ZZZZ"), &[0u8; 8]),
    ]))
}

fn roughtime_proof(spec: &RoughtimeSpec) -> Vec<u8> {
    let request = request_packet(&spec.nonce, spec.srv_key);
    let other = request_packet(&[0xaa; 32], "roughtime long-term key");
    let other_leaf = roughtime_leaf(&other);
    let root = roughtime_node(&other_leaf, &roughtime_leaf(&request));
    let mut path = other_leaf;
    if spec.flip_path {
        path[0] ^= 1;
    }
    roughtime_proof_in_tree(spec, &root, &path, 1)
}

/// A proof whose signed root, path, and index the caller chose.
fn roughtime_proof_in_tree(
    spec: &RoughtimeSpec,
    root: &[u8; 32],
    path: &[u8],
    index: u32,
) -> Vec<u8> {
    let request = request_packet(&spec.nonce, spec.srv_key);
    let srep = encode_roughtime_message(&[
        (roughtime_tag(b"VER"), &1u32.to_le_bytes()),
        (roughtime_tag(b"RADI"), &RADIUS.to_le_bytes()),
        (roughtime_tag(b"MIDP"), &spec.midpoint.to_le_bytes()),
        (roughtime_tag(b"VERS"), &1u32.to_le_bytes()),
        (roughtime_tag(b"ROOT"), root),
    ]);
    let delegated = seed("roughtime delegated key");
    let dele = encode_roughtime_message(&[
        (roughtime_tag(b"PUBK"), &ed_public(&delegated)),
        (roughtime_tag(b"MINT"), &spec.min_time.to_le_bytes()),
        (roughtime_tag(b"MAXT"), &spec.max_time.to_le_bytes()),
    ]);
    let cert_signature = ed_sign(
        &seed(spec.delegation_signer),
        &[ROUGHTIME_DELEGATION_CONTEXT, &dele].concat(),
    );
    let cert = encode_roughtime_message(&[
        (roughtime_tag(b"SIG"), &cert_signature),
        (roughtime_tag(b"DELE"), &dele),
    ]);
    let mut signature = ed_sign(&delegated, &[ROUGHTIME_RESPONSE_CONTEXT, &srep].concat());
    if spec.flip_response_signature {
        signature[0] ^= 1;
    }
    let response = encode_roughtime_packet(&encode_roughtime_message(&[
        (roughtime_tag(b"SIG"), &signature),
        (roughtime_tag(b"NONC"), &spec.nonce),
        (roughtime_tag(b"TYPE"), &1u32.to_le_bytes()),
        (roughtime_tag(b"PATH"), path),
        (roughtime_tag(b"SREP"), &srep),
        (roughtime_tag(b"CERT"), &cert),
        (roughtime_tag(b"INDX"), &index.to_le_bytes()),
    ]));
    [request, response].concat()
}

fn roughtime_anchor(digest: &[u8; 32], observed_at: &str, spec: &RoughtimeSpec) -> TimeAnchor {
    anchor(
        TimeAnchorKind::Roughtime,
        digest,
        observed_at,
        ROUGHTIME_NAME,
        &roughtime_proof(spec),
    )
}

// ---------------------------------------------------------------------------
// Policies
// ---------------------------------------------------------------------------

fn trust_value() -> Value {
    let mut vkeys = vec![
        Value::from(encode_vkey(
            LOG_ORIGIN,
            NOTE_TYPE_ED25519,
            &ed_public(&log_secret(LOG_ORIGIN)),
        )),
        Value::from(encode_vkey(
            SECOND_LOG,
            NOTE_TYPE_ED25519,
            &ed_public(&log_secret(SECOND_LOG)),
        )),
        Value::from(encode_vkey(
            WITNESS_ED,
            NOTE_TYPE_COSIGNATURE_ED25519,
            &ed_public(&seed("witness ed25519 key")),
        )),
    ];
    // The ML-DSA-44 witness key is listed in every policy; builds without pq-seal ignore its
    // signatures, since they cannot verify them.
    vkeys.push(Value::from(ml_dsa_44_vkey()));
    json!({
        "checkpoint_vkeys": vkeys,
        "roughtime_servers": [{
            "name": ROUGHTIME_NAME,
            "public_key_b64": encode_base64(&ed_public(&seed("roughtime long-term key"))),
        }],
    })
}

/// The ML-DSA-44 witness vkey. Recorded from the vectors in builds without `pq-seal`.
fn ml_dsa_44_vkey() -> String {
    #[cfg(feature = "pq-seal")]
    {
        encode_vkey(
            WITNESS_PQ,
            agentciv_archive::time_anchor::NOTE_TYPE_COSIGNATURE_ML_DSA_44,
            &pq::public_44(&seed("witness ml-dsa-44 seed")),
        )
    }
    #[cfg(not(feature = "pq-seal"))]
    {
        recorded()["keys"]["witness_ml_dsa_44"]["vkey"]
            .as_str()
            .expect("recorded ML-DSA-44 witness vkey")
            .to_owned()
    }
}

fn policy(weak: &[(&str, &str)], evaluation_time: &str) -> Value {
    json!({
        "policy_version": "agentciv-archive-seal-policy/0.1-draft",
        "evaluation_time": evaluation_time,
        "weak_algorithms": weak.iter().map(|(alg, when)| json!({"alg": alg, "weak_after": when})).collect::<Vec<_>>(),
        "time_anchor_trust": trust_value(),
    })
}

// ---------------------------------------------------------------------------
// Cases
// ---------------------------------------------------------------------------

struct Case {
    id: &'static str,
    requires: Option<&'static str>,
    description: &'static str,
    policy: Value,
    files: Vec<String>,
    expected: Value,
}

fn link(status: &str, by: Option<usize>, failure: Option<&str>, anchor: &str) -> Value {
    json!({"policy_status": status, "protected_by_link": by, "policy_failure": failure,
        "time_anchor_verification": anchor})
}

fn report(satisfied: bool, links: Vec<Value>) -> Value {
    json!({"policy_satisfied": satisfied, "links": links})
}

fn error(code: SealError, link_index: usize) -> Value {
    json!({"error": code.code(), "error_link": link_index})
}

fn case(
    id: &'static str,
    requires: Option<&'static str>,
    description: &'static str,
    policy: Value,
    files: Vec<String>,
    expected: Value,
) -> Case {
    Case {
        id,
        requires,
        description,
        policy,
        files,
        expected,
    }
}

fn renew_ed<'a>(bundle: &'a str, prior: &'a str) -> RenewalSpec<'a> {
    RenewalSpec {
        bundle,
        prior,
        key: RENEW_KEY,
        sealed_at: RENEWED_AT,
    }
}

fn standard_tlog(time: &str) -> TlogSpec {
    TlogSpec::new(vec![Line::Log(LOG_ORIGIN), Line::WitnessEd(at(time))])
}

fn chain_cases() -> Vec<Case> {
    let bundle = bundle();
    let no_weak = policy(&[], EVALUATED);
    let ed_weak = policy(&[("ed25519", WEAK_ED25519)], EVALUATED);
    let seal = make_seal(&bundle, SEAL_KEY, None);
    let renew = |prior| renew_ed(&bundle, prior);
    let tlog_renewal = renew(&seal.text)
        .build(|digest| Some(tlog_anchor(digest, RENEWED_AT, &standard_tlog(RENEWED_AT))));
    let plain_renewal = renew(&seal.text).build(|_| None);
    let second_renewal = RenewalSpec {
        sealed_at: "2027-06-01T00:00:00Z",
        ..renew(&plain_renewal.text)
    }
    .build(|_| None);

    let mut cases = vec![
        case(
            "ed25519-renewal-with-tlog-anchor-no-weak-algorithms",
            None,
            "Ed25519 seal renewed under Ed25519 with a transparency log anchor (log signature and an Ed25519 witness cosignature). No algorithm is weak, so every link passes.",
            no_weak.clone(),
            vec![seal.text.clone(), tlog_renewal.text.clone()],
            report(
                true,
                vec![
                    link(POLICY_NOT_WEAK, None, None, "not_present"),
                    link(POLICY_NOT_WEAK, None, None, "verified"),
                ],
            ),
        ),
        case(
            "ed25519-weak-and-ed25519-anchor-cannot-rescue",
            None,
            "The same chain with ed25519 weak from 2030. The renewal anchor is itself Ed25519-signed, so its time no longer counts: neither link is protected. This is the honest limit of Ed25519-only time evidence.",
            ed_weak.clone(),
            vec![seal.text.clone(), tlog_renewal.text.clone()],
            report(
                false,
                vec![
                    link(
                        POLICY_UNPROTECTED,
                        None,
                        Some(FAILURE_ANCHOR_ALGORITHM_WEAK),
                        "not_present",
                    ),
                    link(
                        POLICY_UNPROTECTED,
                        None,
                        Some(FAILURE_NO_LATER_RENEWAL),
                        "verified",
                    ),
                ],
            ),
        ),
        case(
            "weak-date-after-evaluation-time",
            None,
            "ed25519 is marked weak only from 2032, after the 2031 evaluation time, so it is not yet weak.",
            policy(&[("ed25519", "2032-01-01T00:00:00Z")], EVALUATED),
            vec![seal.text.clone(), tlog_renewal.text.clone()],
            report(
                true,
                vec![
                    link(POLICY_NOT_WEAK, None, None, "not_present"),
                    link(POLICY_NOT_WEAK, None, None, "verified"),
                ],
            ),
        ),
        case(
            "renewal-with-signer-claimed-time-only",
            None,
            "A renewal without a time anchor. Its sealed_at is the renewer's claim and never counts as time evidence.",
            ed_weak.clone(),
            vec![seal.text.clone(), plain_renewal.text.clone()],
            report(
                false,
                vec![
                    link(
                        POLICY_UNPROTECTED,
                        None,
                        Some(FAILURE_NOT_ANCHORED),
                        "not_present",
                    ),
                    link(
                        POLICY_UNPROTECTED,
                        None,
                        Some(FAILURE_NO_LATER_RENEWAL),
                        "not_present",
                    ),
                ],
            ),
        ),
        case(
            "two-renewals-without-anchors",
            None,
            "A three-link chain verifies structurally and cryptographically; with no weak algorithm it passes.",
            no_weak.clone(),
            vec![
                seal.text.clone(),
                plain_renewal.text.clone(),
                second_renewal.text.clone(),
            ],
            report(
                true,
                vec![
                    link(POLICY_NOT_WEAK, None, None, "not_present"),
                    link(POLICY_NOT_WEAK, None, None, "not_present"),
                    link(POLICY_NOT_WEAK, None, None, "not_present"),
                ],
            ),
        ),
        case(
            "roughtime-anchored-renewal",
            None,
            "A renewal anchored by an RFC 10049 Roughtime response whose nonce is the renewal preimage digest.",
            no_weak.clone(),
            vec![
                seal.text.clone(),
                renew(&seal.text)
                    .build(|digest| {
                        Some(roughtime_anchor(
                            digest,
                            RENEWED_AT,
                            &RoughtimeSpec::new(*digest, at(RENEWED_AT)),
                        ))
                    })
                    .text,
            ],
            report(
                true,
                vec![
                    link(POLICY_NOT_WEAK, None, None, "not_present"),
                    link(POLICY_NOT_WEAK, None, None, "verified"),
                ],
            ),
        ),
        case(
            "untrusted-anchor-authority-is-reported-not-trusted",
            None,
            "A renewal anchored in a log the policy does not trust. The chain verifies, the anchor is reported as authority_untrusted, and its time does not count.",
            ed_weak.clone(),
            vec![
                seal.text.clone(),
                renew(&seal.text)
                    .build(|digest| {
                        let mut spec = standard_tlog(RENEWED_AT);
                        spec.origin = UNKNOWN_LOG;
                        spec.lines = vec![Line::Log(UNKNOWN_LOG), Line::WitnessEd(at(RENEWED_AT))];
                        Some(tlog_anchor(digest, RENEWED_AT, &spec))
                    })
                    .text,
            ],
            report(
                false,
                vec![
                    link(
                        POLICY_UNPROTECTED,
                        None,
                        Some(FAILURE_NOT_ANCHORED),
                        "not_present",
                    ),
                    link(
                        POLICY_UNPROTECTED,
                        None,
                        Some(FAILURE_NO_LATER_RENEWAL),
                        "authority_untrusted",
                    ),
                ],
            ),
        ),
        case(
            "rfc3161-anchor-is-structural-only",
            None,
            "An rfc3161_tsa anchor is bound to the preimage digest but never verified cryptographically here.",
            no_weak.clone(),
            vec![
                seal.text.clone(),
                renew(&seal.text)
                    .build(|digest| {
                        Some(anchor(
                            TimeAnchorKind::Rfc3161Tsa,
                            digest,
                            RENEWED_AT,
                            "tsa.example",
                            b"opaque timestamp token",
                        ))
                    })
                    .text,
            ],
            report(
                true,
                vec![
                    link(POLICY_NOT_WEAK, None, None, "not_present"),
                    link(POLICY_NOT_WEAK, None, None, "kind_unsupported"),
                ],
            ),
        ),
    ];

    // ---- Chain failures ----
    let compact: Value = serde_json::from_str(&seal.text).unwrap();
    let compact_text = serde_json::to_string(&compact).unwrap();
    let not_exact = renew(&compact_text).build(|_| None);
    let other_bundle = format!("{bundle}\n");
    let over_other_bundle = RenewalSpec {
        bundle: &other_bundle,
        ..renew(&seal.text)
    }
    .build(|_| None);
    let wrong_root = {
        let spec = renew(&seal.text);
        let mut document = spec.document(None, Vec::new());
        document.root_digest_sha256 = "0".repeat(64);
        let preimage = build_renewal_preimage(
            &document.bundle_sha256,
            &document.root_digest_sha256,
            &document.prior_seal_sha256,
            document.alg,
            &document.key_id,
            &document.sealed_at,
        );
        document.signature_b64 = encode_base64(&spec.key.sign(preimage.as_bytes()));
        file_text(&document)
    };
    let flipped = {
        let spec = renew(&seal.text);
        let mut signature = spec.key.sign(spec.preimage().as_bytes());
        signature[0] ^= 1;
        file_text(&spec.document(None, signature))
    };
    let wrong_digest_anchor = renew(&seal.text).build(|_| {
        let other = digest_of(&seal.preimage);
        Some(tlog_anchor(&other, RENEWED_AT, &standard_tlog(RENEWED_AT)))
    });
    let forged = renew(&seal.text).build(|digest| {
        Some(tlog_anchor(
            digest,
            RENEWED_AT,
            &TlogSpec::new(vec![
                Line::Log(LOG_ORIGIN),
                Line::ForgedWitnessEd(at(RENEWED_AT)),
            ]),
        ))
    });
    let seal_with_bad_inclusion = make_seal(
        &bundle,
        SEAL_KEY,
        Some({
            let mut spec = standard_tlog(SEALED_AT);
            spec.path_flip = true;
            tlog_anchor(&digest_of(&seal.preimage), SEALED_AT, &spec)
        }),
    );
    let unknown_field = {
        let mut value: Value = serde_json::from_str(&plain_renewal.text).unwrap();
        value["renewal_reason"] = Value::from("unexpected");
        file_text(&value)
    };
    cases.extend([
        case(
            "renewal-prior-is-not-the-exact-seal-bytes",
            None,
            "The renewal commits to SHA-256 of the seal re-serialized as compact JSON, not to the exact seal file bytes supplied.",
            no_weak.clone(),
            vec![seal.text.clone(), not_exact.text],
            error(SealError::RenewalPriorSealMismatch, 1),
        ),
        case(
            "broken-chain-missing-middle-link",
            None,
            "The second renewal is supplied without the first renewal it names.",
            no_weak.clone(),
            vec![seal.text.clone(), second_renewal.text.clone()],
            error(SealError::RenewalPriorSealMismatch, 1),
        ),
        case(
            "links-out-of-order",
            None,
            "Both renewals are present but in the wrong order.",
            no_weak.clone(),
            vec![seal.text.clone(), second_renewal.text.clone(), plain_renewal.text.clone()],
            error(SealError::RenewalPriorSealMismatch, 1),
        ),
        case(
            "repeated-link-is-a-cycle",
            None,
            "The same renewal file appears twice. A hash-linked chain can only revisit a link by repeating exact bytes, which is rejected as a cycle.",
            no_weak.clone(),
            vec![seal.text.clone(), plain_renewal.text.clone(), plain_renewal.text.clone()],
            error(SealError::RenewalChainCycle, 2),
        ),
        case(
            "renewal-over-a-different-bundle",
            None,
            "The renewal is validly signed but names the digests of a different bundle (one extra trailing newline).",
            no_weak.clone(),
            vec![seal.text.clone(), over_other_bundle.text],
            error(SealError::BundleDigestMismatch, 1),
        ),
        case(
            "renewal-with-wrong-root-digest",
            None,
            "The renewal names the right bundle bytes but a different root digest.",
            no_weak.clone(),
            vec![seal.text.clone(), wrong_root],
            error(SealError::RootDigestMismatch, 1),
        ),
        case(
            "renewal-signature-bit-flip",
            None,
            "Bit 0 of the renewal signature is flipped.",
            no_weak.clone(),
            vec![seal.text.clone(), flipped],
            error(SealError::CryptographicVerificationFailed, 1),
        ),
        case(
            "renewal-anchor-bound-to-the-prior-preimage",
            None,
            "The renewal's anchor names the original seal preimage digest instead of the renewal preimage digest.",
            no_weak.clone(),
            vec![seal.text.clone(), wrong_digest_anchor.text],
            error(SealError::TimeAnchorDigestMismatch, 1),
        ),
        case(
            "renewal-anchor-with-forged-trusted-cosignature",
            None,
            "A trusted witness cosignature line does not verify, so the whole checkpoint is rejected.",
            no_weak.clone(),
            vec![seal.text.clone(), forged.text],
            error(SealError::TimeAnchorSignatureInvalid, 1),
        ),
        case(
            "seal-anchor-with-altered-inclusion-proof",
            None,
            "The original seal carries a transparency log anchor whose first inclusion proof hash is altered.",
            no_weak.clone(),
            vec![seal_with_bad_inclusion.text],
            error(SealError::TimeAnchorInclusionInvalid, 0),
        ),
        case(
            "renewal-with-unknown-field",
            None,
            "Renewal documents reject unknown fields.",
            no_weak,
            vec![seal.text.clone(), unknown_field],
            error(SealError::InvalidRenewalSchema, 1),
        ),
    ]);
    #[cfg(feature = "pq-seal")]
    cases.extend(pq_chain_cases(&bundle, &seal));
    cases
}

#[cfg(feature = "pq-seal")]
fn pq_chain_cases(bundle: &str, seal: &Built) -> Vec<Case> {
    let ed_weak = policy(&[("ed25519", WEAK_ED25519)], EVALUATED);
    fn composite_spec<'a>(bundle: &'a str, prior: &'a str, sealed_at: &'a str) -> RenewalSpec<'a> {
        RenewalSpec {
            bundle,
            prior,
            key: RENEW_COMPOSITE,
            sealed_at,
        }
    }
    let composite = |prior, sealed_at| composite_spec(bundle, prior, sealed_at);
    let full_tlog = |time: &str| {
        TlogSpec::new(vec![
            Line::Log(LOG_ORIGIN),
            Line::WitnessEd(at(time)),
            Line::WitnessPq(at(time)),
        ])
    };
    let accepted = composite(&seal.text, RENEWED_AT)
        .build(|digest| Some(tlog_anchor(digest, RENEWED_AT, &full_tlog(RENEWED_AT))));
    let late = composite(&seal.text, LATE)
        .build(|digest| Some(tlog_anchor(digest, LATE, &full_tlog(LATE))));

    let ml_seal = make_seal(bundle, SEAL_ML_KEY, None);
    let weak_renewal = RenewalSpec {
        bundle,
        prior: &ml_seal.text,
        key: RENEW_KEY,
        sealed_at: EVALUATED,
    }
    .build(|digest| {
        Some(tlog_anchor(
            digest,
            EVALUATED,
            &TlogSpec::new(vec![Line::Log(LOG_ORIGIN), Line::WitnessPq(at(EVALUATED))]),
        ))
    });

    let roughtime_first = composite(&seal.text, RENEWED_AT).build(|digest| {
        Some(roughtime_anchor(
            digest,
            RENEWED_AT,
            &RoughtimeSpec::new(*digest, at(RENEWED_AT)),
        ))
    });
    let pq_second = composite(&roughtime_first.text, "2028-01-01T00:00:00Z").build(|digest| {
        Some(tlog_anchor(
            digest,
            "2028-01-01T00:00:00Z",
            &TlogSpec::new(vec![
                Line::Log(LOG_ORIGIN),
                Line::WitnessPq(at("2028-01-01T00:00:00Z")),
            ]),
        ))
    });

    vec![
        case(
            "acceptance-ed25519-seal-renewed-before-ed25519-became-weak",
            Some(PQ),
            "Issue 194 acceptance: an Ed25519 seal, renewed in 2027 under ed25519+ml-dsa-65 with a transparency log anchor carrying an ML-DSA-44 witness cosignature. With ed25519 weak from 2030 and evaluation in 2031, the original seal still counts through the renewal.",
            ed_weak.clone(),
            vec![seal.text.clone(), accepted.text],
            report(
                true,
                vec![
                    link(POLICY_PROTECTED, Some(1), None, "not_present"),
                    link(POLICY_NOT_WEAK, None, None, "verified"),
                ],
            ),
        ),
        case(
            "renewal-after-the-weak-date",
            Some(PQ),
            "The same renewal made in mid 2030, after ed25519 became weak. It does not protect the original seal.",
            ed_weak.clone(),
            vec![seal.text.clone(), late.text],
            report(
                false,
                vec![
                    link(
                        POLICY_UNPROTECTED,
                        None,
                        Some(FAILURE_AFTER_WEAK_DATE),
                        "not_present",
                    ),
                    link(POLICY_NOT_WEAK, None, None, "verified"),
                ],
            ),
        ),
        case(
            "weak-renewal-algorithm-does-not-rescue",
            Some(PQ),
            "An ML-DSA-65 seal (weak from 2035) renewed in 2031 under ed25519, which was already weak from 2030. The ML-DSA-44 anchor time is trustworthy, but the renewal algorithm was weak when used.",
            policy(
                &[
                    ("ed25519", WEAK_ED25519),
                    ("ml-dsa-65", "2035-01-01T00:00:00Z"),
                ],
                "2036-01-01T00:00:00Z",
            ),
            vec![ml_seal.text, weak_renewal.text],
            report(
                false,
                vec![
                    link(
                        POLICY_UNPROTECTED,
                        None,
                        Some(FAILURE_RENEWAL_ALGORITHM_WEAK),
                        "not_present",
                    ),
                    link(
                        POLICY_UNPROTECTED,
                        None,
                        Some(FAILURE_NO_LATER_RENEWAL),
                        "verified",
                    ),
                ],
            ),
        ),
        case(
            "ed25519-anchor-covered-by-a-later-pq-anchored-renewal",
            Some(PQ),
            "The first renewal's Roughtime anchor is Ed25519-signed. A second renewal, anchored in 2028 by an ML-DSA-44 witness, commits to the first renewal's bytes including that anchor, so the 2027 Roughtime time still counts after ed25519 becomes weak.",
            ed_weak,
            vec![seal.text.clone(), roughtime_first.text, pq_second.text],
            report(
                true,
                vec![
                    link(POLICY_PROTECTED, Some(1), None, "not_present"),
                    link(POLICY_NOT_WEAK, None, None, "verified"),
                    link(POLICY_NOT_WEAK, None, None, "verified"),
                ],
            ),
        ),
    ]
}

struct AnchorCase {
    id: &'static str,
    requires: Option<&'static str>,
    description: &'static str,
    seal: String,
    status: &'static str,
    error: Option<SealError>,
    attested: Vec<(&'static str, &'static str, String)>,
}

fn ok(
    id: &'static str,
    description: &'static str,
    seal: String,
    attested: Vec<(&'static str, &'static str, String)>,
) -> AnchorCase {
    AnchorCase {
        id,
        requires: None,
        description,
        seal,
        status: "verified",
        error: None,
        attested,
    }
}

fn fail(
    id: &'static str,
    description: &'static str,
    seal: String,
    status: &'static str,
    error: SealError,
) -> AnchorCase {
    AnchorCase {
        id,
        requires: None,
        description,
        seal,
        status,
        error: Some(error),
        attested: Vec::new(),
    }
}

fn anchor_cases() -> Vec<AnchorCase> {
    let bundle = bundle();
    let preimage = seal_preimage(&bundle, SEAL_KEY);
    let digest = digest_of(&preimage);
    let sealed = |anchor: TimeAnchor| make_seal(&bundle, SEAL_KEY, Some(anchor)).text;
    let tlog = |spec: TlogSpec, observed: &str| sealed(tlog_anchor(&digest, observed, &spec));
    let rough =
        |spec: RoughtimeSpec, observed: &str| sealed(roughtime_anchor(&digest, observed, &spec));
    let midpoint = at(RENEWED_AT);
    let bound = format_utc_seconds(secs(RENEWED_AT) + i64::from(RADIUS)).unwrap();
    #[allow(unused_mut)]
    let mut cases = vec![
        ok(
            "tlog-anchor-verified",
            "Log signature plus a timestamped Ed25519 witness cosignature over a checkpoint that includes the preimage digest.",
            tlog(standard_tlog(RENEWED_AT), RENEWED_AT),
            vec![(WITNESS_ED, "ed25519", RENEWED_AT.to_owned())],
        ),
        ok(
            "roughtime-anchor-verified",
            "RFC 10049 request with NONC = preimage digest and the server's signed response; the attested bound is MIDP + RADI.",
            rough(RoughtimeSpec::new(digest, midpoint), RENEWED_AT),
            vec![(ROUGHTIME_NAME, "ed25519", bound)],
        ),
        fail(
            "tlog-log-signature-missing",
            "Only the witness signed; nothing authenticates the log origin.",
            tlog(TlogSpec::new(vec![Line::WitnessEd(midpoint)]), RENEWED_AT),
            "failed",
            SealError::TimeAnchorLogUnauthenticated,
        ),
        fail(
            "tlog-no-timestamped-cosignature",
            "Only the log signed. Ed25519 log signatures carry no time, so there is no time evidence.",
            tlog(TlogSpec::new(vec![Line::Log(LOG_ORIGIN)]), RENEWED_AT),
            "failed",
            SealError::TimeAnchorNotTimestamped,
        ),
        fail(
            "tlog-observed-at-not-an-attested-time",
            "observed_at does not equal any verified cosignature timestamp.",
            tlog(standard_tlog(RENEWED_AT), "2027-01-02T00:00:00Z"),
            "failed",
            SealError::TimeAnchorTimeMismatch,
        ),
        fail(
            "tlog-origin-differs-from-authority",
            "The anchor names a trusted log, but the checkpoint is from another origin.",
            sealed(anchor(
                TimeAnchorKind::TransparencyLogInclusion,
                &digest,
                RENEWED_AT,
                SECOND_LOG,
                &tlog_proof(&digest, &standard_tlog(RENEWED_AT)),
            )),
            "failed",
            SealError::TimeAnchorAuthorityMismatch,
        ),
        fail(
            "tlog-wrong-leaf-index",
            "The proof claims index 2 instead of 3.",
            tlog(
                TlogSpec {
                    index_override: Some(2),
                    ..standard_tlog(RENEWED_AT)
                },
                RENEWED_AT,
            ),
            "failed",
            SealError::TimeAnchorInclusionInvalid,
        ),
        fail(
            "tlog-proof-wrong-header",
            "The proof does not start with c2sp.org/tlog-proof@v1.",
            tlog(
                TlogSpec {
                    header: "c2sp.org/tlog-proof@v2",
                    ..standard_tlog(RENEWED_AT)
                },
                RENEWED_AT,
            ),
            "failed",
            SealError::TimeAnchorProofMalformed,
        ),
        fail(
            "tlog-forged-trusted-cosignature",
            "A trusted witness line fails to verify; the note is rejected.",
            tlog(
                TlogSpec::new(vec![Line::Log(LOG_ORIGIN), Line::ForgedWitnessEd(midpoint)]),
                RENEWED_AT,
            ),
            "failed",
            SealError::TimeAnchorSignatureInvalid,
        ),
        fail(
            "tlog-untrusted-authority",
            "The anchor's log is not in the policy. This is reported, not an error.",
            tlog(
                TlogSpec {
                    origin: UNKNOWN_LOG,
                    ..TlogSpec::new(vec![Line::Log(UNKNOWN_LOG), Line::WitnessEd(midpoint)])
                },
                RENEWED_AT,
            ),
            "authority_untrusted",
            SealError::TimeAnchorAuthorityUntrusted,
        ),
        fail(
            "roughtime-nonce-for-another-digest",
            "The Roughtime request nonce is not the preimage digest.",
            rough(RoughtimeSpec::new([7u8; 32], midpoint), RENEWED_AT),
            "failed",
            SealError::TimeAnchorNonceMismatch,
        ),
        fail(
            "roughtime-delegation-signed-by-another-key",
            "The delegation certificate is signed by a key other than the trusted long-term key.",
            rough(
                RoughtimeSpec {
                    delegation_signer: "roughtime other key",
                    ..RoughtimeSpec::new(digest, midpoint)
                },
                RENEWED_AT,
            ),
            "failed",
            SealError::TimeAnchorDelegationInvalid,
        ),
        fail(
            "roughtime-midpoint-outside-delegation",
            "MIDP is after the delegated key's MAXT.",
            rough(
                RoughtimeSpec {
                    max_time: midpoint - 1,
                    ..RoughtimeSpec::new(digest, midpoint)
                },
                RENEWED_AT,
            ),
            "failed",
            SealError::TimeAnchorDelegationInvalid,
        ),
        fail(
            "roughtime-response-signature-altered",
            "Bit 0 of the SREP signature is flipped.",
            rough(
                RoughtimeSpec {
                    flip_response_signature: true,
                    ..RoughtimeSpec::new(digest, midpoint)
                },
                RENEWED_AT,
            ),
            "failed",
            SealError::TimeAnchorSignatureInvalid,
        ),
        fail(
            "roughtime-merkle-path-altered",
            "The PATH sibling hash is altered, so the request leaf does not reach ROOT.",
            rough(
                RoughtimeSpec {
                    flip_path: true,
                    ..RoughtimeSpec::new(digest, midpoint)
                },
                RENEWED_AT,
            ),
            "failed",
            SealError::TimeAnchorInclusionInvalid,
        ),
        fail(
            "roughtime-srv-names-another-key",
            "The request SRV tag names a different long-term key.",
            rough(
                RoughtimeSpec {
                    srv_key: "roughtime other key",
                    ..RoughtimeSpec::new(digest, midpoint)
                },
                RENEWED_AT,
            ),
            "failed",
            SealError::TimeAnchorAuthorityMismatch,
        ),
        fail(
            "roughtime-observed-at-not-midpoint",
            "observed_at must equal the signed MIDP.",
            rough(RoughtimeSpec::new(digest, midpoint), "2027-01-01T00:00:10Z"),
            "failed",
            SealError::TimeAnchorTimeMismatch,
        ),
        fail(
            "rfc3161-is-not-verified",
            "rfc3161_tsa anchors are structural and digest binding only. This is reported, not an error.",
            sealed(anchor(
                TimeAnchorKind::Rfc3161Tsa,
                &digest,
                RENEWED_AT,
                "tsa.example",
                b"opaque timestamp token",
            )),
            "kind_unsupported",
            SealError::TimeAnchorKindUnsupported,
        ),
    ];
    #[cfg(feature = "pq-seal")]
    cases.push(AnchorCase {
        id: "tlog-ml-dsa-44-cosignature-verified",
        requires: Some(PQ),
        description: "A timestamped ML-DSA-44 checkpoint cosignature (signature type 0x06) over the CosignedSubtree structure.",
        seal: tlog(
            TlogSpec::new(vec![Line::Log(LOG_ORIGIN), Line::WitnessPq(midpoint)]),
            RENEWED_AT,
        ),
        status: "verified",
        error: None,
        attested: vec![(WITNESS_PQ, "ml-dsa-44", RENEWED_AT.to_owned())],
    });
    cases
}

// ---------------------------------------------------------------------------
// Vector file
// ---------------------------------------------------------------------------

fn recorded() -> Value {
    serde_json::from_str(VECTORS).expect("parse archive-seal-renewal-vectors.json")
}

fn keys_value() -> Value {
    #[allow(unused_mut)]
    let mut keys = Map::new();
    keys.insert("seal_ed25519".into(), SEAL_KEY.describe());
    keys.insert("renewal_ed25519".into(), RENEW_KEY.describe());
    for name in [LOG_ORIGIN, SECOND_LOG] {
        keys.insert(
            format!("log {name}"),
            json!({"derivation": format!("ed25519_secret = SHA-256(ASCII {:?})", label(&format!("log key {name}"))),
                "vkey": encode_vkey(name, NOTE_TYPE_ED25519, &ed_public(&log_secret(name)))}),
        );
    }
    keys.insert(
        "witness_ed25519".into(),
        json!({"derivation": format!("ed25519_secret = SHA-256(ASCII {:?})", label("witness ed25519 key")),
            "vkey": encode_vkey(WITNESS_ED, NOTE_TYPE_COSIGNATURE_ED25519, &ed_public(&seed("witness ed25519 key")))}),
    );
    keys.insert(
        "witness_ml_dsa_44".into(),
        json!({"derivation": format!("ml_dsa_44_seed_xi = SHA-256(ASCII {:?})", label("witness ml-dsa-44 seed")),
            "vkey": ml_dsa_44_vkey()}),
    );
    keys.insert(
        "roughtime".into(),
        json!({"name": ROUGHTIME_NAME,
            "long_term_derivation": format!("ed25519_secret = SHA-256(ASCII {:?})", label("roughtime long-term key")),
            "delegated_derivation": format!("ed25519_secret = SHA-256(ASCII {:?})", label("roughtime delegated key")),
            "public_key_b64": encode_base64(&ed_public(&seed("roughtime long-term key")))}),
    );
    #[cfg(feature = "pq-seal")]
    {
        keys.insert("seal_ml_dsa_65".into(), SEAL_ML_KEY.describe());
        keys.insert("renewal_composite".into(), RENEW_COMPOSITE.describe());
    }
    Value::Object(keys)
}

fn chain_case_value(case: &Case) -> Value {
    json!({
        "id": case.id,
        "requires_feature": case.requires,
        "description": case.description,
        "policy": case.policy,
        "files": case.files,
        "expected": case.expected,
    })
}

fn anchor_case_value(case: &AnchorCase) -> Value {
    json!({
        "id": case.id,
        "requires_feature": case.requires,
        "description": case.description,
        "seal": case.seal,
        "expected_time_anchor_verification": case.status,
        "expected_error": case.error.map(SealError::code),
        "expected_attestations": case.attested.iter().map(|(signer, alg, time)| json!({"signer": signer, "algorithm": alg, "existed_no_later_than": time})).collect::<Vec<_>>(),
    })
}

fn notes() -> Value {
    json!([
        "Real test vectors for archive seal renewal chains (agentciv-archive-seal-renewal/0.1-draft), the caller-supplied seal policy (agentciv-archive-seal-policy/0.1-draft), and cryptographic time anchors, over the positive bundle fixture conformance/fixtures/valid/archive-bundle.json (LF line endings).",
        "Every key is a public test key derived from a fixed ASCII label with SHA-256. Anyone can sign with these keys, so nothing made with them proves who made it. Never use them for real records.",
        "Files are exact file texts. A renewal's prior_seal_sha256 is SHA-256 of the previous file's exact bytes, so any reformatting breaks the chain.",
        "transparency_log_inclusion proofs are c2sp.org/tlog-proof@v1 text. The logged entry is the 32 raw bytes of SHA-256(preimage) and its RFC 9162 leaf hash is SHA-256(0x00 || entry). The tree has 5 entries and the anchored entry is at index 3; the others are SHA-256 of ASCII 'filler entry N'. Signature lines begin with U+2014 EM DASH and a space, as c2sp.org/signed-note requires.",
        "roughtime proofs are an RFC 10049 request packet followed by the response packet. The request NONC is the 32 raw bytes of SHA-256(preimage). The response Merkle tree has two requests: a filler request with nonce 0xaa repeated at index 0 and the anchored request at index 1.",
        "Chain cases list expected policy_satisfied and per-link policy_status, protected_by_link, policy_failure, and time_anchor_verification, or an expected error code with error_link (0 is the original seal). Cases with requires_feature = pq-seal need ML-DSA-65 seals or ML-DSA-44 cosignatures.",
        "Builds without pq-seal ignore trusted ML-DSA-44 cosignature lines because they cannot verify them, so such a line contributes no time there.",
        "Generated and checked by tools/agentciv-archive/tests/seal_renewal.rs. Regenerate with AGENTCIV_WRITE_SEAL_RENEWAL_VECTORS=1 cargo test -p agentciv-archive --features pq-seal --test seal_renewal; the RFC 10049 section is preserved verbatim.",
        "A verified anchor shows that the anchored preimage digest existed no later than each attested time, given trust in the listed keys. It does not show when a signature was made, identity, truth, or authority."
    ])
}

fn filtered(values: &[Value]) -> Vec<Value> {
    values
        .iter()
        .filter(|value| PQ_SEAL_ENABLED || value["requires_feature"].is_null())
        .cloned()
        .collect()
}

#[test]
fn recorded_vectors_regenerate_byte_for_byte_from_fixed_seeds() {
    let chains: Vec<Value> = chain_cases().iter().map(chain_case_value).collect();
    let anchors: Vec<Value> = anchor_cases().iter().map(anchor_case_value).collect();
    let mut file = recorded();
    if std::env::var_os("AGENTCIV_WRITE_SEAL_RENEWAL_VECTORS").is_some() {
        if !PQ_SEAL_ENABLED {
            panic!("write vectors with --features pq-seal");
        }
        file["notes"] = notes();
        file["keys"] = keys_value();
        file["chain_cases"] = Value::Array(chains.clone());
        file["anchor_cases"] = Value::Array(anchors.clone());
        let mut responses = file["rfc10049_erratum_9238"]["responses"]
            .as_array()
            .unwrap()
            .clone();
        for response in &mut responses {
            let (midpoint, radius) = verify_kat(response).unwrap();
            response["expected_midpoint"] = Value::from(midpoint);
            response["expected_radius"] = Value::from(radius);
        }
        file["rfc10049_erratum_9238"]["responses"] = Value::Array(responses);
        if let Some(map) = file.as_object_mut() {
            map.remove("policies");
        }
        fs::write(VECTORS_PATH, file_text(&file)).unwrap();
    }
    assert_eq!(file["format"], FORMAT);
    assert_eq!(file["notes"], notes());
    if PQ_SEAL_ENABLED {
        assert_eq!(file["keys"], keys_value());
    }
    assert_eq!(filtered(file["chain_cases"].as_array().unwrap()), chains);
    assert_eq!(filtered(file["anchor_cases"].as_array().unwrap()), anchors);
}

// ---------------------------------------------------------------------------
// Behaviour checks against the recorded vectors
// ---------------------------------------------------------------------------

fn run_chain(
    case: &Value,
) -> Result<agentciv_archive::SealChainReport, agentciv_archive::ChainError> {
    let policy = parse_seal_policy(&case["policy"].to_string()).unwrap();
    let files: Vec<&str> = case["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|file| file.as_str().unwrap())
        .collect();
    verify_seal_chain(
        &bundle(),
        files[0],
        &files[1..],
        &policy,
        policy.evaluation_time.unwrap(),
        &DefaultSealVerifier,
    )
}

#[test]
fn recorded_chain_cases_produce_their_expected_outcomes() {
    let file = recorded();
    let cases = filtered(file["chain_cases"].as_array().unwrap());
    assert!(cases.len() >= 19, "{}", cases.len());
    for case in &cases {
        let id = &case["id"];
        let expected = &case["expected"];
        match run_chain(case) {
            Ok(report) => {
                assert!(expected["error"].is_null(), "{id}: expected an error");
                assert_eq!(
                    report.policy_satisfied, expected["policy_satisfied"],
                    "{id}"
                );
                assert!(report.chain_verified);
                assert!(!report.authority_transferred);
                assert_eq!(report.chain_length, report.links.len());
                let links = expected["links"].as_array().unwrap();
                assert_eq!(report.links.len(), links.len(), "{id}");
                for (actual, wanted) in report.links.iter().zip(links) {
                    assert_eq!(actual.policy_status, wanted["policy_status"], "{id}");
                    assert_eq!(
                        actual
                            .protected_by_link
                            .map(Value::from)
                            .unwrap_or(Value::Null),
                        wanted["protected_by_link"],
                        "{id}"
                    );
                    assert_eq!(
                        actual
                            .policy_failure
                            .clone()
                            .map(Value::from)
                            .unwrap_or(Value::Null),
                        wanted["policy_failure"],
                        "{id}"
                    );
                    assert_eq!(
                        actual.time_anchor_verification, wanted["time_anchor_verification"],
                        "{id}"
                    );
                    assert_eq!(
                        actual.time_basis,
                        if actual.time_anchor_verification == "verified" {
                            "verified_time_anchor"
                        } else {
                            "signer_claimed"
                        }
                    );
                    assert!(actual.cryptographic_signature_verified);
                }
                assert_eq!(report.links[0].kind, "seal");
                assert!(report.links[0].prior_seal_sha256.is_none());
                for pair in report.links.windows(2) {
                    assert_eq!(pair[1].kind, "renewal");
                    assert_eq!(
                        pair[1].prior_seal_sha256.as_ref(),
                        Some(&pair[0].file_sha256)
                    );
                }
            }
            Err(error) => {
                assert_eq!(error.error.code(), expected["error"], "{id}");
                assert_eq!(error.link_index, expected["error_link"], "{id}");
                assert!(error.to_string().starts_with(error.error.code()));
            }
        }
    }
}

#[test]
fn recorded_anchor_cases_report_and_verify_distinctly() {
    let file = recorded();
    let cases = filtered(file["anchor_cases"].as_array().unwrap());
    assert!(cases.len() >= 18);
    let policy = parse_seal_policy(&policy(&[], EVALUATED).to_string()).unwrap();
    let bundle = bundle();
    for case in &cases {
        let id = &case["id"];
        let seal = case["seal"].as_str().unwrap();
        let report =
            inspect_seal_with_trust(&bundle, seal, &DefaultSealVerifier, Some(&policy.trust))
                .unwrap();
        assert!(report.cryptographic_signature_verified, "{id}");
        assert_eq!(
            report.time_anchor_verification, case["expected_time_anchor_verification"],
            "{id}"
        );
        assert_eq!(
            report
                .time_anchor_verification_error
                .clone()
                .map(Value::from)
                .unwrap_or(Value::Null),
            case["expected_error"],
            "{id}"
        );
        let attested: Vec<Value> = report
            .time_anchor_attestations
            .iter()
            .map(|a| json!({"signer": a.signer, "algorithm": a.algorithm.as_str(), "existed_no_later_than": a.existed_no_later_than}))
            .collect();
        assert_eq!(
            Value::Array(attested),
            case["expected_attestations"],
            "{id}"
        );
        let verified = report.time_anchor_verification == "verified";
        assert_eq!(
            report.time_anchor_cryptographically_verified, verified,
            "{id}"
        );
        assert_eq!(
            report.time_anchor_verification_scope.as_deref(),
            Some(if verified {
                "cryptographic_against_caller_trust_roots"
            } else {
                "structural_and_digest_binding_only"
            }),
            "{id}"
        );
        let strict = verify_seal_envelope_with_trust(
            &bundle,
            seal,
            &DefaultSealVerifier,
            Some(&policy.trust),
        );
        if report.time_anchor_verification == "failed" {
            assert_eq!(
                strict.unwrap_err().code(),
                case["expected_error"].as_str().unwrap(),
                "{id}"
            );
        } else {
            assert_eq!(strict.unwrap(), report, "{id}");
        }
        // Without trust roots the anchor is never attempted.
        let untrusted = inspect_seal_with_trust(&bundle, seal, &DefaultSealVerifier, None).unwrap();
        assert_eq!(untrusted.time_anchor_verification, "not_attempted");
        assert!(!untrusted.time_anchor_cryptographically_verified);
    }
}

fn kat_parts(response: &Value) -> (Vec<u8>, Vec<u8>, [u8; 32]) {
    let request = decode_base64_canonical(response["request_b64"].as_str().unwrap()).unwrap();
    let reply = decode_base64_canonical(response["response_b64"].as_str().unwrap()).unwrap();
    let key: [u8; 32] = decode_base64_canonical(response["public_key_b64"].as_str().unwrap())
        .unwrap()
        .try_into()
        .unwrap();
    (request, reply, key)
}

fn verify_kat(response: &Value) -> Result<(i64, u32), SealError> {
    let (request, reply, key) = kat_parts(response);
    let verified = verify_roughtime_proof(&[request, reply].concat(), &key)?;
    Ok((verified.midpoint, verified.radius))
}

#[test]
fn rfc10049_appendix_b_uses_pre_rfc_context_strings_and_is_rejected() {
    let file = recorded();
    let section = &file["rfc10049_appendix_b"];
    assert!(
        section["copyright"]
            .as_str()
            .unwrap()
            .contains("IETF Trust")
    );
    let responses = section["responses"].as_array().unwrap();
    assert_eq!(responses.len(), 3);
    for response in responses {
        assert_eq!(
            verify_kat(response).unwrap_err().code(),
            response["expected_error"].as_str().unwrap()
        );
        // The published bytes do verify under the older capital-T delegation context, which
        // is what RFC Errata ID 9238 reports. This tool does not accept that context.
        let (_, reply, key) = kat_parts(response);
        let message = agentciv_archive::time_anchor::parse_roughtime_message(&reply[12..]).unwrap();
        let cert = agentciv_archive::time_anchor::parse_roughtime_message(
            message.get(roughtime_tag(b"CERT")).unwrap(),
        )
        .unwrap();
        let dele = cert.get(roughtime_tag(b"DELE")).unwrap();
        let signature = cert.get(roughtime_tag(b"SIG")).unwrap();
        let old = [b"RoughTime v1 delegation signature\0".as_slice(), dele].concat();
        let new = [ROUGHTIME_DELEGATION_CONTEXT, dele].concat();
        assert!(agentciv_archive::seal_crypto::verify_ed25519(&key, &old, signature).is_ok());
        assert!(agentciv_archive::seal_crypto::verify_ed25519(&key, &new, signature).is_err());
    }
}

#[test]
fn rfc10049_erratum_9238_responses_verify_and_reject_tampering() {
    let file = recorded();
    let responses = file["rfc10049_erratum_9238"]["responses"]
        .as_array()
        .unwrap();
    assert_eq!(responses.len(), 3);
    for response in responses {
        let (midpoint, radius) = verify_kat(response).unwrap();
        assert_eq!(Value::from(midpoint), response["expected_midpoint"]);
        assert_eq!(Value::from(radius), response["expected_radius"]);
        let request = decode_base64_canonical(response["request_b64"].as_str().unwrap()).unwrap();
        let reply = decode_base64_canonical(response["response_b64"].as_str().unwrap()).unwrap();
        let key: [u8; 32] = decode_base64_canonical(response["public_key_b64"].as_str().unwrap())
            .unwrap()
            .try_into()
            .unwrap();
        // A different request no longer reaches ROOT (or its nonce differs).
        let mut other_request = request.clone();
        let last = other_request.len() - 1;
        other_request[last] ^= 1;
        assert!(verify_roughtime_proof(&[other_request, reply.clone()].concat(), &key).is_err());
        // Any byte change in the response fails.
        for index in [20, reply.len() / 2, reply.len() - 1] {
            let mut altered = reply.clone();
            altered[index] ^= 1;
            assert!(
                verify_roughtime_proof(&[request.clone(), altered].concat(), &key).is_err(),
                "{index}"
            );
        }
        // The wrong long-term key fails the delegation check.
        let other_key = ed_public(&seed("roughtime other key"));
        assert_eq!(
            verify_roughtime_proof(&[request.clone(), reply.clone()].concat(), &other_key),
            Err(SealError::TimeAnchorAuthorityMismatch)
        );
        // Trailing bytes and truncation are malformed.
        let mut trailing = [request.clone(), reply.clone()].concat();
        trailing.push(0);
        assert_eq!(
            verify_roughtime_proof(&trailing, &key),
            Err(SealError::TimeAnchorProofMalformed)
        );
        assert!(verify_roughtime_proof(&request, &key).is_err());
    }
}

/// RFC 10049 Section 5.3.1: for each PATH node, a 0 bit in INDX means
/// `h = H(0x01 || h || node)` and a 1 bit means `h = H(0x01 || node || h)`, and bits left
/// over after the path are an error. Drafts 11 to 15 had the two orders the other way
/// round, so a proof built that way must not verify.
#[test]
fn roughtime_merkle_path_follows_the_rfc_order_at_every_level() {
    let spec = RoughtimeSpec::new([0x42; 32], 1_800_000_000);
    let key = ed_public(&seed("roughtime long-term key"));
    let own = roughtime_leaf(&request_packet(&spec.nonce, spec.srv_key));
    let leaf = |byte: u8| roughtime_leaf(&request_packet(&[byte; 32], "roughtime long-term key"));
    // Four leaves with the request third (index 2, bits 0 then 1), so each level takes a
    // different branch of the rule.
    let left_pair = roughtime_node(&leaf(1), &leaf(2));
    let last = leaf(3);
    let path = [last, left_pair].concat();
    let root = roughtime_node(&left_pair, &roughtime_node(&own, &last));
    let verified = verify_roughtime_proof(&roughtime_proof_in_tree(&spec, &root, &path, 2), &key);
    assert_eq!(
        verified.map(|response| response.midpoint),
        Ok(1_800_000_000)
    );

    // The same tree read with the earlier drafts' order gives another root.
    let draft_root = roughtime_node(&roughtime_node(&last, &own), &left_pair);
    assert_ne!(draft_root, root);
    assert_eq!(
        verify_roughtime_proof(&roughtime_proof_in_tree(&spec, &draft_root, &path, 2), &key).err(),
        Some(SealError::TimeAnchorInclusionInvalid)
    );
    // A wrong index, and an index with bits beyond the path, are refused.
    for index in [0, 1, 3, 2 | 4, 2 | (1 << 31)] {
        assert_eq!(
            verify_roughtime_proof(&roughtime_proof_in_tree(&spec, &root, &path, index), &key)
                .err(),
            Some(SealError::TimeAnchorInclusionInvalid),
            "{index}"
        );
    }
    // A single request is its own root, with an empty path and index 0.
    let alone = roughtime_proof_in_tree(&spec, &own, &[], 0);
    assert!(verify_roughtime_proof(&alone, &key).is_ok());
    assert_eq!(
        verify_roughtime_proof(&roughtime_proof_in_tree(&spec, &own, &[], 1), &key).err(),
        Some(SealError::TimeAnchorInclusionInvalid)
    );
}

// ---------------------------------------------------------------------------
// Pure policy evaluation (all builds)
// ---------------------------------------------------------------------------

fn attestation(alg: AttestationAlgorithm, time: &str) -> TimeAttestation {
    TimeAttestation {
        signer: "test".to_owned(),
        algorithm: alg,
        existed_no_later_than: time.to_owned(),
        unix_seconds: secs(time),
    }
}

fn evidence(alg: SealAlgorithm, attestations: Vec<TimeAttestation>) -> LinkEvidence {
    LinkEvidence {
        signature_algorithm: alg,
        attestations,
    }
}

fn weak_policy(entries: &[(&str, &str)]) -> SealPolicy {
    SealPolicy {
        evaluation_time: None,
        weak_algorithms: entries
            .iter()
            .map(|(alg, when)| ((*alg).to_owned(), secs(when)))
            .collect(),
        trust: Default::default(),
        required_seal_keys: Vec::new(),
    }
}

#[test]
fn policy_evaluation_covers_every_outcome_with_synthetic_evidence() {
    use AttestationAlgorithm::{Ed25519, MlDsa44};
    use SealAlgorithm::{Ed25519 as Ed, Ed25519MlDsa65 as Hybrid, MlDsa65};
    let eval = secs(EVALUATED);
    let ed_weak = weak_policy(&[("ed25519", WEAK_ED25519)]);
    let summarize = |links: &[LinkEvidence], policy: &SealPolicy| {
        evaluate_renewal_policy(links, policy, eval)
            .into_iter()
            .map(|r| (r.status, r.protected_by_link, r.failure))
            .collect::<Vec<_>>()
    };

    // Protected through a PQ-attested renewal.
    let links = [
        evidence(Ed, vec![]),
        evidence(Hybrid, vec![attestation(MlDsa44, RENEWED_AT)]),
    ];
    assert_eq!(
        summarize(&links, &ed_weak),
        vec![
            (POLICY_PROTECTED, Some(1), None),
            (POLICY_NOT_WEAK, None, None)
        ]
    );
    let results = evaluate_renewal_policy(&links, &ed_weak, eval);
    assert_eq!(
        results[0].signature_algorithm_weak_after,
        Some(secs(WEAK_ED25519))
    );
    assert_eq!(results[1].signature_algorithm_weak_after, None);

    // Renewal attested after the weak date.
    let links = [
        evidence(Ed, vec![]),
        evidence(Hybrid, vec![attestation(MlDsa44, LATE)]),
    ];
    assert_eq!(
        summarize(&links, &ed_weak)[0].2,
        Some(FAILURE_AFTER_WEAK_DATE)
    );

    // Ed25519 attestation is weak at evaluation and nothing covers it.
    let links = [
        evidence(Ed, vec![]),
        evidence(Hybrid, vec![attestation(Ed25519, RENEWED_AT)]),
    ];
    assert_eq!(
        summarize(&links, &ed_weak)[0].2,
        Some(FAILURE_ANCHOR_ALGORITHM_WEAK)
    );

    // An attestation made when its own algorithm was already weak never counts.
    let links = [
        evidence(Hybrid, vec![]),
        evidence(Hybrid, vec![attestation(Ed25519, LATE)]),
        evidence(Hybrid, vec![attestation(MlDsa44, "2030-07-01T00:00:00Z")]),
    ];
    let hybrid_weak = weak_policy(&[
        ("ed25519", WEAK_ED25519),
        ("ed25519+ml-dsa-65", "2030-12-01T00:00:00Z"),
    ]);
    let summary = summarize(&links, &hybrid_weak);
    assert_eq!(summary[0], (POLICY_PROTECTED, Some(2), None));
    assert_eq!(summary[2].2, Some(FAILURE_NO_LATER_RENEWAL));

    // A renewal whose own algorithm was weak when made does not rescue.
    let links = [
        evidence(MlDsa65, vec![]),
        evidence(Ed, vec![attestation(MlDsa44, "2030-06-01T00:00:00Z")]),
    ];
    let policy = weak_policy(&[
        ("ed25519", WEAK_ED25519),
        ("ml-dsa-65", "2030-12-01T00:00:00Z"),
    ]);
    assert_eq!(
        summarize(&links, &policy)[0].2,
        Some(FAILURE_RENEWAL_ALGORITHM_WEAK)
    );

    // No anchored renewal at all.
    let links = [evidence(Ed, vec![]), evidence(Hybrid, vec![])];
    assert_eq!(summarize(&links, &ed_weak)[0].2, Some(FAILURE_NOT_ANCHORED));

    // A single weak seal has no later renewal.
    assert_eq!(
        summarize(&[evidence(Ed, vec![])], &ed_weak),
        vec![(POLICY_UNPROTECTED, None, Some(FAILURE_NO_LATER_RENEWAL))]
    );

    // An Ed25519 attestation covered by a later ML-DSA-44-attested renewal still counts.
    let links = [
        evidence(Ed, vec![]),
        evidence(Hybrid, vec![attestation(Ed25519, RENEWED_AT)]),
        evidence(Hybrid, vec![attestation(MlDsa44, "2028-01-01T00:00:00Z")]),
    ];
    assert_eq!(
        summarize(&links, &ed_weak)[0],
        (POLICY_PROTECTED, Some(1), None)
    );
    // But not when the covering renewal is itself after the Ed25519 weak date.
    let links = [
        evidence(Ed, vec![]),
        evidence(Hybrid, vec![attestation(Ed25519, RENEWED_AT)]),
        evidence(Hybrid, vec![attestation(MlDsa44, LATE)]),
    ];
    assert_eq!(
        summarize(&links, &ed_weak)[0].2,
        Some(FAILURE_AFTER_WEAK_DATE)
    );

    // Marking a component does not mark the composite.
    assert_eq!(
        summarize(&[evidence(Hybrid, vec![])], &ed_weak),
        vec![(POLICY_NOT_WEAK, None, None)]
    );
    assert!(evaluate_renewal_policy(&[], &ed_weak, eval).is_empty());
}

// ---------------------------------------------------------------------------
// Policy parsing
// ---------------------------------------------------------------------------

#[test]
fn policy_documents_are_validated_strictly() {
    let good = policy(&[("ed25519", WEAK_ED25519)], EVALUATED);
    let parsed = parse_seal_policy(&good.to_string()).unwrap();
    assert_eq!(parsed.evaluation_time, Some(secs(EVALUATED)));
    assert_eq!(parsed.weak_after("ed25519"), Some(secs(WEAK_ED25519)));
    assert_eq!(parsed.weak_after("ml-dsa-65"), None);
    assert_eq!(parsed.trust.checkpoint_keys.len(), 4);
    assert_eq!(parsed.trust.roughtime_servers.len(), 1);
    let minimal =
        parse_seal_policy(r#"{"policy_version":"agentciv-archive-seal-policy/0.1-draft"}"#)
            .unwrap();
    assert_eq!(minimal, SealPolicy::default());

    let mutate = |change: &dyn Fn(&mut Value)| {
        let mut value = good.clone();
        change(&mut value);
        parse_seal_policy(&value.to_string())
    };
    type Mutation = Box<dyn Fn(&mut Value)>;
    let cases: Vec<(SealError, Mutation)> = vec![
        (
            SealError::InvalidPolicy,
            Box::new(|v| v["policy_version"] = "other".into()),
        ),
        (
            SealError::InvalidPolicy,
            Box::new(|v| v["unexpected"] = true.into()),
        ),
        (
            SealError::InvalidPolicy,
            Box::new(|v| v["evaluation_time"] = "2031-01-01".into()),
        ),
        (
            SealError::InvalidPolicy,
            Box::new(|v| v["weak_algorithms"][0]["alg"] = "rsa".into()),
        ),
        (
            SealError::InvalidPolicy,
            Box::new(|v| {
                let entry = v["weak_algorithms"][0].clone();
                v["weak_algorithms"].as_array_mut().unwrap().push(entry);
            }),
        ),
        (
            SealError::InvalidPolicy,
            Box::new(|v| v["weak_algorithms"][0]["weak_after"] = "2030-02-30T00:00:00Z".into()),
        ),
        (
            SealError::InvalidPolicy,
            Box::new(|v| v["evaluation_time"] = "2031-02-30T00:00:00Z".into()),
        ),
        (
            SealError::InvalidTrustRoot,
            Box::new(|v| {
                let key = v["time_anchor_trust"]["checkpoint_vkeys"][0].clone();
                v["time_anchor_trust"]["checkpoint_vkeys"]
                    .as_array_mut()
                    .unwrap()
                    .push(key);
            }),
        ),
        (
            SealError::InvalidTrustRoot,
            Box::new(|v| {
                v["time_anchor_trust"]["checkpoint_vkeys"][0] = "name+00000000+AAAA".into()
            }),
        ),
        (
            SealError::InvalidTrustRoot,
            Box::new(|v| {
                let server = v["time_anchor_trust"]["roughtime_servers"][0].clone();
                v["time_anchor_trust"]["roughtime_servers"]
                    .as_array_mut()
                    .unwrap()
                    .push(server);
            }),
        ),
    ];
    for (index, (expected, change)) in cases.iter().enumerate() {
        assert_eq!(mutate(change.as_ref()), Err(*expected), "case {index}");
    }
    assert_eq!(parse_seal_policy("{"), Err(SealError::InvalidJson));
    assert_eq!(
        parse_seal_policy(
            r#"{"policy_version":"agentciv-archive-seal-policy/0.1-draft","policy_version":"agentciv-archive-seal-policy/0.1-draft"}"#
        ),
        Err(SealError::InvalidJson)
    );
    assert_eq!(
        parse_seal_policy(&" ".repeat(64 * 1024 + 1)),
        Err(SealError::PolicyTooLarge)
    );
}

// ---------------------------------------------------------------------------
// Chain bounds and direct API checks
// ---------------------------------------------------------------------------

#[test]
fn chain_length_is_bounded_at_sixteen_renewals() {
    let bundle = bundle();
    let seal = make_seal(&bundle, SEAL_KEY, None);
    let mut files = vec![seal.text];
    for index in 0..=MAX_RENEWALS {
        let sealed_at = format_utc_seconds(secs(RENEWED_AT) + index as i64).unwrap();
        let next = RenewalSpec {
            bundle: &bundle,
            prior: files.last().unwrap(),
            key: RENEW_KEY,
            sealed_at: &sealed_at,
        }
        .build(|_| None);
        files.push(next.text);
    }
    let policy = SealPolicy::default();
    let refs: Vec<&str> = files.iter().map(String::as_str).collect();
    let report = verify_seal_chain(
        &bundle,
        refs[0],
        &refs[1..=MAX_RENEWALS],
        &policy,
        secs(EVALUATED),
        &DefaultSealVerifier,
    )
    .unwrap();
    assert_eq!(report.chain_length, MAX_RENEWALS + 1);
    assert!(report.policy_satisfied);
    let error = verify_seal_chain(
        &bundle,
        refs[0],
        &refs[1..],
        &policy,
        secs(EVALUATED),
        &DefaultSealVerifier,
    )
    .unwrap_err();
    assert_eq!(error.error, SealError::RenewalChainTooLong);
    assert_eq!(error.link_index, MAX_RENEWALS + 1);
}

#[test]
fn chain_rejects_bad_inputs_before_or_at_the_right_link() {
    let bundle = bundle();
    let seal = make_seal(&bundle, SEAL_KEY, None);
    let policy = SealPolicy::default();
    let eval = secs(EVALUATED);
    let check = |bundle: &str, seal: &str, renewals: &[&str], eval: i64| {
        verify_seal_chain(bundle, seal, renewals, &policy, eval, &DefaultSealVerifier).unwrap_err()
    };
    assert_eq!(
        check(&bundle, &seal.text, &[], -1).error,
        SealError::InvalidEvaluationTime
    );
    assert_eq!(check("{}", &seal.text, &[], eval).link_index, 0);
    assert_eq!(check(&bundle, "{", &[], eval).error, SealError::InvalidJson);
    assert_eq!(
        check(&bundle, &seal.text, &["{"], eval).error,
        SealError::InvalidJson
    );
    assert_eq!(
        check(&bundle, &seal.text, &[&"x".repeat(64 * 1024 + 1)], eval).error,
        SealError::SealTooLarge
    );
    assert_eq!(
        check(&bundle, &seal.text, &[&seal.text], eval),
        agentciv_archive::ChainError {
            link_index: 1,
            error: SealError::RenewalChainCycle
        }
    );
    // A renewal file in the seal position fails the seal schema.
    let renewal = RenewalSpec {
        bundle: &bundle,
        prior: &seal.text,
        key: RENEW_KEY,
        sealed_at: RENEWED_AT,
    }
    .build(|_| None);
    assert_eq!(
        check(&bundle, &renewal.text, &[], eval).error,
        SealError::InvalidSealSchema
    );
    // A bad signature on the original seal is reported at link 0.
    let mut value: Value = serde_json::from_str(&seal.text).unwrap();
    let mut signature = decode_base64_canonical(value["signature_b64"].as_str().unwrap()).unwrap();
    signature[0] ^= 1;
    value["signature_b64"] = encode_base64(&signature).into();
    let error = check(&bundle, &file_text(&value), &[], eval);
    assert_eq!(error.link_index, 0);
    assert_eq!(error.error, SealError::CryptographicVerificationFailed);
    assert_eq!(
        format!("{error}"),
        "cryptographic_verification_failed (link 0)"
    );
    // The report records the renewal preimage digest and the evaluation time.
    let report = verify_seal_chain(
        &bundle,
        &seal.text,
        &[&renewal.text],
        &policy,
        eval,
        &DefaultSealVerifier,
    )
    .unwrap();
    assert_eq!(
        report.links[1].preimage_sha256,
        compute_seal_preimage_sha256(&renewal.preimage)
    );
    assert_eq!(report.evaluation_time, EVALUATED);
}

#[test]
fn renewal_schema_time_anchor_matches_the_seal_schema() {
    let seal: Value =
        serde_json::from_str(include_str!("../../../schemas/archive-seal.schema.json")).unwrap();
    let renewal: Value = serde_json::from_str(include_str!(
        "../../../schemas/archive-seal-renewal.schema.json"
    ))
    .unwrap();
    assert_eq!(
        seal["properties"]["time_anchor"],
        renewal["properties"]["time_anchor"]
    );
    for field in [
        "bundle_sha256",
        "root_digest_sha256",
        "key_id",
        "signer_note",
    ] {
        assert_eq!(
            seal["properties"][field], renewal["properties"][field],
            "{field}"
        );
    }
    assert_eq!(
        seal["properties"]["alg"]["enum"],
        renewal["properties"]["alg"]["enum"]
    );
}

// ---------------------------------------------------------------------------
// Transparency log primitives
// ---------------------------------------------------------------------------

#[test]
fn rfc9162_inclusion_matches_the_shared_merkle_vector_and_rejects_bad_proofs() {
    let vectors: Value = serde_json::from_str(include_str!(
        "../../../conformance/vectors/pq-preimage-vectors.json"
    ))
    .unwrap();
    let merkle = &vectors["merkle_rfc9162"];
    let leaves: Vec<[u8; 32]> = merkle["leaves"]
        .as_array()
        .unwrap()
        .iter()
        .map(|leaf| {
            let text = leaf["expected_leaf_hash_hex"].as_str().unwrap();
            (0..32)
                .map(|i| u8::from_str_radix(&text[i * 2..i * 2 + 2], 16).unwrap())
                .collect::<Vec<_>>()
                .try_into()
                .unwrap()
        })
        .collect();
    let root = tree_root(&leaves);
    assert_eq!(hex(&root), merkle["expected_root_hash_hex"]);
    let checkpoint_text = merkle["expected_c2sp_checkpoint"].as_str().unwrap();
    let secret = seed("merkle vector log");
    let origin = merkle["origin"].as_str().unwrap();
    let note = signature_line(
        origin,
        NOTE_TYPE_ED25519,
        &ed_public(&secret),
        &ed_sign(&secret, checkpoint_text.as_bytes()),
    );
    let parsed = parse_checkpoint(&format!("{checkpoint_text}\n{note}")).unwrap();
    assert_eq!(parsed.root_hash, root);
    assert_eq!(parsed.tree_size, 3);
    for index in 0..leaves.len() {
        let path = tree_path(&leaves, index);
        assert!(verify_rfc9162_inclusion(
            index as u64,
            3,
            &leaves[index],
            &path,
            &root
        ));
        assert!(!verify_rfc9162_inclusion(
            index as u64,
            5,
            &leaves[index],
            &path,
            &root
        ));
        assert!(!verify_rfc9162_inclusion(
            3,
            3,
            &leaves[index],
            &path,
            &root
        ));
        let mut longer = path.clone();
        longer.push([0u8; 32]);
        assert!(!verify_rfc9162_inclusion(
            index as u64,
            3,
            &leaves[index],
            &longer,
            &root
        ));
        if !path.is_empty() {
            assert!(!verify_rfc9162_inclusion(
                index as u64,
                3,
                &leaves[index],
                &path[..path.len() - 1],
                &root
            ));
        }
    }
    assert!(verify_rfc9162_inclusion(0, 1, &leaves[0], &[], &leaves[0]));
}

#[test]
fn checkpoint_and_proof_parsers_reject_malformed_text() {
    let digest = [9u8; 32];
    let good = String::from_utf8(tlog_proof(&digest, &standard_tlog(RENEWED_AT))).unwrap();
    let parsed = parse_tlog_proof(good.as_bytes()).unwrap();
    assert_eq!(parsed.index, OUR_INDEX as u64);
    assert_eq!(parsed.checkpoint.signatures.len(), 2);
    // The optional unauthenticated extra line is accepted and ignored.
    let with_extra = good.replacen("index ", "extra AAAA\nindex ", 1);
    assert_eq!(parse_tlog_proof(with_extra.as_bytes()).unwrap(), parsed);

    let duplicate_line = {
        let line = good.lines().last().unwrap();
        format!("{good}{line}\n")
    };
    let malformed: Vec<String> = vec![
        good.replacen("index 3", "index 03", 1),
        good.replacen("index 3", "index x", 1),
        good.replacen("index ", "extra !!\nindex ", 1),
        good.replacen("index 3\n", "", 1),
        good.replace("\n\n", "\n"),
        good.replacen("\u{2014} ", "- ", 1),
        good.replacen("\u{2014} ", "\u{2014} bad+name ", 1),
        good[..good.len() - 1].to_string(),
        good.replacen(&format!("\n{TREE_SIZE}\n"), "\n05\n", 1),
        good.replacen(LOG_ORIGIN, &format!("{LOG_ORIGIN}\t"), 1),
        duplicate_line,
        {
            let mut lines: Vec<&str> = good.split('\n').collect();
            lines[2] = "AAAA";
            lines.join("\n")
        },
        String::from("\u{fffd}"),
    ];
    for (index, text) in malformed.iter().enumerate() {
        assert_eq!(
            parse_tlog_proof(text.as_bytes()),
            Err(SealError::TimeAnchorProofMalformed),
            "case {index}"
        );
    }
    assert!(parse_tlog_proof(&[0xff, 0xfe]).is_err());
    // A signature value too short to hold a key ID is malformed.
    let short = format!("o\n1\n{}\n\n\u{2014} o AAAA\n", encode_base64(&[0u8; 32]));
    assert_eq!(
        parse_checkpoint(&short),
        Err(SealError::TimeAnchorProofMalformed)
    );
    // An extension line is allowed; an empty extension line is not.
    let root = encode_base64(&[0u8; 32]);
    let sig = format!("\u{2014} o {}\n", encode_base64(&[0u8; 8]));
    assert!(parse_checkpoint(&format!("o\n1\n{root}\next\n\n{sig}")).is_ok());
    let too_many: String = (0..33)
        .map(|i| format!("\u{2014} k{i} {}\n", encode_base64(&[0u8; 8])))
        .collect();
    assert!(parse_checkpoint(&format!("o\n1\n{root}\n\n{too_many}")).is_err());
}

#[test]
fn checkpoint_signature_checks_ignore_unknown_keys_and_reject_bad_trusted_lines() {
    let digest = [9u8; 32];
    let trust = parse_seal_policy(&policy(&[], EVALUATED).to_string())
        .unwrap()
        .trust;
    let proof = parse_tlog_proof(&tlog_proof(&digest, &standard_tlog(RENEWED_AT))).unwrap();
    let outcome = verify_checkpoint_signatures(&proof.checkpoint, &trust.checkpoint_keys).unwrap();
    assert!(outcome.log_authenticated);
    assert_eq!(outcome.attestations.len(), 1);
    // No trusted keys: nothing authenticates and nothing is attested.
    let none = verify_checkpoint_signatures(&proof.checkpoint, &[]).unwrap();
    assert!(!none.log_authenticated && none.attestations.is_empty());
    // A trusted cosignature line with the wrong length is invalid.
    let mut checkpoint = proof.checkpoint.clone();
    checkpoint.signatures[1].value.truncate(40);
    assert_eq!(
        verify_checkpoint_signatures(&checkpoint, &trust.checkpoint_keys),
        Err(SealError::TimeAnchorSignatureInvalid)
    );
    // A cosignature timestamp beyond year 9999 is malformed.
    let secret = seed("witness ed25519 key");
    let mut far = proof.checkpoint.clone();
    let time = u64::MAX;
    let mut value = time.to_be_bytes().to_vec();
    value.extend(ed_sign(
        &secret,
        &ed25519_cosignature_message(time, &far.text),
    ));
    far.signatures[1].value = value;
    assert_eq!(
        verify_checkpoint_signatures(&far, &trust.checkpoint_keys),
        Err(SealError::TimeAnchorProofMalformed)
    );
    // A bad log signature from the trusted log key is invalid.
    let mut bad_log = proof.checkpoint;
    bad_log.signatures[0].value[0] ^= 1;
    assert_eq!(
        verify_checkpoint_signatures(&bad_log, &trust.checkpoint_keys),
        Err(SealError::TimeAnchorSignatureInvalid)
    );
}

#[test]
fn ml_dsa_44_cosignatures_follow_the_feature() {
    let recorded = recorded();
    let case = recorded["anchor_cases"]
        .as_array()
        .unwrap()
        .iter()
        .find(|case| case["id"] == "tlog-ml-dsa-44-cosignature-verified")
        .expect("recorded ML-DSA-44 anchor case");
    let trust = parse_seal_policy(&policy(&[], EVALUATED).to_string())
        .unwrap()
        .trust;
    let report = inspect_seal_with_trust(
        &bundle(),
        case["seal"].as_str().unwrap(),
        &DefaultSealVerifier,
        Some(&trust),
    )
    .unwrap();
    if PQ_SEAL_ENABLED {
        assert_eq!(report.time_anchor_verification, "verified");
        assert_eq!(
            report.time_anchor_attestations[0].algorithm,
            AttestationAlgorithm::MlDsa44
        );
    } else {
        // Without pq-seal the trusted ML-DSA-44 line is ignored, leaving no timestamp.
        assert_eq!(report.time_anchor_verification, "failed");
        assert_eq!(
            report.time_anchor_verification_error.as_deref(),
            Some("time_anchor_not_timestamped")
        );
        let proof = decode_base64_canonical(
            serde_json::from_str::<Value>(case["seal"].as_str().unwrap()).unwrap()["time_anchor"]
                ["proof_base64"]
                .as_str()
                .unwrap(),
        )
        .unwrap();
        let parsed = parse_tlog_proof(&proof).unwrap();
        let outcome =
            verify_checkpoint_signatures(&parsed.checkpoint, &trust.checkpoint_keys).unwrap();
        assert_eq!(outcome.unsupported_trusted_signatures, 1);
    }
}

// ---------------------------------------------------------------------------
// Command line
// ---------------------------------------------------------------------------

#[test]
fn cli_reports_anchor_and_chain_outcomes_distinctly() {
    let dir = tempfile::tempdir().unwrap();
    let write = |name: &str, text: &str| {
        let path = dir.path().join(name);
        fs::write(&path, text).unwrap();
        path.to_str().unwrap().to_owned()
    };
    let bundle_path = write("bundle.json", &bundle());
    let file = recorded();
    let chain = |id: &str| {
        file["chain_cases"]
            .as_array()
            .unwrap()
            .iter()
            .find(|case| case["id"] == id)
            .unwrap()
            .clone()
    };
    let anchor = |id: &str| {
        file["anchor_cases"]
            .as_array()
            .unwrap()
            .iter()
            .find(|case| case["id"] == id)
            .unwrap()
            .clone()
    };

    // A satisfied chain exits 0 with the report.
    let ok = chain("ed25519-renewal-with-tlog-anchor-no-weak-algorithms");
    let policy_path = write("policy.json", &ok["policy"].to_string());
    let seal_path = write("seal.json", ok["files"][0].as_str().unwrap());
    let renewal_path = write("renewal.json", ok["files"][1].as_str().unwrap());
    let result = cli(&[
        "verify-seal-chain",
        &bundle_path,
        &policy_path,
        &seal_path,
        &renewal_path,
    ]);
    assert!(result.status.success(), "{:?}", result.stderr);
    let report: Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(report["policy_satisfied"], true);
    assert_eq!(report["evaluation_time"], EVALUATED);
    assert_eq!(report["links"][1]["time_basis"], "verified_time_anchor");
    assert_eq!(report["authority_transferred"], false);

    // An unsatisfied chain prints the report and exits nonzero.
    let weak = chain("ed25519-weak-and-ed25519-anchor-cannot-rescue");
    let weak_policy_path = write("weak-policy.json", &weak["policy"].to_string());
    let result = cli(&[
        "verify-seal-chain",
        &bundle_path,
        &weak_policy_path,
        &seal_path,
        &renewal_path,
    ]);
    assert!(!result.status.success());
    let report: Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(report["policy_satisfied"], false);
    assert_eq!(
        report["links"][0]["policy_failure"],
        "time_anchor_algorithm_weak"
    );

    // A chain error names the code and link.
    let result = cli(&[
        "verify-seal-chain",
        &bundle_path,
        &policy_path,
        &seal_path,
        &renewal_path,
        &renewal_path,
    ]);
    assert!(!result.status.success());
    let report: Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(report["error"], "renewal_chain_cycle");
    assert_eq!(report["error_link"], 2);
    assert_eq!(report["chain_verified"], false);

    // Without evaluation_time the current system time is used.
    let mut no_time = ok["policy"].clone();
    no_time.as_object_mut().unwrap().remove("evaluation_time");
    let no_time_path = write("no-time.json", &no_time.to_string());
    let result = cli(&["verify-seal-chain", &bundle_path, &no_time_path, &seal_path]);
    assert!(result.status.success(), "{:?}", result.stderr);
    let report: Value = serde_json::from_slice(&result.stdout).unwrap();
    assert!(secs(report["evaluation_time"].as_str().unwrap()) >= secs("2026-12-01T00:00:00Z"));

    // Too many renewals, a bad policy, and missing arguments fail before reading seals.
    let many: Vec<String> = (0..=MAX_RENEWALS).map(|_| renewal_path.clone()).collect();
    let mut args = vec!["verify-seal-chain", &bundle_path, &policy_path, &seal_path];
    args.extend(many.iter().map(String::as_str));
    let result = cli(&args);
    assert_eq!(result.stderr, b"renewal_chain_too_long\n");
    let bad_policy = write("bad-policy.json", "{\"policy_version\":\"x\"}");
    let result = cli(&["verify-seal-chain", &bundle_path, &bad_policy, &seal_path]);
    assert_eq!(result.stderr, b"invalid_policy\n");
    let result = cli(&["verify-seal-chain", &bundle_path, &policy_path]);
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).starts_with("usage:"));
    let big_policy = write("big-policy.json", &" ".repeat(64 * 1024 + 1));
    let result = cli(&["verify-seal", &bundle_path, &seal_path, &big_policy]);
    assert_eq!(result.stderr, b"policy_too_large\n");

    // inspect-seal and verify-seal with a policy verify anchors; failures differ by command.
    let verified = anchor("roughtime-anchor-verified");
    let verified_path = write("anchored.json", verified["seal"].as_str().unwrap());
    let result = cli(&["inspect-seal", &bundle_path, &verified_path, &policy_path]);
    assert!(result.status.success());
    let report: Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(report["time_anchor_verification"], "verified");
    assert_eq!(report["time_anchor_cryptographically_verified"], true);
    let result = cli(&["inspect-seal", &bundle_path, &verified_path]);
    let report: Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(report["time_anchor_verification"], "not_attempted");
    let failed = anchor("roughtime-response-signature-altered");
    let failed_path = write("failed.json", failed["seal"].as_str().unwrap());
    let result = cli(&["inspect-seal", &bundle_path, &failed_path, &policy_path]);
    assert!(result.status.success());
    let report: Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(report["time_anchor_verification"], "failed");
    assert_eq!(report["cryptographic_signature_verified"], true);
    let result = cli(&["verify-seal", &bundle_path, &failed_path, &policy_path]);
    assert!(!result.status.success());
    assert_eq!(result.stderr, b"time_anchor_signature_invalid\n");
    let result = cli(&["verify-seal", &bundle_path, &failed_path]);
    assert!(result.status.success());
    let result = cli(&[
        "verify-seal",
        &bundle_path,
        &failed_path,
        &policy_path,
        "extra",
    ]);
    assert!(!result.status.success());
}
