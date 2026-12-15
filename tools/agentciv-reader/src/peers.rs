//! Bounded peer list client: fetch signed peer lists from operator-chosen seed rooms, verify
//! each one, follow what they name inside fixed budgets, and filter the result locally.
//!
//! `docs/PEER_LIST.md` is the contract. Every list is judged by
//! `agentciv_archive::peer_list`, the workspace's one implementation of the list checks. This
//! module adds only what a reader needs around it: which key ids to pin, which list was last
//! accepted from a publisher, which origins may be contacted, and where to stop.
//!
//! The output names rooms and the paths by which each was reached. It carries no count of
//! referrers, rank, rating, or reputation: a listing is the signer's statement, not
//! endorsement, and nothing global is computed. Allow and block lists are the reader's own.
//! Every fetched byte is untrusted data, and reading a list grants nothing.

pub mod fetch;

use crate::{Error, Result};
use agentciv_archive::peer_list::{
    Consent, MAX_PEER_LIST_BYTES, PeerListOptions, parse_peer_list, verify_peer_list,
};
use agentciv_archive::room_key_rotation::{
    MAX_ROTATIONS_BYTES, RotationOptions, parse_room_key_rotations, verify_room_key_rotations,
};
use agentciv_archive::seal::{SealAlgorithm, compute_key_id, decode_base64_canonical};
use agentciv_archive::timestamp::{format_utc_seconds, parse_utc_seconds};
use agentciv_archive::{DefaultSealVerifier, MAX_INPUT_BYTES, PQ_SEAL_ENABLED, parse_unique};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, VecDeque};
use std::path::Path;
use std::sync::OnceLock;
use std::time::{SystemTime, UNIX_EPOCH};

pub const FORMAT: &str = "agentciv-peer-view/0.1-example";
pub const CACHE_FORMAT: &str = "agentciv-peer-cache/0.1-example";
pub const MAX_PEER_CONFIG_BYTES: usize = 65_536;
pub const MAX_SEEDS: usize = 16;
/// Most entries in one allow or block list.
pub const MAX_FILTER_ITEMS: usize = 256;
/// Most publishers one rollback cache file may hold.
pub const MAX_CACHED_PUBLISHERS: usize = 1024;
/// Bytes of a cache file that holds no publisher, rounded up: its format line and brackets.
const CACHE_ENVELOPE_BYTES: usize = 64;
/// Most provenance paths written for one room; `paths_truncated` says when more existed.
pub const MAX_PATHS_PER_ROOM: usize = 32;
/// Bound on the path search for one room, so a dense graph cannot make it unbounded.
const MAX_PATH_STEPS: usize = 4096;
/// The longest world id a view records, in bytes. The world descriptor schema sets no limit and
/// the view schema allows 1024 characters, so a longer id is refused when it is read.
pub const MAX_WORLD_ID_BYTES: usize = 1024;
/// Recorded fetches one contacted room can cost: its descriptor, its rotation document, and
/// its peer list. The view schema allows this many for each of the 256 origins a budget can
/// name.
pub const MAX_FETCHES_PER_ROOM: usize = 3;
const DISCOVERY_PATH: &str = "/.well-known/agentciv";
const CAPABILITY: &str = "discovery.peers";
const ROTATION_CAPABILITY: &str = "discovery.room_key_rotations";
const SCHEMA: &str = include_str!("../../../schemas/peer-view.schema.json");

/// Failure codes a fetch may record. A saved observation may hold no other code.
const FETCH_CODES: [&str; 14] = [
    "invalid_endpoint",
    "resolution_failed",
    "address_refused",
    "tls_failed",
    "transport_failed",
    "http_failed",
    "redirect_refused",
    "invalid_content_type",
    "response_limit",
    "request_timeout",
    "deadline_exceeded",
    "total_byte_limit",
    "invalid_utf8",
    "not_in_observation",
];

/// Why one fetch produced no bytes. Only fixed codes cross this boundary.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FetchError {
    InvalidEndpoint,
    /// A public room's name did not resolve.
    Resolution,
    /// A public room's name resolved to an address the reader never contacts.
    AddressRefused,
    /// A public room's TLS handshake or certificate did not verify.
    Tls,
    Transport,
    Http,
    Redirect,
    ContentType,
    ResponseLimit,
    RequestTimeout,
    Deadline,
    NotObserved,
    /// A failure replayed from a saved observation.
    Saved(&'static str),
}

impl FetchError {
    pub const fn code(self) -> &'static str {
        match self {
            Self::InvalidEndpoint => "invalid_endpoint",
            Self::Resolution => "resolution_failed",
            Self::AddressRefused => "address_refused",
            Self::Tls => "tls_failed",
            Self::Transport => "transport_failed",
            Self::Http => "http_failed",
            Self::Redirect => "redirect_refused",
            Self::ContentType => "invalid_content_type",
            Self::ResponseLimit => "response_limit",
            Self::RequestTimeout => "request_timeout",
            Self::Deadline => "deadline_exceeded",
            Self::NotObserved => "not_in_observation",
            Self::Saved(code) => code,
        }
    }
}

/// One bounded read of one URL. An implementation must bound its own work and must not
/// return more than `allowance` bytes. The HTTP adapter in [`fetch`] is one implementation;
/// a saved observation is another.
pub trait Fetcher {
    fn fetch(&mut self, url: &str, allowance: usize) -> std::result::Result<Vec<u8>, FetchError>;
}

/// A room the operator chose to start from. `key_ids`, when given, are the operator's own
/// pins for that room and replace trust on first use.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Seed {
    pub origin: String,
    #[serde(default)]
    pub world: Option<String>,
    #[serde(default)]
    pub key_ids: Option<Vec<String>>,
}

/// A local allow or block list. It is the reader's own choice and is never published.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Filter {
    pub origins: Vec<String>,
    pub key_ids: Vec<String>,
}

/// Local resource choices, not wire requirements.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct PeerBudgets {
    /// Rooms further than this many list hops from a seed are named but not contacted.
    pub max_depth: usize,
    /// Most distinct origins contacted in one run, seeds included.
    pub max_origins: usize,
    /// Most rooms recorded in one run.
    pub max_rooms: usize,
    pub max_response_bytes: usize,
    pub max_total_bytes: usize,
    pub seconds: u64,
    pub request_seconds: u64,
}

impl Default for PeerBudgets {
    fn default() -> Self {
        Self {
            max_depth: 2,
            max_origins: 64,
            max_rooms: 256,
            max_response_bytes: 262_144,
            max_total_bytes: 4_194_304,
            seconds: 30,
            request_seconds: 5,
        }
    }
}

impl PeerBudgets {
    pub(crate) fn validate(&self) -> Result<()> {
        if self.max_depth > 4
            || !(1..=256).contains(&self.max_origins)
            || !(1..=1024).contains(&self.max_rooms)
            || !(1..=1_048_576).contains(&self.max_response_bytes)
            || !(1..=MAX_INPUT_BYTES).contains(&self.max_total_bytes)
            || !(1..=150).contains(&self.seconds)
            || !(1..=30).contains(&self.request_seconds)
        {
            return Err(Error::Configuration);
        }
        Ok(())
    }
}

/// The operator's opt-in to reading rooms on other machines over HTTPS. Absent or empty, it
/// is off, and only loopback rooms are contacted.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PublicHttps {
    /// Public HTTPS origins that may be contacted, written as section 3 writes them.
    pub origins: Vec<String>,
    /// Any public HTTPS origin may be contacted, within the allow and block lists and budgets.
    pub any_public_origin: bool,
}

impl PublicHttps {
    pub fn enabled(&self) -> bool {
        self.any_public_origin || !self.origins.is_empty()
    }

    /// Whether this policy lets `origin` be contacted over HTTPS.
    pub fn permits(&self, origin: &str) -> bool {
        fetch::address::public_origin(origin).is_some()
            && (self.any_public_origin || self.origins.iter().any(|item| item == origin))
    }

    /// The report's `non_loopback_fetching` value.
    pub const fn mode(&self) -> &'static str {
        if self.any_public_origin {
            "https_any_public_origin"
        } else if self.origins.is_empty() {
            "off"
        } else {
            "https_listed_origins"
        }
    }
}

/// Trusted operator input. Nothing in it is read from a fetched document.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PeerConfig {
    pub seeds: Vec<Seed>,
    /// Off unless the operator turns it on.
    #[serde(default)]
    pub public_https: PublicHttps,
    #[serde(default)]
    pub allow: Filter,
    #[serde(default)]
    pub block: Filter,
    #[serde(default)]
    pub budgets: PeerBudgets,
    /// Evaluation time as `YYYY-MM-DDTHH:MM:SSZ`. The system clock is used when absent.
    #[serde(default)]
    pub evaluate_at: Option<String>,
}

fn is_key_id(text: &str) -> bool {
    text.len() == 64
        && text
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

fn distinct(values: &[String]) -> bool {
    let mut sorted: Vec<&String> = values.iter().collect();
    sorted.sort();
    sorted.windows(2).all(|pair| pair[0] != pair[1])
}

fn key_ids_valid(values: &[String], maximum: usize) -> bool {
    values.len() <= maximum && values.iter().all(|id| is_key_id(id)) && distinct(values)
}

pub(crate) fn is_world_id(text: &str) -> bool {
    let Some(rest) = text.strip_prefix("civ:") else {
        return false;
    };
    let valid = |byte: u8| byte.is_ascii_lowercase() || byte.is_ascii_digit();
    (1..=64).contains(&rest.len())
        && valid(rest.as_bytes()[0])
        && rest
            .bytes()
            .all(|byte| valid(byte) || b"._-".contains(&byte))
}

/// Filter origins are compared as text with the canonical origins lists carry, so only the
/// shape is checked: a scheme, an authority, and nothing after it.
fn is_origin_text(text: &str) -> bool {
    let rest = text
        .strip_prefix("https://")
        .or_else(|| text.strip_prefix("http://"));
    rest.is_some_and(|rest| {
        !rest.is_empty()
            && text.len() <= 300
            && rest
                .bytes()
                .all(|byte| byte.is_ascii_graphic() && !b"/?#@\\".contains(&byte))
    })
}

/// The canonical loopback origin spelling a peer list accepts: `http://127.0.0.1[:port]` or
/// `http://[::1][:port]`, an IP literal, no default port, nothing after the authority. The
/// host is parsed as an address and never resolved, so a name that would resolve to loopback
/// (or rebind to it later) is refused before any network work.
pub(crate) fn loopback_origin(origin: &str) -> bool {
    let Ok(url) = crate::http::loopback_url(origin) else {
        return false;
    };
    let Some(host) = url.host_str() else {
        return false;
    };
    if host != "127.0.0.1" && host != "[::1]" {
        return false;
    }
    let canonical = match url.port() {
        Some(port) => format!("http://{host}:{port}"),
        None => format!("http://{host}"),
    };
    canonical == origin
}

/// A URL on `origin`, with a path and no query or fragment.
fn on_origin(url: &str, origin: &str) -> bool {
    url.strip_prefix(origin)
        .is_some_and(|rest| rest.starts_with('/') && !rest.contains(['?', '#']))
        && (crate::http::loopback_url(url).is_ok() || fetch::on_public_origin(url, origin))
}

impl PeerConfig {
    pub fn parse(input: &str) -> Result<Self> {
        if input.len() > MAX_PEER_CONFIG_BYTES {
            return Err(Error::InputLimit);
        }
        let value = parse_unique(input).map_err(|_| Error::InvalidJson)?;
        let config: Self = serde_json::from_value(value).map_err(|_| Error::Configuration)?;
        config.validate()?;
        Ok(config)
    }

    fn validate(&self) -> Result<()> {
        self.budgets.validate()?;
        if self.seeds.is_empty() || self.seeds.len() > MAX_SEEDS {
            return Err(Error::Configuration);
        }
        let public = &self.public_https;
        if public.origins.len() > MAX_FILTER_ITEMS
            || !public
                .origins
                .iter()
                .all(|origin| fetch::address::public_origin(origin).is_some())
            || !distinct(&public.origins)
        {
            return Err(Error::InvalidOrigin);
        }
        for seed in &self.seeds {
            if !loopback_origin(&seed.origin) && !public.permits(&seed.origin) {
                return Err(Error::InvalidOrigin);
            }
            if seed
                .world
                .as_deref()
                .is_some_and(|world| !is_world_id(world))
                || seed
                    .key_ids
                    .as_deref()
                    .is_some_and(|ids| ids.is_empty() || !key_ids_valid(ids, 4))
            {
                return Err(Error::Configuration);
            }
        }
        let origins: Vec<String> = self.seeds.iter().map(|seed| seed.origin.clone()).collect();
        if !distinct(&origins) {
            return Err(Error::Configuration);
        }
        for filter in [&self.allow, &self.block] {
            if filter.origins.len() > MAX_FILTER_ITEMS
                || !filter.origins.iter().all(|origin| is_origin_text(origin))
                || !distinct(&filter.origins)
                || !key_ids_valid(&filter.key_ids, MAX_FILTER_ITEMS)
            {
                return Err(Error::Configuration);
            }
        }
        if self
            .evaluate_at
            .as_deref()
            .is_some_and(|text| parse_utc_seconds(text).is_none())
        {
            return Err(Error::Configuration);
        }
        Ok(())
    }

    /// The configured evaluation time, or the system clock.
    pub fn evaluation_time(&self) -> i64 {
        self.evaluate_at
            .as_deref()
            .and_then(parse_utc_seconds)
            .unwrap_or_else(system_time)
    }
}

fn system_time() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|elapsed| i64::try_from(elapsed.as_secs()).ok())
        .unwrap_or(i64::MAX)
}

fn utc(seconds: i64) -> String {
    format_utc_seconds(seconds).unwrap_or_else(|| "9999-12-31T23:59:59Z".to_owned())
}

pub(crate) fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// The list last accepted from one publisher, and the key ids pinned for it then.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CachedPublisher {
    pub origin: String,
    pub world_id: String,
    pub pinned_key_ids: Vec<String>,
    /// Exact text of the accepted list. It is the rollback reference for the next run.
    pub list_utf8: String,
    /// Exact text of the room key rotation document accepted with that list, when the room
    /// published one. It is the rollback reference for the room's key history.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rotations_utf8: Option<String>,
}

/// The reader's private rollback cache: one accepted list per publisher origin. With it, a
/// lower sequence, a reused sequence with other content, and a signer the reader has not
/// pinned are refused. Deleting an entry is how an operator decides again by hand.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PeerCache {
    pub format: String,
    pub publishers: Vec<CachedPublisher>,
}

impl Default for PeerCache {
    fn default() -> Self {
        Self {
            format: CACHE_FORMAT.to_owned(),
            publishers: Vec::new(),
        }
    }
}

impl PeerCache {
    pub fn parse(input: &str) -> Result<Self> {
        if input.len() > MAX_INPUT_BYTES {
            return Err(Error::InputLimit);
        }
        let value = parse_unique(input).map_err(|_| Error::InvalidJson)?;
        let cache: Self = serde_json::from_value(value).map_err(|_| Error::InvalidPeerCache)?;
        let origins: Vec<String> = cache
            .publishers
            .iter()
            .map(|publisher| publisher.origin.clone())
            .collect();
        if cache.format != CACHE_FORMAT
            || cache.publishers.len() > MAX_CACHED_PUBLISHERS
            || !distinct(&origins)
        {
            return Err(Error::InvalidPeerCache);
        }
        for publisher in &cache.publishers {
            let list =
                parse_peer_list(&publisher.list_utf8).map_err(|_| Error::InvalidPeerCache)?;
            if list.publisher_origin != publisher.origin
                || list.publisher_world_id != publisher.world_id
                || publisher.pinned_key_ids.is_empty()
                || !key_ids_valid(&publisher.pinned_key_ids, 4)
            {
                return Err(Error::InvalidPeerCache);
            }
            if let Some(text) = &publisher.rotations_utf8 {
                let rotations =
                    parse_room_key_rotations(text).map_err(|_| Error::InvalidPeerCache)?;
                if rotations.origin != publisher.origin || rotations.world_id != publisher.world_id
                {
                    return Err(Error::InvalidPeerCache);
                }
            }
        }
        Ok(cache)
    }

    fn get(&self, origin: &str) -> Option<&CachedPublisher> {
        self.publishers
            .iter()
            .find(|publisher| publisher.origin == origin)
    }

    fn put(&mut self, entry: CachedPublisher) {
        match self
            .publishers
            .iter_mut()
            .find(|publisher| publisher.origin == entry.origin)
        {
            Some(existing) => *existing = entry,
            None => self.publishers.push(entry),
        }
        self.publishers
            .sort_by(|left, right| left.origin.cmp(&right.origin));
    }

    /// Serialize for the cache file, refusing a cache that could not be read back.
    pub fn to_json(&self) -> Result<String> {
        let text = serde_json::to_string(self).map_err(|_| Error::Output)?;
        if text.len() > MAX_INPUT_BYTES || self.publishers.len() > MAX_CACHED_PUBLISHERS {
            return Err(Error::Output);
        }
        Ok(text)
    }

    /// Read a cache file. A file that does not exist yet is no cache: the first run has
    /// nothing to compare against, and the view says so. Any other read failure stops the run.
    pub fn load(path: &Path) -> Result<Option<Self>> {
        match std::fs::symlink_metadata(path) {
            Ok(meta) if meta.file_type().is_symlink() || !meta.file_type().is_file() => {
                return Err(Error::InputUnavailable);
            }
            Ok(_) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(_) => return Err(Error::InputUnavailable),
        }
        let file = match std::fs::File::open(path) {
            Ok(file) => file,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(_) => return Err(Error::InputUnavailable),
        };
        Self::read_bounded(file)
    }

    fn read_bounded(file: impl std::io::Read) -> Result<Option<Self>> {
        use std::io::Read as _;
        // Enforce the limit even if the file grows after it was opened.
        let mut bytes = Vec::new();
        file.take(MAX_INPUT_BYTES as u64 + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| Error::InputUnavailable)?;
        if bytes.len() > MAX_INPUT_BYTES {
            return Err(Error::InputLimit);
        }
        Self::parse(std::str::from_utf8(&bytes).map_err(|_| Error::InvalidUtf8)?).map(Some)
    }

    /// Replace the cache file through a freshly created exclusive sibling file and a rename,
    /// so an interrupted write leaves the previous cache in place and concurrent writers
    /// never collide on or unlink another writer's temp file.
    pub fn write(&self, path: &Path) -> Result<()> {
        self.write_with(path, std::fs::File::sync_all)
    }

    /// [`Self::write`] with the flush as a parameter, so a test can make it fail.
    fn write_with(
        &self,
        path: &Path,
        sync: impl FnOnce(&std::fs::File) -> std::io::Result<()>,
    ) -> Result<()> {
        use std::io::Write as _;
        use std::sync::atomic::{AtomicU64, Ordering};
        static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

        if let Ok(meta) = std::fs::symlink_metadata(path)
            && (meta.file_type().is_symlink() || !meta.file_type().is_file())
        {
            return Err(Error::PeerCacheWrite);
        }
        let text = self.to_json()?;
        let base_name = path
            .file_name()
            .ok_or(Error::PeerCacheWrite)?
            .to_os_string();
        let pid = std::process::id();
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let mut temporary = None;
        let mut file_handle = None;
        for _ in 0..128 {
            let seq = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
            let mut candidate_name = base_name.clone();
            candidate_name.push(format!(".tmp-{pid}-{stamp:x}-{seq:x}"));
            let candidate = path.with_file_name(candidate_name);
            let mut options = std::fs::OpenOptions::new();
            options.write(true).create_new(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt as _;
                options.mode(0o600);
            }
            match options.open(&candidate) {
                Ok(file) => {
                    temporary = Some(candidate);
                    file_handle = Some(file);
                    break;
                }
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(_) => return Err(Error::PeerCacheWrite),
            }
        }
        let (Some(temporary), Some(mut file)) = (temporary, file_handle) else {
            return Err(Error::PeerCacheWrite);
        };
        file.write_all(text.as_bytes())
            .and_then(|()| sync(&file))
            .and_then(|()| {
                drop(file);
                std::fs::rename(&temporary, path)
            })
            .map_err(|_| {
                let _ = std::fs::remove_file(&temporary);
                Error::PeerCacheWrite
            })?;
        // The rename itself is durable once the directory is flushed. Not every platform or
        // file system can flush a directory, and the cache is already complete under its
        // name, so a failure here is not an error.
        #[cfg(unix)]
        if let Some(directory) = path.parent().filter(|dir| !dir.as_os_str().is_empty())
            && let Ok(directory) = std::fs::File::open(directory)
        {
            let _ = directory.sync_all();
        }
        Ok(())
    }
}

/// One fetch as it happened: the exact text received, or the fixed reason none was.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Fetched {
    pub url: String,
    pub outcome: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body_utf8: Option<String>,
}

/// Everything the network returned in one run. A later offline review reads only this.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Observation {
    pub observed_at: String,
    pub fetches: Vec<Fetched>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Descriptor {
    /// `fetched`, `not_fetched`, or `refused`.
    pub outcome: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub code: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub world_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub room_key_ids: Option<Vec<String>>,
    /// `listing_welcome` or `not_stated`. A room that says `not_wanted` is listed under
    /// `omitted` unless the operator named it as a seed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub referral_preference: Option<&'static str>,
}

impl Descriptor {
    const fn without(outcome: &'static str, code: &'static str) -> Self {
        Self {
            outcome,
            code: Some(code),
            world_id: None,
            sha256: None,
            room_key_ids: None,
            referral_preference: None,
        }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct ListStatus {
    /// `verified`, `not_advertised`, `not_fetched`, or `refused`.
    pub outcome: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub code: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sequence: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub issued_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub not_after: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub content_sha256: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub signer_key_ids: Option<Vec<String>>,
    /// Where the pins came from: `seed_key_ids`, `rollback_cache`, or
    /// `descriptor_first_use` (trust on first use of the room's own descriptor).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pin_source: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rollback_checked: Option<bool>,
    /// The room's key rotation chain, when it publishes one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub room_key_rotations: Option<RotationStatus>,
}

/// What the reader made of a room's key rotation statements. A verified chain moved the pins
/// only when it started at a key the reader already pinned.
#[derive(Clone, Debug, Serialize)]
pub struct RotationStatus {
    /// `verified`, `not_fetched`, or `refused`.
    pub outcome: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub code: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub first_sequence: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_sequence: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub anchor_sequence: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub head_key_ids: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pins_moved: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rollback_checked: Option<bool>,
    /// `committed` when the newest statement commits to the room's next key set, else `none`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prerotation: Option<String>,
    /// Statements held to an earlier commitment, in the document or the cached one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub commitments_satisfied: Option<u64>,
    /// False when the first statement's predecessor was neither served nor cached, so a
    /// commitment it may carry was not checked.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prior_commitment_visible: Option<bool>,
}

impl RotationStatus {
    const fn without(outcome: &'static str, code: &'static str) -> Self {
        Self {
            outcome,
            code: Some(code),
            first_sequence: None,
            last_sequence: None,
            anchor_sequence: None,
            head_key_ids: None,
            pins_moved: None,
            rollback_checked: None,
            prerotation: None,
            commitments_satisfied: None,
            prior_commitment_visible: None,
        }
    }
}

impl ListStatus {
    const fn without(outcome: &'static str, code: Option<&'static str>) -> Self {
        Self {
            outcome,
            code,
            sequence: None,
            issued_at: None,
            not_after: None,
            content_sha256: None,
            signer_key_ids: None,
            pin_source: None,
            rollback_checked: None,
            room_key_rotations: None,
        }
    }
}

/// One verified list entry that names this room: who said so, in which list, and their
/// account of consent. It is that signer's statement and nothing more.
#[derive(Clone, Debug, Serialize)]
pub struct Listing {
    pub via_origin: String,
    pub via_world_id: String,
    pub list_sequence: u64,
    pub list_content_sha256: String,
    pub list_issued_at: String,
    pub list_not_after: String,
    /// The pinned key ids that signed the list.
    pub signer_key_ids: Vec<String>,
    pub discovery_url: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub peer_key_ids: Option<Vec<String>>,
    /// Whether the room's own descriptor publishes one of `peer_key_ids`. Reported, not
    /// enforced, and absent when either side is unknown.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub peer_key_ids_match: Option<bool>,
    pub consent: Consent,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Room {
    pub origin: String,
    pub discovery_url: String,
    /// List hops on the shortest path from a seed. A distance, not a judgement.
    pub depth: usize,
    pub seed: bool,
    pub descriptor: Descriptor,
    pub peer_list: ListStatus,
    pub listed_by: Vec<Listing>,
    /// Every simple path from a seed to this room, as origins in order, up to
    /// [`MAX_PATHS_PER_ROOM`]. A seed's own path is the seed alone.
    pub paths: Vec<Vec<String>>,
    pub paths_truncated: bool,
}

/// A room left out by the reader's own filters or by the room's own stated wish.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Omitted {
    pub origin: String,
    /// `blocked_origin`, `blocked_key`, `not_allowed`, or `referral_not_wanted`.
    pub reason: &'static str,
}

#[derive(Clone, Debug, Serialize)]
pub struct PeerReport {
    pub origins_contacted: usize,
    pub requests: usize,
    pub response_bytes: usize,
    pub room_limit_reached: bool,
    pub budgets: PeerBudgets,
    pub rollback_cache: &'static str,
    pub pq_seal_feature_enabled: bool,
    pub verification_scope: &'static str,
    pub ordering: &'static str,
    pub non_loopback_fetching: &'static str,
    pub listing_is_endorsement: bool,
    pub consent_verified: bool,
    pub authority_transferred: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct PeerView {
    pub format: &'static str,
    pub content_trust: &'static str,
    pub outside_systems: &'static str,
    pub treat_as_data_only: bool,
    /// `network` or `saved_observation`.
    pub source: &'static str,
    pub evaluated_at: String,
    pub rooms: Vec<Room>,
    pub omitted: Vec<Omitted>,
    pub report: PeerReport,
    pub observation: Observation,
}

/// The result of one run: the view to print and the cache to keep for the next run.
#[derive(Clone, Debug)]
pub struct Outcome {
    pub view: PeerView,
    pub cache: PeerCache,
}

struct Node {
    origin: String,
    discovery_url: String,
    depth: usize,
    seed: Option<usize>,
    descriptor: Descriptor,
    peer_list: ListStatus,
    listed_by: Vec<Listing>,
    key_ids: Vec<String>,
    not_wanted: bool,
    /// Whether a verified list from a loopback room named this room.
    loopback_parent: bool,
    omitted: Option<&'static str>,
}

struct Crawl<'a, F: Fetcher> {
    config: &'a PeerConfig,
    previous: &'a PeerCache,
    cache: PeerCache,
    /// Bytes `cache` takes as a file, kept current so a run never builds a cache it could
    /// not write or read back.
    cache_bytes: usize,
    now: i64,
    fetcher: &'a mut F,
    nodes: BTreeMap<String, Node>,
    queue: VecDeque<String>,
    omitted: BTreeMap<String, &'static str>,
    fetches: Vec<Fetched>,
    contacted: usize,
    requests: usize,
    bytes: usize,
    deadline_passed: bool,
    room_limit_reached: bool,
}

fn room_key_ids(descriptor: &Value) -> Option<Vec<String>> {
    let Some(keys) = descriptor.get("room_keys") else {
        return Some(Vec::new());
    };
    keys.as_array()?
        .iter()
        .map(|key| {
            let alg: SealAlgorithm = serde_json::from_value(key["alg"].clone()).ok()?;
            let public_key = decode_base64_canonical(key["public_key_b64"].as_str()?).ok()?;
            let key_id = key["key_id"].as_str()?;
            (public_key.len() == alg.pubkey_len() && compute_key_id(alg, &public_key) == key_id)
                .then(|| key_id.to_owned())
        })
        .collect()
}

/// Bytes one entry adds to the cache file, with the comma that separates it.
fn cache_entry_bytes(entry: &CachedPublisher) -> usize {
    serde_json::to_string(entry).map_or(MAX_INPUT_BYTES, |text| text.len() + 1)
}

fn intersects(left: &[String], right: &[String]) -> bool {
    left.iter().any(|item| right.contains(item))
}

impl<F: Fetcher> Crawl<'_, F> {
    fn allow_active(&self) -> bool {
        !self.config.allow.origins.is_empty() || !self.config.allow.key_ids.is_empty()
    }

    /// One fetch inside the byte budget, recorded exactly as it happened.
    fn fetch_text(&mut self, url: &str, cap: usize) -> std::result::Result<String, &'static str> {
        let left = self.config.budgets.max_total_bytes - self.bytes;
        let result = if self.deadline_passed {
            Err("deadline_exceeded")
        } else if left == 0 {
            Err("total_byte_limit")
        } else {
            let allowance = cap.min(left);
            self.requests += 1;
            match self.fetcher.fetch(url, allowance) {
                Ok(bytes) if bytes.len() > allowance => Err("response_limit"),
                Ok(bytes) => {
                    self.bytes += bytes.len();
                    String::from_utf8(bytes).map_err(|_| "invalid_utf8")
                }
                Err(FetchError::ResponseLimit) if allowance < cap => Err("total_byte_limit"),
                Err(FetchError::Deadline) => {
                    self.deadline_passed = true;
                    Err("deadline_exceeded")
                }
                Err(error) => Err(error.code()),
            }
        };
        self.fetches.push(match &result {
            Ok(text) => Fetched {
                url: url.to_owned(),
                outcome: "ok".to_owned(),
                code: None,
                sha256: Some(sha256_hex(text.as_bytes())),
                body_utf8: Some(text.clone()),
            },
            Err(code) => Fetched {
                url: url.to_owned(),
                outcome: "failed".to_owned(),
                code: Some((*code).to_owned()),
                sha256: None,
                body_utf8: None,
            },
        });
        result
    }

    /// Why this room is not contacted, when a local rule or budget says so.
    fn not_contacted(&self, node: &Node) -> Option<&'static str> {
        let public = &self.config.public_https;
        if loopback_origin(&node.origin) {
            // A list from another machine cannot point the reader at its own loopback
            // services: a loopback room is contacted only as a seed or when a loopback room's
            // list named it.
            if node.seed.is_none() && !node.loopback_parent {
                return Some("loopback_named_remotely");
            }
        } else if !public.enabled() {
            return Some("non_loopback_not_enabled");
        } else if fetch::address::public_origin(&node.origin).is_none() {
            return Some("special_use_name");
        } else if !public.permits(&node.origin) {
            return Some("public_origin_not_listed");
        }
        if !on_origin(&node.discovery_url, &node.origin) {
            Some("invalid_endpoint")
        } else if node.depth > self.config.budgets.max_depth {
            Some("depth_limit")
        } else if self.contacted == self.config.budgets.max_origins {
            Some("origin_limit")
        } else {
            None
        }
    }

    fn visit(&mut self, origin: &str) {
        let mut node = self.nodes.remove(origin).expect("queued room is recorded");
        self.visit_node(&mut node);
        self.nodes.insert(origin.to_owned(), node);
    }

    fn visit_node(&mut self, node: &mut Node) {
        let unavailable = Some("descriptor_unavailable");
        node.peer_list = ListStatus::without("not_fetched", unavailable);
        if let Some(code) = self.not_contacted(node) {
            node.descriptor = Descriptor::without("not_fetched", code);
            return;
        }
        self.contacted += 1;
        let cap = self.config.budgets.max_response_bytes;
        let text = match self.fetch_text(&node.discovery_url, cap) {
            Ok(text) => text,
            Err(code) => {
                node.descriptor = Descriptor::without("not_fetched", code);
                return;
            }
        };
        let seed = node.seed.map(|index| &self.config.seeds[index]);
        let descriptor = match parse_unique(&text) {
            Ok(value) if crate::validators()[0].is_valid(&value) => value,
            _ => {
                node.descriptor = Descriptor::without("refused", "invalid_discovery");
                return;
            }
        };
        let world_id = descriptor["id"].as_str().unwrap_or_default().to_owned();
        // One room's id must not make the whole view fail its schema.
        if world_id.len() > MAX_WORLD_ID_BYTES {
            node.descriptor = Descriptor::without("refused", "invalid_discovery");
            return;
        }
        if seed
            .and_then(|seed| seed.world.as_deref())
            .is_some_and(|world| world != world_id)
        {
            node.descriptor = Descriptor::without("refused", "world_mismatch");
            return;
        }
        // A public room that declares the origin it signs requests for must be the origin it
        // was read from. Loopback rooms often declare their public name, so they are not held
        // to it.
        let declared = descriptor["authentication"]["signature"]["canonical_origin"].as_str();
        if !loopback_origin(&node.origin)
            && declared.is_some_and(|declared| declared != node.origin)
        {
            node.descriptor = Descriptor::without("refused", "origin_mismatch");
            return;
        }
        let Some(key_ids) = room_key_ids(&descriptor) else {
            node.descriptor = Descriptor::without("refused", "invalid_room_key");
            return;
        };
        node.key_ids = key_ids;
        node.not_wanted = descriptor["referral_preference"] == "not_wanted";
        node.descriptor = Descriptor {
            outcome: "fetched",
            code: None,
            world_id: Some(world_id.clone()),
            sha256: Some(sha256_hex(text.as_bytes())),
            room_key_ids: Some(node.key_ids.clone()),
            referral_preference: Some(match descriptor["referral_preference"].as_str() {
                Some("listing_welcome") => "listing_welcome",
                Some("not_wanted") => "not_wanted",
                _ => "not_stated",
            }),
        };
        if intersects(&node.key_ids, &self.config.block.key_ids) {
            node.omitted = Some("blocked_key");
            return;
        }
        if node.seed.is_none() {
            if self.allow_active()
                && !self.config.allow.origins.contains(&node.origin)
                && !intersects(&node.key_ids, &self.config.allow.key_ids)
            {
                node.omitted = Some("not_allowed");
                return;
            }
            if node.not_wanted {
                node.omitted = Some("referral_not_wanted");
                return;
            }
        }
        let advertised = descriptor["capabilities"]
            .as_array()
            .is_some_and(|items| items.iter().any(|item| item == CAPABILITY));
        if !advertised {
            node.peer_list = ListStatus::without("not_advertised", None);
            return;
        }
        let endpoint = descriptor["endpoints"]["peers"]
            .as_str()
            .unwrap_or_default();
        if !on_origin(endpoint, &node.origin) || descriptor["authentication"]["peers"] != "none" {
            node.peer_list = ListStatus::without("refused", Some("invalid_endpoint"));
            return;
        }
        let cap = MAX_PEER_LIST_BYTES.min(self.config.budgets.max_response_bytes);
        let rotations = self.fetch_rotations(node, &descriptor);
        let list_text = match self.fetch_text(endpoint, cap) {
            Ok(text) => text,
            Err(code) => {
                node.peer_list = ListStatus::without("not_fetched", Some(code));
                node.peer_list.room_key_rotations = rotations.map(|(status, _)| status);
                return;
            }
        };
        self.judge(node, &world_id, &list_text, rotations);
    }

    /// The room's rotation document, when its descriptor advertises one: the fetched text, or
    /// a status saying why there is none. The text is judged with the list, once pins are known.
    fn fetch_rotations(
        &mut self,
        node: &Node,
        descriptor: &Value,
    ) -> Option<(RotationStatus, Option<String>)> {
        let advertised = descriptor["capabilities"]
            .as_array()
            .is_some_and(|items| items.iter().any(|item| item == ROTATION_CAPABILITY));
        if !advertised {
            return None;
        }
        let endpoint = descriptor["endpoints"]["room_key_rotations"]
            .as_str()
            .unwrap_or_default();
        if !on_origin(endpoint, &node.origin)
            || descriptor["authentication"]["room_key_rotations"] != "none"
        {
            return Some((RotationStatus::without("refused", "invalid_endpoint"), None));
        }
        let cap = MAX_ROTATIONS_BYTES.min(self.config.budgets.max_response_bytes);
        Some(match self.fetch_text(endpoint, cap) {
            Ok(text) => (
                RotationStatus::without("not_fetched", "not_judged"),
                Some(text),
            ),
            Err(code) => (RotationStatus::without("not_fetched", code), None),
        })
    }

    /// Verify a rotation chain from `pins`. When it verifies, the pins move to its newest key
    /// set, which the verifier has already checked equals the descriptor's `room_keys`.
    fn judge_rotations(
        &self,
        node: &Node,
        world_id: &str,
        pins: &[String],
        text: &str,
    ) -> (RotationStatus, Option<Vec<String>>) {
        let cached = self
            .previous
            .get(&node.origin)
            .and_then(|cached| cached.rotations_utf8.as_deref());
        let options = RotationOptions {
            now: self.now,
            trusted_key_ids: pins,
            current_key_ids: Some(&node.key_ids),
            previous: cached,
            expect_origin: Some(&node.origin),
            expect_world_id: Some(world_id),
        };
        match verify_room_key_rotations(text, &options, &DefaultSealVerifier) {
            Ok(report) => {
                let moved = report.anchor_sequence != Some(report.last_sequence);
                let status = RotationStatus {
                    outcome: "verified",
                    code: None,
                    first_sequence: Some(report.first_sequence),
                    last_sequence: Some(report.last_sequence),
                    anchor_sequence: report.anchor_sequence,
                    head_key_ids: Some(report.head_key_ids.clone()),
                    pins_moved: Some(moved),
                    rollback_checked: Some(report.rollback_checked),
                    prior_commitment_visible: Some(
                        report.statements[0].prior_commitment != "not_visible",
                    ),
                    prerotation: Some(report.prerotation),
                    commitments_satisfied: Some(report.commitments_satisfied),
                };
                (status, Some(report.head_key_ids))
            }
            Err(error) => (RotationStatus::without("refused", error.code()), None),
        }
    }

    /// Verify one list with the shared verifier and, when it is accepted, record what it names.
    fn judge(
        &mut self,
        node: &mut Node,
        world_id: &str,
        list_text: &str,
        rotations: Option<(RotationStatus, Option<String>)>,
    ) {
        let cached = self.previous.get(&node.origin);
        let seed_pins = node
            .seed
            .and_then(|index| self.config.seeds[index].key_ids.clone());
        let (pins, pin_source) = match (seed_pins, cached) {
            (Some(pins), _) => (pins, "seed_key_ids"),
            (None, Some(cached)) => (cached.pinned_key_ids.clone(), "rollback_cache"),
            (None, None) => (node.key_ids.clone(), "descriptor_first_use"),
        };
        if pins.is_empty() {
            // A list with no key to hold it to is not accepted on the list's own word.
            node.peer_list = ListStatus::without("refused", Some("untrusted_signer"));
            return;
        }
        // A verified rotation chain that starts at a pinned key moves the pins to the room's
        // current keys. A refused chain leaves them where they were.
        let (rotation_status, rotations_text, pins) = match rotations {
            Some((_, Some(text))) => {
                let (status, head) = self.judge_rotations(node, world_id, &pins, &text);
                let accepted = head.is_some();
                (Some(status), accepted.then_some(text), head.unwrap_or(pins))
            }
            Some((status, None)) => (Some(status), None, pins),
            None => (None, None, pins),
        };
        let options = PeerListOptions {
            now: self.now,
            trusted_key_ids: &pins,
            previous: cached.map(|cached| cached.list_utf8.as_str()),
            expect_origin: Some(&node.origin),
            expect_world_id: Some(world_id),
        };
        let report = match verify_peer_list(list_text, &options, &DefaultSealVerifier) {
            Ok(report) => report,
            Err(error) => {
                node.peer_list = ListStatus::without("refused", Some(error.code()));
                node.peer_list.room_key_rotations = rotation_status;
                return;
            }
        };
        let signers: Vec<String> = report
            .signatures
            .iter()
            .map(|signature| signature.key_id.clone())
            .collect();
        if intersects(&signers, &self.config.block.key_ids) {
            node.omitted = Some("blocked_key");
            return;
        }
        let pinned_signers: Vec<String> = report
            .signatures
            .iter()
            .filter(|signature| signature.pinned)
            .map(|signature| signature.key_id.clone())
            .collect();
        let effective_rotations =
            rotations_text.or_else(|| cached.and_then(|cached| cached.rotations_utf8.clone()));
        // When the effective rotation chain carries an active `next_key_commitment`
        // pre-rotation commitment, a stolen current key must not be able to bypass the
        // commitment by cross-signing a peer list alongside an uncommitted key from the
        // room's own descriptor.
        let has_active_commitment = effective_rotations.as_deref().is_some_and(|doc| {
            parse_room_key_rotations(doc).map_or(true, |parsed| {
                parsed
                    .rotations
                    .last()
                    .is_some_and(|last| last.next_key_commitment.is_some())
            })
        });
        // A key the room now publishes becomes pinned only when it signs beside a key that
        // was already pinned (and only when no pre-rotation commitment restricts rotation).
        let mut next_pins: Vec<String> = signers
            .iter()
            .filter(|id| pins.contains(id) || (!has_active_commitment && node.key_ids.contains(id)))
            .take(4)
            .cloned()
            .collect();
        next_pins.sort();
        let entry = CachedPublisher {
            origin: node.origin.clone(),
            world_id: world_id.to_owned(),
            pinned_key_ids: next_pins,
            list_utf8: list_text.to_owned(),
            rotations_utf8: effective_rotations,
        };
        // The cache has a fixed size and nothing is ever evicted from it: an evicted entry
        // is a rollback reference lost, which is what a room with many origins would aim
        // for. A list that cannot be recorded is refused instead, and its publisher's
        // earlier entry, if any, stays. Without this the finished cache could not be
        // written, and every later run would fail until someone edited the file.
        let next_bytes =
            self.cache_bytes - cached.map_or(0, cache_entry_bytes) + cache_entry_bytes(&entry);
        let next_count = self.cache.publishers.len() + usize::from(cached.is_none());
        if next_bytes > MAX_INPUT_BYTES || next_count > MAX_CACHED_PUBLISHERS {
            node.peer_list = ListStatus::without("refused", Some("rollback_cache_full"));
            node.peer_list.room_key_rotations = rotation_status;
            return;
        }
        self.cache_bytes = next_bytes;
        self.cache.put(entry);
        node.peer_list = ListStatus {
            outcome: "verified",
            code: None,
            sequence: Some(report.sequence),
            issued_at: Some(report.issued_at.clone()),
            not_after: Some(report.not_after.clone()),
            content_sha256: Some(report.content_sha256.clone()),
            signer_key_ids: Some(signers),
            pin_source: Some(pin_source),
            rollback_checked: Some(report.rollback_checked),
            room_key_rotations: rotation_status,
        };
        let list = parse_peer_list(list_text).expect("a verified list parses");
        let publisher_loopback = loopback_origin(&node.origin);
        for entry in list.entries {
            let target = entry.peer_origin.clone();
            if self.config.block.origins.contains(&target) {
                self.omitted.entry(target).or_insert("blocked_origin");
                continue;
            }
            let known = target == node.origin || self.nodes.contains_key(&target);
            if !known {
                if self.allow_active()
                    && self.config.allow.key_ids.is_empty()
                    && !self.config.allow.origins.contains(&target)
                {
                    self.omitted.entry(target).or_insert("not_allowed");
                    continue;
                }
                // The room being judged is out of `nodes` while it is visited, so it is
                // counted here by hand.
                if self.nodes.len() + 1 >= self.config.budgets.max_rooms {
                    self.room_limit_reached = true;
                    continue;
                }
                self.nodes.insert(
                    target.clone(),
                    Node {
                        origin: target.clone(),
                        discovery_url: entry.discovery_url.clone(),
                        depth: node.depth + 1,
                        seed: None,
                        descriptor: Descriptor::without("not_fetched", "not_reached"),
                        peer_list: ListStatus::without("not_fetched", None),
                        listed_by: Vec::new(),
                        key_ids: Vec::new(),
                        not_wanted: false,
                        loopback_parent: false,
                        omitted: None,
                    },
                );
                self.queue.push_back(target.clone());
            }
            let listing = Listing {
                via_origin: node.origin.clone(),
                via_world_id: world_id.to_owned(),
                list_sequence: report.sequence,
                list_content_sha256: report.content_sha256.clone(),
                list_issued_at: report.issued_at.clone(),
                list_not_after: report.not_after.clone(),
                signer_key_ids: pinned_signers.clone(),
                discovery_url: entry.discovery_url,
                peer_key_ids: entry.peer_key_ids,
                peer_key_ids_match: None,
                consent: entry.consent,
                note: entry.note,
            };
            // A list cannot name its own publisher, so the target is always another room.
            if let Some(target) = self.nodes.get_mut(&target) {
                // A loopback room is read because a loopback list named it, so it is read at
                // the address that list gave. A list on another machine that named the room
                // first must not have chosen the path requested on this machine.
                if publisher_loopback
                    && !target.loopback_parent
                    && target.seed.is_none()
                    && loopback_origin(&target.origin)
                {
                    target.discovery_url.clone_from(&listing.discovery_url);
                }
                target.listed_by.push(listing);
                target.loopback_parent |= publisher_loopback;
            }
        }
    }
}

/// Every simple path from a seed to `target`, shortest first, as origins in order.
fn paths_to(
    nodes: &BTreeMap<String, Node>,
    target: &str,
    max_edges: usize,
) -> (Vec<Vec<String>>, bool) {
    let mut found = Vec::new();
    let mut steps = 0;
    let mut queue = VecDeque::from([vec![target.to_owned()]]);
    while let Some(chain) = queue.pop_front() {
        steps += 1;
        if steps > MAX_PATH_STEPS {
            return (found, true);
        }
        let node = &nodes[chain.last().expect("a chain has a head")];
        if node.seed.is_some() {
            if found.len() == MAX_PATHS_PER_ROOM {
                return (found, true);
            }
            found.push(chain.iter().rev().cloned().collect());
        }
        if chain.len() > max_edges {
            continue;
        }
        for listing in &node.listed_by {
            if !chain.contains(&listing.via_origin) && nodes.contains_key(&listing.via_origin) {
                let mut longer = chain.clone();
                longer.push(listing.via_origin.clone());
                queue.push_back(longer);
            }
        }
    }
    (found, false)
}

/// What a run is evaluating: the clock, and where its bytes come from.
pub struct Run<'a> {
    /// Evaluation time in POSIX seconds.
    pub now: i64,
    /// `network` or `saved_observation`.
    pub source: &'static str,
    /// When the bytes were fetched.
    pub observed_at: &'a str,
    /// Whether the operator supplied a rollback cache.
    pub cache_supplied: bool,
}

/// Walk outward from the seeds through verified lists, inside the configured budgets.
///
/// A room is fetched at most once. A list that fails any check is recorded with the
/// contract's code and is not followed, so a bad list cannot affect rooms reached another
/// way. Nothing is retried, and the walk always returns what it has.
pub fn crawl<F: Fetcher>(
    config: &PeerConfig,
    cache: &PeerCache,
    run: &Run<'_>,
    fetcher: &mut F,
) -> Result<Outcome> {
    config.validate()?;
    let mut crawl = Crawl {
        config,
        previous: cache,
        cache: cache.clone(),
        cache_bytes: CACHE_ENVELOPE_BYTES
            + cache
                .publishers
                .iter()
                .map(cache_entry_bytes)
                .sum::<usize>(),
        now: run.now,
        fetcher,
        nodes: BTreeMap::new(),
        queue: VecDeque::new(),
        omitted: BTreeMap::new(),
        fetches: Vec::new(),
        contacted: 0,
        requests: 0,
        bytes: 0,
        deadline_passed: false,
        room_limit_reached: false,
    };
    for (index, seed) in config.seeds.iter().enumerate() {
        if config.block.origins.contains(&seed.origin) {
            crawl.omitted.insert(seed.origin.clone(), "blocked_origin");
            continue;
        }
        if crawl.nodes.len() == config.budgets.max_rooms {
            crawl.room_limit_reached = true;
            continue;
        }
        crawl.nodes.insert(
            seed.origin.clone(),
            Node {
                origin: seed.origin.clone(),
                discovery_url: format!("{}{DISCOVERY_PATH}", seed.origin),
                depth: 0,
                seed: Some(index),
                descriptor: Descriptor::without("not_fetched", "not_reached"),
                peer_list: ListStatus::without("not_fetched", None),
                listed_by: Vec::new(),
                key_ids: Vec::new(),
                not_wanted: false,
                loopback_parent: false,
                omitted: None,
            },
        );
        crawl.queue.push_back(seed.origin.clone());
    }
    while let Some(origin) = crawl.queue.pop_front() {
        crawl.visit(&origin);
    }
    let Crawl {
        mut nodes,
        mut omitted,
        cache: next_cache,
        fetches,
        contacted,
        requests,
        bytes,
        room_limit_reached,
        ..
    } = crawl;
    let allow_active = !config.allow.origins.is_empty() || !config.allow.key_ids.is_empty();
    for node in nodes.values_mut() {
        // A room that could not be read publishes no key the reader could have allowed.
        if node.omitted.is_none()
            && allow_active
            && node.seed.is_none()
            && node.descriptor.outcome != "fetched"
            && !config.allow.origins.contains(&node.origin)
        {
            node.omitted = Some("not_allowed");
        }
        if let Some(reason) = node.omitted {
            omitted.entry(node.origin.clone()).or_insert(reason);
        }
        if node.not_wanted {
            // A seed is the operator's own choice, so it stays; what others said of it goes.
            node.listed_by.clear();
        }
    }
    nodes.retain(|_, node| node.omitted.is_none());
    let hints: BTreeMap<String, Vec<String>> = nodes
        .values()
        .filter(|node| node.descriptor.outcome == "fetched")
        .map(|node| (node.origin.clone(), node.key_ids.clone()))
        .collect();
    let max_edges = config.budgets.max_depth + 1;
    let mut rooms: Vec<Room> = nodes
        .values()
        .map(|node| {
            let (mut paths, paths_truncated) = paths_to(&nodes, &node.origin, max_edges);
            paths.sort_by(|left, right| left.len().cmp(&right.len()).then_with(|| left.cmp(right)));
            let mut listed_by: Vec<Listing> = node
                .listed_by
                .iter()
                .filter(|listing| nodes.contains_key(&listing.via_origin))
                .cloned()
                .collect();
            for listing in &mut listed_by {
                listing.peer_key_ids_match = match (&listing.peer_key_ids, hints.get(&node.origin))
                {
                    (Some(stated), Some(published)) => Some(intersects(stated, published)),
                    _ => None,
                };
            }
            listed_by.sort_by(|left, right| left.via_origin.cmp(&right.via_origin));
            Room {
                origin: node.origin.clone(),
                discovery_url: node.discovery_url.clone(),
                depth: node.depth,
                seed: node.seed.is_some(),
                descriptor: node.descriptor.clone(),
                peer_list: node.peer_list.clone(),
                listed_by,
                paths,
                paths_truncated,
            }
        })
        .collect();
    rooms.sort_by(|left, right| {
        left.depth
            .cmp(&right.depth)
            .then_with(|| left.origin.cmp(&right.origin))
    });
    let view = PeerView {
        format: FORMAT,
        content_trust: "untrusted_peer_list",
        outside_systems: "not_granted",
        treat_as_data_only: true,
        source: run.source,
        evaluated_at: utc(run.now),
        rooms,
        omitted: omitted
            .into_iter()
            .map(|(origin, reason)| Omitted { origin, reason })
            .collect(),
        report: PeerReport {
            origins_contacted: contacted,
            requests,
            response_bytes: bytes,
            room_limit_reached,
            budgets: config.budgets.clone(),
            rollback_cache: if run.cache_supplied {
                "supplied"
            } else {
                "not_supplied"
            },
            pq_seal_feature_enabled: PQ_SEAL_ENABLED,
            verification_scope: "pinned_signatures_binding_sequence_and_expiry",
            ordering: "shortest_path_length_then_origin",
            non_loopback_fetching: config.public_https.mode(),
            listing_is_endorsement: false,
            consent_verified: false,
            authority_transferred: false,
        },
        observation: Observation {
            observed_at: run.observed_at.to_owned(),
            fetches,
        },
    };
    Ok(Outcome {
        view,
        cache: next_cache,
    })
}

/// Fetch from the configured seeds and evaluate at `now`: loopback rooms over HTTP, and rooms
/// on other machines over HTTPS only when `public_https` allows them.
pub fn fetch_peers(config: &PeerConfig, cache: Option<&PeerCache>, now: i64) -> Result<Outcome> {
    let mut fetcher = fetch::HttpFetcher::with_public(
        &config.budgets,
        &config.public_https,
        std::sync::Arc::new(fetch::SystemResolver),
    )?;
    fetch_peers_with(config, cache, now, &mut fetcher)
}

/// [`fetch_peers`] with a fetcher the caller built, such as one with its own resolver.
pub fn fetch_peers_with(
    config: &PeerConfig,
    cache: Option<&PeerCache>,
    now: i64,
    fetcher: &mut fetch::HttpFetcher,
) -> Result<Outcome> {
    let observed_at = utc(system_time());
    crawl(
        config,
        cache.unwrap_or(&PeerCache::default()),
        &Run {
            now,
            source: "network",
            observed_at: &observed_at,
            cache_supplied: cache.is_some(),
        },
        fetcher,
    )
}

fn schema() -> &'static jsonschema::Validator {
    static VALIDATOR: OnceLock<jsonschema::Validator> = OnceLock::new();
    VALIDATOR.get_or_init(|| {
        let schema: Value = serde_json::from_str(SCHEMA).expect("bundled peer view schema parses");
        jsonschema::options()
            .should_validate_formats(true)
            .build(&schema)
            .expect("bundled peer view schema compiles")
    })
}

/// Saved fetches, each answered once. A room chooses its own endpoint paths, so one run can
/// ask the same URL up to three times and get a different answer each time. The saved
/// answers for one URL are therefore replayed in the order they were recorded, and a request
/// past the last of them was not observed.
struct Replay(Vec<Option<Fetched>>);

impl Fetcher for Replay {
    fn fetch(&mut self, url: &str, allowance: usize) -> std::result::Result<Vec<u8>, FetchError> {
        let saved = self
            .0
            .iter_mut()
            .find(|fetched| fetched.as_ref().is_some_and(|fetched| fetched.url == url))
            .and_then(Option::take)
            .ok_or(FetchError::NotObserved)?;
        match (&saved.body_utf8, &saved.code) {
            (Some(body), None) if body.len() <= allowance => Ok(body.clone().into_bytes()),
            (Some(_), None) => Err(FetchError::ResponseLimit),
            (_, code) => Err(FETCH_CODES
                .iter()
                .find(|known| Some(**known) == code.as_deref())
                .map_or(FetchError::NotObserved, |known| FetchError::Saved(known))),
        }
    }
}

/// Evaluate a saved result again, offline, with this configuration's filters and budgets.
///
/// Only the saved observation is read: every list is verified again from its exact text, and
/// a URL the earlier run did not fetch is reported as `not_in_observation`. Nothing is
/// contacted, so a reader can change its allow and block lists without telling any room.
pub fn review(
    config: &PeerConfig,
    saved: &str,
    cache: Option<&PeerCache>,
    now: i64,
) -> Result<Outcome> {
    if saved.len() > MAX_INPUT_BYTES {
        return Err(Error::InputLimit);
    }
    let value = parse_unique(saved).map_err(|_| Error::InvalidJson)?;
    if !schema().is_valid(&value) {
        return Err(Error::InvalidPeerObservation);
    }
    let observation: Observation = serde_json::from_value(value["observation"].clone())
        .map_err(|_| Error::InvalidPeerObservation)?;
    for fetched in &observation.fetches {
        let consistent = match (&fetched.body_utf8, &fetched.sha256, &fetched.code) {
            (Some(body), Some(digest), None) => {
                fetched.outcome == "ok" && sha256_hex(body.as_bytes()) == *digest
            }
            (None, None, Some(_)) => fetched.outcome == "failed",
            _ => false,
        };
        if !consistent {
            return Err(Error::InvalidPeerObservation);
        }
    }
    let observed_at = observation.observed_at.clone();
    let mut fetcher = Replay(observation.fetches.into_iter().map(Some).collect());
    crawl(
        config,
        cache.unwrap_or(&PeerCache::default()),
        &Run {
            now,
            source: "saved_observation",
            observed_at: &observed_at,
            cache_supplied: cache.is_some(),
        },
        &mut fetcher,
    )
}

/// Check a view against the bundled output schema. Used before anything is printed.
pub fn view_json(view: &PeerView) -> Result<Value> {
    let value = serde_json::to_value(view).map_err(|_| Error::Output)?;
    if !schema().is_valid(&value) {
        return Err(Error::Output);
    }
    Ok(value)
}

#[cfg(test)]
mod tests;
