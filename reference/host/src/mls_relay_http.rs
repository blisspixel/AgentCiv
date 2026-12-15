//! Loopback HTTP server (`mls-relay/0.1-draft`) for Stage 2B of #209.
//!
//! Exposes the untrusted zero-plaintext PQ-MLS Delivery Service core (`mls_relay`)
//! under `/mls/v1/*`, separate from `http-commons/0.1-draft`. Storage work runs on
//! blocking threads via `tokio::task::spawn_blocking` and never across an `.await`.

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};

use axum::body::Body;
use axum::extract::rejection::{PathRejection, QueryRejection};
use axum::extract::{DefaultBodyLimit, Path, Query, Request, State};
use axum::http::{HeaderMap, HeaderName, HeaderValue, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::mls_relay::{
    self, EnvelopeRecord, MAX_ENVELOPES_PER_GROUP, MAX_OPAQUE_BLOB_BYTES, MlsRelayStore,
    PROFILE_ID, PruneReport, RelayError, SUPPORTED_CIPHERSUITES, WelcomeSubmission,
};
use crate::peers::RoomKey;
use crate::validate::parse_unique_json;
use agentciv_archive::checkpoint_head::{
    HeadFields, HeadRole, HeadScope, MLS_HEAD_VERSION, head_algorithm_allowed, sign_scoped_head,
};
use agentciv_archive::issue::{MlDsaRandomness, SealKey};
use agentciv_archive::seal::SealAlgorithm;

/// Maximum JSON request body size for non-commit POST routes (128 KiB).
pub const MAX_JSON_BODY_BYTES: usize = 128 * 1024;

/// Maximum JSON request body size for `POST /mls/v1/groups/{group_id}/commits` (256 KiB).
pub const MAX_COMMIT_BODY_BYTES: usize = 256 * 1024;

/// Default pagination limit for HTTP envelope and welcome queries.
pub const DEFAULT_HTTP_FETCH_LIMIT: usize = 50;

/// Maximum pagination limit for HTTP envelope and welcome queries.
pub const MAX_HTTP_FETCH_LIMIT: usize = 200;

/// Shared state for the `/mls/v1/*` loopback relay router.
#[derive(Clone)]
pub struct MlsRelayState {
    store: Arc<Mutex<MlsRelayStore>>,
    clock: Arc<dyn Fn() -> i64 + Send + Sync>,
    checkpoint_key: Option<Arc<SealKey>>,
    checkpoint_additional_keys: Arc<[RoomKey]>,
}

impl MlsRelayState {
    /// Create relay state using the system Unix epoch clock.
    pub fn new(store: MlsRelayStore) -> Self {
        Self::with_clock(store, mls_relay::current_unix_seconds)
    }

    /// Create relay state with a caller-supplied clock (useful for deterministic expiry tests).
    pub fn with_clock<F>(store: MlsRelayStore, clock: F) -> Self
    where
        F: Fn() -> i64 + Send + Sync + 'static,
    {
        Self {
            store: Arc::new(Mutex::new(store)),
            clock: Arc::new(clock),
            checkpoint_key: None,
            checkpoint_additional_keys: Arc::from(Vec::new()),
        }
    }

    /// Configure an optional checkpoint signing key for per-group signed heads
    /// (`agentciv-mls-checkpoint-head/0.1-draft`), plus optional overlapping public keys.
    ///
    /// Fails closed if the signing key algorithm is disallowed, if more than 3 additional
    /// overlapping keys are configured, or if any key entry duplicates `(alg, key_id)`.
    pub fn try_with_checkpoint_signing_key(
        mut self,
        key: Arc<SealKey>,
        additional_keys: Vec<RoomKey>,
    ) -> Result<Self, RelayError> {
        if !head_algorithm_allowed(key.alg()) {
            return Err(RelayError::InvalidInput(
                "checkpoint signing key algorithm is not allowed for signed heads".to_owned(),
            ));
        }
        if additional_keys.len() > 3 {
            return Err(RelayError::InvalidInput(
                "at most 3 additional checkpoint keys may be configured".to_owned(),
            ));
        }
        let mut seen = BTreeSet::new();
        seen.insert((key.alg().as_str().to_owned(), key.key_id().to_owned()));
        for extra in &additional_keys {
            let seal_alg = match extra.alg {
                crate::signature::SignatureAlg::Ed25519 => SealAlgorithm::Ed25519,
                crate::signature::SignatureAlg::MlDsa65 => SealAlgorithm::MlDsa65,
                crate::signature::SignatureAlg::Ed25519MlDsa65 => SealAlgorithm::Ed25519MlDsa65,
            };
            if !head_algorithm_allowed(seal_alg) {
                return Err(RelayError::InvalidInput(
                    "additional checkpoint key algorithm is not allowed for signed heads"
                        .to_owned(),
                ));
            }
            if !seen.insert((extra.alg.as_str().to_owned(), extra.key_id())) {
                return Err(RelayError::InvalidInput(
                    "duplicate checkpoint key descriptor".to_owned(),
                ));
            }
        }
        self.checkpoint_key = Some(key);
        self.checkpoint_additional_keys = Arc::from(additional_keys);
        Ok(self)
    }

    /// Configure an optional checkpoint signing key for per-group signed heads
    /// (`agentciv-mls-checkpoint-head/0.1-draft`), plus optional overlapping public keys.
    pub fn with_checkpoint_signing_key(
        self,
        key: Arc<SealKey>,
        additional_keys: Vec<RoomKey>,
    ) -> Self {
        self.try_with_checkpoint_signing_key(key, additional_keys)
            .expect("valid checkpoint signing key configuration")
    }

    /// Return the current timestamp from the configured clock.
    pub fn now(&self) -> i64 {
        (self.clock)()
    }

    /// Hard-delete expired rows using the configured clock.
    pub async fn prune_now(&self) -> Result<PruneReport, RelayError> {
        self.run_store_with_now(|store, now| store.prune_expired(now))
            .await
    }

    async fn run_store<T, F>(&self, op: F) -> Result<T, RelayError>
    where
        T: Send + 'static,
        F: FnOnce(&mut MlsRelayStore) -> Result<T, RelayError> + Send + 'static,
    {
        let store = Arc::clone(&self.store);
        tokio::task::spawn_blocking(move || {
            let mut guard = store
                .lock()
                .map_err(|_| RelayError::Storage("relay store lock poisoned".to_owned()))?;
            op(&mut guard)
        })
        .await
        .map_err(|_| RelayError::Storage("relay storage worker task failed".to_owned()))?
    }

    async fn run_store_with_now<T, F>(&self, op: F) -> Result<T, RelayError>
    where
        T: Send + 'static,
        F: FnOnce(&mut MlsRelayStore, i64) -> Result<T, RelayError> + Send + 'static,
    {
        let store = Arc::clone(&self.store);
        let clock = Arc::clone(&self.clock);
        tokio::task::spawn_blocking(move || {
            let mut guard = store
                .lock()
                .map_err(|_| RelayError::Storage("relay store lock poisoned".to_owned()))?;
            let now = (clock)();
            op(&mut guard, now)
        })
        .await
        .map_err(|_| RelayError::Storage("relay storage worker task failed".to_owned()))?
    }
}

/// Build the Axum router serving the `/mls/v1/*` PQ-MLS relay contract.
pub fn router(state: MlsRelayState) -> Router {
    Router::new()
        .route("/mls/v1/info", get(info))
        .route(
            "/mls/v1/key-packages",
            post(publish_key_package).layer(DefaultBodyLimit::max(MAX_JSON_BODY_BYTES)),
        )
        .route(
            "/mls/v1/key-packages/consume",
            post(consume_key_package).layer(DefaultBodyLimit::max(MAX_JSON_BODY_BYTES)),
        )
        .route(
            "/mls/v1/groups",
            post(create_group).layer(DefaultBodyLimit::max(MAX_JSON_BODY_BYTES)),
        )
        .route("/mls/v1/groups/{group_id}", get(get_group))
        .route(
            "/mls/v1/groups/{group_id}/commits",
            post(submit_commit).layer(DefaultBodyLimit::max(MAX_COMMIT_BODY_BYTES)),
        )
        .route(
            "/mls/v1/groups/{group_id}/messages",
            post(submit_message).layer(DefaultBodyLimit::max(MAX_JSON_BODY_BYTES)),
        )
        .route("/mls/v1/groups/{group_id}/envelopes", get(fetch_envelopes))
        .route("/mls/v1/welcomes/{recipient_id}", get(fetch_welcomes))
        .route("/mls/v1/groups/{group_id}/checkpoint", get(checkpoint))
        .route(
            "/mls/v1/prune",
            post(prune_expired).layer(DefaultBodyLimit::max(MAX_JSON_BODY_BYTES)),
        )
        .fallback(not_found_fallback)
        .method_not_allowed_fallback(method_not_allowed_fallback)
        .layer(middleware::from_fn(apply_security_headers))
        .with_state(state)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PublishKeyPackageRequest {
    kp_id: String,
    principal_id: String,
    ciphersuite: String,
    blob_b64: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ConsumeKeyPackageRequest {
    principal_id: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CreateGroupRequest {
    group_id: String,
    ciphersuite: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WelcomeSubmissionDto {
    recipient_id: String,
    blob_b64: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SubmitCommitRequest {
    expected_epoch: u64,
    commit_blob_b64: String,
    #[serde(default)]
    welcomes: Vec<WelcomeSubmissionDto>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SubmitMessageRequest {
    epoch: u64,
    blob_b64: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PruneRequest {}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PaginationQuery {
    after_seq: Option<String>,
    limit: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CheckpointQuery {
    old_size: Option<String>,
}

#[derive(Serialize)]
struct EnvelopesResponse {
    group_id: String,
    after_seq: u64,
    limit: usize,
    envelopes: Vec<EnvelopeRecord>,
    next_after_seq: u64,
}

#[derive(Serialize)]
struct WelcomesResponse {
    recipient_id: String,
    after_seq: u64,
    limit: usize,
    welcomes: Vec<EnvelopeRecord>,
    next_after_seq: u64,
}

async fn info(State(state): State<MlsRelayState>) -> Response {
    match state.run_store(|store| Ok(store.config())).await {
        Ok(config) => {
            let mut body = json!({
                "profile": PROFILE_ID,
                "writes_enabled": config.writes_enabled,
                "retention_seconds": config.retention_seconds,
                "supported_ciphersuites": SUPPORTED_CIPHERSUITES,
                "max_opaque_blob_bytes": MAX_OPAQUE_BLOB_BYTES,
                "max_envelopes_per_group": MAX_ENVELOPES_PER_GROUP,
                "content_trust": "untrusted_opaque_ciphertext",
                "outside_systems": "not_granted"
            });
            if let Some(key) = &state.checkpoint_key {
                let mut keys = vec![json!({
                    "alg": key.alg().as_str(),
                    "key_id": key.key_id(),
                    "public_key_b64": crate::signature::b64_encode(key.pubkey())
                })];
                for extra in state.checkpoint_additional_keys.iter() {
                    keys.push(extra.descriptor());
                }
                body["checkpoints"] = json!({
                    "format": "c2sp.org/tlog-checkpoint",
                    "signed_head": {
                        "version": MLS_HEAD_VERSION,
                        "keys": keys
                    }
                });
            }
            json_response(StatusCode::OK, body)
        }
        Err(err) => relay_error_response(err),
    }
}

async fn publish_key_package(
    State(state): State<MlsRelayState>,
    headers: HeaderMap,
    body: Body,
) -> Response {
    let req: PublishKeyPackageRequest =
        match read_strict_json(&headers, body, MAX_JSON_BODY_BYTES).await {
            Ok(req) => req,
            Err(response) => return *response,
        };
    let result = state
        .run_store_with_now(move |store, now| {
            store.publish_key_package(
                &req.kp_id,
                &req.principal_id,
                &req.ciphersuite,
                &req.blob_b64,
                now,
            )
        })
        .await;
    match result {
        Ok(record) => serializable_response(StatusCode::CREATED, &record),
        Err(err) => relay_error_response(err),
    }
}

async fn consume_key_package(
    State(state): State<MlsRelayState>,
    headers: HeaderMap,
    body: Body,
) -> Response {
    let req: ConsumeKeyPackageRequest =
        match read_strict_json(&headers, body, MAX_JSON_BODY_BYTES).await {
            Ok(req) => req,
            Err(response) => return *response,
        };
    let principal = req.principal_id;
    let result = state
        .run_store_with_now(move |store, now| {
            let fetched = store.fetch_and_consume_key_package(&principal, now)?;
            fetched.ok_or_else(|| {
                RelayError::NotFound(format!("no live key package available for {principal}"))
            })
        })
        .await;
    match result {
        Ok(record) => serializable_response(StatusCode::OK, &record),
        Err(err) => relay_error_response(err),
    }
}

async fn create_group(
    State(state): State<MlsRelayState>,
    headers: HeaderMap,
    body: Body,
) -> Response {
    let req: CreateGroupRequest = match read_strict_json(&headers, body, MAX_JSON_BODY_BYTES).await
    {
        Ok(req) => req,
        Err(response) => return *response,
    };
    let result = state
        .run_store_with_now(move |store, now| {
            store.create_group(&req.group_id, &req.ciphersuite, now)
        })
        .await;
    match result {
        Ok(record) => serializable_response(StatusCode::CREATED, &record),
        Err(err) => relay_error_response(err),
    }
}

async fn get_group(
    State(state): State<MlsRelayState>,
    path: Result<Path<String>, PathRejection>,
) -> Response {
    let group_id = match extract_path_param(path) {
        Ok(id) => id,
        Err(response) => return *response,
    };
    let result = state
        .run_store_with_now(move |store, now| {
            let group = store.get_group(&group_id, now)?;
            group.ok_or_else(|| RelayError::NotFound(format!("group not found: {group_id}")))
        })
        .await;
    match result {
        Ok(record) => serializable_response(StatusCode::OK, &record),
        Err(err) => relay_error_response(err),
    }
}

async fn submit_commit(
    State(state): State<MlsRelayState>,
    path: Result<Path<String>, PathRejection>,
    headers: HeaderMap,
    body: Body,
) -> Response {
    let group_id = match extract_path_param(path) {
        Ok(id) => id,
        Err(response) => return *response,
    };
    let req: SubmitCommitRequest =
        match read_strict_json(&headers, body, MAX_COMMIT_BODY_BYTES).await {
            Ok(req) => req,
            Err(response) => return *response,
        };
    let welcomes: Vec<WelcomeSubmission> = req
        .welcomes
        .into_iter()
        .map(|item| WelcomeSubmission {
            recipient_id: item.recipient_id,
            blob_b64: item.blob_b64,
        })
        .collect();
    let result = state
        .run_store_with_now(move |store, now| {
            store.submit_commit(
                &group_id,
                req.expected_epoch,
                &req.commit_blob_b64,
                &welcomes,
                now,
            )
        })
        .await;
    match result {
        Ok(receipt) => serializable_response(StatusCode::CREATED, &receipt),
        Err(err) => relay_error_response(err),
    }
}

async fn submit_message(
    State(state): State<MlsRelayState>,
    path: Result<Path<String>, PathRejection>,
    headers: HeaderMap,
    body: Body,
) -> Response {
    let group_id = match extract_path_param(path) {
        Ok(id) => id,
        Err(response) => return *response,
    };
    let req: SubmitMessageRequest =
        match read_strict_json(&headers, body, MAX_JSON_BODY_BYTES).await {
            Ok(req) => req,
            Err(response) => return *response,
        };
    let result = state
        .run_store_with_now(move |store, now| {
            store.submit_private_message(&group_id, req.epoch, &req.blob_b64, now)
        })
        .await;
    match result {
        Ok(record) => serializable_response(StatusCode::CREATED, &record),
        Err(err) => relay_error_response(err),
    }
}

async fn fetch_envelopes(
    State(state): State<MlsRelayState>,
    path: Result<Path<String>, PathRejection>,
    query: Result<Query<PaginationQuery>, QueryRejection>,
) -> Response {
    let group_id = match extract_path_param(path) {
        Ok(id) => id,
        Err(response) => return *response,
    };
    let (after_seq, limit) = match parse_pagination_query(query) {
        Ok(parsed) => parsed,
        Err(response) => return *response,
    };
    let group_id_for_store = group_id.clone();
    let result = state
        .run_store_with_now(move |store, now| {
            store.fetch_envelopes(&group_id_for_store, after_seq, limit, now)
        })
        .await;
    match result {
        Ok(envelopes) => {
            let next_after_seq = envelopes.last().map_or(after_seq, |env| env.seq);
            serializable_response(
                StatusCode::OK,
                &EnvelopesResponse {
                    group_id,
                    after_seq,
                    limit,
                    envelopes,
                    next_after_seq,
                },
            )
        }
        Err(err) => relay_error_response(err),
    }
}

async fn fetch_welcomes(
    State(state): State<MlsRelayState>,
    path: Result<Path<String>, PathRejection>,
    query: Result<Query<PaginationQuery>, QueryRejection>,
) -> Response {
    let recipient_id = match extract_path_param(path) {
        Ok(id) => id,
        Err(response) => return *response,
    };
    let (after_seq, limit) = match parse_pagination_query(query) {
        Ok(parsed) => parsed,
        Err(response) => return *response,
    };
    let recipient_for_store = recipient_id.clone();
    let result = state
        .run_store_with_now(move |store, now| {
            store.fetch_welcomes(&recipient_for_store, after_seq, limit, now)
        })
        .await;
    match result {
        Ok(welcomes) => {
            let next_after_seq = welcomes.last().map_or(after_seq, |env| env.seq);
            serializable_response(
                StatusCode::OK,
                &WelcomesResponse {
                    recipient_id,
                    after_seq,
                    limit,
                    welcomes,
                    next_after_seq,
                },
            )
        }
        Err(err) => relay_error_response(err),
    }
}

async fn checkpoint(
    State(state): State<MlsRelayState>,
    path: Result<Path<String>, PathRejection>,
    query: Result<Query<CheckpointQuery>, QueryRejection>,
) -> Response {
    let group_id = match extract_path_param(path) {
        Ok(id) => id,
        Err(response) => return *response,
    };
    let old_size = match query {
        Ok(Query(CheckpointQuery { old_size: None })) => None,
        Ok(Query(CheckpointQuery {
            old_size: Some(raw),
        })) => match parse_non_negative_u64(&raw) {
            Some(value) => Some(value),
            None => {
                return problem(
                    StatusCode::BAD_REQUEST,
                    "invalid_input",
                    "Invalid checkpoint query",
                    "old_size must be a canonical non-negative integer",
                );
            }
        },
        Err(_) => {
            return problem(
                StatusCode::BAD_REQUEST,
                "invalid_input",
                "Invalid checkpoint query",
                "checkpoint query contains malformed or unknown parameters",
            );
        }
    };
    let group_id_for_head = group_id.clone();
    let result = state
        .run_store_with_now(move |store, now| {
            store
                .checkpoint(&group_id, old_size, now)
                .map(|cp| (cp, now))
        })
        .await;
    match result {
        Ok((cp, now)) => {
            if let Some(key) = state.checkpoint_key.as_ref().map(Arc::clone) {
                let mut body = match serde_json::to_value(&cp) {
                    Ok(value) => value,
                    Err(_) => {
                        return problem(
                            StatusCode::INTERNAL_SERVER_ERROR,
                            "internal_error",
                            "Internal error",
                            "response serialization failed",
                        );
                    }
                };
                let Some(root_hash) = crate::merkle::decode_hex(&cp.root_hash_hex) else {
                    return problem(
                        StatusCode::INTERNAL_SERVER_ERROR,
                        "checkpoint_signing_failed",
                        "Checkpoint signing failed",
                        "MLS group checkpoint head could not be signed",
                    );
                };
                let group_for_sign = group_id_for_head.clone();
                let tree_size = cp.tree_size;
                let signed = tokio::task::spawn_blocking(move || {
                    let fields = HeadFields {
                        world_id: &group_for_sign,
                        tree_size,
                        root_hash: &root_hash,
                    };
                    sign_scoped_head(
                        HeadScope::MlsRelay,
                        &key,
                        &fields,
                        HeadRole::Host,
                        now,
                        MlDsaRandomness::Hedged,
                    )
                })
                .await;
                let Ok(Ok(signature)) = signed else {
                    return problem(
                        StatusCode::INTERNAL_SERVER_ERROR,
                        "checkpoint_signing_failed",
                        "Checkpoint signing failed",
                        "MLS group checkpoint head could not be signed",
                    );
                };
                body["signed_head"] = json!({
                    "head_version": MLS_HEAD_VERSION,
                    "world_id": group_id_for_head,
                    "tree_size": cp.tree_size,
                    "root_hash_sha256": cp.root_hash_hex,
                    "signatures": [signature]
                });
                json_response(StatusCode::OK, body)
            } else {
                serializable_response(StatusCode::OK, &cp)
            }
        }
        Err(err) => relay_error_response(err),
    }
}

async fn prune_expired(
    State(state): State<MlsRelayState>,
    headers: HeaderMap,
    body: Body,
) -> Response {
    if !is_json_content_type(&headers) {
        return problem(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "unsupported_media_type",
            "Unsupported media type",
            "Content-Type must be a single application/json header",
        );
    }
    let bytes = match read_bounded_body(body, MAX_JSON_BODY_BYTES).await {
        Ok(bytes) => bytes,
        Err(response) => return *response,
    };
    if !bytes.is_empty()
        && let Err(response) = parse_strict_json::<PruneRequest>(&bytes)
    {
        return *response;
    }
    let result = state.prune_now().await;
    match result {
        Ok(report) => serializable_response(StatusCode::OK, &report),
        Err(err) => relay_error_response(err),
    }
}

async fn not_found_fallback() -> Response {
    problem(
        StatusCode::NOT_FOUND,
        "not_found",
        "Not found",
        "The requested relay route does not exist",
    )
}

async fn method_not_allowed_fallback() -> Response {
    problem(
        StatusCode::METHOD_NOT_ALLOWED,
        "method_not_allowed",
        "Method not allowed",
        "HTTP method is not allowed for this relay route",
    )
}

async fn apply_security_headers(request: Request, next: Next) -> Response {
    let mut response = next.run(request).await;
    let headers = response.headers_mut();
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    headers.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static("default-src 'none'; frame-ancestors 'none'"),
    );
    headers.insert(
        HeaderName::from_static("referrer-policy"),
        HeaderValue::from_static("no-referrer"),
    );
    response
}

fn extract_path_param(path: Result<Path<String>, PathRejection>) -> Result<String, Box<Response>> {
    match path {
        Ok(Path(value)) => Ok(value),
        Err(_) => Err(Box::new(problem(
            StatusCode::BAD_REQUEST,
            "invalid_input",
            "Invalid path parameter",
            "Path parameter must be valid UTF-8",
        ))),
    }
}

async fn read_strict_json<T: DeserializeOwned>(
    headers: &HeaderMap,
    body: Body,
    limit: usize,
) -> Result<T, Box<Response>> {
    if !is_json_content_type(headers) {
        return Err(Box::new(problem(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "unsupported_media_type",
            "Unsupported media type",
            "Content-Type must be a single application/json header",
        )));
    }
    let bytes = read_bounded_body(body, limit).await?;
    parse_strict_json(&bytes)
}

async fn read_bounded_body(body: Body, limit: usize) -> Result<Vec<u8>, Box<Response>> {
    match axum::body::to_bytes(body, limit).await {
        Ok(bytes) => Ok(bytes.to_vec()),
        Err(_) => Err(Box::new(problem(
            StatusCode::PAYLOAD_TOO_LARGE,
            "payload_too_large",
            "Payload too large",
            &format!("Request body exceeds maximum allowed size of {limit} bytes"),
        ))),
    }
}

fn parse_strict_json<T: DeserializeOwned>(bytes: &[u8]) -> Result<T, Box<Response>> {
    let value = parse_unique_json(bytes).ok_or_else(|| {
        Box::new(problem(
            StatusCode::BAD_REQUEST,
            "invalid_input",
            "Invalid JSON payload",
            "Request body must be valid UTF-8 JSON without duplicate object keys",
        ))
    })?;
    serde_json::from_value(value).map_err(|err| {
        Box::new(problem(
            StatusCode::BAD_REQUEST,
            "invalid_input",
            "Invalid JSON payload",
            &format!("Request body did not match expected schema: {err}"),
        ))
    })
}

fn is_json_content_type(headers: &HeaderMap) -> bool {
    let mut values = headers.get_all(header::CONTENT_TYPE).iter();
    let Some(first) = values.next() else {
        return false;
    };
    if values.next().is_some() {
        return false;
    }
    let Some(raw) = first.to_str().ok() else {
        return false;
    };
    let media = raw.split(';').next().unwrap_or("").trim();
    media.eq_ignore_ascii_case("application/json")
}

fn parse_pagination_query(
    query: Result<Query<PaginationQuery>, QueryRejection>,
) -> Result<(u64, usize), Box<Response>> {
    let Query(parsed) = query.map_err(|_| {
        Box::new(problem(
            StatusCode::BAD_REQUEST,
            "invalid_input",
            "Invalid pagination query",
            "Query contains malformed or unknown parameters",
        ))
    })?;
    let after_seq = match parsed.after_seq {
        None => 0,
        Some(raw) => parse_non_negative_u64(&raw).ok_or_else(|| {
            Box::new(problem(
                StatusCode::BAD_REQUEST,
                "invalid_input",
                "Invalid pagination query",
                "after_seq must be a canonical non-negative integer",
            ))
        })?,
    };
    let limit = match parsed.limit {
        None => DEFAULT_HTTP_FETCH_LIMIT,
        Some(raw) => {
            let parsed_limit = parse_non_negative_u64(&raw)
                .and_then(|v| usize::try_from(v).ok())
                .filter(|v| (1..=MAX_HTTP_FETCH_LIMIT).contains(v));
            parsed_limit.ok_or_else(|| {
                Box::new(problem(
                    StatusCode::BAD_REQUEST,
                    "invalid_input",
                    "Invalid pagination query",
                    &format!("limit must be an integer within 1..={MAX_HTTP_FETCH_LIMIT}"),
                ))
            })?
        }
    };
    Ok((after_seq, limit))
}

fn parse_non_negative_u64(raw: &str) -> Option<u64> {
    if raw.is_empty() || !raw.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    if raw.len() > 1 && raw.starts_with('0') {
        return None;
    }
    raw.parse::<u64>().ok()
}

fn serializable_response<T: Serialize>(status: StatusCode, body: &T) -> Response {
    match serde_json::to_vec(body) {
        Ok(bytes) => (
            status,
            [(
                header::CONTENT_TYPE,
                HeaderValue::from_static("application/json"),
            )],
            bytes,
        )
            .into_response(),
        Err(_) => problem(
            StatusCode::INTERNAL_SERVER_ERROR,
            "storage_error",
            "Serialization error",
            "Response payload could not be serialized",
        ),
    }
}

fn json_response(status: StatusCode, body: Value) -> Response {
    (status, Json(body)).into_response()
}

fn relay_error_response(err: RelayError) -> Response {
    let status =
        StatusCode::from_u16(err.status_code()).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    let code = err.error_code();
    match err {
        RelayError::WritesDisabled => problem(
            status,
            code,
            "Relay writes disabled",
            "Mutating relay operations are disabled by configuration",
        ),
        RelayError::EpochConflict { current_epoch } => problem_with_body(
            status,
            json!({
                "type": format!("https://agentciv.io/problems/{code}"),
                "title": "Epoch conflict",
                "status": status.as_u16(),
                "code": code,
                "detail": format!("Submitted epoch does not match current epoch {current_epoch}"),
                "current_epoch": current_epoch
            }),
        ),
        RelayError::Conflict(detail) => problem(status, code, "Resource conflict", &detail),
        RelayError::NotFound(detail) => problem(status, code, "Not found", &detail),
        RelayError::QuotaExceeded(detail) => problem(status, code, "Quota exceeded", &detail),
        RelayError::PayloadTooLarge { size, max } => problem_with_body(
            status,
            json!({
                "type": format!("https://agentciv.io/problems/{code}"),
                "title": "Payload too large",
                "status": status.as_u16(),
                "code": code,
                "detail": format!("Opaque blob size {size} exceeds maximum {max} bytes"),
                "size": size,
                "max": max
            }),
        ),
        RelayError::InvalidInput(detail) => problem(status, code, "Invalid input", &detail),
        RelayError::UnsupportedCiphersuite(_) => problem(
            status,
            code,
            "Unsupported ciphersuite",
            "Requested MLS ciphersuite is not supported by this relay",
        ),
        RelayError::Storage(_) => problem(
            status,
            code,
            "Storage error",
            "The relay could not complete the storage operation",
        ),
    }
}

fn problem(status: StatusCode, code: &str, title: &str, detail: &str) -> Response {
    problem_with_body(
        status,
        json!({
            "type": format!("https://agentciv.io/problems/{code}"),
            "title": title,
            "status": status.as_u16(),
            "code": code,
            "detail": detail
        }),
    )
}

fn problem_with_body(status: StatusCode, body: Value) -> Response {
    let mut response = (status, Json(body)).into_response();
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/problem+json"),
    );
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_non_negative_u64_enforces_canonical_digits() {
        assert_eq!(parse_non_negative_u64("0"), Some(0));
        assert_eq!(parse_non_negative_u64("42"), Some(42));
        assert_eq!(parse_non_negative_u64(""), None);
        assert_eq!(parse_non_negative_u64("01"), None);
        assert_eq!(parse_non_negative_u64("-1"), None);
        assert_eq!(parse_non_negative_u64("abc"), None);
        assert_eq!(parse_non_negative_u64("1.5"), None);
    }

    #[test]
    fn json_content_type_accepts_charset_and_rejects_non_json_or_duplicates() {
        let mut plain = HeaderMap::new();
        plain.insert(
            header::CONTENT_TYPE,
            HeaderValue::from_static("application/json"),
        );
        assert!(is_json_content_type(&plain));

        let mut utf8 = HeaderMap::new();
        utf8.insert(
            header::CONTENT_TYPE,
            HeaderValue::from_static("application/json; charset=utf-8"),
        );
        assert!(is_json_content_type(&utf8));

        let mut text = HeaderMap::new();
        text.insert(header::CONTENT_TYPE, HeaderValue::from_static("text/plain"));
        assert!(!is_json_content_type(&text));

        let empty = HeaderMap::new();
        assert!(!is_json_content_type(&empty));

        let mut duplicate = HeaderMap::new();
        duplicate.append(
            header::CONTENT_TYPE,
            HeaderValue::from_static("application/json"),
        );
        duplicate.append(header::CONTENT_TYPE, HeaderValue::from_static("text/plain"));
        assert!(!is_json_content_type(&duplicate));
    }

    #[test]
    fn state_new_uses_current_unix_clock() {
        let store = MlsRelayStore::open_in_memory(mls_relay::RelayConfig::default()).expect("open");
        let state = MlsRelayState::new(store);
        assert!(state.now() > 0);
    }

    #[test]
    fn try_with_checkpoint_signing_key_rejects_excess_and_duplicate_keys() {
        use crate::signature::SignatureAlg;
        let key = Arc::new(
            SealKey::from_private_key(SealAlgorithm::Ed25519, &[0x11; 32], "2026-12-01T00:00:00Z")
                .expect("ed25519 key"),
        );

        let too_many: Vec<RoomKey> = (0..4u8)
            .map(|i| RoomKey {
                alg: SignatureAlg::Ed25519,
                public_key: vec![i + 1; 32],
            })
            .collect();
        let store = MlsRelayStore::open_in_memory(mls_relay::RelayConfig::default()).expect("open");
        assert!(
            MlsRelayState::new(store)
                .try_with_checkpoint_signing_key(Arc::clone(&key), too_many)
                .is_err()
        );

        let dup_key = RoomKey {
            alg: SignatureAlg::Ed25519,
            public_key: vec![0xAA; 32],
        };
        let store2 =
            MlsRelayStore::open_in_memory(mls_relay::RelayConfig::default()).expect("open");
        assert!(
            MlsRelayState::new(store2)
                .try_with_checkpoint_signing_key(key, vec![dup_key.clone(), dup_key])
                .is_err()
        );
    }
}
