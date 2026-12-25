//! HTTP handlers for optional persistent rooms (`rooms.v1`, `#678`).

use super::*;
use crate::store::rooms::RoomOpError;
use crate::validate::{exact_integers, room_operation_error};

fn rooms_disabled() -> Response {
    problem(StatusCode::NOT_FOUND, "not_found", "Not found")
}

pub(super) async fn list_rooms(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    uri: Uri,
    body: Body,
) -> Response {
    if !app.enable_rooms {
        return refuse_unread(body, app.max_payload, rooms_disabled()).await;
    }
    let (credential, pending) = match identify(&app, &headers, "GET", &uri, body).await {
        Ok(v) => v,
        Err(response) => return *response,
    };
    if !credential.read {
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
    let world = app.world_id.clone();
    let principal = credential.principal.clone();
    let store = app.store.clone();
    match tokio::task::spawn_blocking(move || store.list_rooms_for(&world, &principal)).await {
        Ok(Ok(rooms)) => json_no_store(StatusCode::OK, json!({ "rooms": rooms })),
        Ok(Err(_)) | Err(_) => problem(
            StatusCode::INTERNAL_SERVER_ERROR,
            "storage_failed",
            "Rooms could not be loaded",
        ),
    }
}

pub(super) async fn get_room(
    State(app): State<Arc<App>>,
    Path(room_id): Path<String>,
    headers: HeaderMap,
    uri: Uri,
    body: Body,
) -> Response {
    if !app.enable_rooms {
        return refuse_unread(body, app.max_payload, rooms_disabled()).await;
    }
    let (credential, pending) = match identify(&app, &headers, "GET", &uri, body).await {
        Ok(v) => v,
        Err(response) => return *response,
    };
    if !credential.read {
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
    let world = app.world_id.clone();
    let principal = credential.principal.clone();
    let store = app.store.clone();
    match tokio::task::spawn_blocking(move || store.get_room_for(&world, &room_id, &principal))
        .await
    {
        Ok(Ok(Some(room))) => json_no_store(StatusCode::OK, json!(room)),
        Ok(Ok(None)) => problem(StatusCode::NOT_FOUND, "not_found", "Room not found"),
        Ok(Err(_)) | Err(_) => problem(
            StatusCode::INTERNAL_SERVER_ERROR,
            "storage_failed",
            "Room could not be loaded",
        ),
    }
}

pub(super) async fn operate(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    uri: Uri,
    body: Body,
) -> Response {
    if !app.enable_rooms {
        return refuse_unread(body, app.max_payload, rooms_disabled()).await;
    }
    let (credential, pending) = match identify(&app, &headers, "POST", &uri, body).await {
        Ok(v) => v,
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
    let Some(record) = parse_unique_json(&bytes) else {
        return problem(
            StatusCode::BAD_REQUEST,
            "malformed_json",
            "JSON could not be parsed",
        );
    };
    if !within_depth(&record, MAX_RECORD_DEPTH) || !exact_integers(&bytes) {
        return problem(
            StatusCode::BAD_REQUEST,
            "invalid_record",
            "Invalid room operation",
        );
    }
    if let Err((status, code, title)) = room_operation_error(&record, &credential.principal) {
        return problem(status, code, title);
    }
    let body_sha256 = crate::merkle::encode_hex(&crate::merkle::sha256_bytes(&bytes));
    let Some(now_iso) = crate::store::unix_to_rfc3339((app.clock)()) else {
        return problem(
            StatusCode::INTERNAL_SERVER_ERROR,
            "storage_failed",
            "Clock conversion failed",
        );
    };
    let world = app.world_id.clone();
    let actor = credential.principal.clone();
    let store = app.store.clone();
    match tokio::task::spawn_blocking(move || {
        store.apply_room_operation(&world, &actor, &record, &body_sha256, &now_iso)
    })
    .await
    {
        Ok(Ok((status_code, response_value))) => {
            let status = StatusCode::from_u16(status_code).unwrap_or(StatusCode::OK);
            json_no_store(status, response_value)
        }
        Ok(Err(RoomOpError::NotFound)) => {
            problem(StatusCode::NOT_FOUND, "not_found", "Room not found")
        }
        Ok(Err(RoomOpError::Forbidden(title))) => {
            problem(StatusCode::FORBIDDEN, "forbidden", title)
        }
        Ok(Err(RoomOpError::Conflict(code, title))) => problem(StatusCode::CONFLICT, code, title),
        Ok(Err(RoomOpError::Storage)) | Err(_) => problem(
            StatusCode::INTERNAL_SERVER_ERROR,
            "storage_failed",
            "Room operation could not be stored",
        ),
    }
}
