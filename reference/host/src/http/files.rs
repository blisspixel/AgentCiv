//! No anonymous redirects, public URLs or static file handler. Every operation
//! returns to the original event and the host's current credential resolution.
use super::*;
use crate::store::files::{Error, Files};
use axum::body::Bytes;
use tokio::sync::OwnedSemaphorePermit;

fn failure(err: Error) -> Response {
    let (status, code) = match err {
        Error::Hidden => (StatusCode::NOT_FOUND, "not_found"),
        Error::Full => (StatusCode::INSUFFICIENT_STORAGE, "attachment_full"),
        Error::Invalid => (StatusCode::UNPROCESSABLE_ENTITY, "attachment_mismatch"),
        Error::Offline => (StatusCode::SERVICE_UNAVAILABLE, "attachment_unavailable"),
        Error::Range => (StatusCode::RANGE_NOT_SATISFIABLE, "invalid_range"),
    };
    problem(status, code, "Attachment unavailable")
}
fn private(mut response: Response) -> Response {
    let h = response.headers_mut();
    h.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, no-store"),
    );
    h.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    response
}
fn id(raw: &str) -> Result<String, Error> {
    let id = format!("event:{raw}");
    agentciv_attachments::key(&id).ok_or(Error::Hidden)?;
    Ok(id)
}
struct Transfer {
    bytes: Vec<u8>,
    _permit: OwnedSemaphorePermit,
}
impl AsRef<[u8]> for Transfer {
    fn as_ref(&self) -> &[u8] {
        &self.bytes
    }
}

async fn read(
    app: Arc<App>,
    headers: HeaderMap,
    uri: Uri,
    body: Body,
    raw: String,
    data: bool,
) -> Response {
    let Some(files) = app.attachments.clone() else {
        return not_found().await;
    };
    let (who, _) = match identify(&app, &headers, "GET", &uri, body).await {
        Ok(v) => v,
        Err(response) => return *response,
    };
    tokio::task::spawn_blocking(move || -> Result<Response, Error> {
        let id = id(&raw)?;
        if !data {
            return Ok(Json(files.describe(&id, &who)?).into_response());
        }
        let (offer, true) = files.metadata(&id, &who)? else {
            return Err(Error::Hidden);
        };
        let permit = files
            .gate
            .clone()
            .try_acquire_owned()
            .map_err(|_| Error::Offline)?;
        let invalid = || {
            let mut r = failure(Error::Range);
            if let Ok(v) = HeaderValue::from_str(&format!("bytes */{}", offer.bytes)) {
                r.headers_mut().insert(header::CONTENT_RANGE, v);
            }
            r
        };
        if headers.get_all(header::RANGE).iter().count() > 1 {
            return Ok(invalid());
        }
        let Ok(range) = headers.get(header::RANGE).map(|v| v.to_str()).transpose() else {
            return Ok(invalid());
        };
        let (buf, start, total) = match files.download(&id, &who, range) {
            Err(Error::Range) => return Ok(invalid()),
            result => result?,
        };
        let end = start + buf.len() as u64 - 1;
        let mut r = Bytes::from_owner(Transfer {
            bytes: buf,
            _permit: permit,
        })
        .into_response();
        r.headers_mut()
            .insert(header::ACCEPT_RANGES, HeaderValue::from_static("bytes"));
        r.headers_mut().insert(
            header::CONTENT_DISPOSITION,
            HeaderValue::from_static("attachment"),
        );
        if range.is_some() {
            *r.status_mut() = StatusCode::PARTIAL_CONTENT;
            let value = HeaderValue::from_str(&format!("bytes {start}-{end}/{total}"))
                .map_err(|_| Error::Range)?;
            r.headers_mut().insert(header::CONTENT_RANGE, value);
        }
        Ok(r)
    })
    .await
    .unwrap_or(Err(Error::Offline))
    .unwrap_or_else(failure)
}
pub(super) async fn metadata(
    State(app): State<Arc<App>>,
    Path(raw): Path<String>,
    headers: HeaderMap,
    uri: Uri,
    body: Body,
) -> Response {
    private(read(app, headers, uri, body, raw, false).await)
}
pub(super) async fn download(
    State(app): State<Arc<App>>,
    Path(raw): Path<String>,
    headers: HeaderMap,
    uri: Uri,
    body: Body,
) -> Response {
    private(read(app, headers, uri, body, raw, true).await)
}
pub(super) async fn upload(
    State(app): State<Arc<App>>,
    Path(raw): Path<String>,
    headers: HeaderMap,
    uri: Uri,
    body: Body,
) -> Response {
    let Some(files) = app.attachments.clone() else {
        return not_found().await;
    };
    let Ok(permit) = files.gate.clone().try_acquire_owned() else {
        return failure(Error::Offline);
    };
    let Ok(id) = id(&raw) else {
        return failure(Error::Hidden);
    };
    let mut scoped = (*app).clone();
    // Only this endpoint may carry a file. Keep the ordinary submit and
    // discovery limits unchanged. Signed requests cover the complete body.
    scoped.max_payload = files.config.max_file_bytes as usize;
    if headers
        .get(header::CONTENT_TYPE)
        .and_then(|s| s.to_str().ok())
        != Some("application/octet-stream")
    {
        return failure(Error::Invalid);
    }
    let (who, pending) = match identify(&scoped, &headers, "POST", &uri, body).await {
        Ok(v) => v,
        Err(response) => return *response,
    };
    let result = accept(files, id, who, pending, permit).await;
    private(result.unwrap_or_else(failure))
}

async fn accept(
    files: Arc<Files>,
    id: String,
    who: Credential,
    pending: auth::Pending,
    permit: OwnedSemaphorePermit,
) -> Result<Response, Error> {
    let check = files.clone();
    let requester = who.clone();
    let event = id.clone();
    let admission = tokio::task::spawn_blocking(move || check.admit(&event, &requester))
        .await
        .map_err(|_| Error::Offline)?;
    let offer = match admission {
        Ok(offer) => offer,
        Err(err) => {
            return Ok(pending
                .refuse(files.config.max_file_bytes as usize, failure(err))
                .await);
        }
    };
    let data = pending
        .bytes(offer.bytes as usize)
        .await
        .map_err(|_| Error::Invalid)?;
    let accepted = tokio::task::spawn_blocking(move || {
        let _permit = permit;
        files.upload(&id, &who, &data)
    })
    .await
    .map_err(|_| Error::Offline)??;
    Ok(Json(json!({"file":accepted,"ready":true})).into_response())
}
