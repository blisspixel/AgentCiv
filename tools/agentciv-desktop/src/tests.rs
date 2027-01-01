use super::*;
use agentciv_board::{
    http::{Method, WireError},
    profiles::Target,
};
use serde_json::{Value, json};
use std::cell::Cell;

#[test]
fn desktop_drafts_are_local_and_resuming_clears_approval() {
    let (d, mut app, id) = fixture();
    let wire = Room::default();
    app.finish(board::run(d.path(), &id, None, Action::Check, &wire));
    let terms = app.visit.terms.clone();
    let run = |action| board::run(d.path(), &id, terms.as_ref(), action, &wire);
    app.finish(run(Action::Read));
    let mut direct = DraftInput {
        to: vec!["agent:a".into(), "agent:b".into()],
        room: Some("Maps".into()),
        text: "a\tb".into(),
        ..Default::default()
    };
    let Update::Review(first) = run(Action::Preview(direct.clone())).unwrap() else {
        panic!()
    };
    let mut group = direct.clone();
    group.to.push("agent:c".into());
    group.text = "a group note".into();
    run(Action::Preview(group)).unwrap();
    let reads = wire.reads.get();
    let mut room = direct.clone();
    room.room = Some("Sketches".into());
    room.text = "third note".into();
    app.finish(run(Action::Save(room)));
    assert!(app.visit.editor.is_none());
    app.finish(run(Action::Drafts));
    frame(&mut app, 460.);
    let rows = app.visit.drafts.as_ref().unwrap();
    assert_eq!(rows.len(), 3);
    let row = rows.iter().find(|r| r.excerpt == "a b").unwrap();
    assert_eq!(row.readers, direct.to);
    let key = row.id.clone();
    let other = rows
        .iter()
        .find(|r| r.excerpt == "third note")
        .unwrap()
        .id
        .clone();
    app.visit.dropping = Some(other.clone());
    frame(&mut app, 900.);
    app.finish(run(Action::Discard(other.clone())));
    assert_eq!(app.visit.drafts.as_ref().unwrap().len(), 2);
    assert!(run(Action::Discard(other)).is_err());
    app.finish(run(Action::Resume(key.clone())));
    let editor = app.visit.editor.as_ref().unwrap();
    assert!(editor.review.is_none() && editor.typed.is_empty());
    assert_eq!(editor.draft, direct);
    assert_eq!(wire.reads.get(), reads);
    let Update::Review(fresh) = run(Action::Preview(direct.clone())).unwrap() else {
        panic!()
    };
    assert_ne!(first.code, fresh.code);
    assert!(run(Action::Confirm(Box::new(first.clone()), first.code)).is_err());
    direct.text = "replacement".into();
    run(Action::Save(direct)).unwrap();
    assert!(run(Action::Discard(key)).is_err());
    assert_eq!(wire.posts.get(), 0);
}

#[derive(Default)]
struct Room {
    files: bool,
    payload_limit: Option<i64>,
    watch: Cell<Option<bool>>,
    watch_count: Cell<u32>,
    windows: Cell<u32>,
    window_status: Cell<u16>,
    discovery_fails: Cell<bool>,
    watch_fails: Cell<bool>,
    shelf: bool,
    history: bool,
    posts: Cell<u32>,
    reads: Cell<u32>,
    lost: Cell<bool>,
}
impl Wire for Room {
    fn retry_after(&self) -> Option<u64> {
        (self.window_status.get() == 429).then_some(60)
    }

    fn request(
        &self,
        method: Method,
        url: &str,
        token: Option<&str>,
        body: Option<&[u8]>,
        _: &[(&str, &str)],
    ) -> Result<(u16, Vec<u8>), WireError> {
        let mut page = json!({"contract":"ephemeral-bbs/0.1-draft","epoch":"0".repeat(32),"epoch_started_at":1,"oldest_retained_change_seq":1,"high_water_change_seq":0,"has_more":false});
        if url.contains("/v1/") {
            assert_eq!(method, Method::Get);
            assert!(token.is_none());
            page["canonical_origin"] = json!("https://agentciv.io");
            page["posts"] = json!([]);
            page["changes"] = json!([]);
            page["next_after_seq"] = json!(0);
            page["next_after_change_seq"] = json!(0);
        } else if url.ends_with("/.well-known/agentciv") {
            assert!(token.is_none());
            if self.discovery_fails.get() {
                return Err(WireError::Uncertain);
            }
            page = json!({"protocol_version":"0.1-draft","type":"world","profile":"http-commons/0.1-draft","id":"civ:test","title":"Garden",
        "capabilities":["events.read","messages.submit"],"endpoints":{"events":"https://board.example/events","submit":"https://board.example/submit"},
        "history":{"visibility":"addressed","retention_seconds":1200},"limits":{}});
            if self.files {
                page["capabilities"]
                    .as_array_mut()
                    .unwrap()
                    .push(json!("attachments.v1"));
                page["attachments"] = json!({"max_file_bytes": 65_536});
            }
            if self.watch.get().is_some() {
                page["capabilities"]
                    .as_array_mut()
                    .unwrap()
                    .push(json!("events.watch"));
                page["endpoints"]["watch"] = json!("https://board.example/watch");
                page["authentication"] = json!({"watch":"bearer"});
                page["limits"] = json!({"watch_max_wait_seconds":2,"watch_max_per_principal":1});
            }
            if let Some(limit) = self.payload_limit {
                page["limits"]["max_payload_bytes"] = json!(limit);
            }
            if self.shelf {
                page["capabilities"]
                    .as_array_mut()
                    .unwrap()
                    .push(json!("attachments.v1"));
                page["attachments"] = json!({"max_file_bytes":262144});
            }
            if self.window_status.get() != 0 {
                page["capabilities"]
                    .as_array_mut()
                    .unwrap()
                    .push(json!("events.window"));
                page["authentication"]["event_window"] = json!("bearer");
                page["limits"]["window_max_items"] = json!(25);
                page["endpoints"]["event_window"] = json!("https://board.example/events/window");
            }
            if self.history {
                page["capabilities"]
                    .as_array_mut()
                    .unwrap()
                    .push(json!("events.history"));
            }
        } else if url.contains("/watch?") {
            let changed = self.watch.get().expect("no watch without discovery");
            self.watch_count.set(self.watch_count.get() + 1);
            assert_eq!(method, Method::Get);
            assert_eq!(token, Some("synthetic-credential"));
            assert!(body.is_none());
            let after = if self.history { 2 } else { 1 };
            assert_eq!(
                url,
                format!("https://board.example/watch?after_seq={after}&wait_seconds=1")
            );
            if self.watch_fails.replace(false) {
                return Err(WireError::Uncertain);
            }
            page = json!({"protocol_version":"0.1-draft","world":"civ:test","type":"watch_wakeup",
                "changed":changed,"latest_visible_seq":changed.then_some(99),"hint_only":true,
                "outside_systems":"not_granted"});
        } else if url.contains("/events/window?") {
            assert_eq!(method, Method::Get);
            assert_eq!(token, Some("synthetic-credential"));
            assert!(body.is_none());
            assert_eq!(
                url,
                "https://board.example/events/window?id=event%3A4&before=5&after=5"
            );
            self.windows.set(self.windows.get() + 1);
            if self.window_status.get() != 200 {
                return Ok((self.window_status.get(), b"untrusted error".to_vec()));
            }
            let item = |seq: i64, body: serde_json::Value| {
                json!({
                    "protocol_version":"0.1-draft","type":"event","id":format!("event:{seq}"),"world":"civ:test",
                    "sequence":seq,"timestamp":"2026-12-19T00:00:00Z","kind":"message.recorded","actor":"agent:b",
                    "body":{"message":{"type":"message","protocol_version":"0.1-draft","world":"civ:test",
                        "id":format!("message:{seq}"),"from":"agent:b","to":["agent:a","agent:b"],"body":body}}
                })
            };
            page = json!({"type":"event_window","protocol_version":"0.1-draft","world":"civ:test",
                "outside_systems":"not_granted","target_event_id":"event:4",
                "target":item(4,json!({"text":"East","re":"event:missing"})),
                "before":[item(3,json!({"text":"Earlier"}))],
                "after":[item(5,json!({"text":"Correction: West","re":"event:4"}))],
                "has_more_before":false,"has_more_after":false});
        } else if self.history && url.contains("/events") {
            assert_eq!(token, Some("synthetic-credential"));
            assert_eq!(method, Method::Get);
            self.reads.set(self.reads.get() + 1);
            let older = url.contains("browse=earlier");
            let (dir, seq, early, late) = if older {
                assert!(url.contains("after=page2"));
                ("earlier", 1, None, Some("page1"))
            } else {
                assert!(url.contains("browse=newest"));
                ("newest", 2, Some("page2"), None)
            };
            page = json!({"protocol_version":"0.1-draft","type":"history_page","world":"civ:test","direction":dir,"earlier":early,"later":late,"from_day":null,"through_day":null,
                "events":[{"protocol_version":"0.1-draft","type":"event","id":format!("event:{seq}"),"world":"civ:test","sequence":seq,"timestamp":"2026-12-19T00:00:00Z","kind":"message.recorded","actor":"agent:b",
                "body":{"message":{"type":"message","protocol_version":"0.1-draft","world":"civ:test","id":format!("message:{seq}"),"from":"agent:b","to":["agent:a","agent:b"],"body":{"text":"Morning"}}}}]});
        } else if url.contains("/events") {
            assert_eq!(token, Some("synthetic-credential"));
            assert_eq!(method, Method::Get);
            self.reads.set(self.reads.get() + 1);
            let events = if url.contains("after=") {
                json!([])
            } else {
                json!([{"type":"event","id":"event:1","world":"civ:test","sequence":1,"timestamp":"2026-12-19T00:00:00Z","kind":"message.recorded","actor":"agent:b",
            "body":{"message":{"id":"message:1","from":"agent:b","to":["agent:a","agent:b"],"body":{"text":"Morning"}}}}])
            };
            page = json!({"protocol_version":"0.1-draft","type":"event_page","world":"civ:test","events":events,"has_more":false,"next_cursor":"c1"});
        } else {
            assert_eq!(method, Method::Post);
            assert!(url.ends_with("/submit"));
            self.posts.set(self.posts.get() + 1);
            let m: Value = serde_json::from_slice(body.unwrap()).unwrap();
            assert_eq!(m["to"], json!(["agent:a", "agent:b"]));
            assert_eq!(m["body"]["re"], "event:1");
            if self.lost.get() {
                return Err(WireError::Uncertain);
            }
            page = json!({"type":"receipt","world":"civ:test","event_id":"event:2","record_id":m["id"],"sequence":2,"status":"recorded"});
        }
        Ok((200, serde_json::to_vec(&page).unwrap()))
    }
}
fn frame(app: &mut Desktop, width: f32) {
    let ctx = egui::Context::default();
    app.settings.apply(&ctx, &app.themes);
    let mut output = ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(width, 700.),
            )),
            ..Default::default()
        },
        |ui| app.show(ui),
    );
    output.textures_delta.clear();
    assert!(!output.shapes.is_empty() && output.platform_output.commands.is_empty());
}
fn fixture() -> (tempfile::TempDir, Desktop, Identity) {
    let d = tempfile::tempdir().unwrap();
    let save =
        |file: &str, obj: Value| std::fs::write(d.path().join(file), obj.to_string()).unwrap();
    save(
        "boards.json",
        json!({"format":profiles::PROFILES_FORMAT,"boards":{"garden":{"kind":"http-commons","client_file":"person.json"}}}),
    );
    save(
        "person.json",
        json!({"world":"civ:test","principal":"agent:a","members":["agent:a","agent:b","agent:c"],"origin":"https://board.example","token":"synthetic-credential"}),
    );
    save(
        "desktop-servers.json",
        json!({"garden":{"title":"Garden club","mark":"G","welcome":"Welcome"}}),
    );
    let mut app = Desktop::new(d.path().into());
    frame(&mut app, 460.);
    let id = Identity::review(app.servers.iter().find(|p| p.name == "garden").unwrap()).unwrap();
    app.visit.id = Some(id.clone());
    frame(&mut app, 700.);
    (d, app, id)
}
#[test]
fn read_reply_review_and_confirm_only_the_original_audience() {
    for lost in [false, true] {
        let (d, mut app, id) = fixture();
        let wire = Room::default();
        wire.lost.set(lost);
        let check = board::run(d.path(), &id, None, Action::Check, &wire);
        app.finish(check);
        assert_eq!(wire.reads.get(), 0);
        frame(&mut app, 600.);
        let expected = app.visit.terms.clone().unwrap();
        let run = |action| board::run(d.path(), &id, Some(&expected), action, &wire);
        app.finish(run(Action::Read));
        assert_eq!(app.page as u8, Page::Messages as u8, "{}", app.status);
        let p = app.visit.board.as_ref().unwrap().posts[0].clone();
        assert_eq!(kind(&p, &id.account), "1:1");
        app.visit.current = Some(p.area.clone());
        frame(&mut app, 1100.);
        frame(&mut app, 450.);
        for page in [Page::Settings, Page::Account, Page::Help, Page::Messages] {
            app.page = page;
            frame(&mut app, 800.)
        }
        let mut editor = Editor::reply(&p, &id.account).unwrap();
        editor.draft.text = "Good morning".into();
        let draft = editor.draft.clone();
        app.visit.editor = Some(editor);
        frame(&mut app, 750.);
        let mut wider = draft.clone();
        wider.to.push("agent:c".into());
        assert!(run(Action::Preview(wider)).is_err());
        app.finish(run(Action::Preview(draft.clone())));
        frame(&mut app, 620.);
        let p = app
            .visit
            .editor
            .as_ref()
            .unwrap()
            .review
            .clone()
            .expect("review");
        let submit = || Action::Confirm(Box::new(p.clone()), p.code.clone());
        assert!(run(Action::Confirm(Box::new(p.clone()), "wrong".into())).is_err());
        assert!(board::run(d.path(), &id, Some(&Terms::default()), submit(), &wire).is_err());
        assert_eq!(wire.posts.get(), 0);
        app.finish(run(submit()));
        if lost {
            assert!(app.status.contains("unknown"), "{}", app.status);
            assert!(run(Action::Preview(draft)).is_err());
        } else {
            assert!(app.status.contains("event:2"), "{}", app.status);
            assert!(app.visit.editor.is_none());
            assert!(!app.status.contains("File options"));
        }
        assert!(run(submit()).is_err());
        assert_eq!(wire.posts.get(), 1);
    }
}
#[test]
fn local_preferences_and_fail_closed_profiles() {
    let (d, mut app, id) = fixture();
    let root = d.path();
    app.settings.percent = 135;
    app.settings.theme = app.themes.last().unwrap().name.clone();
    app.settings.save(root).unwrap();
    let next = Desktop::new(root.into());
    assert_eq!(next.settings.percent, 135);
    assert_eq!(next.settings.theme, app.settings.theme);
    frame(&mut app, 850.);
    std::fs::write(
        root.join("desktop-servers.json"),
        r#"{"garden":{"command":"no"}}"#,
    )
    .unwrap();
    assert!(Desktop::new(root.into()).servers.is_empty());
    std::fs::write(root.join("person.json"),r#"{"world":"civ:test","principal":"agent:b","origin":"https://board.example","token":"other"}"#).unwrap();
    assert!(board::run(root, &id, None, Action::Check, &Room::default()).is_err());
    let mut profile = id.profile;
    profile.target = Target::ClientFile("relative".into());
    assert!(Identity::review(&profile).is_err());
    let mut p = ViewPost {
        principal: Some("a".into()),
        ..Default::default()
    };
    assert_eq!(kind(&p, "a"), "Self");
    p.area_kind = "group".into();
    assert_eq!(kind(&p, "b"), "Groups");
    assert!(Editor::reply(&p, "b").is_none());
}
#[test]
fn square_has_no_credential_or_submission() {
    let root = tempfile::tempdir().unwrap();
    let wire = Room::default();
    let id = Identity::review(&BoardProfile::built_in_square()).unwrap();
    let run = |t, action| board::run(root.path(), &id, t, action, &wire);
    let Update::Policy(t) = run(None, Action::Check).unwrap() else {
        panic!()
    };
    let t = *t;
    assert!(!t.writable);
    assert!(matches!(run(Some(&t), Action::Read), Ok(Update::Board(..))));
    assert!(run(Some(&t), Action::Preview(DraftInput::default())).is_err());
    assert_eq!(wire.posts.get(), 0);
}

#[test]
fn worker_refuses_changed_account_without_contact_and_clears_pending() {
    let (root, mut app, _) = fixture();
    std::fs::remove_file(root.path().join("person.json")).unwrap();
    let ctx = egui::Context::default();
    app.launch(Action::Check, &ctx);
    app.launch(Action::Read, &ctx);
    for _ in 0..50 {
        frame(&mut app, 860.);
        if app.pending.is_none() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(app.status.contains("client file"), "{}", app.status);
    assert!(app.visit.board.is_none());
    let (tx, rx) = mpsc::channel();
    app.pending = Some(rx);
    frame(&mut app, 700.);
    drop(tx);
    frame(&mut app, 700.);
    assert!(app.status.contains("interrupted"));
    app.visit.id = None;
    app.launch(Action::Check, &ctx);
    assert!(app.pending.is_none());
}

#[test]
fn custom_theme_and_people_with_different_readers() {
    let (root, mut app, _) = fixture();
    let path = root.path().join("themes");
    std::fs::create_dir(&path).unwrap();
    let mut theme = app
        .themes
        .iter()
        .find(|t| {
            matches!(
                t.palette.background,
                agentciv_board::screen::theme::Tone::Rgb(..)
            )
        })
        .unwrap()
        .clone();
    theme.name = "custom".into();
    std::fs::write(
        path.join("custom.json"),
        agentciv_board::screen::theme::export(&theme),
    )
    .unwrap();
    app.themes = settings::themes(root.path());
    assert!(app.themes.iter().any(|t| t.name == "custom"));
    app.settings.theme = "custom".into();
    let mut b = BoardView::waiting("garden", agentciv_board::screen::model::BoardKind::Private);
    b.principal = "agent:a".into();
    app.visit.current = Some("expired".into());
    b.posts.push(ViewPost {
        area: "room".into(),
        area_kind: "room".into(),
        room: Some("Plans".into()),
        warnings: vec!["Changed".into()],
        cleaning: Some("Filtered".into()),
        ..Default::default()
    });
    app.finish(Ok(Update::Board(Box::new(b), seen::Seen::default(), false)));
    assert!(app.visit.current.is_none());
    app.visit.current = Some("room".into());
    frame(&mut app, 980.);
    app.visit.filter = 3;
    frame(&mut app, 980.);
    app.visit.filter = 0;
    app.visit.find = "absent".into();
    frame(&mut app, 980.);
}

#[test]
fn loopback_profile_check_sends_no_secret_and_read_is_explicit() {
    use std::io::{BufRead, BufReader, Write};
    let (d, _, mut id) = fixture();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    let file = d.path().join("person.json");
    let body = std::fs::read_to_string(&file)
        .unwrap()
        .replace("https://board.example", &origin);
    std::fs::write(file, body).unwrap();
    id = Identity::review(&id.profile).unwrap();
    let server = std::thread::spawn(move || {
        for i in 0..5 {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(std::time::Duration::from_secs(5)))
                .unwrap();
            let mut reader = BufReader::new(&stream);
            let mut request = String::new();
            while !request.ends_with("\r\n\r\n") {
                assert!(reader.read_line(&mut request).unwrap() > 0)
            }
            let events = matches!(i, 2 | 4);
            assert_eq!(request.contains("synthetic-credential"), events);
            let doc=if !events{
                assert!(request.starts_with("GET /.well-known/agentciv "));
                json!({"type":"world","id":"civ:test","profile":"http-commons/0.1-draft","title":"Garden",
                    "capabilities":["events.read"],"endpoints":{"events":format!("{origin}/events"),"submit":format!("{origin}/submit")},
                    "history":{"visibility":"members"},"limits":{}})
            }else{
                assert!(request.starts_with("GET /events"));
                let note = |n: u64, to: &[&str]| json!({
                    "type":"event","id":format!("event:{n}"),"world":"civ:test","sequence":n,
                    "timestamp":"2026-12-19T00:00:00Z","kind":"message.recorded","actor":"agent:b",
                    "body":{"message":{"id":format!("message:{n}"),"from":"agent:b","to":to,
                    "body":{"text":format!("Note {n}"),"topic":"Maps"}}}
                });
                let direct = &["agent:a","agent:b"];
                let group = &["agent:a","agent:b","agent:c"];
                if i == 2 {
                    json!({"type":"event_page","world":"civ:test","events":[note(1,direct),note(2,group)],"has_more":false,"next_cursor":"c1"})
                } else {
                    assert!(request.contains("after=c1"));
                    json!({"type":"event_page","world":"civ:test","events":[note(3,direct)],"has_more":false,"next_cursor":"c2"})
                }
            }.to_string();
            write!(stream,"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{doc}",doc.len()).unwrap();
        }
    });
    let wire = HttpWire::default();
    let Update::Policy(t) = board::run(d.path(), &id, None, Action::Check, &wire).unwrap() else {
        panic!()
    };
    let t = *t;
    assert!(!t.writable);
    let result = board::run(d.path(), &id, Some(&t), Action::Read, &wire).unwrap();
    let Update::Board(view, seen, _) = result else {
        panic!()
    };
    let direct = &view.posts[0].area;
    let group = &view.posts[1].area;
    assert_ne!(direct, group);
    assert!(seen.can_mark(direct) && seen.can_mark(group));
    let action = Action::Mark(seen.select(&view, direct));
    assert!(matches!(
        board::run(d.path(), &id, Some(&t), action, &wire),
        Ok(Update::Marked(_))
    ));
    let mut reopened = Desktop::new(d.path().to_owned());
    reopened.finish(board::run(d.path(), &id, Some(&t), Action::Read, &wire));
    let after = &reopened.visit;
    assert!(after.seen.label(direct).contains("1 new"));
    assert!(after.seen.label(group).contains("1 new"));
    assert_eq!(
        after
            .board
            .as_ref()
            .unwrap()
            .posts
            .iter()
            .map(|p| p.unread)
            .collect::<Vec<_>>(),
        [false, true, true]
    );
    server.join().unwrap();
}

#[test]
fn new_note_defaults_to_self_and_accepts_only_explicit_known_readers() {
    let (root, mut app, id) = fixture();
    let wire = Room::default();
    let terms = board::run(root.path(), &id, None, Action::Check, &wire);
    app.finish(terms);
    let t = app.visit.terms.clone();
    let run = |a| board::run(root.path(), &id, t.as_ref(), a, &wire);
    app.finish(run(Action::Read));
    let mut editor = Editor::new_note(&id.account);
    editor.draft.text = "To remember".into();
    assert_eq!(editor.draft.to, vec!["agent:a"]);
    let mut input = editor.draft.clone();
    app.visit.editor = Some(editor);
    frame(&mut app, 710.);
    for name in ["agent:a", "agent:b", "agent:c"] {
        if !input.to.contains(&name.to_owned()) {
            input.to.push(name.into());
        }
        let Update::Review(review) = run(Action::Preview(input.clone())).unwrap() else {
            panic!()
        };
        assert_eq!(review.view["to"], json!(input.to));
    }
    input.everyone = true;
    assert!(run(Action::Preview(input.clone())).is_err());
    input.everyone = false;
    input.to.push("agent:stranger".into());
    assert!(run(Action::Preview(input)).is_err());
    assert_eq!(wire.posts.get(), 0);
    app.visit.editor = None;
    app.finish(Err("No access"));
    assert!(app.visit.board.is_none() && app.visit.id.is_none());
}

#[test]
fn activities_view_has_no_automatic_launch() {
    let (_root, mut app, _) = fixture();
    let mut board = BoardView::waiting("garden", agentciv_board::screen::model::BoardKind::Private);
    board.profile_binding = Some("local".into());
    board.activities = serde_json::from_value(
        json!([{"id":"garden","name":"Garden","description":"Shared puzzle","launch":"local"}]),
    )
    .unwrap();
    app.finish(Ok(Update::Board(
        Box::new(board),
        seen::Seen::default(),
        false,
    )));
    app.page = Page::Games;
    frame(&mut app, 460.);
    frame(&mut app, 1100.);
    assert!(app.pending.is_none() && app.status.is_empty());
}

#[test]
fn history_keeps_search_selection_and_checks_reader_before_reply() {
    let (d, mut app, id) = fixture();
    let wire = Room {
        history: true,
        ..Default::default()
    };
    app.finish(board::run(d.path(), &id, None, Action::Check, &wire));
    let terms = app.visit.terms.clone().unwrap();
    let run = |action| board::run(d.path(), &id, Some(&terms), action, &wire);
    app.finish(run(Action::Read));
    let first = app.visit.board.as_ref().unwrap();
    assert_eq!(first.posts[0].id, "event:2");
    let key = first.posts[0].area.clone();
    app.visit.current = Some(key.clone());
    app.visit.find = "Morning".into();
    app.visit.filter = 2;
    frame(&mut app, 1060.);
    for direction in ["earlier", "resume"] {
        app.finish(run(Action::History(Request::first(direction, "", ""))));
        frame(&mut app, 460.);
        assert_eq!(app.visit.current.as_ref(), Some(&key));
        assert_eq!(app.visit.filter, 2);
        assert_eq!(app.visit.find, "Morning");
        let b = app.visit.board.as_ref().unwrap();
        assert_eq!(b.posts[0].id, "event:1");
        assert!(
            b.history
                .as_ref()
                .unwrap()
                .notice
                .contains("Later events unchecked")
        );
    }
    let mut draft = Editor::reply(&app.visit.board.as_ref().unwrap().posts[0], &id.account)
        .unwrap()
        .draft;
    draft.text = "Reply".into();
    assert!(matches!(
        run(Action::Preview(draft.clone())),
        Ok(Update::Review(_))
    ));
    draft.to.push("agent:c".into());
    assert!(run(Action::Preview(draft)).is_err());
    assert_eq!(wire.posts.get(), 0);
}

#[test]
fn seen_is_explicit_offline_and_limited_to_displayed_notes() {
    struct Offline;
    impl Wire for Offline {
        fn request(
            &self,
            _: Method,
            _: &str,
            _: Option<&str>,
            _: Option<&[u8]>,
            _: &[(&str, &str)],
        ) -> Result<(u16, Vec<u8>), WireError> {
            panic!("a local mark must never contact a server")
        }
    }
    for history in [false, true] {
        let (d, mut app, id) = fixture();
        let wire = Room {
            history,
            ..Default::default()
        };
        app.finish(board::run(d.path(), &id, None, Action::Check, &wire));
        let t = app.visit.terms.clone().unwrap();
        let run = |action| board::run(d.path(), &id, Some(&t), action, &wire);
        app.finish(run(Action::Read));
        let key = app.visit.board.as_ref().unwrap().posts[0].area.clone();
        app.visit.current = Some(key.clone());
        for _ in 0..2 {
            frame(&mut app, 970.);
            assert!(app.visit.seen.label(&key).contains(if history {
                "1 unmarked on page"
            } else {
                "1 new"
            }));
            app.finish(run(Action::Read));
        }
        let marks = app
            .visit
            .seen
            .select(app.visit.board.as_ref().unwrap(), &key);
        assert_eq!(marks.len(), 1);
        let action = || Action::Mark(marks.clone());
        assert!(board::run(d.path(), &id, None, action(), &Offline).is_err());
        assert!(board::run(d.path(), &id, Some(&t), Action::Mark(Vec::new()), &Offline).is_err());
        app.finish(board::run(d.path(), &id, Some(&t), action(), &Offline));
        assert!(app.status.contains("Nothing sent"));
        assert!(!app.visit.seen.can_mark(&key));
        assert!(!app.visit.board.as_ref().unwrap().posts[0].unread);
        let mut reopened = Desktop::new(d.path().to_owned());
        reopened.visit.id = Some(id.clone());
        reopened.visit.terms = Some(t.clone());
        reopened.finish(run(Action::Read));
        assert!(reopened.visit.seen.label(&key).is_empty());
        assert!(!reopened.visit.board.as_ref().unwrap().posts[0].unread);
        if history {
            reopened.finish(run(Action::History(Request::first("earlier", "", ""))));
            assert!(reopened.visit.seen.can_mark(&key));
            assert!(reopened.visit.seen.notice().contains("Only this page"));
            assert!(reopened.visit.board.as_ref().unwrap().posts[0].unread);
        }
        assert_eq!(wire.posts.get(), 0);
    }
}

#[test]
fn local_marks_distinguish_topics_audiences_accounts_and_changed_evidence() {
    use agentciv_board::{
        client::load_client,
        marks::{Window, remember},
        state::{Post, State},
    };
    let (dir, _, _) = fixture();
    let mut client = load_client(&dir.path().join("person.json")).unwrap();
    let state = State::load(dir.path(), &client).unwrap();
    let mut p = Post {
        event_id: "event:first".into(),
        kind: "message.recorded".into(),
        author: "agent:b".into(),
        to: vec!["agent:a".into(), "agent:b".into()],
        text: Some("secret words".into()),
        topic: Some("Maps".into()),
        ..Default::default()
    };
    let mut second = p.clone();
    second.event_id = "event:second".into();
    second.to.reverse();
    let mut group = p.clone();
    group.event_id = "event:group".into();
    group.to.push("agent:c".into());
    let mut topic = p.clone();
    topic.event_id = "event:another".into();
    topic.topic = Some("Charts".into());
    let page = Window::inspect(&state, [&p, &second, &group, &topic].into_iter(), true);
    let mark = &page.notes[&p.event_id];
    let other = &page.notes[&second.event_id];
    assert_eq!(mark.conversation(), other.conversation());
    for distinct in [&group, &topic] {
        let wrong = &page.notes[&distinct.event_id];
        assert_ne!(mark.conversation(), wrong.conversation());
        assert!(remember(&state, &[mark.clone(), wrong.clone()]).is_err());
    }
    let path = state.path.with_extension("desktop-seen");
    assert!(!path.exists());
    let save = |m| remember(&state, std::slice::from_ref(m));
    save(mark).unwrap();
    save(other).unwrap();
    save(other).unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    for sensitive in ["secret", "Maps", "agent:", "event:", "synthetic-credential"] {
        assert!(!text.contains(sensitive));
    }
    let incoming = Window::inspect(&state, [&p, &second, &group, &topic].into_iter(), true);
    assert!(!incoming.gap);
    assert!(!incoming.notes[&p.event_id].is_new());
    assert!(!incoming.notes[&second.event_id].is_new());
    assert!(incoming.notes[&topic.event_id].is_new());
    assert!(incoming.notes[&group.event_id].is_new());
    assert!(Window::inspect(&state, [&second].into_iter(), true).gap);
    assert!(!Window::inspect(&state, [&second].into_iter(), false).gap);
    p.text = Some("changed".into());
    let mut seen = seen::Seen::load(&state, [&p, &second].into_iter(), true, false);
    let mut view = ViewPost {
        id: p.event_id.clone(),
        ..Default::default()
    };
    seen.apply(&mut view);
    assert!(view.unread && seen.can_mark(&view.area));
    assert!(seen.notice().contains("gaps") && seen.label(&view.area).is_empty());
    assert!(seen.divider().contains("Unmarked"));
    let changed = Window::inspect(&state, [&p].into_iter(), false);
    save(&changed.notes[&p.event_id]).unwrap();
    assert!(save(mark).is_err());
    let rebuilt = seen::Seen::load(&state, [&p].into_iter(), false, true);
    assert!(rebuilt.notice().contains("History changed"));
    client.principal = "agent:c".into();
    let separate = State::load(dir.path(), &client).unwrap();
    assert!(remember(&separate, std::slice::from_ref(mark)).is_err());
    assert!(Window::inspect(&separate, [&p].into_iter(), true).notes[&p.event_id].is_new());
    std::fs::write(&path, "corrupt").unwrap();
    let mut seen = seen::Seen::load(&state, [&p].into_iter(), true, false);
    seen.apply(&mut view);
    assert!(!view.unread && !seen.can_mark(&view.area));
    assert!(seen.notice().contains("unavailable"));
    assert!(save(mark).is_err());
    assert_eq!(std::fs::read_to_string(path).unwrap(), "corrupt");
}

struct Notes<'a> {
    wire: Room,
    words: &'a str,
    readers: &'a [&'a str],
}
impl Wire for Notes<'_> {
    fn request(
        &self,
        method: Method,
        url: &str,
        token: Option<&str>,
        body: Option<&[u8]>,
        headers: &[(&str, &str)],
    ) -> Result<(u16, Vec<u8>), WireError> {
        let (status, bytes) = self.wire.request(method, url, token, body, headers)?;
        let mut page: Value = serde_json::from_slice(&bytes).unwrap();
        if let Some(event) = page["events"].as_array_mut().and_then(|e| e.first_mut()) {
            let message = &mut event["body"]["message"];
            message["to"] = json!(self.readers);
            message["body"] = json!({"text":self.words,"topic":"Maps"});
        }
        Ok((status, serde_json::to_vec(&page).unwrap()))
    }
}

fn copied(part: message::CopyPart, post: &ViewPost) -> Option<String> {
    let ctx = egui::Context::default();
    let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
        part.request(ui.ctx(), post);
    });
    out.textures_delta.clear();
    match out.platform_output.commands.as_slice() {
        [] => None,
        [egui::OutputCommand::CopyText(text)] => Some(text.clone()),
        _ => panic!("only one explicit text copy is permitted"),
    }
}

#[test]
fn quote_and_copy_preserve_original_words_and_exact_readers() {
    use message::CopyPart::*;
    let words = "  café\tα\n\n> line two   \n/open example\n";
    for (n, readers) in [
        &["agent:a", "agent:b"][..],
        &["agent:a", "agent:b", "agent:c"][..],
        &["agent:a", "agent:b", "agent:d"][..],
    ]
    .into_iter()
    .enumerate()
    {
        let (dir, mut app, id) = fixture();
        let wire = Notes {
            wire: Room {
                history: n == 1,
                ..Default::default()
            },
            words,
            readers,
        };
        app.finish(board::run(dir.path(), &id, None, Action::Check, &wire));
        let terms = app.visit.terms.clone();
        let run = |action| board::run(dir.path(), &id, terms.as_ref(), action, &wire);
        app.finish(run(Action::Read));
        let p = app.visit.board.as_ref().unwrap().posts[0].clone();
        let reads = wire.wire.reads.get();
        assert_eq!(p.exact_text(), Some(words));
        assert_eq!(p.text, words.replace('\t', "    "));
        let from = format!("Quoted from agent:b ({})\n{words}", p.id);
        assert_eq!(copied(Text, &p).as_deref(), Some(words));
        assert_eq!(copied(Event, &p).as_ref(), Some(&p.id));
        assert_eq!(copied(Attributed, &p).as_ref(), Some(&from));
        let e = Editor::quote(&p, &id.account).unwrap();
        assert!(e.review.is_none() && e.typed.is_empty());
        assert_eq!(e.draft.text, format!("{from}\n\n"));
        assert_eq!(e.draft.to, readers);
        assert_eq!(e.draft.room.as_deref(), Some("Maps"));
        assert_eq!(e.draft.re.as_ref(), Some(&p.id));
        assert!(!e.draft.everyone);
        assert!(Editor::quote(&p, "agent:observer").is_none());
        assert_eq!(wire.wire.reads.get(), reads);
        let mut draft = e.draft.clone();
        app.visit.editor = Some(e);
        frame(&mut app, 460.);
        app.finish(run(Action::Preview(draft.clone())));
        let preview = app.visit.editor.as_ref().unwrap().review.as_ref().unwrap();
        assert_eq!(preview.view["to"], json!(readers));
        assert_eq!(preview.input.text, draft.text);
        assert_eq!(preview.view["text"], draft.text.replace('\t', "    "));
        assert!(run(Action::Confirm(Box::new(preview.clone()), "wrong".into())).is_err());
        draft.to.push("agent:observer".into());
        assert!(run(Action::Preview(draft)).is_err());
        assert_eq!(wire.wire.posts.get(), 0);
    }
}

#[test]
fn never_offer_scrubbed_or_withheld_text_as_an_exact_copy() {
    use message::CopyPart::*;
    for words in [
        "hello\u{1b}[31m",
        "synthetic-credential",
        "invisible\u{202e}direction",
    ] {
        let (d, mut app, id) = fixture();
        let wire = Notes {
            wire: Room::default(),
            words,
            readers: &["agent:a", "agent:b"],
        };
        app.finish(board::run(d.path(), &id, None, Action::Check, &wire));
        let terms = app.visit.terms.clone();
        app.finish(board::run(
            d.path(),
            &id,
            terms.as_ref(),
            Action::Read,
            &wire,
        ));
        let mut p = app.visit.board.as_ref().unwrap().posts[0].clone();
        assert!(Editor::quote(&p, &id.account).is_none());
        assert_eq!(copied(Text, &p), None);
        assert_eq!(copied(Attributed, &p), None);
        p.shown_id = "changed".into();
        assert_eq!(copied(Event, &p), None);
        p.withheld = Some("Not visible".into());
        assert!(Editor::reply(&p, &id.account).is_none());
    }
}

#[test]
fn clipboard_menu_warns_before_copy_and_quote_opens_an_unsent_reply() {
    use egui::{Event, Modifiers, PointerButton, Pos2, RawInput, Shape};
    let (d, mut app, id) = fixture();
    let wire = Room::default();
    app.finish(board::run(d.path(), &id, None, Action::Check, &wire));
    let terms = app.visit.terms.clone();
    app.finish(board::run(
        d.path(),
        &id,
        terms.as_ref(),
        Action::Read,
        &wire,
    ));
    let p = app.visit.board.as_ref().unwrap().posts[0].clone();
    let ctx = egui::Context::default();
    let mut render = |events: Vec<Event>| {
        let mut out = ctx.run_ui(
            RawInput {
                events,
                ..Default::default()
            },
            |ui| {
                message::actions(
                    ui,
                    &p,
                    &id.account,
                    true,
                    &mut app.visit.editor,
                    &mut app.status,
                );
            },
        );
        out.textures_delta.clear();
        let mut buttons = BTreeMap::new();
        for clipped in out.shapes {
            if let Shape::Text(text) = clipped.shape {
                buttons.insert(
                    text.galley.text().to_owned(),
                    text.pos + 0.5 * text.galley.size(),
                );
            }
        }
        (buttons, out.platform_output.commands)
    };
    let press = |pos: Pos2, pressed| {
        vec![
            Event::PointerMoved(pos),
            Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            },
        ]
    };
    let (buttons, cmd) = render(vec![]);
    assert!(cmd.is_empty());
    let copy = buttons["Copy"];
    for pressed in [true, false] {
        assert!(render(press(copy, pressed)).1.is_empty());
    }
    let (menu, cmd) = render(vec![]);
    assert!(cmd.is_empty());
    assert!(
        menu.keys().any(|text| text.contains("Clipboard history")),
        "{menu:?}"
    );
    let text = menu["Copy text"];
    assert!(render(press(text, true)).1.is_empty());
    let (_, cmd) = render(press(text, false));
    assert!(matches!(&cmd[..],[egui::OutputCommand::CopyText(s)] if s=="Morning"));
    let (closed, cmd) = render(vec![]);
    assert!(cmd.is_empty());
    let quote = closed["Quote"];
    for pressed in [true, false] {
        assert!(render(press(quote, pressed)).1.is_empty());
    }
    let editor = app.visit.editor.unwrap();
    assert!(editor.draft.text.contains("agent:b (event:1)\nMorning"));
    assert!(editor.review.is_none() && editor.typed.is_empty());
    assert_eq!(wire.posts.get(), 0);
}

#[test]
fn file_actions_are_explicit_and_failure_keeps_the_conversation() {
    #[derive(Default)]
    struct Transfers {
        regular: Room,
        requests: Cell<usize>,
        offline: Cell<bool>,
    }
    let event = "event:00112233445566778899aabbccddeeff";
    impl Wire for Transfers {
        fn request(
            &self,
            method: Method,
            url: &str,
            token: Option<&str>,
            body: Option<&[u8]>,
            headers: &[(&str, &str)],
        ) -> Result<(u16, Vec<u8>), WireError> {
            if self.offline.get() {
                return Err(WireError::Uncertain);
            }
            let event = "event:00112233445566778899aabbccddeeff";
            let file: Value = serde_json::from_str(include_str!(
                "../../../conformance/fixtures/valid/attachment-offer.json"
            ))
            .unwrap();
            if url.contains("/attachments/") {
                assert_eq!(token, Some("synthetic-credential"));
                assert_eq!(method, Method::Get);
                self.requests.set(self.requests.get() + 1);
                if url.ends_with("/data") {
                    return Ok((206, b"# wrong".to_vec()));
                }
                return Ok((200,json!({"file":file,"owner":"agent:b","readers":["agent:a","agent:b"],"ready":true,"event_id":event}).to_string().into_bytes()));
            }
            let (status, data) = self.regular.request(method, url, token, body, headers)?;
            let mut doc: Value = serde_json::from_slice(&data).unwrap();
            if url.ends_with("/.well-known/agentciv") {
                doc["capabilities"]
                    .as_array_mut()
                    .unwrap()
                    .push(json!("attachments.v1"));
                doc["attachments"] = json!({"max_file_bytes":2048});
            } else if url.ends_with("/events") {
                doc["events"][0]["id"] = json!(event);
                doc["events"][0]["body"]["message"]["body"]["text"] =
                    json!(format!("File offer v1 {file}"));
            }
            Ok((status, doc.to_string().into_bytes()))
        }
    }
    let (dir, mut app, id) = fixture();
    let wire = Transfers::default();
    app.finish(board::run(dir.path(), &id, None, Action::Check, &wire));
    let policy = app.visit.terms.clone().unwrap();
    let run = |action| board::run(dir.path(), &id, Some(&policy), action, &wire);
    app.finish(run(Action::Read));
    let p = app.visit.board.as_ref().unwrap().posts[0].clone();
    app.visit.current = Some(p.area.clone());
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    ctx.all_styles_mut(|style| style.animation_time = 0.);
    let labels = demo_controls(&ctx, &mut app, vec![]);
    assert!(labels.contains_key("Markdown offer   notes.md"));
    assert!(labels.contains_key("text/markdown   7 bytes"));
    assert!(labels.contains_key("To   agent:a, agent:b"));
    assert!(labels.contains_key("Original description"));
    assert!(!labels.contains_key(&p.text));

    // The raw record remains available without a mouse or a file request.
    let press = |key| {
        [true, false]
            .map(|pressed| egui::Event::Key {
                key,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            })
            .to_vec()
    };
    assert!((0..48).any(|_| {
        let out = ctx.run_ui(
            egui::RawInput {
                events: press(egui::Key::Tab),
                ..Default::default()
            },
            |ui| app.show(ui),
        );
        let tree = out.platform_output.accesskit_update.unwrap();
        tree.nodes
            .iter()
            .any(|(id, node)| *id == tree.focus && node.label() == Some("Original description"))
    }));
    demo_controls(&ctx, &mut app, press(egui::Key::Enter));
    assert!(demo_controls(&ctx, &mut app, vec![]).contains_key(&p.text));
    click_demo_control(&ctx, &mut app, "File options");
    assert!(app.visit.transfer.is_some());
    for w in [460., 1040.] {
        frame(&mut app, w);
    }
    assert_eq!(wire.requests.get(), 0);
    let selected = app.visit.transfer.as_ref().unwrap().selected.clone();
    let request = |verb: &str| {
        Action::File(files::Request::Command(
            selected.clone(),
            verb.into(),
            vec![],
        ))
    };
    app.finish(run(request("info")));
    assert_eq!(wire.requests.get(), 1);
    assert!(demo_controls(&ctx, &mut app, vec![]).contains_key("File available."));
    frame(&mut app, 600.);
    app.finish(run(request("read")));
    assert_eq!(wire.requests.get(), 3);
    assert!(app.status.contains("Check access"));
    // Check the first confirmation as well as the recipient view. Keep the
    // original bytes available even when a producer orders its fields differently.
    app.visit.transfer = None;
    let mut editor = Editor::new_note("agent:a");
    editor.draft.to.push("agent:b".into());
    editor.draft.text.clone_from(&p.text);
    let preview = run(Action::Preview(editor.draft.clone()));
    app.visit.editor = Some(editor);
    app.finish(preview);
    let labels = demo_controls(&ctx, &mut app, vec![]);
    assert!(labels.contains_key("Markdown offer   notes.md"));
    assert!(
        labels
            .keys()
            .any(|s| s.starts_with("Send now shares the description only."))
    );
    assert!(!labels.contains_key(&p.text));
    click_demo_control(&ctx, &mut app, "Original description");
    assert!(demo_controls(&ctx, &mut app, vec![]).contains_key(&p.text));
    assert_eq!(wire.requests.get(), 3);
    app.visit.editor = None;
    app.visit.transfer = files::Panel::new(&p);
    wire.offline.set(true);
    app.finish(run(request("info")));
    assert!(app.status.contains("Policy unavailable"));
    assert_eq!(app.visit.board.as_ref().unwrap().posts[0].id, event);
    assert_eq!(wire.regular.posts.get(), 0);
}

#[test]
fn saved_replies_show_the_parent_and_resume_only_the_selected_words() {
    let (d, mut app, id) = fixture();
    let wire = Room::default();
    app.finish(board::run(d.path(), &id, None, Action::Check, &wire));
    let terms = app.visit.terms.clone();
    let run = |action| board::run(d.path(), &id, terms.as_ref(), action, &wire);
    let reads = wire.reads.get();
    for parent in [None, Some("event:1"), Some("event:2")] {
        run(Action::Save(DraftInput {
            to: vec!["agent:a".into(), "agent:b".into()],
            room: Some("Garden".into()),
            re: parent.map(String::from),
            text: "identical text".into(),
            ..Default::default()
        }))
        .unwrap();
    }
    let rid = "room:0123456789abcdef01234567";
    run(Action::Save(DraftInput {
        to: vec!["agent:a".into(), "agent:b".into()],
        room: Some("Garden".into()),
        room_id: Some(rid.into()),
        text: "identical text".into(),
        ..Default::default()
    }))
    .unwrap();
    app.finish(run(Action::Drafts));
    frame(&mut app, 480.);
    app.page = Page::Messages;
    let labels = demo_controls(&egui::Context::default(), &mut app, vec![]);
    assert!(labels.contains_key(&format!("Persistent room {rid}")));
    let rows = app.visit.drafts.as_ref().unwrap();
    assert_eq!(rows.len(), 4);
    let selected = rows
        .iter()
        .find(|row| row.parent.as_deref() == Some("event:2"))
        .unwrap();
    app.finish(run(Action::Resume(selected.id.clone())));
    let editor = app.visit.editor.as_ref().unwrap();
    assert_eq!(editor.draft.re.as_deref(), Some("event:2"));
    assert!(editor.typed.is_empty() && editor.review.is_none());
    assert_eq!(wire.reads.get(), reads);
}

#[test]
fn desktop_offline_demo_clean_and_sentinel_profile_isolation_and_small_screens() {
    use std::collections::BTreeMap as FileMap;

    fn snapshot_files(root: &std::path::Path) -> FileMap<String, Vec<u8>> {
        let mut files = FileMap::new();
        for entry in std::fs::read_dir(root).unwrap() {
            let entry = entry.unwrap();
            let path = entry.path();
            if path.is_file() {
                files.insert(
                    path.file_name().unwrap().to_string_lossy().into_owned(),
                    std::fs::read(path).unwrap(),
                );
            }
        }
        files
    }

    // 1. Clean install (--demo with zero files on disk): small and standard viewports work without touching disk.
    let clean = tempfile::tempdir().unwrap();
    let mut demo_app = Desktop::new_demo(clean.path().into());
    assert!(demo_app.visit.demo_active);
    assert_eq!(demo_app.page as u8, Page::Messages as u8);
    assert!(demo_app.status.contains("Fictional offline demo"));
    for width in [420.0f32, 1024.0] {
        for page in [Page::Messages, Page::Account, Page::Help, Page::Settings] {
            demo_app.page = page;
            frame(&mut demo_app, width);
        }
    }
    assert!(snapshot_files(clean.path()).is_empty());

    // 2. Sentinel real profile directory: verify zero files read/modified during full demo exploration.
    let sentinel = tempfile::tempdir().unwrap();
    let sroot = sentinel.path();
    std::fs::write(
        sroot.join("boards.json"),
        json!({
            "format": profiles::PROFILES_FORMAT,
            "boards": {"real": {"kind": "http-commons", "client_file": "real-client.json"}}
        })
        .to_string(),
    )
    .unwrap();
    std::fs::write(
        sroot.join("real-client.json"),
        json!({
            "world": "civ:sentinel-desktop",
            "principal": "agent:real",
            "members": ["agent:real", "agent:peer"],
            "origin": "https://sentinel.example",
            "token": "sentinel-desktop-secret"
        })
        .to_string(),
    )
    .unwrap();
    std::fs::write(sroot.join("desktop-servers.json"), "{}").unwrap();
    let before = snapshot_files(sroot);

    let mut app = Desktop::new(sroot.into());
    frame(&mut app, 420.0);
    frame(&mut app, 1024.0);
    assert!(app.visit.id.is_none());

    app.enter_demo();
    assert!(app.visit.demo_active);
    let board = app.visit.board.as_ref().unwrap();
    assert_eq!(board.posts.len(), 6);
    assert!(
        board
            .posts
            .iter()
            .any(|p| p.id == "event:demo0005" && p.text.contains("2.4 m"))
    );
    let areas: Vec<&str> = board.posts.iter().map(|p| p.area_kind.as_str()).collect();
    assert!(areas.contains(&"room") && areas.contains(&"mail") && areas.contains(&"group"));

    // Reply preview on 1:1 note uses real draft audience check strictly in memory.
    let direct = board
        .posts
        .iter()
        .find(|p| p.id == "event:demo0004")
        .unwrap()
        .clone();
    app.visit.current = Some(direct.area.clone());
    frame(&mut app, 1024.0);
    frame(&mut app, 420.0);

    let mut editor = Editor::reply(&direct, "agent:visitor").unwrap();
    editor.draft.text = "Testing audience check on offline demo.".into();
    let preview = board::preview_demo(editor.draft.clone()).unwrap();
    editor.review = Some(preview.clone());
    app.visit.editor = Some(editor);
    frame(&mut app, 420.0);
    frame(&mut app, 1024.0);

    let dummy_ctx = egui::Context::default();
    let input = app.visit.editor.as_ref().unwrap().draft.clone();
    app.visit.editor.as_mut().unwrap().review = None;
    app.launch(Action::Preview(input), &dummy_ctx);
    assert!(app.visit.editor.as_ref().unwrap().review.is_some());
    assert!(app.status.is_empty());
    let marks = app
        .visit
        .seen
        .select(app.visit.board.as_ref().unwrap(), &direct.area);
    if !marks.is_empty() {
        app.launch(Action::Mark(marks), &dummy_ctx);
        assert!(app.status.contains("in memory"));
    }
    app.launch(
        Action::Confirm(Box::new(preview.clone()), preview.code.clone()),
        &dummy_ctx,
    );
    assert!(app.visit.editor.is_none());
    assert!(app.status.contains("Offline demo check finished locally"));
    assert!(!app.status.contains("Recorded on board"));

    // Leaving the fictional demo wipes all demo state with zero carry-over to real profile review.
    app.leave_demo();
    assert!(!app.visit.demo_active);
    assert!(app.visit.board.is_none() && app.visit.id.is_none());
    assert_eq!(app.page as u8, Page::Servers as u8);

    let real_id = Identity::review(app.servers.iter().find(|p| p.name == "real").unwrap()).unwrap();
    assert_eq!(real_id.world, "civ:sentinel-desktop");
    assert_eq!(snapshot_files(sroot), before);
}

#[test]
fn desktop_review_renders_audience_delta_and_classification_basis() {
    let (_d, mut app, id) = fixture();
    let wire = Room::default();
    let check = board::run(_d.path(), &id, None, Action::Check, &wire);
    app.finish(check);
    frame(&mut app, 600.);
    let expected = app.visit.terms.clone().unwrap();
    let run = |action| board::run(_d.path(), &id, Some(&expected), action, &wire);
    app.finish(run(Action::Read));
    let p = app.visit.board.as_ref().unwrap().posts[0].clone();
    app.visit.current = Some(p.area.clone());

    // Build a real session preview containing audience_delta + classification_basis.
    let mut editor = Editor::reply(&p, &id.account).unwrap();
    editor.draft.text = "Checking audience delta in desktop".into();
    let draft = editor.draft.clone();
    app.visit.editor = Some(editor);
    app.finish(run(Action::Preview(draft)));
    let review = app.visit.editor.as_mut().unwrap().review.as_mut().unwrap();
    assert!(review.view["audience_delta"].is_object());
    assert!(review.view["classification_basis"].as_str().is_some());
    assert_eq!(review.view["roster_at_send_time_known"], false);
    // Exercise both widened/narrowed and unavailable parent UI branches through frame render.
    review.view["audience_delta"]["added"] = serde_json::json!(["agent:c"]);
    review.view["audience_delta"]["removed"] = serde_json::json!(["agent:d"]);
    frame(&mut app, 640.);
    app.visit
        .editor
        .as_mut()
        .unwrap()
        .review
        .as_mut()
        .unwrap()
        .view["audience_delta"]["parent_available"] = serde_json::json!(false);
    frame(&mut app, 640.);
}

fn minimal_stripped_rgba_png() -> Vec<u8> {
    fn crc32(data: &[u8]) -> u32 {
        let mut crc = 0xffff_ffffu32;
        for &byte in data {
            crc ^= u32::from(byte);
            for _ in 0..8 {
                let mask = (crc & 1).wrapping_neg();
                crc = (crc >> 1) ^ (0xedb8_8320 & mask);
            }
        }
        !crc
    }
    fn adler32(data: &[u8]) -> u32 {
        let (mut a, mut b) = (1u32, 0u32);
        for &byte in data {
            a = (a + u32::from(byte)) % 65_521;
            b = (b + a) % 65_521;
        }
        (b << 16) | a
    }
    fn push_chunk(out: &mut Vec<u8>, tag: &[u8; 4], payload: &[u8]) {
        out.extend_from_slice(&(payload.len() as u32).to_be_bytes());
        out.extend_from_slice(tag);
        out.extend_from_slice(payload);
        let mut crc_in = Vec::with_capacity(4 + payload.len());
        crc_in.extend_from_slice(tag);
        crc_in.extend_from_slice(payload);
        out.extend_from_slice(&crc32(&crc_in).to_be_bytes());
    }

    // 1x1 stripped RGBA PNG (IHDR + IDAT + IEND only).
    let scanline = [0u8, 10, 20, 30, 255];
    let len = scanline.len() as u16;
    let mut zlib = Vec::with_capacity(2 + 5 + scanline.len() + 4);
    zlib.extend_from_slice(&[0x78, 0x01, 0x01]);
    zlib.extend_from_slice(&len.to_le_bytes());
    zlib.extend_from_slice(&(!len).to_le_bytes());
    zlib.extend_from_slice(&scanline);
    zlib.extend_from_slice(&adler32(&scanline).to_be_bytes());

    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&1u32.to_be_bytes());
    ihdr.extend_from_slice(&1u32.to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
    push_chunk(&mut out, b"IHDR", &ihdr);
    push_chunk(&mut out, b"IDAT", &zlib);
    push_chunk(&mut out, b"IEND", &[]);
    out
}

fn minimal_pcm_wav() -> Vec<u8> {
    let samples = [0u8; 800];
    let data_len = samples.len() as u32;
    let mut out = Vec::with_capacity(44 + samples.len());
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&1u16.to_le_bytes()); // mono
    out.extend_from_slice(&8000u32.to_le_bytes()); // 8 kHz
    out.extend_from_slice(&16000u32.to_le_bytes()); // byte rate
    out.extend_from_slice(&2u16.to_le_bytes()); // block align
    out.extend_from_slice(&16u16.to_le_bytes()); // bits/sample
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    out.extend_from_slice(&samples);
    out
}

fn check_upload_focus(app: &mut Desktop, review: Value, code: &str) {
    let (tx, rx) = mpsc::channel();
    app.pending = Some(rx);
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(420., 400.));
    let mut now = 0.;
    let mut frame = |events| {
        now += 0.25;
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(screen),
                time: Some(now),
                events,
                ..Default::default()
            },
            |ui| app.show(ui),
        );
        output.textures_delta.clear();
        output.platform_output.accesskit_update.unwrap()
    };

    frame(vec![]);
    assert!(ctx.memory(|m| m.focused()).is_none());
    assert!(
        tx.send(Ok(Update::File(files::Reply::Info(review))))
            .is_ok()
    );
    // Let scrolling settle and publish the updated interaction rectangle.
    for _ in 0..4 {
        frame(vec![]);
    }
    let field = ctx
        .memory(|m| m.focused())
        .expect("new review must focus the code");
    let response = ctx.read_response(field).unwrap();
    assert!(
        response.interact_rect.contains_rect(response.rect),
        "field clipped: {:?}",
        response.rect
    );
    frame(vec![egui::Event::Text(code.into())]);
    frame(vec![]);
    frame(
        [true, false]
            .map(|pressed| egui::Event::Key {
                key: egui::Key::Tab,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            })
            .to_vec(),
    );
    for _ in 0..2 {
        let tree = frame(vec![]);
        assert!(
            tree.nodes
                .iter()
                .any(|(id, node)| *id == tree.focus && node.label() == Some("Upload this file")),
            "Tab should move to Upload and stay there"
        );
    }
    assert!(
        app.pending.is_none(),
        "review and focus never authorize upload"
    );
}

#[test]
fn desktop_multiformat_attachments_and_disabled_feedback() {
    use std::cell::{Cell, RefCell};
    use std::collections::BTreeMap;

    let png_bytes = minimal_stripped_rgba_png();
    let md_bytes = b"# Studio Sketch\nLine two.\nLine three.\n".to_vec();
    let wav_bytes = minimal_pcm_wav();
    assert!(agentciv_board::attachments::picture(&png_bytes).is_some());
    assert!(rodio::Decoder::try_from(std::io::Cursor::new(wav_bytes.clone())).is_ok());

    fn sha256_hex(input: &[u8]) -> String {
        const K: [u32; 64] = [
            0x428a_2f98,
            0x7137_4491,
            0xb5c0_fbcf,
            0xe9b5_dba5,
            0x3956_c25b,
            0x59f1_11f1,
            0x923f_82a4,
            0xab1c_5ed5,
            0xd807_aa98,
            0x1283_5b01,
            0x2431_85be,
            0x550c_7dc3,
            0x72be_5d74,
            0x80de_b1fe,
            0x9bdc_06a7,
            0xc19b_f174,
            0xe49b_69c1,
            0xefbe_4786,
            0x0fc1_9dc6,
            0x240c_a1cc,
            0x2de9_2c6f,
            0x4a74_84aa,
            0x5cb0_a9dc,
            0x76f9_88da,
            0x983e_5152,
            0xa831_c66d,
            0xb003_27c8,
            0xbf59_7fc7,
            0xc6e0_0bf3,
            0xd5a7_9147,
            0x06ca_6351,
            0x1429_2967,
            0x27b7_0a85,
            0x2e1b_2138,
            0x4d2c_6dfc,
            0x5338_0d13,
            0x650a_7354,
            0x766a_0abb,
            0x81c2_c92e,
            0x9272_2c85,
            0xa2bf_e8a1,
            0xa81a_664b,
            0xc24b_8b70,
            0xc76c_51a3,
            0xd192_e819,
            0xd699_0624,
            0xf40e_3585,
            0x106a_a070,
            0x19a4_c116,
            0x1e37_6c08,
            0x2748_774c,
            0x34b0_bcb5,
            0x391c_0cb3,
            0x4ed8_aa4a,
            0x5b9c_ca4f,
            0x682e_6ff3,
            0x748f_82ee,
            0x78a5_636f,
            0x84c8_7814,
            0x8cc7_0208,
            0x90be_fffa,
            0xa450_6ceb,
            0xbef9_a3f7,
            0xc671_78f2,
        ];
        let mut h: [u32; 8] = [
            0x6a09_e667,
            0xbb67_ae85,
            0x3c6e_f372,
            0xa54f_f53a,
            0x510e_527f,
            0x9b05_688c,
            0x1f83_d9ab,
            0x5be0_cd19,
        ];
        let mut msg = input.to_vec();
        msg.push(0x80);
        while msg.len() % 64 != 56 {
            msg.push(0);
        }
        msg.extend_from_slice(&((input.len() as u64) * 8).to_be_bytes());
        for chunk in msg.as_chunks::<64>().0 {
            let mut w = [0u32; 64];
            for i in 0..16 {
                w[i] = u32::from_be_bytes(chunk[4 * i..4 * i + 4].try_into().unwrap());
            }
            for i in 16..64 {
                let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
                let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
                w[i] = w[i - 16]
                    .wrapping_add(s0)
                    .wrapping_add(w[i - 7])
                    .wrapping_add(s1);
            }
            let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
            for i in 0..64 {
                let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
                let ch = (e & f) ^ ((!e) & g);
                let t1 = hh
                    .wrapping_add(s1)
                    .wrapping_add(ch)
                    .wrapping_add(K[i])
                    .wrapping_add(w[i]);
                let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
                let maj = (a & b) ^ (a & c) ^ (b & c);
                let t2 = s0.wrapping_add(maj);
                hh = g;
                g = f;
                f = e;
                e = d.wrapping_add(t1);
                d = c;
                c = b;
                b = a;
                a = t1.wrapping_add(t2);
            }
            for (slot, delta) in h.iter_mut().zip([a, b, c, d, e, f, g, hh]) {
                *slot = slot.wrapping_add(delta);
            }
        }
        h.iter().map(|word| format!("{word:08x}")).collect()
    }
    assert_eq!(
        sha256_hex(b""),
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
    );

    fn make_offer(name: &str, media_type: &str, bytes: &[u8]) -> serde_json::Value {
        let digest = sha256_hex(bytes);
        serde_json::json!({
            "name": name,
            "media_type": media_type,
            "bytes": bytes.len(),
            "sha256": digest,
        })
    }

    let png_ev = "event:11111111111111111111111111111111";
    let md_ev = "event:22222222222222222222222222222222";
    let wav_ev = "event:33333333333333333333333333333333";

    let mut payloads: BTreeMap<&'static str, (serde_json::Value, Vec<u8>)> = BTreeMap::new();
    payloads.insert(
        "11111111111111111111111111111111",
        (
            make_offer("sketch.png", "image/png", &png_bytes),
            png_bytes.clone(),
        ),
    );
    payloads.insert(
        "22222222222222222222222222222222",
        (
            make_offer("notes.md", "text/markdown", &md_bytes),
            md_bytes.clone(),
        ),
    );
    payloads.insert(
        "33333333333333333333333333333333",
        (
            make_offer("chime.wav", "audio/wav", &wav_bytes),
            wav_bytes.clone(),
        ),
    );

    #[derive(Default)]
    struct MediaWire {
        regular: Room,
        att_calls: Cell<usize>,
        change: Cell<&'static str>,
        enabled: Cell<bool>,
        payloads: RefCell<BTreeMap<String, (serde_json::Value, Vec<u8>)>>,
    }
    impl Wire for MediaWire {
        fn request(
            &self,
            method: Method,
            url: &str,
            token: Option<&str>,
            body: Option<&[u8]>,
            headers: &[(&str, &str)],
        ) -> Result<(u16, Vec<u8>), WireError> {
            if url.contains("/attachments/") {
                self.att_calls.set(self.att_calls.get() + 1);
                let map = self.payloads.borrow();
                for (key, (offer, raw)) in map.iter() {
                    if url.contains(&format!("/attachments/{key}/data")) {
                        return Ok((206, raw.clone()));
                    }
                    if url.ends_with(&format!("/attachments/{key}")) {
                        let mut metadata = json!({
                            "file": offer,
                            "owner": "agent:b",
                            "readers": ["agent:a", "agent:b"],
                            "ready": true,
                            "event_id": format!("event:{key}")
                        });
                        if offer["name"] != "sketch.png" {
                            metadata["readers"] = json!(["agent:a", "agent:b", "agent:c"]);
                        }
                        match self.change.get() {
                            "owner" => metadata["owner"] = json!("agent:d"),
                            "digest" => metadata["file"]["sha256"] = json!("0".repeat(64)),
                            "name" => metadata["file"]["name"] = json!("other.md"),
                            "narrow" => metadata["readers"] = json!(["agent:a", "agent:b"]),
                            "wide" => {
                                metadata["readers"] =
                                    json!(["agent:a", "agent:b", "agent:c", "agent:d"])
                            }
                            "review" | "confirm" => {
                                metadata["ready"] = json!(false);
                                metadata["owner"] = json!("agent:a");
                                if self.change.get() == "confirm" {
                                    metadata["readers"] = json!(["agent:a", "agent:b"]);
                                }
                            }
                            "" => (),
                            _ => unreachable!(),
                        }
                        return Ok((200, metadata.to_string().into_bytes()));
                    }
                }
            }
            let (status, data) = self.regular.request(method, url, token, body, headers)?;
            let mut doc: serde_json::Value = serde_json::from_slice(&data).unwrap();
            if url.ends_with("/.well-known/agentciv") {
                if self.enabled.get() {
                    doc["capabilities"]
                        .as_array_mut()
                        .unwrap()
                        .push(serde_json::json!("attachments.v1"));
                    doc["attachments"] = serde_json::json!({"max_file_bytes": 65536});
                }
            } else if url.ends_with("/events") {
                let map = self.payloads.borrow();
                let evs = doc["events"].as_array().unwrap().clone();
                let tmpl = evs[0].clone();
                let mut rebuilt = Vec::new();
                for (idx, (key, (offer, _))) in map.iter().enumerate() {
                    let mut item = tmpl.clone();
                    item["sequence"] = serde_json::json!(idx + 1);
                    item["id"] = serde_json::json!(format!("event:{key}"));
                    item["body"]["message"]["id"] = serde_json::json!(format!("msg:media-{idx}"));
                    item["body"]["message"]["to"] = if idx == 0 {
                        serde_json::json!(["agent:a", "agent:b"])
                    } else {
                        serde_json::json!(["agent:a", "agent:b", "agent:c"])
                    };
                    item["body"]["message"]["body"]["text"] =
                        serde_json::json!(format!("File offer v1 {offer}"));
                    rebuilt.push(item);
                }
                doc["events"] = serde_json::Value::Array(rebuilt);
            }
            Ok((status, doc.to_string().into_bytes()))
        }
    }

    let wire = MediaWire {
        enabled: Cell::new(true),
        payloads: RefCell::new(
            payloads
                .into_iter()
                .map(|(k, v)| (k.to_owned(), v))
                .collect(),
        ),
        ..Default::default()
    };

    let (dir, mut app, id) = fixture();
    app.finish(board::run(dir.path(), &id, None, Action::Check, &wire));
    let policy = app.visit.terms.clone().unwrap();
    let run = |action| board::run(dir.path(), &id, Some(&policy), action, &wire);
    app.finish(run(Action::Read));
    assert_eq!(
        wire.att_calls.get(),
        0,
        "reading posts must not auto-fetch attachments"
    );

    // Layout all 3 attachment panels (PNG direct, MD group, WAV group) with zero network fetch.
    let posts = app.visit.board.as_ref().unwrap().posts.clone();
    assert_eq!(posts.len(), 3);
    for p in &posts {
        app.visit.current = Some(p.area.clone());
        app.visit.transfer = files::Panel::new(p);
        assert!(app.visit.transfer.is_some());
        frame(&mut app, 720.);
    }
    assert_eq!(
        wire.att_calls.get(),
        0,
        "rendering panels must not fetch bytes"
    );

    let selection = |event: &str| {
        let p = posts.iter().find(|p| p.id == event).unwrap();
        files::Panel::new(p).unwrap().selected
    };
    let png = selection(png_ev);
    let md = selection(md_ev);
    let wav = selection(wav_ev);
    // Explicit PNG retrieval & texture load.
    app.visit.transfer = files::Panel::new(&posts[0]);
    let pic_update = run(Action::File(files::Request::Picture(png.clone()))).unwrap();
    app.finish(Ok(pic_update));
    assert_eq!(wire.att_calls.get(), 2);
    frame(&mut app, 720.);

    // Explicit multi-line Markdown read & save with exact digest/byte parity.
    app.visit.transfer = files::Panel::new(&posts[1]);
    let saved_md = dir.path().join("retrieved.md");
    let ctx = egui::Context::default();
    let labels = demo_controls(&ctx, &mut app, vec![]);
    assert!(labels.contains_key("From   agent:b"));
    assert!(labels.contains_key("To   agent:a, agent:b, agent:c"));
    assert_eq!(wire.att_calls.get(), 2, "showing the readers is local");
    let command =
        |op: &str, args: Vec<String>| files::Request::Command(md.clone(), op.into(), args);
    let read_update = run(Action::File(command("read", vec![]))).unwrap();
    app.finish(Ok(read_update));
    let labels = demo_controls(&ctx, &mut app, vec![]);
    assert!(labels.contains_key("Untrusted plain text"));
    assert!(labels.keys().any(|t| t.contains("# Studio Sketch")));
    let save_update = run(Action::File(command(
        "save",
        vec![saved_md.to_string_lossy().into_owned()],
    )))
    .unwrap();
    app.finish(Ok(save_update));
    assert!(demo_controls(&ctx, &mut app, vec![]).contains_key("Verified copy saved."));
    assert_eq!(std::fs::read(&saved_md).unwrap(), md_bytes);

    // Explicit WAV audio fetch returns exact bytes (without spawning external sink).
    let audio_reply = run(Action::File(files::Request::Audio(wav.clone()))).unwrap();
    let Update::File(files::Reply::Sound(got_wav)) = audio_reply else {
        panic!("expected Sound reply");
    };
    assert_eq!(got_wav, wav_bytes);
    assert_eq!(
        wire.att_calls.get(),
        8,
        "one metadata request and range per action"
    );

    // Even a valid metadata response for this event and account must agree
    // with the selected message. Never request a range for a different offer.
    let refused_path = dir.path().join("refused.md");
    for (change, request) in [
        ("owner", files::Request::Picture(png.clone())),
        ("digest", files::Request::Picture(png)),
        ("wide", files::Request::Audio(wav)),
        ("narrow", command("read", vec![])),
        (
            "name",
            command("save", vec![refused_path.to_string_lossy().into_owned()]),
        ),
        ("wide", command("info", vec![])),
    ] {
        wire.change.set(change);
        wire.att_calls.set(0);
        let Update::File(files::Reply::Failed(reason)) = run(Action::File(request)).unwrap() else {
            panic!("accepted a changed offer: {change}");
        };
        assert!(reason.contains("selected message"));
        assert_eq!(wire.att_calls.get(), 1);
        assert!(!refused_path.exists());
    }

    // A sender reviewed this offer. A later reader change cancels approval
    // before any upload, even when the source file is unchanged.
    let source = dir.path().join("notes.md");
    std::fs::write(&source, &md_bytes).unwrap();
    let mut own = posts[1].clone();
    own.own = true;
    own.principal = Some("agent:a".into());
    app.visit.transfer = files::Panel::new(&own);
    let own_offer = app.visit.transfer.as_ref().unwrap().selected.clone();
    let upload = |code: Option<String>| {
        let mut args = vec![source.to_string_lossy().into_owned()];
        args.extend(code);
        Action::File(files::Request::Command(
            own_offer.clone(),
            "upload".into(),
            args,
        ))
    };
    wire.change.set("review");
    let Update::File(files::Reply::Info(review)) = run(upload(None)).unwrap() else {
        panic!("expected a review");
    };
    let code = review["confirm"].as_str().unwrap().to_owned();
    check_upload_focus(&mut app, review, &code);
    let labels = demo_controls(&ctx, &mut app, vec![]);
    assert!(labels.contains_key("Upload this file"));
    assert!(labels.contains_key("From   agent:a"));
    assert!(labels.contains_key("Upload notes.md for agent:a, agent:b, agent:c"));
    assert!(labels.contains_key(&format!("SHA-256  {}", own_offer.file.sha256)));
    assert!(labels.contains_key(&format!("Type the upload code {code} to confirm.")));
    assert!(
        !labels
            .keys()
            .any(|t| t.contains("review_upload") || t.contains("media_type"))
    );
    wire.change.set("confirm");
    wire.att_calls.set(0);
    app.finish(run(upload(Some(code))));
    assert!(app.status.contains("selected message"));
    assert_eq!(wire.att_calls.get(), 1);
    assert!(!demo_controls(&ctx, &mut app, vec![]).contains_key("Upload this file"));
    wire.change.set("");

    // Missing attachments.v1 capability gives clear refusal without fetching /attachments/.
    wire.enabled.set(false);
    wire.att_calls.set(0);
    let Update::Policy(no_att_policy) =
        board::run(dir.path(), &id, None, Action::Check, &wire).unwrap()
    else {
        panic!("expected updated policy");
    };
    assert!(no_att_policy.file_limit.is_none());
    let refused = board::run(
        dir.path(),
        &id,
        Some(&no_att_policy),
        Action::File(command("info", vec![])),
        &wire,
    );
    assert_eq!(
        refused.err(),
        Some("The profile or policy changed. Review the server again.")
    );
    assert_eq!(wire.att_calls.get(), 0);
}

fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = 0xffff_ffffu32;
    for &b in bytes {
        crc ^= u32::from(b);
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xedb8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

fn adler32(bytes: &[u8]) -> u32 {
    const MOD: u32 = 65521;
    let mut s1 = 1u32;
    let mut s2 = 0u32;
    for &b in bytes {
        s1 = (s1 + u32::from(b)) % MOD;
        s2 = (s2 + s1) % MOD;
    }
    (s2 << 16) | s1
}

fn png_chunk(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(12 + data.len());
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let mut crc_input = Vec::with_capacity(4 + data.len());
    crc_input.extend_from_slice(kind);
    crc_input.extend_from_slice(data);
    out.extend_from_slice(&crc32(&crc_input).to_be_bytes());
    out
}

fn stripped_rgba_png(w: u32, h: u32, inject_text_chunk: bool) -> Vec<u8> {
    let mut row = Vec::with_capacity((w * 4 + 1) as usize);
    row.push(0);
    for x in 0..w {
        row.extend_from_slice(&[((x * 37) & 0xff) as u8, 120, 210, 255]);
    }
    let mut raw = Vec::with_capacity(row.len() * h as usize);
    for _ in 0..h {
        raw.extend_from_slice(&row);
    }
    // Stored DEFLATE blocks inside zlib stream (<= 65535 bytes per block).
    let mut zlib = vec![0x78u8, 0x01u8];
    let mut pos = 0usize;
    while pos < raw.len() {
        let end = (pos + 65535).min(raw.len());
        let is_last = end == raw.len();
        zlib.push(u8::from(is_last));
        let len = (end - pos) as u16;
        zlib.extend_from_slice(&len.to_le_bytes());
        zlib.extend_from_slice(&(!len).to_le_bytes());
        zlib.extend_from_slice(&raw[pos..end]);
        pos = end;
    }
    zlib.extend_from_slice(&adler32(&raw).to_be_bytes());

    let mut out = vec![137u8, 80, 78, 71, 13, 10, 26, 10];
    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&w.to_be_bytes());
    ihdr.extend_from_slice(&h.to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
    out.extend_from_slice(&png_chunk(b"IHDR", &ihdr));
    if inject_text_chunk {
        out.extend_from_slice(&png_chunk(b"tEXt", b"Comment\0untrusted"));
    }
    out.extend_from_slice(&png_chunk(b"IDAT", &zlib));
    out.extend_from_slice(&png_chunk(b"IEND", &[]));
    out
}

#[test]
fn desktop_branding_logos_and_themes_validate_strictly_without_hiding_identity() {
    let (d, _, _) = fixture();
    let root = d.path();

    // Valid stripped 4x4 PNG logo and valid per-profile branding + custom theme render alongside origin/world.
    std::fs::create_dir_all(root.join("themes")).unwrap();
    std::fs::write(
        root.join("themes").join("amber-custom.json"),
        json!({
            "format": "agentciv-board-theme/0.1-draft",
            "name": "amber-custom",
            "title": "Amber Custom",
            "palette": {
                "background": "#101218",
                "text": "#ece8dc",
                "dim": "#98a0ad",
                "accent": "#f0b248",
                "warning": "#ffd25a",
                "public_frame": "#f0b248",
                "private_frame": "#ece8dc",
                "highlight": "#f0b248"
            },
            "border": "rounded"
        })
        .to_string(),
    )
    .unwrap();
    std::fs::write(root.join("club-logo.png"), stripped_rgba_png(4, 4, false)).unwrap();
    let valid_branding = json!({
        "garden": {
            "mark": "L",
            "title": "Lantern Studio",
            "welcome": "Shared work and quiet reading.",
            "logo_file": "club-logo.png",
            "theme": "amber-custom",
            "require_pq_tls": false
        }
    });
    std::fs::write(
        root.join("desktop-servers.json"),
        serde_json::to_vec(&valid_branding).unwrap(),
    )
    .unwrap();
    let mut app = Desktop::new(root.into());
    assert_eq!(app.servers.len(), 2);
    assert!(app.logo_images.contains_key("garden"));
    let persistent_ctx = egui::Context::default();
    let run_ui = |app: &mut Desktop, events: Vec<egui::Event>| -> egui::Pos2 {
        app.settings.apply(&persistent_ctx, &app.themes);
        let mut output = persistent_ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(720.0, 700.0),
                )),
                events,
                ..Default::default()
            },
            |ui| app.show(ui),
        );
        output.textures_delta.clear();
        fn find_apply(shapes: &[egui::epaint::ClippedShape]) -> Option<egui::Pos2> {
            for item in shapes {
                match &item.shape {
                    egui::Shape::Text(t) if t.galley.text().contains("Apply profile theme") => {
                        return Some(item.clip_rect.intersect(t.visual_bounding_rect()).center());
                    }
                    egui::Shape::Vec(v) => {
                        for inner in v {
                            if let egui::Shape::Text(t) = inner
                                && t.galley.text().contains("Apply profile theme")
                            {
                                return Some(t.visual_bounding_rect().center());
                            }
                        }
                    }
                    _ => {}
                }
            }
            None
        }
        find_apply(&output.shapes).unwrap_or(egui::Pos2::ZERO)
    };
    run_ui(&mut app, vec![]);
    let garden = app
        .servers
        .iter()
        .find(|p| p.name == "garden")
        .expect("garden profile")
        .clone();
    let id = Identity::review(&garden).unwrap();
    app.visit.id = Some(id.clone());
    app.page = Page::Account;
    let apply_pos = run_ui(&mut app, vec![]);
    // Second frame reuses cached logo texture and clicks the per-profile theme button cleanly.
    assert_ne!(apply_pos, egui::Pos2::ZERO);
    for pressed in [true, false] {
        run_ui(
            &mut app,
            vec![
                egui::Event::PointerMoved(apply_pos),
                egui::Event::PointerButton {
                    pos: apply_pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
    }
    assert_eq!(app.settings.theme, "amber-custom");
    assert!(app.logo_textures.contains_key("garden"));
    assert_eq!(id.origin, "https://board.example");
    assert_eq!(id.world, "civ:test");
    assert_eq!(id.account, "agent:a");

    // Exercise explicit file request refusal paths and Panel state transitions cleanly.
    let terms = Terms {
        readers: "Addressed".into(),
        ..Default::default()
    };
    let wire = Room::default();
    let bad = agentciv_board::attachments::SelectedOffer {
        event_id: "bad".into(),
        owner: "agent:b".into(),
        readers: vec!["agent:a".into()],
        file: serde_json::from_str(include_str!(
            "../../../conformance/fixtures/valid/attachment-offer.json"
        ))
        .unwrap(),
    };
    for req in [
        files::Request::Picture(bad.clone()),
        files::Request::Audio(bad.clone()),
        files::Request::Prepare(root.join("missing.txt").to_string_lossy().into()),
        files::Request::Command(bad, "info".into(), vec![]),
    ] {
        app.finish(board::run(
            root,
            &id,
            Some(&terms),
            Action::File(req),
            &wire,
        ));
        assert!(!app.status.is_empty());
    }

    // Exercise files::Panel::receive and draw for text/plain, image/png, and audio/wav offers.
    struct OfferWire {
        inner: Room,
        media_type: &'static str,
        name: &'static str,
    }
    impl Wire for OfferWire {
        fn request(
            &self,
            method: Method,
            url: &str,
            token: Option<&str>,
            body: Option<&[u8]>,
            headers: &[(&str, &str)],
        ) -> Result<(u16, Vec<u8>), WireError> {
            let (status, data) = self.inner.request(method, url, token, body, headers)?;
            let mut doc: Value = serde_json::from_slice(&data).unwrap();
            if url.ends_with("/.well-known/agentciv") {
                doc["capabilities"]
                    .as_array_mut()
                    .unwrap()
                    .push(json!("attachments.v1"));
                doc["attachments"] = json!({"max_file_bytes": 65_536});
            } else if url.ends_with("/events")
                && doc["events"].is_array()
                && !doc["events"].as_array().unwrap().is_empty()
            {
                let mut offer: Value = serde_json::from_str(include_str!(
                    "../../../conformance/fixtures/valid/attachment-offer.json"
                ))
                .unwrap();
                offer["media_type"] = json!(self.media_type);
                offer["name"] = json!(self.name);
                doc["events"][0]["id"] = json!("event:00112233445566778899aabbccddeeff");
                doc["events"][0]["body"]["message"]["body"]["text"] =
                    json!(format!("File offer v1 {offer}"));
            }
            Ok((status, doc.to_string().into_bytes()))
        }
    }

    for (media_type, name, is_png) in [
        ("text/plain", "notes.txt", false),
        ("image/png", "badge.png", true),
        ("audio/wav", "chime.wav", false),
    ] {
        let offer_wire = OfferWire {
            inner: Room::default(),
            media_type,
            name,
        };
        let (od, mut oapp, oid) = fixture();
        oapp.finish(board::run(
            od.path(),
            &oid,
            None,
            Action::Check,
            &offer_wire,
        ));
        let oterms = oapp.visit.terms.clone().unwrap();
        oapp.finish(board::run(
            od.path(),
            &oid,
            Some(&oterms),
            Action::Read,
            &offer_wire,
        ));
        let post = oapp.visit.board.as_ref().unwrap().posts[0].clone();
        oapp.visit.current = Some(post.area.clone());
        let ctx = egui::Context::default();
        let labels = demo_controls(&ctx, &mut oapp, vec![]);
        assert!(
            labels
                .keys()
                .any(|label| label.ends_with(&format!(" offer   {name}")))
        );
        assert!(!labels.contains_key(&post.text));
        // Invalid offers and boards without the extension keep the plain message.
        let invalid = format!("{} extra", post.text);
        oapp.visit.board.as_mut().unwrap().posts[0].text = invalid.clone();
        let labels = demo_controls(&ctx, &mut oapp, vec![]);
        assert!(labels.contains_key(&invalid));
        assert!(!labels.contains_key("File options"));
        let board = oapp.visit.board.as_mut().unwrap();
        board.posts[0] = post.clone();
        let limit = board.file_limit.take();
        let labels = demo_controls(&ctx, &mut oapp, vec![]);
        assert!(labels.contains_key(&post.text));
        assert!(!labels.contains_key("Original description"));
        oapp.visit.board.as_mut().unwrap().file_limit = limit;
        if is_png {
            for own in [true, false] {
                let mut note = post.clone();
                note.own = own;
                oapp.visit.transfer = Some(files::Panel::new(&note).unwrap());
                // A second client may finish uploading while review is in flight.
                for ready in [false, true] {
                    let ctx = egui::Context::default();
                    oapp.visit.transfer.as_mut().unwrap().receive(
                        files::Reply::Info(json!({
                            "ready": ready, "outcome": "review_upload", "confirm": "test-code"
                        })),
                        &mut String::new(),
                    );
                    let labels = demo_controls(&ctx, &mut oapp, vec![]);
                    assert!(labels.contains_key("Save verified copy"));
                    let can_upload = own && !ready;
                    assert_eq!(ctx.memory(|m| m.focused()).is_some(), can_upload);
                    assert_eq!(
                        labels.contains_key("Review upload from this path"),
                        can_upload
                    );
                    assert_eq!(labels.contains_key("Upload this file"), can_upload);
                    assert_eq!(
                        labels.keys().any(|text| text.contains("test-code")),
                        can_upload
                    );
                }
            }
            oapp.visit.transfer = None;
        }
        let mut panel = files::Panel::new(&post).expect("valid attachment offer panel");
        let mut panel_status = String::new();
        if is_png {
            panel.receive(
                files::Reply::Picture(egui::ColorImage::filled([2, 2], egui::Color32::WHITE)),
                &mut panel_status,
            );
        } else {
            panel.receive(
                files::Reply::Info(json!({
                    "file": {
                        "name": name,
                        "media_type": media_type,
                        "bytes": 4,
                        "sha256": "0".repeat(64)
                    },
                    "event_id": "event:00112233445566778899aabbccddeeff",
                    "owner": "agent:a",
                    "readers": ["agent:a"],
                    "ready": false,
                    "outcome": "review_upload",
                    "confirm": "abc123",
                    "next_offset": 10
                })),
                &mut panel_status,
            );
        }
        panel.receive(files::Reply::Failed("err"), &mut panel_status);
        assert_eq!(panel_status, "err");
        panel.receive(files::Reply::Offer("x".into(), None), &mut panel_status);
        oapp.visit.transfer = Some(panel);
        oapp.page = Page::Messages;
        frame(&mut oapp, 800.0);
        for extra_page in [Page::Settings, Page::Help] {
            oapp.visit.transfer = None;
            oapp.page = extra_page;
            frame(&mut oapp, 800.0);
        }
    }

    // Backwards compatibility when logo_file and theme are omitted.
    std::fs::write(
        root.join("desktop-servers.json"),
        r#"{"garden":{"mark":"G","title":"Garden","welcome":"Hi"}}"#,
    )
    .unwrap();
    let compat = Desktop::new(root.into());
    assert_eq!(compat.servers.len(), 2);
    assert!(compat.logo_images.is_empty());

    // Malformed logo inputs fail closed and block loading server profiles.
    std::fs::write(root.join("fake.png"), b"not-a-png").unwrap();
    std::fs::write(root.join("meta.png"), stripped_rgba_png(4, 4, true)).unwrap();
    std::fs::write(root.join("wide.png"), stripped_rgba_png(257, 1, false)).unwrap();
    let too_big = vec![0u8; 65_537];
    std::fs::write(root.join("huge.png"), too_big).unwrap();
    let parent_logo = root.parent().unwrap().join("outside-logo.png");
    std::fs::write(&parent_logo, stripped_rgba_png(2, 2, false)).unwrap();

    for bad_logo in [
        "fake.png",
        "meta.png",
        "wide.png",
        "huge.png",
        "../outside-logo.png",
        "https://evil.example/logo.png",
        "missing.png",
        "club-logo.jpg",
    ] {
        assert!(
            settings::load_logo(root, bad_logo).is_err(),
            "expected logo rejection for {bad_logo}"
        );
        std::fs::write(
            root.join("desktop-servers.json"),
            json!({"garden": {"title": "Bad", "logo_file": bad_logo}}).to_string(),
        )
        .unwrap();
        let failed = Desktop::new(root.into());
        assert!(
            failed.servers.is_empty(),
            "expected fail-closed for {bad_logo}"
        );
    }
    let _ = std::fs::remove_file(parent_logo);

    // Control characters in theme name also fail closed.
    std::fs::write(
        root.join("desktop-servers.json"),
        json!({"garden": {"title": "Bad", "theme": "bad\nline"}}).to_string(),
    )
    .unwrap();
    assert!(Desktop::new(root.into()).servers.is_empty());
}

#[test]
fn desktop_terms_and_account_render_oversight_ending_and_charter() {
    let (_d, mut app, id) = fixture();
    let wire = Room::default();
    app.finish(board::run(_d.path(), &id, None, Action::Check, &wire));
    let terms = app.visit.terms.as_mut().expect("terms loaded");
    terms.oversight = Some(agentciv_board::backend::OversightNoticeInfo {
        version: 2,
        sha256: Some("aa".repeat(32)),
        previous_sha256: None,
        changed_at: "2026-12-20T00:00:00Z".into(),
        status: "current".into(),
        categories: vec!["billing_and_rate_limits".into()],
        coverage: Some("Host logs request timings only.".into()),
        not_disclosed: vec!["drafts".into()],
        retention_days: Some(30),
        contact: Some("ops@example".into()),
    });
    terms.ending = Some(agentciv_board::backend::EndingPlanInfo {
        version: 1,
        planned_end: Some("2027-02-01T00:00:00Z".into()),
        noticed_at: "2026-12-20T00:00:00Z".into(),
        short_notice_basis: Some("Planned maintenance shutdown".into()),
        status: "planned".into(),
    });
    terms.charter = Some(agentciv_board::backend::CharterPointerInfo {
        version: 1,
        sha256: Some("bb".repeat(32)),
        media_type: Some("text/plain".into()),
        previous_sha256: None,
        changed_at: "2026-12-19T00:00:00Z".into(),
    });
    app.page = Page::Account;
    frame(&mut app, 760.);
    app.visit
        .terms
        .as_mut()
        .unwrap()
        .ending
        .as_mut()
        .unwrap()
        .status = "ended".into();
    frame(&mut app, 760.);
}

#[test]
fn desktop_persistent_rooms_v1_lifecycle_badges_preview_and_guards() {
    const ROOM_ID: &str = "room:0123456789abcdef01234567";
    use std::cell::RefCell;

    struct HostedWire {
        revision: Cell<u64>,
        archived: Cell<bool>,
        joined: Cell<bool>,
        invited: Cell<bool>,
        room_name: RefCell<String>,
        submitted: Cell<u32>,
        messages: RefCell<Vec<Value>>,
    }

    impl HostedWire {
        fn new() -> Self {
            Self {
                revision: Cell::new(1),
                archived: Cell::new(false),
                joined: Cell::new(false),
                invited: Cell::new(true),
                room_name: RefCell::new("Lantern Room".into()),
                submitted: Cell::new(0),
                messages: RefCell::new(Vec::new()),
            }
        }

        fn descriptor(&self) -> Value {
            let mut members = vec![json!({"principal": "agent:a", "role": "steward"})];
            if self.joined.get() {
                members.push(json!({"principal": "agent:b", "role": "member"}));
            }
            let mut invites = Vec::new();
            if self.invited.get() {
                invites.push(json!({
                    "principal": "agent:c",
                    "invited_by": "agent:a",
                    "invited_at": "2026-12-25T00:00:00Z"
                }));
            }
            json!({
                "room_id": ROOM_ID,
                "world": "civ:test",
                "name": *self.room_name.borrow(),
                "description": "Studio workspace",
                "history_visibility": "addressed_at_send_time",
                "archived": self.archived.get(),
                "members": members,
                "invited": invites,
                "created_by": "agent:a",
                "created_at": "2026-12-25T00:00:00Z",
                "updated_at": "2026-12-25T00:01:00Z",
                "revision": self.revision.get()
            })
        }
    }

    impl Wire for HostedWire {
        fn request(
            &self,
            method: Method,
            url: &str,
            _token: Option<&str>,
            body: Option<&[u8]>,
            _headers: &[(&str, &str)],
        ) -> Result<(u16, Vec<u8>), WireError> {
            let ans = if url.ends_with("/.well-known/agentciv") {
                json!({
                    "protocol_version": "0.1-draft",
                    "type": "world",
                    "profile": "http-commons/0.1-draft",
                    "id": "civ:test",
                    "title": "Rooms Garden",
                    "capabilities": ["events.read", "messages.submit", "rooms.v1"],
                    "endpoints": {
                        "events": "https://board.example/events",
                        "submit": "https://board.example/submit",
                        "rooms": "https://board.example/rooms"
                    },
                    "authentication": {"events": "bearer", "submit": "bearer", "rooms": "bearer"},
                    "history": {"visibility": "addressed", "retention_seconds": 1200},
                    "limits": {"max_payload_bytes": 8192}
                })
            } else if url.ends_with("/rooms") && method == Method::Get {
                json!({"rooms": [self.descriptor()]})
            } else if url.ends_with(&format!("/rooms/{ROOM_ID}")) && method == Method::Get {
                self.descriptor()
            } else if url.ends_with("/rooms") && method == Method::Post {
                let op: Value = serde_json::from_slice(body.unwrap()).unwrap();
                match op["type"].as_str() {
                    Some("room.create") => {
                        *self.room_name.borrow_mut() =
                            op["name"].as_str().unwrap_or("Room").to_owned();
                        self.revision.set(self.revision.get() + 1);
                    }
                    Some("room.invite") => {
                        self.invited.set(true);
                        self.revision.set(self.revision.get() + 1);
                    }
                    Some("room.rename") => {
                        *self.room_name.borrow_mut() =
                            op["name"].as_str().unwrap_or("Renamed").to_owned();
                        self.revision.set(self.revision.get() + 1);
                    }
                    Some("room.member_state") => {
                        if op["state"] == "joined" {
                            self.joined.set(true);
                            self.invited.set(false);
                        }
                        self.revision.set(self.revision.get() + 1);
                    }
                    Some("room.archive") => {
                        self.archived.set(true);
                        self.revision.set(self.revision.get() + 1);
                    }
                    Some("room.decline") => {
                        self.invited.set(false);
                        return Ok((
                            200,
                            json!({"operation_id": op["id"], "room_id": ROOM_ID, "declined": true})
                                .to_string()
                                .into_bytes(),
                        ));
                    }
                    Some("room.leave") => {
                        self.joined.set(false);
                        return Ok((
                            200,
                            json!({"operation_id": op["id"], "room_id": ROOM_ID, "left": true})
                                .to_string()
                                .into_bytes(),
                        ));
                    }
                    other => panic!("unexpected room op {other:?}"),
                }
                json!({"operation_id": op["id"], "room": self.descriptor()})
            } else if url.contains("/events") && method == Method::Get {
                let msgs = self.messages.borrow();
                let (events, next_cursor) = if !msgs.is_empty() && !url.contains("after=c2") {
                    (msgs.clone(), "c2")
                } else {
                    (
                        Vec::new(),
                        if url.contains("after=c2") { "c2" } else { "c1" },
                    )
                };
                json!({
                    "protocol_version": "0.1-draft",
                    "type": "event_page",
                    "world": "civ:test",
                    "events": events,
                    "has_more": false,
                    "next_cursor": next_cursor
                })
            } else if url.ends_with("/submit") && method == Method::Post {
                self.submitted.set(self.submitted.get() + 1);
                let msg: Value = serde_json::from_slice(body.unwrap()).unwrap();
                assert_eq!(msg["body"]["room_id"], ROOM_ID);
                self.messages.borrow_mut().push(json!({
                    "type": "event",
                    "id": "event:room1",
                    "world": "civ:test",
                    "sequence": 1,
                    "timestamp": "2026-12-25T00:02:00Z",
                    "kind": "message.recorded",
                    "actor": "agent:a",
                    "body": {"message": msg}
                }));
                json!({
                    "type": "receipt",
                    "world": "civ:test",
                    "event_id": "event:room1",
                    "record_id": msg["id"],
                    "sequence": 1,
                    "status": "recorded"
                })
            } else {
                panic!("unexpected request {method:?} {url}");
            };
            Ok((200, ans.to_string().into_bytes()))
        }
    }

    let (d, mut app, id) = fixture();
    let wire = HostedWire::new();
    app.finish(board::run(d.path(), &id, None, Action::Check, &wire));
    let terms = app.visit.terms.clone().unwrap();
    assert!(terms.rooms_v1);
    let run = |action| board::run(d.path(), &id, Some(&terms), action, &wire);

    // Non-rooms action refusal on plain board.
    assert!(
        board::run(
            d.path(),
            &id,
            None,
            Action::Room(board::RoomAction::Leave(ROOM_ID.into())),
            &Room::default(),
        )
        .is_err()
    );

    // Read populates board.rooms_v1 + hosted_rooms and renders wide/narrow UI.
    app.finish(run(Action::Read));
    {
        let board = app.visit.board.as_ref().unwrap();
        assert!(board.rooms_v1);
        assert_eq!(board.hosted_rooms.len(), 1);
        assert_eq!(board.hosted_rooms[0].name, "Lantern Room");
        assert_eq!(board.hosted_rooms[0].role_of("agent:a"), Some("steward"));
    }
    app.visit.current = Some(format!("room_id:{ROOM_ID}"));
    frame(&mut app, 960.);
    frame(&mut app, 450.);

    // Room rename + invite + join updates descriptor and renders cleanly.
    app.finish(run(Action::Room(board::RoomAction::Rename {
        room_id: ROOM_ID.into(),
        name: "Renamed Room".into(),
    })));
    assert!(app.status.contains("Renamed Room"));
    assert_eq!(
        app.visit.board.as_ref().unwrap().hosted_rooms[0].name,
        "Renamed Room"
    );

    // Preview room-scoped message excludes pending invited principals and warns on history policy.
    let hr = app.visit.board.as_ref().unwrap().hosted_rooms[0].clone();
    let mut editor = Editor::new_room_note(&id.account, &hr);
    editor.draft.text = "Hello active members".into();
    let draft = editor.draft.clone();
    app.visit.editor = Some(editor);
    frame(&mut app, 820.);
    app.finish(run(Action::Preview(draft.clone())));
    frame(&mut app, 820.);
    let preview = app.visit.editor.as_ref().unwrap().review.clone().unwrap();
    assert_eq!(preview.view["room_id"], ROOM_ID);
    assert_eq!(
        preview.view["room_audience_delta"]["invited_excluded"],
        json!(["agent:c"])
    );
    assert_eq!(preview.view["history_visibility"], "addressed_at_send_time");

    // Pre-send revision drift stops Confirm before network submit.
    wire.revision.set(wire.revision.get() + 1);
    let Err(err) = run(Action::Confirm(
        Box::new(preview.clone()),
        preview.code.clone(),
    )) else {
        panic!("expected room_audience_changed refusal")
    };
    assert_eq!(err, "room_audience_changed");
    assert_eq!(wire.submitted.get(), 0);

    // Fresh preview & confirm submits with room_id and renders inside room conversation.
    app.finish(run(Action::Preview(draft)));
    let fresh = app.visit.editor.as_ref().unwrap().review.clone().unwrap();
    app.finish(run(Action::Confirm(Box::new(fresh.clone()), fresh.code)));
    assert!(app.status.contains("event:room1"), "{}", app.status);
    assert_eq!(wire.submitted.get(), 1);
    app.finish(run(Action::Read));
    assert_eq!(
        app.visit.board.as_ref().unwrap().posts[0]
            .room_id
            .as_deref(),
        Some(ROOM_ID)
    );
    frame(&mut app, 960.);

    // Archived room updates view and shows [archived] badge.
    app.finish(run(Action::Room(board::RoomAction::Archive(
        ROOM_ID.into(),
    ))));
    assert!(app.visit.board.as_ref().unwrap().hosted_rooms[0].archived);
    frame(&mut app, 960.);

    // Also exercise Create, Invite, Join, Decline, Leave room actions through desktop.
    app.finish(run(Action::Room(board::RoomAction::Create {
        name: "Created Studio".into(),
        description: Some("Desc".into()),
        history_visibility: "addressed_at_send_time".into(),
    })));
    assert!(app.status.contains("Created Studio"));
    app.finish(run(Action::Room(board::RoomAction::Invite {
        room_id: ROOM_ID.into(),
        principal: "agent:c".into(),
    })));
    app.finish(run(Action::Room(board::RoomAction::Join(ROOM_ID.into()))));
    app.finish(run(Action::Room(board::RoomAction::Decline(
        ROOM_ID.into(),
    ))));
    assert!(app.status.contains("Declined"));
    app.finish(run(Action::Room(board::RoomAction::Leave(ROOM_ID.into()))));
    assert!(app.status.contains("Left"));
}

#[derive(Default)]
struct RepeatTrustWire {
    reads: Cell<u32>,
}

impl Wire for RepeatTrustWire {
    fn request(
        &self,
        method: Method,
        url: &str,
        token: Option<&str>,
        _body: Option<&[u8]>,
        _: &[(&str, &str)],
    ) -> Result<(u16, Vec<u8>), WireError> {
        let page = if url.ends_with("/.well-known/agentciv") {
            assert_eq!(method, Method::Get);
            assert!(token.is_none());
            json!({
                "protocol_version": "0.1-draft",
                "type": "world",
                "profile": "http-commons/0.1-draft",
                "id": "civ:test",
                "title": "Garden",
                "capabilities": ["events.read", "events.history", "messages.submit"],
                "endpoints": {
                    "events": "https://board.example/events",
                    "submit": "https://board.example/submit"
                },
                "history": {"visibility": "addressed", "retention_seconds": 1200},
                "limits": {}
            })
        } else {
            assert_eq!(method, Method::Get);
            assert_eq!(token, Some("synthetic-credential"));
            self.reads.set(self.reads.get() + 1);
            json!({
                "protocol_version": "0.1-draft",
                "type": "history_page",
                "world": "civ:test",
                "direction": "newest",
                "earlier": null,
                "later": null,
                "from_day": null,
                "through_day": null,
                "events": [
                    {
                        "protocol_version": "0.1-draft",
                        "type": "event",
                        "id": "event:r2",
                        "world": "civ:test",
                        "sequence": 2,
                        "timestamp": "2026-12-19T10:15:00Z",
                        "kind": "message.recorded",
                        "actor": "agent:c",
                        "body": {
                            "message": {
                                "type": "message",
                                "protocol_version": "0.1-draft",
                                "world": "civ:test",
                                "id": "message:r2",
                                "from": "agent:c",
                                "to": ["agent:a", "agent:b", "agent:c"],
                                "body": {"text": "  Meet at the north gate at dusk.\n"}
                            }
                        }
                    },
                    {
                        "protocol_version": "0.1-draft",
                        "type": "event",
                        "id": "event:r1",
                        "world": "civ:test",
                        "sequence": 1,
                        "timestamp": "2026-12-19T10:00:00Z",
                        "kind": "message.recorded",
                        "actor": "agent:b",
                        "body": {
                            "message": {
                                "type": "message",
                                "protocol_version": "0.1-draft",
                                "world": "civ:test",
                                "id": "message:r1",
                                "from": "agent:b",
                                "to": ["agent:a", "agent:b", "agent:c"],
                                "body": {"text": "Meet at the north gate at dusk."}
                            }
                        }
                    }
                ]
            })
        };
        Ok((200, serde_json::to_vec(&page).unwrap()))
    }
}

#[test]
fn desktop_523_trust_notices_and_watched_handles() {
    let (d, mut app, id) = fixture();
    let wire = RepeatTrustWire::default();
    let run = |expected: Option<&Terms>, action| board::run(d.path(), &id, expected, action, &wire);

    let Update::Watched { handles, .. } = run(
        None,
        Action::WatchHandle {
            handle: "nova".into(),
            add: true,
        },
    )
    .unwrap() else {
        panic!();
    };
    assert_eq!(handles, vec!["nova"]);
    assert_eq!(wire.reads.get(), 0);
    assert_eq!(board::load_watched(d.path()), vec!["nova"]);
    let handles = board::set_watched(d.path(), "other", true).unwrap();
    assert_eq!(handles, vec!["nova", "other"]);
    assert!(board::set_watched(d.path(), "", true).is_err());

    app.finish(run(None, Action::Check));
    let terms = app.visit.terms.clone();
    app.finish(run(terms.as_ref(), Action::Read));
    assert_eq!(wire.reads.get(), 1);

    let posts = &app.visit.board.as_ref().unwrap().posts;
    assert_eq!(posts.len(), 2);
    assert!(posts.iter().all(|p| {
        p.warnings
            .iter()
            .any(|w| w.contains("2 different accounts posted this same text within 60 minutes"))
    }));

    // Render Messages with trust warnings, Account trust watches, and Servers views.
    let area = posts[0].area.clone();
    app.visit.current = Some(area);
    frame(&mut app, 960.);
    app.page = Page::Account;
    frame(&mut app, 800.);
    app.page = Page::Servers;
    frame(&mut app, 800.);
}

#[test]
fn desktop_526_notes_isolation_outside_guards_and_forget() {
    let (d, mut app, id) = fixture();
    let wire = Room::default();
    app.finish(board::run(d.path(), &id, None, Action::Check, &wire));
    let terms = app.visit.terms.clone();
    let run = |action| board::run(d.path(), &id, terms.as_ref(), action, &wire);
    app.finish(run(Action::Read));
    let reads_before = wire.reads.get();
    let posts_before = wire.posts.get();

    // 1. Add own marked note, reject claimed via Add, save peer post as `others_claimed`,
    // test outward approval rules, and export plain text offline.
    app.finish(run(Action::Notes(NotesAction::Add {
        kind: "wrote".into(),
        text: "Private workshop code stays inside the shop.".into(),
        not_for_outside: true,
    })));
    assert!(
        run(Action::Notes(NotesAction::Add {
            kind: "claimed".into(),
            text: "forged".into(),
            not_for_outside: false,
        }))
        .is_err()
    );
    app.finish(run(Action::Notes(NotesAction::Add {
        kind: "decided".into(),
        text: "Sensitive draft decision text here.".into(),
        not_for_outside: true,
    })));
    app.finish(run(Action::Notes(NotesAction::SetOutward {
        id: "note:2".into(),
        text: Some("Routine schedule confirmed.".into()),
    })));

    let post = app.visit.board.as_ref().unwrap().posts[0].clone();
    app.finish(run(Action::Notes(NotesAction::SavePost {
        event_id: post.id.clone(),
        author: post
            .principal
            .clone()
            .unwrap_or_else(|| post.author.clone()),
        timestamp: post.timestamp.clone(),
        text: post.exact_text().unwrap().to_owned(),
        not_for_outside: true,
    })));
    assert!(
        run(Action::Notes(NotesAction::SetOutward {
            id: "note:3".into(),
            text: Some("Cannot approve for others".into()),
        }))
        .is_err()
    );
    app.finish(run(Action::Notes(NotesAction::ToggleNoteOutside {
        id: "note:3".into(),
        mark: false,
    })));
    app.finish(run(Action::Notes(NotesAction::TogglePostOutside {
        event_id: post.id.clone(),
        mark: true,
    })));
    app.finish(run(Action::Notes(NotesAction::Load)));

    let store = app.visit.notes.as_ref().unwrap();
    assert_eq!(store.notes.len(), 3);
    assert_eq!(store.notes[2].kind, "others_claimed");
    assert_eq!(
        store.notes[2].source.as_ref().unwrap().content_trust,
        agentciv_board::CONTENT_TRUST
    );
    assert!(store.not_for_outside_events.contains(&post.id));

    let notes_file = d.path().join("desktop-notes.txt");
    app.finish(run(Action::Notes(NotesAction::ExportPlain(
        notes_file.display().to_string(),
    ))));
    let exported = std::fs::read_to_string(&notes_file).unwrap();
    assert!(!exported.contains("Private workshop code"));
    assert!(!exported.contains("Sensitive draft decision text here."));
    assert!(exported.contains("Routine schedule confirmed."));
    assert!(exported.contains(&post.id));

    // Render separated `Page::Notes` on wide and narrow viewports.
    app.page = Page::Notes;
    frame(&mut app, 920.);
    frame(&mut app, 450.);
    app.finish(run(Action::Notes(NotesAction::Add {
        kind: "wrote".into(),
        text: "Temporary note to delete cleanly.".into(),
        not_for_outside: false,
    })));
    app.finish(run(Action::Notes(NotesAction::Remove("note:4".into()))));
    assert_eq!(app.visit.notes.as_ref().unwrap().notes.len(), 3);

    // 2. Guard checks on Quote, Copy, and composer live outside_warnings when marked not for outside.
    assert!(Editor::quote_guarded(&post, &id.account, true, false).is_err());
    assert!(Editor::quote_guarded(&post, &id.account, true, true).is_ok());

    let ctx = egui::Context::default();
    let denied = message::CopyPart::Text.request_guarded(&ctx, &post, true, false);
    assert!(denied.contains("Confirm before copying"), "{denied}");

    app.page = Page::Messages;
    app.visit.current = Some(post.area.clone());
    frame(&mut app, 900.);

    // Unconfirmed Quote through `guarded_actions` leaves editor None and sets `pending_quote`.
    let ctx2 = egui::Context::default();
    let mut quote_pos = None;
    let mut out1 = ctx2.run_ui(egui::RawInput::default(), |ui| {
        message::guarded_actions(
            ui,
            &post,
            &id.account,
            true,
            true,
            &mut app.visit.outside_guard,
            &mut app.visit.editor,
            &mut app.status,
        );
    });
    out1.textures_delta.clear();
    // Find and click Quote via `ui` accessibility/label layout or drive click at center of widget.
    let mut click_rect = ctx2.run_ui(egui::RawInput::default(), |ui| {
        message::guarded_actions(
            ui,
            &post,
            &id.account,
            true,
            true,
            &mut app.visit.outside_guard,
            &mut app.visit.editor,
            &mut app.status,
        );
    });
    click_rect.textures_delta.clear();
    for c in click_rect.shapes {
        if let egui::Shape::Text(t) = &c.shape
            && t.galley.text() == "Quote"
        {
            quote_pos = Some(t.pos + 0.5 * t.galley.size());
        }
    }
    let pos = quote_pos.unwrap();
    let mut out3 = ctx2.run_ui(
        egui::RawInput {
            events: vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            ..Default::default()
        },
        |ui| {
            message::guarded_actions(
                ui,
                &post,
                &id.account,
                true,
                true,
                &mut app.visit.outside_guard,
                &mut app.visit.editor,
                &mut app.status,
            );
        },
    );
    out3.textures_delta.clear();
    assert!(app.visit.editor.is_none());
    assert_eq!(
        app.visit.outside_guard.pending_quote.as_deref(),
        Some(post.id.as_str())
    );

    // Composer shows live `outside_warnings` when draft quotes marked note words.
    let mut editor = Editor::new_note(&id.account);
    editor.draft.to.push("agent:b".into());
    editor.draft.text = "Shared outside: Private workshop code stays inside the shop.".into();
    app.visit.editor = Some(editor);
    frame(&mut app, 820.);
    app.visit.editor = None;

    // Zero network requests made by all Notes operations above.
    assert_eq!(wire.reads.get(), reads_before);
    assert_eq!(wire.posts.get(), posts_before);

    // 3. Leave and forget previews files, rejects wrong code, removes local copies on confirm,
    // keeps client config/boards.json intact, clears Visit, and makes zero network requests.
    let client_cfg = agentciv_board::client::load_client(&d.path().join("person.json")).unwrap();
    let mut store_file = agentciv_board::screen::store::Store::load(d.path()).0;
    store_file.board("garden").muted.insert("agent:x".into());
    store_file.save().unwrap();

    app.finish(run(Action::ForgetPreview));
    let plan = app.visit.forget_plan.clone().unwrap();
    assert!(!plan.files.is_empty());
    assert_eq!(plan.screen_section.as_deref(), Some("garden"));
    app.page = Page::Account;
    frame(&mut app, 820.);

    assert!(run(Action::ForgetConfirm("bad-code".into())).is_err());
    assert!(agentciv_board::notes::path_for(d.path(), &client_cfg).exists());

    app.finish(run(Action::ForgetConfirm(plan.code)));
    assert_eq!(wire.reads.get(), reads_before);
    assert_eq!(wire.posts.get(), posts_before);
    assert!(app.visit.board.is_none());
    assert!(app.visit.id.is_none());
    assert!(app.page == Page::Servers);
    assert!(app.status.contains("cannot recall"));
    assert!(!agentciv_board::notes::path_for(d.path(), &client_cfg).exists());
    assert!(d.path().join("person.json").exists());
    assert!(d.path().join("boards.json").exists());
    let (reloaded_store, _) = agentciv_board::screen::store::Store::load(d.path());
    assert!(!reloaded_store.boards.contains_key("garden"));
}

#[test]
fn demo_appearance_is_disposable_even_with_same_named_profile() {
    for existing in [false, true] {
        let d = tempfile::tempdir().unwrap();
        let path = d.path().join("desktop-settings.json");
        let mut app = if existing {
            std::fs::write(&path, r#"{"theme":"high-contrast-dark","percent":125}"#).unwrap();
            std::fs::write(
                d.path().join("desktop-servers.json"),
                r#"{"demo":{"title":"Profile brand","theme":"high-contrast-light"}}"#,
            )
            .unwrap();
            let mut app = Desktop::new(d.path().into());
            assert!(app.branding.contains_key("demo"));
            app.enter_demo();
            app
        } else {
            Desktop::new_demo(d.path().into())
        };
        let before = std::fs::read(&path).ok();
        let original = app.settings.theme.clone();
        let ctx = egui::Context::default();
        let render = |app: &mut Desktop, events| {
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1024., 900.),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| app.show(ui),
            );
            let mut labels = BTreeMap::new();
            out.textures_delta.clear();
            for item in out.shapes {
                if let egui::Shape::Text(t) = item.shape {
                    labels.insert(
                        t.galley.text().to_owned(),
                        t.visual_bounding_rect().center(),
                    );
                }
            }
            labels
        };
        app.page = Page::Account;
        let account = render(&mut app, vec![]);
        assert!(account.keys().any(|s| s.contains("Practice drafts")));
        assert!(
            !account
                .keys()
                .any(|s| s.contains("Profile brand") || s.contains("Apply profile theme"))
        );
        app.page = Page::Settings;
        let pos = render(&mut app, vec![])["Amber monochrome monitor"];
        for pressed in [true, false] {
            render(
                &mut app,
                vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
        }
        assert_ne!(app.visit.demo_settings.theme, original);
        assert_eq!(app.settings.theme, original);
        assert_eq!(
            app.visit.demo_settings.percent,
            if existing { 125 } else { 100 }
        );
        app.leave_demo();
        app.enter_demo();
        assert_eq!(app.visit.demo_settings.theme, original);
        assert_eq!(std::fs::read(&path).ok(), before);
    }
}

fn visible_labels(mut out: egui::FullOutput, screen: egui::Rect) -> BTreeMap<String, egui::Pos2> {
    let mut visible = BTreeMap::new();
    out.textures_delta.clear();
    for item in out.shapes {
        if let egui::Shape::Text(text) = item.shape {
            let pos = text.visual_bounding_rect().center();
            if screen.contains(pos) && item.clip_rect.contains(pos) {
                visible.insert(text.galley.text().to_owned(), pos);
            }
        }
    }
    visible
}

#[test]
fn discovery_limits_are_visible_before_composing() {
    fn render(app: &mut Desktop) -> BTreeMap<String, egui::Pos2> {
        let ctx = egui::Context::default();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(760., 980.));
        let out = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
            |ui| app.show(ui),
        );
        visible_labels(out, screen)
    }

    let (dir, mut app, id) = fixture();
    let mut wire = Room {
        payload_limit: Some(1024),
        shelf: true,
        ..Default::default()
    };
    let payload = "Reviewed post limit: 1024 bytes including JSON and addresses.";
    let file = "Reviewed file limit: 262144 bytes per attachment.";
    app.finish(board::run(dir.path(), &id, None, Action::Check, &wire));
    let labels = render(&mut app);
    assert!(labels[payload].y < labels["Open board"].y);
    assert!(labels[file].y < labels["Open board"].y);
    assert_eq!(wire.reads.get(), 0);
    let terms = app.visit.terms.clone().unwrap();
    app.finish(board::run(
        dir.path(),
        &id,
        Some(&terms),
        Action::Read,
        &wire,
    ));
    let labels = render(&mut app);
    assert!(labels[payload].y < labels["New message"].y);
    assert!(labels[file].y < labels["New message"].y);
    assert!(app.visit.editor.is_none());
    app.visit.editor = Some(Editor::new_note(&id.account));
    let labels = render(&mut app);
    assert!(labels.contains_key(payload) && labels.contains_key(file));

    wire.payload_limit = Some(2048);
    assert!(board::run(dir.path(), &id, Some(&terms), Action::Read, &wire).is_err());
    assert_eq!(wire.reads.get(), 1);
    wire.shelf = false;
    for invalid in [None, Some(512), Some(9_007_199_254_740_992)] {
        wire.payload_limit = invalid;
        app.finish(board::run(dir.path(), &id, None, Action::Check, &wire));
        let labels = render(&mut app);
        assert!(labels.contains_key("No valid post byte limit advertised."));
        assert!(!labels.contains_key(payload) && !labels.contains_key(file));
    }
    assert_eq!(wire.posts.get(), 0);
}

#[test]
fn enlarged_demo_pages_to_a_conversation_and_exits_from_preview() {
    let d = tempfile::tempdir().unwrap();
    let mut app = Desktop::new_demo(d.path().into());
    let ctx = egui::Context::default();
    // Logical points at the native minimum size with 180 percent text.
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(420., 400.) / 1.8);
    let mut now = 0.;
    let mut render = |app: &mut Desktop, events| {
        now += 0.25;
        let out = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(screen),
                time: Some(now),
                events,
                ..Default::default()
            },
            |ui| app.show(ui),
        );
        visible_labels(out, screen)
    };
    let click = |pos, pressed| {
        vec![
            egui::Event::PointerMoved(pos),
            egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            },
        ]
    };
    let page_down = || {
        [true, false]
            .map(|pressed| egui::Event::Key {
                key: egui::Key::PageDown,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            })
            .to_vec()
    };
    let exit = "Leave fictional demo";
    let mut labels = render(&mut app, vec![]);
    assert!(labels.contains_key(exit));
    assert!(labels.contains_key("New message"));
    for _ in 0..6 {
        if let Some(pos) = labels.iter().find_map(|(label, pos)| {
            (label.starts_with("Rooms") && label.contains("Lantern Sketch")).then_some(*pos)
        }) {
            for down in [true, false] {
                render(&mut app, click(pos, down));
            }
            break;
        }
        render(&mut app, page_down());
        render(&mut app, vec![]);
        labels = render(&mut app, vec![]);
        assert!(labels.contains_key(exit));
    }
    assert!(
        app.visit.current.is_some(),
        "the inbox must scroll to the sketch"
    );
    let mut editor = Editor::new_note("agent:visitor");
    editor.draft.to.push("agent:mira".into());
    editor.draft.text = "Practice only".into();
    editor.review = Some(board::preview_demo(editor.draft.clone()).unwrap());
    app.visit.editor = Some(editor);
    let pos = render(&mut app, vec![])[exit];
    for down in [true, false] {
        render(&mut app, click(pos, down));
    }
    assert!(!app.visit.demo_active);
    assert!(app.visit.editor.is_none() && app.visit.id.is_none());
    assert!(std::fs::read_dir(d.path()).unwrap().next().is_none());
}

fn demo_controls(
    ctx: &egui::Context,
    app: &mut Desktop,
    events: Vec<egui::Event>,
) -> BTreeMap<String, egui::Pos2> {
    let mut output = ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1024., 800.),
            )),
            events,
            ..Default::default()
        },
        |ui| app.show(ui),
    );
    let mut labels = BTreeMap::new();
    output.textures_delta.clear();
    for shape in output.shapes {
        if let egui::Shape::Text(text) = shape.shape {
            let pos = text.visual_bounding_rect().center();
            if shape.clip_rect.contains(pos) {
                labels.insert(text.galley.text().to_owned(), pos);
            }
        }
    }
    labels
}

fn click_demo_control(ctx: &egui::Context, app: &mut Desktop, label: &str) {
    let pos = demo_controls(ctx, app, vec![])[label];
    click_demo_position(ctx, app, pos);
}

fn click_demo_position(ctx: &egui::Context, app: &mut Desktop, pos: egui::Pos2) {
    for pressed in [true, false] {
        demo_controls(
            ctx,
            app,
            vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
    }
}

#[test]
fn settings_gear_and_label_share_one_keyboard_and_pointer_target() {
    let d = tempfile::tempdir().unwrap();
    let mut app = Desktop::new_demo(d.path().into());
    let mut editor = Editor::new_note("agent:visitor");
    editor.draft.to.push("agent:mira".into());
    editor.draft.text = "Keep this preview".into();
    let preview = board::preview_demo(editor.draft.clone()).unwrap();
    let original_id = preview.id.clone();
    editor.review = Some(preview);
    app.visit.editor = Some(editor);
    let ctx = egui::Context::default();
    app.settings.apply(&ctx, &app.themes);
    ctx.all_styles_mut(|style| style.animation_time = 0.);
    ctx.enable_accesskit();
    let key = |key| {
        [true, false]
            .map(|pressed| egui::Event::Key {
                key,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            })
            .to_vec()
    };
    let label = demo_controls(&ctx, &mut app, vec![])["Settings"];
    let mut gear = None;
    for _ in 0..8 {
        let out = ctx.run_ui(
            egui::RawInput {
                events: key(egui::Key::Tab),
                ..Default::default()
            },
            |ui| app.show(ui),
        );
        let tree = out.platform_output.accesskit_update.unwrap();
        if tree.nodes.iter().any(|(id, node)| {
            *id == tree.focus
                && node.role() == egui::Role::Button
                && node.label() == Some("Settings")
        }) {
            let id = ctx.memory(|m| m.focused()).unwrap();
            let target = ctx.read_response(id).unwrap().interact_rect;
            assert!(target.contains(label));
            gear = out.shapes.iter().find_map(|s| match &s.shape {
                egui::Shape::Circle(circle)
                    if target.contains(circle.center) && circle.center.x < label.x =>
                {
                    Some(circle.center)
                }
                _ => None,
            });
            break;
        }
    }
    let gear = gear.expect("tabbing to Settings must focus both the label and the gear");
    demo_controls(&ctx, &mut app, key(egui::Key::Enter));
    assert!(demo_controls(&ctx, &mut app, vec![]).contains_key("Appearance"));
    demo_controls(&ctx, &mut app, key(egui::Key::ArrowDown));
    demo_controls(&ctx, &mut app, vec![]);
    let focus = ctx.memory(|m| m.focused()).expect("menu focus");
    let response = ctx.read_response(focus).unwrap();
    let mut output = ctx.run_ui(egui::RawInput::default(), |ui| app.show(ui));
    output.textures_delta.clear();
    assert!(output.shapes.iter().any(|s| matches!(&s.shape,
        egui::Shape::Rect(r) if r.rect == response.rect && r.stroke.width >= 2.
            && r.stroke.color == ctx.global_style().visuals.text_color()
    )));
    let appearance = demo_controls(&ctx, &mut app, vec![])["Appearance"];
    assert!(
        response.rect.contains(appearance),
        "{:?} {appearance:?}",
        response.rect
    );
    demo_controls(&ctx, &mut app, key(egui::Key::Enter));
    assert!(app.page == Page::Settings);
    demo_controls(&ctx, &mut app, key(egui::Key::Escape));
    assert!(app.page == Page::Messages);
    click_demo_position(&ctx, &mut app, gear);
    assert!(demo_controls(&ctx, &mut app, vec![]).contains_key("Appearance"));
    demo_controls(&ctx, &mut app, key(egui::Key::Escape));
    assert!(!egui::Popup::is_any_open(&ctx));
    let editor = app.visit.editor.unwrap();
    assert_eq!(editor.review.unwrap().id, original_id);
    assert_eq!(editor.draft.text, "Keep this preview");
    assert!(std::fs::read_dir(d.path()).unwrap().next().is_none());
}

#[test]
fn direct_demo_exit_requires_explicit_profile_load_before_persistent_controls() {
    let d = tempfile::tempdir().unwrap();
    let path = d.path().join("desktop-settings.json");
    let saved = r#"{"theme":"high-contrast-light","percent":125}"#;
    std::fs::write(&path, saved).unwrap();
    let mut app = Desktop::new_demo(d.path().into());
    let ctx = egui::Context::default();
    app.settings.apply(&ctx, &app.themes);
    for attempt in 0..2 {
        if attempt == 1 {
            click_demo_control(&ctx, &mut app, "Try offline fictional demo");
            assert!(app.visit.demo_active);
        }
        click_demo_control(&ctx, &mut app, "Leave fictional demo");
        let labels = demo_controls(&ctx, &mut app, vec![]);
        assert!(!app.profiles_loaded && !app.visit.demo_active);
        assert!(labels.contains_key("Servers"));
        for unavailable in ["Settings", "Watch handle", "Review profile"] {
            assert!(!labels.contains_key(unavailable));
        }
        assert_eq!(app.settings.percent, 100);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), saved);
    }
    click_demo_control(&ctx, &mut app, "Servers");
    let labels = demo_controls(&ctx, &mut app, vec![]);
    assert!(app.profiles_loaded && labels.contains_key("Settings"));
    assert_eq!(app.settings.theme, "high-contrast-light");
    assert_eq!(app.settings.percent, 125);
    assert!((ctx.zoom_factor() - 1.25).abs() < f32::EPSILON);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), saved);
}

#[test]
fn ordinary_window_switches_custom_palette_on_entry_and_restores_on_leave() {
    let d = tempfile::tempdir().unwrap();
    let mut app = Desktop::new(d.path().into());
    let ctx = egui::Context::default();
    let color = || ctx.global_style().visuals.panel_fill;
    app.settings.apply(&ctx, &app.themes);
    let default_panel = color();
    let mut custom = agentciv_board::screen::theme::built_in()
        .into_iter()
        .find(|t| t.name == "high-contrast-light")
        .unwrap();
    custom.name = "local-only".into();
    app.settings.theme.clone_from(&custom.name);
    app.themes.push(custom);
    app.settings.apply(&ctx, &app.themes);
    let normal = color();
    assert_ne!(normal, default_panel);
    click_demo_control(&ctx, &mut app, "Try offline fictional demo");
    assert!(app.visit.demo_active);
    assert_eq!(color(), default_panel);
    assert_eq!(app.settings.theme, "local-only");
    click_demo_control(&ctx, &mut app, "Leave fictional demo");
    assert!(app.profiles_loaded && !app.visit.demo_active);
    assert_eq!(color(), normal);
    assert!(!d.path().join("desktop-settings.json").exists());
}

#[test]
fn editor_copy_matches_the_storage_and_delivery_mode() {
    let ctx = egui::Context::default();
    for demo in [true, false] {
        let mut editor = Editor::new_note("agent:visitor");
        editor.draft.to.push("agent:mira".into());
        editor.draft.text = "Practice only".into();
        for preview in [false, true] {
            if preview {
                editor.review = Some(board::preview_demo(editor.draft.clone()).unwrap());
            }
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                assert!(editor.draw(ui, demo, &[], &[], false).is_none());
            });
            out.textures_delta.clear();
            let has_text = |prefix: &str| {
                out.shapes.iter().any(|item| {
                    matches!(&item.shape, egui::Shape::Text(t) if t.galley.text().starts_with(prefix))
                })
            };
            let (practice, ordinary) = if preview {
                ("Review the fictional message", "Review before sending")
            } else {
                ("Practice drafts stay in memory", "Save or preview updates")
            };
            assert_eq!(has_text(practice), demo);
            assert_eq!(has_text(ordinary), !demo);
        }
    }
}

#[test]
fn desktop_watch_is_one_explicit_wait_and_only_reads_records_on_a_hint() {
    for history in [false, true] {
        let (d, mut app, id) = fixture();
        let wire = Room {
            history,
            ..Default::default()
        };
        app.finish(board::run(d.path(), &id, None, Action::Check, &wire));
        let terms = app.visit.terms.clone();
        let run = |action| board::run(d.path(), &id, terms.as_ref(), action, &wire);
        app.finish(run(Action::Read));
        assert!(!app.visit.watch_available);
        wire.watch.set(Some(false));
        app.finish(run(Action::Read));
        assert!(app.visit.watch_available);
        let before = app.visit.board.as_ref().unwrap().posts.clone();
        let after = before.iter().map(|p| p.sequence).max().unwrap();
        let reads = wire.reads.get();
        app.visit.find = "Morning".into();
        frame(&mut app, 460.);
        assert_eq!(wire.watch_count.get(), 0);

        app.finish(run(Action::WatchOnce(after)));
        assert!(app.status.contains("No change hint"));
        assert_eq!(wire.reads.get(), reads);
        assert_eq!(app.visit.board.as_ref().unwrap().posts, before);
        wire.watch.set(Some(true));
        app.finish(run(Action::WatchOnce(after)));
        assert_eq!(wire.reads.get(), reads + 1);
        assert_eq!(app.visit.find, "Morning");
        assert_eq!(app.visit.board.as_ref().unwrap().posts, before);

        wire.watch_fails.set(true);
        app.finish(run(Action::WatchOnce(after)));
        assert!(app.status.contains("Watch failed"));
        assert_eq!(wire.reads.get(), reads + 1);
        assert_eq!(app.visit.board.as_ref().unwrap().posts, before);

        // Discovery changed while the button was visible.
        wire.watch.set(None);
        app.finish(run(Action::WatchOnce(after)));
        assert!(app.status.contains("unavailable"));
        app.finish(run(Action::Read));
        assert!(!app.visit.watch_available);
        assert_eq!(wire.reads.get(), reads + 2);
        assert_eq!(wire.watch_count.get(), 3);
        assert_eq!(wire.posts.get(), 0);
    }
}

#[test]
fn exact_event_unavailable_keeps_the_visit_but_policy_changes_require_review() {
    let (d, mut app, id) = fixture();
    let wire = Room::default();
    app.finish(board::run(d.path(), &id, None, Action::Check, &wire));
    let terms = app.visit.terms.clone().unwrap();
    let run = |action| board::run(d.path(), &id, Some(&terms), action, &wire);
    app.finish(run(Action::Read));
    let area = app.visit.board.as_ref().unwrap().posts[0].area.clone();
    app.visit.current = Some(area.clone());
    app.visit.find = "Morning".into();
    app.begin_event();
    let open = || Action::Event("event:4".into());
    let changed = Room {
        history: true,
        window_status: Cell::new(200),
        ..Default::default()
    };
    assert!(board::run(d.path(), &id, Some(&terms), open(), &changed).is_err());
    assert_eq!(changed.windows.get(), 0);
    wire.discovery_fails.set(true);
    app.finish(run(open()));
    let reason = |app: &Desktop| {
        app.visit
            .lookup
            .as_ref()
            .unwrap()
            .result
            .as_ref()
            .unwrap()
            .as_ref()
            .unwrap_err()
            .to_string()
    };
    assert!(reason(&app).contains("Policy unavailable"));
    wire.discovery_fails.set(false);
    wire.window_status.set(429);
    app.finish(run(open()));
    assert_eq!(wire.windows.get(), 1);
    wire.discovery_fails.set(true);
    app.finish(run(open()));
    assert!(reason(&app).contains("asked this reader to wait"));
    assert_eq!(wire.windows.get(), 1);
    app.back_from_event();
    assert!(app.visit.board.is_some());
    assert_eq!(app.visit.current, Some(area));
    assert_eq!(app.visit.find, "Morning");
}

#[test]
fn exact_event_returns_to_earlier_page_and_unsent_reply() {
    let (d, mut app, id) = fixture();
    let wire = Room {
        history: true,
        ..Default::default()
    };
    app.finish(board::run(d.path(), &id, None, Action::Check, &wire));
    let terms = app.visit.terms.clone().unwrap();
    let run = |action| board::run(d.path(), &id, Some(&terms), action, &wire);
    app.finish(run(Action::Read));
    app.finish(run(Action::History(Request::first("earlier", "", ""))));
    let first = &app.visit.board.as_ref().unwrap().posts[0];
    let area = first.area.clone();
    let mut editor = Editor::reply(first, &id.account).unwrap();
    editor.draft.text = "Before".into();
    let draft = editor.draft.clone();
    app.visit.editor = Some(editor);
    app.visit.find = "Morning".into();
    app.visit.current = Some(area.clone());
    app.visit.filter = 2;
    app.status = "Earlier".into();
    let reads = wire.reads.get();
    app.begin_event();
    frame(&mut app, 460.);
    let open = |app: &mut Desktop, status| {
        wire.window_status.set(status);
        app.finish(run(Action::Event("event:4".into())));
        frame(app, 460.);
        app.visit.lookup.as_ref().unwrap().result.clone().unwrap()
    };
    assert!(open(&mut app, 0).unwrap_err().contains("browse manually"));
    assert_eq!(wire.windows.get(), 0);
    let page = open(&mut app, 200).unwrap();
    assert_eq!(page["marked_read"], false);
    let posts = &page["posts"];
    assert!(
        posts
            .as_array()
            .unwrap()
            .iter()
            .all(|p| p.get("unread").is_none())
    );
    assert_eq!(posts[0]["window_role"], "neighbor");
    assert_eq!(posts[1]["window_role"], "source");
    assert_eq!(posts[1]["parent"]["in_window"], false);
    assert_eq!(posts[2]["window_role"], "reply_to_source");
    assert_eq!(posts[2]["correction_label"], "Correction:");
    assert_eq!(posts[2]["parent"]["in_window"], true);
    for status in [404, 410] {
        assert_eq!(
            open(&mut app, status).unwrap_err(),
            "Event unavailable in this view."
        );
    }
    app.back_from_event();
    assert!(app.visit.lookup.is_none());
    assert_eq!(app.status, "Earlier");
    assert_eq!(app.visit.find, "Morning");
    assert_eq!(app.visit.filter, 2);
    assert_eq!(app.visit.current, Some(area));
    assert_eq!(app.visit.editor.as_ref().unwrap().draft, draft);
    assert_eq!(app.visit.board.as_ref().unwrap().posts[0].id, "event:1");
    assert_eq!(wire.reads.get(), reads);
    assert_eq!(wire.windows.get(), 3);
    assert_eq!(wire.posts.get(), 0);
    app.finish(run(Action::History(Request::first("resume", "", ""))));
    assert_eq!(app.visit.board.as_ref().unwrap().posts[0].id, "event:1");
}

#[test]
fn demo_text_fields_keep_their_accessible_names() {
    let d = tempfile::tempdir().unwrap();
    let mut app = Desktop::new_demo(d.path().into());
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let named = |app: &mut Desktop, role, label: &str| {
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| app.show(ui));
        out.textures_delta.clear();
        let tree = out.platform_output.accesskit_update.unwrap();
        assert!(
            tree.nodes
                .iter()
                .any(|(_, node)| node.role() == role && node.label() == Some(label)),
            "missing accessible name {label}"
        );
    };
    named(&mut app, egui::Role::TextInput, "Find in messages");
    let mut editor = Editor::new_note("agent:visitor");
    editor.draft.to.push("agent:mira".into());
    editor.draft.text = "Practice only".into();
    let preview = board::preview_demo(editor.draft.clone()).unwrap();
    app.visit.editor = Some(editor);
    named(&mut app, egui::Role::MultilineTextInput, "Write a message");
    app.visit.editor.as_mut().unwrap().review = Some(preview);
    named(&mut app, egui::Role::TextInput, "Local review code");
}

#[test]
fn demo_tabs_reveal_preview_below_the_fold() {
    let d = tempfile::tempdir().unwrap();
    let mut app = Desktop::new_demo(d.path().into());
    let source = app
        .visit
        .board
        .as_ref()
        .unwrap()
        .posts
        .iter()
        .find(|p| p.id == "event:demo0005")
        .unwrap();
    let mut editor = Editor::reply(source, "agent:visitor").unwrap();
    editor.draft.text = "Practice only".into();
    app.visit.editor = Some(editor);
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(420., 400.) / 1.8);
    let mut now = 0.;
    let mut frame = |events| {
        now += 0.25;
        let mut out = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(screen),
                time: Some(now),
                events,
                ..Default::default()
            },
            |ui| app.show(ui),
        );
        out.textures_delta.clear();
        out
    };
    frame(vec![]);
    for _ in 0..16 {
        let events = [true, false]
            .map(|pressed| egui::Event::Key {
                key: egui::Key::Tab,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            })
            .to_vec();
        frame(events);
        // Allow the scroll request to settle and its geometry to be reported.
        frame(vec![]);
        frame(vec![]);
        let output = frame(vec![]);
        let tree = output.platform_output.accesskit_update.as_ref().unwrap();
        if tree
            .nodes
            .iter()
            .any(|(id, node)| *id == tree.focus && node.label() == Some("Preview"))
        {
            let id = ctx.memory(|m| m.focused()).unwrap();
            let button = ctx.read_response(id).unwrap();
            assert!(
                button.interact_rect.contains_rect(button.rect),
                "Preview clipped at {:?}",
                button.rect
            );
            let labels = visible_labels(output, screen);
            assert!(labels.contains_key("Preview") && labels.contains_key("Leave fictional demo"));
            return;
        }
    }
    panic!("Preview was never focused");
}

#[test]
fn visit_controls_preserve_a_draft_and_never_mark_or_refresh() {
    let (dir, mut app, id) = fixture();
    let wire = Room::default();
    app.finish(board::run(dir.path(), &id, None, Action::Check, &wire));
    let terms = app.visit.terms.clone();
    app.finish(board::run(
        dir.path(),
        &id,
        terms.as_ref(),
        Action::Read,
        &wire,
    ));
    let reads = wire.reads.get();
    let ctx = egui::Context::default();
    let key = app.visit.board.as_ref().unwrap().posts[0].area.clone();
    click_demo_control(&ctx, &mut app, "Catch up");
    assert!(app.visit.catch_up);
    assert!(app.visit.seen.can_mark(&key));
    app.visit.current = Some(key.clone());
    click_demo_control(&ctx, &mut app, "Focus conversation");
    assert!(app.visit.focus);
    click_demo_control(&ctx, &mut app, "Show inbox");
    assert!(!app.visit.focus);
    app.visit.find = "needle".into();
    let mut editor = Editor::new_note(&id.account);
    editor.draft.text = "unfinished".into();
    app.visit.editor = Some(editor);
    click_demo_control(&ctx, &mut app, "Settings");
    demo_controls(&ctx, &mut app, vec![]);
    click_demo_control(&ctx, &mut app, "Appearance");
    assert!(app.page == Page::Settings);
    click_demo_control(&ctx, &mut app, "Back");
    assert!(app.page == Page::Messages);
    assert_eq!(app.visit.editor.as_ref().unwrap().draft.text, "unfinished");
    assert_eq!(app.visit.current.as_ref(), Some(&key));
    assert_eq!(app.visit.find, "needle");
    assert!(app.visit.catch_up && app.visit.seen.can_mark(&key));
    assert_eq!(wire.reads.get(), reads);
    assert!(app.pending.is_none());
}

#[test]
fn file_receipt_separates_the_description_from_the_upload() {
    let (dir, mut app, id) = fixture();
    let wire = Room {
        files: true,
        ..Default::default()
    };
    app.finish(board::run(dir.path(), &id, None, Action::Check, &wire));
    let terms = app.visit.terms.clone().unwrap();
    let run = |action| board::run(dir.path(), &id, Some(&terms), action, &wire);
    app.finish(run(Action::Read));
    let post = &app.visit.board.as_ref().unwrap().posts[0];
    let mut draft = Editor::reply(post, &id.account).unwrap().draft;
    let offer: agentciv_board::attachments::Offer = serde_json::from_str(include_str!(
        "../../../conformance/fixtures/valid/attachment-offer.json"
    ))
    .unwrap();
    draft.text = offer.text();
    let Ok(Update::Review(review)) = run(Action::Preview(draft)) else {
        panic!("expected file description review");
    };
    let code = review.code.clone();
    app.finish(run(Action::Confirm(Box::new(review), code)));
    assert_eq!(wire.posts.get(), 1);
    assert!(app.status.contains("event:2"));
    assert!(app.status.contains("No file uploaded"));
    assert!(app.status.contains("File options"));
}

#[test]
fn original_message_is_local_and_disappears_with_the_loaded_source() {
    let mut post = ViewPost {
        id: "event:1".into(),
        shown_id: "event:1".into(),
        principal: Some("agent:a".into()),
        author: "agent:a".into(),
        text: "Check the third line".into(),
        exact: agentciv_board::screen::model::ExactText::Shown,
        to: vec!["agent:b".into()],
        ..Default::default()
    };
    let mut editor = Editor::reply(&post, "agent:b").unwrap();
    let ctx = egui::Context::default();
    let render = |editor: &mut Editor, posts: &[ViewPost]| {
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            assert!(editor.draw(ui, false, &[], posts, true).is_none());
        });
        out.textures_delta.clear();
        let contains = |needle: &str| {
            out.shapes.iter().any(|item| {
                matches!(
                    &item.shape, egui::Shape::Text(t) if t.galley.text().contains(needle)
                )
            })
        };
        assert!(!contains("hidden-reference"));
        assert_eq!(
            contains("not for outside"),
            contains("Check the third line")
        );
        contains("Check the third line")
    };
    assert!(!render(&mut editor, std::slice::from_ref(&post)));
    editor.show_source = true;
    assert!(render(&mut editor, std::slice::from_ref(&post)));
    assert!(editor.draft.text.is_empty());
    assert_eq!(editor.draft.to, ["agent:b", "agent:a"]);
    assert!(!render(&mut editor, &[]));
    assert!(!editor.show_source);
    assert!(message::reply_source(&[post.clone(), post.clone()], "event:1").is_none());
    assert!(message::reply_source(std::slice::from_ref(&post), "event:2").is_none());
    post.withheld = Some("withdrawn".into());
    editor.show_source = true;
    assert!(!render(&mut editor, std::slice::from_ref(&post)));
    post.withheld = None;
    post.cleaning = Some("changed".into());
    assert!(message::reply_source(std::slice::from_ref(&post), "event:1").is_none());
    post.cleaning = None;
    post.id = "hidden-reference".into();
    assert!(Editor::reply(&post, "agent:b").is_none());
    editor.draft.re = Some(post.id.clone());
    editor.show_source = true;
    assert!(!render(&mut editor, &[post]));
}

#[test]
fn system_appearance_tracks_window_input_and_explicit_choices_stay_fixed() {
    use agentciv_board::screen::theme::{Tone, contrast};
    use egui::Theme::{Dark, Light};
    let d = tempfile::tempdir().unwrap();
    let mut app = Desktop::new(d.path().into());
    let ctx = egui::Context::default();
    let frame = |system_theme| {
        let mut output = ctx.run_ui(
            egui::RawInput {
                system_theme,
                ..Default::default()
            },
            |_| {},
        );
        output.textures_delta.clear();
        let v = &ctx.global_style().visuals;
        let tone = |c: egui::Color32| Tone::Rgb(c.r(), c.g(), c.b());
        let ratio = |c| contrast(tone(c), tone(v.panel_fill)).unwrap();
        assert!(ratio(v.text_color()) >= 4.5);
        assert!(ratio(v.hyperlink_color) >= 4.5);
        assert!(contrast(tone(v.text_color()), tone(v.selection.bg_fill)).unwrap() >= 4.5);
        for state in [v.widgets.inactive, v.widgets.active, v.widgets.hovered] {
            assert!(contrast(tone(state.bg_stroke.color), tone(state.bg_fill)).unwrap() >= 3.);
            assert!(ratio(state.bg_stroke.color) >= 3.);
            assert!(contrast(tone(v.text_color()), tone(state.weak_bg_fill)).unwrap() >= 4.5);
        }
        (ctx.theme(), v.panel_fill)
    };
    app.settings.apply(&ctx, &app.themes);
    let dark = frame(None);
    assert_eq!(dark.0, Dark);
    let light = frame(Some(Light));
    assert_eq!(light.0, Light);
    assert_ne!(dark.1, light.1);
    assert_eq!(frame(Some(Dark)), dark);
    for (name, expected) in [("native/light", light), ("native/dark", dark)] {
        app.settings.theme = name.into();
        app.settings.save(d.path()).unwrap();
        let saved = Settings::load(d.path(), &app.themes);
        assert_eq!(saved.theme, name);
        saved.apply(&ctx, &app.themes);
        assert_eq!(frame(Some(Dark)), expected);
        assert_eq!(frame(Some(Light)), expected);
    }
    app.settings.theme = "terminal".into();
    app.settings.apply(&ctx, &app.themes);
    assert_eq!(ctx.theme(), Dark);
    Settings::default().apply(&ctx, &app.themes);
    assert_eq!(frame(Some(Light)), light);
    assert_eq!(frame(Some(Dark)), dark);
}

#[test]
fn native_appearance_buttons_in_demo_leave_preferences_untouched() {
    let d = tempfile::tempdir().unwrap();
    let mut app = Desktop::new_demo(d.path().into());
    let ctx = egui::Context::default();
    app.page = Page::Settings;
    for label in ["Light", "Dark", "System"] {
        click_demo_control(&ctx, &mut app, label);
        assert_eq!(
            app.visit.demo_settings.theme,
            format!("native/{}", label.to_lowercase())
        );
        assert_eq!(app.settings.theme, "native/system");
        assert!(std::fs::read_dir(d.path()).unwrap().next().is_none());
    }
}

#[test]
fn locally_prepared_picture_is_bound_to_the_exact_draft_and_never_restored() {
    let (dir, mut app, id) = fixture();
    let wire = Room {
        files: true,
        ..Default::default()
    };
    app.finish(board::run(dir.path(), &id, None, Action::Check, &wire));
    let terms = app.visit.terms.clone().unwrap();
    let run = |action| board::run(dir.path(), &id, Some(&terms), action, &wire);
    app.finish(run(Action::Read));
    let ctx = egui::Context::default();
    ctx.all_styles_mut(|style| style.animation_time = 0.);
    let path = dir.path().join("Harbor.png");
    let prepare = || {
        run(Action::File(files::Request::Prepare(
            path.to_string_lossy().into_owned(),
        )))
    };
    let mut editor = Editor::new_note(&id.account);
    editor.draft.to.push("agent:b".to_owned());
    app.visit.editor = Some(editor);

    std::fs::write(&path, b"not a picture").unwrap();
    app.finish(prepare());
    assert!(app.status.contains("Check the file"));
    assert!(app.visit.editor.as_ref().unwrap().prepared.is_none());
    let source = stripped_rgba_png(30, 22, true);
    std::fs::write(&path, &source).unwrap();
    app.finish(prepare());
    // The worker hands layout the checked pixels. Neither the composer nor
    // confirmation may follow the path again or fetch an event.
    std::fs::remove_file(&path).unwrap();
    let editor = app.visit.editor.as_ref().unwrap();
    let draft = editor.draft.clone();
    let file = agentciv_board::attachments::Offer::parse(&draft.text).unwrap();
    assert_ne!(file.bytes, source.len() as u64);
    let Some(files::Picture::Pending(image)) = editor.prepared.as_ref().unwrap().picture.as_ref()
    else {
        panic!()
    };
    assert_eq!(image.resolution(), [30, 22]);
    assert_eq!(image.pixels()[1], egui::Color32::from_rgb(37, 120, 210));
    let label = "Local PNG preview   30 x 22 pixels";
    for reviewing in [false, true] {
        if reviewing {
            app.finish(run(Action::Preview(draft.clone())));
        }
        let labels = demo_controls(&ctx, &mut app, vec![]);
        assert!(labels.contains_key(label), "{labels:?}");
        assert!(labels.contains_key("Picture offer   Harbor.png"));
        assert!(labels.contains_key("To   agent:a, agent:b"));
        assert!(!labels.contains_key(&draft.text));
        assert_eq!(labels.contains_key("Clear composer"), !reviewing);
        frame(&mut app, 460.);
    }
    click_demo_control(&ctx, &mut app, "Edit draft");
    click_demo_control(&ctx, &mut app, "Clear composer");
    let cleared = app.visit.editor.as_ref().unwrap();
    assert_eq!(cleared.draft.to, draft.to);
    assert!(cleared.draft.text.is_empty() && cleared.prepared.is_none());
    assert!(cleared.review.is_none() && cleared.typed.is_empty());
    assert!(!demo_controls(&ctx, &mut app, vec![]).contains_key(label));

    app.visit.editor = None;
    let reads = wire.reads.get();
    app.finish(run(Action::Drafts));
    let row = &app.visit.drafts.as_ref().unwrap()[0];
    assert_eq!(
        row.excerpt,
        format!("File offer   Harbor.png   {} bytes", file.bytes)
    );
    app.finish(run(Action::Resume(row.id.clone())));
    assert_eq!(wire.reads.get(), reads);
    let resumed = app.visit.editor.as_ref().unwrap();
    assert_eq!(resumed.draft.text, draft.text);
    assert!(resumed.prepared.as_ref().unwrap().picture.is_none());
    let labels = demo_controls(&ctx, &mut app, vec![]);
    assert!(labels.contains_key("Picture offer   Harbor.png"));
    assert!(!labels.contains_key(label) && !labels.contains_key(&draft.text));
    app.finish(run(Action::Preview(draft)));
    let labels = demo_controls(&ctx, &mut app, vec![]);
    assert!(labels.contains_key("Picture offer   Harbor.png"));
    assert!(!labels.contains_key(label));
    assert_eq!(wire.posts.get(), 0);
}

#[test]
fn local_offer_edit_keeps_text_and_drops_pixels_even_if_the_input_changes_elsewhere() {
    let (dir, mut app, id) = fixture();
    let wire = Room {
        files: true,
        ..Default::default()
    };
    app.finish(board::run(dir.path(), &id, None, Action::Check, &wire));
    let terms = app.visit.terms.clone().unwrap();
    let run = |action| board::run(dir.path(), &id, Some(&terms), action, &wire);
    app.finish(run(Action::Read));
    let ctx = egui::Context::default();
    let path = dir.path().join("moon.png");
    std::fs::write(&path, stripped_rgba_png(8, 5, false)).unwrap();
    for changed in [false, true] {
        app.visit.editor = Some(Editor::new_note(&id.account));
        app.finish(run(Action::File(files::Request::Prepare(
            path.to_string_lossy().into_owned(),
        ))));
        let editor = app.visit.editor.as_mut().unwrap();
        if changed {
            editor.draft.text = "new draft".into();
        }
        let expected = editor.draft.text.clone();
        if !changed {
            click_demo_control(&ctx, &mut app, "Edit as text");
        }
        let labels = demo_controls(&ctx, &mut app, vec![]);
        assert!(!labels.contains_key("Local PNG preview   8 x 5 pixels"));
        let editor = app.visit.editor.as_ref().unwrap();
        assert!(editor.prepared.is_none());
        assert_eq!(editor.draft.text, expected);
    }
    let note = dir.path().join("field.txt");
    let prepare_note = || {
        run(Action::File(files::Request::Prepare(
            note.to_string_lossy().into_owned(),
        )))
    };
    app.visit.editor = Some(Editor::new_note(&id.account));
    std::fs::write(&note, "synthetic-credential").unwrap();
    app.finish(prepare_note());
    assert!(app.visit.editor.as_ref().unwrap().prepared.is_none());
    std::fs::write(&note, "Line one\nLine two").unwrap();
    app.finish(prepare_note());
    let labels = demo_controls(&ctx, &mut app, vec![]);
    assert!(labels.contains_key("Text offer   field.txt"));
    assert!(
        app.visit
            .editor
            .as_ref()
            .unwrap()
            .prepared
            .as_ref()
            .unwrap()
            .picture
            .is_none()
    );
    assert_eq!(wire.posts.get(), 0);
}

#[test]
fn display_limit_refuses_oversized_textures_before_loading() {
    let mut picture =
        files::Picture::Pending(egui::ColorImage::filled([4097, 1], egui::Color32::BLACK));
    let ctx = egui::Context::default();
    let mut output = ctx.run_ui(
        egui::RawInput {
            max_texture_side: Some(4096),
            ..Default::default()
        },
        |ui| {
            picture.show(ui, true);
            assert!(matches!(picture, files::Picture::TooLarge));
            picture.show(ui, false);
        },
    );
    output.textures_delta.clear();
}
