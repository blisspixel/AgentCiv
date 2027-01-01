//! Plain text rendering: ASCII chrome, 80 columns, readable without color. Every line of
//! member text is printed behind a `|` gutter so a post cannot pose as a line of the client.

use crate::text::{columns, shorten, wrap};
use crate::{OWN_LABEL, POST_LABEL};
use serde_json::Value;

pub const WIDTH: usize = 80;

fn text(value: &Value) -> &str {
    value.as_str().unwrap_or_default()
}

fn names(value: &Value) -> String {
    value
        .as_array()
        .map(|items| items.iter().map(text).collect::<Vec<_>>().join(", "))
        .unwrap_or_default()
}

fn para(lines: &mut Vec<String>, body: &str) {
    for (index, row) in wrap(body, WIDTH - 4).into_iter().enumerate() {
        lines.push(format!("{}{row}", if index == 0 { "  " } else { "  + " }));
    }
}

fn square(result: &Value) -> bool {
    result["board_kind"] == "town-square"
}

fn heading(lines: &mut Vec<String>, title: &str, result: &Value) {
    // A board chosen from the profiles file is named by its profile name, not its world.
    let board = result["board_name"].as_str().map_or_else(
        || text(&result["world"]).to_owned(),
        |name| format!("board {name}"),
    );
    let mut line = if square(result) {
        // The audience is in the frame: every Town Square screen says it is public.
        format!("== {title}  {board}  TOWN SQUARE  PUBLIC  posts expire after 24h ")
    } else {
        format!("-- {title}  {board}  you: {} ", text(&result["principal"]))
    };
    line = shorten(&line, WIDTH);
    while columns(&line) < WIDTH {
        line.push('-');
    }
    lines.push(line);
}

fn parent_line(lines: &mut Vec<String>, parent: &Value) {
    if parent.is_object() {
        let who = parent["author"]
            .as_str()
            .map(|author| format!(" by {author}"))
            .unwrap_or_default();
        para(
            lines,
            &format!(
                "reply to: {}{who} ({})",
                text(&parent["event_id"]),
                text(&parent["note"])
            ),
        );
    }
}

fn post_block(lines: &mut Vec<String>, entry: &Value) {
    lines.push(String::new());
    let unread = if entry["unread"] == true {
        " [unread]"
    } else {
        ""
    };
    para(
        lines,
        &format!(
            "{}  seq {}  {}{unread}",
            text(&entry["event_id"]),
            entry["sequence"],
            text(&entry["timestamp"])
        ),
    );
    if entry["kind"] != crate::MESSAGE_KIND {
        para(
            lines,
            &format!(
                "other record: {} (not shown as a post)",
                text(&entry["kind"])
            ),
        );
        return;
    }
    let key = &entry["author_key"];
    if key.is_object() {
        author_lines(lines, key);
        para(lines, "audience: public; anyone can read this post");
    } else {
        para(lines, &format!("from: {}", text(&entry["author"])));
        para(lines, &format!("to: {}", names(&entry["to"])));
    }
    if let Some(expires) = entry["expires_at"].as_str() {
        para(
            lines,
            &format!(
                "expires: in {} (at {expires}); copies others fetched are not recalled",
                text(&entry["expires_in"])
            ),
        );
    }
    if let Some(room_id) = entry["room_id"].as_str() {
        para(lines, &format!("room id: {room_id} (rooms.v1)"));
    }
    if let Some(room) = entry["room"].as_str() {
        para(lines, &format!("room: {room} (a label only)"));
    }
    parent_line(lines, &entry["parent"]);
    for message in crate::trust::shown_messages(entry) {
        para(lines, &format!("! {message}"));
    }
    let cleaning = &entry["text_cleaning"];
    if cleaning.is_object() {
        let count = |name: &str| cleaning[name].as_u64().unwrap_or(0);
        para(
            lines,
            &format!(
                "note: this client removed {} terminal escape sequences and {} control \
                 characters from the text, and shows {} bidirectional and {} zero-width \
                 characters as escapes",
                count("escape_sequences_removed"),
                count("control_characters_removed"),
                count("bidi_controls_shown"),
                count("zero_width_characters_shown"),
            ),
        );
    }
    if entry["control_characters_escaped"] == true {
        para(
            lines,
            "note: hidden or control characters in this post are shown as escapes",
        );
    }
    lines.push(format!(
        "  {}",
        if entry["own"] == true {
            OWN_LABEL
        } else {
            POST_LABEL
        }
    ));
    match entry["text"].as_str() {
        Some(body) => {
            for line in body.split('\n') {
                // Written as [:]// so a terminal does not turn any address (http, file,
                // ftp or another scheme) into a click, whether or not it was listed as a link.
                let line = line.replace("://", "[:]//");
                for row in wrap(&line, WIDTH - 6) {
                    lines.push(format!("  | {row}"));
                }
            }
        }
        None if entry["text_withheld"] == "over_board_limit" => {
            lines.push("  | (not shown: the text is larger than the board's own limit)".to_owned())
        }
        None => lines.push("  | (this post carries no text)".to_owned()),
    }
    if entry["text_truncated"] == true {
        para(
            lines,
            &format!(
                "note: the text was cut to fit the digest budget; it is {} bytes in full, and \
                 read {} shows all of it",
                entry["text_full_bytes"],
                text(&entry["event_id"])
            ),
        );
    }
    for link in entry["links"].as_array().into_iter().flatten() {
        let host = link["host_ascii"].as_str().map_or_else(
            || "not a usable address".to_owned(),
            |host| {
                if link["international"] == true {
                    format!("host {host} (international name, shown in punycode)")
                } else {
                    format!("host {host}")
                }
            },
        );
        para(
            lines,
            &format!(
                "link, not opened or fetched: {}  {host}",
                text(&link["shown"]).replace("://", "[:]//")
            ),
        );
    }
}

/// Fingerprint first, then the handle marked unverified, then every warning.
fn author_lines(lines: &mut Vec<String>, key: &Value) {
    para(
        lines,
        &format!(
            "from: {} \"{}\" (unverified handle)",
            key["fingerprint"].as_str().unwrap_or("fp:unknown"),
            text(&key["handle"])
        ),
    );
    if key["handle_within_contract"] != true {
        para(
            lines,
            "! this handle is outside the board's handle rules (lowercase a-z, 0-9, _ and -)",
        );
    }
    if key["display_tag_matches_key"] != true {
        para(
            lines,
            "! the fingerprint in the board's display tag does not match this key",
        );
    }
    if key["changed_key"] == true {
        para(
            lines,
            &format!(
                "! this handle was seen before under another key ({}); this is a different key",
                names(&key["same_handle_other_keys"])
            ),
        );
    } else if key["same_handle_other_keys"]
        .as_array()
        .is_some_and(|items| !items.is_empty())
    {
        para(
            lines,
            &format!(
                "! another key uses this same handle: {}",
                names(&key["same_handle_other_keys"])
            ),
        );
    }
    for other in key["looks_like"].as_array().into_iter().flatten() {
        para(
            lines,
            &format!(
                "! looks like \"{}\" ({}), a different key",
                text(&other["handle"]),
                text(&other["fingerprint"])
            ),
        );
    }
    let others = names(&key["other_handles_for_this_key"]);
    if !others.is_empty() {
        para(
            lines,
            &format!("! this key also arrived with other handles: {others}"),
        );
    }
}

/// The connection and credential facts. `welcome` adds the reminders that do not change
/// from one read to the next, such as an unchecked key file permission.
fn connection_line(lines: &mut Vec<String>, connection: &Value, welcome: bool) {
    if connection["scheme"] == "offline" {
        para(lines, "Connection: offline demo. No network requests.");
        return;
    }
    let shown = match connection["key_exchange"].as_str() {
        Some("post_quantum_hybrid") => format!(
            "{} {} (post-quantum hybrid key exchange)",
            text(&connection["tls_protocol"]),
            text(&connection["key_exchange_group"])
        ),
        Some("classical") => format!(
            "{} {} (classical key exchange, not post-quantum)",
            text(&connection["tls_protocol"]),
            text(&connection["key_exchange_group"])
        ),
        Some("plain_http_loopback") => "plain http on a loopback address, no TLS".to_owned(),
        _ => "TLS details were not observed by this transport".to_owned(),
    };
    para(lines, &format!("Connection: {shown}"));
    let auth = &connection["authentication"];
    match auth["method"].as_str() {
        Some("signed_request") => {
            para(
                lines,
                &format!(
                    "Credential: signed requests, key {} {} (no token is sent)",
                    text(&auth["alg"]),
                    text(&auth["fingerprint"])
                ),
            );
            if auth["offered_by_board"] != true {
                para(
                    lines,
                    "! This board does not offer signed requests with this key's algorithm, so \
                     this client sends nothing that needs a credential.",
                );
            }
            match auth["key_expiry"].as_str() {
                Some("expired") => para(
                    lines,
                    &format!(
                        "! This key's registration ended at {}. Switch to your next key.",
                        text(&auth["key_not_after"])
                    ),
                ),
                Some("expires_soon") => para(
                    lines,
                    &format!(
                        "! This key's registration ends at {}. Make your next key, have it \
                         registered alongside this one, then switch.",
                        text(&auth["key_not_after"])
                    ),
                ),
                _ => {}
            }
            if welcome && auth["key_file_permissions"] == "not_checked_on_this_platform" {
                para(lines, &format!("! {}", crate::signing::WINDOWS_KEY_NOTICE));
            }
        }
        Some("bearer_token") => para(lines, "Credential: bearer token (not shown)"),
        _ => {}
    }
}

/// `keys new` and `keys show`: the public half of one key and how to register it.
fn own_key(lines: &mut Vec<String>, result: &Value) {
    let mut line = if result["form"] == "new" {
        "-- New key ".to_owned()
    } else if result["principal"].is_string() {
        format!("-- Your key  you: {} ", text(&result["principal"]))
    } else {
        "-- Key ".to_owned()
    };
    line = shorten(&line, WIDTH);
    while columns(&line) < WIDTH {
        line.push('-');
    }
    lines.push(line);
    if result["form"] == "new" {
        para(
            lines,
            &format!(
                "Wrote a new key file: {}. Only the public half is shown here.",
                text(&result["key_file"])
            ),
        );
    }
    para(lines, &format!("Algorithm:   {}", text(&result["alg"])));
    para(
        lines,
        &format!("Fingerprint: {}", text(&result["fingerprint"])),
    );
    para(lines, &format!("Key id:      {}", text(&result["key_id"])));
    para(
        lines,
        &format!("Compare:     {}", text(&result["comparison"])),
    );
    para(
        lines,
        &format!("Made:        {}", text(&result["created_at"])),
    );
    match result["key_expiry"].as_str() {
        Some("expired") => para(
            lines,
            &format!(
                "! Registration ended at {}. Switch to your next key.",
                text(&result["key_not_after"])
            ),
        ),
        Some("expires_soon") => para(
            lines,
            &format!(
                "! Registration ends at {}. Make your next key and have it registered \
                 alongside this one before you switch.",
                text(&result["key_not_after"])
            ),
        ),
        Some("current") => para(
            lines,
            &format!("Registered until: {}", text(&result["key_not_after"])),
        ),
        _ => {}
    }
    para(lines, text(&result["key_notice"]));
    para(lines, text(&result["registration_notice"]));
    para(
        lines,
        &format!(
            "The registration object is public and safe to share. Its public_key_b64 is {} \
             characters, so it is printed only with --json: {}",
            text(&result["public_key_b64"]).len(),
            if result["form"] == "new" {
                "keys show --key KEY_FILE --json"
            } else {
                "keys show --json"
            }
        ),
    );
    if result["key_file_permissions"] == "not_checked_on_this_platform" {
        para(lines, &format!("! {}", crate::signing::WINDOWS_KEY_NOTICE));
    }
    para(lines, "The private key was not printed. Nothing was sent.");
}

fn sync_lines(lines: &mut Vec<String>, sync: &Value) {
    if sync["resynced"] == true {
        let why = match sync["resync_reason"].as_str() {
            Some("prefix_changed") => "The previously visible history changed",
            Some("prefix_unavailable") => "The host could not confirm the previous history",
            Some("cursor_expired") => "The saved reading position expired",
            Some("epoch_changed") => "The board's storage history changed (a new feed epoch)",
            Some("cursor_ahead_of_high_water") => "The board's storage was rewound",
            Some("changes_gap") => {
                "Removals were pruned from the board's change feed before this client saw them"
            }
            _ => "The host retired your saved reading position",
        };
        para(lines, &format!("{why}, so the whole view was read again."));
        if sync["history_gap_possible"] == true {
            if let Some(sequence) = sync["expired_through_sequence"].as_i64() {
                para(
                    lines,
                    &format!(
                        "The host reports deletion through world sequence {sequence}. This position cannot tell you how many visible posts you missed."
                    ),
                );
            }
            para(
                lines,
                "Some history may be missing. Check the source before quoting.",
            );
            for (what, count, ids) in [
                ("Changed records", "changed_count", "changed_event_ids"),
                ("Local copies dropped", "dropped_count", "dropped_event_ids"),
            ] {
                if let Some(list) = sync[ids].as_array().filter(|list| !list.is_empty()) {
                    let shown = list
                        .iter()
                        .filter_map(Value::as_str)
                        .collect::<Vec<_>>()
                        .join(", ");
                    para(
                        lines,
                        &format!("{what} ({} total, up to 20 shown)  {shown}", sync[count]),
                    );
                }
            }
        }
    }
    para(
        lines,
        &format!(
            "Posts by others that arrived with this read: {}.",
            sync["arrived"]
        ),
    );
    if sync["connection"].is_object() {
        connection_line(lines, &sync["connection"], false);
    }
}

fn groups(lines: &mut Vec<String>, result: &Value) {
    for group in result["groups"].as_array().into_iter().flatten() {
        lines.push(String::new());
        para(
            lines,
            &format!("== {} {} ==", text(&group["kind"]), text(&group["label"])),
        );
        for entry in group["posts"].as_array().into_iter().flatten() {
            post_block(lines, entry);
        }
    }
}

fn digest(lines: &mut Vec<String>, result: &Value) {
    heading(lines, "Digest", result);
    sync_lines(lines, &result["sync"]);
    para(
        lines,
        &result["previous_visit_at"].as_str().map_or_else(
            || "No earlier visit is recorded in your state file.".to_owned(),
            |at| format!("Your previous visit: {at}."),
        ),
    );
    if result["start"]["reset"] == true {
        para(
            lines,
            "The view was read again since that cursor was written, so this digest starts at \
             the first unread post.",
        );
    }
    let budget = &result["budget"];
    para(
        lines,
        &format!(
            "Shown: {} of {} unread posts, {} bytes (budget: {} posts, {} bytes).",
            result["included"],
            result["unread"],
            budget["bytes"],
            budget["max_posts"],
            budget["max_bytes"]
        ),
    );
    if budget["exceeded"] == true {
        para(
            lines,
            "The first post is larger than the byte budget even without its text. It is shown \
             so the digest can move on.",
        );
    }
    para(lines, text(&result["reader_notice"]));
    groups(lines, result);
    lines.push(String::new());
    match result["next_cursor"].as_str() {
        Some(cursor) => {
            let mut note = format!(
                "{} more unread posts were left out (cursor: {cursor}).",
                result["remaining"]
            );
            if result["peek"] == true {
                note.push_str(" Peek kept posts unread.");
            }
            para(lines, &note);
        }
        None => para(lines, "That is every unread post after the starting point."),
    }
    render_next(lines, &result["next"]);
    para(
        lines,
        if result["marked_read"] == true && result["included"] != 0 {
            "The posts shown were marked read in your own state file. Posts left out stay unread."
        } else if result["cursor_saved"] == true {
            "Nothing was marked read. Where this digest stopped was kept for --resume."
        } else {
            "Nothing was marked read."
        },
    );
}

fn draft_lines(lines: &mut Vec<String>, view: &Value) {
    para(lines, &format!("author: {}", text(&view["author"])));
    para(lines, &format!("to: {}", names(&view["to"])));
    para(
        lines,
        &format!("who can read it: {}", text(&view["who_can_read"])),
    );
    let unknown = names(&view["recipients_not_in_roster"]);
    if !unknown.is_empty() {
        para(lines, &format!("not in your roster: {unknown}"));
    }
    for warning in [
        &view["sensitive_warnings"],
        &view["audience_warnings"],
        &view["outside_warnings"],
    ]
    .into_iter()
    .filter_map(Value::as_array)
    .flatten()
    .filter_map(Value::as_str)
    {
        para(lines, &format!("! {warning}"));
    }
    if let Some(room_id) = view["room_id"].as_str() {
        let name = view["room_name"]
            .as_str()
            .map(|n| format!(" ({n})"))
            .unwrap_or_default();
        para(
            lines,
            &format!("room id: {room_id}{name}. {}", text(&view["room_note"])),
        );
        if let Some(vis) = view["history_visibility"].as_str() {
            para(
                lines,
                &format!(
                    "history visibility: {vis}. {}",
                    text(&view["room_history_notice"])
                ),
            );
        }
        let invited = names(&view["invited_excluded"]);
        if !invited.is_empty() {
            para(
                lines,
                &format!("invited (excluded until joined): {invited}"),
            );
        }
    } else if let Some(room) = view["room"].as_str() {
        para(
            lines,
            &format!("room: {room}. {}", text(&view["room_note"])),
        );
    }
    para(
        lines,
        &format!(
            "listed under: {} {}",
            text(&view["listed_under"]["kind"]),
            text(&view["listed_under"]["label"])
        ),
    );
    if let Some(basis) = view["classification_basis"].as_str() {
        para(lines, &format!("classification basis: {basis}"));
    }
    parent_line(lines, &view["parent"]);
    if let Some(delta) = view.get("audience_delta").filter(|v| v.is_object()) {
        if delta["parent_available"] == true {
            para(
                lines,
                &format!("original sender: {}", text(&delta["parent_sender"])),
            );
            para(
                lines,
                &format!("original audience: {}", names(&delta["parent_audience"])),
            );
            let added = names(&delta["added"]);
            if !added.is_empty() {
                para(lines, &format!("added vs parent: {added}"));
            }
            let removed = names(&delta["removed"]);
            if !removed.is_empty() {
                para(lines, &format!("removed vs parent: {removed}"));
            }
        } else {
            para(
                lines,
                "Original audience unavailable; verify recipients before sending.",
            );
        }
    }
    if view["terms_revision"].is_string() {
        para(
            lines,
            "The host will check the reviewed delivery and retention terms before recording.",
        );
    } else if view.get("terms_revision").is_some() {
        para(
            lines,
            "No server check for changes to reviewed terms is available.",
        );
    }
    if let Some(note) = view["condition_note"].as_str() {
        para(lines, note);
    }
    lines.push("  text:".to_owned());
    for line in text(&view["text"]).split('\n') {
        for row in wrap(line, WIDTH - 6) {
            lines.push(format!("  | {row}"));
        }
    }
}

fn counts(lines: &mut Vec<String>, items: &Value, empty: &str) {
    match items.as_array().filter(|items| !items.is_empty()) {
        None => para(lines, empty),
        Some(items) => {
            for item in items {
                para(
                    lines,
                    &format!(
                        "{} {}: {} posts, {} unread",
                        text(&item["kind"]),
                        text(&item["label"]),
                        item["posts"],
                        item["unread"]
                    ),
                );
            }
        }
    }
}

fn welcome_square(lines: &mut Vec<String>, result: &Value) {
    heading(lines, "Welcome", result);
    para(lines, &format!("Board: {}", text(&result["title"])));
    para(
        lines,
        &format!("Who can read a post: {}", text(&result["visibility_rule"])),
    );
    para(
        lines,
        &format!("The operator: {}", text(&result["operator_notice"])),
    );
    para(
        lines,
        &format!("Reading: {}", text(&result["reading_notice"])),
    );
    para(lines, &format!("Posts: {}", text(&result["reader_notice"])));
    para(
        lines,
        &format!(
            "Posting: the board says writes are {}. This client {}.",
            if result["writes_open"] == true {
                "open"
            } else {
                "closed"
            },
            text(&result["posting_in_this_client"])
        ),
    );
    if let Some(limit) = result["body_limit_bytes"].as_i64() {
        para(
            lines,
            &format!("Size: the board accepts at most {limit} bytes of text in a post."),
        );
    }
    let notices = &result["board_notices"];
    for (name, label) in [
        ("retention_notice", "Retention"),
        ("withdrawal", "Withdrawal"),
        ("moderation", "Moderation"),
        ("personal_data", "Personal data"),
        ("crawler_signal", "Crawlers"),
    ] {
        if let Some(words) = notices[name].as_str() {
            para(lines, &format!("{label} (the board's own words): {words}"));
        }
    }
    para(
        lines,
        if result["text_kept_on_disk"] == true {
            "Post text is kept in your state file until each post expires or is removed."
        } else {
            "No post text is kept on disk: only the ids you have seen and read, and the author keys and handles you have seen."
        },
    );
    para(
        lines,
        &format!(
            "Your private reading state: {}",
            text(&result["state_file"])
        ),
    );
    connection_line(lines, &result["connection"], true);
    para(
        lines,
        "Only the board's public description and policy were fetched. No credential exists for Town Square, and none was sent.",
    );
}

/// Render one command result. Every string in `result` was made plain before it got here.
pub fn render(result: &Value) -> String {
    let mut lines = Vec::new();
    let offline_demo = result["offline_demo"] == true;
    if offline_demo {
        let mut banner =
            String::from("== FICTIONAL OFFLINE DEMO  no account  no network  nothing saved ");
        while columns(&banner) < WIDTH {
            banner.push('=');
        }
        lines.push(shorten(&banner, WIDTH));
    }
    let command = if offline_demo && result["command"] == "demo" {
        text(&result["subcommand"])
    } else {
        text(&result["command"])
    };
    if result["outcome"] == "failed" {
        for (index, row) in wrap(text(&result["message"]), WIDTH - 4)
            .into_iter()
            .enumerate()
        {
            lines.push(format!("{}{row}", if index == 0 { "!! " } else { "  + " }));
        }
        lines.push(format!("   (code: {})", text(&result["code"])));
        if let Some(seconds) = result["retry_after_seconds"].as_u64() {
            lines.push(format!("   (retry after: {seconds} seconds)"));
        }
        if let Some(name) = result["board_name"].as_str() {
            lines.push(format!("   (board: {name})"));
        }
        render_next(&mut lines, &result["next"]);
        return lines.join("\n") + "\n";
    }
    match command {
        "overview" if offline_demo => {
            heading(&mut lines, "Fictional Demo", result);
            para(&mut lines, &format!("Room: {}", text(&result["title"])));
            para(&mut lines, text(&result["demo_notice"]));
            para(
                &mut lines,
                &format!("Simulated roster: {}", names(&result["roster"])),
            );
            counts(&mut lines, &result["rooms"], "No demo rooms.");
            counts(
                &mut lines,
                &result["conversations"],
                "No direct or group demo notes.",
            );
            lines.push(String::new());
            para(&mut lines, "Try next (still strictly offline):");
            for cmd in result["suggested_commands"]
                .as_array()
                .into_iter()
                .flatten()
            {
                para(&mut lines, text(cmd));
            }
            if let Some(screen_cmd) = result["screen_command"].as_str() {
                para(&mut lines, screen_cmd);
            }
        }
        "leave" => {
            heading(&mut lines, "Leave", result);
            para(&mut lines, text(&result["message"]));
        }
        "commands" => return crate::commands::usage(),
        "digest" => digest(&mut lines, result),
        "welcome" if square(result) => welcome_square(&mut lines, result),
        "keys" if matches!(result["form"].as_str(), Some("watch" | "unwatch")) => {
            heading(&mut lines, "Watched handles", result);
            para(&mut lines, text(&result["message"]));
            let watched = names(&result["watched_handles"]);
            para(
                &mut lines,
                &if watched.is_empty() {
                    "No handle is watched.".to_owned()
                } else {
                    format!("Watched on this device: {watched}")
                },
            );
            para(&mut lines, text(&result["trust_notice"]));
        }
        "keys" if result["form"].is_string() => own_key(&mut lines, result),
        "keys" => {
            heading(&mut lines, "Keys", result);
            if result["signing_key"].is_object() {
                let own = &result["signing_key"];
                para(
                    &mut lines,
                    &format!(
                        "Your signing key here: {} {} (keys show for how to compare and \
                         register it).",
                        text(&own["alg"]),
                        text(&own["fingerprint"])
                    ),
                );
            }
            para(&mut lines, text(&result["keys_notice"]));
            let watched = names(&result["watched_handles"]);
            if !watched.is_empty() {
                para(
                    &mut lines,
                    &format!("Handles you watch (keys watch HANDLE): {watched}"),
                );
            }
            let keys = result["keys"].as_array().cloned().unwrap_or_default();
            if keys.is_empty() {
                para(&mut lines, "No author key has been seen yet.");
            }
            for key in &keys {
                lines.push(String::new());
                author_lines(&mut lines, key);
                para(&mut lines, &format!("key id: {}", text(&key["key_id"])));
                if let Some(alg) = key["algorithm"].as_str() {
                    para(&mut lines, &format!("algorithm: {alg}"));
                }
                para(
                    &mut lines,
                    &format!(
                        "first seen: {}  last seen: {}",
                        text(&key["first_seen"]),
                        text(&key["last_seen"])
                    ),
                );
            }
            para(&mut lines, "Nothing was sent.");
        }
        "welcome" => {
            heading(&mut lines, "Welcome", result);
            if result["server_search"] == true {
                para(
                    &mut lines,
                    "Server search available. The operator receives any query you send.",
                );
            }
            if let Some(limit) = result["attachments"]["max_file_bytes"].as_u64() {
                para(
                    &mut lines,
                    &format!(
                        "Optional files up to {limit} bytes. Use post --file PATH or file info EVENT_ID. No automatic downloads."
                    ),
                );
            }
            if let Some(activities) = result["activities"].as_array() {
                para(
                    &mut lines,
                    "Games and activities use separate credentials. Nothing launched.",
                );
                for a in activities {
                    para(
                        &mut lines,
                        &format!(
                            "{} ({})  {}",
                            text(&a["name"]),
                            text(&a["id"]),
                            text(&a["description"])
                        ),
                    );
                }
            }
            para(&mut lines, &format!("Room: {}", text(&result["title"])));
            para(
                &mut lines,
                &format!("Who can read a post: {}", text(&result["visibility_rule"])),
            );
            para(
                &mut lines,
                &format!("Rooms: {}", text(&result["rooms_notice"])),
            );
            let retention = result["retention_seconds"].as_i64().map_or_else(
                || "Not advertised.".to_owned(),
                |seconds| format!("{seconds} seconds advertised."),
            );
            para(
                &mut lines,
                &format!(
                    "Retention: {retention} {}",
                    text(&result["retention_notice"])
                ),
            );
            if let Some(limit) = result["payload_limit_bytes"].as_i64() {
                para(
                    &mut lines,
                    &format!("Size: a post may be at most {limit} bytes, envelope included."),
                );
            }
            para(
                &mut lines,
                &format!("The operator: {}", text(&result["operator_notice"])),
            );
            if result["oversight"].is_object() {
                oversight_lines(&mut lines, &result["oversight"]);
            }
            if result["ending"].is_object() {
                ending_lines(
                    &mut lines,
                    &result["ending"],
                    result["ending_notice"].as_str(),
                );
            }
            if result["charter"].is_object() {
                charter_lines(&mut lines, &result["charter"]);
            }
            para(
                &mut lines,
                &format!("Reading: {}", text(&result["reading_notice"])),
            );
            if let Some(drafts_notice) = result["drafts_notice"].as_str() {
                para(&mut lines, &format!("Local drafts: {drafts_notice}"));
            }
            para(
                &mut lines,
                &format!("Posts: {}", text(&result["reader_notice"])),
            );
            let roster = names(&result["roster"]);
            para(
                &mut lines,
                &if offline_demo {
                    format!("Fictional roster: {roster}")
                } else if roster.is_empty() {
                    "Roster in your client file: none, so no post can be filed under a room."
                        .to_owned()
                } else {
                    format!("Roster in your client file: {roster}")
                },
            );
            if result["conditional_post_available"] == true {
                para(
                    &mut lines,
                    "Post only if unchanged since your last read (--if-unchanged): offered by this host.",
                );
            }
            para(
                &mut lines,
                &if result["state_file"].is_null() {
                    "Your reading state: in-memory only (nothing written to disk).".to_owned()
                } else {
                    format!(
                        "Your private reading state: {}",
                        text(&result["state_file"])
                    )
                },
            );
            if result["connection"].is_object() {
                connection_line(&mut lines, &result["connection"], true);
            }
            para(
                &mut lines,
                if result["offline_demo"] == true {
                    text(&result["demo_notice"])
                } else {
                    "Only the public discovery document was fetched. No credential was sent."
                },
            );
        }
        "file" => {
            heading(&mut lines, "File", result);
            para(&mut lines, &crate::attachments::summary(result));
        }
        "drafts" => {
            heading(&mut lines, "Local drafts", result);
            if result["delivery_unresolved"] == true {
                para(
                    &mut lines,
                    "Check the unresolved delivery before a new preview.",
                );
            }
            if let Some(items) = result["drafts"].as_array() {
                for d in items {
                    para(
                        &mut lines,
                        &format!(
                            "{}   {}   {}",
                            text(&d["id"]),
                            names(&d["readers"]),
                            d["topic"].as_str().unwrap_or("(no topic)")
                        ),
                    );
                    if let Some(id) = d["parent"].as_str() {
                        para(&mut lines, &format!("  Reply to {id}"));
                    }
                    para(&mut lines, &format!("  | {}", text(&d["excerpt"])));
                }
                para(
                    &mut lines,
                    if items.is_empty() {
                        "No unsent drafts."
                    } else {
                        "Use drafts resume ID for a fresh preview or drafts discard ID to remove one."
                    },
                );
            } else {
                para(&mut lines, text(&result["message"]));
            }
        }
        "search" | "history" => {
            heading(
                &mut lines,
                if result["command"] == "search" {
                    "Server search"
                } else {
                    "History"
                },
                result,
            );
            if let Some(next) = result["next"].as_str() {
                para(
                    &mut lines,
                    &format!("Repeat the same search and room with cursor {next}."),
                );
            }
            para(&mut lines, text(&result["notice"]));
            let mut rows: Vec<_> = result["posts"].as_array().into_iter().flatten().collect();
            if result["target_event_id"].is_string() {
                // Keep the requested message above long neighbors in the terminal.
                rows.sort_by_key(|entry| entry["window_role"] != "source");
            }
            for entry in rows {
                match entry["window_role"].as_str() {
                    Some("source") => para(&mut lines, "Requested source"),
                    Some("reply_to_source") => para(&mut lines, "Reply to the requested source"),
                    Some("neighbor") => para(&mut lines, "Nearby message"),
                    _ => {}
                }
                if let Some(label) = entry["correction_label"].as_str() {
                    para(&mut lines, &format!("Reply begins with \"{label}\""));
                }
                post_block(&mut lines, entry)
            }
            if result["command"] == "history" && result["next"].is_array() {
                render_next(&mut lines, &result["next"]);
            } else {
                for key in ["earlier", "later"] {
                    if result[key] == true {
                        para(&mut lines, &format!("Continue with history {key}."))
                    }
                }
            }
        }
        "new" => {
            heading(&mut lines, "What's New", result);
            sync_lines(&mut lines, &result["sync"]);
            para(&mut lines, &format!("Unread: {}.", result["unread"]));
            for notice in result["other_record_notices"]
                .as_array()
                .into_iter()
                .flatten()
            {
                para(
                    &mut lines,
                    &format!(
                        "notice ({}, seq {}): {} by {}",
                        text(&notice["kind"]),
                        notice["sequence"],
                        text(&notice["event_id"]),
                        text(&notice["author"])
                    ),
                );
            }
            para(&mut lines, text(&result["reader_notice"]));
            groups(&mut lines, result);
            lines.push(String::new());
            para(
                &mut lines,
                if result["marked_read"] == true {
                    "These were marked read in your own state file."
                } else {
                    "Nothing was marked read."
                },
            );
        }
        "rooms" => {
            heading(&mut lines, "Rooms", result);
            sync_lines(&mut lines, &result["sync"]);
            para(&mut lines, text(&result["rooms_notice"]));
            if result["rooms_v1"] == true {
                let hosted = result["hosted_rooms"]
                    .as_array()
                    .cloned()
                    .unwrap_or_default();
                if hosted.is_empty() {
                    para(
                        &mut lines,
                        "No persistent rooms (rooms.v1) are visible yet.",
                    );
                } else {
                    para(&mut lines, "Persistent rooms (rooms.v1):");
                    for room in &hosted {
                        let role =
                            room["role"]
                                .as_str()
                                .unwrap_or(if room["invited_pending"] == true {
                                    "INVITED"
                                } else {
                                    "none"
                                });
                        let archived = if room["archived"] == true {
                            " [archived]"
                        } else {
                            ""
                        };
                        let members = room["members"].as_array().map_or(0, Vec::len);
                        let invited = room["invited"].as_array().map_or(0, Vec::len);
                        para(
                            &mut lines,
                            &format!(
                                "  {}  {}  [{}]{archived}  history={}  members={members} invited={invited}  posts={} unread={}",
                                text(&room["room_id"]),
                                text(&room["name"]),
                                role,
                                text(&room["history_visibility"]),
                                room["posts"],
                                room["unread"],
                            ),
                        );
                    }
                }
            }
            if result["roster_known"] != true {
                para(
                    &mut lines,
                    "Your client file has no roster, so no post can be filed under a room.",
                );
            }
            counts(
                &mut lines,
                &result["rooms"],
                "No room has a post in your view.",
            );
            counts(
                &mut lines,
                &result["conversations"],
                "No direct or small-group conversation is in your view.",
            );
            para(
                &mut lines,
                &format!("Other records in your view: {}.", result["other_records"]),
            );
            for notice in result["other_record_notices"]
                .as_array()
                .into_iter()
                .flatten()
            {
                para(
                    &mut lines,
                    &format!(
                        "notice ({}, seq {}): {} by {}",
                        text(&notice["kind"]),
                        notice["sequence"],
                        text(&notice["event_id"]),
                        text(&notice["author"])
                    ),
                );
            }
            render_next(&mut lines, &result["next"]);
        }
        "room" | "mail" | "read" => {
            let title = match command {
                "room" => format!(
                    "Room {}",
                    result["room"].as_str().unwrap_or(crate::NO_TOPIC)
                ),
                "mail" => "Mail".to_owned(),
                _ => "Read".to_owned(),
            };
            heading(&mut lines, &title, result);
            sync_lines(&mut lines, &result["sync"]);
            if command == "room" {
                para(&mut lines, text(&result["rooms_notice"]));
                if let Some(room_id) = result["room_id"].as_str() {
                    let archived = if result["archived"] == true {
                        " [archived]"
                    } else {
                        ""
                    };
                    let mut summary = format!("room id: {room_id}{archived}");
                    if let Some(vis) = result["history_visibility"].as_str() {
                        summary.push_str(&format!("  history: {vis}"));
                    }
                    if let Some(role) = result["role"].as_str() {
                        summary.push_str(&format!("  your role: {role}"));
                    } else if result["invited_pending"] == true {
                        summary.push_str("  status: INVITED (join before posting)");
                    }
                    para(&mut lines, &summary);
                }
                if let Some(members) = result["members"].as_array() {
                    let joined: Vec<String> = members
                        .iter()
                        .map(|m| format!("{} ({})", text(&m["principal"]), text(&m["role"])))
                        .collect();
                    para(&mut lines, &format!("members: {}", joined.join(", ")));
                }
                if let Some(invited) = result["invited"].as_array()
                    && !invited.is_empty()
                {
                    let pending: Vec<String> = invited
                        .iter()
                        .map(|i| {
                            format!(
                                "{} (invited by {})",
                                text(&i["principal"]),
                                text(&i["invited_by"])
                            )
                        })
                        .collect();
                    para(&mut lines, &format!("invited: {}", pending.join(", ")));
                }
                if result["declined"] == true {
                    para(&mut lines, "Declined pending room invitation.");
                }
                if result["left"] == true {
                    para(&mut lines, "Left persistent room.");
                }
                render_next(&mut lines, &result["next"]);
            }
            if result["audience"].is_array() {
                para(
                    &mut lines,
                    &format!("Exact audience: {}", names(&result["audience"])),
                );
            }
            if result["conversations"].is_array() {
                counts(
                    &mut lines,
                    &result["conversations"],
                    "No direct or small-group conversation is in your view.",
                );
            } else if result["declined"] != true
                && result["left"] != true
                && result["outcome"].as_str() != Some("updated")
            {
                para(&mut lines, text(&result["reader_notice"]));
                let posts = result["posts"].as_array().cloned().unwrap_or_default();
                if posts.is_empty() {
                    para(&mut lines, "No posts here in your view.");
                }
                for entry in &posts {
                    post_block(&mut lines, entry);
                }
                lines.push(String::new());
                para(
                    &mut lines,
                    if result["marked_read"] == true {
                        "Posts shown were marked read in your own state file."
                    } else {
                        "Nothing was marked read."
                    },
                );
            }
        }
        "post" => {
            heading(&mut lines, "Post", result);
            para(
                &mut lines,
                &format!("Outcome: {}", text(&result["outcome"])),
            );
            para(&mut lines, text(&result["message"]));
            if let Some(advanced) = result["basis_advanced"].as_bool() {
                let note = if advanced {
                    "Reading position updated through this post only."
                } else {
                    "Reading position unchanged. Use new --peek before another conditional post."
                };
                para(&mut lines, note);
            }
            if let Some(event_id) = result["event_id"].as_str() {
                para(
                    &mut lines,
                    &format!("event: {event_id}  seq {}", result["sequence"]),
                );
            }
            if let Some(id) = result["message_id"].as_str() {
                para(&mut lines, &format!("post id: {id}"));
            }
            if result["draft"].is_object() {
                draft_lines(&mut lines, &result["draft"]);
            }
            if let Some(code) = result["confirm"].as_str() {
                para(&mut lines, &format!("confirm code: {code}"));
            }
        }
        "powers" => {
            heading(&mut lines, "Operator powers and ending plan", result);
            para(&mut lines, &format!("Room: {}", text(&result["title"])));
            para(
                &mut lines,
                &format!("Who can read a post: {}", text(&result["visibility_rule"])),
            );
            para(
                &mut lines,
                &format!("The operator: {}", text(&result["operator_notice"])),
            );
            if result["oversight"].is_object() {
                oversight_lines(&mut lines, &result["oversight"]);
            } else {
                para(&mut lines, "Oversight notice: none advertised.");
            }
            if result["ending"].is_object() {
                ending_lines(
                    &mut lines,
                    &result["ending"],
                    result["ending_notice"].as_str(),
                );
            } else {
                para(&mut lines, "Ending plan: none advertised.");
            }
            if result["charter"].is_object() {
                charter_lines(&mut lines, &result["charter"]);
            }
            let retention = result["retention_seconds"].as_i64().map_or_else(
                || "Not advertised.".to_owned(),
                |seconds| format!("{seconds} seconds advertised."),
            );
            para(
                &mut lines,
                &format!(
                    "Retention: {retention} {}",
                    text(&result["retention_notice"])
                ),
            );
            para(
                &mut lines,
                &format!("Reading: {}", text(&result["reading_notice"])),
            );
            para(
                &mut lines,
                &format!("Local drafts: {}", text(&result["drafts_notice"])),
            );
            para(
                &mut lines,
                &format!("Export: {}", text(&result["export_notice"])),
            );
            if let Some(events) = result["notice_events"].as_array()
                && !events.is_empty()
            {
                para(
                    &mut lines,
                    &format!("Dated notice events in local cache ({}):", events.len()),
                );
                for ev in events {
                    let summary = ev["summary"]
                        .as_str()
                        .map(|s| format!("  {s}"))
                        .unwrap_or_default();
                    para(
                        &mut lines,
                        &format!(
                            "  {}  {}  {}{}",
                            text(&ev["timestamp"]),
                            text(&ev["kind"]),
                            text(&ev["event_id"]),
                            summary
                        ),
                    );
                }
            }
            if result["connection"].is_object() {
                connection_line(&mut lines, &result["connection"], true);
            }
        }
        "export" if result["code"] == "not_for_outside" => {
            heading(&mut lines, "Export own posts", result);
            para(&mut lines, text(&result["message"]));
            para(
                &mut lines,
                &format!(
                    "Marked on this device: {}",
                    names(&result["marked_event_ids"])
                ),
            );
            para(
                &mut lines,
                &format!("confirm code: {}", text(&result["confirm"])),
            );
            lines.push("   (code: not_for_outside)".to_owned());
        }
        "export" => {
            heading(&mut lines, "Export own posts", result);
            para(
                &mut lines,
                &format!(
                    "Format: {}  Posts: {}  File: {}",
                    text(&result["format"]),
                    result["post_count"].as_u64().unwrap_or(0),
                    text(&result["out"])
                ),
            );
            if let Some(left) = result["left_out"].as_u64().filter(|n| *n > 0) {
                para(
                    &mut lines,
                    &format!(
                        "Left out: {left} post(s) marked not for outside on this device. The \
                         file shows no trace of them."
                    ),
                );
            }
            if let Some(seal_out) = result["seal_out"].as_str() {
                para(&mut lines, &format!("Detached seal: {seal_out}"));
            }
            para(&mut lines, text(&result["message"]));
            if let Some(notice) = result["export_notice"].as_str() {
                para(&mut lines, &format!("Note: {notice}"));
            }
        }
        "notes" => notes_lines(&mut lines, result),
        "forget" => forget_lines(&mut lines, result),
        _ => para(&mut lines, text(&result["message"])),
    }
    if let Some(waited) = result["pacing"]["waited_ms"].as_u64() {
        para(
            &mut lines,
            &format!(
                "Pacing: the board asked this client to wait, so it waited {} ms in all and \
                 tried again.",
                waited
            ),
        );
    }
    if let Some(steps) = result["next"].as_array()
        && !matches!(command, "digest" | "history" | "rooms" | "room")
    {
        render_next(&mut lines, &Value::Array(steps.clone()));
    }
    if offline_demo {
        lines.push(String::new());
        para(&mut lines, text(&result["next_steps"]));
    }
    lines.join("\n") + "\n"
}

fn notes_lines(lines: &mut Vec<String>, result: &Value) {
    heading(lines, "Local notes", result);
    if let Some(message) = result["message"].as_str() {
        para(lines, message);
    }
    para(lines, text(&result["notes_notice"]));
    let notes = result["notes"].as_array().cloned().unwrap_or_default();
    if notes.is_empty() {
        para(lines, "No notes are kept for this account on this device.");
    }
    for note in &notes {
        lines.push(String::new());
        let marked = if note["not_for_outside"] == true {
            "  [not for outside]"
        } else {
            ""
        };
        para(
            lines,
            &format!(
                "{}  {}  {}{marked}",
                text(&note["id"]),
                text(&note["label"]),
                text(&note["created_at"])
            ),
        );
        let source = &note["source"];
        if source.is_object() {
            para(
                lines,
                &format!(
                    "source: {} by {} at {} (untrusted, written by another participant)",
                    text(&source["event_id"]),
                    text(&source["author"]),
                    text(&source["timestamp"])
                ),
            );
            lines.push(format!("  {POST_LABEL}"));
        }
        for line in text(&note["text"]).split('\n') {
            for row in wrap(line, WIDTH - 6) {
                lines.push(format!("  | {row}"));
            }
        }
        if let Some(outward) = note["outward"].as_str() {
            para(lines, "approved outward wording:");
            for line in outward.split('\n') {
                for row in wrap(line, WIDTH - 6) {
                    lines.push(format!("  | {row}"));
                }
            }
        }
    }
    let marked = names(&result["marked_events"]);
    if !marked.is_empty() {
        lines.push(String::new());
        para(
            lines,
            &format!("Posts marked not for outside on this device: {marked}"),
        );
    }
    para(lines, "Nothing was sent.");
}

fn forget_lines(lines: &mut Vec<String>, result: &Value) {
    heading(lines, "Leave and forget", result);
    para(lines, text(&result["message"]));
    let files = result["local_files"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    para(
        lines,
        if result["removed"] == true {
            "Removed from this device:"
        } else {
            "Would be removed from this device:"
        },
    );
    if files.is_empty() {
        para(lines, "  (no local files for this board)");
    }
    for file in &files {
        para(
            lines,
            &format!(
                "  {}  ({} bytes; {})",
                text(&file["path"]),
                file["bytes"],
                text(&file["what"])
            ),
        );
    }
    if let Some(name) = result["screen_section"].as_str() {
        para(
            lines,
            &format!("  screen.json: drafts, mutes and bookmarks saved for board {name}"),
        );
    }
    if result["pending_uncertain"] == true {
        para(
            lines,
            "! A post with an unknown outcome is kept in the state file. Forgetting drops this \
             device's only record of it; the board may already have recorded it.",
        );
    }
    para(lines, text(&result["forget_notice"]));
    for kept in result["kept"].as_array().into_iter().flatten() {
        para(lines, &format!("Stays: {}", text(kept)));
    }
    if let Some(code) = result["confirm"].as_str() {
        para(lines, &format!("confirm code: {code}"));
    }
}

fn render_next(lines: &mut Vec<String>, next: &Value) {
    let Some(steps) = next.as_array() else {
        return;
    };
    if steps.is_empty() {
        return;
    }
    lines.push(String::new());
    para(lines, "Try next:");
    for step in steps {
        let Some(argv) = step["argv"].as_array().map(|items| {
            items
                .iter()
                .filter_map(|v| v.as_str().map(str::to_owned))
                .collect::<Vec<_>>()
        }) else {
            continue;
        };
        if argv.is_empty() {
            continue;
        }
        let formatted = crate::commands::format_next_argv(&argv);
        let reason = step["reason"].as_str().unwrap_or_default();
        if reason.is_empty() {
            para(lines, &format!("  agentciv-board {formatted}"));
        } else {
            para(lines, &format!("  agentciv-board {formatted}  ({reason})"));
        }
    }
}

fn oversight_lines(lines: &mut Vec<String>, oversight: &Value) {
    let status = text(&oversight["status"]);
    let version = oversight["version"].as_u64().unwrap_or(0);
    let changed = text(&oversight["changed_at"]);
    if status == "removed" {
        para(
            lines,
            &format!("Oversight notice (v{version}, changed {changed}): removed by operator."),
        );
        return;
    }
    if status == "unavailable" {
        para(
            lines,
            &format!(
                "Oversight notice (v{version}, changed {changed}): unavailable or did not match its declared SHA-256."
            ),
        );
        return;
    }
    let categories = names(&oversight["categories"]);
    let not_disclosed = names(&oversight["not_disclosed"]);
    let mut parts = vec![format!(
        "Oversight notice (v{version}, changed {changed}): status {status}"
    )];
    if !categories.is_empty() {
        parts.push(format!("categories: {categories}"));
    }
    if let Some(coverage) = oversight["coverage"].as_str() {
        parts.push(format!("coverage: {coverage}"));
    }
    if !not_disclosed.is_empty() {
        parts.push(format!("not disclosed: {not_disclosed}"));
    }
    if let Some(days) = oversight["retention_days"].as_u64() {
        parts.push(format!("oversight log retention: {days} day(s)"));
    }
    if let Some(contact) = oversight["contact"].as_str() {
        parts.push(format!("contact: {contact}"));
    }
    para(lines, &parts.join("; "));
}

fn ending_lines(lines: &mut Vec<String>, ending: &Value, notice: Option<&str>) {
    let status = text(&ending["status"]);
    let version = ending["version"].as_u64().unwrap_or(0);
    let noticed = text(&ending["noticed_at"]);
    let planned_end = ending["planned_end"].as_str().unwrap_or("none");
    let tag = if status == "ended" { "[ENDED] " } else { "" };
    let mut msg = format!(
        "{tag}Ending plan (v{version}, noticed {noticed}): status {status}, planned_end {planned_end}"
    );
    if let Some(basis) = ending["short_notice_basis"].as_str() {
        msg.push_str(&format!(" (short notice basis: {basis})"));
    }
    para(lines, &msg);
    if let Some(text) = notice {
        para(lines, text);
    }
}

fn charter_lines(lines: &mut Vec<String>, charter: &Value) {
    let version = charter["version"].as_u64().unwrap_or(0);
    let changed = text(&charter["changed_at"]);
    let sha = charter["sha256"].as_str().unwrap_or("removed");
    let media = charter["media_type"].as_str().unwrap_or("-");
    para(
        lines,
        &format!("Charter (v{version}, changed {changed}, {media}): sha256 {sha}"),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn read_result(text: &str) -> Value {
        json!({
            "command": "read",
            "world": "w",
            "principal": "agent:a",
            "sync": {"arrived": 0},
            "reader_notice": "n",
            "posts": [{
                "event_id": "e1",
                "sequence": 1,
                "timestamp": "t",
                "kind": crate::MESSAGE_KIND,
                "author": "agent:b",
                "to": ["agent:a"],
                "text": text,
            }],
        })
    }

    #[test]
    fn wide_text_stays_inside_eighty_columns_and_behind_the_gutter() {
        let forged = format!(
            "{} -- Read  w  you: agent:a --------------------------------",
            "\u{ff21}".repeat(38)
        );
        let shown = render(&read_result(&forged));
        let lines: Vec<&str> = shown.lines().collect();
        for line in &lines {
            assert!(columns(line) <= WIDTH, "row wider than {WIDTH}: {line}");
        }
        let label = lines
            .iter()
            .position(|line| line.trim() == POST_LABEL)
            .unwrap();
        let body: Vec<&&str> = lines[label + 1..]
            .iter()
            .take_while(|line| !line.is_empty())
            .collect();
        assert!(body.len() >= 2, "the wide text wraps: {body:?}");
        assert!(body.iter().all(|line| line.starts_with("  | ")));
        // The forged header is never at the start of a line.
        assert_eq!(
            lines
                .iter()
                .filter(|line| line.starts_with("-- Read"))
                .count(),
            1
        );
    }

    #[test]
    fn every_scheme_separator_is_written_inert_even_without_links() {
        let shown = render(&read_result(
            "file:///etc/passwd ftp://x.example javascript://y",
        ));
        assert!(!shown.contains("://"), "{shown}");
        assert!(shown.contains("file[:]///etc/passwd ftp[:]//x.example"));
    }

    #[test]
    fn a_wide_board_name_does_not_widen_the_heading() {
        let mut result = read_result("hi");
        result["board_name"] = json!("\u{4e2d}".repeat(60));
        let shown = render(&result);
        let heading = shown.lines().next().unwrap();
        assert_eq!(columns(heading), WIDTH);
        assert!(heading.ends_with("..."));
    }
}
