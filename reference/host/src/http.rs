//! Public HTTP routes. Storage work runs on a blocking thread and never across an await.

use std::sync::Arc;

use agentciv_archive::checkpoint_head::{HEAD_VERSION, HeadFields, HeadRole, sign_head};
use agentciv_archive::issue::{MlDsaRandomness, SealKey};
use axum::body::Body;
use axum::extract::rejection::QueryRejection;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::peers::{
    Clock, MAX_CACHE_SECONDS, PEERS_PATH, REFERRAL_PATH, REFERRAL_REVOCATIONS_PATH, ROOM_KEYS_PATH,
    ReferralPreference, RoomKey, ServedPeers, ServedReferral, ServedReferralRevocations,
    ServedRotations,
};
use crate::signature::{CLOCK_SKEW_SECONDS, NONCE_TTL_SECONDS, PREIMAGE_DOMAIN, RegisteredKey};
use crate::store::{
    CheckpointError, CollaborateError, PrefixCondition, PrefixConditionError, ReadError, Store,
    SubmitError,
};
use crate::validate::{
    MAX_RECORD_DEPTH, collaboration_error, exact_integers, message_error, parse_unique_json,
    within_depth, world_matches,
};
use crate::webfinger::{Offered, WEBFINGER_PATH};
use crate::{Credential, Visibility};

mod auth;
mod files;
mod rooms;
use auth::identify;

#[derive(Clone)]
pub struct App {
    pub world_id: String,
    pub title: String,
    pub visibility: Visibility,
    pub retention_seconds: i64,
    pub max_payload: usize,
    pub origin: String,
    pub credentials: Arc<[Credential]>,
    pub(crate) admission: Arc<crate::resources::Admission>,
    pub signing_keys: Arc<[RegisteredKey]>,
    pub room_keys: Arc<[RoomKey]>,
    pub referral_preference: Option<ReferralPreference>,
    /// Whether `/.well-known/webfinger` answers (`discovery.webfinger`).
    pub webfinger: bool,
    /// Whether optional `rooms.v1` persistent room endpoints are enabled.
    pub enable_rooms: bool,
    /// The verified peer list, when one is configured.
    pub peers: Option<Arc<ServedPeers>>,
    /// The verified room key rotation document, when one is configured.
    pub room_key_rotations: Option<Arc<ServedRotations>>,
    /// The verified signed peer referral, when one is configured.
    pub referral: Option<Arc<ServedReferral>>,
    /// The verified signed referral revocation list, when one is configured.
    pub referral_revocations: Option<Arc<ServedReferralRevocations>>,
    /// Whether a `room_key.changed` event was ever recorded (`discovery.room_key_history`).
    pub room_key_history: bool,
    /// The operator's checkpoint signing key, when one is configured. It signs the
    /// checkpoint head and nothing else.
    pub checkpoint_key: Option<Arc<SealKey>>,
    /// Optional overlapping public keys advertised alongside `checkpoint_key` during rotation.
    pub checkpoint_additional_keys: Arc<[RoomKey]>,
    /// Optional activities offered through discovery. Empty means no catalog.
    pub activities: Vec<agentciv_activities::Activity>,
    pub(crate) attachments: Option<Arc<crate::store::files::Files>>,
    /// The advertised `history.expiry.max_delay_seconds` when the operator enabled enforced
    /// expiry (`history.expiry`); `None` keeps every event and advertises nothing.
    pub(crate) expiry_delay_seconds: Option<i64>,
    pub clock: Clock,
    pub(crate) watch_notify: Arc<tokio::sync::Notify>,
    pub store: Store,
    pub(crate) pages: Arc<dyn crate::store::pages::EventPages>,
}

impl App {
    /// The peer list and the seconds it stays valid, or `None` when no list is configured
    /// or its `not_after` has passed.
    fn live_peers(&self) -> Option<(&ServedPeers, i64)> {
        let served = self.peers.as_deref()?;
        Some((served, served.remaining((self.clock)())?))
    }

    fn live_referral(&self) -> Option<(&ServedReferral, i64)> {
        let served = self.referral.as_deref()?;
        Some((served, served.remaining((self.clock)())?))
    }

    fn live_referral_revocations(&self) -> Option<(&ServedReferralRevocations, i64)> {
        let served = self.referral_revocations.as_deref()?;
        Some((served, served.remaining((self.clock)())?))
    }
}

pub fn router(app: App) -> Router {
    Router::new()
        .route("/.well-known/agentciv", get(discover))
        .route(PEERS_PATH, get(peer_list))
        .route(ROOM_KEYS_PATH, get(room_key_rotations))
        .route(REFERRAL_PATH, get(served_referral))
        .route(REFERRAL_REVOCATIONS_PATH, get(served_referral_revocations))
        .route(WEBFINGER_PATH, get(webfinger))
        .route("/submit", post(submit))
        .route("/submit/terms/{revision}", post(submit))
        .route("/collaborate", post(collaborate))
        .route("/events", get(events))
        .route("/events/search", post(search))
        .route("/events/window", get(event_window))
        .route("/watch", get(watch))
        .route(
            "/attachments/{id}",
            get(files::metadata).post(files::upload),
        )
        .route("/attachments/{id}/data", get(files::download))
        .route("/charter", get(current_charter))
        .route("/charter/sha256/{digest}", get(charter_version))
        .route("/oversight", get(current_oversight))
        .route("/oversight/sha256/{digest}", get(oversight_version))
        .route("/autonomy-case", get(current_autonomy_case))
        .route("/autonomy-case/sha256/{digest}", get(autonomy_case_version))
        .route("/changes", get(changes))
        .route("/checkpoint", get(checkpoint))
        .route("/rooms", get(rooms::list_rooms).post(rooms::operate))
        .route("/rooms/{room_id}", get(rooms::get_room))
        .fallback(not_found)
        .with_state(Arc::new(app))
}

/// Any path without a route gets the same problem document as the Python host.
async fn not_found() -> Response {
    problem(StatusCode::NOT_FOUND, "not_found", "Not found")
}

async fn discover(State(app): State<Arc<App>>) -> Response {
    let mut endpoints = json!({
        "events": format!("{}/events", app.origin),
        "event_window": format!("{}/events/window", app.origin),
        "submit": format!("{}/submit", app.origin),
        "collaborate": format!("{}/collaborate", app.origin),
        "changes": format!("{}/changes", app.origin)
    });
    let mut authentication = json!({
        "events": "bearer",
        "event_window": "bearer",
        "submit": "bearer",
        "collaborate": "bearer",
        "changes": "bearer",
        "outside_systems": "not_granted"
    });
    let mut descriptor = json!({
        "protocol_version": "0.1-draft",
        "profile": "http-commons/0.1-draft",
        "type": "world",
        "id": app.world_id,
        "title": app.title,
        "capabilities": [
            "events.read",
            "events.window",
            "messages.submit",
            "collaboration.submit",
            "collaboration.references",
            "collaboration.basis",
            "collaboration.grievances",
            "collaboration.commitments",
            "collaboration.grant_events",
            "collaboration.grant_paths",
            "events.prefix.validate",
            "submit.prefix.condition",
            "submit.terms.condition",
            "events.changes",
            "events.history"
        ],
        "endpoints": endpoints,
        "submit_terms_revision": app.store.terms_revision,
        "history": {
            "visibility": app.visibility.as_str(),
            "retention_seconds": app.retention_seconds
        },
        "authentication": authentication,
        "limits": {
            "max_payload_bytes": app.max_payload,
            "max_prefix_events": null,
            "max_prefix_bytes": null,
            "max_cursor_principals": app.admission.limits.max_cursor_principals,
            "max_cursors_per_principal": app.admission.limits.max_cursors_per_principal,
            "window_max_items": crate::store::window::MAX_WINDOW_SIDE
        }
    });
    if app.admission.limits.watch {
        endpoints["watch"] = json!(format!("{}/watch", app.origin));
        authentication["watch"] = json!("bearer");
        descriptor["endpoints"] = endpoints.clone();
        descriptor["authentication"] = authentication.clone();
        if let Some(caps) = descriptor["capabilities"].as_array_mut() {
            caps.push(json!("events.watch"));
        }
        descriptor["limits"]["watch_max_wait_seconds"] =
            json!(app.admission.limits.watch_max_wait_seconds);
        descriptor["limits"]["watch_max_per_principal"] =
            json!(app.admission.limits.watch_max_per_principal);
    }
    if app.admission.limits.search {
        if let Some(caps) = descriptor["capabilities"].as_array_mut() {
            caps.push(json!("events.search"));
        }
        descriptor["limits"]["search_max_matches"] = json!(crate::store::search::MAX_MATCHES);
        descriptor["limits"]["search_max_candidates"] = json!(crate::store::search::MAX_SCAN);
    }
    if let Some(limit) = app.admission.limits.requests_per_minute {
        descriptor["limits"]["requests_per_minute"] = json!(limit);
    }
    if let Some(files) = &app.attachments {
        descriptor["attachments"] = json!({"max_file_bytes":files.config.max_file_bytes});
        if let Some(caps) = descriptor["capabilities"].as_array_mut() {
            caps.push(json!(agentciv_attachments::CAPABILITY));
        }
    }
    if !app.activities.is_empty() {
        descriptor["activities"] = json!(app.activities);
        if let Some(capabilities) = descriptor["capabilities"].as_array_mut() {
            capabilities.push(json!(agentciv_activities::CAPABILITY));
        }
    }
    // `history.expiry` appears only while the operator has enforced expiry turned on.
    if let Some(delay) = app.expiry_delay_seconds {
        descriptor["history"]["expiry"] = json!({ "max_delay_seconds": delay });
        if let Some(capabilities) = descriptor["capabilities"].as_array_mut() {
            capabilities.push(json!("history.expiry"));
        }
    }
    // `world.charter` appears once an operator has configured a charter, and stays after
    // removal so readers can follow the recorded `charter.changed` history.
    let charter_store = app.store.clone();
    if let Ok(Ok(Some(charter))) =
        tokio::task::spawn_blocking(move || charter_store.charter_descriptor()).await
    {
        endpoints["charter"] = json!(format!("{}/charter", app.origin));
        authentication["charter"] = json!("none");
        descriptor["endpoints"] = endpoints.clone();
        descriptor["authentication"] = authentication.clone();
        descriptor["charter"] = charter;
        if let Some(capabilities) = descriptor["capabilities"].as_array_mut() {
            capabilities.push(json!("world.charter"));
        }
    }
    // `world.oversight` follows the same rule as the charter. Discovery is the same for every
    // reader; no credential is consulted here.
    let oversight_store = app.store.clone();
    if let Ok(Ok(Some(oversight))) =
        tokio::task::spawn_blocking(move || oversight_store.oversight_descriptor()).await
    {
        endpoints["oversight"] = json!(format!("{}/oversight", app.origin));
        authentication["oversight"] = json!("none");
        descriptor["endpoints"] = endpoints.clone();
        descriptor["authentication"] = authentication.clone();
        descriptor["oversight"] = oversight;
        if let Some(capabilities) = descriptor["capabilities"].as_array_mut() {
            capabilities.push(json!("world.oversight"));
        }
    }
    // `world.autonomy_case` follows the same rule as `world.oversight`. Discovery is the same for
    // every reader; no credential is consulted here.
    let autonomy_store = app.store.clone();
    if let Ok(Ok(Some(autonomy_case))) =
        tokio::task::spawn_blocking(move || autonomy_store.autonomy_case_descriptor()).await
    {
        endpoints["autonomy_case"] = json!(format!("{}/autonomy-case", app.origin));
        authentication["autonomy_case"] = json!("none");
        descriptor["endpoints"] = endpoints.clone();
        descriptor["authentication"] = authentication.clone();
        descriptor["autonomy_case"] = autonomy_case;
        if let Some(capabilities) = descriptor["capabilities"].as_array_mut() {
            capabilities.push(json!("world.autonomy_case"));
        }
    }
    // `world.ending` appears once a planned ending was ever recorded, and stays after its removal
    // so readers can follow the `ending.noticed` history. It has no endpoint of its own.
    let ending_store = app.store.clone();
    if let Ok(Ok(Some(ending))) =
        tokio::task::spawn_blocking(move || ending_store.ending_descriptor()).await
    {
        descriptor["ending"] = ending;
        if let Some(capabilities) = descriptor["capabilities"].as_array_mut() {
            capabilities.push(json!("world.ending"));
        }
    }
    // `room_keys` and `referral_preference` are operator statements that stand without a list.
    // `discovery.peers` is advertised only while a verified, unexpired list is served.
    if !app.room_keys.is_empty() {
        descriptor["room_keys"] = app.room_keys.iter().map(RoomKey::descriptor).collect();
    }
    if let Some(preference) = app.referral_preference {
        descriptor["referral_preference"] = json!(preference.as_str());
    }
    if app.live_peers().is_some() {
        endpoints["peers"] = json!(format!("{}{PEERS_PATH}", app.origin));
        authentication["peers"] = json!("none");
        descriptor["endpoints"] = endpoints.clone();
        descriptor["authentication"] = authentication.clone();
        if let Some(capabilities) = descriptor["capabilities"].as_array_mut() {
            capabilities.push(json!("discovery.peers"));
        }
    }
    if app.webfinger {
        endpoints["webfinger"] = json!(format!("{}{WEBFINGER_PATH}", app.origin));
        authentication["webfinger"] = json!("none");
        descriptor["endpoints"] = endpoints.clone();
        descriptor["authentication"] = authentication.clone();
        if let Some(capabilities) = descriptor["capabilities"].as_array_mut() {
            capabilities.push(json!("discovery.webfinger"));
        }
    }
    // A rotation document has no expiry, so it is advertised whenever one is configured.
    if app.room_key_rotations.is_some() {
        endpoints["room_key_rotations"] = json!(format!("{}{ROOM_KEYS_PATH}", app.origin));
        authentication["room_key_rotations"] = json!("none");
        descriptor["endpoints"] = endpoints.clone();
        descriptor["authentication"] = authentication.clone();
        if let Some(capabilities) = descriptor["capabilities"].as_array_mut() {
            capabilities.push(json!("discovery.room_key_rotations"));
        }
    }
    // `room_key.changed` events are read at the events endpoint; the capability tells a reader
    // to look, and stays after the keys are removed. It adds no endpoint.
    if app.room_key_history
        && let Some(capabilities) = descriptor["capabilities"].as_array_mut()
    {
        capabilities.push(json!("discovery.room_key_history"));
    }
    if !app.signing_keys.is_empty() {
        let mut algorithms = Vec::new();
        for key in app.signing_keys.iter() {
            if !algorithms.contains(&key.alg.as_str()) {
                algorithms.push(key.alg.as_str());
            }
        }
        algorithms.sort_unstable();
        if let Some(capabilities) = descriptor["capabilities"].as_array_mut() {
            capabilities.push(json!("auth.signature"));
        }
        authentication["signature"] = json!({
            "preimage": PREIMAGE_DOMAIN,
            "algorithms": algorithms,
            "canonical_origin": app.origin,
            "clock_skew_seconds": CLOCK_SKEW_SECONDS,
            "nonce_ttl_seconds": NONCE_TTL_SECONDS
        });
        descriptor["authentication"] = authentication.clone();
    }
    if app.live_referral().is_some() {
        endpoints["referral"] = json!(format!("{}{}", app.origin, REFERRAL_PATH));
        authentication["referral"] = json!("none");
        descriptor["endpoints"] = endpoints.clone();
        descriptor["authentication"] = authentication.clone();
    }
    if app.live_referral_revocations().is_some() {
        endpoints["referral_revocations"] =
            json!(format!("{}{}", app.origin, REFERRAL_REVOCATIONS_PATH));
        authentication["referral_revocations"] = json!("none");
        descriptor["endpoints"] = endpoints.clone();
        descriptor["authentication"] = authentication.clone();
    }
    if app.enable_rooms {
        endpoints["rooms"] = json!(format!("{}/rooms", app.origin));
        authentication["rooms"] = json!("bearer");
        descriptor["endpoints"] = endpoints.clone();
        descriptor["authentication"] = authentication.clone();
        if let Some(capabilities) = descriptor["capabilities"].as_array_mut() {
            capabilities.push(json!("rooms.v1"));
        }
    }
    if app.visibility == Visibility::Members {
        endpoints["checkpoint"] = json!(format!("{}/checkpoint", app.origin));
        authentication["checkpoint"] = json!("bearer");
        descriptor["endpoints"] = endpoints;
        descriptor["authentication"] = authentication;
        descriptor["checkpoints"] = json!({
            "format": "c2sp.org/tlog-checkpoint",
            "path": "/checkpoint"
        });
        if let Some(key) = &app.checkpoint_key {
            let mut keys = vec![json!({
                "alg": key.alg().as_str(),
                "key_id": key.key_id(),
                "public_key_b64": crate::signature::b64_encode(key.pubkey())
            })];
            for extra in app.checkpoint_additional_keys.iter() {
                keys.push(extra.descriptor());
            }
            descriptor["checkpoints"]["signed_head"] = json!({
                "version": HEAD_VERSION,
                "keys": keys
            });
        }
    }
    Json(descriptor).into_response()
}

/// `GET` or `HEAD /.well-known/agentciv-peers.json`: the operator's signed peer list, byte for
/// byte. No request header or query changes the response, so a credential is never read. The
/// cache lifetime never reaches past the list's `not_after`; after it the path is `404`.
async fn peer_list(State(app): State<Arc<App>>) -> Response {
    let Some((served, remaining)) = app.live_peers() else {
        return problem(StatusCode::NOT_FOUND, "not_found", "Not found");
    };
    let mut response = (StatusCode::OK, served.bytes.clone()).into_response();
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/json"),
    );
    if let Ok(value) = HeaderValue::from_str(&served.etag) {
        headers.insert(header::ETAG, value);
    }
    let max_age = remaining.min(MAX_CACHE_SECONDS);
    if let Ok(value) = HeaderValue::from_str(&format!("public, max-age={max_age}")) {
        headers.insert(header::CACHE_CONTROL, value);
    }
    response
}

/// `GET` or `HEAD /.well-known/agentciv-room-keys.json`: the operator's signed room key
/// rotation statements, byte for byte, read without credentials like the peer list.
async fn room_key_rotations(State(app): State<Arc<App>>) -> Response {
    let Some(served) = app.room_key_rotations.as_deref() else {
        return problem(StatusCode::NOT_FOUND, "not_found", "Not found");
    };
    let mut response = (StatusCode::OK, served.bytes.clone()).into_response();
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/json"),
    );
    if let Ok(value) = HeaderValue::from_str(&served.etag) {
        headers.insert(header::ETAG, value);
    }
    if let Ok(value) = HeaderValue::from_str(&format!("public, max-age={MAX_CACHE_SECONDS}")) {
        headers.insert(header::CACHE_CONTROL, value);
    }
    response
}

/// `GET` or `HEAD /.well-known/agentciv-referral.json`: the operator's signed peer referral,
/// byte for byte, credential-independent, `404` after `expires_at`.
async fn served_referral(State(app): State<Arc<App>>) -> Response {
    let Some((served, remaining)) = app.live_referral() else {
        return problem(StatusCode::NOT_FOUND, "not_found", "Not found");
    };
    let mut response = (StatusCode::OK, served.bytes.clone()).into_response();
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/json"),
    );
    if let Ok(value) = HeaderValue::from_str(&served.etag) {
        headers.insert(header::ETAG, value);
    }
    let max_age = remaining.min(MAX_CACHE_SECONDS);
    if let Ok(value) = HeaderValue::from_str(&format!("public, max-age={max_age}")) {
        headers.insert(header::CACHE_CONTROL, value);
    }
    response
}

/// `GET` or `HEAD /.well-known/agentciv-referral-revocations.json`: the operator's signed
/// referral revocation list, byte for byte, credential-independent, `404` after `not_after`.
async fn served_referral_revocations(State(app): State<Arc<App>>) -> Response {
    let Some((served, remaining)) = app.live_referral_revocations() else {
        return problem(StatusCode::NOT_FOUND, "not_found", "Not found");
    };
    let mut response = (StatusCode::OK, served.bytes.clone()).into_response();
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/json"),
    );
    if let Ok(value) = HeaderValue::from_str(&served.etag) {
        headers.insert(header::ETAG, value);
    }
    let max_age = remaining.min(MAX_CACHE_SECONDS);
    if let Ok(value) = HeaderValue::from_str(&format!("public, max-age={max_age}")) {
        headers.insert(header::CACHE_CONTROL, value);
    }
    response
}

/// `GET` or `HEAD /.well-known/webfinger`: an RFC 7033 answer for this world's origin or id
/// only. Every other resource gets the same `404`, so nothing can be enumerated through it.
/// No credential is read, and every answer allows any origin to read it (RFC 7033 section 5).
async fn webfinger(State(app): State<Arc<App>>, uri: Uri) -> Response {
    if !app.webfinger {
        return problem(StatusCode::NOT_FOUND, "not_found", "Not found");
    }
    let mut response = match crate::webfinger::parse_query(uri.query()) {
        None => problem(
            StatusCode::BAD_REQUEST,
            "invalid_webfinger_query",
            "Invalid WebFinger query",
        ),
        Some(query)
            if !crate::webfinger::names_world(&query.resource, &app.origin, &app.world_id) =>
        {
            problem(StatusCode::NOT_FOUND, "not_found", "Not found")
        }
        Some(query) => {
            let live = app.live_peers();
            let offered = Offered {
                peers: live.is_some(),
                room_keys: app.room_key_rotations.is_some(),
            };
            let document =
                crate::webfinger::document(&app.origin, &app.world_id, &offered, &query.rels);
            let max_age = live.map_or(crate::webfinger::MAX_CACHE_SECONDS, |(_, remaining)| {
                remaining.min(crate::webfinger::MAX_CACHE_SECONDS)
            });
            let mut response = (StatusCode::OK, document.to_string()).into_response();
            let headers = response.headers_mut();
            headers.insert(
                header::CONTENT_TYPE,
                HeaderValue::from_static("application/jrd+json"),
            );
            if let Ok(value) = HeaderValue::from_str(&format!("public, max-age={max_age}")) {
                headers.insert(header::CACHE_CONTROL, value);
            }
            response
        }
    };
    response.headers_mut().insert(
        header::ACCESS_CONTROL_ALLOW_ORIGIN,
        HeaderValue::from_static("*"),
    );
    response
}

/// Which content-addressed operator document a request reads.
#[derive(Clone, Copy)]
enum Document {
    Charter,
    Oversight,
    AutonomyCase,
}

/// `GET /charter`: the current charter bytes, unauthenticated, with a digest `ETag`.
async fn current_charter(State(app): State<Arc<App>>) -> Response {
    document_response(&app, Document::Charter, None, "no-cache").await
}

/// `GET /charter/sha256/{digest}`: any recorded charter version, by its digest.
async fn charter_version(State(app): State<Arc<App>>, Path(digest): Path<String>) -> Response {
    document_version(&app, Document::Charter, digest).await
}

/// `GET /oversight`: the current oversight notice bytes. The handler takes no headers, so every
/// reader, with or without a credential, receives the same bytes.
async fn current_oversight(State(app): State<Arc<App>>) -> Response {
    document_response(&app, Document::Oversight, None, "no-cache").await
}

/// `GET /oversight/sha256/{digest}`: any recorded oversight notice, by its digest.
async fn oversight_version(State(app): State<Arc<App>>, Path(digest): Path<String>) -> Response {
    document_version(&app, Document::Oversight, digest).await
}

/// `GET /autonomy-case`: the current autonomy case bytes. The handler takes no headers, so every
/// reader, with or without a credential, receives the same bytes.
async fn current_autonomy_case(State(app): State<Arc<App>>) -> Response {
    document_response(&app, Document::AutonomyCase, None, "no-cache").await
}

/// `GET /autonomy-case/sha256/{digest}`: any recorded autonomy case, by its digest.
async fn autonomy_case_version(
    State(app): State<Arc<App>>,
    Path(digest): Path<String>,
) -> Response {
    document_version(&app, Document::AutonomyCase, digest).await
}

async fn document_version(app: &App, document: Document, digest: String) -> Response {
    if digest.len() != 64
        || !digest
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    {
        return problem(StatusCode::NOT_FOUND, "not_found", "Not found");
    }
    document_response(
        app,
        document,
        Some(digest),
        "public, max-age=31536000, immutable",
    )
    .await
}

async fn document_response(
    app: &App,
    document: Document,
    digest: Option<String>,
    cache: &'static str,
) -> Response {
    let store = app.store.clone();
    let found = tokio::task::spawn_blocking(move || match document {
        Document::Charter => store.charter_bytes(digest.as_deref()),
        Document::Oversight => store.oversight_bytes(digest.as_deref()),
        Document::AutonomyCase => store.autonomy_case_bytes(digest.as_deref()),
    })
    .await;
    match found {
        Ok(Ok(Some(charter))) => {
            let mut response = (StatusCode::OK, charter.bytes).into_response();
            let headers = response.headers_mut();
            if let Ok(value) = HeaderValue::from_str(&charter.media_type) {
                headers.insert(header::CONTENT_TYPE, value);
            }
            if let Ok(value) = HeaderValue::from_str(&format!("\"{}\"", charter.sha256)) {
                headers.insert(header::ETAG, value);
            }
            headers.insert(header::CACHE_CONTROL, HeaderValue::from_static(cache));
            response
        }
        Ok(Ok(None)) => problem(StatusCode::NOT_FOUND, "not_found", "Not found"),
        Ok(Err(_)) | Err(_) => problem(
            StatusCode::INTERNAL_SERVER_ERROR,
            "storage_failed",
            match document {
                Document::Charter => "Charter could not be read",
                Document::Oversight => "Oversight notice could not be read",
                Document::AutonomyCase => "Autonomy case could not be read",
            },
        ),
    }
}

async fn submit(State(app): State<Arc<App>>, headers: HeaderMap, uri: Uri, body: Body) -> Response {
    let (credential, pending) = match identify(&app, &headers, "POST", &uri, body).await {
        Ok(resolved) => resolved,
        Err(response) => return *response,
    };
    if !credential.write {
        return pending
            .refuse(
                app.max_payload,
                problem(
                    StatusCode::FORBIDDEN,
                    "forbidden",
                    "Write access is required",
                ),
            )
            .await;
    }
    let condition = parse_prefix_condition(&headers);
    if condition.is_some() && !credential.read {
        return pending
            .refuse(
                app.max_payload,
                problem(
                    StatusCode::FORBIDDEN,
                    "forbidden",
                    "Read access is required",
                ),
            )
            .await;
    }
    let bytes = match pending.bytes(app.max_payload).await {
        Ok(bytes) => bytes,
        Err(response) => return *response,
    };
    if !json_content_type(headers.get(header::CONTENT_TYPE)) {
        return problem(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "unsupported_media_type",
            "JSON is required",
        );
    }
    let terms = uri.path().strip_prefix("/submit/terms/");
    if terms.is_some_and(|value| !crate::store::valid_terms(value)) {
        return problem(
            StatusCode::BAD_REQUEST,
            "invalid_terms_revision",
            "Invalid terms revision",
        );
    }
    let expected = terms.map(str::to_owned);
    let principal = credential.principal.clone();
    let world_id = app.world_id.clone();
    let store = app.store.clone();
    let submitted = tokio::task::spawn_blocking(move || {
        accept_submission(
            &store,
            &principal,
            &world_id,
            &bytes,
            condition.as_ref(),
            expected.as_deref(),
        )
    })
    .await;
    match submitted {
        Ok(Ok(receipt)) => {
            app.watch_notify.notify_waiters();
            json_no_store(StatusCode::OK, receipt)
        }
        Ok(Err(SubmitRejection::Status {
            status,
            code,
            title,
        })) => problem(status, code, title),
        Ok(Err(SubmitRejection::HistoryExpired(through))) => history_expired(through),
        Ok(Err(SubmitRejection::Storage)) | Err(_) => problem(
            StatusCode::INTERNAL_SERVER_ERROR,
            "storage_failed",
            "The message was not recorded",
        ),
    }
}

async fn collaborate(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    uri: Uri,
    body: Body,
) -> Response {
    let (credential, pending) = match identify(&app, &headers, "POST", &uri, body).await {
        Ok(resolved) => resolved,
        Err(response) => return *response,
    };
    if !credential.write {
        return pending
            .refuse(
                app.max_payload,
                problem(
                    StatusCode::FORBIDDEN,
                    "forbidden",
                    "Write access is required",
                ),
            )
            .await;
    }
    let condition = parse_prefix_condition(&headers);
    if condition.is_some() && !credential.read {
        return pending
            .refuse(
                app.max_payload,
                problem(
                    StatusCode::FORBIDDEN,
                    "forbidden",
                    "Read access is required",
                ),
            )
            .await;
    }
    let bytes = match pending.bytes(app.max_payload).await {
        Ok(bytes) => bytes,
        Err(response) => return *response,
    };
    if !json_content_type(headers.get(header::CONTENT_TYPE)) {
        return problem(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "unsupported_media_type",
            "JSON is required",
        );
    }
    let principal = credential.principal.clone();
    let can_read = credential.read;
    let world_id = app.world_id.clone();
    let store = app.store.clone();
    let submitted = tokio::task::spawn_blocking(move || {
        accept_collaboration(
            &store,
            &principal,
            can_read,
            &world_id,
            &bytes,
            condition.as_ref(),
        )
    })
    .await;
    match submitted {
        Ok(Ok(receipt)) => {
            app.watch_notify.notify_waiters();
            json_no_store(StatusCode::OK, receipt)
        }
        Ok(Err(SubmitRejection::Status {
            status,
            code,
            title,
        })) => problem(status, code, title),
        Ok(Err(SubmitRejection::HistoryExpired(through))) => history_expired(through),
        Ok(Err(SubmitRejection::Storage)) | Err(_) => problem(
            StatusCode::INTERNAL_SERVER_ERROR,
            "storage_failed",
            "The record was not recorded",
        ),
    }
}

// Search text is in the signed body so request targets, logs and browser
// histories need no query words. This endpoint never posts a message.
async fn search(State(app): State<Arc<App>>, headers: HeaderMap, uri: Uri, body: Body) -> Response {
    if !app.admission.limits.search {
        return not_found().await;
    }
    let mut scoped = (*app).clone();
    scoped.max_payload = scoped.max_payload.min(4096);
    let (who, body) = match identify(&scoped, &headers, "POST", &uri, body).await {
        Ok(v) => v,
        Err(r) => return *r,
    };
    if !who.read {
        return body
            .refuse(
                scoped.max_payload,
                problem(
                    StatusCode::FORBIDDEN,
                    "forbidden",
                    "Read access is required",
                ),
            )
            .await;
    }
    let bytes = match body.bytes(scoped.max_payload).await {
        Ok(data) => data,
        Err(r) => return *r,
    };
    let q = crate::validate::parse_unique_json(&bytes)
        .and_then(|v| serde_json::from_value::<crate::store::search::Search>(v).ok())
        .filter(|s| {
            s.valid()
                && uri.query().is_none()
                && json_content_type(headers.get(header::CONTENT_TYPE))
        });
    let Some(q) = q else {
        return problem(
            StatusCode::BAD_REQUEST,
            "invalid_search",
            "Check search text, room and cursor",
        );
    };
    read_response(
        tokio::task::spawn_blocking(move || {
            app.pages.page(
                &who.principal,
                &app.world_id,
                who.read,
                crate::store::pages::Request::Search(q),
            )
        })
        .await,
        "Search unavailable",
    )
}

async fn events(
    State(app): State<Arc<App>>,
    method: Method,
    headers: HeaderMap,
    uri: Uri,
    query: Result<Query<EventQuery>, QueryRejection>,
    body: Body,
) -> Response {
    let credential = match identify(&app, &headers, method.as_str(), &uri, body).await {
        Ok((credential, _)) => credential,
        Err(response) => return *response,
    };
    let principal = credential.principal.clone();
    let can_read = credential.read;
    let world_id = app.world_id.clone();
    let store = app.pages.clone();
    // A malformed query, such as a repeated `after`, is an invalid cursor. It is reported
    // after the credential and read grant, in the profile's check order.
    let (after, prefix) = match query {
        Ok(Query(q)) if q.browse.is_some() && q.prefix.is_none() => {
            let request = crate::store::history::Browse {
                direction: q.browse.unwrap_or_default(),
                after: q.after,
                from: q.from_day,
                through: q.through_day,
            };
            return read_response(
                tokio::task::spawn_blocking(move || {
                    store.page(
                        &principal,
                        &world_id,
                        can_read,
                        crate::store::pages::Request::History(request),
                    )
                })
                .await,
                "History could not be read",
            );
        }
        Ok(Query(q)) if q.browse.is_some() || q.from_day.is_some() || q.through_day.is_some() => {
            (Some(String::new()), false)
        }
        Ok(Query(query))
            if query
                .prefix
                .as_deref()
                .is_none_or(|value| value == "validate") =>
        {
            (query.after, query.prefix.is_some())
        }
        _ => (Some(String::new()), false),
    };
    let page = tokio::task::spawn_blocking(move || {
        store.page(
            &principal,
            &world_id,
            can_read,
            crate::store::pages::Request::Sync { after, prefix },
        )
    })
    .await;
    read_response(page, "Events could not be read")
}

#[derive(Deserialize)]
pub struct WatchQuery {
    after_seq: Option<i64>,
    wait_seconds: Option<u64>,
}

#[derive(Deserialize)]
pub struct WindowQuery {
    id: Option<String>,
    before: Option<usize>,
    after: Option<usize>,
}

/// Optional bounded long-poll wakeup (`events.watch`). Returns wakeup hints only; callers
/// continue fetching and verifying actual events from `/events` under normal visibility rules.
async fn watch(
    State(app): State<Arc<App>>,
    method: Method,
    headers: HeaderMap,
    uri: Uri,
    query: Result<Query<WatchQuery>, QueryRejection>,
    body: Body,
) -> Response {
    if !app.admission.limits.watch {
        return not_found().await;
    }
    let credential = match identify(&app, &headers, method.as_str(), &uri, body).await {
        Ok((credential, _)) => credential,
        Err(response) => return *response,
    };
    if !credential.read {
        return problem(
            StatusCode::FORBIDDEN,
            "forbidden",
            "Read access is required",
        );
    }
    let max_wait = app.admission.limits.watch_max_wait_seconds;
    let Ok(Query(params)) = query else {
        return problem(
            StatusCode::BAD_REQUEST,
            "invalid_cursor",
            "Invalid watch query parameters",
        );
    };
    let after_seq = params.after_seq.unwrap_or(0);
    let wait_seconds = params.wait_seconds.unwrap_or(max_wait);
    if after_seq < 0 || wait_seconds == 0 || wait_seconds > max_wait {
        return problem(
            StatusCode::BAD_REQUEST,
            "invalid_cursor",
            "Invalid watch query bounds",
        );
    }
    let _watcher_guard = match app.admission.acquire_watcher(&credential.principal) {
        Ok(guard) => guard,
        Err(retry_seconds) => {
            let mut reply = problem(
                StatusCode::TOO_MANY_REQUESTS,
                "too_many_watchers",
                "Concurrent watcher cap reached; retry later",
            );
            reply
                .headers_mut()
                .insert(header::RETRY_AFTER, HeaderValue::from(retry_seconds));
            return reply;
        }
    };
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(wait_seconds);
    loop {
        let notified = app.watch_notify.notified();
        tokio::pin!(notified);
        let store = app.store.clone();
        let principal = credential.principal.clone();
        let can_read = credential.read;
        let visible = tokio::task::spawn_blocking(move || {
            store.latest_visible_seq_after(&principal, can_read, after_seq)
        })
        .await;
        match visible {
            Ok(Ok(Some(latest_seq))) => {
                return json_no_store(
                    StatusCode::OK,
                    json!({
                        "protocol_version": "0.1-draft",
                        "type": "watch_wakeup",
                        "world": app.world_id,
                        "changed": true,
                        "latest_visible_seq": latest_seq,
                        "hint_only": true,
                        "outside_systems": "not_granted",
                    }),
                );
            }
            Ok(Ok(None)) => {}
            Ok(Err(error)) => return read_response(Ok(Err(error)), "Watch could not be served"),
            Err(_) => {
                return problem(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "storage_failed",
                    "Watch could not be served",
                );
            }
        }
        if tokio::time::Instant::now() >= deadline {
            return json_no_store(
                StatusCode::OK,
                json!({
                    "protocol_version": "0.1-draft",
                    "type": "watch_wakeup",
                    "world": app.world_id,
                    "changed": false,
                    "latest_visible_seq": Value::Null,
                    "hint_only": true,
                    "outside_systems": "not_granted",
                }),
            );
        }
        tokio::select! {
            () = &mut notified => {}
            () = tokio::time::sleep_until(deadline) => {
                return json_no_store(
                    StatusCode::OK,
                    json!({
                        "protocol_version": "0.1-draft",
                        "type": "watch_wakeup",
                        "world": app.world_id,
                        "changed": false,
                        "latest_visible_seq": Value::Null,
                        "hint_only": true,
                        "outside_systems": "not_granted",
                    }),
                );
            }
        }
    }
}

/// `events.window`: open one known event ID and its bounded audience/topic context.
/// Absent, expired, and unauthorized events return the same `404 event_unavailable` response.
async fn event_window(
    State(app): State<Arc<App>>,
    method: Method,
    headers: HeaderMap,
    uri: Uri,
    query: Result<Query<WindowQuery>, QueryRejection>,
    body: Body,
) -> Response {
    let credential = match identify(&app, &headers, method.as_str(), &uri, body).await {
        Ok((credential, _)) => credential,
        Err(response) => return *response,
    };
    if !credential.read {
        return problem(
            StatusCode::FORBIDDEN,
            "forbidden",
            "Read access is required",
        );
    }
    let Ok(Query(params)) = query else {
        return problem(
            StatusCode::BAD_REQUEST,
            "invalid_cursor",
            "Invalid window query parameters",
        );
    };
    let Some(event_id) = params.id else {
        return problem(
            StatusCode::BAD_REQUEST,
            "invalid_cursor",
            "Missing event id",
        );
    };
    let before = params.before.unwrap_or(5);
    let after = params.after.unwrap_or(5);
    let principal = credential.principal.clone();
    let can_read = credential.read;
    let world_id = app.world_id.clone();
    let store = app.store.clone();
    let outcome = tokio::task::spawn_blocking(move || {
        store.event_window(&principal, &world_id, can_read, &event_id, before, after)
    })
    .await;
    match outcome {
        Ok(Ok(Some(doc))) => json_no_store(StatusCode::OK, doc),
        Ok(Ok(None)) => problem(
            StatusCode::NOT_FOUND,
            "event_unavailable",
            "Event is unavailable",
        ),
        Ok(Err(error)) => read_response(Ok(Err(error)), "Window could not be read"),
        Err(_) => problem(
            StatusCode::INTERNAL_SERVER_ERROR,
            "storage_failed",
            "Window could not be read",
        ),
    }
}

/// `events.changes`: the ordered change stream. Checks run in the same order as `/events`.
async fn changes(
    State(app): State<Arc<App>>,
    method: Method,
    headers: HeaderMap,
    uri: Uri,
    query: Result<Query<ChangeQuery>, QueryRejection>,
    body: Body,
) -> Response {
    let credential = match identify(&app, &headers, method.as_str(), &uri, body).await {
        Ok((credential, _)) => credential,
        Err(response) => return *response,
    };
    let principal = credential.principal.clone();
    let can_read = credential.read;
    let world_id = app.world_id.clone();
    let store = app.store.clone();
    let after = match query {
        Ok(Query(query)) => query.after,
        Err(_) => Some(String::new()),
    };
    let page = tokio::task::spawn_blocking(move || {
        store.read_changes(&principal, &world_id, after.as_deref(), can_read)
    })
    .await;
    read_response(page, "Changes could not be read")
}

fn read_response(
    page: Result<Result<Value, ReadError>, tokio::task::JoinError>,
    storage_title: &'static str,
) -> Response {
    match page {
        Ok(Ok(body)) => json_no_store(StatusCode::OK, body),
        Ok(Err(ReadError::InvalidCursor)) => problem(
            StatusCode::BAD_REQUEST,
            "invalid_cursor",
            "Cursor is malformed",
        ),
        Ok(Err(ReadError::Forbidden)) => problem(
            StatusCode::FORBIDDEN,
            "forbidden",
            "Read access is required",
        ),
        Ok(Err(ReadError::ForeignCursor)) => problem(
            StatusCode::FORBIDDEN,
            "forbidden",
            "Cursor belongs to another principal",
        ),
        Ok(Err(ReadError::Expired)) => problem(
            StatusCode::GONE,
            "cursor_expired",
            "Cursor can no longer resume",
        ),
        Ok(Err(ReadError::HistoryExpired(through))) => history_expired(through),
        Ok(Err(ReadError::Capacity)) => problem(
            StatusCode::TOO_MANY_REQUESTS,
            "cursor_capacity",
            "Caller cursor capacity is exhausted",
        ),
        Ok(Err(ReadError::PrefixChanged)) => problem(
            StatusCode::GONE,
            "prefix_changed",
            "Earlier permitted history changed",
        ),
        Ok(Err(ReadError::PrefixUnavailable)) => problem(
            StatusCode::GONE,
            "prefix_unavailable",
            "Earlier permitted history could not be validated",
        ),
        Ok(Err(ReadError::Storage)) | Err(_) => problem(
            StatusCode::INTERNAL_SERVER_ERROR,
            "storage_failed",
            storage_title,
        ),
    }
}

#[derive(Deserialize)]
pub struct CheckpointQuery {
    from_size: Option<String>,
}

async fn checkpoint(
    State(app): State<Arc<App>>,
    method: Method,
    headers: HeaderMap,
    uri: Uri,
    query: Result<Query<CheckpointQuery>, QueryRejection>,
    body: Body,
) -> Response {
    let credential = match identify(&app, &headers, method.as_str(), &uri, body).await {
        Ok((credential, _)) => credential,
        Err(response) => return *response,
    };
    if !credential.read {
        return problem(
            StatusCode::FORBIDDEN,
            "forbidden",
            "Read access is required",
        );
    }
    if app.visibility != Visibility::Members {
        return problem(
            StatusCode::FORBIDDEN,
            "forbidden",
            "Global Merkle checkpoints are only exposed in members-visibility worlds",
        );
    }
    let from_size = match query {
        Ok(Query(CheckpointQuery { from_size: None })) => None,
        Ok(Query(CheckpointQuery {
            from_size: Some(raw),
        })) => match parse_positive_u64(&raw) {
            Some(value) => Some(value),
            None => {
                return problem(
                    StatusCode::BAD_REQUEST,
                    "invalid_checkpoint_query",
                    "from_size must be a positive integer",
                );
            }
        },
        Err(_) => {
            return problem(
                StatusCode::BAD_REQUEST,
                "invalid_checkpoint_query",
                "Checkpoint query is malformed",
            );
        }
    };
    let world_id = app.world_id.clone();
    let store = app.store.clone();
    let key = app.checkpoint_key.clone();
    let now = (app.clock)();
    let result = tokio::task::spawn_blocking(move || {
        let mut body = store.checkpoint(&world_id, from_size)?;
        if let Some(key) = key {
            body["signed_head"] =
                signed_head(&key, &world_id, &body, now).ok_or(CheckpointError::Signing)?;
        }
        Ok(body)
    })
    .await;
    match result {
        Ok(Ok(body)) => json_no_store(StatusCode::OK, body),
        Ok(Err(CheckpointError::Signing)) => problem(
            StatusCode::INTERNAL_SERVER_ERROR,
            "checkpoint_signing_failed",
            "Checkpoint head could not be signed",
        ),
        Ok(Err(CheckpointError::Forbidden)) => problem(
            StatusCode::FORBIDDEN,
            "forbidden",
            "Global Merkle checkpoints are only exposed in members-visibility worlds",
        ),
        Ok(Err(CheckpointError::InvalidFromSize)) => problem(
            StatusCode::BAD_REQUEST,
            "invalid_checkpoint_query",
            "from_size must be within 1..=tree_size",
        ),
        Ok(Err(CheckpointError::Storage)) | Err(_) => problem(
            StatusCode::INTERNAL_SERVER_ERROR,
            "storage_failed",
            "Checkpoint could not be computed",
        ),
    }
}

/// Sign the head a checkpoint body names. The signed fields are read back from the body, so
/// the signature covers exactly the size and root the response states.
fn signed_head(key: &SealKey, world_id: &str, body: &Value, now: i64) -> Option<Value> {
    let tree_size = body["tree_size"].as_u64()?;
    let root_hex = body["root_hash_sha256"].as_str()?;
    let root_hash = crate::merkle::decode_hex(root_hex)?;
    let fields = HeadFields {
        world_id,
        tree_size,
        root_hash: &root_hash,
    };
    let signature = sign_head(key, &fields, HeadRole::Host, now, MlDsaRandomness::Hedged).ok()?;
    Some(json!({
        "head_version": HEAD_VERSION,
        "world_id": world_id,
        "tree_size": tree_size,
        "root_hash_sha256": root_hex,
        "signatures": [signature]
    }))
}

fn parse_positive_u64(raw: &str) -> Option<u64> {
    if raw.is_empty() || raw.starts_with('0') || !raw.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    raw.parse::<u64>().ok().filter(|value| *value > 0)
}

enum SubmitRejection {
    Status {
        status: StatusCode,
        code: &'static str,
        title: &'static str,
    },
    /// A conditional submission whose saved prefix covered history enforced expiry deleted.
    HistoryExpired(i64),
    Storage,
}

fn reject(status: StatusCode, code: &'static str, title: &'static str) -> SubmitRejection {
    SubmitRejection::Status {
        status,
        code,
        title,
    }
}

/// Parse a request body, refusing duplicate keys, integers serde_json would round, and
/// nesting past [`MAX_RECORD_DEPTH`], so stored fields stay exact and every page stays readable.
fn parse_request(bytes: &[u8]) -> Result<Value, SubmitRejection> {
    let malformed = || {
        reject(
            StatusCode::BAD_REQUEST,
            "malformed_json",
            "JSON could not be parsed",
        )
    };
    let record = parse_unique_json(bytes).ok_or_else(malformed)?;
    if !exact_integers(bytes) || !within_depth(&record, MAX_RECORD_DEPTH) {
        return Err(malformed());
    }
    Ok(record)
}

fn reject_condition(error: PrefixConditionError) -> SubmitRejection {
    match error {
        PrefixConditionError::Invalid => reject(
            StatusCode::BAD_REQUEST,
            "invalid_prefix_condition",
            "Conditional prefix headers are malformed or incomplete",
        ),
        PrefixConditionError::CursorExpired => reject(
            StatusCode::GONE,
            "cursor_expired",
            "Cursor can no longer resume",
        ),
        PrefixConditionError::HistoryExpired(through) => SubmitRejection::HistoryExpired(through),
        PrefixConditionError::PrefixUnavailable => reject(
            StatusCode::GONE,
            "prefix_unavailable",
            "Earlier permitted history could not be validated",
        ),
        PrefixConditionError::BasisChanged => reject(
            StatusCode::PRECONDITION_FAILED,
            "basis_changed",
            "Permitted history changed since the supplied prefix",
        ),
        PrefixConditionError::Storage => SubmitRejection::Storage,
    }
}

const MAX_PREFIX_CURSOR_BYTES: usize = 512;

fn parse_prefix_condition(headers: &HeaderMap) -> Option<PrefixCondition> {
    let sha_values: Vec<_> = headers
        .get_all("agentciv-if-prefix-sha256")
        .iter()
        .collect();
    let cursor_values: Vec<_> = headers
        .get_all("agentciv-if-prefix-cursor")
        .iter()
        .collect();
    if sha_values.is_empty() && cursor_values.is_empty() {
        return None;
    }
    if sha_values.len() != 1 || cursor_values.len() != 1 {
        return Some(PrefixCondition::Invalid);
    }
    let (Ok(sha_raw), Ok(cursor_raw)) = (sha_values[0].to_str(), cursor_values[0].to_str()) else {
        return Some(PrefixCondition::Invalid);
    };
    let sha = sha_raw.trim_matches([' ', '\t']);
    let cursor = cursor_raw.trim_matches([' ', '\t']);
    let valid_sha = sha.len() == 64
        && sha
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'));
    let valid_cursor = !cursor.is_empty()
        && cursor.len() <= MAX_PREFIX_CURSOR_BYTES
        && cursor.bytes().all(|byte| (0x21..=0x7e).contains(&byte));
    if valid_sha && valid_cursor {
        Some(PrefixCondition::Valid {
            sha256: sha.to_owned(),
            cursor: cursor.to_owned(),
        })
    } else {
        Some(PrefixCondition::Invalid)
    }
}

fn accept_submission(
    store: &Store,
    principal: &str,
    world_id: &str,
    bytes: &[u8],
    condition: Option<&PrefixCondition>,
    expected: Option<&str>,
) -> Result<Value, SubmitRejection> {
    let record = parse_request(bytes)?;
    if let Some(code) = message_error(&record) {
        let title = match code {
            "unsupported_version" => "Unsupported protocol version",
            "unsupported_record_type" => "Unsupported record type",
            _ => crate::validate::invalid_record_title(&record),
        };
        return Err(reject(StatusCode::UNPROCESSABLE_ENTITY, code, title));
    }
    if !world_matches(&record, world_id) {
        return Err(reject(
            StatusCode::UNPROCESSABLE_ENTITY,
            "wrong_world",
            "Message world does not match this host",
        ));
    }
    if record["from"].as_str() != Some(principal) {
        return Err(reject(
            StatusCode::FORBIDDEN,
            "forbidden",
            "Message sender does not match the credential",
        ));
    }
    match store.submit_reviewed(principal, world_id, bytes, condition, expected) {
        Err(SubmitError::TermsChanged) => Err(reject(
            StatusCode::PRECONDITION_FAILED,
            "terms_changed",
            "Review the current message terms before submitting",
        )),
        Ok(receipt) => Ok(receipt),
        Err(SubmitError::Conflict) => Err(reject(
            StatusCode::CONFLICT,
            "id_conflict",
            "Message id was already used for different bytes",
        )),
        Err(SubmitError::Condition(error)) => Err(reject_condition(error)),
        Err(SubmitError::Storage) => Err(SubmitRejection::Storage),
    }
}

fn accept_collaboration(
    store: &Store,
    principal: &str,
    can_read: bool,
    world_id: &str,
    bytes: &[u8],
    condition: Option<&PrefixCondition>,
) -> Result<Value, SubmitRejection> {
    let record = parse_request(bytes)?;
    if let Some(code) = collaboration_error(&record, bytes) {
        let title = match code {
            "unsupported_version" => "Unsupported protocol version",
            "unsupported_record_type" => "Unsupported record type",
            _ => crate::validate::invalid_record_title(&record),
        };
        return Err(reject(StatusCode::UNPROCESSABLE_ENTITY, code, title));
    }
    if !world_matches(&record, world_id) {
        return Err(reject(
            StatusCode::UNPROCESSABLE_ENTITY,
            "wrong_world",
            "Record world does not match this host",
        ));
    }
    if record["from"].as_str() != Some(principal) {
        return Err(reject(
            StatusCode::FORBIDDEN,
            "forbidden",
            "Record sender does not match the credential",
        ));
    }
    // Only the named successor speaks for itself; no one records a successor event for another.
    if record["type"] == "successor_event" && record["successor"].as_str() != Some(principal) {
        return Err(reject(
            StatusCode::FORBIDDEN,
            "forbidden",
            "Only the named successor can submit its successor event",
        ));
    }
    // Only the named decider submits its own grant event.
    if record["type"] == "grant_event" && record["decided_by"].as_str() != Some(principal) {
        return Err(reject(
            StatusCode::FORBIDDEN,
            "forbidden",
            "Only the named decider can submit its grant event",
        ));
    }
    // Only the named grantor publishes its own grant path.
    if record["type"] == "grant_path" && record["grantor"].as_str() != Some(principal) {
        return Err(reject(
            StatusCode::FORBIDDEN,
            "forbidden",
            "Only the named grantor can publish its grant path",
        ));
    }
    match store.collaborate_conditional(principal, can_read, world_id, bytes, condition) {
        Ok(receipt) => Ok(receipt),
        Err(CollaborateError::Conflict) => Err(reject(
            StatusCode::CONFLICT,
            "id_conflict",
            "Record id was already used for different bytes",
        )),
        Err(CollaborateError::UnknownTarget) => Err(reject(
            StatusCode::UNPROCESSABLE_ENTITY,
            "unknown_target",
            "Target revision is not available",
        )),
        Err(CollaborateError::UnknownBasis) => Err(reject(
            StatusCode::UNPROCESSABLE_ENTITY,
            "unknown_basis",
            "Basis does not match the recorded log",
        )),
        Err(CollaborateError::Forbidden) => Err(reject(
            StatusCode::FORBIDDEN,
            "forbidden",
            "Only the author can withdraw this revision",
        )),
        Err(CollaborateError::NotAddressee) => Err(reject(
            StatusCode::FORBIDDEN,
            "forbidden",
            "Only the addressee can answer this grievance",
        )),
        Err(CollaborateError::NotCounterparty) => Err(reject(
            StatusCode::FORBIDDEN,
            "forbidden",
            "Only the commitment's counterparty can acknowledge this novation",
        )),
        Err(CollaborateError::NotReviewer) => Err(reject(
            StatusCode::FORBIDDEN,
            "forbidden",
            "Only the named reviewer can review this grant event",
        )),
        Err(CollaborateError::InvalidReviewEmergency) => Err(reject(
            StatusCode::UNPROCESSABLE_ENTITY,
            "invalid_record",
            "Invalid record: check /emergency_supported",
        )),
        Err(CollaborateError::NotGrantor) => Err(reject(
            StatusCode::FORBIDDEN,
            "forbidden",
            "Only the named grantor can submit this grant path review outcome",
        )),
        Err(CollaborateError::InvalidPathReview) => Err(reject(
            StatusCode::UNPROCESSABLE_ENTITY,
            "invalid_record",
            "Invalid record: check /criteria_sha256 and /subject",
        )),
        Err(CollaborateError::Condition(error)) => Err(reject_condition(error)),
        Err(CollaborateError::Storage) => Err(SubmitRejection::Storage),
    }
}

#[derive(Deserialize)]
pub struct EventQuery {
    after: Option<String>,
    prefix: Option<String>,
    browse: Option<String>,
    from_day: Option<String>,
    through_day: Option<String>,
}

/// Consume a body within the published limit before an early refusal.
///
/// Closing a connection with request bytes still unread lets the operating
/// system reset it, which can discard the refusal before the caller reads it
/// (seen on Windows). A body over the limit is not read further.
async fn refuse_unread(body: Body, limit: usize, response: Response) -> Response {
    let _ = axum::body::to_bytes(body, limit).await;
    response
}

#[derive(Deserialize)]
pub struct ChangeQuery {
    after: Option<String>,
}

/// Read a body within `limit`. Only a body over the limit is `413 payload_too_large`; a body
/// whose framing is broken, such as a chunk size that is not hexadecimal, is
/// `400 malformed_json`, as in the Python host.
async fn read_body(body: Body, limit: usize) -> Result<Vec<u8>, Box<Response>> {
    match collect_body(body, limit).await {
        Ok(bytes) => Ok(bytes),
        Err(BodyError::TooLarge) => Err(Box::new(problem(
            StatusCode::PAYLOAD_TOO_LARGE,
            "payload_too_large",
            "Body exceeds the published limit",
        ))),
        Err(BodyError::Broken) => Err(Box::new(problem(
            StatusCode::BAD_REQUEST,
            "malformed_json",
            "JSON could not be parsed",
        ))),
    }
}

enum BodyError {
    TooLarge,
    Broken,
}

async fn collect_body(mut body: Body, limit: usize) -> Result<Vec<u8>, BodyError> {
    use axum::body::HttpBody;
    if usize::try_from(body.size_hint().lower()).map_or(true, |declared| declared > limit) {
        return Err(BodyError::TooLarge);
    }
    // Reserve larger buffers only for the serialized transfer path.
    let hint = body.size_hint().lower() as usize;
    let mut bytes = Vec::with_capacity(if limit > 8 * 1024 * 1024 {
        hint
    } else {
        hint.min(64 * 1024)
    });
    loop {
        let frame = std::future::poll_fn(|cx| std::pin::Pin::new(&mut body).poll_frame(cx)).await;
        match frame {
            None => return Ok(bytes),
            Some(Err(_)) => return Err(BodyError::Broken),
            Some(Ok(frame)) => {
                if let Ok(data) = frame.into_data() {
                    if data.len() > limit - bytes.len() {
                        return Err(BodyError::TooLarge);
                    }
                    bytes.extend_from_slice(&data);
                }
            }
        }
    }
}

fn json_content_type(value: Option<&HeaderValue>) -> bool {
    let Some(value) = value.and_then(|value| value.to_str().ok()) else {
        return false;
    };
    let media = value.split(';').next().unwrap_or("").trim();
    media.eq_ignore_ascii_case("application/json")
}

fn authenticate<'a>(headers: &HeaderMap, app: &'a App) -> Option<&'a Credential> {
    let header = headers.get(header::AUTHORIZATION)?.to_str().ok()?;
    let (scheme, token) = header.split_once(' ')?;
    if !scheme.eq_ignore_ascii_case("bearer") {
        return None;
    }
    let token = token.trim();
    app.credentials
        .get(app.admission.bearer(token)?)
        .filter(|credential| {
            credential
                .token
                .as_deref()
                .is_some_and(|expected| tokens_equal(expected, token))
        })
}

fn tokens_equal(left: &str, right: &str) -> bool {
    let left = Sha256::digest(left.as_bytes());
    let right = Sha256::digest(right.as_bytes());
    left.iter()
        .zip(right.iter())
        .fold(0_u8, |difference, (a, b)| difference | (a ^ b))
        == 0
}

/// `410 cursor_expired` for a cursor whose later history enforced expiry deleted. The two
/// extra members let a returning reader disclose the gap (docs/HISTORY_EXPIRY.md).
fn history_expired(through: i64) -> Response {
    problem_with(
        StatusCode::GONE,
        "cursor_expired",
        "Earlier history has expired",
        &[
            ("history_expired", json!(true)),
            ("expired_through_sequence", json!(through)),
        ],
    )
}

fn problem(status: StatusCode, code: &str, title: &str) -> Response {
    problem_with(status, code, title, &[])
}

fn problem_with(status: StatusCode, code: &str, title: &str, extra: &[(&str, Value)]) -> Response {
    let mut body = json!({
        "type": format!("https://agentciv.io/problems/{code}"),
        "title": title,
        "status": status.as_u16(),
        "code": code
    });
    for (member, value) in extra {
        body[*member] = value.clone();
    }
    let mut response = (status, Json(body)).into_response();
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/problem+json"),
    );
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    if status == StatusCode::UNAUTHORIZED {
        headers.insert(
            header::WWW_AUTHENTICATE,
            HeaderValue::from_static("Bearer realm=\"agentciv\""),
        );
    }
    response
}

fn json_no_store(status: StatusCode, body: Value) -> Response {
    let mut response = (status, Json(body)).into_response();
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

#[cfg(test)]
mod tests {
    use super::tokens_equal;

    #[test]
    fn tokens_equal_compares_equal_same_length_and_different_length_tokens() {
        assert!(tokens_equal("secret-token-value", "secret-token-value"));
        assert!(!tokens_equal("secret-token-value", "secret-token-valuX"));
        assert!(!tokens_equal("secret-token-value", "short"));
        assert!(!tokens_equal("", "non-empty"));
        assert!(tokens_equal("", ""));
    }
}
