//! Blocking HTTP client for the `mls-relay/0.1-draft` `/mls/v1/*` endpoints.
//!
//! The relay is untrusted: it stores and orders opaque bytes. Every response is treated as data,
//! and every blob is re-checked (canonical base64, SHA-256) before it reaches MLS processing.

use std::time::Duration;

use reqwest::StatusCode;
use reqwest::blocking::{Client, Response};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::engine::{CIPHERSUITE_NAME, ClientError};
use crate::{decode_base64, encode_base64};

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

/// Minimal blocking client for one relay base URL.
pub struct RelayClient {
    base_url: String,
    http: Client,
}

impl RelayClient {
    /// Create a client for `base_url` (for example `http://127.0.0.1:8787`).
    pub fn new(base_url: &str) -> Result<Self, ClientError> {
        let http = Client::builder()
            .timeout(Duration::from_secs(30))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|_| relay_code("client_build_failed"))?;
        Ok(Self {
            base_url: base_url.trim_end_matches('/').to_owned(),
            http,
        })
    }

    fn url(&self, path: &str) -> String {
        format!("{}{path}", self.base_url)
    }

    fn decode<T: DeserializeOwned>(response: Response) -> Result<T, ClientError> {
        let status = response.status();
        if status.is_success() {
            let text = response
                .text()
                .map_err(|_| relay_code("relay_unreachable"))?;
            return serde_json::from_str(&text).map_err(|_| ClientError::Relay {
                status: Some(status.as_u16()),
                code: "invalid_relay_response".to_owned(),
            });
        }
        let code = response
            .text()
            .ok()
            .and_then(|text| serde_json::from_str::<Value>(&text).ok())
            .and_then(|body| body.get("code").and_then(Value::as_str).map(str::to_owned))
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

    /// Publish one KeyPackage for `principal`.
    pub fn publish_key_package(
        &self,
        kp_id: &str,
        principal: &str,
        key_package: &[u8],
    ) -> Result<KeyPackageRecord, ClientError> {
        self.post(
            "/mls/v1/key-packages",
            &json!({"kp_id": kp_id, "principal_id": principal,
                "ciphersuite": CIPHERSUITE_NAME, "blob_b64": encode_base64(key_package)}),
        )
    }

    /// Claim (and consume) one KeyPackage for `principal`; returns its bytes.
    pub fn consume_key_package(&self, principal: &str) -> Result<Vec<u8>, ClientError> {
        let record: KeyPackageRecord = self.post(
            "/mls/v1/key-packages/consume",
            &json!({"principal_id": principal}),
        )?;
        if record.principal_id != principal {
            return Err(ClientError::KeyPackageIdentityMismatch);
        }
        if record.ciphersuite != CIPHERSUITE_NAME {
            return Err(relay_code("unexpected_ciphersuite"));
        }
        let bytes = decode_base64(&record.blob_b64).ok_or_else(|| relay_code("invalid_blob"))?;
        if hex(&Sha256::digest(&bytes)) != record.blob_sha256 {
            return Err(relay_code("blob_digest_mismatch"));
        }
        Ok(bytes)
    }

    /// Register a group id on the relay at epoch 0.
    pub fn create_group(&self, group_id: &str) -> Result<GroupRecord, ClientError> {
        self.post(
            "/mls/v1/groups",
            &json!({"group_id": group_id, "ciphersuite": CIPHERSUITE_NAME}),
        )
    }

    /// Read group metadata.
    pub fn group(&self, group_id: &str) -> Result<GroupRecord, ClientError> {
        self.get(&format!("/mls/v1/groups/{group_id}"))
    }

    /// Submit a Commit built on `expected_epoch`, with an optional Welcome.
    pub fn submit_commit(
        &self,
        group_id: &str,
        expected_epoch: u64,
        commit: &[u8],
        welcome: Option<(&str, &[u8])>,
    ) -> Result<CommitReceipt, ClientError> {
        let welcomes: Vec<Value> = welcome
            .into_iter()
            .map(|(recipient, bytes)| {
                json!({"recipient_id": recipient, "blob_b64": encode_base64(bytes)})
            })
            .collect();
        self.post(
            &format!("/mls/v1/groups/{group_id}/commits"),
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
        self.post(
            &format!("/mls/v1/groups/{group_id}/messages"),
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
        let page: EnvelopePage = self.get(&format!(
            "/mls/v1/groups/{group_id}/envelopes?after_seq={after_seq}&limit={limit}"
        ))?;
        Ok(page.envelopes)
    }

    /// Fetch Welcomes addressed to `principal` with `seq > after_seq`.
    pub fn welcomes(&self, principal: &str, after_seq: u64) -> Result<Vec<Envelope>, ClientError> {
        let page: WelcomePage = self.get(&format!(
            "/mls/v1/welcomes/{principal}?after_seq={after_seq}"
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
