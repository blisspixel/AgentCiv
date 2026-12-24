//! Optional direct 1:1 strict-hybrid TLS 1.3 conversation reference (#646).
//!
//! This module explores an online direct socket between two loopback endpoints using
//! TLS 1.3 restricted strictly to hybrid post-quantum key exchange (`X25519MLKEM768`) and
//! mutually bound RFC 10073 composite (`ed25519+ml-dsa-65` / ML-DSA-65 / SLH-DSA) proofs
//! over TLS 1.3 `export_keying_material`.
//!
//! Boundaries:
//! - Same-repo loopback only (`127.0.0.1` / `::1`): refuses non-loopback addresses.
//! - Transport confidentiality + transcript-bound endpoint authentication only: standard TLS 1.3
//!   sessions do not provide asynchronous offline queuing, per-message Double Ratchet forward
//!   secrecy, or post-compromise healing after key compromise. For offline asynchronous 1:1,
//!   compare with existing 2-member `agentciv-mls` over `mls-relay`.
//! - Leaving closes the socket quietly without sending an automatic social message, read receipt,
//!   or presence record. Inbound text stays untrusted data (`untrusted_data: true`) and carries a
//!   separately sanitized `display_text`.

use std::fmt;
use std::io::{ErrorKind, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use agentciv_archive::issue::MlDsaRandomness;
use agentciv_archive::{DefaultSealVerifier, SealAlgorithm, SealVerifier, compute_key_id};
use ed25519_dalek::{Signer as _, SigningKey};
use openmls_libcrux_crypto::Provider;
use openmls_traits::OpenMlsProvider as _;
use openmls_traits::random::OpenMlsRand as _;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{CryptoProvider, aws_lc_rs, verify_tls13_signature};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer, ServerName, UnixTime};
use rustls::{
    CertificateError, ClientConfig, ClientConnection, DigitallySignedStruct, Error as RustlsError,
    ProtocolVersion, ServerConfig, ServerConnection, SignatureScheme, StreamOwned,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::engine::{is_valid_group_id, validate_principal};
use crate::pq::{PqError, PqKey, is_key_id};
use crate::{decode_base64, encode_base64};

/// Invite contract format tag for the direct 1:1 reference path.
pub const INVITE_FORMAT: &str = "agentciv-direct-1on1-invite/0.1-draft";
/// TLS 1.3 RFC 5705 / RFC 8446 exporter label binding mutual PQ signatures to the handshake.
pub const EXPORTER_LABEL: &[u8] = b"EXPORTER-agentciv-direct-1on1-v1";
/// Length of derived TLS 1.3 exporter keying material in bytes.
pub const EXPORTER_BYTES: usize = 32;
/// Preimage header signed by each peer's long-term PQ key after TLS handshake completion.
pub const AUTH_PREIMAGE_LABEL: &str = "agentciv-direct-1on1-auth/1";
/// Maximum total bytes of a framed JSON payload after the 4-byte length prefix.
pub const MAX_FRAME_BYTES: usize = 16 * 1024;
/// Maximum UTF-8 byte length of one user message text payload.
pub const MAX_TEXT_BYTES: usize = 8 * 1024;
/// Bounded socket timeout so malformed or slow loopback peers cannot hang callers.
const SOCKET_IO_TIMEOUT: Duration = Duration::from_secs(10);

/// Typed failures surfaced uniformly to human and JSON callers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DirectError {
    /// Target or bind IP is not a loopback address (`127.0.0.1` or `::1`).
    NonLoopbackRefused,
    /// Invite object failed structural, key-id, or digest validation.
    InviteInvalid,
    /// Invite passed its `expires_at_unix` timestamp.
    InviteExpired,
    /// Key uses a classical algorithm (`ed25519`), offering no PQ authentication.
    KeyClassical,
    /// Connection attempted classical key exchange or protocol below TLS 1.3 with ML-KEM.
    ClassicalDowngradeRefused,
    /// Presented TLS certificate SHA-256 did not match the pinned invite digest.
    PeerFingerprintMismatch,
    /// Peer's composite/PQ key differed from the pinned invite expectation.
    PeerKeyMismatch,
    /// Handshake proof signature failed cryptographic verification or format checks.
    AttestationInvalid,
    /// Peer proof named a mismatched invite id, role, exporter digest, group, or principal.
    SessionMismatch,
    /// Framed payload length exceeded [`MAX_FRAME_BYTES`] or [`MAX_TEXT_BYTES`].
    FrameTooLarge,
    /// Message sequence counter replayed, skipped, or reordered (`got != expected`).
    ReplayOrReorderRefused,
    /// Wire frame JSON or UTF-8 decoding failed validation.
    FrameMalformed,
    /// Cryptographic randomness source returned an error.
    RandomnessUnavailable,
    /// Underlying TCP socket error or unexpected EOF.
    Io(String),
    /// TLS setup or handshake error outside fingerprint/downgrade classification.
    Tls(String),
}

impl DirectError {
    /// Stable lowercase machine-readable code shared by CLI, JSON, and tests.
    pub const fn code(&self) -> &'static str {
        match self {
            Self::NonLoopbackRefused => "non_loopback_refused",
            Self::InviteInvalid => "invite_invalid",
            Self::InviteExpired => "invite_expired",
            Self::KeyClassical => "key_classical",
            Self::ClassicalDowngradeRefused => "classical_downgrade_refused",
            Self::PeerFingerprintMismatch => "peer_fingerprint_mismatch",
            Self::PeerKeyMismatch => "peer_key_mismatch",
            Self::AttestationInvalid => "attestation_invalid",
            Self::SessionMismatch => "session_mismatch",
            Self::FrameTooLarge => "frame_too_large",
            Self::ReplayOrReorderRefused => "replay_or_reorder_refused",
            Self::FrameMalformed => "frame_malformed",
            Self::RandomnessUnavailable => "randomness_unavailable",
            Self::Io(_) => "io_error",
            Self::Tls(_) => "tls_error",
        }
    }
}

impl fmt::Display for DirectError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(detail) => write!(f, "{}: {detail}", self.code()),
            Self::Tls(detail) => write!(f, "{}: {detail}", self.code()),
            other => f.write_str(other.code()),
        }
    }
}

impl std::error::Error for DirectError {}

impl From<PqError> for DirectError {
    fn from(value: PqError) -> Self {
        match value {
            PqError::KeyClassical => Self::KeyClassical,
            PqError::RandomnessUnavailable => Self::RandomnessUnavailable,
            PqError::KeyMismatch => Self::PeerKeyMismatch,
            PqError::KeyMissing | PqError::KeyInvalid | PqError::KeyIdInvalid => {
                Self::InviteInvalid
            }
            PqError::AttestationInvalid => Self::AttestationInvalid,
        }
    }
}

/// Shareable public invitation created by [`DirectListener::bind`].
/// Holds no secret keys, bearer tokens, or shared pre-shared keys.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DirectInvite {
    pub format: String,
    pub invite_id: String,
    pub addr: SocketAddr,
    pub host_principal: String,
    pub host_pq_alg: String,
    pub host_pq_key_id: String,
    pub host_pq_pubkey_b64: String,
    pub tls_cert_sha256: String,
    pub created_at_unix: i64,
    pub expires_at_unix: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expected_peer_principal: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expected_peer_pq_key_id: Option<String>,
}

/// Ephemeral self-signed Ed25519 TLS 1.3 leaf certificate and PKCS#8 private key.
pub struct EphemeralTlsIdentity {
    pub cert_der: CertificateDer<'static>,
    pub key_der: PrivateKeyDer<'static>,
    pub cert_sha256: String,
}

impl Clone for EphemeralTlsIdentity {
    fn clone(&self) -> Self {
        Self {
            cert_der: self.cert_der.clone(),
            key_der: self.key_der.clone_key(),
            cert_sha256: self.cert_sha256.clone(),
        }
    }
}

/// Strict hybrid PQ-only rustls CryptoProvider (`X25519MLKEM768` only).
pub fn strict_pq_provider() -> CryptoProvider {
    let mut provider = aws_lc_rs::default_provider();
    provider
        .kx_groups
        .retain(|group| format!("{:?}", group.name()).contains("MLKEM"));
    provider
}

/// Test-only classical-only TLS provider (`X25519`, excluding all ML-KEM groups)
/// used to verify that [`connect_with_invite`] refuses classical downgrade without fallback.
pub fn classical_only_provider_for_tests() -> CryptoProvider {
    let mut provider = aws_lc_rs::default_provider();
    provider
        .kx_groups
        .retain(|group| !format!("{:?}", group.name()).contains("MLKEM"));
    provider
}

/// Ephemeral Ed25519 certificate + PKCS#8 keypair built in pure Rust for loopback pinning.
pub fn generate_ephemeral_tls_identity() -> Result<EphemeralTlsIdentity, DirectError> {
    let rng = Provider::default();
    let seed = rng
        .rand()
        .random_array::<32>()
        .map_err(|_| DirectError::RandomnessUnavailable)?;
    let serial_raw = rng
        .rand()
        .random_array::<16>()
        .map_err(|_| DirectError::RandomnessUnavailable)?;
    build_ephemeral_tls_identity_from_seed(seed, serial_raw)
}

fn der_tlv(tag: u8, body: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(body.len() + 4);
    out.push(tag);
    if body.len() < 128 {
        out.push(body.len() as u8);
    } else if body.len() <= 0xff {
        out.push(0x81);
        out.push(body.len() as u8);
    } else {
        out.push(0x82);
        out.extend_from_slice(&(body.len() as u16).to_be_bytes());
    }
    out.extend_from_slice(body);
    out
}

fn der_positive_integer(raw: [u8; 16]) -> Vec<u8> {
    let mut bytes = raw;
    // Clear sign bit and guarantee non-zero positive integer per RFC 5280 section 4.1.2.2.
    bytes[0] = (bytes[0] & 0x7f) | 0x01;
    der_tlv(0x02, &bytes)
}

fn build_ephemeral_tls_identity_from_seed(
    seed: [u8; 32],
    serial_raw: [u8; 16],
) -> Result<EphemeralTlsIdentity, DirectError> {
    // id-Ed25519 OID 1.3.101.112 -> AlgorithmIdentifier SEQUENCE with absent parameters (RFC 8410).
    const ED25519_ALG_ID: &[u8] = &[0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70];
    // OID 2.5.4.3 Common Name + UTF8String("agentciv-direct-loopback")
    const CN_OID: &[u8] = &[0x06, 0x03, 0x55, 0x04, 0x03];
    const CN_VALUE: &[u8] = b"agentciv-direct-loopback";

    let signing_key = SigningKey::from_bytes(&seed);
    let pubkey_bytes = signing_key.verifying_key().to_bytes();

    let mut atv = Vec::new();
    atv.extend_from_slice(CN_OID);
    atv.extend_from_slice(&der_tlv(0x0c, CN_VALUE));
    let rdn_seq = der_tlv(0x30, &atv);
    let rdn_set = der_tlv(0x31, &rdn_seq);
    let name = der_tlv(0x30, &rdn_set);

    let mut validity_body = Vec::new();
    validity_body.extend_from_slice(&der_tlv(0x17, b"250101000000Z"));
    validity_body.extend_from_slice(&der_tlv(0x17, b"491231235959Z"));
    let validity = der_tlv(0x30, &validity_body);

    let mut spki_body = Vec::new();
    spki_body.extend_from_slice(ED25519_ALG_ID);
    let mut pub_bit_string = Vec::with_capacity(33);
    pub_bit_string.push(0x00);
    pub_bit_string.extend_from_slice(&pubkey_bytes);
    spki_body.extend_from_slice(&der_tlv(0x03, &pub_bit_string));
    let spki = der_tlv(0x30, &spki_body);

    let mut tbs_body = Vec::new();
    // Version [0] EXPLICIT INTEGER v3 (2)
    tbs_body.extend_from_slice(&[0xa0, 0x03, 0x02, 0x01, 0x02]);
    tbs_body.extend_from_slice(&der_positive_integer(serial_raw));
    tbs_body.extend_from_slice(ED25519_ALG_ID);
    tbs_body.extend_from_slice(&name);
    tbs_body.extend_from_slice(&validity);
    tbs_body.extend_from_slice(&name);
    tbs_body.extend_from_slice(&spki);
    let tbs = der_tlv(0x30, &tbs_body);

    let signature = signing_key.sign(&tbs);
    let mut sig_bit_string = Vec::with_capacity(65);
    sig_bit_string.push(0x00);
    sig_bit_string.extend_from_slice(&signature.to_bytes());

    let mut cert_body = Vec::with_capacity(tbs.len() + 80);
    cert_body.extend_from_slice(&tbs);
    cert_body.extend_from_slice(ED25519_ALG_ID);
    cert_body.extend_from_slice(&der_tlv(0x03, &sig_bit_string));
    let cert_bytes = der_tlv(0x30, &cert_body);
    let cert_sha256 = sha256_hex(&cert_bytes);

    let inner_key = der_tlv(0x04, &seed);
    let wrapped_key = der_tlv(0x04, &inner_key);
    let mut pkcs8_body = Vec::new();
    pkcs8_body.extend_from_slice(&[0x02, 0x01, 0x00]);
    pkcs8_body.extend_from_slice(ED25519_ALG_ID);
    pkcs8_body.extend_from_slice(&wrapped_key);
    let pkcs8_bytes = der_tlv(0x30, &pkcs8_body);

    Ok(EphemeralTlsIdentity {
        cert_der: CertificateDer::from(cert_bytes),
        key_der: PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(pkcs8_bytes)),
        cert_sha256,
    })
}

fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(64);
    for byte in digest {
        use std::fmt::Write as _;
        let _ = write!(out, "{byte:02x}");
    }
    out
}

/// Validates invite structure, loopback restriction, non-classical key binding, and expiry.
pub fn validate_invite(invite: &DirectInvite, now_unix: i64) -> Result<SealAlgorithm, DirectError> {
    if invite.format != INVITE_FORMAT {
        return Err(DirectError::InviteInvalid);
    }
    if !is_valid_group_id(&invite.invite_id) {
        return Err(DirectError::InviteInvalid);
    }
    if !invite.addr.ip().is_loopback() || invite.addr.port() == 0 {
        return Err(DirectError::NonLoopbackRefused);
    }
    validate_principal(&invite.host_principal).map_err(|_| DirectError::InviteInvalid)?;
    let alg = SealAlgorithm::ALL
        .into_iter()
        .find(|candidate| candidate.as_str() == invite.host_pq_alg)
        .ok_or(DirectError::InviteInvalid)?;
    if matches!(alg, SealAlgorithm::Ed25519) {
        return Err(DirectError::KeyClassical);
    }
    if !is_key_id(&invite.host_pq_key_id) || !is_key_id(&invite.tls_cert_sha256) {
        return Err(DirectError::InviteInvalid);
    }
    let pubkey = decode_base64(&invite.host_pq_pubkey_b64).ok_or(DirectError::InviteInvalid)?;
    if pubkey.len() != alg.pubkey_len() || compute_key_id(alg, &pubkey) != invite.host_pq_key_id {
        return Err(DirectError::InviteInvalid);
    }
    if let Some(peer) = &invite.expected_peer_principal {
        validate_principal(peer).map_err(|_| DirectError::InviteInvalid)?;
    }
    if let Some(peer_key_id) = &invite.expected_peer_pq_key_id
        && !is_key_id(peer_key_id)
    {
        return Err(DirectError::InviteInvalid);
    }
    if invite.expires_at_unix < invite.created_at_unix {
        return Err(DirectError::InviteInvalid);
    }
    if now_unix > invite.expires_at_unix {
        return Err(DirectError::InviteExpired);
    }
    Ok(alg)
}

#[derive(Debug)]
struct PinnedCertVerifier {
    expected_cert_sha256: String,
    fingerprint_mismatch: Arc<AtomicBool>,
    supported: rustls::crypto::WebPkiSupportedAlgorithms,
}

impl ServerCertVerifier for PinnedCertVerifier {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, RustlsError> {
        let actual = sha256_hex(end_entity.as_ref());
        if actual != self.expected_cert_sha256 {
            self.fingerprint_mismatch.store(true, Ordering::SeqCst);
            return Err(RustlsError::InvalidCertificate(
                CertificateError::ApplicationVerificationFailure,
            ));
        }
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        _message: &[u8],
        _cert: &CertificateDer<'_>,
        _dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, RustlsError> {
        Err(RustlsError::InvalidCertificate(
            CertificateError::ApplicationVerificationFailure,
        ))
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, RustlsError> {
        verify_tls13_signature(message, cert, dss, &self.supported)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.supported.supported_schemes()
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct HandshakeProof {
    kind: String,
    invite_id: String,
    role: String,
    principal: String,
    tls_protocol: String,
    tls_group: String,
    exporter_sha256: String,
    alg: SealAlgorithm,
    pubkey_b64: String,
    signature_b64: String,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct WireChatMessage {
    kind: String,
    seq: u64,
    text: String,
}

/// Receipt returned on local frame write completion.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SentFrame {
    pub seq: u64,
    pub frame_bytes: usize,
}

/// Received message paired with a sanitized display rendering and explicit untrusted flag.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ReceivedMessage {
    pub sender: String,
    pub seq: u64,
    pub text: String,
    pub display_text: String,
    pub frame_bytes: usize,
    pub untrusted_data: bool,
}

/// Uniform status snapshot exposed cleanly to both human terminals (`Display`) and JSON (`Serialize`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SessionStatus {
    pub delivery: String,
    pub invite_id: String,
    pub audience: [String; 2],
    pub tls_protocol: String,
    pub negotiated_group: String,
    pub confidentiality_class: String,
    pub authentication_class: String,
    pub peer_verified: bool,
    pub local_principal: String,
    pub peer_principal: String,
    pub local_pq_key_id: String,
    pub peer_pq_key_id: String,
    pub verification_code: String,
    pub delivery_semantics: String,
    pub presence_or_read_receipts: String,
    pub messages_sent: u64,
    pub messages_received: u64,
    pub bytes_sent: u64,
    pub bytes_received: u64,
}

impl fmt::Display for SessionStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(
            f,
            "direct 1:1 session {} ({} <-> {})",
            self.invite_id, self.audience[0], self.audience[1]
        )?;
        writeln!(f, "  delivery: {}", self.delivery)?;
        writeln!(
            f,
            "  tls: {} group={} confidentiality={}",
            self.tls_protocol, self.negotiated_group, self.confidentiality_class
        )?;
        writeln!(
            f,
            "  auth: {} peer_verified={} code={}",
            self.authentication_class, self.peer_verified, self.verification_code
        )?;
        writeln!(
            f,
            "  semantics: {} presence={}",
            self.delivery_semantics, self.presence_or_read_receipts
        )?;
        write!(
            f,
            "  counters: sent={} ({} B) recv={} ({} B)",
            self.messages_sent, self.bytes_sent, self.messages_received, self.bytes_received
        )
    }
}

enum PeerTls {
    Client(Box<StreamOwned<ClientConnection, TcpStream>>),
    Server(Box<StreamOwned<ServerConnection, TcpStream>>),
}

impl Read for PeerTls {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        match self {
            Self::Client(stream) => stream.read(buf),
            Self::Server(stream) => stream.read(buf),
        }
    }
}

impl Write for PeerTls {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        match self {
            Self::Client(stream) => stream.write(buf),
            Self::Server(stream) => stream.write(buf),
        }
    }

    fn flush(&mut self) -> std::io::Result<()> {
        match self {
            Self::Client(stream) => stream.flush(),
            Self::Server(stream) => stream.flush(),
        }
    }
}

/// Active authenticated direct 1:1 conversation session.
pub struct DirectSession {
    tls: PeerTls,
    invite_id: String,
    tls_protocol: String,
    negotiated_group: String,
    local_principal: String,
    peer_principal: String,
    local_pq_key_id: String,
    peer_pq_key_id: String,
    peer_verified: bool,
    verification_code: String,
    next_send_seq: u64,
    expected_recv_seq: u64,
    bytes_sent: u64,
    bytes_received: u64,
}

/// Loopback direct listener holding a bound TCP socket and public [`DirectInvite`].
pub struct DirectListener {
    listener: TcpListener,
    identity: EphemeralTlsIdentity,
    invite: DirectInvite,
    host_key: PqKey,
}

impl DirectListener {
    /// Bind a loopback socket and mint a shareable public invite with no shared secrets.
    #[allow(clippy::too_many_arguments)]
    pub fn bind(
        addr: SocketAddr,
        host_principal: &str,
        host_key: PqKey,
        invite_id: &str,
        now_unix: i64,
        ttl_seconds: i64,
        expected_peer_principal: Option<String>,
        expected_peer_pq_key_id: Option<String>,
    ) -> Result<Self, DirectError> {
        if !addr.ip().is_loopback() {
            return Err(DirectError::NonLoopbackRefused);
        }
        if ttl_seconds <= 0 {
            return Err(DirectError::InviteInvalid);
        }
        validate_principal(host_principal).map_err(|_| DirectError::InviteInvalid)?;
        if !is_valid_group_id(invite_id) {
            return Err(DirectError::InviteInvalid);
        }
        if let Some(peer) = &expected_peer_principal {
            validate_principal(peer).map_err(|_| DirectError::InviteInvalid)?;
        }
        if let Some(key_id) = &expected_peer_pq_key_id
            && !is_key_id(key_id)
        {
            return Err(DirectError::InviteInvalid);
        }

        let listener = TcpListener::bind(addr).map_err(|err| DirectError::Io(err.to_string()))?;
        let local_addr = listener
            .local_addr()
            .map_err(|err| DirectError::Io(err.to_string()))?;
        let identity = generate_ephemeral_tls_identity()?;
        let pubkey_b64 = encode_base64(host_key.seal_key().pubkey());

        let invite = DirectInvite {
            format: INVITE_FORMAT.to_owned(),
            invite_id: invite_id.to_owned(),
            addr: local_addr,
            host_principal: host_principal.to_owned(),
            host_pq_alg: host_key.alg().to_owned(),
            host_pq_key_id: host_key.key_id().to_owned(),
            host_pq_pubkey_b64: pubkey_b64,
            tls_cert_sha256: identity.cert_sha256.clone(),
            created_at_unix: now_unix,
            expires_at_unix: now_unix.saturating_add(ttl_seconds),
            expected_peer_principal,
            expected_peer_pq_key_id,
        };
        validate_invite(&invite, now_unix)?;

        Ok(Self {
            listener,
            identity,
            invite,
            host_key,
        })
    }

    /// The bound loopback socket address.
    pub fn local_addr(&self) -> SocketAddr {
        self.invite.addr
    }

    /// Public invite descriptor safe to share with the intended peer.
    pub fn invite(&self) -> &DirectInvite {
        &self.invite
    }

    /// Accept one incoming TLS 1.3 connection, enforce strict hybrid ML-KEM, and verify
    /// mutual RFC 10073 composite authentication over TLS exporter keying material.
    pub fn accept(&self, now_unix: i64) -> Result<DirectSession, DirectError> {
        validate_invite(&self.invite, now_unix)?;
        let (mut stream, _) = self
            .listener
            .accept()
            .map_err(|err| DirectError::Io(err.to_string()))?;
        configure_stream_timeouts(&mut stream)?;

        let provider = Arc::new(strict_pq_provider());
        let server_cfg = ServerConfig::builder_with_provider(provider)
            .with_protocol_versions(&[&rustls::version::TLS13])
            .map_err(|err| DirectError::Tls(err.to_string()))?
            .with_no_client_auth()
            .with_single_cert(
                vec![self.identity.cert_der.clone()],
                self.identity.key_der.clone_key(),
            )
            .map_err(|err| DirectError::Tls(err.to_string()))?;

        let mut conn = ServerConnection::new(Arc::new(server_cfg))
            .map_err(|err| DirectError::Tls(err.to_string()))?;
        complete_server_handshake(&mut conn, &mut stream)?;

        let (tls_protocol, negotiated_group, exporter) =
            extract_tls_facts(&conn, &self.invite.invite_id)?;
        let mut tls = PeerTls::Server(Box::new(StreamOwned::new(conn, stream)));

        let my_proof = build_proof(
            &self.invite.invite_id,
            "listener",
            &self.invite.host_principal,
            &tls_protocol,
            &negotiated_group,
            &exporter,
            &self.host_key,
        )?;
        let my_bytes = encode_frame(&my_proof)?;
        let _ = write_frame(&mut tls, &my_bytes)?;

        let peer_raw = read_raw_frame(&mut tls)?;
        let verified = verify_peer_proof(
            &peer_raw,
            &self.invite.invite_id,
            "connector",
            self.invite.expected_peer_principal.as_deref(),
            self.invite.expected_peer_pq_key_id.as_deref(),
            &tls_protocol,
            &negotiated_group,
            &exporter,
        )?;

        let code = verification_code(self.host_key.key_id(), &verified.key_id, &exporter);
        let peer_verified = self.invite.expected_peer_pq_key_id.is_some();
        Ok(DirectSession {
            tls,
            invite_id: self.invite.invite_id.clone(),
            tls_protocol,
            negotiated_group,
            local_principal: self.invite.host_principal.clone(),
            peer_principal: verified.principal,
            local_pq_key_id: self.host_key.key_id().to_owned(),
            peer_pq_key_id: verified.key_id,
            peer_verified,
            verification_code: code,
            next_send_seq: 0,
            expected_recv_seq: 0,
            bytes_sent: my_bytes.len() as u64,
            bytes_received: (4 + peer_raw.len()) as u64,
        })
    }
}

/// Connect to an out-of-band [`DirectInvite`] over strict hybrid PQ TLS 1.3 (`X25519MLKEM768`)
/// with certificate SHA-256 pinning and mutual exporter-bound composite PQ authentication.
pub fn connect_with_invite(
    invite: &DirectInvite,
    peer_principal: &str,
    peer_key: &PqKey,
    now_unix: i64,
) -> Result<DirectSession, DirectError> {
    validate_invite(invite, now_unix)?;
    validate_principal(peer_principal).map_err(|_| DirectError::InviteInvalid)?;
    if let Some(expected_peer) = &invite.expected_peer_principal
        && expected_peer != peer_principal
    {
        return Err(DirectError::SessionMismatch);
    }
    if let Some(expected_key_id) = &invite.expected_peer_pq_key_id
        && expected_key_id != peer_key.key_id()
    {
        return Err(DirectError::PeerKeyMismatch);
    }

    let mut stream =
        TcpStream::connect(invite.addr).map_err(|err| DirectError::Io(err.to_string()))?;
    configure_stream_timeouts(&mut stream)?;

    let provider = Arc::new(strict_pq_provider());
    let fingerprint_mismatch = Arc::new(AtomicBool::new(false));
    let verifier = Arc::new(PinnedCertVerifier {
        expected_cert_sha256: invite.tls_cert_sha256.clone(),
        fingerprint_mismatch: Arc::clone(&fingerprint_mismatch),
        supported: provider.signature_verification_algorithms,
    });
    let client_cfg = ClientConfig::builder_with_provider(provider)
        .with_protocol_versions(&[&rustls::version::TLS13])
        .map_err(|err| DirectError::Tls(err.to_string()))?
        .dangerous()
        .with_custom_certificate_verifier(verifier)
        .with_no_client_auth();

    let server_name = ServerName::IpAddress(invite.addr.ip().into());
    let mut conn = ClientConnection::new(Arc::new(client_cfg), server_name)
        .map_err(|err| DirectError::Tls(err.to_string()))?;
    complete_client_handshake(&mut conn, &mut stream, &fingerprint_mismatch)?;

    let (tls_protocol, negotiated_group, exporter) = extract_tls_facts(&conn, &invite.invite_id)?;
    let mut tls = PeerTls::Client(Box::new(StreamOwned::new(conn, stream)));

    let peer_raw = read_raw_frame(&mut tls)?;
    let verified = verify_peer_proof(
        &peer_raw,
        &invite.invite_id,
        "listener",
        Some(invite.host_principal.as_str()),
        Some(invite.host_pq_key_id.as_str()),
        &tls_protocol,
        &negotiated_group,
        &exporter,
    )?;

    let my_proof = build_proof(
        &invite.invite_id,
        "connector",
        peer_principal,
        &tls_protocol,
        &negotiated_group,
        &exporter,
        peer_key,
    )?;
    let my_bytes = encode_frame(&my_proof)?;
    let _ = write_frame(&mut tls, &my_bytes)?;

    let code = verification_code(peer_key.key_id(), &verified.key_id, &exporter);
    Ok(DirectSession {
        tls,
        invite_id: invite.invite_id.clone(),
        tls_protocol,
        negotiated_group,
        local_principal: peer_principal.to_owned(),
        peer_principal: verified.principal,
        local_pq_key_id: peer_key.key_id().to_owned(),
        peer_pq_key_id: verified.key_id,
        peer_verified: true,
        verification_code: code,
        next_send_seq: 0,
        expected_recv_seq: 0,
        bytes_sent: my_bytes.len() as u64,
        bytes_received: (4 + peer_raw.len()) as u64,
    })
}

impl DirectSession {
    /// Send one UTF-8 chat line inside a bounded length-prefixed JSON frame.
    pub fn send_text(&mut self, text: &str) -> Result<SentFrame, DirectError> {
        if text.len() > MAX_TEXT_BYTES {
            return Err(DirectError::FrameTooLarge);
        }
        let seq = self.next_send_seq;
        let payload = WireChatMessage {
            kind: "message".to_owned(),
            seq,
            text: text.to_owned(),
        };
        let encoded = encode_frame(&payload)?;
        let written = write_frame(&mut self.tls, &encoded)?;
        self.next_send_seq = self.next_send_seq.saturating_add(1);
        self.bytes_sent = self.bytes_sent.saturating_add(written as u64);
        Ok(SentFrame {
            seq,
            frame_bytes: written,
        })
    }

    /// Receive the next ordered chat message. Refuses oversized frames, duplicate sequences,
    /// skipped sequences, and malformed JSON without advancing `expected_recv_seq`.
    pub fn recv_text(&mut self) -> Result<ReceivedMessage, DirectError> {
        let raw = read_raw_frame(&mut self.tls)?;
        let frame_bytes = 4 + raw.len();
        let text = std::str::from_utf8(&raw).map_err(|_| DirectError::FrameMalformed)?;
        let value =
            agentciv_archive::parse_unique(text).map_err(|_| DirectError::FrameMalformed)?;
        let msg: WireChatMessage =
            serde_json::from_value(value).map_err(|_| DirectError::FrameMalformed)?;
        if msg.kind != "message" {
            return Err(DirectError::FrameMalformed);
        }
        if msg.text.len() > MAX_TEXT_BYTES {
            return Err(DirectError::FrameTooLarge);
        }
        if msg.seq != self.expected_recv_seq {
            return Err(DirectError::ReplayOrReorderRefused);
        }
        self.expected_recv_seq = self.expected_recv_seq.saturating_add(1);
        self.bytes_received = self.bytes_received.saturating_add(frame_bytes as u64);
        Ok(ReceivedMessage {
            sender: self.peer_principal.clone(),
            seq: msg.seq,
            display_text: sanitize_for_display(&msg.text),
            text: msg.text,
            frame_bytes,
            untrusted_data: true,
        })
    }

    /// Current connection status summary (exact shared facts across human `Display` and JSON).
    pub fn status(&self) -> SessionStatus {
        let mut audience = [self.local_principal.clone(), self.peer_principal.clone()];
        audience.sort();
        SessionStatus {
            delivery: "direct_tls_1_3".to_owned(),
            invite_id: self.invite_id.clone(),
            audience,
            tls_protocol: self.tls_protocol.clone(),
            negotiated_group: self.negotiated_group.clone(),
            confidentiality_class: "hybrid_pq_kem_transport_only_no_message_ratchet".to_owned(),
            authentication_class: "pinned_rfc10073_composite_over_tls_exporter".to_owned(),
            peer_verified: self.peer_verified,
            local_principal: self.local_principal.clone(),
            peer_principal: self.peer_principal.clone(),
            local_pq_key_id: self.local_pq_key_id.clone(),
            peer_pq_key_id: self.peer_pq_key_id.clone(),
            verification_code: self.verification_code.clone(),
            delivery_semantics: "online_direct_socket_no_offline_queue".to_owned(),
            presence_or_read_receipts: "none".to_owned(),
            messages_sent: self.next_send_seq,
            messages_received: self.expected_recv_seq,
            bytes_sent: self.bytes_sent,
            bytes_received: self.bytes_received,
        }
    }

    /// Disconnect quietly without sending any leave notice, typing status, or social frame.
    pub fn close_quietly(mut self) {
        let _ = self.tls.flush();
        drop(self.tls);
    }
}

/// Strip ANSI escape sequences (CSI/OSC), control characters (except `\n` and `\t`),
/// and Unicode bidirectional overrides before showing untrusted peer text in a human terminal.
pub fn sanitize_for_display(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\x1b' {
            match chars.peek().copied() {
                Some('[') => {
                    let _ = chars.next();
                    for next in chars.by_ref() {
                        if ('\u{40}'..='\u{7e}').contains(&next) {
                            break;
                        }
                    }
                }
                Some(']') => {
                    let _ = chars.next();
                    while let Some(next) = chars.next() {
                        if next == '\x07' {
                            break;
                        }
                        if next == '\x1b' && chars.peek() == Some(&'\\') {
                            let _ = chars.next();
                            break;
                        }
                    }
                }
                _ => {}
            }
            continue;
        }
        if is_disallowed_display_char(ch) {
            continue;
        }
        out.push(ch);
    }
    out
}

fn is_disallowed_display_char(ch: char) -> bool {
    if ch.is_control() && !matches!(ch, '\n' | '\t') {
        return true;
    }
    matches!(
        ch,
        '\u{061c}' | '\u{200e}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'
    )
}

fn configure_stream_timeouts(stream: &mut TcpStream) -> Result<(), DirectError> {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(SOCKET_IO_TIMEOUT));
    let _ = stream.set_write_timeout(Some(SOCKET_IO_TIMEOUT));
    Ok(())
}

fn complete_server_handshake(
    conn: &mut ServerConnection,
    stream: &mut TcpStream,
) -> Result<(), DirectError> {
    while conn.is_handshaking() {
        conn.complete_io(stream)
            .map_err(|err| classify_handshake_io_error(err, false))?;
    }
    Ok(())
}

fn complete_client_handshake(
    conn: &mut ClientConnection,
    stream: &mut TcpStream,
    fingerprint_mismatch: &AtomicBool,
) -> Result<(), DirectError> {
    while conn.is_handshaking() {
        conn.complete_io(stream).map_err(|err| {
            classify_handshake_io_error(err, fingerprint_mismatch.load(Ordering::SeqCst))
        })?;
    }
    Ok(())
}

fn classify_handshake_io_error(err: std::io::Error, fingerprint_mismatch: bool) -> DirectError {
    if fingerprint_mismatch {
        return DirectError::PeerFingerprintMismatch;
    }
    if let Some(rustls_err) = err
        .get_ref()
        .and_then(|inner| inner.downcast_ref::<RustlsError>())
    {
        return classify_rustls_handshake_error(rustls_err);
    }
    if matches!(
        err.kind(),
        ErrorKind::InvalidData | ErrorKind::ConnectionReset | ErrorKind::ConnectionAborted
    ) {
        let msg = err.to_string();
        if msg.contains("NoKxGroupsInCommon")
            || msg.contains("HandshakeFailure")
            || msg.contains("ProtocolVersion")
            || msg.contains("InappropriateHandshakeMessage")
        {
            return DirectError::ClassicalDowngradeRefused;
        }
    }
    DirectError::Io(err.to_string())
}

fn classify_rustls_handshake_error(err: &RustlsError) -> DirectError {
    match err {
        RustlsError::InvalidCertificate(_) => DirectError::PeerFingerprintMismatch,
        RustlsError::InappropriateHandshakeMessage { .. }
        | RustlsError::PeerIncompatible(_)
        | RustlsError::PeerSentOversizedRecord
        | RustlsError::AlertReceived(rustls::AlertDescription::HandshakeFailure)
        | RustlsError::AlertReceived(rustls::AlertDescription::ProtocolVersion) => {
            DirectError::ClassicalDowngradeRefused
        }
        other => DirectError::Tls(other.to_string()),
    }
}

fn extract_tls_facts<S: rustls::SideData>(
    conn: &rustls::ConnectionCommon<S>,
    invite_id: &str,
) -> Result<(String, String, [u8; EXPORTER_BYTES]), DirectError> {
    if conn.protocol_version() != Some(ProtocolVersion::TLSv1_3) {
        return Err(DirectError::ClassicalDowngradeRefused);
    }
    let group = conn
        .negotiated_key_exchange_group()
        .map(|kx| format!("{:?}", kx.name()))
        .unwrap_or_default();
    if !group.contains("MLKEM") {
        return Err(DirectError::ClassicalDowngradeRefused);
    }
    let exporter = conn
        .export_keying_material(
            [0u8; EXPORTER_BYTES],
            EXPORTER_LABEL,
            Some(invite_id.as_bytes()),
        )
        .map_err(|err| DirectError::Tls(err.to_string()))?;
    Ok(("TLS1.3".to_owned(), group, exporter))
}

struct AuthPreimageInput<'a> {
    invite_id: &'a str,
    role: &'a str,
    principal: &'a str,
    tls_protocol: &'a str,
    tls_group: &'a str,
    exporter_sha256: &'a str,
    alg: &'a str,
    key_id: &'a str,
}

fn auth_preimage(input: &AuthPreimageInput<'_>) -> Vec<u8> {
    format!(
        "{AUTH_PREIMAGE_LABEL}\ninvite_id={}\nrole={}\nprincipal={}\n\
         tls_protocol={}\ntls_group={}\nexporter_sha256={}\n\
         alg={}\nkey_id={}\n",
        input.invite_id,
        input.role,
        input.principal,
        input.tls_protocol,
        input.tls_group,
        input.exporter_sha256,
        input.alg,
        input.key_id,
    )
    .into_bytes()
}

fn build_proof(
    invite_id: &str,
    role: &str,
    principal: &str,
    tls_protocol: &str,
    tls_group: &str,
    exporter: &[u8; EXPORTER_BYTES],
    key: &PqKey,
) -> Result<HandshakeProof, DirectError> {
    let exporter_sha256 = sha256_hex(exporter);
    let preimage = auth_preimage(&AuthPreimageInput {
        invite_id,
        role,
        principal,
        tls_protocol,
        tls_group,
        exporter_sha256: &exporter_sha256,
        alg: key.alg(),
        key_id: key.key_id(),
    });
    let sig = key
        .seal_key()
        .sign(&preimage, MlDsaRandomness::Hedged)
        .map_err(|_| DirectError::RandomnessUnavailable)?;
    Ok(HandshakeProof {
        kind: "auth_proof".to_owned(),
        invite_id: invite_id.to_owned(),
        role: role.to_owned(),
        principal: principal.to_owned(),
        tls_protocol: tls_protocol.to_owned(),
        tls_group: tls_group.to_owned(),
        exporter_sha256,
        alg: key.seal_key().alg(),
        pubkey_b64: encode_base64(key.seal_key().pubkey()),
        signature_b64: encode_base64(&sig),
    })
}

struct VerifiedPeer {
    principal: String,
    key_id: String,
}

#[allow(clippy::too_many_arguments)]
fn verify_peer_proof(
    raw: &[u8],
    expected_invite_id: &str,
    expected_role: &str,
    expected_principal: Option<&str>,
    expected_key_id: Option<&str>,
    expected_tls_protocol: &str,
    expected_tls_group: &str,
    exporter: &[u8; EXPORTER_BYTES],
) -> Result<VerifiedPeer, DirectError> {
    let text = std::str::from_utf8(raw).map_err(|_| DirectError::AttestationInvalid)?;
    let value =
        agentciv_archive::parse_unique(text).map_err(|_| DirectError::AttestationInvalid)?;
    let proof: HandshakeProof =
        serde_json::from_value(value).map_err(|_| DirectError::AttestationInvalid)?;
    if proof.kind != "auth_proof" {
        return Err(DirectError::AttestationInvalid);
    }
    if matches!(proof.alg, SealAlgorithm::Ed25519) {
        return Err(DirectError::KeyClassical);
    }
    if proof.invite_id != expected_invite_id
        || proof.role != expected_role
        || proof.tls_protocol != expected_tls_protocol
        || proof.tls_group != expected_tls_group
        || proof.exporter_sha256 != sha256_hex(exporter)
    {
        return Err(DirectError::SessionMismatch);
    }
    validate_principal(&proof.principal).map_err(|_| DirectError::AttestationInvalid)?;
    if let Some(expected) = expected_principal
        && proof.principal != expected
    {
        return Err(DirectError::SessionMismatch);
    }

    let pubkey = decode_base64(&proof.pubkey_b64).ok_or(DirectError::AttestationInvalid)?;
    let sig = decode_base64(&proof.signature_b64).ok_or(DirectError::AttestationInvalid)?;
    if pubkey.len() != proof.alg.pubkey_len() || sig.len() != proof.alg.signature_len() {
        return Err(DirectError::AttestationInvalid);
    }
    let key_id = compute_key_id(proof.alg, &pubkey);
    if let Some(pinned) = expected_key_id
        && key_id != pinned
    {
        return Err(DirectError::PeerKeyMismatch);
    }

    let preimage = auth_preimage(&AuthPreimageInput {
        invite_id: &proof.invite_id,
        role: &proof.role,
        principal: &proof.principal,
        tls_protocol: &proof.tls_protocol,
        tls_group: &proof.tls_group,
        exporter_sha256: &proof.exporter_sha256,
        alg: proof.alg.as_str(),
        key_id: &key_id,
    });
    DefaultSealVerifier
        .verify(proof.alg, &pubkey, &preimage, &sig)
        .map_err(|_| DirectError::AttestationInvalid)?;

    Ok(VerifiedPeer {
        principal: proof.principal,
        key_id,
    })
}

fn verification_code(key_a: &str, key_b: &str, exporter: &[u8; EXPORTER_BYTES]) -> String {
    let (first, second) = if key_a <= key_b {
        (key_a, key_b)
    } else {
        (key_b, key_a)
    };
    let mut hasher = Sha256::new();
    hasher.update(b"agentciv-direct-code/1\n");
    hasher.update(first.as_bytes());
    hasher.update(b"\n");
    hasher.update(second.as_bytes());
    hasher.update(b"\n");
    hasher.update(exporter);
    let digest = hasher.finalize();
    format!(
        "{:02X}{:02X}-{:02X}{:02X}-{:02X}{:02X}-{:02X}{:02X}",
        digest[0], digest[1], digest[2], digest[3], digest[4], digest[5], digest[6], digest[7]
    )
}

fn encode_frame<T: Serialize>(value: &T) -> Result<Vec<u8>, DirectError> {
    let json = serde_json::to_vec(value).map_err(|_| DirectError::FrameMalformed)?;
    if json.len() > MAX_FRAME_BYTES {
        return Err(DirectError::FrameTooLarge);
    }
    let len = u32::try_from(json.len()).map_err(|_| DirectError::FrameTooLarge)?;
    let mut frame = Vec::with_capacity(4 + json.len());
    frame.extend_from_slice(&len.to_be_bytes());
    frame.extend_from_slice(&json);
    Ok(frame)
}

fn write_frame(tls: &mut impl Write, frame: &[u8]) -> Result<usize, DirectError> {
    tls.write_all(frame)
        .and_then(|()| tls.flush())
        .map_err(|err| DirectError::Io(err.to_string()))?;
    Ok(frame.len())
}

fn read_raw_frame(tls: &mut impl Read) -> Result<Vec<u8>, DirectError> {
    let mut len_buf = [0u8; 4];
    tls.read_exact(&mut len_buf)
        .map_err(|err| DirectError::Io(err.to_string()))?;
    let len = usize::try_from(u32::from_be_bytes(len_buf)).unwrap_or(usize::MAX);
    if len == 0 {
        return Err(DirectError::FrameMalformed);
    }
    if len > MAX_FRAME_BYTES {
        return Err(DirectError::FrameTooLarge);
    }
    let mut payload = vec![0u8; len];
    tls.read_exact(&mut payload)
        .map_err(|err| DirectError::Io(err.to_string()))?;
    Ok(payload)
}
