//! Loopback-only fetcher and cryptographic verifier for one signed peer referral
//! (`agentciv-reader fetch-referral CONFIG`).
//!
//! Fetches a signed referral (and optional signed revocation list) from a literal loopback HTTP
//! origin only (no DNS resolution, no redirects, no proxies), verifies it with the archive crate's
//! single shared verifier against caller-pinned key ids, optionally records acceptance in an
//! atomically written local seen ledger, and NEVER contacts the referred room's `endpoint_url`.

use crate::peers::loopback_origin;
use crate::{Error, Result};
use agentciv_archive::referral::{
    MAX_AUDIENCES, MAX_REFERRAL_BYTES, MAX_SEEN_LEDGER_BYTES, MAX_TRUSTED_KEY_IDS, ReferralError,
    ReferralOptions, record_seen, verify_referral_with_default_verifier,
};
use agentciv_archive::referral_revocation::MAX_REVOCATION_BYTES;
use agentciv_archive::timestamp::parse_utc_seconds;
use reqwest::Url;
use reqwest::blocking::Client;
use serde::Deserialize;
use serde_json::{Value, json};
use std::fs::{self, File, OpenOptions};
use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub const MAX_FETCH_REFERRAL_CONFIG_BYTES: usize = 16 * 1024;
const DEFAULT_TIMEOUT_SECONDS: u64 = 10;
const MAX_TIMEOUT_SECONDS: u64 = 60;

/// Trusted operator configuration for `fetch-referral`.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FetchReferralConfig {
    /// Loopback HTTP URL serving one signed referral document.
    pub referral_url: String,
    /// Caller-pinned referrer key ids (1..=16, 64 lowercase hex). Required.
    pub trusted_key_ids: Vec<String>,
    /// Names the caller answers to (0..=8 printable ASCII tokens).
    #[serde(default)]
    pub audiences: Vec<String>,
    /// Refuse referrals without an explicit audience.
    #[serde(default)]
    pub require_audience: bool,
    /// Optional loopback HTTP URL serving a signed revocation list.
    #[serde(default)]
    pub revocations_url: Option<String>,
    /// Optional local file path holding a signed revocation list.
    #[serde(default)]
    pub revocations_file: Option<PathBuf>,
    /// Optional local file path for the caller's seen ledger, read if present and updated
    /// atomically only after verified acceptance.
    #[serde(default)]
    pub seen_ledger_path: Option<PathBuf>,
    /// Optional evaluation timestamp (`YYYY-MM-DDTHH:MM:SSZ`, default system clock).
    #[serde(default)]
    pub evaluate_at: Option<String>,
    /// Optional whole-request timeout in seconds (1..=60, default 10).
    #[serde(default)]
    pub timeout_seconds: Option<u64>,
}

fn is_key_id(text: &str) -> bool {
    text.len() == 64
        && text
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

fn is_audience(text: &str) -> bool {
    (1..=128).contains(&text.len()) && text.bytes().all(|byte| byte.is_ascii_graphic())
}

/// Validate a literal loopback HTTP URL and return its canonical origin string.
/// Refuses non-loopback hosts, hostnames (`localhost` included; literal IP only), userinfo,
/// queries, fragments, backslashes, and control characters.
fn validate_loopback_url(raw: &str) -> Result<String> {
    if raw.len() > 2048
        || raw.contains(['\\', '?', '#'])
        || raw.chars().any(|c| c.is_control() || c.is_whitespace())
    {
        return Err(Error::InvalidOrigin);
    }
    let Some(after_scheme) = raw.strip_prefix("http://") else {
        return Err(Error::InvalidOrigin);
    };
    let authority = after_scheme.split('/').next().unwrap_or_default();
    if authority.contains('@') {
        return Err(Error::InvalidOrigin);
    }
    let parsed = Url::parse(raw).map_err(|_| Error::InvalidOrigin)?;
    if parsed.scheme() != "http"
        || !parsed.username().is_empty()
        || parsed.password().is_some()
        || parsed.query().is_some()
        || parsed.fragment().is_some()
        || parsed.path().is_empty()
    {
        return Err(Error::InvalidOrigin);
    }
    let host = parsed.host_str().ok_or(Error::InvalidOrigin)?;
    let origin = match parsed.port() {
        Some(port) => format!("http://{host}:{port}"),
        None => format!("http://{host}"),
    };
    if !loopback_origin(&origin) || !raw.starts_with(&format!("{origin}/")) {
        return Err(Error::InvalidOrigin);
    }
    Ok(origin)
}

fn fetch_loopback_text(client: &Client, url: &str, max_bytes: usize) -> Result<String> {
    let response = client.get(url).send().map_err(|_| Error::Transport)?;
    if response.status().as_u16() != 200 {
        return Err(Error::Http);
    }
    let mut bytes = Vec::new();
    response
        .take((max_bytes + 1) as u64)
        .read_to_end(&mut bytes)
        .map_err(|_| Error::Transport)?;
    if bytes.len() > max_bytes {
        return Err(Error::ResponseLimit);
    }
    String::from_utf8(bytes).map_err(|_| Error::InvalidUtf8)
}

fn read_bounded_file(path: &Path, max_bytes: usize) -> Result<String> {
    let meta = fs::symlink_metadata(path).map_err(|_| Error::InputUnavailable)?;
    if meta.file_type().is_symlink() || !meta.file_type().is_file() {
        return Err(Error::InputUnavailable);
    }
    let mut bytes = Vec::new();
    File::open(path)
        .map_err(|_| Error::InputUnavailable)?
        .take((max_bytes + 1) as u64)
        .read_to_end(&mut bytes)
        .map_err(|_| Error::InputUnavailable)?;
    if bytes.len() > max_bytes {
        return Err(Error::InputLimit);
    }
    String::from_utf8(bytes).map_err(|_| Error::InvalidUtf8)
}

fn write_atomic_ledger(path: &Path, text: &str) -> Result<()> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

    if let Ok(meta) = fs::symlink_metadata(path)
        && (meta.file_type().is_symlink() || !meta.file_type().is_file())
    {
        return Err(Error::PeerCacheWrite);
    }
    let base_name = path
        .file_name()
        .ok_or(Error::PeerCacheWrite)?
        .to_os_string();
    let pid = std::process::id();
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let mut temporary = None;
    let mut file_handle = None;
    for _ in 0..128 {
        let seq = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let mut candidate_name = base_name.clone();
        candidate_name.push(format!(".tmp-{pid}-{stamp:x}-{seq:x}"));
        let candidate = path.with_file_name(candidate_name);
        let mut options = OpenOptions::new();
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
        .and_then(|()| file.sync_all())
        .and_then(|()| {
            drop(file);
            fs::rename(&temporary, path)
        })
        .map_err(|_| {
            let _ = fs::remove_file(&temporary);
            Error::PeerCacheWrite
        })?;
    #[cfg(unix)]
    if let Some(directory) = path.parent().filter(|dir| !dir.as_os_str().is_empty())
        && let Ok(directory) = File::open(directory)
    {
        let _ = directory.sync_all();
    }
    Ok(())
}

fn now_unix() -> Result<i64> {
    let elapsed = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| Error::Configuration)?;
    i64::try_from(elapsed.as_secs()).map_err(|_| Error::Configuration)
}

fn refusal(error: ReferralError, fetched_from: &str) -> (Value, bool) {
    (
        json!({
            "valid": false,
            "error": error.code(),
            "fetched_from": fetched_from,
            "content_trust": "untrusted_peer_referral",
            "outside_systems": "not_granted",
            "referral_is_endorsement": false,
            "access_granted": false,
            "identity_established": false,
            "authority_transferred": false,
            "endpoint_contacted": false
        }),
        false,
    )
}

/// Fetch one referral over loopback, verify it with `agentciv_archive::referral`, and atomically
/// update the optional seen ledger on acceptance. Never contacts `endpoint_url`.
pub fn fetch_referral_command(config_text: &str) -> Result<(Value, bool)> {
    if config_text.len() > MAX_FETCH_REFERRAL_CONFIG_BYTES {
        return Err(Error::InputLimit);
    }
    let value = agentciv_archive::parse_unique(config_text).map_err(|_| Error::InvalidJson)?;
    let config: FetchReferralConfig =
        serde_json::from_value(value).map_err(|_| Error::Configuration)?;
    let fetched_from = validate_loopback_url(&config.referral_url)?;
    if let Some(rev_url) = &config.revocations_url {
        validate_loopback_url(rev_url)?;
    }
    if config.revocations_url.is_some() && config.revocations_file.is_some() {
        return Err(Error::Configuration);
    }
    if config.trusted_key_ids.is_empty()
        || config.trusted_key_ids.len() > MAX_TRUSTED_KEY_IDS
        || !config.trusted_key_ids.iter().all(|id| is_key_id(id))
    {
        return Err(Error::Configuration);
    }
    if config.audiences.len() > MAX_AUDIENCES
        || !config.audiences.iter().all(|name| is_audience(name))
    {
        return Err(Error::Configuration);
    }
    let timeout = config.timeout_seconds.unwrap_or(DEFAULT_TIMEOUT_SECONDS);
    if timeout == 0 || timeout > MAX_TIMEOUT_SECONDS {
        return Err(Error::Configuration);
    }
    let now = match &config.evaluate_at {
        Some(text) => parse_utc_seconds(text).ok_or(Error::Configuration)?,
        None => now_unix()?,
    };

    let client = Client::builder()
        .timeout(Duration::from_secs(timeout))
        .connect_timeout(Duration::from_secs(timeout))
        .redirect(reqwest::redirect::Policy::none())
        .no_proxy()
        .build()
        .map_err(|_| Error::Transport)?;

    let referral_text = match fetch_loopback_text(&client, &config.referral_url, MAX_REFERRAL_BYTES)
    {
        Ok(text) => text,
        Err(Error::ResponseLimit) => return Ok(refusal(ReferralError::TooLarge, &fetched_from)),
        Err(error) => return Err(error),
    };

    let revocations_text = if let Some(rev_url) = &config.revocations_url {
        match fetch_loopback_text(&client, rev_url, MAX_REVOCATION_BYTES) {
            Ok(text) => Some(text),
            Err(Error::ResponseLimit) => {
                return Ok(refusal(ReferralError::InvalidRevocationList, &fetched_from));
            }
            Err(error) => return Err(error),
        }
    } else if let Some(rev_path) = &config.revocations_file {
        match read_bounded_file(rev_path, MAX_REVOCATION_BYTES) {
            Ok(text) => Some(text),
            Err(_) => {
                return Ok(refusal(ReferralError::InvalidRevocationList, &fetched_from));
            }
        }
    } else {
        None
    };

    let prior_seen = match &config.seen_ledger_path {
        Some(path) => match fs::symlink_metadata(path) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
            Ok(meta) if meta.file_type().is_symlink() || !meta.file_type().is_file() => {
                return Ok(refusal(ReferralError::InvalidSeenLedger, &fetched_from));
            }
            Ok(_) => match read_bounded_file(path, MAX_SEEN_LEDGER_BYTES) {
                Ok(text) => Some(text),
                Err(_) => return Ok(refusal(ReferralError::InvalidSeenLedger, &fetched_from)),
            },
            Err(_) => return Ok(refusal(ReferralError::InvalidSeenLedger, &fetched_from)),
        },
        None => None,
    };

    let options = ReferralOptions {
        now,
        trusted_key_ids: &config.trusted_key_ids,
        audiences: &config.audiences,
        require_audience: config.require_audience,
        seen: prior_seen.as_deref(),
        revocations: revocations_text.as_deref(),
    };
    let report = match verify_referral_with_default_verifier(&referral_text, &options) {
        Ok(report) => report,
        Err(error) => return Ok(refusal(error, &fetched_from)),
    };

    let mut value = serde_json::to_value(&report).map_err(|_| Error::Output)?;
    value["fetched_from"] = json!(fetched_from);
    if let Some(path) = &config.seen_ledger_path {
        let updated = match record_seen(prior_seen.as_deref(), &report.seen_entry, now) {
            Ok(text) => text,
            Err(error) => return Ok(refusal(error, &fetched_from)),
        };
        write_atomic_ledger(path, &updated)?;
        value["seen_ledger_updated"] = json!(true);
    } else {
        value["seen_ledger_updated"] = json!(false);
    }
    Ok((value, true))
}
