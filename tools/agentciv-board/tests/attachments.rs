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

#[test]
fn selected_picture_matches_the_original_offer_and_still_needs_current_access() {
    use agentciv_board::{
        attachments::{Offer, SelectedOffer, picture},
        client::load_client,
        http_commons::HttpCommons,
        session::Session,
    };

    let room = Room::configured("addressed", &[], true);
    let path = room.directory.path().join("tile.png");
    // One opaque pixel with RGB values 10, 20, 30.
    fs::write(
        &path,
        [
            137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0, 1,
            8, 6, 0, 0, 0, 31, 21, 196, 137, 0, 0, 0, 13, 73, 68, 65, 84, 120, 156, 99, 224, 18,
            145, 251, 15, 0, 1, 164, 1, 60, 147, 139, 14, 183, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66,
            96, 130,
        ],
    )
    .unwrap();
    let source = path.to_str().unwrap();
    let receipt = room.say("a", &["--to", "agent:b", "--file", source]);
    let id = receipt["event_id"].as_str().unwrap();
    let preview = room.json("a", &["file", "upload", id, source]);
    let code = preview["confirm"].as_str().unwrap();
    assert_eq!(
        room.json("a", &["file", "upload", id, source, code])["outcome"],
        "uploaded"
    );

    let spy = Spy::new();
    let open = |name: &str| {
        let client =
            load_client(&room.directory.path().join(format!("client-{name}.json"))).unwrap();
        let backend = HttpCommons::new(client.clone(), None, &spy);
        Session::open(client, None, &room.state(), Box::new(backend)).unwrap()
    };
    let mut reader = open("b");
    reader.sync().unwrap();
    let post = &reader.state.posts[id];
    let mut selected = SelectedOffer {
        event_id: post.event_id.clone(),
        owner: post.author.clone(),
        readers: post.to.clone(),
        file: Offer::parse(post.text.as_deref().unwrap()).unwrap(),
    };
    let bytes = selected.download(&mut reader).unwrap();
    let image = picture(&bytes).unwrap();
    assert_eq!(image.dimensions(), (1, 1));
    assert_eq!(image.as_raw(), &[10, 20, 30, 255]);

    spy.seen.borrow_mut().clear();
    assert_eq!(
        selected.download(&mut open("c")).unwrap_err().code,
        "file_unavailable"
    );
    selected.readers.push("agent:c".into());
    assert_eq!(
        selected.download(&mut reader).unwrap_err().code,
        "offer_changed"
    );
    assert!(
        !spy.seen
            .borrow()
            .iter()
            .any(|(url, _)| url.ends_with("/data"))
    );
}
