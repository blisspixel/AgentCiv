mod common;
use common::{Room, Spy, token};
use std::fs;

#[test]
fn no_network_or_file_side_effect_from_unadvertised_text() {
    let room = Room::start("addressed");
    let spy = Spy::new();
    let id = "event:00000000000000000000000000000001";
    let result = room.json_with(&spy, "b", &["file", "info", id]).1;
    assert_eq!(result["code"], "files_unavailable");
    assert!(
        !spy.seen
            .borrow()
            .iter()
            .any(|(u, _)| u.contains("/attachments/"))
    );
}

#[test]
fn reviewed_offer_upload_and_explicit_read_or_save() {
    let room = Room::configured("addressed", &[], true);
    let dir = room.directory.path();
    let path = dir.join("notes.md");
    let source = path.to_str().unwrap();
    let contents = format!(
        "{}é\n<script>malformed</script>\n{}",
        "a".repeat(4095),
        "x".repeat(1_048_576)
    );
    let post = ["--to", "agent:b", "--file", source];
    fs::write(&path, token("a")).unwrap();
    assert_eq!(
        room.json("a", &["post", "--to", "agent:b", "--file", source])["code"],
        "credential_in_file"
    );
    fs::write(&path, &contents).unwrap();
    let receipt = room.say("a", &post);
    assert_eq!(receipt["outcome"], "recorded", "{receipt}");
    let id = receipt["event_id"].as_str().unwrap();
    let spy = Spy::new();
    let result = room.json_with(&spy, "b", &["read", id]).1;
    assert!(result.to_string().contains("file_offer"), "{result}");
    assert!(
        !spy.seen
            .borrow()
            .iter()
            .any(|(u, _)| u.contains("/attachments/"))
    );
    let info = ["file", "info", id];
    assert_eq!(room.json("b", &info)["ready"], false);
    assert_eq!(room.json("c", &info)["code"], "file_unavailable");
    let upload = room.json("a", &["file", "upload", id, source]);
    assert_eq!(upload["outcome"], "review_upload", "{upload}");
    let code = upload["confirm"].as_str().unwrap();
    assert_eq!(
        room.json("a", &["file", "upload", id, source, "wrong"])["code"],
        "file_changed"
    );
    fs::write(&path, b"changed").unwrap();
    assert_eq!(
        room.json("a", &["file", "upload", id, source, code])["code"],
        "invalid_file"
    );
    assert_eq!(room.json("a", &info)["ready"], false);
    fs::write(&path, &contents).unwrap();
    assert_eq!(
        room.json("a", &["file", "upload", id, source, code])["outcome"],
        "uploaded"
    );
    assert_eq!(room.json("b", &info)["ready"], true);
    let read = room.json("b", &["file", "read", id]);
    assert_eq!(read["text"], "a".repeat(4095));
    assert_eq!(read["next_offset"], 4095);
    assert_eq!(
        room.json("b", &["file", "read", id, "4096"])["code"],
        "invalid_file"
    );
    let more = room.json("b", &["file", "read", id, "4095"]);
    assert!(more["text"].as_str().unwrap().starts_with("é\n<script>"));
    let dest = dir.join("copy.md");
    let save = ["file", "save", id, dest.to_str().unwrap()];
    assert_eq!(room.json("b", &save)["outcome"], "saved");
    assert_eq!(fs::read_to_string(&dest).unwrap(), contents);
    fs::write(&dest, b"kept").unwrap();
    assert_eq!(room.json("b", &save)["code"], "invalid_file");
    assert_eq!(fs::read(&dest).unwrap(), b"kept");
    assert_eq!(
        room.json(
            "b",
            &["file", "save", id, dir.join("copy.html").to_str().unwrap()]
        )["code"],
        "invalid_file"
    );
    assert!(room.text("b", &info).1.contains("notes.md"));
}
