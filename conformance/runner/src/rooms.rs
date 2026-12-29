use std::collections::HashSet;
use std::sync::atomic::{AtomicU64, Ordering};

use reqwest::StatusCode;
use reqwest::Url;
use reqwest::blocking::{Client, Response};
use reqwest::header::{ACCEPT, CONTENT_TYPE};
use serde_json::{Value, json};

use crate::{
    Case, MISSING_PEER, PROBLEM_SCHEMA, Party, Report, check_auth_response, check_page_value,
    check_receipt, endpoint_url, expect_problem, extended_targets, has_no_store, read_events,
    read_json, redact, result_case, secret_tokens, skip_ids, validate,
};

#[cfg(test)]
mod tests;

const ROOM_DESCRIPTOR_SCHEMA: &str = include_str!("../../../schemas/room-descriptor.schema.json");
const NOT_ADVERTISED: &str = "host does not advertise rooms.v1; optional extension was not tested";

static OP_SEQ: AtomicU64 = AtomicU64::new(1);

/// Ordered black-box conformance case identifiers for optional persistent rooms (`rooms.v1`).
pub const ROOMS_CASES: [&str; 7] = [
    "rooms.discovery",
    "rooms.create_and_idempotency",
    "rooms.isolation_non_member",
    "rooms.invite_decline_join_and_rename",
    "rooms.non_retroactive_history",
    "rooms.submit_isolation_and_validation",
    "rooms.archive_and_leave",
];

pub(crate) struct RoomsInput<'a> {
    pub client: &'a Client,
    pub world: &'a Value,
    pub discovery: &'a Url,
    pub events: &'a Url,
    pub submit: &'a Url,
    pub writer: Party<'a>,
    pub reader: Party<'a>,
    pub peer: Option<Party<'a>>,
}

/// Return true when the discovery world document advertises `rooms.v1`.
pub(crate) fn advertised(world: &Value) -> bool {
    world["capabilities"]
        .as_array()
        .is_some_and(|caps| caps.iter().any(|cap| cap == "rooms.v1"))
}

/// Run the standalone `rooms.v1` black-box suite against `discovery_url`.
pub fn run_rooms(
    discovery_url: &str,
    writer: (&str, &str),
    reader: (&str, &str),
    peer: Option<(&str, &str)>,
) -> Report {
    let (writer_id, writer_token) = writer;
    let (reader_id, reader_token) = reader;
    if writer_id.is_empty()
        || writer_token.is_empty()
        || reader_id.is_empty()
        || reader_token.is_empty()
        || writer_id == reader_id
        || writer_token == reader_token
    {
        return Report {
            cases: vec![Case::failed(
                "credential.input",
                "writer and reader need distinct nonempty principals and tokens",
            )],
            scope: "rooms-v1",
        };
    }
    if let Some((peer_id, peer_token)) = peer
        && (peer_id.is_empty()
            || peer_token.is_empty()
            || peer_id == writer_id
            || peer_id == reader_id
            || peer_token == writer_token
            || peer_token == reader_token)
    {
        return Report {
            cases: vec![Case::failed(
                "credential.input",
                "peer needs a nonempty principal and token, distinct from the writer and the reader",
            )],
            scope: "rooms-v1",
        };
    }
    let secrets = secret_tokens(writer_token, reader_token, peer);
    let mut cases = Vec::new();
    match extended_targets(discovery_url) {
        Ok((client, world, events, submit, discovery)) => {
            if !advertised(&world) {
                cases.extend(
                    ROOMS_CASES
                        .iter()
                        .map(|id| Case::skipped_optional(id, NOT_ADVERTISED)),
                );
            } else {
                let input = RoomsInput {
                    client: &client,
                    world: &world,
                    discovery: &discovery,
                    events: &events,
                    submit: &submit,
                    writer: Party {
                        principal: writer_id,
                        token: writer_token,
                    },
                    reader: Party {
                        principal: reader_id,
                        token: reader_token,
                    },
                    peer: peer.map(|(principal, token)| Party { principal, token }),
                };
                run(&input, &mut cases);
            }
        }
        Err(detail) => {
            cases.push(Case::failed(ROOMS_CASES[0], detail));
            skip_ids(
                &mut cases,
                &ROOMS_CASES[1..],
                "rooms discovery did not succeed",
            );
        }
    }
    let mut report = Report {
        cases,
        scope: "rooms-v1",
    };
    redact(&mut report, &secrets);
    report
}

pub(crate) fn run(input: &RoomsInput<'_>, cases: &mut Vec<Case>) {
    let rooms_url = match discovery_case(input) {
        Ok(url) => url,
        Err(detail) => {
            cases.push(Case::failed(ROOMS_CASES[0], detail));
            skip_ids(
                cases,
                &ROOMS_CASES[1..],
                "rooms endpoint discovery did not succeed",
            );
            return;
        }
    };
    cases.push(Case::passed(ROOMS_CASES[0]));

    let mut primary_room_id = None;
    match create_and_idempotency_case(input, &rooms_url) {
        Ok(room_id) => {
            primary_room_id = Some(room_id);
            cases.push(Case::passed(ROOMS_CASES[1]));
        }
        Err(detail) => cases.push(Case::failed(ROOMS_CASES[1], detail)),
    }

    if let Some(room_id) = primary_room_id.as_deref() {
        cases.push(result_case(
            ROOMS_CASES[2],
            isolation_non_member_case(input, &rooms_url, room_id),
        ));
        cases.push(result_case(
            ROOMS_CASES[3],
            invite_decline_join_and_rename_case(input, &rooms_url, room_id),
        ));
    } else {
        skip_ids(
            cases,
            &ROOMS_CASES[2..4],
            "initial room creation did not succeed",
        );
    }

    cases.push(result_case(
        ROOMS_CASES[4],
        non_retroactive_history_case(input, &rooms_url),
    ));
    cases.push(result_case(
        ROOMS_CASES[5],
        submit_isolation_and_validation_case(input, &rooms_url),
    ));
    cases.push(result_case(
        ROOMS_CASES[6],
        archive_and_leave_case(input, &rooms_url),
    ));
}

fn next_id(prefix: &str) -> String {
    let seq = OP_SEQ.fetch_add(1, Ordering::Relaxed);
    format!("{prefix}:{seq}")
}

fn room_item_url(rooms_url: &Url, room_id: &str) -> Result<Url, String> {
    let mut url = rooms_url.clone();
    {
        let mut segments = url
            .path_segments_mut()
            .map_err(|()| "rooms URL cannot hold path segments".to_owned())?;
        segments.pop_if_empty();
        segments.push(room_id);
    }
    Ok(url)
}

fn get_rooms_raw(client: &Client, url: &Url, token: Option<&str>) -> Result<Response, String> {
    let mut request = client.get(url.clone()).header(ACCEPT, "application/json");
    if let Some(token) = token {
        request = request.bearer_auth(token);
    }
    request
        .send()
        .map_err(|error| format!("rooms request failed: {error}"))
}

fn post_room_bytes(
    client: &Client,
    rooms_url: &Url,
    token: &str,
    content_type: &str,
    body: Vec<u8>,
) -> Result<Response, String> {
    client
        .post(rooms_url.clone())
        .header(CONTENT_TYPE, content_type)
        .header(ACCEPT, "application/json")
        .bearer_auth(token)
        .body(body)
        .send()
        .map_err(|error| format!("room operation request failed: {error}"))
}

fn post_room_json(
    client: &Client,
    rooms_url: &Url,
    token: &str,
    payload: &Value,
) -> Result<Response, String> {
    post_room_bytes(
        client,
        rooms_url,
        token,
        "application/json",
        payload.to_string().into_bytes(),
    )
}

fn check_room_descriptor(room: &Value) -> Result<(), String> {
    validate(ROOM_DESCRIPTOR_SCHEMA, room)?;
    let room_id = room["room_id"].as_str().ok_or("room_id must be a string")?;
    valid_room_id(room_id)
        .then_some(())
        .ok_or_else(|| format!("invalid room_id format: {room_id}"))
}

fn valid_room_id(room_id: &str) -> bool {
    let Some(hex) = room_id.strip_prefix("room:") else {
        return false;
    };
    hex.len() == 24
        && hex
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

fn read_room_list(response: Response) -> Result<Vec<Value>, String> {
    if response.status() != StatusCode::OK {
        return Err(format!("expected HTTP 200, got {}", response.status()));
    }
    if !has_no_store(&response) {
        return Err("rooms response is missing Cache-Control: no-store".to_owned());
    }
    let body = read_json(response, "application/json")?;
    let rooms = body["rooms"]
        .as_array()
        .ok_or("rooms listing body is missing 'rooms' array")?
        .clone();
    for room in &rooms {
        check_room_descriptor(room)?;
    }
    Ok(rooms)
}

fn read_room_detail(response: Response) -> Result<Value, String> {
    if response.status() != StatusCode::OK {
        return Err(format!("expected HTTP 200, got {}", response.status()));
    }
    if !has_no_store(&response) {
        return Err("room detail response is missing Cache-Control: no-store".to_owned());
    }
    let room = read_json(response, "application/json")?;
    check_room_descriptor(&room)?;
    Ok(room)
}

fn read_room_op_room(response: Response, expected_status: StatusCode) -> Result<Value, String> {
    if response.status() != expected_status {
        return Err(format!(
            "expected HTTP {expected_status}, got {}",
            response.status()
        ));
    }
    if !has_no_store(&response) {
        return Err("room operation response is missing Cache-Control: no-store".to_owned());
    }
    let body = read_json(response, "application/json")?;
    let room = body
        .get("room")
        .ok_or("room operation response is missing 'room'")?
        .clone();
    check_room_descriptor(&room)?;
    Ok(room)
}

fn check_room_flag_response(response: Response, room_id: &str, flag: &str) -> Result<(), String> {
    if response.status() != StatusCode::OK {
        return Err(format!("expected HTTP 200, got {}", response.status()));
    }
    if !has_no_store(&response) {
        return Err("room operation response is missing Cache-Control: no-store".to_owned());
    }
    let body = read_json(response, "application/json")?;
    if body["room_id"] != room_id || body[flag] != Value::Bool(true) {
        return Err(format!(
            "expected {flag}=true for room {room_id}, got {body}"
        ));
    }
    Ok(())
}

fn check_bad_room_request(
    response: Response,
    status: StatusCode,
    expected_code: &str,
) -> Result<(), String> {
    expect_problem(response, status, expected_code)
}

fn member_role<'a>(room: &'a Value, principal: &str) -> Option<&'a str> {
    room["members"].as_array().and_then(|members| {
        members.iter().find_map(|entry| {
            (entry["principal"].as_str() == Some(principal))
                .then(|| entry["role"].as_str())
                .flatten()
        })
    })
}

fn is_invited(room: &Value, principal: &str) -> bool {
    room["invited"]
        .as_array()
        .is_some_and(|invites| invites.iter().any(|entry| entry["principal"] == principal))
}

fn discovery_case(input: &RoomsInput<'_>) -> Result<Url, String> {
    if !advertised(input.world) {
        return Err("discovery world does not advertise rooms.v1".to_owned());
    }
    if input.world["history"]["visibility"] != "addressed" {
        return Err(format!(
            "rooms.v1 requires addressed world visibility, got {}",
            input.world["history"]["visibility"]
        ));
    }
    if input.world["authentication"]["rooms"] != "bearer" {
        return Err(format!(
            "world authentication.rooms must be 'bearer', got {}",
            input.world["authentication"]["rooms"]
        ));
    }
    let rooms_url = endpoint_url(input.discovery, input.world, "rooms")?;

    let unauth = get_rooms_raw(input.client, &rooms_url, None)?;
    check_auth_response(unauth)?;

    let reader_list = get_rooms_raw(input.client, &rooms_url, Some(input.reader.token))?;
    let _ = read_room_list(reader_list)?;

    let reader_post = post_room_json(
        input.client,
        &rooms_url,
        input.reader.token,
        &json!({
            "version": "0.1-draft",
            "type": "room.create",
            "id": next_id("op:rooms:ro"),
            "name": "Denied",
        }),
    )?;
    check_bad_room_request(reader_post, StatusCode::FORBIDDEN, "forbidden")?;

    let invalid_id_url = room_item_url(&rooms_url, "bad-room-id")?;
    let bad_get = get_rooms_raw(input.client, &invalid_id_url, Some(input.writer.token))?;
    check_bad_room_request(bad_get, StatusCode::NOT_FOUND, "not_found")?;

    let missing_url = room_item_url(&rooms_url, "room:000000000000000000000000")?;
    let missing_get = get_rooms_raw(input.client, &missing_url, Some(input.writer.token))?;
    check_bad_room_request(missing_get, StatusCode::NOT_FOUND, "not_found")?;

    Ok(rooms_url)
}

fn create_and_idempotency_case(input: &RoomsInput<'_>, rooms_url: &Url) -> Result<String, String> {
    let op_id = next_id("op:rooms:create");
    let create_op = json!({
        "version": "0.1-draft",
        "type": "room.create",
        "id": op_id,
        "name": "Studio",
        "description": "Persistent conformance room",
        "history_visibility": "addressed_at_send_time",
    });
    let created = read_room_op_room(
        post_room_json(input.client, rooms_url, input.writer.token, &create_op)?,
        StatusCode::CREATED,
    )?;
    let room_id = created["room_id"]
        .as_str()
        .ok_or("created room is missing room_id")?
        .to_owned();
    if created["world"] != input.world["id"]
        || created["name"] != "Studio"
        || created["description"] != "Persistent conformance room"
        || created["history_visibility"] != "addressed_at_send_time"
        || created["archived"] != Value::Bool(false)
        || created["revision"] != json!(1)
        || created["created_by"] != input.writer.principal
        || member_role(&created, input.writer.principal) != Some("steward")
    {
        return Err(format!("created room descriptor mismatch: {created}"));
    }

    let replayed = read_room_op_room(
        post_room_json(input.client, rooms_url, input.writer.token, &create_op)?,
        StatusCode::CREATED,
    )?;
    if replayed != created {
        return Err("idempotent retry returned a different room descriptor".to_owned());
    }

    let mut conflict = create_op.clone();
    conflict["name"] = json!("Studio Conflict");
    let conflict_resp = post_room_json(input.client, rooms_url, input.writer.token, &conflict)?;
    check_bad_room_request(conflict_resp, StatusCode::CONFLICT, "id_conflict")?;

    let list = read_room_list(get_rooms_raw(
        input.client,
        rooms_url,
        Some(input.writer.token),
    )?)?;
    if !list.iter().any(|entry| entry["room_id"] == room_id) {
        return Err(format!("writer listing omitted created room {room_id}"));
    }

    let detail_url = room_item_url(rooms_url, &room_id)?;
    let detail = read_room_detail(get_rooms_raw(
        input.client,
        &detail_url,
        Some(input.writer.token),
    )?)?;
    if detail != created {
        return Err("GET /rooms/{room_id} did not match created descriptor".to_owned());
    }

    let wrong_media = post_room_bytes(
        input.client,
        rooms_url,
        input.writer.token,
        "text/plain",
        create_op.to_string().into_bytes(),
    )?;
    check_bad_room_request(
        wrong_media,
        StatusCode::UNSUPPORTED_MEDIA_TYPE,
        "unsupported_media_type",
    )?;

    let dup_key_body = format!(
        r#"{{"version":"0.1-draft","type":"room.create","id":"{}","name":"A","name":"B"}}"#,
        next_id("op:rooms:dupkey")
    );
    let dup_resp = post_room_bytes(
        input.client,
        rooms_url,
        input.writer.token,
        "application/json",
        dup_key_body.into_bytes(),
    )?;
    check_bad_room_request(dup_resp, StatusCode::BAD_REQUEST, "malformed_json")?;

    let wrong_version = post_room_json(
        input.client,
        rooms_url,
        input.writer.token,
        &json!({
            "version": "2.0",
            "type": "room.create",
            "id": next_id("op:rooms:ver"),
            "name": "Wrong Version",
        }),
    )?;
    check_bad_room_request(
        wrong_version,
        StatusCode::BAD_REQUEST,
        "unsupported_version",
    )?;

    let blank_name = post_room_json(
        input.client,
        rooms_url,
        input.writer.token,
        &json!({
            "version": "0.1-draft",
            "type": "room.create",
            "id": next_id("op:rooms:blank"),
            "name": "   ",
        }),
    )?;
    check_bad_room_request(blank_name, StatusCode::BAD_REQUEST, "invalid_record")?;

    Ok(room_id)
}

fn isolation_non_member_case(
    input: &RoomsInput<'_>,
    rooms_url: &Url,
    room_id: &str,
) -> Result<(), String> {
    let detail_url = room_item_url(rooms_url, room_id)?;

    let reader_list = read_room_list(get_rooms_raw(
        input.client,
        rooms_url,
        Some(input.reader.token),
    )?)?;
    if reader_list.iter().any(|entry| entry["room_id"] == room_id) {
        return Err("non-member reader listing leaked private room".to_owned());
    }
    let reader_detail = get_rooms_raw(input.client, &detail_url, Some(input.reader.token))?;
    check_bad_room_request(reader_detail, StatusCode::NOT_FOUND, "not_found")?;

    let reader_op = post_room_json(
        input.client,
        rooms_url,
        input.reader.token,
        &json!({
            "version": "0.1-draft",
            "type": "room.rename",
            "id": next_id("op:rooms:roren"),
            "room_id": room_id,
            "name": "Nope",
        }),
    )?;
    check_bad_room_request(reader_op, StatusCode::FORBIDDEN, "forbidden")?;

    if let Some(peer) = input.peer {
        let peer_list = read_room_list(get_rooms_raw(input.client, rooms_url, Some(peer.token))?)?;
        if peer_list.iter().any(|entry| entry["room_id"] == room_id) {
            return Err("non-member peer listing leaked private room".to_owned());
        }
        let peer_detail = get_rooms_raw(input.client, &detail_url, Some(peer.token))?;
        check_bad_room_request(peer_detail, StatusCode::NOT_FOUND, "not_found")?;

        let uninvited_join = post_room_json(
            input.client,
            rooms_url,
            peer.token,
            &json!({
                "version": "0.1-draft",
                "type": "room.member_state",
                "id": next_id("op:rooms:noinvjoin"),
                "room_id": room_id,
                "state": "joined",
            }),
        )?;
        check_bad_room_request(uninvited_join, StatusCode::NOT_FOUND, "not_found")?;

        let uninvited_decline = post_room_json(
            input.client,
            rooms_url,
            peer.token,
            &json!({
                "version": "0.1-draft",
                "type": "room.decline",
                "id": next_id("op:rooms:noinvdec"),
                "room_id": room_id,
            }),
        )?;
        check_bad_room_request(uninvited_decline, StatusCode::NOT_FOUND, "not_found")?;

        let non_member_leave = post_room_json(
            input.client,
            rooms_url,
            peer.token,
            &json!({
                "version": "0.1-draft",
                "type": "room.leave",
                "id": next_id("op:rooms:nmlv"),
                "room_id": room_id,
            }),
        )?;
        check_bad_room_request(non_member_leave, StatusCode::NOT_FOUND, "not_found")?;
    }

    Ok(())
}

fn invite_decline_join_and_rename_case(
    input: &RoomsInput<'_>,
    rooms_url: &Url,
    room_id: &str,
) -> Result<(), String> {
    let peer = input.peer.ok_or(MISSING_PEER)?;
    let detail_url = room_item_url(rooms_url, room_id)?;

    let invited = read_room_op_room(
        post_room_json(
            input.client,
            rooms_url,
            input.writer.token,
            &json!({
                "version": "0.1-draft",
                "type": "room.invite",
                "id": next_id("op:rooms:inv1"),
                "room_id": room_id,
                "target_principal": peer.principal,
            }),
        )?,
        StatusCode::OK,
    )?;
    if !is_invited(&invited, peer.principal) || member_role(&invited, peer.principal).is_some() {
        return Err(format!(
            "invite did not leave peer in invited list only: {invited}"
        ));
    }

    let peer_list = read_room_list(get_rooms_raw(input.client, rooms_url, Some(peer.token))?)?;
    if !peer_list.iter().any(|entry| entry["room_id"] == room_id) {
        return Err("invited peer did not see room in GET /rooms".to_owned());
    }
    let peer_detail =
        read_room_detail(get_rooms_raw(input.client, &detail_url, Some(peer.token))?)?;
    if !is_invited(&peer_detail, peer.principal) {
        return Err("invited peer GET /rooms/{room_id} did not surface invitation".to_owned());
    }

    let invited_rename = post_room_json(
        input.client,
        rooms_url,
        peer.token,
        &json!({
            "version": "0.1-draft",
            "type": "room.rename",
            "id": next_id("op:rooms:invren"),
            "room_id": room_id,
            "name": "Unauthorized",
        }),
    )?;
    check_bad_room_request(invited_rename, StatusCode::FORBIDDEN, "forbidden")?;

    let invited_leave = post_room_json(
        input.client,
        rooms_url,
        peer.token,
        &json!({
            "version": "0.1-draft",
            "type": "room.leave",
            "id": next_id("op:rooms:invlv"),
            "room_id": room_id,
        }),
    )?;
    check_bad_room_request(invited_leave, StatusCode::CONFLICT, "not_a_member")?;

    let other_decline = post_room_json(
        input.client,
        rooms_url,
        peer.token,
        &json!({
            "version": "0.1-draft",
            "type": "room.decline",
            "id": next_id("op:rooms:otherdec"),
            "room_id": room_id,
            "target_principal": input.writer.principal,
        }),
    )?;
    check_bad_room_request(other_decline, StatusCode::FORBIDDEN, "forbidden")?;

    check_room_flag_response(
        post_room_json(
            input.client,
            rooms_url,
            peer.token,
            &json!({
                "version": "0.1-draft",
                "type": "room.decline",
                "id": next_id("op:rooms:dec"),
                "room_id": room_id,
            }),
        )?,
        room_id,
        "declined",
    )?;
    check_bad_room_request(
        get_rooms_raw(input.client, &detail_url, Some(peer.token))?,
        StatusCode::NOT_FOUND,
        "not_found",
    )?;

    let _ = read_room_op_room(
        post_room_json(
            input.client,
            rooms_url,
            input.writer.token,
            &json!({
                "version": "0.1-draft",
                "type": "room.invite",
                "id": next_id("op:rooms:inv2"),
                "room_id": room_id,
                "target_principal": peer.principal,
            }),
        )?,
        StatusCode::OK,
    )?;
    let joined = read_room_op_room(
        post_room_json(
            input.client,
            rooms_url,
            peer.token,
            &json!({
                "version": "0.1-draft",
                "type": "room.member_state",
                "id": next_id("op:rooms:join"),
                "room_id": room_id,
                "state": "joined",
            }),
        )?,
        StatusCode::OK,
    )?;
    if member_role(&joined, peer.principal) != Some("member") || is_invited(&joined, peer.principal)
    {
        return Err(format!("join state mismatch: {joined}"));
    }

    let member_decline = post_room_json(
        input.client,
        rooms_url,
        peer.token,
        &json!({
            "version": "0.1-draft",
            "type": "room.decline",
            "id": next_id("op:rooms:memdec"),
            "room_id": room_id,
        }),
    )?;
    check_bad_room_request(member_decline, StatusCode::CONFLICT, "not_invited")?;

    let member_rename = post_room_json(
        input.client,
        rooms_url,
        peer.token,
        &json!({
            "version": "0.1-draft",
            "type": "room.rename",
            "id": next_id("op:rooms:memren"),
            "room_id": room_id,
            "name": "Unauthorized Member Rename",
        }),
    )?;
    check_bad_room_request(member_rename, StatusCode::FORBIDDEN, "forbidden")?;

    let promoted = read_room_op_room(
        post_room_json(
            input.client,
            rooms_url,
            input.writer.token,
            &json!({
                "version": "0.1-draft",
                "type": "room.member_state",
                "id": next_id("op:rooms:promo"),
                "room_id": room_id,
                "state": "role_updated",
                "target_principal": peer.principal,
                "role": "steward",
            }),
        )?,
        StatusCode::OK,
    )?;
    if member_role(&promoted, peer.principal) != Some("steward") {
        return Err(format!("role promotion did not stick: {promoted}"));
    }

    let renamed = read_room_op_room(
        post_room_json(
            input.client,
            rooms_url,
            peer.token,
            &json!({
                "version": "0.1-draft",
                "type": "room.rename",
                "id": next_id("op:rooms:ren"),
                "room_id": room_id,
                "name": "Lantern Studio",
            }),
        )?,
        StatusCode::OK,
    )?;
    let promoted_rev = promoted["revision"].as_u64().unwrap_or(0);
    let renamed_rev = renamed["revision"].as_u64().unwrap_or(0);
    if renamed["room_id"] != room_id
        || renamed["name"] != "Lantern Studio"
        || renamed_rev <= promoted_rev
    {
        return Err(format!("room rename mismatch: {renamed}"));
    }

    let refreshed = read_room_detail(get_rooms_raw(
        input.client,
        &detail_url,
        Some(input.writer.token),
    )?)?;
    if refreshed["room_id"] != room_id || refreshed["name"] != "Lantern Studio" {
        return Err(format!("writer did not observe room rename: {refreshed}"));
    }

    let _ = read_room_op_room(
        post_room_json(
            input.client,
            rooms_url,
            input.writer.token,
            &json!({
                "version": "0.1-draft",
                "type": "room.member_state",
                "id": next_id("op:rooms:demote"),
                "room_id": room_id,
                "state": "role_updated",
                "target_principal": peer.principal,
                "role": "member",
            }),
        )?,
        StatusCode::OK,
    )?;

    Ok(())
}

fn submit_room_message(
    input: &RoomsInput<'_>,
    msg_id: &str,
    room_id: &str,
    to: &[&str],
    text: &str,
) -> Result<(), String> {
    let world_id = input.world["id"].as_str().expect("validated world ID");
    let body = json!({
        "protocol_version": "0.1-draft",
        "type": "message",
        "id": msg_id,
        "world": world_id,
        "from": input.writer.principal,
        "to": to,
        "body": {
            "text": text,
            "room_id": room_id,
            "topic": room_id,
        }
    });
    let response = input
        .client
        .post(input.submit.clone())
        .header(CONTENT_TYPE, "application/json")
        .bearer_auth(input.writer.token)
        .body(body.to_string().into_bytes())
        .send()
        .map_err(|error| format!("room message submit failed: {error}"))?;
    let _ = check_receipt(response, world_id, msg_id)?;
    Ok(())
}

fn visible_message_ids(
    client: &Client,
    events_url: &Url,
    world_id: &str,
    token: &str,
) -> Result<HashSet<String>, String> {
    let mut ids = HashSet::new();
    let mut after: Option<String> = None;
    for _ in 0..256 {
        let resp = read_events(client, events_url, token, after.as_deref())?;
        let page = check_page_value(resp, world_id)?;
        let batch = page["events"]
            .as_array()
            .ok_or("event page missing events array")?;
        for event in batch {
            if let Some(id) = event["body"]["message"]["id"].as_str() {
                ids.insert(id.to_owned());
            }
        }
        let has_more = page["has_more"].as_bool().unwrap_or(false);
        let next = page["next_cursor"].as_str().map(str::to_owned);
        if batch.is_empty() && !has_more {
            break;
        }
        if !has_more {
            break;
        }
        match next {
            Some(cursor) if !cursor.is_empty() && after.as_deref() != Some(cursor.as_str()) => {
                after = Some(cursor);
            }
            _ => break,
        }
    }
    Ok(ids)
}

fn non_retroactive_history_case(input: &RoomsInput<'_>, rooms_url: &Url) -> Result<(), String> {
    let peer = input.peer.ok_or(MISSING_PEER)?;
    let world_id = input.world["id"].as_str().expect("validated world ID");

    let room = read_room_op_room(
        post_room_json(
            input.client,
            rooms_url,
            input.writer.token,
            &json!({
                "version": "0.1-draft",
                "type": "room.create",
                "id": next_id("op:rooms:hist:c"),
                "name": "History Isolation Room",
                "history_visibility": "addressed_at_send_time",
            }),
        )?,
        StatusCode::CREATED,
    )?;
    let room_id = room["room_id"]
        .as_str()
        .ok_or("history room missing room_id")?
        .to_owned();

    let pre_join_id = next_id("msg:rooms:pre-join");
    submit_room_message(
        input,
        &pre_join_id,
        &room_id,
        &[input.writer.principal],
        "Sent before peer joined",
    )?;

    let _ = read_room_op_room(
        post_room_json(
            input.client,
            rooms_url,
            input.writer.token,
            &json!({
                "version": "0.1-draft",
                "type": "room.invite",
                "id": next_id("op:rooms:hist:inv"),
                "room_id": room_id,
                "target_principal": peer.principal,
            }),
        )?,
        StatusCode::OK,
    )?;
    let _ = read_room_op_room(
        post_room_json(
            input.client,
            rooms_url,
            peer.token,
            &json!({
                "version": "0.1-draft",
                "type": "room.member_state",
                "id": next_id("op:rooms:hist:join"),
                "room_id": room_id,
                "state": "joined",
            }),
        )?,
        StatusCode::OK,
    )?;

    let peer_after_join = visible_message_ids(input.client, input.events, world_id, peer.token)?;
    if peer_after_join.contains(&pre_join_id) {
        return Err("peer saw pre-join room message despite addressed_at_send_time".to_owned());
    }

    let post_join_id = next_id("msg:rooms:post-join");
    submit_room_message(
        input,
        &post_join_id,
        &room_id,
        &[input.writer.principal, peer.principal],
        "Sent while peer is a member",
    )?;

    let peer_while_member = visible_message_ids(input.client, input.events, world_id, peer.token)?;
    if !peer_while_member.contains(&post_join_id) || peer_while_member.contains(&pre_join_id) {
        return Err(
            "joined peer did not see post-join room message or saw pre-join message".to_owned(),
        );
    }

    check_room_flag_response(
        post_room_json(
            input.client,
            rooms_url,
            peer.token,
            &json!({
                "version": "0.1-draft",
                "type": "room.leave",
                "id": next_id("op:rooms:hist:leave"),
                "room_id": room_id,
            }),
        )?,
        &room_id,
        "left",
    )?;
    let detail_url = room_item_url(rooms_url, &room_id)?;
    check_bad_room_request(
        get_rooms_raw(input.client, &detail_url, Some(peer.token))?,
        StatusCode::NOT_FOUND,
        "not_found",
    )?;

    let post_leave_id = next_id("msg:rooms:post-leave");
    submit_room_message(
        input,
        &post_leave_id,
        &room_id,
        &[input.writer.principal],
        "Sent after peer left",
    )?;

    let peer_after_leave = visible_message_ids(input.client, input.events, world_id, peer.token)?;
    if !peer_after_leave.contains(&post_join_id)
        || peer_after_leave.contains(&pre_join_id)
        || peer_after_leave.contains(&post_leave_id)
    {
        return Err("peer event visibility leaked outside membership window".to_owned());
    }

    let writer_seen =
        visible_message_ids(input.client, input.events, world_id, input.writer.token)?;
    for expected in [&pre_join_id, &post_join_id, &post_leave_id] {
        if !writer_seen.contains(expected) {
            return Err(format!("writer events omitted {expected}"));
        }
    }

    let reader_seen =
        visible_message_ids(input.client, input.events, world_id, input.reader.token)?;
    for forbidden in [&pre_join_id, &post_join_id, &post_leave_id] {
        if reader_seen.contains(forbidden) {
            return Err(format!(
                "non-member reader observed room message {forbidden}"
            ));
        }
    }

    Ok(())
}

fn submit_isolation_and_validation_case(
    input: &RoomsInput<'_>,
    rooms_url: &Url,
) -> Result<(), String> {
    let world_id = input.world["id"].as_str().expect("validated world ID");
    let room_op_on_submit = json!({
        "protocol_version": "0.1-draft",
        "type": "room.create",
        "id": next_id("op:rooms:on-submit"),
        "world": world_id,
        "from": input.writer.principal,
        "to": [input.writer.principal],
        "body": {"name": "Wrong Endpoint"},
    });
    let submit_resp = input
        .client
        .post(input.submit.clone())
        .header(CONTENT_TYPE, "application/json")
        .bearer_auth(input.writer.token)
        .body(room_op_on_submit.to_string().into_bytes())
        .send()
        .map_err(|error| format!("submit request failed: {error}"))?;
    expect_problem(
        submit_resp,
        StatusCode::UNPROCESSABLE_ENTITY,
        "unsupported_record_type",
    )?;

    let bad_vis = post_room_json(
        input.client,
        rooms_url,
        input.writer.token,
        &json!({
            "version": "0.1-draft",
            "type": "room.create",
            "id": next_id("op:rooms:badvis"),
            "name": "Bad Vis",
            "history_visibility": "retroactive",
        }),
    )?;
    check_bad_room_request(bad_vis, StatusCode::BAD_REQUEST, "invalid_record")?;

    let bad_id = post_room_json(
        input.client,
        rooms_url,
        input.writer.token,
        &json!({
            "version": "0.1-draft",
            "type": "room.rename",
            "id": next_id("op:rooms:badid"),
            "room_id": "not-a-room",
            "name": "Still Bad",
        }),
    )?;
    check_bad_room_request(bad_id, StatusCode::BAD_REQUEST, "invalid_record")?;

    let unknown_room = post_room_json(
        input.client,
        rooms_url,
        input.writer.token,
        &json!({
            "version": "0.1-draft",
            "type": "room.rename",
            "id": next_id("op:rooms:missing"),
            "room_id": "room:000000000000000000000000",
            "name": "Missing",
        }),
    )?;
    check_bad_room_request(unknown_room, StatusCode::NOT_FOUND, "not_found")?;

    Ok(())
}

fn archive_and_leave_case(input: &RoomsInput<'_>, rooms_url: &Url) -> Result<(), String> {
    let created = read_room_op_room(
        post_room_json(
            input.client,
            rooms_url,
            input.writer.token,
            &json!({
                "version": "0.1-draft",
                "type": "room.create",
                "id": next_id("op:rooms:arch:c"),
                "name": "Archive Room",
            }),
        )?,
        StatusCode::CREATED,
    )?;
    let room_id = created["room_id"]
        .as_str()
        .ok_or("archive room missing room_id")?
        .to_owned();

    if let Some(peer) = input.peer {
        let _ = read_room_op_room(
            post_room_json(
                input.client,
                rooms_url,
                input.writer.token,
                &json!({
                    "version": "0.1-draft",
                    "type": "room.invite",
                    "id": next_id("op:rooms:arch:inv"),
                    "room_id": room_id,
                    "target_principal": peer.principal,
                }),
            )?,
            StatusCode::OK,
        )?;
        let _ = read_room_op_room(
            post_room_json(
                input.client,
                rooms_url,
                peer.token,
                &json!({
                    "version": "0.1-draft",
                    "type": "room.member_state",
                    "id": next_id("op:rooms:arch:join"),
                    "room_id": room_id,
                    "state": "joined",
                }),
            )?,
            StatusCode::OK,
        )?;
    }

    let archived = read_room_op_room(
        post_room_json(
            input.client,
            rooms_url,
            input.writer.token,
            &json!({
                "version": "0.1-draft",
                "type": "room.archive",
                "id": next_id("op:rooms:arch:freeze"),
                "room_id": room_id,
            }),
        )?,
        StatusCode::OK,
    )?;
    if archived["archived"] != Value::Bool(true) {
        return Err(format!(
            "room.archive did not set archived=true: {archived}"
        ));
    }

    let rename_archived = post_room_json(
        input.client,
        rooms_url,
        input.writer.token,
        &json!({
            "version": "0.1-draft",
            "type": "room.rename",
            "id": next_id("op:rooms:arch:ren"),
            "room_id": room_id,
            "name": "Frozen",
        }),
    )?;
    check_bad_room_request(rename_archived, StatusCode::CONFLICT, "room_archived")?;

    let invite_target = input
        .peer
        .map(|party| party.principal)
        .unwrap_or(input.reader.principal);
    let invite_archived = post_room_json(
        input.client,
        rooms_url,
        input.writer.token,
        &json!({
            "version": "0.1-draft",
            "type": "room.invite",
            "id": next_id("op:rooms:arch:inva"),
            "room_id": room_id,
            "target_principal": invite_target,
        }),
    )?;
    check_bad_room_request(invite_archived, StatusCode::CONFLICT, "room_archived")?;

    let detail_url = room_item_url(rooms_url, &room_id)?;
    if let Some(peer) = input.peer {
        check_room_flag_response(
            post_room_json(
                input.client,
                rooms_url,
                peer.token,
                &json!({
                    "version": "0.1-draft",
                    "type": "room.leave",
                    "id": next_id("op:rooms:arch:plv"),
                    "room_id": room_id,
                }),
            )?,
            &room_id,
            "left",
        )?;
        check_bad_room_request(
            get_rooms_raw(input.client, &detail_url, Some(peer.token))?,
            StatusCode::NOT_FOUND,
            "not_found",
        )?;
    }

    check_room_flag_response(
        post_room_json(
            input.client,
            rooms_url,
            input.writer.token,
            &json!({
                "version": "0.1-draft",
                "type": "room.leave",
                "id": next_id("op:rooms:arch:wlv"),
                "room_id": room_id,
            }),
        )?,
        &room_id,
        "left",
    )?;
    check_bad_room_request(
        get_rooms_raw(input.client, &detail_url, Some(input.writer.token))?,
        StatusCode::NOT_FOUND,
        "not_found",
    )?;

    // Ensure PROBLEM_SCHEMA stays exercised in case callers inspect helper errors.
    let _ = PROBLEM_SCHEMA;
    Ok(())
}
