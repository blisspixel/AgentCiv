//! Loopback HTTP Commons host. It records messages for one world and does not claim
//! the profile is fully proven until the public conformance cases pass.

mod http;
#[cfg(test)]
mod resource_tests;
mod resources;
pub use resources::Resources;
pub mod backup;
pub mod listener;
pub mod merkle;
pub mod mls_relay;
pub mod mls_relay_http;
pub mod peers;
pub mod runtime;
pub mod setup;
pub mod signature;
pub(crate) mod store;
pub use store::files::Config as AttachmentConfig;
mod validate;
pub mod webfinger;

#[cfg(test)]
mod tests;

use std::fs;
use std::net::{IpAddr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use agentciv_archive::checkpoint_head::{head_algorithm_allowed, valid_world_id};
use agentciv_archive::issue::{SealKey, files::read_key_file};
use serde::Deserialize;
use std::collections::BTreeSet;
use tokio::net::TcpListener;
use tokio::sync::oneshot;

use crate::http::{App, router};
use crate::listener::{BoundedListener, ConnectionLimits};
use crate::peers::{
    Clock, DiscoveryConfig, ReferralPreference, RoomKey, ServedPeers, ServedReferral,
    ServedReferralRevocations, ServedRotations,
};
use crate::signature::{RegisteredKey, SignatureAlg};
use crate::store::{
    EndingError, MAX_AUTONOMY_CASE_BYTES, MAX_CHARTER_BYTES, MAX_OVERSIGHT_BYTES, Store, StoreError,
};
pub use crate::store::{NOTICE_PERIOD_SECONDS, PlannedEnding};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Visibility {
    SenderOnly,
    Addressed,
    Members,
}

impl Visibility {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::SenderOnly => "sender_only",
            Self::Addressed => "addressed",
            Self::Members => "members",
        }
    }

    fn parse(value: &str) -> Option<Self> {
        match value {
            "sender_only" => Some(Self::SenderOnly),
            "addressed" => Some(Self::Addressed),
            "members" => Some(Self::Members),
            _ => None,
        }
    }
}

#[derive(Clone)]
pub struct Credential {
    pub principal: String,
    /// Bearer token. `None` makes a key-only principal that can authenticate
    /// only by a signed request with one of its registered public keys.
    pub token: Option<String>,
    pub read: bool,
    pub write: bool,
}

#[derive(Clone)]
pub struct HostConfig {
    pub world_id: String,
    pub title: String,
    pub database_path: PathBuf,
    pub listen: SocketAddr,
    /// Optional canonical public origin (`https://host[:port]`) for operation
    /// behind a TLS-terminating proxy that forwards requests unchanged. Discovery
    /// advertises it and signed requests bind to it. The listener stays loopback.
    pub public_origin: Option<String>,
    pub visibility: Visibility,
    pub retention_seconds: i64,
    pub max_payload_bytes: usize,
    pub credentials: Vec<Credential>,
    /// Operator-registered public keys for the optional `auth.signature`
    /// extension. Each key names a principal that also has a credential, and
    /// inherits that credential's grants. Empty disables signed requests.
    pub signing_keys: Vec<RegisteredKey>,
    /// Optional `world.charter` file. Read at startup; a changed digest appends `charter.changed`.
    pub charter: Option<CharterConfig>,
    /// Optional `world.oversight` notice file (`agentciv-oversight-notice/0.1-draft`). Read and
    /// validated at startup; a changed digest appends `oversight.changed`.
    pub oversight_notice: Option<PathBuf>,
    /// Optional `world.autonomy_case` file (`agentciv-autonomy-case/0.1-draft`). Read and
    /// validated at startup; a changed digest appends `autonomy_case.changed`.
    pub autonomy_case: Option<PathBuf>,
    /// Optional `world.ending` planned ending (docs/ENDING_NOTICE.md). Recorded at startup; a
    /// new, changed, or removed one appends `ending.noticed`. It never delays a stop.
    pub planned_ending: Option<PlannedEnding>,
    /// Optional `discovery.peers` settings: a signed peer list file, the room's public keys,
    /// and the room's referral preference. The default publishes nothing.
    pub discovery: DiscoveryConfig,
    /// Optional seal key file (`agentciv-archive keygen`) the host signs its checkpoint
    /// head with. `None`, the default, serves unsigned checkpoints exactly as before.
    /// Needs `members` visibility, the only kind that serves checkpoints.
    pub checkpoint_signing_key: Option<PathBuf>,
    /// Optional additional public checkpoint head keys advertised alongside the active
    /// signing key during key rotation (at most 3 additional keys, 4 total in discovery).
    /// Public keys only: the host never needs old or next private keys on disk.
    pub checkpoint_additional_keys: Vec<RoomKey>,
    /// Optional enforced history expiry (`history.expiry`, docs/HISTORY_EXPIRY.md). `false`,
    /// the default, keeps every event. `true` deletes events past `retention_seconds` at
    /// startup and then at least every `min(retention_seconds, 3600)` seconds.
    pub enforce_expiry: bool,
    pub enable_rooms: bool,
    pub activities: Vec<agentciv_activities::Activity>,
    pub attachments: Option<AttachmentConfig>,
    pub resources: Resources,
}

#[derive(Clone, Debug)]
pub struct CharterConfig {
    pub path: PathBuf,
    pub media_type: String,
}

#[derive(Debug)]
pub enum HostError {
    Config(String),
    Storage,
    Bind(String),
}

impl std::fmt::Display for HostError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Config(detail) => write!(formatter, "invalid configuration: {detail}"),
            Self::Storage => write!(formatter, "storage could not be prepared"),
            Self::Bind(detail) => write!(formatter, "could not listen: {detail}"),
        }
    }
}

#[derive(Deserialize)]
struct ConfigFile {
    world_id: String,
    title: String,
    database_path: PathBuf,
    listen: String,
    #[serde(default)]
    public_origin: Option<String>,
    visibility: String,
    retention_seconds: i64,
    max_payload_bytes: u64,
    credentials: Vec<CredentialFile>,
    #[serde(default)]
    charter_path: Option<PathBuf>,
    #[serde(default)]
    charter_media_type: Option<String>,
    #[serde(default)]
    oversight_notice_path: Option<PathBuf>,
    #[serde(default)]
    autonomy_case_path: Option<PathBuf>,
    #[serde(default)]
    planned_ending: Option<serde_json::Value>,
    #[serde(default)]
    peers_path: Option<PathBuf>,
    #[serde(default)]
    room_keys: Vec<RoomKeyFile>,
    #[serde(default)]
    room_key_rotations_path: Option<PathBuf>,
    #[serde(default)]
    referral_preference: Option<String>,
    #[serde(default)]
    webfinger: bool,
    #[serde(default)]
    referral_path: Option<PathBuf>,
    #[serde(default)]
    referral_revocations_path: Option<PathBuf>,
    #[serde(default)]
    checkpoint_signing_key_path: Option<PathBuf>,
    #[serde(default)]
    checkpoint_additional_keys: Vec<RoomKeyFile>,
    #[serde(default)]
    enforce_expiry: bool,
    #[serde(default)]
    enable_rooms: bool,
    #[serde(default)]
    activities: Vec<agentciv_activities::Activity>,
    #[serde(default)]
    attachments: Option<AttachmentConfig>,
    #[serde(default)]
    resources: Resources,
}

#[derive(Deserialize)]
struct RoomKeyFile {
    alg: String,
    public_key_b64: String,
}

#[derive(Deserialize)]
struct CredentialFile {
    principal: String,
    #[serde(default)]
    token: Option<String>,
    read: bool,
    write: bool,
    #[serde(default)]
    public_keys: Vec<PublicKeyFile>,
}

#[derive(Deserialize)]
struct PublicKeyFile {
    alg: String,
    public_key_b64: String,
    #[serde(default)]
    not_after: Option<String>,
}

/// Read the `planned_ending` configuration member: absent or `null` for none, otherwise an object
/// with a string `planned_end` and an optional string or `null` `short_notice_basis`, and no
/// other member. Every other shape is the one fixed refusal; `checked_config` checks the values.
fn planned_ending_from(
    value: Option<&serde_json::Value>,
) -> Result<Option<PlannedEnding>, HostError> {
    let invalid = || HostError::Config(PLANNED_ENDING_INVALID.to_owned());
    let Some(value) = value.filter(|value| !value.is_null()) else {
        return Ok(None);
    };
    let object = value.as_object().ok_or_else(invalid)?;
    if object
        .keys()
        .any(|key| key != "planned_end" && key != "short_notice_basis")
    {
        return Err(invalid());
    }
    let planned_end = object
        .get("planned_end")
        .and_then(serde_json::Value::as_str)
        .ok_or_else(invalid)?
        .to_owned();
    let short_notice_basis = match object.get("short_notice_basis") {
        None | Some(serde_json::Value::Null) => None,
        Some(serde_json::Value::String(basis)) => Some(basis.clone()),
        Some(_) => return Err(invalid()),
    };
    Ok(Some(PlannedEnding {
        planned_end,
        short_notice_basis,
    }))
}

pub fn load_config(path: &Path) -> Result<HostConfig, HostError> {
    let text = fs::read_to_string(path)
        .map_err(|_| HostError::Config("configuration file could not be read".to_owned()))?;
    parse_config(&text)
}

fn parse_config(text: &str) -> Result<HostConfig, HostError> {
    let file: ConfigFile = serde_json::from_str(text)
        .map_err(|_| HostError::Config("configuration file is not valid JSON".to_owned()))?;
    let planned_ending = planned_ending_from(file.planned_ending.as_ref())?;
    let listen = file
        .listen
        .parse::<SocketAddr>()
        .map_err(|_| HostError::Config("listen address is invalid".to_owned()))?;
    let visibility = Visibility::parse(&file.visibility)
        .ok_or_else(|| HostError::Config("visibility is invalid".to_owned()))?;
    let mut signing_keys = Vec::new();
    for credential in &file.credentials {
        for key in &credential.public_keys {
            let alg = SignatureAlg::parse(&key.alg)
                .ok_or_else(|| HostError::Config("public key algorithm is invalid".to_owned()))?;
            let public_key =
                signature::canonical_b64decode(&key.public_key_b64).ok_or_else(|| {
                    HostError::Config("public key is not canonical base64".to_owned())
                })?;
            let not_after = match &key.not_after {
                Some(text) => Some(signature::parse_not_after(text).ok_or_else(|| {
                    HostError::Config(
                        "public key not_after must be UTC like 2027-01-01T00:00:00Z".to_owned(),
                    )
                })?),
                None => None,
            };
            signing_keys.push(RegisteredKey {
                principal: credential.principal.clone(),
                alg,
                public_key,
                not_after,
            });
        }
    }
    let mut room_keys = Vec::new();
    for key in &file.room_keys {
        let alg = SignatureAlg::parse(&key.alg)
            .ok_or_else(|| HostError::Config("room key algorithm is invalid".to_owned()))?;
        let public_key = signature::canonical_b64decode(&key.public_key_b64)
            .ok_or_else(|| HostError::Config("room key is not canonical base64".to_owned()))?;
        room_keys.push(RoomKey { alg, public_key });
    }
    let mut checkpoint_additional_keys = Vec::new();
    for key in &file.checkpoint_additional_keys {
        let alg = SignatureAlg::parse(&key.alg).ok_or_else(|| {
            HostError::Config("checkpoint additional key algorithm is invalid".to_owned())
        })?;
        let public_key = signature::canonical_b64decode(&key.public_key_b64).ok_or_else(|| {
            HostError::Config("checkpoint additional key is not canonical base64".to_owned())
        })?;
        checkpoint_additional_keys.push(RoomKey { alg, public_key });
    }
    let referral_preference = match &file.referral_preference {
        Some(text) => Some(ReferralPreference::parse(text).ok_or_else(|| {
            HostError::Config(
                "referral preference must be listing_welcome or not_wanted".to_owned(),
            )
        })?),
        None => None,
    };
    let credentials = file
        .credentials
        .into_iter()
        .map(|credential| Credential {
            principal: credential.principal,
            token: credential.token,
            read: credential.read,
            write: credential.write,
        })
        .collect();
    checked_config(HostConfig {
        world_id: file.world_id,
        title: file.title,
        database_path: file.database_path,
        listen,
        public_origin: file.public_origin,
        visibility,
        retention_seconds: file.retention_seconds,
        max_payload_bytes: usize::try_from(file.max_payload_bytes)
            .map_err(|_| HostError::Config("payload limit is too large".to_owned()))?,
        credentials,
        charter: file.charter_path.map(|path| CharterConfig {
            path,
            media_type: file
                .charter_media_type
                .unwrap_or_else(|| "text/markdown".to_owned()),
        }),
        oversight_notice: file.oversight_notice_path,
        autonomy_case: file.autonomy_case_path,
        planned_ending,
        signing_keys,
        discovery: DiscoveryConfig {
            peers_path: file.peers_path,
            room_keys,
            room_key_rotations_path: file.room_key_rotations_path,
            referral_preference,
            webfinger: file.webfinger,
            referral_path: file.referral_path,
            referral_revocations_path: file.referral_revocations_path,
        },
        checkpoint_signing_key: file.checkpoint_signing_key_path,
        checkpoint_additional_keys,
        enforce_expiry: file.enforce_expiry,
        enable_rooms: file.enable_rooms,
        activities: file.activities,
        attachments: file.attachments,
        resources: file.resources,
    })
}

pub fn checked_config(config: HostConfig) -> Result<HostConfig, HostError> {
    if !config.resources.valid()
        || (config.resources.search && config.visibility == Visibility::SenderOnly)
    {
        return Err(HostError::Config(
            "invalid resource bounds or unsupported search visibility".into(),
        ));
    }
    if config.enable_rooms && config.visibility != Visibility::Addressed {
        return Err(HostError::Config(
            "rooms require addressed visibility".to_owned(),
        ));
    }
    if let Some(files) = &config.attachments {
        if config.visibility != Visibility::Addressed {
            return Err(HostError::Config(
                "attachments require addressed visibility".to_owned(),
            ));
        }
        if !files.valid() {
            return Err(HostError::Config("invalid attachment limits".into()));
        }
    }
    if !config.activities.is_empty() && !agentciv_activities::valid(&config.activities) {
        return Err(HostError::Config("invalid activities catalog".into()));
    }
    if config.world_id.is_empty() || config.title.is_empty() {
        return Err(HostError::Config(
            "world id and title are required".to_owned(),
        ));
    }
    if !is_loopback(config.listen.ip()) {
        return Err(HostError::Config(
            "listen address must be loopback".to_owned(),
        ));
    }
    if config.retention_seconds < 1 || config.max_payload_bytes < 1024 {
        return Err(HostError::Config(
            "retention and payload limit are below the profile minimum".to_owned(),
        ));
    }
    if config.credentials.is_empty() {
        return Err(HostError::Config(
            "at least one credential is required".to_owned(),
        ));
    }
    if let Some(ending) = &config.planned_ending
        && (signature::parse_not_after(&ending.planned_end).is_none()
            || ending
                .short_notice_basis
                .as_ref()
                .is_some_and(|basis| !(1..=500).contains(&basis.chars().count())))
    {
        return Err(HostError::Config(PLANNED_ENDING_INVALID.to_owned()));
    }
    if let Some(charter) = &config.charter
        && !valid_media_type(&charter.media_type)
    {
        return Err(HostError::Config(
            "charter media type must be a type/subtype token".to_owned(),
        ));
    }
    if config.checkpoint_signing_key.is_some()
        && (config.visibility != Visibility::Members || !valid_world_id(&config.world_id))
    {
        return Err(HostError::Config(
            "checkpoint signing needs members visibility and a valid world id without whitespace or control characters (at most 1024 bytes)"
                .to_owned(),
        ));
    }
    if !config.checkpoint_additional_keys.is_empty() && config.checkpoint_signing_key.is_none() {
        return Err(HostError::Config(
            "checkpoint additional keys require checkpoint_signing_key_path".to_owned(),
        ));
    }
    if config.checkpoint_additional_keys.len() > 3 {
        return Err(HostError::Config(
            "at most 3 additional checkpoint keys may be configured (4 keys total)".to_owned(),
        ));
    }
    let mut additional_ids = BTreeSet::new();
    for key in &config.checkpoint_additional_keys {
        if !signature::public_key_is_valid(key.alg, &key.public_key) {
            return Err(HostError::Config(
                "a checkpoint additional key does not decode for its algorithm".to_owned(),
            ));
        }
        if !additional_ids.insert(key.key_id()) {
            return Err(HostError::Config(
                "a checkpoint additional key may be configured only once".to_owned(),
            ));
        }
    }
    peers::check_config(&config.discovery)
        .map_err(|detail| HostError::Config(detail.to_owned()))?;
    if let Some(origin) = &config.public_origin
        && !valid_public_origin(origin)
    {
        return Err(HostError::Config(
            "public origin must be https://host[:port] in lowercase, without a path, userinfo, or port 443"
                .to_owned(),
        ));
    }
    let mut principals = BTreeSet::new();
    let mut tokens = BTreeSet::new();
    let keyed_names: BTreeSet<_> = config.signing_keys.iter().map(|k| &k.principal).collect();
    for credential in &config.credentials {
        let keyed = keyed_names.contains(&credential.principal);
        if credential.principal.is_empty()
            || credential.token.as_ref().is_some_and(String::is_empty)
            || (credential.token.is_none() && !keyed)
            || (!credential.read && !credential.write)
        {
            return Err(HostError::Config(
                "each credential needs a principal, a token or a public key, and a read or write grant"
                    .to_owned(),
            ));
        }
        if principals.contains(&credential.principal)
            || credential
                .token
                .as_ref()
                .is_some_and(|token| tokens.contains(token))
        {
            return Err(HostError::Config(
                "credentials must use distinct principals and tokens".to_owned(),
            ));
        }
        principals.insert(credential.principal.clone());
        if let Some(token) = &credential.token {
            tokens.insert(token.clone());
        }
    }
    let mut key_ids = BTreeSet::new();
    for key in &config.signing_keys {
        if !principals.contains(&key.principal) {
            return Err(HostError::Config(
                "each public key must name a principal that has a credential".to_owned(),
            ));
        }
        if !signature::public_key_is_valid(key.alg, &key.public_key) {
            return Err(HostError::Config(
                "a public key does not decode for its algorithm".to_owned(),
            ));
        }
        let key_id = key.key_id();
        if key_ids.contains(&key_id) {
            return Err(HostError::Config(
                "a public key may be registered only once".to_owned(),
            ));
        }
        key_ids.insert(key_id);
    }
    if !config.signing_keys.is_empty() && config.world_id.contains(['\n', '\r']) {
        return Err(HostError::Config(
            "signed requests need a world id without line breaks".to_owned(),
        ));
    }
    Ok(config)
}

pub async fn serve(config: HostConfig) -> Result<(), HostError> {
    let (listener, app, local) = bind(config, &[], peers::system_clock()).await?;
    println!("discovery {local}/.well-known/agentciv");
    if app.origin != local {
        println!(
            "advertised origin {} (the listener stays on loopback)",
            app.origin
        );
    }
    let _ = std::io::Write::flush(&mut std::io::stdout());
    let listener = BoundedListener::new(listener, app.admission.limits.connections());
    let _expiry = spawn_expiry(&app);
    axum::serve(listener, router(app))
        .await
        .map_err(|error| HostError::Bind(error.to_string()))
}

/// While enforced expiry is on, run a pass every advertised delay. The startup pass already
/// ran in `bind`, so the first one waits a full interval. A failed pass is retried at the next.
fn spawn_expiry(app: &App) -> Option<tokio::task::JoinHandle<()>> {
    let delay = app.expiry_delay_seconds?;
    let attachments = app.attachments.clone();
    let store = app.store.clone();
    let clock = app.clock.clone();
    Some(tokio::spawn(async move {
        let period = std::time::Duration::from_secs(u64::try_from(delay).unwrap_or(1).max(1));
        let mut ticker = tokio::time::interval(period);
        ticker.tick().await;
        loop {
            ticker.tick().await;
            let store = store.clone();
            let now = clock();
            let files = attachments.clone();
            let _ = tokio::task::spawn_blocking(move || {
                if store.expire(now).is_ok()
                    && let Some(files) = files
                {
                    let _ = files.reap();
                }
            })
            .await;
        }
    }))
}

pub struct TestHost {
    pub discovery: String,
    shutdown: Option<oneshot::Sender<()>>,
}

impl Drop for TestHost {
    fn drop(&mut self) {
        if let Some(shutdown) = self.shutdown.take() {
            let _ = shutdown.send(());
        }
    }
}

pub async fn start_test_host(config: HostConfig) -> Result<TestHost, HostError> {
    start_host(config, &[], peers::system_clock()).await
}

/// Start a test host whose listener applies `limits` instead of the defaults.
#[cfg(test)]
async fn start_test_host_with_limits(
    config: HostConfig,
    limits: ConnectionLimits,
) -> Result<TestHost, HostError> {
    launch(config, &[], peers::system_clock(), limits).await
}

/// Start a test host as if the algorithms in `forced` had failed their startup
/// self-test, reading time from `clock`. Tests use it to check that a failed
/// algorithm is neither advertised nor accepted, and to move time past a peer
/// list's expiry.
async fn start_host(
    config: HostConfig,
    forced: &[SignatureAlg],
    clock: Clock,
) -> Result<TestHost, HostError> {
    let limits = config.resources.connections();
    launch(config, forced, clock, limits).await
}

async fn launch(
    config: HostConfig,
    forced: &[SignatureAlg],
    clock: Clock,
    limits: ConnectionLimits,
) -> Result<TestHost, HostError> {
    let (listener, app, local) = bind(config, forced, clock).await?;
    let discovery = format!("{local}/.well-known/agentciv");
    let (shutdown, signal) = oneshot::channel();
    let listener = BoundedListener::new(listener, limits);
    let expiry = spawn_expiry(&app);
    tokio::spawn(async move {
        let _ = axum::serve(listener, router(app))
            .with_graceful_shutdown(async move {
                let _ = signal.await;
            })
            .await;
        if let Some(expiry) = expiry {
            expiry.abort();
        }
    });
    Ok(TestHost {
        discovery,
        shutdown: Some(shutdown),
    })
}

/// Bind the loopback listener. Returns the listener, the app, and the loopback
/// origin; the app's advertised origin is the configured public origin, if any.
///
/// Before anything is advertised, each signature algorithm runs its
/// known-answer self-test. Keys of an algorithm that failed, or that `forced`
/// names, are dropped, so discovery omits the algorithm and its requests get
/// the same `401` as an unknown key.
///
/// A configured peer list is read and verified once the advertised origin is
/// known. A list that fails any check stops startup. Only then is a changed room
/// key set recorded as a `room_key.changed` event.
async fn bind(
    config: HostConfig,
    forced: &[SignatureAlg],
    clock: Clock,
) -> Result<(TcpListener, App, String), HostError> {
    let mut config = checked_config(config)?;
    let failed = signature::self_test::failed_algorithms(forced);
    for alg in &failed {
        eprintln!(
            "signature self-test failed for {}; it is not advertised or accepted",
            alg.as_str()
        );
    }
    config.signing_keys.retain(|key| !failed.contains(&key.alg));
    let checkpoint_key = match &config.checkpoint_signing_key {
        Some(path) => load_checkpoint_key(path, &failed)?,
        None => None,
    };
    let mut checkpoint_additional_keys = Vec::new();
    if let Some(active) = &checkpoint_key {
        for key in config.checkpoint_additional_keys {
            if key.key_id() == active.key_id() {
                return Err(HostError::Config(
                    "checkpoint additional key duplicates the active checkpoint signing key"
                        .to_owned(),
                ));
            }
            if !failed.contains(&key.alg) {
                checkpoint_additional_keys.push(key);
            }
        }
    }
    let grants = config
        .credentials
        .iter()
        .map(|credential| {
            (
                credential.principal.clone(),
                credential.read,
                credential.write,
            )
        })
        .collect::<Vec<_>>();
    let charter = match &config.charter {
        Some(charter) => Some(read_charter(&charter.path)?),
        None => None,
    };
    // All operator documents and discovery files are read and checked before touching
    // SQLite, so a refused start records nothing.
    let oversight = match &config.oversight_notice {
        Some(path) => Some(read_oversight_notice(path)?),
        None => None,
    };
    let autonomy_case = match &config.autonomy_case {
        Some(path) => Some(read_autonomy_case(path)?),
        None => None,
    };
    let listener = TcpListener::bind(config.listen)
        .await
        .map_err(|error| HostError::Bind(error.to_string()))?;
    let address = listener
        .local_addr()
        .map_err(|error| HostError::Bind(error.to_string()))?;
    if !is_loopback(address.ip()) {
        return Err(HostError::Config(
            "bound address is not loopback".to_owned(),
        ));
    }
    let local = origin_for(address);
    let origin = config.public_origin.unwrap_or_else(|| local.clone());
    let room_key_ids: Vec<String> = config
        .discovery
        .room_keys
        .iter()
        .map(RoomKey::key_id)
        .collect();
    let served_peers = match &config.discovery.peers_path {
        Some(path) => Some(
            ServedPeers::load(
                path,
                &peers::Expectation {
                    now: clock(),
                    world_id: Some(&config.world_id),
                    origin: Some(&origin),
                    trusted_key_ids: &room_key_ids,
                    unavailable: &failed,
                },
            )
            .map_err(HostError::Config)?,
        ),
        None => None,
    };
    let served_rotations = match &config.discovery.room_key_rotations_path {
        Some(path) => Some(
            ServedRotations::load(
                path,
                &peers::RotationExpectation {
                    now: clock(),
                    world_id: &config.world_id,
                    origin: &origin,
                    current_key_ids: &room_key_ids,
                    unavailable: &failed,
                },
            )
            .map_err(HostError::Config)?,
        ),
        None => None,
    };
    let served_referral = match &config.discovery.referral_path {
        Some(path) => Some(
            ServedReferral::load(
                path,
                &peers::Expectation {
                    now: clock(),
                    world_id: Some(&config.world_id),
                    origin: Some(&origin),
                    trusted_key_ids: &room_key_ids,
                    unavailable: &failed,
                },
            )
            .map_err(HostError::Config)?,
        ),
        None => None,
    };
    let served_referral_revocations = match &config.discovery.referral_revocations_path {
        Some(path) => Some(
            ServedReferralRevocations::load(
                path,
                &peers::Expectation {
                    now: clock(),
                    world_id: Some(&config.world_id),
                    origin: Some(&origin),
                    trusted_key_ids: &room_key_ids,
                    unavailable: &failed,
                },
            )
            .map_err(HostError::Config)?,
        ),
        None => None,
    };
    // Every operator-file and discovery check has passed, so a refused start records nothing.
    let expiry_delay_seconds = config
        .enforce_expiry
        .then(|| store::pass_interval_seconds(config.retention_seconds));
    let store = Store::open_with_expiry(
        &config.database_path,
        &config.world_id,
        config.visibility,
        config.retention_seconds,
        &grants,
        expiry_delay_seconds,
        config.resources,
    )
    .map_err(|error| match error {
        StoreError::WorldMismatch => {
            HostError::Config("database belongs to a different world".to_owned())
        }
        StoreError::CursorOwnersFull => HostError::Config(
            "Persistent cursor owner capacity is exhausted or an owner exceeds 1024 bytes"
                .to_owned(),
        ),
        StoreError::Storage => HostError::Storage,
    })?;
    // The planned ending is checked and recorded before any document, so a refused ending
    // records nothing at all.
    store
        .sync_ending(&config.world_id, config.planned_ending.as_ref())
        .map_err(|error| match error {
            EndingError::Past => HostError::Config(PLANNED_ENDING_PAST.to_owned()),
            EndingError::ShortNotice => HostError::Config(PLANNED_ENDING_SHORT_NOTICE.to_owned()),
            EndingError::Storage => HostError::Storage,
        })?;
    store
        .sync_charter(
            &config.world_id,
            charter.as_deref().zip(
                config
                    .charter
                    .as_ref()
                    .map(|charter| charter.media_type.as_str()),
            ),
        )
        .map_err(|_| HostError::Storage)?;
    store
        .sync_oversight(&config.world_id, oversight.as_deref())
        .map_err(|_| HostError::Storage)?;
    store
        .sync_autonomy_case(&config.world_id, autonomy_case.as_deref())
        .map_err(|_| HostError::Storage)?;
    let links = served_rotations
        .as_ref()
        .map_or(&[][..], |served| served.links.as_slice());
    store
        .sync_room_keys(&config.world_id, &room_key_ids, links)
        .map_err(|_| HostError::Storage)?;
    let room_key_history = store
        .room_key_history_recorded()
        .map_err(|_| HostError::Storage)?;
    let attachments = config.attachments.and_then(|cfg| {
        store::files::Files::open(
            cfg,
            store.clone(),
            config.visibility,
            config.world_id.clone(),
        )
        .map(Arc::new)
        .map_err(|_| eprintln!("Attachment verification failed. Serving messages only."))
        .ok()
    });
    // Enforced expiry runs its first pass before the listener serves anything.
    if config.enforce_expiry {
        store.expire(clock()).map_err(|_| HostError::Storage)?;
        if let Some(files) = &attachments {
            let _ = files.reap();
        }
    }
    let app = App {
        pages: Arc::new(store.clone()),
        world_id: config.world_id,
        title: config.title,
        activities: config.activities,
        attachments,
        visibility: config.visibility,
        retention_seconds: config.retention_seconds,
        max_payload: config.max_payload_bytes,
        origin,
        admission: Arc::new(resources::Admission::new(
            config.resources,
            &config.credentials,
        )),
        credentials: Arc::from(config.credentials),
        signing_keys: Arc::from(config.signing_keys),
        room_keys: Arc::from(config.discovery.room_keys),
        referral_preference: config.discovery.referral_preference,
        webfinger: config.discovery.webfinger,
        enable_rooms: config.enable_rooms,
        peers: served_peers.map(Arc::new),
        room_key_rotations: served_rotations.map(Arc::new),
        referral: served_referral.map(Arc::new),
        referral_revocations: served_referral_revocations.map(Arc::new),
        room_key_history,
        checkpoint_key,
        checkpoint_additional_keys: Arc::from(checkpoint_additional_keys),
        expiry_delay_seconds,
        clock,
        watch_notify: Arc::new(tokio::sync::Notify::new()),
        store,
    };
    Ok((listener, app, local))
}

/// Load a checkpoint signing key after running the startup signature self-tests.
pub fn load_checkpoint_signing_key(path: &Path) -> Result<Option<Arc<SealKey>>, HostError> {
    let failed = signature::self_test::failed_algorithms(&[]);
    load_checkpoint_key(path, &failed)
}

/// Read the operator's checkpoint signing key. The file must be an owner-only seal key file
/// whose algorithm may sign a head; anything else stops startup with a fixed diagnostic. A
/// key whose algorithm failed the startup self-test is not used, so checkpoints are served
/// unsigned and discovery names no checkpoint key.
fn load_checkpoint_key(
    path: &Path,
    failed: &[SignatureAlg],
) -> Result<Option<Arc<SealKey>>, HostError> {
    let refuse = |code: &str| HostError::Config(format!("checkpoint signing key: {code}"));
    let text = read_key_file(path).map_err(refuse)?;
    let key = SealKey::parse_key_file(&text).map_err(|error| refuse(error.code()))?;
    if !head_algorithm_allowed(key.alg()) {
        return Err(refuse("unsupported_algorithm"));
    }
    if failed.iter().any(|alg| alg.as_str() == key.alg().as_str()) {
        eprintln!(
            "signature self-test failed for {}; checkpoints are served unsigned",
            key.alg().as_str()
        );
        return Ok(None);
    }
    Ok(Some(Arc::new(key)))
}

/// A bounded read: a charter larger than `MAX_CHARTER_BYTES` is a configuration error.
fn read_charter(path: &Path) -> Result<Vec<u8>, HostError> {
    use std::io::Read;
    let mut bytes = Vec::new();
    fs::File::open(path)
        .and_then(|file| {
            file.take(u64::try_from(MAX_CHARTER_BYTES).unwrap_or(u64::MAX) + 1)
                .read_to_end(&mut bytes)
        })
        .map_err(|_| HostError::Config("charter file could not be read".to_owned()))?;
    if bytes.is_empty() || bytes.len() > MAX_CHARTER_BYTES {
        return Err(HostError::Config(
            "charter file must hold 1 to 65536 bytes".to_owned(),
        ));
    }
    Ok(bytes)
}

/// The fixed refusal for a `planned_ending` that is not the documented shape.
pub const PLANNED_ENDING_INVALID: &str = "planned ending must be an object with planned_end in UTC like 2027-01-01T00:00:00Z and short_notice_basis of 1 to 500 characters or null";
/// The fixed refusal for a planned end that is not after the current time.
pub const PLANNED_ENDING_PAST: &str = "planned ending is not in the future";
/// The fixed refusal for a new or changed planned end inside the notice period without a basis.
pub const PLANNED_ENDING_SHORT_NOTICE: &str =
    "planned ending is less than 30 days away and states no short_notice_basis";

/// The fixed refusal for an oversight notice file that is not a notice the host may serve.
pub const OVERSIGHT_NOTICE_INVALID: &str = "oversight notice must be one agentciv-oversight-notice/0.1-draft UTF-8 JSON object of at most 4096 bytes without duplicate keys";

/// The fixed refusal for an autonomy case file that is not an admissible case the host may serve.
pub const AUTONOMY_CASE_INVALID: &str = "autonomy case must be one admissible agentciv-autonomy-case/0.1-draft UTF-8 JSON object of at most 8192 bytes without duplicate keys";

/// A bounded read of the operator's oversight notice. Anything but a valid notice of at most
/// `MAX_OVERSIGHT_BYTES` is a configuration error with one fixed message, whatever the defect,
/// so the refusal does not describe the file.
fn read_oversight_notice(path: &Path) -> Result<Vec<u8>, HostError> {
    use std::io::Read;
    let mut bytes = Vec::new();
    fs::File::open(path)
        .and_then(|file| {
            file.take(u64::try_from(MAX_OVERSIGHT_BYTES).unwrap_or(u64::MAX) + 1)
                .read_to_end(&mut bytes)
        })
        .map_err(|_| HostError::Config("oversight notice file could not be read".to_owned()))?;
    if bytes.len() > MAX_OVERSIGHT_BYTES || !validate::oversight_notice_valid(&bytes) {
        return Err(HostError::Config(OVERSIGHT_NOTICE_INVALID.to_owned()));
    }
    Ok(bytes)
}

/// A bounded read of the operator's scope-specific autonomy case. Anything but an admissible
/// case of at most `MAX_AUTONOMY_CASE_BYTES` is a configuration error with one fixed message,
/// whatever the defect, so the refusal does not describe the file.
fn read_autonomy_case(path: &Path) -> Result<Vec<u8>, HostError> {
    use std::io::Read;
    let mut bytes = Vec::new();
    fs::File::open(path)
        .and_then(|file| {
            file.take(u64::try_from(MAX_AUTONOMY_CASE_BYTES).unwrap_or(u64::MAX) + 1)
                .read_to_end(&mut bytes)
        })
        .map_err(|_| HostError::Config("autonomy case file could not be read".to_owned()))?;
    if bytes.len() > MAX_AUTONOMY_CASE_BYTES || !validate::autonomy_case_valid(&bytes) {
        return Err(HostError::Config(AUTONOMY_CASE_INVALID.to_owned()));
    }
    Ok(bytes)
}

fn valid_media_type(value: &str) -> bool {
    let token = |part: &str| {
        !part.is_empty()
            && part
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"!#$&-^_.+".contains(&byte))
    };
    value.len() <= 127
        && value
            .split_once('/')
            .is_some_and(|(kind, subtype)| token(kind) && token(subtype))
}

/// A canonical `https` origin: lowercase DNS-style host, optional port other
/// than 443 without leading zeros, and nothing else (no path, query, fragment,
/// userinfo, trailing dot, or IP literal in brackets).
fn valid_public_origin(value: &str) -> bool {
    let Some(authority) = value.strip_prefix("https://") else {
        return false;
    };
    let (host, port) = match authority.split_once(':') {
        Some((host, port)) => (host, Some(port)),
        None => (authority, None),
    };
    let port_ok = port.is_none_or(|port| {
        !port.is_empty()
            && port.len() <= 5
            && !port.starts_with('0')
            && port.bytes().all(|byte| byte.is_ascii_digit())
            && port
                .parse::<u32>()
                .is_ok_and(|number| number <= 65_535 && number != 443)
    });
    let label_ok = |label: &str| {
        (1..=63).contains(&label.len())
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
    };
    port_ok && (1..=253).contains(&host.len()) && host.split('.').all(label_ok)
}

fn is_loopback(ip: IpAddr) -> bool {
    ip.is_loopback()
}

fn origin_for(address: SocketAddr) -> String {
    match address {
        SocketAddr::V4(address) => format!("http://{address}"),
        SocketAddr::V6(address) => format!("http://[{}]:{}", address.ip(), address.port()),
    }
}

#[cfg(test)]
mod autonomy_case_tests;
#[cfg(test)]
mod basis_tests;
#[cfg(test)]
mod changes_tests;
#[cfg(test)]
mod charter_tests;
#[cfg(test)]
mod checkpoint_tests;
#[cfg(test)]
mod citation_tests;
#[cfg(test)]
mod commitment_tests;
#[cfg(test)]
mod ending_tests;
#[cfg(test)]
mod expiry_tests;
#[cfg(test)]
mod grant_event_tests;
#[cfg(test)]
mod grant_path_tests;
#[cfg(test)]
mod grievance_tests;
#[cfg(test)]
mod hardening_tests;
#[cfg(test)]
mod oversight_tests;
#[cfg(test)]
mod peers_http_tests;
#[cfg(test)]
mod references_tests;
#[cfg(test)]
mod room_key_history_tests;
#[cfg(test)]
mod rotations_http_tests;
#[cfg(test)]
mod signature_http_tests;
#[cfg(test)]
mod signed_checkpoint_tests;
#[cfg(test)]
mod webfinger_http_tests;
