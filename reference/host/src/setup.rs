//! Pure Rust setup, invite generation, and operational readiness checks
//! for `agentciv-host` (`init`, `invite`, and `check`).
//!
//! Works without a git checkout or Python wrapper while preserving private
//! permissions, loopback safety, explicit client profiles, and secret hygiene.

use std::collections::BTreeSet;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};

use agentciv_archive::checkpoint_head::valid_world_id;
use rusqlite::{Connection, OpenFlags, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::{
    AttachmentConfig, Visibility, load_checkpoint_signing_key, load_config, origin_for,
    read_autonomy_case, read_charter, read_oversight_notice, store,
};

const DEFAULT_TITLE: &str = "AgentCiv Commons";
const DEFAULT_LISTEN: &str = "127.0.0.1:8787";
const DEFAULT_RETENTION_SECONDS: i64 = 86_400;
const DEFAULT_MAX_PAYLOAD_BYTES: u64 = 65_536;
const DEFAULT_MAX_FILE_BYTES: u64 = 10 * 1024 * 1024;
const DEFAULT_MAX_ACCOUNT_BYTES: u64 = 100 * 1024 * 1024;
const DEFAULT_MAX_TOTAL_BYTES: u64 = 500 * 1024 * 1024;
const UNIX_MIN_FREE_BYTES: u64 = 100 * 1024 * 1024;

/// Arguments for initializing a local HTTP Commons room in pure Rust.
#[derive(Clone, Debug)]
pub struct InitArgs {
    pub state: PathBuf,
    pub world_id: String,
    pub title: String,
    pub members: Vec<String>,
    pub readers: Vec<String>,
    pub listen: SocketAddr,
    pub public_origin: Option<String>,
    pub visibility: Visibility,
    pub retention_seconds: i64,
    pub max_payload_bytes: u64,
    pub charter_path: Option<PathBuf>,
    pub oversight_notice_path: Option<PathBuf>,
    pub attachments_dir: Option<PathBuf>,
    pub json: bool,
}

impl Default for InitArgs {
    fn default() -> Self {
        Self {
            state: PathBuf::new(),
            world_id: String::new(),
            title: DEFAULT_TITLE.to_owned(),
            members: Vec::new(),
            readers: Vec::new(),
            listen: DEFAULT_LISTEN.parse().expect("valid default socket"),
            public_origin: None,
            visibility: Visibility::Addressed,
            retention_seconds: DEFAULT_RETENTION_SECONDS,
            max_payload_bytes: DEFAULT_MAX_PAYLOAD_BYTES,
            charter_path: None,
            oversight_notice_path: None,
            attachments_dir: None,
            json: false,
        }
    }
}

/// Arguments for minting one new participant credential and client profile.
#[derive(Clone, Debug)]
pub struct InviteArgs {
    pub state: PathBuf,
    pub member: String,
    pub read_only: bool,
    pub out: Option<PathBuf>,
    pub json: bool,
}

/// Summary of one initialized participant file (never contains bearer tokens).
#[derive(Clone, Debug, Serialize)]
pub struct ClientSummary {
    pub principal: String,
    pub read: bool,
    pub write: bool,
    pub client_file: String,
}

/// Output report for `agentciv-host init` (safe to serialize and print; never includes secrets).
#[derive(Clone, Debug, Serialize)]
pub struct InitReport {
    pub outcome: String,
    pub state: String,
    pub config_path: String,
    pub database_path: String,
    pub world_id: String,
    pub origin: String,
    pub visibility: String,
    pub attachments_state: String,
    pub clients: Vec<ClientSummary>,
}

/// Output report for `agentciv-host invite` (never includes bearer secrets).
#[derive(Clone, Debug, Serialize)]
pub struct InviteReport {
    pub outcome: String,
    pub state: String,
    pub config_path: String,
    pub world_id: String,
    pub origin: String,
    pub principal: String,
    pub read: bool,
    pub write: bool,
    pub client_file: String,
    pub restart_required: bool,
}

/// Distinct operational readiness outcome for optional attachments (`#675` deliverable 1).
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AttachmentsState {
    Unsupported,
    Disabled,
    Ready,
    Degraded,
    Refused,
}

impl AttachmentsState {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Unsupported => "unsupported",
            Self::Disabled => "disabled",
            Self::Ready => "ready",
            Self::Degraded => "degraded",
            Self::Refused => "refused",
        }
    }
}

/// Readiness report returned by `agentciv-host check` (never includes secrets).
#[derive(Clone, Debug, Serialize)]
pub struct CheckReport {
    pub ok: bool,
    pub config_path: String,
    pub world_id: Option<String>,
    pub visibility: Option<String>,
    pub listen: Option<String>,
    pub origin: Option<String>,
    pub chat_ready: bool,
    pub database_initialized: bool,
    pub attachments_state: AttachmentsState,
    pub issues: Vec<String>,
}

#[derive(Deserialize, Serialize)]
struct StoredCredential {
    principal: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    token: Option<String>,
    read: bool,
    write: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    public_keys: Vec<serde_json::Value>,
}

#[derive(Deserialize, Serialize)]
struct StoredConfig {
    world_id: String,
    title: String,
    database_path: PathBuf,
    listen: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    public_origin: Option<String>,
    visibility: String,
    retention_seconds: i64,
    max_payload_bytes: u64,
    credentials: Vec<StoredCredential>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    charter_path: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    charter_media_type: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    oversight_notice_path: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    autonomy_case_path: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    planned_ending: Option<serde_json::Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    peers_path: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    room_keys: Vec<serde_json::Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    room_key_rotations_path: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    referral_preference: Option<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    webfinger: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    referral_path: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    referral_revocations_path: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    checkpoint_signing_key_path: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    checkpoint_additional_keys: Vec<serde_json::Value>,
    #[serde(default, skip_serializing_if = "is_false")]
    enforce_expiry: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    activities: Vec<agentciv_activities::Activity>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    attachments: Option<AttachmentConfig>,
    #[serde(default)]
    resources: serde_json::Value,
}

fn is_false(value: &bool) -> bool {
    !*value
}

fn valid_principal(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 256
        && value.trim() == value
        && !value.chars().any(char::is_control)
}

fn generate_opaque_token() -> Result<String, String> {
    let conn =
        Connection::open_in_memory().map_err(|_| "failed to open SQLite CSPRNG".to_owned())?;
    conn.query_row("SELECT lower(hex(randomblob(32)))", [], |row| row.get(0))
        .map_err(|_| "failed to generate opaque credential token".to_owned())
}

pub(crate) fn absolutize(path: &Path) -> Result<PathBuf, String> {
    if path.is_absolute() {
        Ok(path.to_path_buf())
    } else {
        std::env::current_dir()
            .map(|cwd| cwd.join(path))
            .map_err(|_| "could not resolve current working directory".to_owned())
    }
}

pub(crate) fn ensure_private_dir(path: &Path) -> Result<(), String> {
    let mut missing = Vec::new();
    let mut probe = path;
    let ancestor = loop {
        match fs::symlink_metadata(probe) {
            Ok(meta) => {
                if missing.is_empty() {
                    if meta.file_type().is_symlink() {
                        return Err(format!("refusing symlink in path: {}", probe.display()));
                    }
                    if !meta.file_type().is_dir() {
                        return Err(format!("expected directory at path: {}", probe.display()));
                    }
                } else if !probe.is_dir() {
                    return Err(format!("expected directory at path: {}", probe.display()));
                }
                break probe.to_path_buf();
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                let name = probe
                    .file_name()
                    .ok_or_else(|| format!("invalid directory path: {}", path.display()))?;
                missing.push(name.to_os_string());
                probe = probe
                    .parent()
                    .ok_or_else(|| format!("invalid directory path: {}", path.display()))?;
            }
            Err(_) => {
                return Err(format!("could not inspect directory {}", probe.display()));
            }
        }
    };

    if !missing.is_empty() {
        let mut cur = fs::canonicalize(&ancestor)
            .map_err(|_| format!("could not resolve directory {}", ancestor.display()))?;
        if !cur.is_dir() {
            return Err(format!("expected directory at path: {}", cur.display()));
        }
        for name in missing.into_iter().rev() {
            cur.push(name);
            fs::create_dir(&cur)
                .map_err(|_| format!("could not create directory {}", cur.display()))?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = fs::set_permissions(&cur, fs::Permissions::from_mode(0o700));
            }
        }
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o700))
            .map_err(|_| format!("could not set private permissions on {}", path.display()))?;
    }
    Ok(())
}

pub(crate) fn write_private_new(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Ok(meta) = fs::symlink_metadata(path)
        && (meta.file_type().is_symlink()
            || meta.file_type().is_dir()
            || meta.file_type().is_file())
    {
        return Err(format!(
            "refusing to overwrite existing file {}",
            path.display()
        ));
    }
    let mut opts = OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut file = opts
        .open(path)
        .map_err(|_| format!("could not create file {}", path.display()))?;
    file.write_all(bytes)
        .map_err(|_| format!("could not write file {}", path.display()))?;
    file.sync_all()
        .map_err(|_| format!("could not flush file {}", path.display()))?;
    Ok(())
}

fn write_private_atomic_replace(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let parent = path
        .parent()
        .ok_or_else(|| "destination file has no parent directory".to_owned())?;
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| "invalid destination filename".to_owned())?;
    if let Ok(meta) = fs::symlink_metadata(path)
        && meta.file_type().is_symlink()
    {
        return Err(format!("refusing symlink file {}", path.display()));
    }
    let pid = std::process::id();
    let mut attempt = 0u64;
    let temp = loop {
        let candidate = parent.join(format!(".{name}.{pid}.{attempt}.tmp"));
        let mut opts = OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        match opts.open(&candidate) {
            Ok(mut file) => {
                if file.write_all(bytes).is_err() || file.sync_all().is_err() {
                    drop(file);
                    let _ = fs::remove_file(&candidate);
                    return Err(format!(
                        "could not write temporary file {}",
                        candidate.display()
                    ));
                }
                break candidate;
            }
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {
                attempt = attempt.saturating_add(1);
                if attempt > 1_000 {
                    return Err("could not allocate temporary config file".to_owned());
                }
            }
            Err(_) => {
                return Err(format!(
                    "could not write temporary file {}",
                    candidate.display()
                ));
            }
        }
    };
    if fs::rename(&temp, path).is_err() {
        let _ = fs::remove_file(&temp);
        return Err(format!("could not replace {}", path.display()));
    }
    Ok(())
}

fn format_client_profile(
    origin: &str,
    world: &str,
    principal: &str,
    token: &str,
    members: &[String],
) -> Vec<u8> {
    let mut out = serde_json::to_vec_pretty(&json!({
        "origin": origin,
        "world": world,
        "principal": principal,
        "token": token,
        "members": members,
    }))
    .expect("client profile JSON serializes");
    out.push(b'\n');
    out
}

/// Initialize a new local host configuration and standalone private client profile files.
pub fn init(args: &InitArgs) -> Result<InitReport, String> {
    if args.state.as_os_str().is_empty() {
        return Err("--state DIR is required".to_owned());
    }
    if !valid_world_id(&args.world_id) {
        return Err(
            "invalid --world ID (must be 1..=1024 bytes without whitespace or control chars)"
                .to_owned(),
        );
    }
    if args.title.trim().is_empty()
        || args.title.chars().any(char::is_control)
        || args.title.len() > 200
    {
        return Err("invalid --title (must be 1..=200 bytes without control chars)".to_owned());
    }
    if !args.listen.ip().is_loopback() || args.listen.port() == 0 {
        return Err(
            "--listen must use a loopback IP (127.0.0.1 or ::1) and a non-zero port (use --public-origin behind an HTTPS reverse proxy)".to_owned(),
        );
    }
    if args.retention_seconds < 1 || args.retention_seconds > 31_536_000 {
        return Err("--retention-seconds must be between 1 and 31536000".to_owned());
    }
    if args.max_payload_bytes < 1024 || args.max_payload_bytes > 8 * 1024 * 1024 {
        return Err("--max-payload-bytes must be between 1024 and 8388608".to_owned());
    }
    if args.members.is_empty() && args.readers.is_empty() {
        return Err(
            "at least one --member PRINCIPAL (or --reader PRINCIPAL) is required".to_owned(),
        );
    }

    let mut seen_principals = BTreeSet::new();
    let mut specs: Vec<(String, bool, bool)> = Vec::new();
    for member in &args.members {
        if !valid_principal(member) {
            return Err(format!("invalid member principal: {member:?}"));
        }
        if !seen_principals.insert(member.clone()) {
            return Err(format!("duplicate principal: {member}"));
        }
        specs.push((member.clone(), true, true));
    }
    for reader in &args.readers {
        if !valid_principal(reader) {
            return Err(format!("invalid reader principal: {reader:?}"));
        }
        if !seen_principals.insert(reader.clone()) {
            return Err(format!("duplicate principal: {reader}"));
        }
        specs.push((reader.clone(), true, false));
    }

    let state_dir = absolutize(&args.state)?;
    let config_path = state_dir.join("config.json");
    let legacy_config_path = state_dir.join("host.json");
    if config_path.exists() || legacy_config_path.exists() {
        return Err(format!(
            "state directory {} already contains a host configuration; use invite to add a member or choose a fresh --state directory",
            state_dir.display()
        ));
    }

    let attachments = match &args.attachments_dir {
        Some(dir) => {
            if args.visibility != Visibility::Addressed {
                return Err(
                    "attachments require --visibility addressed (sender_only and members do not support attachments)".to_owned(),
                );
            }
            let abs_dir = absolutize(dir)?;
            ensure_private_dir(&abs_dir)?;
            Some(AttachmentConfig {
                directory: abs_dir,
                max_file_bytes: DEFAULT_MAX_FILE_BYTES,
                max_account_bytes: DEFAULT_MAX_ACCOUNT_BYTES,
                max_total_bytes: DEFAULT_MAX_TOTAL_BYTES,
                min_free_bytes: if cfg!(unix) { UNIX_MIN_FREE_BYTES } else { 0 },
            })
        }
        None => None,
    };

    ensure_private_dir(&state_dir)?;
    let clients_dir = state_dir.join("clients");
    ensure_private_dir(&clients_dir)?;
    let database_path = state_dir.join("world.sqlite");

    let mut stored_creds = Vec::with_capacity(specs.len());
    for (principal, read, write) in &specs {
        stored_creds.push(StoredCredential {
            principal: principal.clone(),
            token: Some(generate_opaque_token()?),
            read: *read,
            write: *write,
            public_keys: Vec::new(),
        });
    }

    let charter_path = args
        .charter_path
        .as_ref()
        .map(|p| absolutize(p))
        .transpose()?;
    let oversight_notice_path = args
        .oversight_notice_path
        .as_ref()
        .map(|p| absolutize(p))
        .transpose()?;

    let config_doc = StoredConfig {
        world_id: args.world_id.clone(),
        title: args.title.clone(),
        database_path: database_path.clone(),
        listen: args.listen.to_string(),
        public_origin: args.public_origin.clone(),
        visibility: args.visibility.as_str().to_owned(),
        retention_seconds: args.retention_seconds,
        max_payload_bytes: args.max_payload_bytes,
        credentials: stored_creds,
        charter_path,
        charter_media_type: args
            .charter_path
            .as_ref()
            .map(|_| "text/markdown".to_owned()),
        oversight_notice_path,
        autonomy_case_path: None,
        planned_ending: None,
        peers_path: None,
        room_keys: Vec::new(),
        room_key_rotations_path: None,
        referral_preference: None,
        webfinger: false,
        referral_path: None,
        referral_revocations_path: None,
        checkpoint_signing_key_path: None,
        checkpoint_additional_keys: Vec::new(),
        enforce_expiry: false,
        activities: Vec::new(),
        attachments: attachments.clone(),
        resources: serde_json::Value::Object(Default::default()),
    };

    let mut config_bytes = serde_json::to_vec_pretty(&config_doc)
        .map_err(|_| "failed to serialize config".to_owned())?;
    config_bytes.push(b'\n');
    write_private_new(&config_path, &config_bytes)?;

    if let Err(err) = load_config(&config_path) {
        let _ = fs::remove_file(&config_path);
        return Err(err.to_string());
    }

    let origin = args
        .public_origin
        .clone()
        .unwrap_or_else(|| origin_for(args.listen));
    let roster: Vec<String> = config_doc
        .credentials
        .iter()
        .map(|c| c.principal.clone())
        .collect();
    let mut clients = Vec::with_capacity(config_doc.credentials.len());
    for (idx, cred) in config_doc.credentials.iter().enumerate() {
        let file_name = format!("client-{:02}.json", idx + 1);
        let client_path = clients_dir.join(file_name);
        let token = cred.token.as_deref().unwrap_or_default();
        let bytes = format_client_profile(&origin, &args.world_id, &cred.principal, token, &roster);
        write_private_new(&client_path, &bytes)?;
        clients.push(ClientSummary {
            principal: cred.principal.clone(),
            read: cred.read,
            write: cred.write,
            client_file: client_path.display().to_string(),
        });
    }

    Ok(InitReport {
        outcome: "initialized".to_owned(),
        state: state_dir.display().to_string(),
        config_path: config_path.display().to_string(),
        database_path: database_path.display().to_string(),
        world_id: args.world_id.clone(),
        origin,
        visibility: args.visibility.as_str().to_owned(),
        attachments_state: if attachments.is_some() {
            "ready".to_owned()
        } else {
            "disabled".to_owned()
        },
        clients,
    })
}

fn find_state_config(state_dir: &Path) -> Result<PathBuf, String> {
    let config = state_dir.join("config.json");
    if config.is_file() {
        return Ok(config);
    }
    let legacy = state_dir.join("host.json");
    if legacy.is_file() {
        return Ok(legacy);
    }
    Err(format!(
        "no config.json or host.json found in state directory {}",
        state_dir.display()
    ))
}

/// Add a single participant grant to an existing room config and emit one private client profile.
pub fn invite(args: &InviteArgs) -> Result<InviteReport, String> {
    if args.state.as_os_str().is_empty() {
        return Err("--state DIR is required".to_owned());
    }
    if !valid_principal(&args.member) {
        return Err(format!("invalid --member principal: {:?}", args.member));
    }
    let state_dir = absolutize(&args.state)?;
    let config_path = find_state_config(&state_dir)?;
    if config_path.is_symlink() {
        return Err(format!("refusing symlink file {}", config_path.display()));
    }
    let raw = fs::read_to_string(&config_path)
        .map_err(|_| format!("could not read {}", config_path.display()))?;
    let current = crate::parse_config(&raw).map_err(|err| err.to_string())?;
    if current
        .credentials
        .iter()
        .any(|cred| cred.principal == args.member)
    {
        return Err(format!(
            "principal {} already has a credential in {}",
            args.member,
            config_path.display()
        ));
    }

    let token = generate_opaque_token()?;
    let read = true;
    let write = !args.read_only;
    // StoredConfig describes the initializer. A running room may have other
    // operator settings, so append to the original document instead.
    let mut document: serde_json::Value = serde_json::from_str(&raw)
        .map_err(|_| "configuration file is not valid JSON".to_owned())?;
    let grants = document["credentials"]
        .as_array_mut()
        .ok_or_else(|| "expected a list of credentials".to_owned())?;
    grants.push(json!({
        "principal": args.member,
        "token": token,
        "read": read,
        "write": write,
    }));
    let mut updated = serde_json::to_string_pretty(&document)
        .map_err(|_| "failed to serialize config".to_owned())?;
    updated.push('\n');
    let loaded = crate::parse_config(&updated).map_err(|err| err.to_string())?;

    let clients_dir = state_dir.join("clients");
    ensure_private_dir(&clients_dir)?;
    let client_path = match &args.out {
        Some(custom) => absolutize(custom)?,
        None => {
            let mut n = loaded.credentials.len();
            loop {
                let candidate = clients_dir.join(format!("client-{n:02}.json"));
                if !candidate.exists() {
                    break candidate;
                }
                n = n.saturating_add(1);
                if n > 10_000 {
                    return Err("could not allocate a fresh client file path".to_owned());
                }
            }
        }
    };

    // A client profile named config.json in a legacy state directory
    // would take precedence over host.json on the next invocation.
    if client_path
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| {
            name.trim_end_matches([' ', '.'])
                .eq_ignore_ascii_case("config.json")
        })
    {
        let parent = client_path.parent().ok_or("missing output directory")?;
        if parent
            .canonicalize()
            .map_err(|_| "could not resolve output directory")?
            == state_dir
                .canonicalize()
                .map_err(|_| "could not resolve state directory")?
        {
            return Err(
                "config.json in the room state directory is reserved for host configuration"
                    .to_owned(),
            );
        }
    }

    let origin = loaded
        .public_origin
        .clone()
        .unwrap_or_else(|| origin_for(loaded.listen));
    let roster: Vec<String> = loaded
        .credentials
        .iter()
        .map(|cred| cred.principal.clone())
        .collect();
    let client_bytes =
        format_client_profile(&origin, &loaded.world_id, &args.member, &token, &roster);
    write_private_new(&client_path, &client_bytes)?;

    // Commit the grant only after the private profile is durable. Do not
    // unlink a user-selected path on a late error. It may have been replaced.
    write_private_atomic_replace(&config_path, updated.as_bytes()).map_err(|err| {
        format!(
            "{err}. Grant not installed. Do not distribute the unused profile at {}",
            client_path.display()
        )
    })?;

    Ok(InviteReport {
        outcome: "invited".to_owned(),
        state: state_dir.display().to_string(),
        config_path: config_path.display().to_string(),
        world_id: loaded.world_id,
        origin,
        principal: args.member.clone(),
        read,
        write,
        client_file: client_path.display().to_string(),
        restart_required: true,
    })
}

fn check_database_read_only(db_path: &Path, world_id: &str) -> Result<bool, String> {
    if !db_path.exists() {
        let Some(parent) = db_path.parent() else {
            return Err("database_path has no parent directory".to_owned());
        };
        let meta = fs::symlink_metadata(parent).map_err(|_| {
            format!(
                "database parent directory {} does not exist",
                parent.display()
            )
        })?;
        if meta.file_type().is_symlink() || !meta.file_type().is_dir() {
            return Err("database parent path must be a non-symlink directory".to_owned());
        }
        if meta.permissions().readonly() {
            return Err("database parent directory is read-only".to_owned());
        }
        return Ok(false);
    }
    let meta = fs::symlink_metadata(db_path)
        .map_err(|_| "database path could not be inspected".to_owned())?;
    if meta.file_type().is_symlink() || !meta.file_type().is_file() {
        return Err("database_path must be a regular non-symlink file".to_owned());
    }
    let conn = Connection::open_with_flags(db_path, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(|_| "database could not be opened read-only".to_owned())?;
    let has_meta: i64 = conn
        .query_row(
            "SELECT count(*) FROM sqlite_master WHERE type='table' AND name='meta'",
            [],
            |row| row.get(0),
        )
        .map_err(|_| "database schema could not be inspected".to_owned())?;
    if has_meta > 0 {
        let stored_world: Option<String> = conn
            .query_row("SELECT value FROM meta WHERE key='world_id'", [], |row| {
                row.get(0)
            })
            .optional()
            .map_err(|_| "could not query meta table".to_owned())?;
        if let Some(stored) = stored_world
            && stored != world_id
        {
            return Err(format!(
                "database belongs to world {stored}, expected {world_id}"
            ));
        }
    }
    Ok(true)
}

/// Inspect host configuration, message storage, and optional attachments readiness
/// without modifying databases, writing files, or printing credentials.
pub fn check(config_path: &Path) -> CheckReport {
    let display_path = config_path.display().to_string();
    let raw_value: Option<serde_json::Value> = fs::read_to_string(config_path)
        .ok()
        .and_then(|txt| serde_json::from_str(&txt).ok());

    let loaded = match load_config(config_path) {
        Ok(cfg) => cfg,
        Err(err) => {
            let unsupported = raw_value.as_ref().is_some_and(|v| {
                let att = v.get("attachments").filter(|a| !a.is_null());
                let vis = v.get("visibility").and_then(|x| x.as_str());
                let min_free = att
                    .and_then(|a| a.get("min_free_bytes"))
                    .and_then(|n| n.as_u64());
                att.is_some()
                    && (vis != Some("addressed")
                        || (!cfg!(unix) && min_free.is_some_and(|n| n != 0)))
            });
            return CheckReport {
                ok: false,
                config_path: display_path,
                world_id: raw_value
                    .as_ref()
                    .and_then(|v| v.get("world_id").and_then(|x| x.as_str()))
                    .map(str::to_owned),
                visibility: raw_value
                    .as_ref()
                    .and_then(|v| v.get("visibility").and_then(|x| x.as_str()))
                    .map(str::to_owned),
                listen: None,
                origin: None,
                chat_ready: false,
                database_initialized: false,
                attachments_state: if unsupported {
                    AttachmentsState::Unsupported
                } else {
                    AttachmentsState::Refused
                },
                issues: vec![err.to_string()],
            };
        }
    };

    let mut issues = Vec::new();
    let mut chat_ready = true;
    let mut database_initialized = false;

    if let Some(charter) = &loaded.charter
        && let Err(err) = read_charter(&charter.path)
    {
        chat_ready = false;
        issues.push(err.to_string());
    }
    if let Some(oversight) = &loaded.oversight_notice
        && let Err(err) = read_oversight_notice(oversight)
    {
        chat_ready = false;
        issues.push(err.to_string());
    }
    if let Some(case_path) = &loaded.autonomy_case
        && let Err(err) = read_autonomy_case(case_path)
    {
        chat_ready = false;
        issues.push(err.to_string());
    }
    if let Some(key_path) = &loaded.checkpoint_signing_key
        && let Err(err) = load_checkpoint_signing_key(key_path)
    {
        chat_ready = false;
        issues.push(err.to_string());
    }

    match check_database_read_only(&loaded.database_path, &loaded.world_id) {
        Ok(initialized) => {
            database_initialized = initialized;
        }
        Err(err) => {
            chat_ready = false;
            issues.push(err);
        }
    }

    let attachments_state = match &loaded.attachments {
        None => AttachmentsState::Disabled,
        Some(att) => {
            if loaded.visibility != Visibility::Addressed
                || (!cfg!(unix) && att.min_free_bytes != 0)
            {
                issues.push(
                    "attachments require addressed visibility and supported free-space checks"
                        .to_owned(),
                );
                AttachmentsState::Unsupported
            } else {
                match store::files::verify_read_only(att, &loaded.database_path, &loaded.world_id) {
                    Ok(()) => AttachmentsState::Ready,
                    Err(err) => {
                        issues.push(err);
                        if chat_ready {
                            AttachmentsState::Degraded
                        } else {
                            AttachmentsState::Refused
                        }
                    }
                }
            }
        }
    };

    let origin = loaded
        .public_origin
        .clone()
        .unwrap_or_else(|| origin_for(loaded.listen));
    let ok = chat_ready
        && matches!(
            attachments_state,
            AttachmentsState::Disabled | AttachmentsState::Ready
        );

    CheckReport {
        ok,
        config_path: display_path,
        world_id: Some(loaded.world_id),
        visibility: Some(loaded.visibility.as_str().to_owned()),
        listen: Some(loaded.listen.to_string()),
        origin: Some(origin),
        chat_ready,
        database_initialized,
        attachments_state,
        issues,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_init_args(root: &Path) -> InitArgs {
        InitArgs {
            state: root.join("room"),
            world_id: "civ:native-test".to_owned(),
            members: vec!["agent:alice".to_owned()],
            readers: vec!["agent:bob".to_owned()],
            ..Default::default()
        }
    }

    #[test]
    fn init_and_invite_produce_valid_host_and_client_configs_without_leaking_tokens() {
        let temp = tempfile::tempdir().unwrap();
        let args = test_init_args(temp.path());
        let report = init(&args).unwrap();
        assert_eq!(report.outcome, "initialized");
        assert_eq!(report.attachments_state, "disabled");
        assert_eq!(report.clients.len(), 2);

        let serialized_report = serde_json::to_string(&report).unwrap();
        let raw_cfg = fs::read_to_string(&report.config_path).unwrap();
        assert!(raw_cfg.contains("token"));
        assert!(!serialized_report.contains("\"token\""));

        let cfg = load_config(Path::new(&report.config_path)).unwrap();
        assert_eq!(cfg.credentials.len(), 2);
        let tok0 = cfg.credentials[0].token.as_ref().unwrap();
        assert!(!serialized_report.contains(tok0));

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&report.config_path)
                .unwrap()
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(mode, 0o600);
            let client_mode = fs::metadata(&report.clients[0].client_file)
                .unwrap()
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(client_mode, 0o600);
        }

        let client_one: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(&report.clients[0].client_file).unwrap())
                .unwrap();
        assert_eq!(client_one["origin"], "http://127.0.0.1:8787");
        assert_eq!(client_one["world"], "civ:native-test");
        assert_eq!(client_one["principal"], "agent:alice");
        assert_eq!(client_one["token"], tok0.as_str());

        let inv = invite(&InviteArgs {
            state: args.state.clone(),
            member: "agent:carol".to_owned(),
            read_only: true,
            out: None,
            json: false,
        })
        .unwrap();
        assert_eq!(inv.principal, "agent:carol");
        assert!(!inv.write);
        assert!(inv.restart_required);

        let updated_cfg = load_config(Path::new(&report.config_path)).unwrap();
        assert_eq!(updated_cfg.credentials.len(), 3);
        let tok_carol = updated_cfg.credentials[2].token.as_ref().unwrap();
        let inv_json = serde_json::to_string(&inv).unwrap();
        assert!(!inv_json.contains(tok_carol));

        let check_report = check(Path::new(&report.config_path));
        assert!(check_report.ok);
        assert!(check_report.chat_ready);
        assert!(!check_report.database_initialized);
        assert_eq!(check_report.attachments_state, AttachmentsState::Disabled);
    }

    #[test]
    fn init_and_check_handle_attachments_supported_ready_degraded_and_unsupported() {
        let temp = tempfile::tempdir().unwrap();
        let mut args = test_init_args(temp.path());
        let att_dir = temp.path().join("objects");
        args.attachments_dir = Some(att_dir.clone());
        let report = init(&args).unwrap();
        assert_eq!(report.attachments_state, "ready");

        let ready = check(Path::new(&report.config_path));
        assert!(ready.ok, "{:?}", ready.issues);
        assert!(ready.chat_ready);
        assert_eq!(ready.attachments_state, AttachmentsState::Ready);

        // Missing attachment directory degrades attachment readiness while preserving ordinary chat.
        fs::remove_dir_all(&att_dir).unwrap();
        let degraded = check(Path::new(&report.config_path));
        assert!(!degraded.ok);
        assert!(degraded.chat_ready);
        assert_eq!(degraded.attachments_state, AttachmentsState::Degraded);

        // Attachments configured with members visibility reports unsupported.
        let bad_vis_path = temp.path().join("members-att.json");
        let mut raw: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(&report.config_path).unwrap()).unwrap();
        raw["visibility"] = serde_json::json!("members");
        fs::write(&bad_vis_path, serde_json::to_vec_pretty(&raw).unwrap()).unwrap();
        let unsupported = check(&bad_vis_path);
        assert!(!unsupported.ok);
        assert!(!unsupported.chat_ready);
        assert_eq!(unsupported.attachments_state, AttachmentsState::Unsupported);
    }

    #[test]
    fn invite_cannot_shadow_legacy_host_config() {
        let temp = tempfile::tempdir().unwrap();
        let args = test_init_args(temp.path());
        let report = init(&args).unwrap();
        let legacy = args.state.join("host.json");
        fs::rename(&report.config_path, &legacy).unwrap();
        let before = fs::read(&legacy).unwrap();
        let mut request = InviteArgs {
            out: Some(args.state.join("clients").join("..").join("config.json")),
            state: args.state,
            member: "agent:guest".to_owned(),
            read_only: true,
            json: true,
        };
        assert!(invite(&request).is_err());
        assert!(!Path::new(&report.config_path).exists());
        assert!(fs::read(&legacy).unwrap() == before);
        request.out = None;
        invite(&request).unwrap();
        assert_eq!(load_config(&legacy).unwrap().credentials.len(), 3);
    }

    #[test]
    fn invite_failure_preserves_the_grants_and_retry_keeps_room_settings() {
        let temp = tempfile::tempdir().unwrap();
        let args = test_init_args(temp.path());
        let report = init(&args).unwrap();
        let path = Path::new(&report.config_path);
        let mut original: serde_json::Value =
            serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
        original["enable_rooms"] = json!(true);
        let before = serde_json::to_vec_pretty(&original).unwrap();
        fs::write(path, &before).unwrap();
        load_config(path).unwrap();
        let taken = temp.path().join("kept.json");
        fs::write(&taken, "keep this").unwrap();
        let mut request = InviteArgs {
            state: args.state,
            member: "agent:guest".to_owned(),
            read_only: true,
            out: None,
            json: true,
        };
        for blocked in [
            &taken,
            &temp.path().join("missing").join("guest.json"),
            path,
        ] {
            request.out = Some(blocked.to_path_buf());
            assert!(invite(&request).is_err());
            assert!(
                fs::read(path).unwrap() == before,
                "failed invite changed configuration"
            );
            assert_eq!(fs::read_to_string(&taken).unwrap(), "keep this");
        }
        request.out = Some(temp.path().join("guest.json"));
        let invited = invite(&request).unwrap();
        assert!(invited.read && !invited.write);
        let loaded = load_config(path).unwrap();
        assert!(loaded.enable_rooms);
        assert_eq!(loaded.credentials.len(), 3);
        let mut after: serde_json::Value =
            serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
        after["credentials"].as_array_mut().unwrap().pop();
        assert!(after == original, "invite changed unrelated settings");
    }

    #[test]
    fn init_and_invite_reject_unsafe_inputs_duplicates_and_overwrite() {
        let temp = tempfile::tempdir().unwrap();
        let mut non_loopback = test_init_args(temp.path());
        non_loopback.listen = "0.0.0.0:8787".parse().unwrap();
        assert!(init(&non_loopback).is_err());

        let mut dup_member = test_init_args(temp.path());
        dup_member.readers = vec!["agent:alice".to_owned()];
        assert!(init(&dup_member).is_err());

        let mut bad_att_vis = test_init_args(temp.path());
        bad_att_vis.visibility = Visibility::Members;
        bad_att_vis.attachments_dir = Some(temp.path().join("obj"));
        assert!(init(&bad_att_vis).is_err());

        let valid = test_init_args(temp.path());
        init(&valid).unwrap();
        // Refuses re-initializing an existing state directory.
        assert!(init(&valid).is_err());
        // Refuses inviting duplicate principal.
        assert!(
            invite(&InviteArgs {
                state: valid.state.clone(),
                member: "agent:alice".to_owned(),
                read_only: false,
                out: None,
                json: false,
            })
            .is_err()
        );
    }

    #[cfg(unix)]
    #[test]
    fn ensure_private_dir_allows_symlinked_os_ancestor_but_refuses_symlink_leaf() {
        use std::os::unix::fs::{PermissionsExt, symlink};

        let temp = tempfile::tempdir().unwrap();
        let real_parent = temp.path().join("real-var");
        fs::create_dir(&real_parent).unwrap();
        let link_parent = temp.path().join("var-link");
        symlink(&real_parent, &link_parent).unwrap();

        let nested = link_parent.join("rooms").join("private");
        ensure_private_dir(&nested).unwrap();
        let meta = fs::symlink_metadata(&nested).unwrap();
        assert!(meta.file_type().is_dir() && !meta.file_type().is_symlink());
        assert_eq!(meta.permissions().mode() & 0o777, 0o700);

        let direct_link = temp.path().join("leaf-link");
        symlink(&real_parent, &direct_link).unwrap();
        assert!(ensure_private_dir(&direct_link).is_err());
    }
}
