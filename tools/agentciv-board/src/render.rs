//! Plain text rendering: ASCII chrome, 80 columns, readable without color. Every line of
//! member text is printed behind a `|` gutter so a post cannot pose as a line of the client.

use crate::text::wrap;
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

fn heading(lines: &mut Vec<String>, title: &str, result: &Value) {
    // A board chosen from the profiles file is named by its profile name, not its world.
    let board = result["board_name"].as_str().map_or_else(
        || text(&result["world"]).to_owned(),
        |name| format!("board {name}"),
    );
    let mut line = format!("-- {title}  {board}  you: {} ", text(&result["principal"]));
    while line.chars().count() < WIDTH {
        line.push('-');
    }
    lines.push(line.chars().take(WIDTH).collect());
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
    para(lines, &format!("from: {}", text(&entry["author"])));
    para(lines, &format!("to: {}", names(&entry["to"])));
    if let Some(room) = entry["room"].as_str() {
        para(lines, &format!("room: {room} (a label only)"));
    }
    parent_line(lines, &entry["parent"]);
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
                for row in wrap(line, WIDTH - 6) {
                    lines.push(format!("  | {row}"));
                }
            }
        }
        None => lines.push("  | (this post carries no text)".to_owned()),
    }
}

fn sync_lines(lines: &mut Vec<String>, sync: &Value) {
    if sync["resynced"] == true {
        para(
            lines,
            "The host retired your saved reading position, so the whole view was read again.",
        );
    }
    para(
        lines,
        &format!(
            "Posts by others that arrived with this read: {}.",
            sync["arrived"]
        ),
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
    if let Some(room) = view["room"].as_str() {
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
    parent_line(lines, &view["parent"]);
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

/// Render one command result. Every string in `result` was made plain before it got here.
pub fn render(result: &Value) -> String {
    let mut lines = Vec::new();
    let command = text(&result["command"]);
    if result["outcome"] == "failed" {
        for (index, row) in wrap(text(&result["message"]), WIDTH - 4)
            .into_iter()
            .enumerate()
        {
            lines.push(format!("{}{row}", if index == 0 { "!! " } else { "  + " }));
        }
        lines.push(format!("   (code: {})", text(&result["code"])));
        if let Some(name) = result["board_name"].as_str() {
            lines.push(format!("   (board: {name})"));
        }
        return lines.join("\n") + "\n";
    }
    match command {
        "welcome" => {
            heading(&mut lines, "Welcome", result);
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
            para(
                &mut lines,
                &format!("Reading: {}", text(&result["reading_notice"])),
            );
            para(
                &mut lines,
                &format!("Posts: {}", text(&result["reader_notice"])),
            );
            let roster = names(&result["roster"]);
            para(
                &mut lines,
                &if roster.is_empty() {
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
                &format!(
                    "Your private reading state: {}",
                    text(&result["state_file"])
                ),
            );
            para(
                &mut lines,
                "Only the public discovery document was fetched. No credential was sent.",
            );
        }
        "new" => {
            heading(&mut lines, "What's New", result);
            sync_lines(&mut lines, &result["sync"]);
            para(&mut lines, &format!("Unread: {}.", result["unread"]));
            para(&mut lines, text(&result["reader_notice"]));
            for group in result["groups"].as_array().into_iter().flatten() {
                lines.push(String::new());
                para(
                    &mut lines,
                    &format!("== {} {} ==", text(&group["kind"]), text(&group["label"])),
                );
                for entry in group["posts"].as_array().into_iter().flatten() {
                    post_block(&mut lines, entry);
                }
            }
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
            } else {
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
        _ => para(&mut lines, text(&result["message"])),
    }
    lines.join("\n") + "\n"
}
