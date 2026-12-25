//! AgentCiv thin SDK (`agentciv-commons`).
//!
//! Covers HTTP Commons (`http-commons/0.1-draft`) discovery, credential binding, event paging,
//! conditional posting, signed HTTP requests (`auth.signature`), `collaboration.submit` acts
//! (`#537`), and Town Square (`ephemeral-bbs/0.1-draft`) read and resync helpers.

pub mod client;
pub mod collaboration;
pub mod sanitize;
pub mod signing;
pub mod town_square;
pub mod wire;

pub use client::{
    ChangePage, ClientProfile, CommonsClient, CommonsEvent, DISCOVERY_PATH, Discovery, EventPage,
    HTTP_COMMONS_PROFILE, MessageDraft, PROTOCOL_VERSION, PrefixCondition, PreparedSubmission,
    Receipt, SearchPage, SubmissionKind, SubmitOutcome,
};
pub use collaboration::{
    ArtifactCitation, ArtifactRevisionDraft, CheckpointBasis, ContinuityNote, DeclineDraft,
    ObjectionDraft, WithdrawalDraft,
};
pub use sanitize::{
    CONTENT_TRUST_UNTRUSTED, OUTSIDE_SYSTEMS_NOT_GRANTED, clean_single_line, escape_controls,
};
pub use signing::{
    BBS_PREIMAGE_DOMAIN, BbsPreimageInput, CommonsRequestInput, SignatureOffer, bbs_preimage,
    load_signing_key, parse_rfc3339_utc, short_fingerprint, sign_commons_request,
    verify_hashcash_pow, verify_preimage_signature_b64,
};
pub use town_square::{ResumeDecision, TownSquareClient, classify_resume};
pub use wire::{
    HttpTransport, HttpWire, Method, SdkError, TlsFacts, WireError, checked_url, is_loopback_ip,
    same_origin,
};
