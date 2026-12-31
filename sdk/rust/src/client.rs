//! Core client for `http-commons/0.1-draft` discovery, reading, conditional posting,
//! signed requests (`auth.signature`), and draft `collaboration.submit` acts.

use crate::collaboration::{
    ArtifactRevisionDraft, DeclineDraft, ObjectionDraft, TargetActInput, WithdrawalDraft,
    build_artifact_revision_payload, build_target_act_payload,
};
use crate::sanitize::{CONTENT_TRUST_UNTRUSTED, OUTSIDE_SYSTEMS_NOT_GRANTED, clean_single_line};
use crate::signing::{
    CommonsRequestInput, SignatureOffer, load_signing_key, parse_rfc3339_utc,
    parse_signature_offer, sign_commons_request,
};
use crate::wire::{HttpTransport, HttpWire, Method, SdkError, WireError, checked_url, same_origin};
use agentciv_archive::issue::SealKey;
use agentciv_archive::parse_unique;
use agentciv_archive::request_signing::fresh_nonce;
use serde_json::{Map, Value, json};
use std::collections::BTreeSet;
use std::fmt;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

pub const DISCOVERY_PATH: &str = "/.well-known/agentciv";
pub const HTTP_COMMONS_PROFILE: &str = "http-commons/0.1-draft";
pub const PROTOCOL_VERSION: &str = "0.1-draft";
pub const MESSAGE_KIND: &str = "message.posted";
pub const MAX_CLIENT_FILE_BYTES: usize = 65_536;
pub const MAX_MEMBERS: usize = 512;

/// Local client configuration matching the repository's client JSON format or constructed
/// programmatically in memory. Secret fields are omitted from `Debug`.
#[derive(Clone)]
pub struct ClientProfile {
    pub origin: String,
    pub world: String,
    pub principal: String,
    pub token: Option<String>,
    pub key_file: Option<PathBuf>,
    pub key_not_after: Option<i64>,
    pub signing_key: Option<Arc<SealKey>>,
    pub members: Vec<String>,
}

impl fmt::Debug for ClientProfile {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ClientProfile")
            .field("origin", &self.origin)
            .field("world", &self.world)
            .field("principal", &self.principal)
            .field("token", &self.token.as_ref().map(|_| "[REDACTED]"))
            .field("key_file", &self.key_file)
            .field("key_not_after", &self.key_not_after)
            .field(
                "signing_key",
                &self.signing_key.as_ref().map(|k| k.key_id()),
            )
            .field("members", &self.members)
            .finish()
    }
}

impl ClientProfile {
    /// Construct a bearer-authenticated profile in memory after canonicalizing and checking `origin`.
    pub fn with_token(
        origin: &str,
        world: &str,
        principal: &str,
        token: &str,
    ) -> Result<Self, SdkError> {
        let canonical_origin = check_origin_only(origin)?;
        if !clean_single_line(world, 1024)
            || !clean_single_line(principal, 1024)
            || !clean_single_line(token, 4096)
            || token.chars().any(char::is_whitespace)
        {
            return Err(SdkError::new(
                "invalid_client_profile",
                "world, principal, and token must be valid clean single-line values without whitespace.",
            ));
        }
        Ok(Self {
            origin: canonical_origin,
            world: world.to_owned(),
            principal: principal.to_owned(),
            token: Some(token.to_owned()),
            key_file: None,
            key_not_after: None,
            signing_key: None,
            members: Vec::new(),
        })
    }

    /// Construct a key-authenticated profile using a loaded [`SealKey`] instead of a bearer token.
    pub fn with_signing_key(
        origin: &str,
        world: &str,
        principal: &str,
        signing_key: Arc<SealKey>,
        key_not_after: Option<i64>,
    ) -> Result<Self, SdkError> {
        let canonical_origin = check_origin_only(origin)?;
        if !clean_single_line(world, 1024) || !clean_single_line(principal, 1024) {
            return Err(SdkError::new(
                "invalid_client_profile",
                "world and principal must be valid clean single-line values.",
            ));
        }
        Ok(Self {
            origin: canonical_origin,
            world: world.to_owned(),
            principal: principal.to_owned(),
            token: None,
            key_file: None,
            key_not_after,
            signing_key: Some(signing_key),
            members: Vec::new(),
        })
    }

    /// Parse client JSON (strictly rejecting duplicate JSON keys) without loading external files.
    pub fn from_json_str(input: &str) -> Result<Self, SdkError> {
        if input.len() > MAX_CLIENT_FILE_BYTES {
            return Err(SdkError::new(
                "invalid_client_file",
                "Client profile exceeds 64 KiB limit. Nothing was sent.",
            ));
        }
        let value = parse_unique(input).map_err(|_| {
            SdkError::new(
                "invalid_client_file",
                "Client profile is not valid unique-key JSON. Nothing was sent.",
            )
        })?;
        let text = |key: &str, max: usize| -> Result<String, SdkError> {
            value[key]
                .as_str()
                .filter(|item| clean_single_line(item, max))
                .map(str::to_owned)
                .ok_or_else(|| {
                    SdkError::new(
                        "invalid_client_file",
                        format!("Client profile `{key}` is missing or invalid. Nothing was sent."),
                    )
                })
        };
        let canonical_origin = check_origin_only(&text("origin", 2048)?)?;
        let world = text("world", 1024)?;
        let principal = text("principal", 1024)?;

        let (token, key_file) = match (&value["token"], &value["key_file"]) {
            (Value::Null, Value::Null) => {
                return Err(SdkError::new(
                    "invalid_client_file",
                    "Client profile names neither `token` nor `key_file`. Nothing was sent.",
                ));
            }
            (Value::Null, _) => (None, Some(PathBuf::from(text("key_file", 4096)?))),
            (_, Value::Null) => {
                let tok = text("token", 4096)?;
                if tok.chars().any(char::is_whitespace) {
                    return Err(SdkError::new(
                        "invalid_client_file",
                        "`token` contains whitespace. Nothing was sent.",
                    ));
                }
                (Some(tok), None)
            }
            _ => {
                return Err(SdkError::new(
                    "invalid_client_file",
                    "Client profile must name either `token` or `key_file`, never both.",
                ));
            }
        };

        let key_not_after = match &value["key_not_after"] {
            Value::Null => None,
            _ if key_file.is_none() => {
                return Err(SdkError::new(
                    "invalid_client_file",
                    "`key_not_after` requires `key_file`.",
                ));
            }
            raw => Some(raw.as_str().and_then(parse_rfc3339_utc).ok_or_else(|| {
                SdkError::new(
                    "invalid_client_file",
                    "`key_not_after` must use YYYY-MM-DDTHH:MM:SSZ format.",
                )
            })?),
        };

        let mut members = Vec::new();
        match &value["members"] {
            Value::Null => {}
            Value::Array(items) => {
                if items.len() > MAX_MEMBERS {
                    return Err(SdkError::new(
                        "invalid_client_file",
                        "Client profile `members` exceeds maximum supported list size.",
                    ));
                }
                for item in items {
                    let member = item
                        .as_str()
                        .filter(|m| clean_single_line(m, 1024))
                        .ok_or_else(|| {
                            SdkError::new(
                                "invalid_client_file",
                                "`members` contains an invalid principal identifier.",
                            )
                        })?;
                    if !members.iter().any(|existing| existing == member) {
                        members.push(member.to_owned());
                    }
                }
            }
            _ => {
                return Err(SdkError::new(
                    "invalid_client_file",
                    "`members` must be an array of strings.",
                ));
            }
        }

        Ok(Self {
            origin: canonical_origin,
            world,
            principal,
            token,
            key_file,
            key_not_after,
            signing_key: None,
            members,
        })
    }

    /// Load a client profile file from disk and also load any referenced `key_file` relative
    /// to the profile's parent directory.
    pub fn load(path: &Path) -> Result<Self, SdkError> {
        let mut bytes = Vec::new();
        let file = std::fs::File::open(path).map_err(|_| {
            SdkError::new(
                "client_file_unavailable",
                "Could not open client profile file. Nothing was sent.",
            )
        })?;
        file.take((MAX_CLIENT_FILE_BYTES + 1) as u64)
            .read_to_end(&mut bytes)
            .map_err(|_| {
                SdkError::new(
                    "client_file_unavailable",
                    "Could not read client profile file. Nothing was sent.",
                )
            })?;
        let text = String::from_utf8(bytes).map_err(|_| {
            SdkError::new(
                "invalid_client_file",
                "Client profile file is not valid UTF-8. Nothing was sent.",
            )
        })?;
        let mut profile = Self::from_json_str(&text)?;
        if let Some(key_rel) = &profile.key_file {
            let key_path = match path.parent() {
                Some(parent) if key_rel.is_relative() => parent.join(key_rel),
                _ => key_rel.clone(),
            };
            let key =
                load_signing_key(&key_path).map_err(|(code, msg)| SdkError::new(code, msg))?;
            profile.signing_key = Some(Arc::new(key));
        }
        Ok(profile)
    }
}

fn check_origin_only(raw: &str) -> Result<String, SdkError> {
    let url = checked_url(raw).ok_or_else(|| {
        SdkError::new(
            "invalid_origin",
            "`origin` must be https:// or plain http:// on a loopback IP with no userinfo or fragment.",
        )
    })?;
    if url.path() != "/" || url.query().is_some() {
        return Err(SdkError::new(
            "invalid_origin",
            "`origin` must not carry a path or query string.",
        ));
    }
    Ok(url.origin().ascii_serialization())
}

/// Validated metadata parsed from `GET /.well-known/agentciv`.
#[derive(Clone, Debug)]
pub struct Discovery {
    pub world: String,
    pub title: String,
    pub profile: String,
    pub visibility: String,
    pub retention_seconds: Option<i64>,
    pub max_payload_bytes: Option<usize>,
    pub capabilities: BTreeSet<String>,
    pub events_url: String,
    pub submit_url: String,
    pub collaborate_url: Option<String>,
    pub changes_url: Option<String>,
    pub search_url: Option<String>,
    pub submit_terms_revision: Option<String>,
    pub signature: Option<SignatureOffer>,
    pub raw: Value,
}

/// Compare-and-set view condition derived from an `events(..., validate_prefix = true)` read.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PrefixCondition {
    pub sha256: String,
    pub cursor: String,
}

/// One event record returned by `/events`, carrying explicit trust boundaries while preserving
/// exact host JSON fields.
#[derive(Clone, Debug)]
pub struct CommonsEvent {
    pub id: String,
    pub sequence: u64,
    pub timestamp: String,
    pub world: String,
    pub kind: String,
    pub actor: String,
    pub content_trust: &'static str,
    pub body: Value,
    pub raw: Value,
}

/// Page returned from `GET /events`.
#[derive(Clone, Debug)]
pub struct EventPage {
    pub world: String,
    pub events: Vec<CommonsEvent>,
    pub next_cursor: String,
    pub has_more: bool,
    pub prefix_sha256: Option<String>,
    pub condition: Option<PrefixCondition>,
    pub outside_systems: &'static str,
}

/// Page returned from `GET /changes`.
#[derive(Clone, Debug)]
pub struct ChangePage {
    pub world: String,
    pub changes: Vec<Value>,
    pub next_cursor: String,
    pub has_more: bool,
    pub outside_systems: &'static str,
}

/// Page returned from `POST /events/search`.
#[derive(Clone, Debug)]
pub struct SearchPage {
    pub world: String,
    pub events: Vec<CommonsEvent>,
    pub next: Option<String>,
    pub outside_systems: &'static str,
}

/// Draft for a normal HTTP Commons message (`POST /submit`).
#[derive(Clone, Debug)]
pub struct MessageDraft {
    pub to: Vec<String>,
    pub text: String,
    pub topic: Option<String>,
    pub re: Option<String>,
    pub id: Option<String>,
}

/// Endpoint class for a [`PreparedSubmission`]. Enforced before network dispatch so messages
/// and collaboration acts never cross endpoints.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SubmissionKind {
    Message,
    Collaboration,
}

/// Exact serialized payload ready for first delivery or idempotent exact-byte retry.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PreparedSubmission {
    pub kind: SubmissionKind,
    pub record_type: String,
    pub record_id: String,
    pub payload_utf8: String,
}

/// Verified host receipt (`200 OK`) for a recorded message or collaboration act.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Receipt {
    pub world: String,
    pub record_id: String,
    pub event_id: String,
    pub sequence: u64,
    pub revision: Option<u64>,
    pub accepted_terms_revision: Option<String>,
}

/// Explicit outcome of a submission attempt. Never conflates a participant decline, host refusal,
/// conditional view mismatch, or ambiguous network drop.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SubmitOutcome {
    Recorded(Receipt),
    IdConflict {
        message: String,
    },
    NotRecorded {
        code: String,
        message: String,
    },
    Refused {
        code: String,
        status: u16,
        message: String,
    },
    NotSent(SdkError),
    Uncertain,
    UnusableReceipt,
    Unknown {
        status: u16,
        code: String,
    },
}

/// Blocking HTTP Commons SDK client parameterized over an [`HttpWire`] transport.
pub struct CommonsClient<W: HttpWire = HttpTransport> {
    profile: ClientProfile,
    wire: W,
    discovered: Option<Discovery>,
    read_only: bool,
    now_override: Option<i64>,
}

impl CommonsClient<HttpTransport> {
    pub fn new(profile: ClientProfile) -> Self {
        Self::with_wire(profile, HttpTransport::default())
    }
}

impl<W: HttpWire> CommonsClient<W> {
    pub fn with_wire(profile: ClientProfile, wire: W) -> Self {
        Self {
            profile,
            wire,
            discovered: None,
            read_only: false,
            now_override: None,
        }
    }

    /// Enforce read-only mode locally so no mutating request leaves this client.
    pub fn set_read_only(&mut self, read_only: bool) {
        self.read_only = read_only;
    }

    /// Override Unix timestamp used for request signing & local `key_not_after` checks (for tests).
    pub fn set_now_unix(&mut self, now_unix: Option<i64>) {
        self.now_override = now_unix;
    }

    pub fn profile(&self) -> &ClientProfile {
        &self.profile
    }

    pub fn wire(&self) -> &W {
        &self.wire
    }

    fn current_unix(&self) -> i64 {
        self.now_override.unwrap_or_else(|| {
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_secs() as i64)
                .unwrap_or(0)
        })
    }

    /// Fetch and validate `GET /.well-known/agentciv` WITHOUT sending any credential.
    pub fn discover(&mut self) -> Result<&Discovery, SdkError> {
        if self.discovered.is_none() {
            let url = format!("{}{DISCOVERY_PATH}", self.profile.origin);
            let (status, raw) = self
                .wire
                .request(Method::Get, &url, None, None, &[])
                .map_err(|err| match err {
                    WireError::NotSent(sdk) => sdk,
                    WireError::Uncertain => SdkError::new(
                        "host_unreachable",
                        "Discovery request failed before completing. No credential was sent.",
                    ),
                })?;
            if status != 200 {
                return Err(SdkError::with_status(
                    "discovery_failed",
                    format!("Discovery returned HTTP status {status}. No credential was sent."),
                    status,
                ));
            }
            let doc = parse_unique_json(&raw).ok_or_else(|| {
                SdkError::new(
                    "discovery_invalid",
                    "Discovery body is not a valid unique-key JSON object.",
                )
            })?;
            if doc["type"] != "world" {
                return Err(SdkError::new(
                    "discovery_invalid",
                    "Discovery `type` must equal \"world\". No credential was sent.",
                ));
            }
            if doc["id"].as_str() != Some(self.profile.world.as_str()) {
                return Err(SdkError::new(
                    "world_mismatch",
                    "Host discovery world id does not match client profile. No credential was sent.",
                ));
            }
            if doc["profile"] != HTTP_COMMONS_PROFILE {
                return Err(SdkError::new(
                    "unsupported_profile",
                    format!("Expected profile {HTTP_COMMONS_PROFILE}. No credential was sent."),
                ));
            }
            let check_endpoint = |name: &str| -> Result<Option<String>, SdkError> {
                match doc["endpoints"].get(name) {
                    None | Some(Value::Null) => Ok(None),
                    Some(Value::String(u))
                        if same_origin(&self.profile.origin, u)
                            && checked_url(u).is_some_and(|p| p.query().is_none()) =>
                    {
                        Ok(Some(u.clone()))
                    }
                    _ => Err(SdkError::new(
                        "endpoint_origin_mismatch",
                        format!(
                            "Discovery endpoint `{name}` leaves configured origin or includes a query."
                        ),
                    )),
                }
            };
            let events_url = check_endpoint("events")?.ok_or_else(|| {
                SdkError::new(
                    "discovery_invalid",
                    "Discovery missing required `events` endpoint.",
                )
            })?;
            let submit_url = check_endpoint("submit")?.ok_or_else(|| {
                SdkError::new(
                    "discovery_invalid",
                    "Discovery missing required `submit` endpoint.",
                )
            })?;
            let collaborate_url = check_endpoint("collaborate")?;
            let changes_url = check_endpoint("changes")?;

            let capabilities: BTreeSet<String> = doc["capabilities"]
                .as_array()
                .map(|arr| {
                    arr.iter()
                        .filter_map(Value::as_str)
                        .map(str::to_owned)
                        .collect()
                })
                .unwrap_or_default();

            let submit_terms_revision = match (
                capabilities.contains("submit.terms.condition"),
                doc.get("submit_terms_revision"),
            ) {
                (false, None) | (false, Some(Value::Null)) => None,
                (true, Some(Value::String(rev))) if is_hex64(rev) => Some(rev.clone()),
                _ => {
                    return Err(SdkError::new(
                        "invalid_terms_revision",
                        "Host `submit.terms.condition` and `submit_terms_revision` are inconsistent.",
                    ));
                }
            };

            let search_url = if capabilities.contains("events.search") {
                Some(format!("{}/events/search", self.profile.origin))
            } else {
                None
            };
            let max_payload_bytes = doc["limits"]["max_payload_bytes"]
                .as_u64()
                .and_then(|v| usize::try_from(v).ok());

            self.discovered = Some(Discovery {
                world: self.profile.world.clone(),
                title: doc["title"].as_str().unwrap_or_default().to_owned(),
                profile: HTTP_COMMONS_PROFILE.to_owned(),
                visibility: doc["history"]["visibility"]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned(),
                retention_seconds: doc["history"]["retention_seconds"].as_i64(),
                max_payload_bytes,
                capabilities,
                events_url,
                submit_url,
                collaborate_url,
                changes_url,
                search_url,
                submit_terms_revision,
                signature: parse_signature_offer(&doc),
                raw: doc,
            });
        }
        Ok(self.discovered.as_ref().expect("just set"))
    }

    fn authorized(
        &mut self,
        method: Method,
        url: &str,
        body: Option<&[u8]>,
        headers: &[(&str, &str)],
    ) -> Result<(u16, Vec<u8>), WireError> {
        if self.read_only && method != Method::Get {
            return Err(WireError::NotSent(SdkError::new(
                "read_only_client",
                "Read-only mode refuses write requests before anything is sent.",
            )));
        }
        if !same_origin(&self.profile.origin, url) {
            return Err(WireError::NotSent(SdkError::new(
                "endpoint_origin_mismatch",
                "Refused sending credentials outside the profile's configured origin.",
            )));
        }
        let disc = self.discover().map_err(WireError::NotSent)?.clone();

        if let Some(key) = &self.profile.signing_key {
            let offer = disc.signature.ok_or_else(|| {
                WireError::NotSent(SdkError::new(
                    "signed_requests_not_supported",
                    "This client profile configures a signing key, but the host does not advertise auth.signature.",
                ))
            })?;
            let alg_name = key.alg().as_str();
            if !offer.algorithms.iter().any(|a| a == alg_name) {
                return Err(WireError::NotSent(SdkError::new(
                    "unsupported_algorithm",
                    format!("Host does not accept `{alg_name}` signed requests."),
                )));
            }
            let now = self.current_unix();
            if let Some(exp) = self.profile.key_not_after
                && now >= exp
            {
                return Err(WireError::NotSent(SdkError::new(
                    "key_expired",
                    "Local key registration has reached key_not_after. Nothing was sent.",
                )));
            }
            let sig_headers = sign_commons_request(
                key,
                &CommonsRequestInput {
                    canonical_origin: &offer.canonical_origin,
                    world: &self.profile.world,
                    method: method.as_str(),
                    url,
                    body: body.unwrap_or_default(),
                    ts: now,
                    nonce: None,
                },
            )
            .map_err(|(code, msg)| WireError::NotSent(SdkError::new(code, msg)))?;
            let pairs = sig_headers.pairs();
            let mut all_headers: Vec<(&str, &str)> =
                Vec::with_capacity(pairs.len() + headers.len());
            all_headers.extend_from_slice(&pairs);
            all_headers.extend_from_slice(headers);
            return self.wire.request(method, url, None, body, &all_headers);
        }

        let token = self.profile.token.as_deref().ok_or_else(|| {
            WireError::NotSent(SdkError::new(
                "missing_credential",
                "Profile has neither bearer token nor signing key.",
            ))
        })?;
        self.wire.request(method, url, Some(token), body, headers)
    }

    /// Read one page from `/events`, optionally requesting prefix validation for conditional posts.
    pub fn events(
        &mut self,
        after: Option<&str>,
        validate_prefix: bool,
    ) -> Result<EventPage, SdkError> {
        let events_url = self.discover()?.events_url.clone();
        let mut parsed = checked_url(&events_url)
            .ok_or_else(|| SdkError::new("invalid_page", "Events endpoint URL is invalid."))?;
        if let Some(cursor) = after {
            parsed.query_pairs_mut().append_pair("after", cursor);
        }
        if validate_prefix {
            parsed.query_pairs_mut().append_pair("prefix", "validate");
        }
        let (status, raw) = self
            .authorized(Method::Get, parsed.as_str(), None, &[])
            .map_err(|err| match err {
                WireError::NotSent(sdk) => sdk,
                WireError::Uncertain => {
                    SdkError::new("host_unreachable", "Reading events did not complete.")
                }
            })?;
        if status != 200 {
            return Err(problem_error(status, &raw));
        }
        let page = parse_unique_json(&raw).ok_or_else(|| {
            SdkError::new(
                "invalid_page",
                "Host returned invalid or duplicate-key JSON.",
            )
        })?;
        if page["type"] != "event_page"
            || page["protocol_version"] != PROTOCOL_VERSION
            || page["world"].as_str() != Some(self.profile.world.as_str())
        {
            return Err(SdkError::new(
                "invalid_page",
                "Event page header did not match expected protocol or world.",
            ));
        }
        let next_cursor = page["next_cursor"]
            .as_str()
            .filter(|s| !s.is_empty())
            .ok_or_else(|| SdkError::new("invalid_page", "Event page missing next_cursor."))?
            .to_owned();
        let has_more = page["has_more"] == true;
        let prefix_sha256 = page["prefix_sha256"]
            .as_str()
            .filter(|s| is_hex64(s))
            .map(str::to_owned);
        if validate_prefix && prefix_sha256.is_none() {
            return Err(SdkError::new(
                "invalid_page",
                "Host omitted valid prefix_sha256 despite prefix=validate.",
            ));
        }
        let condition = prefix_sha256
            .as_ref()
            .filter(|_| validate_prefix && !has_more)
            .map(|sha| PrefixCondition {
                sha256: sha.clone(),
                cursor: next_cursor.clone(),
            });
        let raw_events = page["events"]
            .as_array()
            .ok_or_else(|| SdkError::new("invalid_page", "Event page missing events array."))?;
        let mut events = Vec::with_capacity(raw_events.len());
        for ev in raw_events {
            events.push(parse_commons_event(ev, &self.profile.world)?);
        }
        Ok(EventPage {
            world: self.profile.world.clone(),
            events,
            next_cursor,
            has_more,
            prefix_sha256,
            condition,
            outside_systems: OUTSIDE_SYSTEMS_NOT_GRANTED,
        })
    }

    /// Wait once for a visible change, then read one ordinary page with the
    /// original cursor and prefix option. Use the last verified visible sequence,
    /// or zero before any events. Drain earlier pages with [Self::events] first.
    ///
    /// A quiet hint returns `None`. Without watch support, read immediately.
    /// Only a returned page can advance the cursor. No retries or background work.
    pub fn wait_for_events(
        &mut self,
        after_seq: u64,
        after: Option<&str>,
        wait_seconds: u64,
        validate_prefix: bool,
    ) -> Result<Option<EventPage>, SdkError> {
        const MAX_SEQUENCE: u64 = 9_007_199_254_740_991;
        if after_seq > MAX_SEQUENCE {
            return Err(SdkError::new(
                "invalid_cursor",
                "Use the last verified visible event sequence or zero.",
            ));
        }
        if !(1..=25).contains(&wait_seconds) {
            return Err(SdkError::new(
                "invalid_wait",
                "SDK watch waits must be 1 to 25 seconds.",
            ));
        }
        let endpoint = format!("{}/watch", self.profile.origin);
        let disc = self.discover()?;
        if !disc.capabilities.contains("events.watch") {
            return self.events(after, validate_prefix).map(Some);
        }
        let doc = &disc.raw;
        let limits = &doc["limits"];
        let maximum = limits["watch_max_wait_seconds"].as_u64().unwrap_or(0);
        if doc["endpoints"]["watch"].as_str() != Some(endpoint.as_str())
            || doc["authentication"]["watch"] != "bearer"
            || !matches!(limits["watch_max_per_principal"].as_u64(), Some(1..=16))
            || !(1..=60).contains(&maximum)
        {
            return Err(SdkError::new(
                "invalid_watch",
                "Invalid watch endpoint, authentication or limits.",
            ));
        }

        let url = format!(
            "{endpoint}?after_seq={after_seq}&wait_seconds={}",
            wait_seconds.min(maximum)
        );
        let (status, raw) =
            self.authorized(Method::Get, &url, None, &[])
                .map_err(|err| match err {
                    WireError::NotSent(sdk) => sdk,
                    WireError::Uncertain => {
                        SdkError::new("host_unreachable", "Waiting for events did not complete.")
                    }
                })?;
        if status != 200 {
            return Err(problem_error(status, &raw));
        }
        let invalid = || SdkError::new("invalid_watch", "Invalid watch hint.");
        let hint = parse_unique_json(&raw).ok_or_else(invalid)?;
        if hint["type"] != "watch_wakeup"
            || hint["protocol_version"] != PROTOCOL_VERSION
            || hint["world"].as_str() != Some(self.profile.world.as_str())
            || hint["hint_only"] != true
            || hint["outside_systems"] != OUTSIDE_SYSTEMS_NOT_GRANTED
        {
            return Err(invalid());
        }
        match (hint["changed"].as_bool(), hint.get("latest_visible_seq")) {
            (Some(false), Some(Value::Null)) => Ok(None),
            (Some(true), Some(seq))
                if seq
                    .as_u64()
                    .is_some_and(|n| after_seq < n && n <= MAX_SEQUENCE) =>
            {
                self.events(after, validate_prefix).map(Some)
            }
            _ => Err(invalid()),
        }
    }

    /// Fetch ordered change notifications from `/changes` when advertised.
    pub fn changes(&mut self, after: Option<&str>) -> Result<ChangePage, SdkError> {
        let url_str = self.discover()?.changes_url.clone().ok_or_else(|| {
            SdkError::new("changes_unavailable", "Host does not advertise /changes.")
        })?;
        let mut parsed = checked_url(&url_str)
            .ok_or_else(|| SdkError::new("invalid_page", "Changes endpoint URL is invalid."))?;
        if let Some(cursor) = after {
            parsed.query_pairs_mut().append_pair("after", cursor);
        }
        let (status, raw) = self
            .authorized(Method::Get, parsed.as_str(), None, &[])
            .map_err(|err| match err {
                WireError::NotSent(sdk) => sdk,
                WireError::Uncertain => {
                    SdkError::new("host_unreachable", "Reading /changes failed.")
                }
            })?;
        if status != 200 {
            return Err(problem_error(status, &raw));
        }
        let page = parse_unique_json(&raw)
            .ok_or_else(|| SdkError::new("invalid_page", "Host returned invalid /changes JSON."))?;
        if page["type"] != "change_page"
            || page["protocol_version"] != PROTOCOL_VERSION
            || page["world"].as_str() != Some(self.profile.world.as_str())
        {
            return Err(SdkError::new(
                "invalid_page",
                "Change page header did not match expected protocol or world.",
            ));
        }
        let next_cursor = page["next_cursor"]
            .as_str()
            .filter(|s| !s.is_empty())
            .ok_or_else(|| SdkError::new("invalid_page", "Change page missing next_cursor."))?
            .to_owned();
        let changes = page["changes"]
            .as_array()
            .ok_or_else(|| SdkError::new("invalid_page", "Change page missing changes array."))?
            .clone();
        Ok(ChangePage {
            world: self.profile.world.clone(),
            changes,
            next_cursor,
            has_more: page["has_more"] == true,
            outside_systems: OUTSIDE_SYSTEMS_NOT_GRANTED,
        })
    }

    /// Bounded event search (`POST /events/search`) when `events.search` is advertised.
    pub fn search(
        &mut self,
        text: &str,
        room: Option<&str>,
        after: Option<&str>,
    ) -> Result<SearchPage, SdkError> {
        let search_url = self.discover()?.search_url.clone().ok_or_else(|| {
            SdkError::new(
                "search_unavailable",
                "Host does not advertise events.search.",
            )
        })?;
        if !clean_single_line(text, 256)
            || room.is_some_and(|r| !clean_single_line(r, 256))
            || after.is_some_and(|a| !clean_single_line(a, 1024))
            || self
                .profile
                .token
                .as_deref()
                .is_some_and(|tok| text.contains(tok))
        {
            return Err(SdkError::new(
                "invalid_search",
                "Search query contains forbidden characters, empty text, or credential material.",
            ));
        }
        let req_body = json!({ "text": text, "room": room, "after": after }).to_string();
        let (status, raw) = self
            .authorized(Method::Post, &search_url, Some(req_body.as_bytes()), &[])
            .map_err(|err| match err {
                WireError::NotSent(sdk) => sdk,
                WireError::Uncertain => SdkError::new("host_unreachable", "Search request failed."),
            })?;
        if status != 200 {
            return Err(problem_error(status, &raw));
        }
        let page = parse_unique_json(&raw)
            .ok_or_else(|| SdkError::new("invalid_search_page", "Invalid JSON search response."))?;
        if page["type"] != "search_page"
            || page["protocol_version"] != PROTOCOL_VERSION
            || page["world"].as_str() != Some(self.profile.world.as_str())
        {
            return Err(SdkError::new(
                "invalid_search_page",
                "Search page header did not match expected protocol or world.",
            ));
        }
        let next = match &page["next"] {
            Value::Null => None,
            Value::String(s) => Some(s.clone()),
            _ => {
                return Err(SdkError::new(
                    "invalid_search_page",
                    "Search page `next` must be null or string.",
                ));
            }
        };
        let raw_events = page["events"]
            .as_array()
            .ok_or_else(|| SdkError::new("invalid_search_page", "Missing events array."))?;
        let mut events = Vec::with_capacity(raw_events.len());
        for ev in raw_events {
            events.push(parse_commons_event(ev, &self.profile.world)?);
        }
        Ok(SearchPage {
            world: self.profile.world.clone(),
            events,
            next,
            outside_systems: OUTSIDE_SYSTEMS_NOT_GRANTED,
        })
    }

    /// Scan `/events` pages up to `max_pages` looking for a record with matching `record_id`.
    /// Useful for reconciling `SubmitOutcome::Uncertain` or `SubmitOutcome::IdConflict`.
    pub fn find_event_by_record_id(
        &mut self,
        record_id: &str,
        max_pages: usize,
    ) -> Result<Option<CommonsEvent>, SdkError> {
        let mut cursor: Option<String> = None;
        for _ in 0..max_pages.max(1) {
            let page = self.events(cursor.as_deref(), false)?;
            for ev in page.events {
                let msg_id = ev.body["message"]["id"].as_str();
                let rev_id = ev.body["artifact_revision"]["id"].as_str();
                let obj_id = ev.body["objection"]["id"].as_str();
                let dec_id = ev.body["decline"]["id"].as_str();
                let wdr_id = ev.body["withdrawal"]["id"].as_str();
                if [msg_id, rev_id, obj_id, dec_id, wdr_id]
                    .into_iter()
                    .flatten()
                    .any(|id| id == record_id)
                {
                    return Ok(Some(ev));
                }
            }
            if !page.has_more {
                return Ok(None);
            }
            cursor = Some(page.next_cursor);
        }
        Ok(None)
    }

    /// Serialize and size-check a `message` payload for `POST /submit`.
    pub fn prepare_message(
        &mut self,
        draft: &MessageDraft,
    ) -> Result<PreparedSubmission, SdkError> {
        let disc = self.discover()?.clone();
        if !disc.capabilities.contains("messages.submit") {
            return Err(SdkError::new(
                "submit_unavailable",
                "Host does not advertise messages.submit.",
            ));
        }
        if draft.to.is_empty() || draft.to.iter().any(|t| !clean_single_line(t, 1024)) {
            return Err(SdkError::new(
                "invalid_recipients",
                "Message requires at least one valid recipient principal.",
            ));
        }
        let id = match &draft.id {
            Some(explicit) if clean_single_line(explicit, 512) => explicit.clone(),
            Some(_) => {
                return Err(SdkError::new("invalid_draft", "Message id is invalid."));
            }
            None => format!("message:sdk-{}", gen_nonce()?),
        };
        let mut body = Map::new();
        body.insert("text".to_owned(), Value::String(draft.text.clone()));
        if let Some(topic) = &draft.topic {
            body.insert("topic".to_owned(), Value::String(topic.clone()));
        }
        if let Some(re) = &draft.re {
            body.insert("re".to_owned(), Value::String(re.clone()));
        }
        let payload = json!({
            "protocol_version": PROTOCOL_VERSION,
            "type": "message",
            "id": id,
            "world": self.profile.world,
            "from": self.profile.principal,
            "to": draft.to,
            "body": Value::Object(body),
        })
        .to_string();
        enforce_payload_limit(&payload, disc.max_payload_bytes)?;
        Ok(PreparedSubmission {
            kind: SubmissionKind::Message,
            record_type: "message".to_owned(),
            record_id: id,
            payload_utf8: payload,
        })
    }

    /// Prepare an `artifact_revision` for `POST /collaborate` (omits host-assigned `revision`).
    pub fn prepare_artifact_revision(
        &mut self,
        draft: &ArtifactRevisionDraft,
    ) -> Result<PreparedSubmission, SdkError> {
        let id = resolve_id(draft.id.as_deref(), "collab:rev-")?;
        let doc = build_artifact_revision_payload(
            &id,
            &self.profile.world,
            &self.profile.principal,
            draft,
        )?;
        self.finish_collaboration_prepare("artifact_revision", id, doc)
    }

    /// Prepare an `objection` citing an existing artifact revision (`POST /collaborate`).
    pub fn prepare_objection(
        &mut self,
        draft: &ObjectionDraft,
    ) -> Result<PreparedSubmission, SdkError> {
        let id = resolve_id(draft.id.as_deref(), "collab:obj-")?;
        let doc = build_target_act_payload(&TargetActInput {
            kind: "objection",
            record_id: &id,
            world: &self.profile.world,
            from: &self.profile.principal,
            artifact_id: &draft.artifact_id,
            target_from: &draft.target_from,
            revision: draft.revision,
            to: Some(&draft.to),
            body: Some(&draft.body),
        })?;
        self.finish_collaboration_prepare("objection", id, doc)
    }

    /// Prepare an explicit participant `decline` citing an artifact revision (`POST /collaborate`).
    pub fn prepare_decline(
        &mut self,
        draft: &DeclineDraft,
    ) -> Result<PreparedSubmission, SdkError> {
        let id = resolve_id(draft.id.as_deref(), "collab:dec-")?;
        let doc = build_target_act_payload(&TargetActInput {
            kind: "decline",
            record_id: &id,
            world: &self.profile.world,
            from: &self.profile.principal,
            artifact_id: &draft.artifact_id,
            target_from: &draft.target_from,
            revision: draft.revision,
            to: Some(&draft.to),
            body: Some(&draft.body),
        })?;
        self.finish_collaboration_prepare("decline", id, doc)
    }

    /// Prepare an author's `withdrawal` tombstone for an artifact revision (`POST /collaborate`).
    pub fn prepare_withdrawal(
        &mut self,
        draft: &WithdrawalDraft,
    ) -> Result<PreparedSubmission, SdkError> {
        let id = resolve_id(draft.id.as_deref(), "collab:wdr-")?;
        let doc = build_target_act_payload(&TargetActInput {
            kind: "withdrawal",
            record_id: &id,
            world: &self.profile.world,
            from: &self.profile.principal,
            artifact_id: &draft.artifact_id,
            target_from: &draft.target_from,
            revision: draft.revision,
            to: None,
            body: draft.body.as_ref(),
        })?;
        self.finish_collaboration_prepare("withdrawal", id, doc)
    }

    fn finish_collaboration_prepare(
        &mut self,
        record_type: &str,
        record_id: String,
        doc: Value,
    ) -> Result<PreparedSubmission, SdkError> {
        let disc = self.discover()?.clone();
        if !disc.capabilities.contains("collaboration.submit") || disc.collaborate_url.is_none() {
            return Err(SdkError::new(
                "collaboration_unavailable",
                "Host does not advertise collaboration.submit and a collaborate endpoint.",
            ));
        }
        let payload = doc.to_string();
        enforce_payload_limit(&payload, disc.max_payload_bytes)?;
        Ok(PreparedSubmission {
            kind: SubmissionKind::Collaboration,
            record_type: record_type.to_owned(),
            record_id,
            payload_utf8: payload,
        })
    }

    /// Submit a prepared [`SubmissionKind::Message`] to `endpoints.submit` (never `/collaborate`).
    pub fn submit_message(
        &mut self,
        prepared: &PreparedSubmission,
        condition: Option<&PrefixCondition>,
    ) -> SubmitOutcome {
        if prepared.kind != SubmissionKind::Message {
            return SubmitOutcome::NotSent(SdkError::new(
                "wrong_endpoint",
                "Collaboration acts must never be sent to the message /submit endpoint.",
            ));
        }
        let disc = match self.discover() {
            Ok(d) => d.clone(),
            Err(e) => return SubmitOutcome::NotSent(e),
        };
        let url = match &disc.submit_terms_revision {
            Some(rev) => format!("{}/terms/{rev}", disc.submit_url.trim_end_matches('/')),
            None => disc.submit_url.clone(),
        };
        self.execute_submit(
            &url,
            prepared,
            condition,
            disc.submit_terms_revision.as_deref(),
        )
    }

    /// Submit a prepared [`SubmissionKind::Collaboration`] act to `endpoints.collaborate`.
    pub fn submit_collaboration(
        &mut self,
        prepared: &PreparedSubmission,
        condition: Option<&PrefixCondition>,
    ) -> SubmitOutcome {
        if prepared.kind != SubmissionKind::Collaboration {
            return SubmitOutcome::NotSent(SdkError::new(
                "wrong_endpoint",
                "Ordinary messages must use submit_message, not endpoints.collaborate.",
            ));
        }
        let disc = match self.discover() {
            Ok(d) => d.clone(),
            Err(e) => return SubmitOutcome::NotSent(e),
        };
        let Some(url) = disc.collaborate_url.clone() else {
            return SubmitOutcome::NotSent(SdkError::new(
                "collaboration_unavailable",
                "Host does not advertise endpoints.collaborate.",
            ));
        };
        if !disc.capabilities.contains("collaboration.submit") {
            return SubmitOutcome::NotSent(SdkError::new(
                "collaboration_unavailable",
                "Host does not advertise collaboration.submit.",
            ));
        }
        self.execute_submit(&url, prepared, condition, None)
    }

    fn execute_submit(
        &mut self,
        url: &str,
        prepared: &PreparedSubmission,
        condition: Option<&PrefixCondition>,
        expected_terms: Option<&str>,
    ) -> SubmitOutcome {
        let headers: Vec<(&str, &str)> = condition.map_or_else(Vec::new, |cond| {
            vec![
                ("AgentCiv-If-Prefix-Sha256", cond.sha256.as_str()),
                ("AgentCiv-If-Prefix-Cursor", cond.cursor.as_str()),
            ]
        });
        let (status, raw) = match self.authorized(
            Method::Post,
            url,
            Some(prepared.payload_utf8.as_bytes()),
            &headers,
        ) {
            Ok(answer) => answer,
            Err(WireError::NotSent(err)) => return SubmitOutcome::NotSent(err),
            Err(WireError::Uncertain) => return SubmitOutcome::Uncertain,
        };
        if status == 200 {
            return match self.parse_receipt(&raw, &prepared.record_id, expected_terms) {
                Some(receipt) => SubmitOutcome::Recorded(receipt),
                None => SubmitOutcome::UnusableReceipt,
            };
        }
        let err = problem_error(status, &raw);
        if status == 409 && err.code == "id_conflict" {
            return SubmitOutcome::IdConflict {
                message: err.message,
            };
        }
        if (status == 410 || status == 412)
            && (condition.is_some() || (expected_terms.is_some() && err.code == "terms_changed"))
        {
            return SubmitOutcome::NotRecorded {
                code: err.code,
                message: err.message,
            };
        }
        if [400, 401, 403, 413, 415, 422].contains(&status) {
            return SubmitOutcome::Refused {
                code: err.code,
                status,
                message: err.message,
            };
        }
        SubmitOutcome::Unknown {
            status,
            code: err.code,
        }
    }

    fn parse_receipt(
        &self,
        raw: &[u8],
        expected_record_id: &str,
        expected_terms: Option<&str>,
    ) -> Option<Receipt> {
        let val = parse_unique_json(raw)?;
        if let Some(expected_rev) = expected_terms
            && val["accepted_terms_revision"].as_str() != Some(expected_rev)
        {
            return None;
        }
        if val["type"] != "receipt"
            || val["status"] != "recorded"
            || val["world"].as_str() != Some(self.profile.world.as_str())
            || val["record_id"].as_str() != Some(expected_record_id)
        {
            return None;
        }
        let event_id = val["event_id"]
            .as_str()
            .filter(|s| !s.is_empty())?
            .to_owned();
        let sequence = val["sequence"].as_u64()?;
        Some(Receipt {
            world: self.profile.world.clone(),
            record_id: expected_record_id.to_owned(),
            event_id,
            sequence,
            revision: val["revision"].as_u64(),
            accepted_terms_revision: val["accepted_terms_revision"].as_str().map(str::to_owned),
        })
    }
}

fn gen_nonce() -> Result<String, SdkError> {
    fresh_nonce().map_err(|_| {
        SdkError::new(
            "randomness_unavailable",
            "OS CSPRNG unavailable for record identifier.",
        )
    })
}

fn resolve_id(explicit: Option<&str>, prefix: &str) -> Result<String, SdkError> {
    match explicit {
        Some(id) if clean_single_line(id, 512) => Ok(id.to_owned()),
        Some(_) => Err(SdkError::new("invalid_draft", "Record id is invalid.")),
        None => Ok(format!("{prefix}{}", gen_nonce()?)),
    }
}

fn enforce_payload_limit(payload: &str, max_bytes: Option<usize>) -> Result<(), SdkError> {
    if let Some(limit) = max_bytes
        && payload.len() > limit
    {
        return Err(SdkError::new(
            "post_too_large",
            format!(
                "Serialized payload is {} bytes, exceeding host limit {limit}. Nothing was sent.",
                payload.len()
            ),
        ));
    }
    Ok(())
}

fn parse_unique_json(raw: &[u8]) -> Option<Value> {
    let text = std::str::from_utf8(raw).ok()?;
    parse_unique(text).ok().filter(Value::is_object)
}

fn parse_commons_event(event: &Value, expected_world: &str) -> Result<CommonsEvent, SdkError> {
    let invalid = || SdkError::new("invalid_page", "Event record is missing required fields.");
    let id = event["id"]
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or_else(invalid)?
        .to_owned();
    let sequence = event["sequence"].as_u64().ok_or_else(invalid)?;
    let world = event["world"].as_str().ok_or_else(invalid)?.to_owned();
    if world != expected_world {
        return Err(SdkError::new(
            "invalid_page",
            "Event world does not match profile world.",
        ));
    }
    let kind = event["kind"]
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or_else(invalid)?
        .to_owned();
    let actor = event["actor"].as_str().unwrap_or_default().to_owned();
    let timestamp = event["timestamp"].as_str().unwrap_or_default().to_owned();
    Ok(CommonsEvent {
        id,
        sequence,
        timestamp,
        world,
        kind,
        actor,
        content_trust: CONTENT_TRUST_UNTRUSTED,
        body: event["body"].clone(),
        raw: event.clone(),
    })
}

fn problem_error(status: u16, raw: &[u8]) -> SdkError {
    if let Some(doc) = parse_unique_json(raw) {
        let code = doc["code"]
            .as_str()
            .filter(|c| {
                !c.is_empty()
                    && c.len() <= 64
                    && c.bytes()
                        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
            })
            .map(str::to_owned)
            .unwrap_or_else(|| format!("http_{status}"));
        let detail = doc["detail"]
            .as_str()
            .or_else(|| doc["title"].as_str())
            .unwrap_or("Host refused request.");
        SdkError::with_status(code, detail, status)
    } else {
        SdkError::with_status(
            format!("http_{status}"),
            format!("Host returned HTTP status {status}."),
            status,
        )
    }
}

fn is_hex64(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}
