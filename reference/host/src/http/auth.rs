//! Credential resolution for bearer tokens and optional signed requests.

use std::time::{SystemTime, UNIX_EPOCH};

use axum::body::Body;
use axum::http::{HeaderMap, HeaderValue, StatusCode, Uri, header};
use axum::response::Response;

use super::{App, authenticate, problem, read_body, refuse_unread};
use crate::Credential;
use crate::signature::{self, HeaderOutcome, NONCE_TTL_SECONDS, Verifier};

/// A request body that may already have been read to verify a signature.
pub(super) enum Pending {
    Unread(Body),
    Read(Vec<u8>),
}

impl Pending {
    /// Return an early refusal, consuming an unread body within the limit first.
    pub(super) async fn refuse(self, limit: usize, response: Response) -> Response {
        match self {
            Self::Unread(body) => refuse_unread(body, limit, response).await,
            Self::Read(_) => response,
        }
    }

    pub(super) async fn bytes(self, limit: usize) -> Result<Vec<u8>, Box<Response>> {
        match self {
            Self::Unread(body) => read_body(body, limit).await,
            Self::Read(bytes) => Ok(bytes),
        }
    }
}

/// `401 authentication_required`, naming both schemes when signed requests are offered.
pub(super) fn unauthorized(app: &App) -> Response {
    let mut response = problem(
        StatusCode::UNAUTHORIZED,
        "authentication_required",
        "Authentication required",
    );
    if !app.signing_keys.is_empty() {
        response.headers_mut().insert(
            header::WWW_AUTHENTICATE,
            HeaderValue::from_static("Bearer realm=\"agentciv\", AgentCiv-Sig realm=\"agentciv\""),
        );
    }
    response
}

fn now_unix() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| i64::try_from(elapsed.as_secs()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}

/// Resolve the caller before any body interpretation. Bearer requests keep
/// their body unread; a signed request's body is read within the published
/// limit and hashed, and its nonce is recorded only after the signature verifies.
pub(super) async fn identify(
    app: &App,
    headers: &HeaderMap,
    method: &str,
    uri: &Uri,
    body: Body,
) -> Result<(Credential, Pending), Box<Response>> {
    let (who, pending) = resolve(app, headers, method, uri, body).await?;
    if let Err(seconds) = app
        .admission
        .admit(&who.principal, std::time::Instant::now())
    {
        let mut reply = problem(
            StatusCode::TOO_MANY_REQUESTS,
            "rate_limited",
            "Try again later",
        );
        reply
            .headers_mut()
            .insert(header::RETRY_AFTER, HeaderValue::from(seconds));
        return Err(Box::new(pending.refuse(app.max_payload, reply).await));
    }
    Ok((who, pending))
}

async fn resolve(
    app: &App,
    headers: &HeaderMap,
    method: &str,
    uri: &Uri,
    body: Body,
) -> Result<(Credential, Pending), Box<Response>> {
    let signed = match signature::classify(headers) {
        HeaderOutcome::Unsigned => {
            return match authenticate(headers, app) {
                Some(credential) => Ok((credential.clone(), Pending::Unread(body))),
                None => Err(Box::new(
                    refuse_unread(body, app.max_payload, unauthorized(app)).await,
                )),
            };
        }
        HeaderOutcome::Ambiguous => {
            let response = problem(
                StatusCode::BAD_REQUEST,
                "ambiguous_credentials",
                "Send either a bearer token or a request signature, not both",
            );
            return Err(Box::new(
                refuse_unread(body, app.max_payload, response).await,
            ));
        }
        HeaderOutcome::Malformed => {
            let response = problem(
                StatusCode::BAD_REQUEST,
                "invalid_signature_headers",
                "Request signature headers are missing, repeated, or malformed",
            );
            return Err(Box::new(
                refuse_unread(body, app.max_payload, response).await,
            ));
        }
        HeaderOutcome::Signed(signed) => signed,
    };
    if app.signing_keys.is_empty() {
        return Err(Box::new(
            refuse_unread(body, app.max_payload, unauthorized(app)).await,
        ));
    }
    let bytes = read_body(body, app.max_payload).await?;
    let target = uri
        .path_and_query()
        .map_or_else(|| uri.path(), |target| target.as_str());
    let now = now_unix();
    let verifier = Verifier {
        origin: &app.origin,
        world: &app.world_id,
        keys: &app.signing_keys,
    };
    let Ok(key) = verifier.verify(&signed, method, target, &bytes, now) else {
        return Err(Box::new(unauthorized(app)));
    };
    let principal = key.principal.clone();
    let key_id = signed.key_id.clone();
    let nonce = signed.nonce.clone();
    let expires = signed.ts_unix.saturating_add(NONCE_TTL_SECONDS);
    let store = app.store.clone();
    let fresh = tokio::task::spawn_blocking(move || {
        store.consume_signature_nonce(&key_id, &nonce, expires, now)
    })
    .await;
    match fresh {
        Ok(Ok(true)) => {}
        Ok(Ok(false)) => return Err(Box::new(unauthorized(app))),
        Ok(Err(_)) | Err(_) => {
            return Err(Box::new(problem(
                StatusCode::INTERNAL_SERVER_ERROR,
                "storage_failed",
                "The request could not be authenticated",
            )));
        }
    }
    let credential = app
        .credentials
        .get(
            app.admission
                .principal(&principal)
                .ok_or_else(|| Box::new(unauthorized(app)))?,
        )
        .cloned()
        .ok_or_else(|| Box::new(unauthorized(app)))?;
    Ok((credential, Pending::Read(bytes)))
}
