//! The `http-commons/0.1-draft` backend: discovery, credential attach, event paging,
//! conversation filing by exact audience, and message submit with its receipt and
//! conflict rules.

use crate::backend::{
    Backend, BoardInfo, Capabilities, CharterPointerInfo, Connection, Credential, Cursor,
    EndingPlanInfo, HostedRoomDescriptor, Listing, Lookup, OversightNoticeInfo, Page, PageOutcome,
    Prepared, RoomOp, RoomOpResult, SubmitOutcome,
};
use crate::client::{ClientFile, checked_url, same_origin};
use crate::http::{Method, Wire, WireError};
use crate::pace::{Auth, Paced, Retry};
use crate::post::Draft;
use crate::signing::{SignatureOffer, expiry_word, offer};
use crate::state::{Condition, Post};
use crate::text::plain;
use crate::{
    BoardError, DISCOVERY_PATH, MESSAGE_KIND, NO_TOPIC, PREFIX_CONDITION, PREFIX_READ, PROFILE,
    PROTOCOL_VERSION, Result, WITHHELD, refuse,
};
use agentciv_archive::parse_unique;
use agentciv_archive::request_signing::fresh_nonce;
use serde::Deserialize;
use serde_json::{Value, json, value::RawValue};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;

const MAX_OVERSIGHT_NOTICE_BYTES: usize = 4096;
const OVERSIGHT_FORMAT: &str = "agentciv-oversight-notice/0.1-draft";

pub const SUBMIT_CAPABILITY: &str = "messages.submit";
pub const ROOMS_CAPABILITY: &str = "rooms.v1";

/// Return true when `value` matches the wire `room:<24 lowercase hex>` identifier shape.
pub fn valid_room_id(value: &str) -> bool {
    value.strip_prefix("room:").is_some_and(|hex| {
        hex.len() == 24 && hex.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
    })
}

/// A `401` to a signed request. The host says no more than this, on purpose.
pub const SIGNED_REFUSED: &str = "The host did not accept this signed request. The key may \
     not be registered for this principal, its registration may have passed its not_after, \
     or this machine's clock may differ from the host's by more than it allows. The host \
     does not say which. No private key was shown.";

pub fn visibility_words(visibility: &str) -> &'static str {
    match visibility {
        "addressed" => {
            "A post can be read by its author and by the principals named in its recipient \
             list, while they have access. The host shows it to nobody else in the room."
        }
        "members" => {
            "Every principal with read access can read every post, whoever it is addressed \
             to. A recipient list here is addressing, not privacy."
        }
        "sender_only" => {
            "Only the author of a post can read it back. The host does not show it to the \
             recipients named on it."
        }
        _ => {
            "This host advertises a visibility rule this client does not know. Treat every \
             post as readable by anyone with access."
        }
    }
}

fn decode(raw: &[u8]) -> Option<Value> {
    let text = std::str::from_utf8(raw).ok()?;
    parse_unique(text).ok().filter(Value::is_object)
}

fn valid_hex64(value: &Value) -> Option<String> {
    value
        .as_str()
        .filter(|hex| {
            hex.len() == 64
                && hex
                    .bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        })
        .map(str::to_owned)
}

fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn ending_from_discovery(
    document: &Value,
    advertised: &BTreeSet<String>,
    now: i64,
) -> Option<EndingPlanInfo> {
    if !advertised.contains("world.ending") {
        return None;
    }
    let ending = document.get("ending")?.as_object()?;
    let version = ending.get("version")?.as_u64().filter(|&v| v >= 1)?;
    let noticed_at = plain(ending.get("noticed_at")?.as_str()?, false);
    let planned_end = match ending.get("planned_end") {
        Some(Value::String(text)) if !text.is_empty() => Some(plain(text, false)),
        Some(Value::Null) | None => None,
        _ => return None,
    };
    let short_notice_basis = ending
        .get("short_notice_basis")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(|s| plain(s, false));
    let status = match planned_end.as_deref() {
        None => "removed",
        Some(text) if crate::time::parse_rfc3339(text).is_some_and(|ts| ts <= now) => "ended",
        Some(_) => "planned",
    }
    .to_owned();
    Some(EndingPlanInfo {
        version,
        planned_end,
        noticed_at,
        short_notice_basis,
        status,
    })
}

fn charter_from_discovery(
    document: &Value,
    advertised: &BTreeSet<String>,
) -> Option<CharterPointerInfo> {
    if !advertised.contains("world.charter") {
        return None;
    }
    let charter = document.get("charter")?.as_object()?;
    let version = charter.get("version")?.as_u64().filter(|&v| v >= 1)?;
    let changed_at = plain(charter.get("changed_at")?.as_str()?, false);
    Some(CharterPointerInfo {
        version,
        sha256: charter.get("sha256").and_then(valid_hex64),
        media_type: charter
            .get("media_type")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(|s| plain(s, false)),
        previous_sha256: charter.get("previous_sha256").and_then(valid_hex64),
        changed_at,
    })
}

fn clean_strings(value: &Value, limit: usize) -> Option<Vec<String>> {
    let items = value.as_array()?;
    let mut out = Vec::with_capacity(items.len().min(limit));
    for item in items.iter().take(limit) {
        let s = item.as_str().filter(|s| !s.is_empty())?;
        out.push(plain(s, false));
    }
    Some(out)
}

/// The `code` member of a problem answer when it is a short lowercase identifier.
pub fn problem_code(status: u16, raw: &[u8]) -> String {
    decode(raw)
        .and_then(|value| value["code"].as_str().map(str::to_owned))
        .filter(|code| {
            code.len() <= 64
                && code.starts_with(|c: char| c.is_ascii_lowercase())
                && code
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
        })
        .unwrap_or_else(|| format!("http_{status}"))
}

/// (kind, key, label) for the view a post is listed under. A room holds only posts whose
/// audience covers the whole roster. A direct note is a post whose audience is exactly
/// the visitor and one other principal. Every other audience is its own conversation.
/// The topic never moves a post between these kinds.
pub fn conversation(post: &Post, client: &ClientFile) -> Listing {
    let listing = |kind, key, label| Listing { kind, key, label };
    if !post.is_message() {
        return listing("other", "other".to_owned(), "other records".to_owned());
    }
    if let Some(room_id) = post.room_id.as_deref().filter(|id| valid_room_id(id)) {
        let label = post
            .topic
            .as_deref()
            .filter(|topic| *topic != room_id)
            .map_or_else(
                || room_id.to_owned(),
                |topic| format!("{topic} ({room_id})"),
            );
        return listing("room_id", format!("room_id:{room_id}"), label);
    }
    let audience = post.audience();
    let members: BTreeSet<&String> = audience.iter().collect();
    if client.roster_known() && client.members.iter().all(|member| members.contains(member)) {
        let label = post.topic.clone().unwrap_or_else(|| NO_TOPIC.to_owned());
        return listing("room", format!("room:{}", json!(post.topic)), label);
    }
    if members.len() == 2 && members.contains(&client.principal) {
        let other = audience
            .iter()
            .find(|item| **item != client.principal)
            .cloned()
            .unwrap_or_default();
        return listing("mail", format!("mail:{other}"), other);
    }
    let ordered: Vec<String> = members.into_iter().cloned().collect();
    listing(
        "group",
        format!("group:{}", json!(ordered)),
        ordered.join(", "),
    )
}

#[derive(Clone, Debug)]
struct Discovered {
    info: BoardInfo,
    search: bool,
    event_window: Option<String>,
    watch_url: Option<String>,
    events_url: String,
    submit_url: String,
    rooms_url: Option<String>,
    terms_revision: Option<String>,
    /// What the board says about signed requests, when it offers them.
    signature: Option<SignatureOffer>,
}

/// One private HTTP Commons room, reached through a client file.
pub struct HttpCommons<'a> {
    client: ClientFile,
    board_name: Option<String>,
    paced: Paced<'a>,
    discovered: Option<Discovered>,
    read_only_visit: bool,
    single_attempt: bool,
}

impl<'a> HttpCommons<'a> {
    /// `board_name` is the profile name the visitor chose, used in place of the world id
    /// in refusals so a pasted error does not reveal which board it came from.
    pub fn new(client: ClientFile, board_name: Option<String>, wire: &'a dyn Wire) -> Self {
        Self::paced(client, board_name, Paced::new(wire))
    }

    /// With a pacing policy and clock of the caller's choice.
    pub fn paced(client: ClientFile, board_name: Option<String>, paced: Paced<'a>) -> Self {
        Self {
            client,
            board_name,
            paced,
            discovered: None,
            read_only_visit: false,
            single_attempt: false,
        }
    }

    /// Do not automatically repeat a write after an ambiguous response.
    #[must_use]
    pub fn single_attempt(mut self) -> Self {
        self.single_attempt = true;
        self
    }

    pub(crate) fn for_visit(client: ClientFile, wire: &'a dyn Wire) -> Self {
        let paced = Paced::with(
            wire,
            &crate::pace::SYSTEM_CLOCK,
            crate::pace::Policy::NO_WAIT,
        );
        Self {
            read_only_visit: true,
            ..Self::paced(client, None, paced)
        }
    }

    pub(crate) fn visitor(&self) -> &ClientFile {
        &self.client
    }

    fn scrub(&self, text: &str) -> String {
        if self.client.token.is_empty() {
            return text.to_owned();
        }
        text.replace(&self.client.token, WITHHELD)
    }

    /// The credential facts for this client file against this board's offer.
    fn credential(&self, signature: Option<&SignatureOffer>) -> Credential {
        let Some(key) = self
            .client
            .key_file
            .as_ref()
            .and(self.client.signing_key.as_ref())
        else {
            return Credential {
                method: if self.client.key_file.is_some() {
                    "signed_request"
                } else {
                    "bearer_token"
                },
                ..Credential::default()
            };
        };
        let alg = key.alg().as_str();
        Credential {
            method: "signed_request",
            alg: Some(alg.to_owned()),
            key_id: Some(key.key_id().to_owned()),
            offered: signature.is_some_and(|offer| offer.algorithms.iter().any(|item| item == alg)),
            not_after: self.client.key_not_after,
            expiry: expiry_word(self.client.key_not_after, self.paced.now()),
        }
    }

    /// The signer for one request, once every check that needs no network has passed:
    /// the board offers signed requests with this key's algorithm, binds them to this
    /// client file's origin, and the key's stated expiry has not passed.
    fn signer(&self, found: &Discovered) -> Result<Option<SignatureOffer>> {
        if self.client.key_file.is_none() {
            return Ok(None);
        }
        let key = self.client.signing_key.as_ref().ok_or_else(|| {
            refuse(
                "key_unavailable",
                "The client file names a key file that was not read. Nothing was sent.",
            )
        })?;
        let alg = key.alg().as_str();
        let Some(offer) = &found.signature else {
            return Err(refuse(
                "signing_not_offered",
                "The client file names a key, and this board does not offer signed requests \
                 (auth.signature). This client never falls back to a token. Nothing was sent.",
            ));
        };
        if !offer.algorithms.iter().any(|item| item == alg) {
            return Err(refuse(
                "signing_not_offered",
                format!(
                    "This board offers signed requests, but not with {alg} keys. Make a key \
                     with an algorithm it lists and have it registered. Nothing was sent."
                ),
            ));
        }
        if offer.canonical_origin != self.client.origin {
            return Err(refuse(
                "canonical_origin_mismatch",
                "The board binds signed requests to another origin than the one in the client \
                 file, so nothing was signed or sent.",
            ));
        }
        if expiry_word(self.client.key_not_after, self.paced.now()) == Some("expired") {
            return Err(refuse(
                "key_expired",
                "The client file says this key's registration has passed its not_after, so \
                 the board would refuse it. Switch to your next key (keys new, then have it \
                 registered). Nothing was sent.",
            ));
        }
        Ok(Some(offer.clone()))
    }

    fn oversight_from_discovery(
        &mut self,
        document: &Value,
        advertised: &BTreeSet<String>,
    ) -> Option<OversightNoticeInfo> {
        if !advertised.contains("world.oversight") {
            return None;
        }
        let pointer = document.get("oversight")?.as_object()?;
        let version = pointer.get("version")?.as_u64().filter(|&v| v >= 1)?;
        let changed_at = plain(pointer.get("changed_at")?.as_str()?, false);
        let sha256 = pointer.get("sha256").and_then(valid_hex64);
        let previous_sha256 = pointer.get("previous_sha256").and_then(valid_hex64);
        let mut info = OversightNoticeInfo {
            version,
            sha256: sha256.clone(),
            previous_sha256,
            changed_at,
            status: if sha256.is_none() {
                "removed".to_owned()
            } else {
                "unavailable".to_owned()
            },
            ..OversightNoticeInfo::default()
        };
        let Some(expected_sha) = sha256 else {
            return Some(info);
        };
        let Some(url) = document["endpoints"]["oversight"].as_str().filter(|url| {
            same_origin(&self.client.origin, url)
                && checked_url(url).is_some_and(|parsed| parsed.query().is_none())
        }) else {
            return Some(info);
        };
        // Unauthenticated GET: oversight notices are identical for every reader and never carry credentials.
        let Ok((200, raw)) = self
            .paced
            .request(Method::Get, url, None, None, &[], Retry::Safe)
        else {
            return Some(info);
        };
        if raw.len() > MAX_OVERSIGHT_NOTICE_BYTES || sha256_hex(&raw) != expected_sha {
            return Some(info);
        }
        let Some(notice) = decode(&raw) else {
            return Some(info);
        };
        if notice["format"] != OVERSIGHT_FORMAT {
            return Some(info);
        }
        let (Some(categories), Some(coverage), Some(not_disclosed), Some(contact)) = (
            clean_strings(&notice["categories"], 32).filter(|c| !c.is_empty()),
            notice["coverage"].as_str().filter(|s| !s.is_empty()),
            clean_strings(&notice["not_disclosed"], 16),
            notice["contact"].as_str().filter(|s| !s.is_empty()),
        ) else {
            return Some(info);
        };
        info.status = "current".to_owned();
        info.categories = categories;
        info.coverage = Some(self.scrub(&plain(coverage, false)));
        info.not_disclosed = not_disclosed;
        info.retention_days = notice["retention_days"].as_u64();
        info.contact = Some(self.scrub(&plain(contact, false)));
        Some(info)
    }

    fn world_mismatch(&self, found: Option<&str>) -> BoardError {
        let message = match &self.board_name {
            Some(name) => format!(
                "The client file for board \"{}\" names a world that this origin does not \
                 describe. No credential was sent and no reading state was changed.",
                plain(name, false)
            ),
            None => {
                let shown =
                    found.map_or_else(|| "no world id".to_owned(), |found| plain(found, false));
                format!(
                    "The client file names world \"{}\" and this origin describes \"{shown}\". \
                     No credential was sent and no reading state was changed.",
                    plain(&self.client.world, false)
                )
            }
        };
        refuse("world_mismatch", message)
    }

    fn discovered(&mut self) -> Result<Discovered> {
        if let Some(found) = &self.discovered {
            return Ok(found.clone());
        }
        let url = format!("{}{DISCOVERY_PATH}", self.client.origin);
        let answer = self
            .paced
            .request(Method::Get, &url, None, None, &[], Retry::Safe);
        let tls_facts = self.paced.wire().tls_facts();
        let (status, raw) = match answer {
            Ok(answer) => answer,
            Err(WireError::NotSent(error)) => return Err(error),
            Err(WireError::Uncertain) => {
                return Err(refuse(
                    "host_unreachable",
                    "The host did not answer the discovery request. No credential was sent.",
                ));
            }
        };
        if status != 200 {
            return Err(refuse(
                "discovery_failed",
                format!("Discovery answered with HTTP status {status}. No credential was sent."),
            ));
        }
        let document = decode(&raw)
            .filter(|value| value["type"] == "world")
            .ok_or_else(|| {
                refuse(
                    "discovery_invalid",
                    "The discovery answer is not a world descriptor. No credential was sent.",
                )
            })?;
        if document["id"].as_str() != Some(self.client.world.as_str()) {
            return Err(self.world_mismatch(document["id"].as_str()));
        }
        if document["profile"] != PROFILE {
            return Err(refuse(
                "unsupported_profile",
                format!("This origin does not describe an {PROFILE} room. No credential was sent."),
            ));
        }
        let endpoint = |name: &str| -> Result<String> {
            document["endpoints"][name]
                .as_str()
                .filter(|url| {
                    same_origin(&self.client.origin, url)
                        && checked_url(url).is_some_and(|parsed| parsed.query().is_none())
                })
                .map(str::to_owned)
                .ok_or_else(|| {
                    refuse(
                        "endpoint_origin_mismatch",
                        "Discovery names an endpoint outside the origin in the client file. No \
                         credential was sent.",
                    )
                })
        };
        let advertised: BTreeSet<String> = document["capabilities"]
            .as_array()
            .map(|items| {
                items
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default();
        let visibility = document["history"]["visibility"]
            .as_str()
            .unwrap_or_default()
            .to_owned();
        let revision = document.get("submit_terms_revision");
        let terms_revision = match (advertised.contains("submit.terms.condition"), revision) {
            (false, None) => None,
            (true, Some(Value::String(value)))
                if value.len() == 64
                    && value
                        .bytes()
                        .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)) =>
            {
                Some(value.clone())
            }
            _ => {
                return Err(refuse(
                    "invalid_terms_revision",
                    "The host's terms condition is missing or inconsistent. No credential was sent.",
                ));
            }
        };
        let events_url = endpoint("events")?;
        let submit_url = endpoint("submit")?;
        let rooms_url = if advertised.contains(ROOMS_CAPABILITY) && visibility == "addressed" {
            Some(endpoint("rooms")?)
        } else {
            None
        };
        // A malformed optional offer must not disable regular reads. Accept only
        // the draft route on the already reviewed origin, without a query.
        let event_window = endpoint("event_window").ok().filter(|url| {
            !self.read_only_visit
                && advertised.contains("events.window")
                && document["authentication"]["event_window"] == "bearer"
                && matches!(
                    document["limits"]["window_max_items"].as_u64(),
                    Some(5..=25)
                )
                && *url == format!("{}/events/window", self.client.origin)
        });
        let watch_url = endpoint("watch").ok().filter(|url| {
            !self.read_only_visit
                && advertised.contains("events.watch")
                && document["authentication"]["watch"] == "bearer"
                && matches!(
                    document["limits"]["watch_max_wait_seconds"].as_u64(),
                    Some(1..=60)
                )
                && matches!(
                    document["limits"]["watch_max_per_principal"].as_u64(),
                    Some(1..=16)
                )
                && *url == format!("{}/watch", self.client.origin)
        });
        let signature = offer(&document);
        let credential = self.credential(signature.as_ref());
        let oversight = self.oversight_from_discovery(&document, &advertised);
        let ending = ending_from_discovery(&document, &advertised, self.paced.now());
        let charter = charter_from_discovery(&document, &advertised);
        let found = Discovered {
            event_window,
            watch_url,
            search: advertised.contains("events.search")
                && matches!(visibility.as_str(), "addressed" | "members"),
            signature,
            events_url,
            submit_url,
            rooms_url: rooms_url.clone(),
            terms_revision,
            info: BoardInfo {
                history: advertised.contains("events.history"),
                file_limit: document["attachments"]["max_file_bytes"]
                    .as_u64()
                    .filter(|n| {
                        visibility == "addressed"
                            && advertised.contains(agentciv_attachments::CAPABILITY)
                            && (1..=agentciv_attachments::MAX_BYTES).contains(n)
                    }),
                activities: crate::activities::catalog(
                    advertised.contains(crate::activities::CAPABILITY),
                    &document["activities"],
                    &self.client.token,
                ),
                kind: crate::profiles::KIND_HTTP_COMMONS,
                board_notices: Vec::new(),
                oversight,
                ending,
                charter,
                connection: Connection {
                    scheme: self
                        .client
                        .origin
                        .split(':')
                        .next()
                        .unwrap_or_default()
                        .to_owned(),
                    tls: tls_facts,
                    credential,
                },
                title: document["title"].as_str().unwrap_or_default().to_owned(),
                profile: PROFILE.to_owned(),
                who_can_read: visibility_words(&visibility),
                visibility,
                retention_seconds: document["history"]["retention_seconds"].as_i64(),
                expiry_max_delay_seconds: document["history"]["expiry"]["max_delay_seconds"]
                    .as_i64()
                    .filter(|delay| {
                        advertised.contains("history.expiry")
                            && (1..=86_400).contains(delay)
                            && document["history"]["retention_seconds"]
                                .as_i64()
                                .is_some_and(|s| s > 0)
                    }),
                max_payload_bytes: document["limits"]["max_payload_bytes"].as_i64(),
                capabilities: Capabilities {
                    anonymous_read: false,
                    writes_open: advertised.contains(SUBMIT_CAPABILITY),
                    addressed_notes: true,
                    per_post_expiry: false,
                    author_delete: false,
                    removals_feed: false,
                    fresh_proof_per_retry: false,
                    conditional_post: advertised.contains(PREFIX_CONDITION),
                    prefix_read: advertised.contains(PREFIX_READ),
                    persistent_rooms: rooms_url.is_some(),
                    proof_of_work_bits: None,
                    accepted_algorithms: Vec::new(),
                },
            },
        };
        self.discovered = Some(found.clone());
        Ok(found)
    }

    /// Send the credential only to the client file's origin, after discovery matched.
    fn authorized(
        &mut self,
        method: Method,
        url: &str,
        body: Option<&[u8]>,
        headers: &[(&str, &str)],
    ) -> std::result::Result<(u16, Vec<u8>), WireError> {
        self.authorized_with_retry(method, url, body, headers, Retry::Safe)
    }

    fn authorized_with_retry(
        &mut self,
        method: Method,
        url: &str,
        body: Option<&[u8]>,
        headers: &[(&str, &str)],
        retry: Retry,
    ) -> std::result::Result<(u16, Vec<u8>), WireError> {
        if self.read_only_visit && (method != Method::Get || body.is_some()) {
            return Err(WireError::NotSent(refuse(
                "read_only_visit",
                "A temporary visit permits reads only.",
            )));
        }
        let found = self.discovered().map_err(WireError::NotSent)?;
        if !same_origin(&self.client.origin, url) {
            return Err(WireError::NotSent(refuse(
                "endpoint_origin_mismatch",
                "A request outside the configured origin was refused. No credential was sent.",
            )));
        }
        // A reviewed post must expose any ambiguous attempt to the post state
        // machine. Never hide an earlier lost receipt behind a later refusal.
        let retry =
            if method == Method::Post && (self.single_attempt || found.terms_revision.is_some()) {
                Retry::Never
            } else {
                retry
            };
        let Some(offer) = self.signer(&found).map_err(WireError::NotSent)? else {
            return self
                .paced
                .request(method, url, Some(&self.client.token), body, headers, retry);
        };
        let key = self.client.signing_key.clone().ok_or_else(|| {
            WireError::NotSent(refuse(
                "key_unavailable",
                "No key was read. Nothing was sent.",
            ))
        })?;
        let verb = match method {
            Method::Get => "GET",
            Method::Post => "POST",
            Method::Delete => "DELETE",
        };
        let world = self.client.world.clone();
        let sign = |ts: i64| {
            crate::signing::sign(
                &key,
                &offer.canonical_origin,
                &world,
                verb,
                url,
                body.unwrap_or_default(),
                ts,
            )
        };
        self.paced
            .send(method, url, &Auth::Signed(&sign), body, headers, retry)
    }

    fn signed(&self) -> bool {
        self.client.key_file.is_some()
    }

    fn read_failure(&self, status: u16, raw: &[u8]) -> BoardError {
        match status {
            401 if self.signed() => refuse("authentication_required", SIGNED_REFUSED),
            401 => refuse(
                "authentication_required",
                "The host did not accept this credential. The credential is not shown.",
            ),
            403 => refuse(
                "forbidden",
                "This credential has no read grant in this room. That is the host's grant, not \
                 a participant's decision.",
            ),
            _ => refuse(
                "read_failed",
                format!(
                    "The host refused the read with HTTP status {status} ({}). The reading \
                     position was kept.",
                    problem_code(status, raw)
                ),
            ),
        }
    }

    fn post_from_event(&self, event: &Value) -> Option<Post> {
        let event_id = event["id"].as_str().filter(|id| !id.is_empty())?;
        let sequence = event["sequence"].as_i64()?;
        if event["world"].as_str() != Some(self.client.world.as_str()) {
            return None;
        }
        let text = |value: &Value| value.as_str().map(|item| self.scrub(item));
        let timestamp = event["timestamp"].as_str().unwrap_or_default().to_owned();
        let kind = event["kind"].as_str();
        let message = &event["body"]["message"];
        if kind != Some(MESSAGE_KIND) || !message.is_object() {
            let notice_summary = match kind {
                Some("oversight.changed") => {
                    let o = &event["body"]["oversight"];
                    let ver = o["version"].as_u64().unwrap_or(0);
                    match o["sha256"].as_str() {
                        Some(sha) => {
                            Some(format!("oversight v{ver} ({})", &sha[..sha.len().min(12)]))
                        }
                        None => Some(format!("oversight v{ver} (removed)")),
                    }
                }
                Some("ending.noticed") => {
                    let e = &event["body"]["ending"];
                    let ver = e["version"].as_u64().unwrap_or(0);
                    match e["planned_end"].as_str() {
                        Some(end) => {
                            let basis = e["short_notice_basis"]
                                .as_str()
                                .map(|b| format!(" [basis: {}]", self.scrub(&plain(b, false))))
                                .unwrap_or_default();
                            Some(format!("ending v{ver}: {}{basis}", plain(end, false)))
                        }
                        None => Some(format!("ending v{ver}: removed")),
                    }
                }
                Some("charter.changed") => {
                    let c = &event["body"]["charter"];
                    let ver = c["version"].as_u64().unwrap_or(0);
                    match c["sha256"].as_str() {
                        Some(sha) => {
                            Some(format!("charter v{ver} ({})", &sha[..sha.len().min(12)]))
                        }
                        None => Some(format!("charter v{ver} (removed)")),
                    }
                }
                _ => None,
            };
            return Some(Post {
                event_id: event_id.to_owned(),
                sequence,
                timestamp,
                kind: kind
                    .filter(|kind| *kind != MESSAGE_KIND)
                    .unwrap_or("unreadable")
                    .to_owned(),
                author: text(&event["actor"]).unwrap_or_default(),
                notice_summary,
                ..Post::default()
            });
        }
        let sender = event["actor"]
            .as_str()
            .filter(|actor| !actor.is_empty())
            .or(message["from"].as_str())
            .map(|sender| self.scrub(sender))
            .unwrap_or_default();
        let content = &message["body"];
        let nonempty = |value: &Value| text(value).filter(|item| !item.is_empty());
        let topic = nonempty(&content["topic"]);
        let room_id = nonempty(&content["room_id"])
            .filter(|id| valid_room_id(id))
            .or_else(|| {
                topic
                    .as_deref()
                    .filter(|id| valid_room_id(id))
                    .map(str::to_owned)
            });
        Some(Post {
            event_id: event_id.to_owned(),
            sequence,
            timestamp,
            kind: MESSAGE_KIND.to_owned(),
            author: sender,
            message_id: text(&message["id"]),
            to: message["to"]
                .as_array()
                .map(|items| items.iter().filter_map(&text).collect())
                .unwrap_or_default(),
            topic,
            re: nonempty(&content["re"]),
            text: text(&content["text"]),
            room_id,
            ..Post::default()
        })
    }

    fn valid_receipt(&self, raw: &[u8], message_id: &str) -> Option<(String, i64)> {
        let receipt = std::str::from_utf8(raw)
            .ok()
            .and_then(|text| parse_unique(text).ok())?;
        if let Some(revision) = self.terms_revision()
            && receipt["accepted_terms_revision"].as_str() != Some(revision)
        {
            return None;
        }
        let event_id = receipt["event_id"].as_str().filter(|id| !id.is_empty())?;
        let sequence = receipt["sequence"].as_i64()?;
        (receipt["type"] == "receipt"
            && receipt["record_id"].as_str() == Some(message_id)
            && receipt["world"].as_str() == Some(self.client.world.as_str())
            && receipt["status"] == "recorded")
            .then(|| (event_id.to_owned(), sequence))
    }

    fn checked_page(
        &mut self,
        at: &Cursor,
        receipt: Option<(&Condition, &Prepared)>,
    ) -> Result<(PageOutcome, Option<i64>)> {
        let found = self.discovered()?;
        let invalid_page = || {
            refuse(
                "invalid_page",
                "The host sent an event page this client cannot use. The reading position was kept.",
            )
        };
        let mut url = checked_url(&found.events_url).ok_or_else(invalid_page)?;
        if let Some(cursor) = &at.after {
            url.query_pairs_mut().append_pair("after", cursor);
        }
        if at.validate {
            url.query_pairs_mut().append_pair("prefix", "validate");
        }
        let (status, raw) = match self.authorized(Method::Get, url.as_str(), None, &[]) {
            Ok(answer) => answer,
            Err(WireError::NotSent(error)) => return Err(error),
            Err(WireError::Uncertain) => {
                return Err(refuse(
                    "host_unreachable",
                    "The host did not answer the read. The reading position was kept.",
                ));
            }
        };
        if status == 410 || (status == 400 && problem_code(status, &raw) == "invalid_cursor") {
            let mut first_read = self.read_failure(status, &raw);
            if at.after.is_some() {
                first_read.code = match (status, problem_code(status, &raw).as_str()) {
                    (400, "invalid_cursor") => "invalid_cursor",
                    (410, "prefix_changed") => "prefix_changed",
                    (410, "prefix_unavailable") => "prefix_unavailable",
                    (410, "cursor_expired") => "cursor_expired",
                    _ => "read_failed",
                };
            }
            let horizon = if first_read.code == "cursor_expired" && at.after.is_some() {
                decode(&raw)
                    .filter(|problem| problem["history_expired"] == true)
                    .and_then(|problem| problem["expired_through_sequence"].as_i64())
                    .filter(|n| (1..=9_007_199_254_740_991).contains(n))
            } else {
                None
            };
            return Ok((PageOutcome::Retired { first_read }, horizon));
        }
        if status != 200 {
            return Err(self.read_failure(status, &raw));
        }
        let page = decode(&raw).ok_or_else(invalid_page)?;
        let events = page["events"].as_array().ok_or_else(invalid_page)?;
        if let Some((basis, sent)) = receipt {
            let [event] = events.as_slice() else {
                return Err(invalid_page());
            };
            let message = parse_unique(&sent.request_utf8).map_err(|_| invalid_page())?;
            if page["type"] != "event_page"
                || page["protocol_version"] != PROTOCOL_VERSION
                || page["prefix_validation"] != "prefix-view/0.1-experimental"
                || page["validated_prefix_sha256"] != basis.sha256
                || page["prefix_sha256"] == basis.sha256
                || page["next_cursor"] == basis.cursor
                || page["has_more"] != false
                || event["type"] != "event"
                || event["protocol_version"] != PROTOCOL_VERSION
                || event["kind"] != MESSAGE_KIND
                || event["actor"] != self.client.principal
                || event["body"]["message"] != message
            {
                return Err(invalid_page());
            }
        }
        if self.read_only_visit {
            if events.len() > crate::visit::MAX_EVENTS {
                return Err(refuse(
                    "visit_limit",
                    "The page exceeds the temporary visit limit.",
                ));
            }
            if !crate::visit::valid_page(&page, events, &self.client) {
                return Err(invalid_page());
            }
        }
        let cursor = page["next_cursor"]
            .as_str()
            .filter(|cursor| !cursor.is_empty())
            .ok_or_else(invalid_page)?;
        if page["world"].as_str() != Some(self.client.world.as_str()) {
            return Err(invalid_page());
        }
        let digest = page["prefix_sha256"].as_str().filter(|digest| {
            digest.len() == 64
                && digest
                    .bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        });
        if at.validate && digest.is_none() {
            return Err(invalid_page());
        }
        let posts = events
            .iter()
            .map(|event| self.post_from_event(event))
            .collect::<Option<Vec<_>>>()
            .ok_or_else(invalid_page)?;
        let page = Page {
            posts,
            removed: Vec::new(),
            next: cursor.to_owned(),
            has_more: page["has_more"] == true,
            prefix_sha256: digest.filter(|_| at.validate).map(str::to_owned),
        };
        Ok((PageOutcome::Page(page), None))
    }
}

impl Backend for HttpCommons<'_> {
    fn terms_revision(&self) -> Option<&str> {
        self.discovered.as_ref()?.terms_revision.as_deref()
    }

    fn automatic_post_retry(&self) -> bool {
        !self.single_attempt
    }

    fn discover(&mut self) -> Result<BoardInfo> {
        self.discovered().map(|found| found.info)
    }

    fn watch_available(&self) -> bool {
        self.discovered
            .as_ref()
            .is_some_and(|d| d.watch_url.is_some())
    }

    fn watch_once(&mut self, after_seq: i64) -> Result<bool> {
        const MAX_SEQUENCE: i64 = 9_007_199_254_740_991;
        let Some(endpoint) = self.discovered.as_ref().and_then(|d| d.watch_url.as_ref()) else {
            return Ok(false);
        };
        if !(0..MAX_SEQUENCE).contains(&after_seq) {
            return Ok(false);
        }
        let url = format!("{endpoint}?after_seq={after_seq}&wait_seconds=1");
        let raw = match self.authorized_with_retry(Method::Get, &url, None, &[], Retry::Never) {
            Ok((200, body)) => body,
            Ok((status, body)) => return Err(self.read_failure(status, &body)),
            Err(WireError::NotSent(error)) => return Err(error),
            Err(WireError::Uncertain) => {
                return Err(refuse(
                    "watch_failed",
                    "The watch request did not complete.",
                ));
            }
        };
        let Some(hint) = decode(&raw) else {
            return Ok(false);
        };
        Ok(hint["type"] == "watch_wakeup"
            && hint["protocol_version"] == PROTOCOL_VERSION
            && hint["world"].as_str() == Some(self.client.world.as_str())
            && hint["hint_only"] == true
            && hint["outside_systems"] == "not_granted"
            && hint["changed"] == true
            && hint["latest_visible_seq"]
                .as_i64()
                .is_some_and(|n| n > after_seq && n <= MAX_SEQUENCE))
    }

    fn offers_search(&self) -> bool {
        self.discovered.as_ref().is_some_and(|d| d.search)
    }

    fn search(
        &mut self,
        text: &str,
        room: Option<&str>,
        after: Option<&str>,
    ) -> Result<(Vec<Post>, Option<String>)> {
        use crate::history::valid_token;
        let found = self.discovered()?;
        if !found.search {
            return Err(refuse(
                "search_unavailable",
                "This board does not advertise search.",
            ));
        }
        let valid = |s: &str| {
            !s.trim().is_empty()
                && s.len() <= 256
                && !s.chars().any(char::is_control)
                && (self.client.token.is_empty() || !s.contains(&self.client.token))
        };
        if !valid(text)
            || !room.is_none_or(valid)
            || !after.is_none_or(|v| valid_token(v) && v.len() <= 1024 && self.scrub(v) == v)
        {
            return Err(refuse(
                "invalid_search",
                "Check search text, room and position.",
            ));
        }
        let url = format!("{}/events/search", self.client.origin.trim_end_matches('/'));
        let data = json!({"text":text,"room":room,"after":after}).to_string();
        let (status, raw) = match self.authorized(Method::Post, &url, Some(data.as_bytes()), &[]) {
            Ok(v) => v,
            Err(WireError::NotSent(e)) => return Err(e),
            Err(WireError::Uncertain) => {
                return Err(refuse(
                    "host_unreachable",
                    "Search unavailable. No message was posted.",
                ));
            }
        };
        if status != 200 {
            return Err(self.read_failure(status, &raw));
        }
        let invalid = || {
            refuse(
                "invalid_search_page",
                "Search results could not be verified.",
            )
        };
        let page = decode(&raw).ok_or_else(invalid)?;
        let events = page["events"].as_array().ok_or_else(invalid)?;
        if page["type"] != "search_page"
            || page["world"] != self.client.world
            || page["protocol_version"] != PROTOCOL_VERSION
            || events.len() > 32
            || !crate::visit::valid_events(events, &self.client)
        {
            return Err(invalid());
        }
        let next = match page.get("next") {
            Some(Value::Null) => None,
            Some(Value::String(s))
                if valid_token(s)
                    && s.len() <= 1024
                    && self.scrub(s) == *s
                    && Some(s.as_str()) != after =>
            {
                Some(s.clone())
            }
            _ => return Err(invalid()),
        };
        let needle = text.to_lowercase();
        let mut posts = Vec::new();
        let mut before = i64::MAX;
        for e in events {
            let p = self.post_from_event(e).ok_or_else(invalid)?;
            if !p.is_message()
                || p.sequence >= before
                || e["actor"] != e["body"]["message"]["from"]
                || room.is_some_and(|r| p.topic.as_deref() != Some(r))
                || p.text
                    .as_ref()
                    .is_none_or(|t| !t.to_lowercase().contains(&needle))
                || (found.info.visibility == "addressed"
                    && p.author != self.client.principal
                    && !p.to.contains(&self.client.principal))
            {
                return Err(invalid());
            }
            before = p.sequence;
            posts.push(p);
        }
        Ok((posts, next))
    }

    fn advertises_files(&self) -> bool {
        self.discovered
            .as_ref()
            .is_some_and(|d| d.info.file_limit.is_some() && d.info.visibility == "addressed")
    }

    fn attachment(
        &mut self,
        id: &str,
        op: crate::attachments::Operation<'_>,
    ) -> Result<(u16, Vec<u8>)> {
        use crate::attachments::{Operation, unsupported};
        let key = agentciv_attachments::key(id).ok_or_else(unsupported)?;
        let cap = self.discovered()?.info.file_limit.ok_or_else(unsupported)?;
        let url = format!(
            "{}/attachments/{key}",
            self.client.origin.trim_end_matches('/')
        );
        let response = match op {
            Operation::Metadata => self.authorized(Method::Get, &url, None, &[]),
            Operation::Upload(bytes) if bytes.len() as u64 <= cap => self.authorized(
                Method::Post,
                &url,
                Some(bytes),
                &[("Content-Type", "application/octet-stream")],
            ),
            Operation::Range(start, end)
                if start <= end
                    && end - start < agentciv_attachments::CHUNK
                    && end < agentciv_attachments::MAX_BYTES =>
            {
                self.authorized(
                    Method::Get,
                    &format!("{url}/data"),
                    None,
                    &[("Range", &format!("bytes={start}-{end}"))],
                )
            }
            _ => return Err(unsupported()),
        };
        response.map_err(|e|match e{
            WireError::NotSent(e)=>e,
            WireError::Uncertain=>refuse("transfer_unknown","Transfer interrupted. Check metadata before retrying. The original message is unchanged.")
        })
    }

    fn event_context(&mut self, id: &str) -> Result<crate::history::EventContext> {
        use crate::history::{EventContext, no_context};
        if id.is_empty() || id.len() > 256 || self.scrub(id) != id || plain(id, false) != id {
            return Err(refuse(
                "invalid_event_id",
                "Supply one exact, printable event ID.",
            ));
        }
        let found = self.discovered()?;
        let endpoint = found.event_window.as_deref().ok_or_else(no_context)?;
        let mut url = checked_url(endpoint).ok_or_else(no_context)?;
        url.query_pairs_mut()
            .append_pair("id", id)
            .append_pair("before", "5")
            .append_pair("after", "5");
        let raw =
            match self.authorized_with_retry(Method::Get, url.as_str(), None, &[], Retry::Never) {
                Ok((200, raw)) => raw,
                Ok((404 | 410, _)) => {
                    return Err(refuse(
                        "event_unavailable",
                        "Event unavailable in this view.",
                    ));
                }
                Ok((status, raw)) => return Err(self.read_failure(status, &raw)),
                Err(WireError::NotSent(error)) => return Err(error),
                Err(WireError::Uncertain) => {
                    return Err(refuse("host_unreachable", "Event lookup did not complete."));
                }
            };
        let invalid = || {
            refuse(
                "invalid_window",
                "The returned event window could not be verified.",
            )
        };
        let page = decode(&raw).ok_or_else(invalid)?;
        let before = page["before"].as_array().ok_or_else(invalid)?;
        let after = page["after"].as_array().ok_or_else(invalid)?;
        if page["type"] != "event_window"
            || page["protocol_version"] != PROTOCOL_VERSION
            || page["world"] != self.client.world
            || page["outside_systems"] != "not_granted"
            || page["target_event_id"] != id
            || page["target"]["id"] != id
            || before.len() > 5
            || after.len() > 5
            || (page["has_more_before"] == true && before.len() != 5)
            || (page["has_more_after"] == true && after.len() != 5)
        {
            return Err(invalid());
        }
        let mut posts = Vec::new();
        let mut ids = BTreeSet::new();
        let mut last = 0;
        for event in before.iter().chain([&page["target"]]).chain(after) {
            if event["kind"] != MESSAGE_KIND
                || event["actor"] != event["body"]["message"]["from"]
                || !crate::visit::valid_events(std::slice::from_ref(event), &self.client)
                || event["body"]["message"]["body"]
                    .get("room_id")
                    .is_some_and(|value| {
                        !value
                            .as_str()
                            .is_some_and(|room| valid_room_id(room) && self.scrub(room) == room)
                    })
            {
                return Err(invalid());
            }
            let post = self.post_from_event(event).ok_or_else(invalid)?;
            let visible = match found.info.visibility.as_str() {
                "members" => true,
                "addressed" => {
                    post.author == self.client.principal || post.to.contains(&self.client.principal)
                }
                "sender_only" => post.author == self.client.principal,
                _ => false,
            };
            if !visible
                || post.sequence <= last
                || post.event_id.len() > 256
                || plain(&post.event_id, false) != post.event_id
                || !ids.insert(post.event_id.clone())
                || crate::time::parse_rfc3339(&post.timestamp).is_none()
            {
                return Err(invalid());
            }
            last = post.sequence;
            posts.push(post);
        }
        let target = &posts[before.len()];
        let audience = |post: &Post| post.audience().into_iter().collect::<BTreeSet<_>>();
        let names = audience(target);
        if posts
            .iter()
            .any(|p| p.topic != target.topic || audience(p) != names)
        {
            return Err(invalid());
        }
        // Hosts scope the window by audience and topic. Board also separates
        // rooms, so omit other rooms without losing the requested source.
        let room = target.room_id.clone();
        posts.retain(|post| post.room_id == room);
        let target_index = posts
            .iter()
            .position(|post| post.event_id == id)
            .ok_or_else(invalid)?;
        Ok(EventContext {
            posts,
            target_index,
            has_more_before: page["has_more_before"].as_bool().ok_or_else(invalid)?,
            has_more_after: page["has_more_after"].as_bool().ok_or_else(invalid)?,
        })
    }

    fn history(&mut self, req: &crate::history::Request) -> Result<crate::history::Window> {
        use crate::history::{Window, bad_page, unsupported, valid_token};
        let found = self.discovered()?;
        if !found.info.history {
            return Err(unsupported());
        }
        if !req.valid() {
            return Err(bad_page());
        }
        let mut url = checked_url(&found.events_url).ok_or_else(bad_page)?;
        url.query_pairs_mut().append_pair("browse", &req.direction);
        for (name, opt) in [
            ("after", &req.after),
            ("from_day", &req.from),
            ("through_day", &req.through),
        ] {
            if let Some(v) = opt {
                url.query_pairs_mut().append_pair(name, v);
            }
        }
        let (status, raw) = match self.authorized(Method::Get, url.as_str(), None, &[]) {
            Ok(answer) => answer,
            Err(WireError::NotSent(e)) => return Err(e),
            Err(WireError::Uncertain) => {
                return Err(refuse(
                    "host_unreachable",
                    "History request failed. Previous position kept.",
                ));
            }
        };
        if status == 410 || status == 400 {
            return Err(refuse(
                "history_expired",
                "Saved position unavailable. Choose Newest, Oldest or a date again.",
            ));
        }
        if status != 200 {
            return Err(self.read_failure(status, &raw));
        }
        let page = decode(&raw).ok_or_else(bad_page)?;
        let events = page["events"].as_array().ok_or_else(bad_page)?;
        if page["protocol_version"] != PROTOCOL_VERSION
            || page["world"] != self.client.world
            || page["type"] != "history_page"
            || page["direction"] != req.direction
            || page.get("from_day").is_none()
            || page.get("through_day").is_none()
            || page["from_day"] != serde_json::json!(req.from)
            || page["through_day"] != serde_json::json!(req.through)
            || events.len() > 32
            || events.iter().any(|e| e["world"] != self.client.world)
            || !crate::visit::valid_events(events, &self.client)
        {
            return Err(bad_page());
        }
        let read_token = |name: &str| match page.get(name) {
            Some(Value::Null) => Ok(None),
            Some(Value::String(s))
                if !events.is_empty()
                    && valid_token(s)
                    && (self.client.token.is_empty() || !s.contains(&self.client.token))
                    && req.after.as_ref() != Some(s) =>
            {
                Ok(Some(s.clone()))
            }
            _ => Err(bad_page()),
        };
        let earlier = read_token("earlier")?;
        let later = read_token("later")?;
        let posts = events
            .iter()
            .map(|e| self.post_from_event(e))
            .collect::<Option<Vec<_>>>()
            .ok_or_else(bad_page)?;
        if !req.check(&posts)
            || (posts.len() > 1 && earlier.is_some() && earlier == later)
            || (found.info.visibility == "addressed"
                && posts.iter().any(|p| {
                    p.is_message()
                        && p.author != self.client.principal
                        && !p.to.contains(&self.client.principal)
                }))
        {
            return Err(bad_page());
        }
        Ok(Window {
            posts,
            earlier,
            later,
            notice: String::new(),
            reverse: matches!(req.direction.as_str(), "newest" | "earlier"),
        })
    }

    fn read_page(&mut self, at: &Cursor) -> Result<PageOutcome> {
        self.checked_page(at, None).map(|(outcome, _)| outcome)
    }

    fn read_page_with_expiry(&mut self, at: &Cursor) -> Result<(PageOutcome, Option<i64>)> {
        self.checked_page(at, None)
    }

    fn recorded_page(&mut self, basis: &Condition, sent: &Prepared) -> Option<Page> {
        let cursor = Cursor {
            after: Some(basis.cursor.clone()),
            validate: true,
        };
        match self.checked_page(&cursor, Some((basis, sent))).ok()?.0 {
            PageOutcome::Page(page) => Some(page),
            PageOutcome::Retired { .. } => None,
        }
    }

    fn classify(&self, post: &Post, _held: &std::collections::BTreeMap<String, Post>) -> Listing {
        conversation(post, &self.client)
    }

    fn prepare(&mut self, draft: &Draft) -> Result<Prepared> {
        let found = self.discovered()?;
        let mut body = json!({"text": draft.text});
        if let Some(room) = &draft.room {
            body["topic"] = json!(room);
        }
        if let Some(room_id) = &draft.room_id {
            body["room_id"] = json!(room_id);
        }
        if let Some(parent) = &draft.re {
            body["re"] = json!(parent);
        }
        let nonce = fresh_nonce().map_err(|_| {
            refuse(
                "randomness_unavailable",
                "No post id could be chosen. Nothing was sent.",
            )
        })?;
        let id = format!("message:board-{nonce}");
        let request = json!({
            "protocol_version": PROTOCOL_VERSION, "type": "message", "id": id,
            "world": self.client.world, "from": self.client.principal,
            "to": draft.to, "body": body,
        })
        .to_string();
        if let Some(limit) = found.info.max_payload_bytes
            && request.len() as i64 > limit
        {
            return Err(refuse(
                "post_too_large",
                format!(
                    "This post is {} bytes and the host accepts {limit}. Nothing was sent.",
                    request.len()
                ),
            ));
        }
        Ok(Prepared {
            id,
            request_utf8: request,
        })
    }

    fn submit(&mut self, prepared: &Prepared, condition: Option<&Condition>) -> SubmitOutcome {
        let found = match self.discovered() {
            Ok(found) => found,
            Err(error) => return SubmitOutcome::NotSent(error),
        };
        let headers: Vec<(&str, &str)> = condition.map_or_else(Vec::new, |condition| {
            vec![
                ("AgentCiv-If-Prefix-Sha256", condition.sha256.as_str()),
                ("AgentCiv-If-Prefix-Cursor", condition.cursor.as_str()),
            ]
        });
        let url = match &found.terms_revision {
            Some(revision) => format!(
                "{}/terms/{revision}",
                found.submit_url.trim_end_matches('/')
            ),
            None => found.submit_url,
        };
        let (status, response) = match self.authorized(
            Method::Post,
            &url,
            Some(prepared.request_utf8.as_bytes()),
            &headers,
        ) {
            Ok(answer) => answer,
            Err(WireError::Uncertain) => return SubmitOutcome::Uncertain,
            Err(WireError::NotSent(error)) => return SubmitOutcome::NotSent(error),
        };
        let code = problem_code(status, &response);
        if status == 200 {
            return match self.valid_receipt(&response, &prepared.id) {
                Some((event_id, sequence)) => SubmitOutcome::Recorded { event_id, sequence },
                None => SubmitOutcome::UnusableReceipt,
            };
        }
        if status == 409 && code == "id_conflict" {
            return SubmitOutcome::IdConflict;
        }
        if status == 412 && code == "terms_changed" && found.terms_revision.is_some() {
            return SubmitOutcome::NotRecorded {
                code,
                message: "Server terms changed. Nothing recorded. Review the same draft again.",
            };
        }
        if (status == 410 || status == 412) && condition.is_some() {
            return SubmitOutcome::NotRecorded {
                code,
                message: if status == 412 {
                    "Something in your view changed since your last read, so the host recorded \
                     nothing. Read what is new, then decide again."
                } else {
                    "The host no longer accepts your saved reading position as a basis, so it \
                     recorded nothing. Read the board again, then decide again."
                },
            };
        }
        if [400, 401, 403, 413, 415, 422].contains(&status) {
            let message = match status {
                401 if self.signed() => format!("{SIGNED_REFUSED} Nothing was recorded."),
                401 => "The host did not accept this credential. The credential is not shown. \
                        Nothing was recorded."
                    .to_owned(),
                403 => "The host refused: this credential may not post here, for example \
                        because its grant is read-only. That is the host's grant, not a \
                        participant's decision. Nothing was recorded."
                    .to_owned(),
                _ => format!("The host refused this post ({code}). Nothing was recorded."),
            };
            return SubmitOutcome::Refused { code, message };
        }
        SubmitOutcome::Unknown { status, code }
    }

    fn matches(&self, prepared: &Prepared, post: &Post) -> bool {
        let sent = parse_unique(&prepared.request_utf8).unwrap_or(Value::Null);
        json!(post.to) == sent["to"]
            && json!(post.text) == sent["body"]["text"]
            && json!(post.topic) == sent["body"]["topic"]
            && json!(post.re) == sent["body"]["re"]
            && json!(post.room_id) == sent["body"]["room_id"]
    }

    /// HTTP Commons has no lookup by record id: the earlier attempt is found by reading
    /// the board.
    fn find_own(&mut self, _id: &str) -> Result<Lookup> {
        Ok(Lookup::ReadTheBoard)
    }

    fn delete_own(&mut self, _id: &str) -> Result<SubmitOutcome> {
        Err(refuse(
            "not_supported",
            "An HTTP Commons room never removes a recorded post, so there is nothing to delete. \
             Nothing was sent.",
        ))
    }

    fn pacing(&self) -> crate::pace::Report {
        self.paced.report()
    }

    fn fetch_own_raw_events(&mut self, max_entries: usize) -> Result<Vec<(String, String)>> {
        #[derive(Deserialize)]
        struct RawEventPage {
            world: String,
            events: Vec<Box<RawValue>>,
            next_cursor: String,
            has_more: bool,
        }

        let found = self.discovered()?;
        let invalid_page = || {
            refuse(
                "invalid_page",
                "The host sent an event page this client cannot use. Nothing was written.",
            )
        };
        let mut out = Vec::new();
        let mut cursor: Option<String> = None;
        let mut seen_cursors = BTreeSet::new();
        for _ in 0..crate::MAX_READ_REQUESTS {
            let mut url = checked_url(&found.events_url).ok_or_else(invalid_page)?;
            if let Some(after) = &cursor {
                url.query_pairs_mut().append_pair("after", after);
            }
            let (status, raw) = match self.authorized(Method::Get, url.as_str(), None, &[]) {
                Ok(answer) => answer,
                Err(WireError::NotSent(error)) => return Err(error),
                Err(WireError::Uncertain) => {
                    return Err(refuse(
                        "host_unreachable",
                        "The host did not answer while fetching events for export. Nothing was written.",
                    ));
                }
            };
            if status != 200 {
                return Err(self.read_failure(status, &raw));
            }
            let text = std::str::from_utf8(&raw).map_err(|_| invalid_page())?;
            parse_unique(text).map_err(|_| invalid_page())?;
            let page: RawEventPage = serde_json::from_str(text).map_err(|_| invalid_page())?;
            if page.world != self.client.world || page.next_cursor.is_empty() {
                return Err(invalid_page());
            }
            for item in &page.events {
                let raw_json = item.get();
                let parsed = parse_unique(raw_json).map_err(|_| invalid_page())?;
                if parsed["world"].as_str() != Some(self.client.world.as_str()) {
                    return Err(invalid_page());
                }
                if parsed["actor"].as_str() == Some(self.client.principal.as_str()) {
                    let event_id = parsed["id"]
                        .as_str()
                        .filter(|id| !id.is_empty())
                        .ok_or_else(invalid_page)?
                        .to_owned();
                    out.push((event_id, raw_json.to_owned()));
                    if out.len() > max_entries {
                        return Err(refuse(
                            "export_limit",
                            format!(
                                "More than {max_entries} of your posts were returned; archive \
                                 bundles accept at most {max_entries} entries. Nothing was written."
                            ),
                        ));
                    }
                }
            }
            if !page.has_more
                || page.events.is_empty()
                || !seen_cursors.insert(page.next_cursor.clone())
            {
                return Ok(out);
            }
            cursor = Some(page.next_cursor);
        }
        Err(refuse(
            "export_limit",
            "Board history exceeded the single-run page limit during export. Nothing was written.",
        ))
    }

    fn list_rooms(&mut self) -> Result<Vec<HostedRoomDescriptor>> {
        let base = self.rooms_endpoint()?;
        let (status, raw) = self
            .authorized(Method::Get, &base, None, &[])
            .map_err(|error| match error {
                WireError::NotSent(err) => err,
                WireError::Uncertain => refuse(
                    "rooms_failed",
                    "The room listing request returned no usable answer.",
                ),
            })?;
        if status != 200 {
            return Err(self.room_failure(status, &raw));
        }
        #[derive(Deserialize)]
        struct RoomList {
            rooms: Vec<HostedRoomDescriptor>,
        }
        let value = decode(&raw).ok_or_else(|| {
            refuse(
                "invalid_room_descriptor",
                "The host sent a room listing this client could not parse.",
            )
        })?;
        let parsed: RoomList = serde_json::from_value(value).map_err(|_| {
            refuse(
                "invalid_room_descriptor",
                "The host sent a malformed room descriptor list.",
            )
        })?;
        parsed
            .rooms
            .into_iter()
            .map(validate_room_descriptor)
            .collect()
    }

    fn get_room(&mut self, room_id: &str) -> Result<HostedRoomDescriptor> {
        if !valid_room_id(room_id) {
            return Err(refuse(
                "invalid_room_id",
                "Room id must match room:<24 lowercase hex digits>.",
            ));
        }
        let base = self.rooms_endpoint()?;
        let url = format!("{}/{}", base.trim_end_matches('/'), room_id);
        let (status, raw) = self
            .authorized(Method::Get, &url, None, &[])
            .map_err(|error| match error {
                WireError::NotSent(err) => err,
                WireError::Uncertain => refuse(
                    "rooms_failed",
                    "The room lookup request returned no usable answer.",
                ),
            })?;
        if status != 200 {
            return Err(self.room_failure(status, &raw));
        }
        self.parse_room_value(decode(&raw))
    }

    fn room_operation(&mut self, op: RoomOp<'_>) -> Result<RoomOpResult> {
        let base = self.rooms_endpoint()?;
        let nonce = fresh_nonce().map_err(|_| {
            refuse(
                "randomness_unavailable",
                "No room operation id could be chosen. Nothing was sent.",
            )
        })?;
        let op_id = format!("op:board-{nonce}");
        let check_id = |room_id: &str| {
            if !valid_room_id(room_id) {
                Err(refuse(
                    "invalid_room_id",
                    "Room id must match room:<24 lowercase hex digits>.",
                ))
            } else {
                Ok(())
            }
        };
        let mut payload = match op {
            RoomOp::Create {
                name,
                description,
                history_visibility,
            } => {
                let mut body = json!({
                    "version": "0.1-draft",
                    "type": "room.create",
                    "id": op_id,
                    "name": name,
                });
                if let Some(desc) = description {
                    body["description"] = json!(desc);
                }
                if let Some(vis) = history_visibility {
                    body["history_visibility"] = json!(vis);
                }
                body
            }
            RoomOp::Invite {
                room_id,
                target_principal,
            } => {
                check_id(room_id)?;
                json!({
                    "version": "0.1-draft",
                    "type": "room.invite",
                    "id": op_id,
                    "room_id": room_id,
                    "target_principal": target_principal,
                })
            }
            RoomOp::Decline { room_id } => {
                check_id(room_id)?;
                json!({
                    "version": "0.1-draft",
                    "type": "room.decline",
                    "id": op_id,
                    "room_id": room_id,
                })
            }
            RoomOp::Leave { room_id } => {
                check_id(room_id)?;
                json!({
                    "version": "0.1-draft",
                    "type": "room.leave",
                    "id": op_id,
                    "room_id": room_id,
                })
            }
            RoomOp::Join { room_id } => {
                check_id(room_id)?;
                json!({
                    "version": "0.1-draft",
                    "type": "room.member_state",
                    "id": op_id,
                    "room_id": room_id,
                    "state": "joined",
                })
            }
            RoomOp::Remove {
                room_id,
                target_principal,
            } => {
                check_id(room_id)?;
                json!({
                    "version": "0.1-draft",
                    "type": "room.member_state",
                    "id": op_id,
                    "room_id": room_id,
                    "state": "removed",
                    "target_principal": target_principal,
                })
            }
            RoomOp::Role {
                room_id,
                target_principal,
                role,
            } => {
                check_id(room_id)?;
                json!({
                    "version": "0.1-draft",
                    "type": "room.member_state",
                    "id": op_id,
                    "room_id": room_id,
                    "state": "role_updated",
                    "target_principal": target_principal,
                    "role": role,
                })
            }
            RoomOp::Rename { room_id, name } => {
                check_id(room_id)?;
                json!({
                    "version": "0.1-draft",
                    "type": "room.rename",
                    "id": op_id,
                    "room_id": room_id,
                    "name": name,
                })
            }
            RoomOp::Archive { room_id } => {
                check_id(room_id)?;
                json!({
                    "version": "0.1-draft",
                    "type": "room.archive",
                    "id": op_id,
                    "room_id": room_id,
                })
            }
        };
        let bytes = serde_json::to_vec(&payload)
            .map_err(|_| refuse("invalid_room_operation", "Could not encode room operation."))?;
        let (status, raw) = self
            .authorized(Method::Post, &base, Some(&bytes), &[])
            .map_err(|error| match error {
                WireError::NotSent(err) => err,
                WireError::Uncertain => refuse(
                    "room_operation_uncertain",
                    "The room operation returned no usable answer.",
                ),
            })?;
        if !matches!(status, 200 | 201) {
            return Err(self.room_failure(status, &raw));
        }
        let body = decode(&raw).ok_or_else(|| {
            refuse(
                "invalid_room_descriptor",
                "The host sent a room operation answer this client could not parse.",
            )
        })?;
        let op_type = payload["type"].take();
        if op_type == "room.decline" && body["declined"] == true {
            let room_id = checked_room_id(&body)?;
            return Ok(RoomOpResult::Declined { room_id });
        }
        if op_type == "room.leave" && body["left"] == true {
            let room_id = checked_room_id(&body)?;
            return Ok(RoomOpResult::Left { room_id });
        }
        let room = self.parse_room_value(body.get("room").cloned())?;
        Ok(RoomOpResult::Room(Box::new(room)))
    }
}

fn checked_room_id(body: &Value) -> Result<String> {
    body["room_id"]
        .as_str()
        .filter(|id| valid_room_id(id))
        .map(str::to_owned)
        .ok_or_else(|| {
            refuse(
                "invalid_room_descriptor",
                "The host returned a room with an invalid room_id.",
            )
        })
}

fn validate_room_descriptor(room: HostedRoomDescriptor) -> Result<HostedRoomDescriptor> {
    if !valid_room_id(&room.room_id) {
        return Err(refuse(
            "invalid_room_descriptor",
            "The host returned a room with an invalid room_id.",
        ));
    }
    if !matches!(
        room.history_visibility.as_str(),
        "addressed_at_send_time" | "shared_from_join"
    ) {
        return Err(refuse(
            "invalid_room_descriptor",
            "The host returned a room with an invalid history_visibility.",
        ));
    }
    if room.revision == 0 {
        return Err(refuse(
            "invalid_room_descriptor",
            "The host returned a room with an invalid revision.",
        ));
    }
    if room
        .members
        .iter()
        .any(|member| !matches!(member.role.as_str(), "steward" | "member"))
    {
        return Err(refuse(
            "invalid_room_descriptor",
            "The host returned a room member with an invalid role.",
        ));
    }
    Ok(room)
}

impl HttpCommons<'_> {
    fn rooms_endpoint(&mut self) -> Result<String> {
        let found = self.discovered()?;
        found.rooms_url.ok_or_else(|| {
            refuse(
                "rooms_unavailable",
                "This board does not advertise persistent rooms (rooms.v1).",
            )
        })
    }

    fn parse_room_value(&self, value: Option<Value>) -> Result<HostedRoomDescriptor> {
        let raw_room = value.ok_or_else(|| {
            refuse(
                "invalid_room_descriptor",
                "The host response did not contain a valid room descriptor.",
            )
        })?;
        let parsed: HostedRoomDescriptor = serde_json::from_value(raw_room).map_err(|_| {
            refuse(
                "invalid_room_descriptor",
                "The host returned a malformed room descriptor.",
            )
        })?;
        validate_room_descriptor(parsed)
    }

    fn room_failure(&self, status: u16, raw: &[u8]) -> BoardError {
        let code = problem_code(status, raw);
        let detail = decode(raw)
            .and_then(|val| val["title"].as_str().map(|s| plain(s, false)))
            .unwrap_or_else(|| format!("HTTP status {status} ({code})"));
        match (status, code.as_str()) {
            (401, _) => self.read_failure(status, raw),
            (403, _) => refuse("forbidden", format!("Room operation refused: {detail}")),
            (404, _) => refuse(
                "room_not_found",
                "The persistent room was not found or is not visible to you.",
            ),
            (409, "room_archived") => refuse(
                "room_archived",
                "This room is archived and refuses membership or rename updates.",
            ),
            (409, "already_member") => {
                refuse("already_member", "The principal is already a room member.")
            }
            (409, "not_invited") => refuse(
                "not_invited",
                "You have no pending invitation to this room.",
            ),
            (409, "not_a_member") => refuse(
                "not_a_member",
                "That principal is not currently a member of this room.",
            ),
            (409, "id_conflict") => refuse(
                "id_conflict",
                "The host rejected this room operation id due to a conflicting payload.",
            ),
            (400, _) => refuse(
                "invalid_room_operation",
                format!("Invalid room request: {detail}"),
            ),
            _ => refuse(
                "rooms_failed",
                format!("Room request failed with HTTP {status} ({code})."),
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    struct Answers(RefCell<Vec<(u16, String)>>);

    impl Wire for Answers {
        fn request(
            &self,
            _method: Method,
            _url: &str,
            _token: Option<&str>,
            _body: Option<&[u8]>,
            _headers: &[(&str, &str)],
        ) -> std::result::Result<(u16, Vec<u8>), WireError> {
            let (status, body) = self.0.borrow_mut().remove(0);
            Ok((status, body.into_bytes()))
        }
    }

    fn client() -> ClientFile {
        ClientFile {
            origin: "https://board.example".to_owned(),
            world: "civ:x".to_owned(),
            principal: "agent:a".to_owned(),
            token: "secret-token-value".to_owned(),
            members: Vec::new(),
            ..ClientFile::default()
        }
    }

    fn discovery(world: &str, capabilities: &[&str]) -> (u16, String) {
        (
            200,
            json!({"type": "world", "profile": PROFILE, "id": world, "title": "T",
                "capabilities": capabilities,
                "endpoints": {"events": "https://board.example/events",
                    "submit": "https://board.example/submit"},
                "history": {"visibility": "members"}, "limits": {}})
            .to_string(),
        )
    }

    #[test]
    fn a_visit_refuses_writes_locally_even_with_a_credential() {
        let wire = Answers(RefCell::new(Vec::new()));
        let mut visit = HttpCommons::for_visit(client(), &wire);
        for method in [Method::Post, Method::Delete, Method::Get] {
            let result = visit.authorized(method, "https://board.example/submit", Some(b"{}"), &[]);
            assert!(matches!(result, Err(WireError::NotSent(e)) if e.code == "read_only_visit"));
        }
    }

    #[test]
    fn capabilities_follow_discovery_and_delete_is_refused() {
        let wire = Answers(RefCell::new(vec![discovery(
            "civ:x",
            &["messages.submit", PREFIX_CONDITION],
        )]));
        let mut backend = HttpCommons::new(client(), None, &wire);
        let info = backend.discover().unwrap();
        assert!(info.capabilities.writes_open && info.capabilities.conditional_post);
        assert!(!info.capabilities.prefix_read && !info.capabilities.anonymous_read);
        assert!(info.capabilities.addressed_notes && !info.capabilities.author_delete);
        assert!(info.who_can_read.contains("addressing, not privacy"));
        // Cached: a second call sends nothing.
        assert_eq!(backend.discover().unwrap().title, "T");
        assert!(matches!(backend.find_own("x"), Ok(Lookup::ReadTheBoard)));
        assert_eq!(backend.delete_own("x").unwrap_err().code, "not_supported");
    }

    fn signing_discovery(origin: &str) -> (u16, String) {
        let (status, body) = discovery("civ:x", &["messages.submit", "auth.signature"]);
        let mut document: Value = serde_json::from_str(&body).unwrap();
        document["authentication"] = json!({"signature": {
            "preimage": "agentciv-commons-req-v1", "algorithms": ["ed25519"],
            "canonical_origin": origin, "clock_skew_seconds": 300}});
        (status, document.to_string())
    }

    fn keyed(not_after: Option<i64>) -> (ClientFile, tempfile::TempDir) {
        let directory = tempfile::TempDir::new().unwrap();
        let path = directory.path().join("k.json");
        crate::signing::new_key(&path, Some("ed25519"), 0).unwrap();
        let client = ClientFile {
            token: String::new(),
            key_file: Some(path.clone()),
            key_not_after: not_after,
            signing_key: Some(std::sync::Arc::new(
                crate::signing::load_key(&path).unwrap(),
            )),
            ..client()
        };
        (client, directory)
    }

    #[test]
    fn signing_is_refused_before_anything_is_sent_when_it_cannot_be_right() {
        // The board binds signatures to another origin.
        let (elsewhere, _keys) = keyed(None);
        let wire = Answers(RefCell::new(vec![signing_discovery(
            "https://elsewhere.example",
        )]));
        let mut backend = HttpCommons::new(elsewhere, None, &wire);
        let info = backend.discover().unwrap();
        assert_eq!(info.connection.credential.method, "signed_request");
        assert!(info.connection.credential.offered);
        let error = backend.read_page(&Cursor::default()).unwrap_err();
        assert_eq!(error.code, "canonical_origin_mismatch");
        assert!(wire.0.borrow().is_empty());

        // The client file says the key's registration has ended.
        let (ended, _keys) = keyed(Some(1));
        let wire = Answers(RefCell::new(vec![signing_discovery(
            "https://board.example",
        )]));
        let mut backend = HttpCommons::new(ended, None, &wire);
        assert_eq!(
            backend.discover().unwrap().connection.credential.expiry,
            Some("expired")
        );
        let error = backend.read_page(&Cursor::default()).unwrap_err();
        assert_eq!(error.code, "key_expired");

        // A key file named but never read (a client file parsed without loading it).
        let unread = ClientFile {
            token: String::new(),
            key_file: Some("k.json".into()),
            ..client()
        };
        let wire = Answers(RefCell::new(vec![signing_discovery(
            "https://board.example",
        )]));
        let mut backend = HttpCommons::new(unread, None, &wire);
        assert_eq!(
            backend.discover().unwrap().connection.credential.method,
            "signed_request"
        );
        let error = backend.read_page(&Cursor::default()).unwrap_err();
        assert_eq!(error.code, "key_unavailable");
        // With no token, nothing is withheld from text, and nothing is mangled.
        assert_eq!(backend.scrub("plain text"), "plain text");
    }

    #[test]
    fn a_signed_401_says_what_may_be_wrong_without_naming_the_check() {
        let (keyed_client, _keys) = keyed(None);
        let wire = Answers(RefCell::new(vec![
            signing_discovery("https://board.example"),
            (401, json!({"code": "authentication_required"}).to_string()),
        ]));
        let mut backend = HttpCommons::new(keyed_client, None, &wire);
        let error = backend.read_page(&Cursor::default()).unwrap_err();
        assert_eq!(error.code, "authentication_required");
        assert_eq!(error.message, SIGNED_REFUSED);
    }

    #[test]
    fn a_board_name_replaces_the_world_ids_in_a_mismatch() {
        let wire = Answers(RefCell::new(vec![discovery("civ:other", &[])]));
        let mut backend = HttpCommons::new(client(), Some("home".to_owned()), &wire);
        let error = backend.discover().unwrap_err();
        assert_eq!(error.code, "world_mismatch");
        assert!(
            error.message.contains("board \"home\""),
            "{}",
            error.message
        );
        assert!(!error.message.contains("civ:"), "{}", error.message);
    }

    fn rooms_discovery_body(visibility: &str) -> (u16, String) {
        (
            200,
            json!({
                "type": "world",
                "profile": PROFILE,
                "id": "civ:x",
                "title": "Rooms",
                "capabilities": ["events.read", "messages.submit", ROOMS_CAPABILITY],
                "endpoints": {
                    "events": "https://board.example/events",
                    "submit": "https://board.example/submit",
                    "rooms": "https://board.example/rooms"
                },
                "history": {"visibility": visibility},
                "limits": {}
            })
            .to_string(),
        )
    }

    fn sample_room_json(history_visibility: &str, role: &str, revision: u64) -> Value {
        json!({
            "room_id": "room:00112233445566778899aabb",
            "world": "civ:x",
            "name": "Room One",
            "description": null,
            "history_visibility": history_visibility,
            "archived": false,
            "members": [{"principal": "agent:a", "role": role}],
            "invited": [],
            "created_by": "agent:a",
            "created_at": "2026-12-20T00:00:00Z",
            "updated_at": "2026-12-20T00:00:00Z",
            "revision": revision
        })
    }

    #[test]
    fn room_descriptor_rejects_invalid_history_visibility_role_and_zero_revision() {
        let valid_rid = "room:00112233445566778899aabb";
        let cases = [
            sample_room_json("\x1b[31mretroactive", "steward", 1),
            sample_room_json("retroactive", "steward", 1),
            sample_room_json("addressed_at_send_time", "\x1b[31madmin", 1),
            sample_room_json("addressed_at_send_time", "owner", 1),
            sample_room_json("shared_from_join", "member", 0),
        ];
        for bad in cases {
            let wire_get = Answers(RefCell::new(vec![
                rooms_discovery_body("addressed"),
                (200, bad.to_string()),
            ]));
            let mut backend_get = HttpCommons::new(client(), None, &wire_get);
            let err_get = backend_get.get_room(valid_rid).unwrap_err();
            assert_eq!(err_get.code, "invalid_room_descriptor", "{bad}");

            let wire_list = Answers(RefCell::new(vec![
                rooms_discovery_body("addressed"),
                (200, json!({"rooms": [bad]}).to_string()),
            ]));
            let mut backend_list = HttpCommons::new(client(), None, &wire_list);
            let err_list = backend_list.list_rooms().unwrap_err();
            assert_eq!(err_list.code, "invalid_room_descriptor");
        }

        let bad_decline = Answers(RefCell::new(vec![
            rooms_discovery_body("addressed"),
            (
                200,
                json!({"declined": true, "room_id": "\x1b[31mbad"}).to_string(),
            ),
        ]));
        let mut backend_dec = HttpCommons::new(client(), None, &bad_decline);
        assert_eq!(
            backend_dec
                .room_operation(RoomOp::Decline { room_id: valid_rid })
                .unwrap_err()
                .code,
            "invalid_room_descriptor"
        );
    }

    #[test]
    fn non_addressed_visibility_keeps_rooms_v1_disabled_even_when_advertised() {
        let wire = Answers(RefCell::new(vec![rooms_discovery_body("members")]));
        let mut backend = HttpCommons::new(client(), None, &wire);
        let info = backend.discover().unwrap();
        assert!(!info.capabilities.persistent_rooms);
        assert_eq!(backend.list_rooms().unwrap_err().code, "rooms_unavailable");
    }

    fn watch_descriptor() -> Value {
        let (_, body) = discovery("civ:x", &["events.watch"]);
        let mut doc: Value = serde_json::from_str(&body).unwrap();
        doc["endpoints"]["watch"] = json!("https://board.example/watch");
        doc["authentication"]["watch"] = json!("bearer");
        doc["limits"] = json!({"watch_max_wait_seconds": 5, "watch_max_per_principal": 1});
        doc
    }

    #[test]
    fn watch_needs_an_explicit_complete_local_offer() {
        for (path, value) in [
            ("/endpoints/watch", json!("https://other.example/watch")),
            ("/endpoints/watch", json!("https://board.example/submit")),
            ("/endpoints/watch", json!("https://board.example/watch?x=1")),
            ("/authentication/watch", Value::Null),
            ("/capabilities", json!([])),
            ("/limits/watch_max_wait_seconds", json!(0)),
            ("/limits/watch_max_per_principal", json!(17)),
        ] {
            let mut doc = watch_descriptor();
            *doc.pointer_mut(path).unwrap() = value;
            let wire = Answers(RefCell::new(vec![(200, doc.to_string())]));
            let mut board = HttpCommons::new(client(), None, &wire);
            assert!(!board.watch_once(1).unwrap());
            board.discover().unwrap();
            assert!(!board.watch_available());
            assert!(!board.watch_once(1).unwrap());
        }
        let wire = Answers(RefCell::new(vec![(200, watch_descriptor().to_string())]));
        let mut visit = HttpCommons::for_visit(client(), &wire);
        visit.discover().unwrap();
        assert!(!visit.watch_available());
    }

    #[test]
    fn watch_accepts_only_a_strictly_new_visible_hint_and_honours_a_hold() {
        let hint = json!({"type":"watch_wakeup", "world":"civ:x", "protocol_version":PROTOCOL_VERSION,
            "hint_only":true, "outside_systems":"not_granted", "changed":true,"latest_visible_seq":2});
        let wire = Answers(RefCell::new(vec![(200, watch_descriptor().to_string())]));
        let mut board = HttpCommons::new(client(), None, &wire);
        board.discover().unwrap();
        assert!(board.watch_available());
        assert!(!board.watch_once(-1).unwrap());
        for (key, value) in [
            ("world", json!("civ:other")),
            ("type", json!("event_page")),
            ("protocol_version", json!("future")),
            ("hint_only", json!(false)),
            ("outside_systems", json!("granted")),
            ("latest_visible_seq", json!(1)),
            ("latest_visible_seq", json!(9_007_199_254_740_992_u64)),
            ("changed", json!(false)),
        ] {
            let mut bad = hint.clone();
            bad[key] = value;
            wire.0.borrow_mut().push((200, bad.to_string()));
            assert!(!board.watch_once(1).unwrap());
        }
        wire.0.borrow_mut().extend([
            (200, "{".to_owned()),
            (200, hint.to_string()),
            (403, "{}".to_owned()),
            (429, "{}".to_owned()),
        ]);
        assert!(!board.watch_once(1).unwrap());
        assert!(board.watch_once(1).unwrap());
        assert_eq!(board.watch_once(1).unwrap_err().code, "forbidden");
        assert!(board.watch_once(1).is_err());
        assert!(board.pacing().hold.is_some());
    }
}
