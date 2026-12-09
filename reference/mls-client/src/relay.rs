//! Blocking HTTP client for the `mls-relay/0.1-draft` `/mls/v1/*` endpoints.
//!
//! The relay is untrusted: it stores and orders opaque bytes. Every response is treated as data,
//! and every blob is re-checked (canonical base64, SHA-256) before it reaches MLS processing.

use std::io::Read as _;
use std::net::IpAddr;
use std::time::Duration;

use reqwest::StatusCode;
use reqwest::blocking::{Client, Response};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::engine::{ClientError, Suite, is_valid_group_id, validate_principal};
use crate::{decode_base64, encode_base64};

/// Largest relay response body this client reads. A full page of 200 envelopes at the relay's
/// 65,536-byte blob limit is about 18 MiB of JSON.
pub const MAX_RESPONSE_BYTES: u64 = 32 * 1024 * 1024;

/// Default whole-request timeout.
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(30);

/// Relay `/mls/v1/info` fields this client reads.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct RelayInfo {
    pub profile: String,
    pub writes_enabled: bool,
    pub retention_seconds: i64,
    pub supported_ciphersuites: Vec<String>,
}

/// A KeyPackage record returned by the relay.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct KeyPackageRecord {
    pub kp_id: String,
    pub principal_id: String,
    pub ciphersuite: String,
    pub blob_b64: String,
    pub blob_sha256: String,
    pub expires_at: i64,
}

/// Group metadata returned by the relay (no roster, no plaintext).
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct GroupRecord {
    pub group_id: String,
    pub ciphersuite: String,
    pub current_epoch: u64,
    pub expires_at: i64,
}

/// Receipt for an accepted Commit.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct CommitReceipt {
    pub previous_epoch: u64,
    pub new_epoch: u64,
    pub commit_seq: u64,
    pub commit_sha256: String,
    pub welcome_seqs: Vec<u64>,
}

/// One stored envelope (`commit`, `private_message`, or `welcome`).
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct Envelope {
    pub seq: u64,
    pub group_id: String,
    pub kind: String,
    pub epoch: u64,
    pub recipient_id: Option<String>,
    pub blob_b64: String,
    pub blob_sha256: String,
}

impl Envelope {
    /// Decode the blob, checking canonical base64 and the relay-reported SHA-256.
    pub fn blob(&self) -> Result<Vec<u8>, ClientError> {
        let bytes = decode_base64(&self.blob_b64).ok_or_else(|| relay_code("invalid_blob"))?;
        if hex(&Sha256::digest(&bytes)) != self.blob_sha256 {
            return Err(relay_code("blob_digest_mismatch"));
        }
        Ok(bytes)
    }
}

#[derive(Deserialize)]
struct EnvelopePage {
    envelopes: Vec<Envelope>,
}

#[derive(Deserialize)]
struct WelcomePage {
    welcomes: Vec<Envelope>,
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn relay_code(code: &str) -> ClientError {
    ClientError::Relay {
        status: None,
        code: code.to_owned(),
    }
}

/// Check and canonicalize a loopback-only relay origin.
///
/// Accepts `http://` with a loopback IP literal (`127.0.0.0/8` or `[::1]`) or the name
/// `localhost`, which is rewritten to `127.0.0.1` and never resolved. Refuses any other scheme or
/// host, userinfo, a path, a query, and a fragment.
pub fn loopback_origin(input: &str) -> Result<String, ClientError> {
    let invalid = || relay_code("invalid_relay_origin");
    if input.len() > 256 || input.bytes().any(|byte| byte <= b' ' || byte >= 0x7f) {
        return Err(invalid());
    }
    let url = reqwest::Url::parse(input).map_err(|_| invalid())?;
    if !url.username().is_empty()
        || url.password().is_some()
        || input.contains('@')
        || !matches!(url.path(), "" | "/")
        || url.query().is_some()
        || url.fragment().is_some()
        || input.contains(['?', '#'])
        || url.port() == Some(0)
    {
        return Err(invalid());
    }
    let host = url.host_str().ok_or_else(invalid)?;
    let address = if host.eq_ignore_ascii_case("localhost") {
        IpAddr::from([127, 0, 0, 1])
    } else {
        host.trim_start_matches('[')
            .trim_end_matches(']')
            .parse::<IpAddr>()
            .map_err(|_| relay_code("relay_origin_not_loopback"))?
    };
    if url.scheme() != "http" || !address.is_loopback() {
        return Err(relay_code("relay_origin_not_loopback"));
    }
    let port = url.port().unwrap_or(80);
    Ok(match address {
        IpAddr::V4(address) => format!("http://{address}:{port}"),
        IpAddr::V6(address) => format!("http://[{address}]:{port}"),
    })
}

/// Minimal blocking client for one relay base URL.
pub struct RelayClient {
    base_url: String,
    http: Client,
}

impl RelayClient {
    /// Create a client for `base_url` (for example `http://127.0.0.1:8787`).
    pub fn new(base_url: &str) -> Result<Self, ClientError> {
        let http = Client::builder()
            .timeout(DEFAULT_TIMEOUT)
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|_| relay_code("client_build_failed"))?;
        Ok(Self {
            base_url: base_url.trim_end_matches('/').to_owned(),
            http,
        })
    }

    /// Create a client that only talks to a loopback relay.
    ///
    /// `origin` must pass [`loopback_origin`]. Environment proxies are ignored, so a loopback
    /// request is never handed to a proxy, and redirects are refused.
    pub fn loopback(origin: &str, timeout: Duration) -> Result<Self, ClientError> {
        let base_url = loopback_origin(origin)?;
        let http = Client::builder()
            .timeout(timeout)
            .connect_timeout(timeout)
            .redirect(reqwest::redirect::Policy::none())
            .no_proxy()
            .build()
            .map_err(|_| relay_code("client_build_failed"))?;
        Ok(Self { base_url, http })
    }

    /// The base URL requests are sent to.
    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    /// Read at most [`MAX_RESPONSE_BYTES`] of a response body as UTF-8.
    fn bounded_text(response: Response) -> Result<String, ClientError> {
        let mut bytes = Vec::new();
        response
            .take(MAX_RESPONSE_BYTES + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| relay_code("relay_unreachable"))?;
        if bytes.len() as u64 > MAX_RESPONSE_BYTES {
            return Err(relay_code("relay_response_too_large"));
        }
        String::from_utf8(bytes).map_err(|_| relay_code("invalid_relay_response"))
    }

    fn url(&self, path: &str) -> String {
        format!("{}{path}", self.base_url)
    }

    fn decode<T: DeserializeOwned>(response: Response) -> Result<T, ClientError> {
        let status = response.status();
        if status.is_success() {
            let text = Self::bounded_text(response)?;
            let value = agentciv_archive::parse_unique(&text).map_err(|_| ClientError::Relay {
                status: Some(status.as_u16()),
                code: "invalid_relay_response".to_owned(),
            })?;
            return serde_json::from_value(value).map_err(|_| ClientError::Relay {
                status: Some(status.as_u16()),
                code: "invalid_relay_response".to_owned(),
            });
        }
        let code = Self::bounded_text(response)
            .ok()
            .and_then(|text| agentciv_archive::parse_unique(&text).ok())
            .and_then(|body| body.get("code").and_then(Value::as_str).map(str::to_owned))
            .map(|raw| {
                if crate::is_plain_label(&raw) {
                    raw
                } else {
                    "unrecognized".to_owned()
                }
            })
            .unwrap_or_else(|| "relay_error".to_owned());
        Err(ClientError::Relay {
            status: Some(status.as_u16()),
            code,
        })
    }

    fn get<T: DeserializeOwned>(&self, path: &str) -> Result<T, ClientError> {
        let response = self
            .http
            .get(self.url(path))
            .send()
            .map_err(|_| relay_code("relay_unreachable"))?;
        Self::decode(response)
    }

    fn post<T: DeserializeOwned>(&self, path: &str, body: &Value) -> Result<T, ClientError> {
        let response = self
            .http
            .post(self.url(path))
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .body(body.to_string())
            .send()
            .map_err(|_| relay_code("relay_unreachable"))?;
        Self::decode(response)
    }

    /// Read `/mls/v1/info`.
    pub fn info(&self) -> Result<RelayInfo, ClientError> {
        self.get("/mls/v1/info")
    }

    /// Publish one KeyPackage for `principal`, filed under `suite`'s relay tag.
    pub fn publish_key_package(
        &self,
        kp_id: &str,
        principal: &str,
        suite: Suite,
        key_package: &[u8],
    ) -> Result<KeyPackageRecord, ClientError> {
        self.post(
            "/mls/v1/key-packages",
            &json!({"kp_id": kp_id, "principal_id": principal,
                "ciphersuite": suite.name(), "blob_b64": encode_base64(key_package)}),
        )
    }

    /// Claim (and consume) one KeyPackage for `principal` to add to a group using `suite`;
    /// returns its bytes.
    ///
    /// The relay hands out the oldest live KeyPackage whatever its suite. One filed under another
    /// offered suite is refused as [`ClientError::CiphersuiteMismatch`]; it is still consumed, so
    /// the peer must publish one for `suite`. The suite inside the bytes is checked again by
    /// [`crate::Member::add_member`].
    pub fn consume_key_package(
        &self,
        principal: &str,
        suite: Suite,
    ) -> Result<Vec<u8>, ClientError> {
        let record: KeyPackageRecord = self.post(
            "/mls/v1/key-packages/consume",
            &json!({"principal_id": principal}),
        )?;
        if record.principal_id != principal {
            return Err(ClientError::KeyPackageIdentityMismatch);
        }
        match Suite::from_name(&record.ciphersuite) {
            Some(filed) if filed == suite => {}
            Some(filed) => {
                return Err(ClientError::CiphersuiteMismatch {
                    group: suite.id(),
                    key_package: filed.id(),
                });
            }
            None => return Err(relay_code("unexpected_ciphersuite")),
        }
        let bytes = decode_base64(&record.blob_b64).ok_or_else(|| relay_code("invalid_blob"))?;
        if hex(&Sha256::digest(&bytes)) != record.blob_sha256 {
            return Err(relay_code("blob_digest_mismatch"));
        }
        Ok(bytes)
    }

    /// Register a group id that uses `suite` on the relay at epoch 0.
    pub fn create_group(&self, group_id: &str, suite: Suite) -> Result<GroupRecord, ClientError> {
        self.post(
            "/mls/v1/groups",
            &json!({"group_id": group_id, "ciphersuite": suite.name()}),
        )
    }

    fn group_segment(group_id: &str) -> Result<&str, ClientError> {
        if is_valid_group_id(group_id) {
            Ok(group_id)
        } else {
            Err(relay_code("invalid_group_id"))
        }
    }

    fn principal_segment(principal: &str) -> Result<String, ClientError> {
        validate_principal(principal)?;
        // `#` is valid in principal ids (e.g. `alice#01`) and must be percent-encoded in URL
        // path segments so HTTP parsers never treat it as a URI fragment delimiter.
        Ok(principal.replace('#', "%23"))
    }

    /// Read group metadata.
    pub fn group(&self, group_id: &str) -> Result<GroupRecord, ClientError> {
        let segment = Self::group_segment(group_id)?;
        self.get(&format!("/mls/v1/groups/{segment}"))
    }

    /// Submit a Commit built on `expected_epoch`, with an optional Welcome.
    pub fn submit_commit(
        &self,
        group_id: &str,
        expected_epoch: u64,
        commit: &[u8],
        welcome: Option<(&str, &[u8])>,
    ) -> Result<CommitReceipt, ClientError> {
        let segment = Self::group_segment(group_id)?;
        let welcomes: Vec<Value> = welcome
            .into_iter()
            .map(|(recipient, bytes)| {
                json!({"recipient_id": recipient, "blob_b64": encode_base64(bytes)})
            })
            .collect();
        self.post(
            &format!("/mls/v1/groups/{segment}/commits"),
            &json!({"expected_epoch": expected_epoch, "commit_blob_b64": encode_base64(commit),
                "welcomes": welcomes}),
        )
    }

    /// Submit an application `PrivateMessage` for `epoch`.
    pub fn submit_message(
        &self,
        group_id: &str,
        epoch: u64,
        message: &[u8],
    ) -> Result<Envelope, ClientError> {
        let segment = Self::group_segment(group_id)?;
        self.post(
            &format!("/mls/v1/groups/{segment}/messages"),
            &json!({"epoch": epoch, "blob_b64": encode_base64(message)}),
        )
    }

    /// Fetch group envelopes with `seq > after_seq`, in relay order.
    pub fn envelopes(
        &self,
        group_id: &str,
        after_seq: u64,
        limit: usize,
    ) -> Result<Vec<Envelope>, ClientError> {
        let segment = Self::group_segment(group_id)?;
        let page: EnvelopePage = self.get(&format!(
            "/mls/v1/groups/{segment}/envelopes?after_seq={after_seq}&limit={limit}"
        ))?;
        Ok(page.envelopes)
    }

    /// Fetch Welcomes addressed to `principal` with `seq > after_seq`.
    pub fn welcomes(&self, principal: &str, after_seq: u64) -> Result<Vec<Envelope>, ClientError> {
        let segment = Self::principal_segment(principal)?;
        let page: WelcomePage =
            self.get(&format!("/mls/v1/welcomes/{segment}?after_seq={after_seq}"))?;
        Ok(page.welcomes)
    }

    /// Fetch at most `limit` Welcomes addressed to `principal` with `seq > after_seq`.
    pub fn welcomes_page(
        &self,
        principal: &str,
        after_seq: u64,
        limit: usize,
    ) -> Result<Vec<Envelope>, ClientError> {
        let segment = Self::principal_segment(principal)?;
        let page: WelcomePage = self.get(&format!(
            "/mls/v1/welcomes/{segment}?after_seq={after_seq}&limit={limit}"
        ))?;
        Ok(page.welcomes)
    }

    /// Ask the relay to hard-delete expired rows.
    pub fn prune(&self) -> Result<Value, ClientError> {
        self.post("/mls/v1/prune", &json!({}))
    }
}

/// Whether `error` is the relay's optimistic-concurrency rejection.
pub fn is_epoch_conflict(error: &ClientError) -> bool {
    matches!(error, ClientError::Relay { status: Some(status), code }
        if *status == StatusCode::CONFLICT.as_u16() && code == "epoch_conflict")
}
