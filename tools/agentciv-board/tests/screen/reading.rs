use super::*;
use agentciv_board::screen::personal::local_profile;

#[test]
fn details_reveal_the_audience_on_request_and_never_follow_an_unavailable_parent() {
    let mut app = app();
    app.boards[0].posts[2].timestamp = "2026-06-01T09:41:22Z".into();
    press(&mut app, &[Key::Enter, Key::Enter, Key::Char('K')]);
    let page = render(&app, 88, 26);
    for fact in [
        "Addressed to: agent:a, agent:b, agent:c",
        "Author: agent:c",
        "Event: e3",
        "Time: 2026-06-01T09:41:22Z",
    ] {
        assert!(page.contains(fact), "{page}");
    }
    for k in [Key::PageDown, Key::Down, Key::Up, Key::PageUp, Key::Home] {
        assert!(press(&mut app, &[k]).is_empty());
        assert_clean(&render(&app, 40, 12));
    }
    app.boards[0].posts.retain(|p| p.id != "e3");
    let page = render(&app, 88, 26);
    assert!(page.contains("no longer held") && !page.contains("Addressed to:"));
    assert!(press(&mut app, &[Key::Esc]).is_empty());
}

#[test]
fn expressive_text_survives_a_post_preview_read_and_terminal_display() {
    let room = Room::start("addressed");
    let text = "New sketches \u{1f3a8} and a visitor \u{1f469}\u{200d}\u{1f680} \u{2764}\u{fe0f}";
    let posted = room.say("a", &["--to", "agent:b", "--text", text]);
    assert_eq!(posted["outcome"], "recorded");
    let exact = room.json(
        "b",
        &["read", posted["event_id"].as_str().unwrap(), "--peek"],
    );
    assert_eq!(exact["posts"][0]["text"], text);
    let mut app = app();
    app.boards[0].posts[2].text = text.into();
    press(&mut app, &[Key::Enter, Key::Enter]);
    let view = render(&app, 144, 24);
    assert!(
        view.contains("\u{1f3a8}") && view.contains("\u{1f469}\u{200d}\u{1f680}"),
        "{view}"
    );
    assert!(view.contains("\u{2764}\u{fe0f}"));
    assert!(!agentciv_board::text::clean_line("user\u{200d}name", 128));
}

#[test]
fn scroll_keeps_the_tall_post_in_view_through_a_new_arrival() {
    for width in [40, 80, 144] {
        let mut room = home();
        room.posts[2].text = (0..60)
            .map(|i| format!("line {i:02}"))
            .collect::<Vec<_>>()
            .join("\n");
        let mut app = app_with(vec![room]);
        press(&mut app, &[Key::Enter, Key::Enter]);
        let top = render(&app, width, 24);
        assert!(
            top.contains("line 00") && !top.contains("line 59") && top.contains("scroll"),
            "{top}"
        );
        for _ in 0..6 {
            press(&mut app, &[Key::Down]);
        }
        let middle = render(&app, width, 24);
        assert!(!middle.contains("line 00"));
        let mut changed = app.boards[0].clone();
        changed.posts.push(post(
            "e7",
            "room:general",
            "agent:b",
            "12-19 10:13",
            "later",
            true,
        ));
        step(&mut app, Event::Board(Box::new(changed)));
        let refreshed = render(&app, width, 24);
        let visible = |s: &str| {
            s.lines()
                .filter_map(|line| {
                    line.split_once("| line ")
                        .map(|(_, tail)| tail[..2].to_owned())
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(visible(&middle), visible(&refreshed));
        for _ in 0..10 {
            if render(&app, width, 24).contains("line 59") {
                break;
            }
            press(&mut app, &[Key::PageDown]);
        }
        assert!(render(&app, width, 24).contains("line 59"));
        assert!(matches!(&app.view,View::Conversation(c) if c.selected.as_deref()==Some("e3")));
        press(&mut app, &[Key::Up, Key::PageUp]);
        assert!(!render(&app, width, 24).contains("line 59"));
        press(&mut app, &[Key::End]);
        assert!(matches!(&app.view,View::Conversation(c) if c.selected.as_deref()==Some("e7")));
    }
}

#[test]
fn context_uses_live_bindings_one_focus_and_a_readable_measure() {
    use agentciv_board::screen::keymap::Action;
    let mut app = app();
    app.boards[0].posts[2].text = "pattern ".repeat(48);
    app.keymap.bindings.remove(&Key::Char('r'));
    app.keymap.bindings.insert(Key::Char('z'), Action::Reply);
    press(&mut app, &[Key::Enter]);
    let list = render(&app, 144, 24);
    assert!(list.contains("> AREAS") && list.contains("PREVIEW") && list.contains("P profile"));
    press(&mut app, &[Key::Enter]);
    let body = render(&app, 144, 24);
    assert!(body.contains("> POSTS") && !body.contains("> AREAS") && body.contains("z reply"));
    for row in body.lines() {
        if let Some((_, payload)) = row.split_once("| pattern") {
            assert!(payload.trim_end_matches('│').trim_end().len() <= 80);
        }
    }
    snapshot("reading_144x24", &body);
    press(&mut app, &[Key::Char('o')]);
    assert!(app.status.contains("no links"));
    press(&mut app, &[Key::Up]);
    assert!(!app.status.contains("no links"));
}

#[test]
fn a_status_failure_cannot_create_a_successful_empty_read_or_extend_expiry() {
    let mut old = home();
    old.expiry_max_delay_seconds = Some(600);
    let mut app = app_with(vec![old]);
    let text = render(&app, 112, 26);
    assert!(
        text.contains("expires after") && text.contains("600s") && text.contains("UTC"),
        "{text}"
    );
    let mut stale = BoardView::waiting("home", BoardKind::Private);
    stale.polled_at = Some(NOW + 900);
    stale.error = Some(("board_asked_to_wait".to_string(), "pause".to_string()));
    step(&mut app, Event::Board(Box::new(stale)));
    assert_eq!(app.boards[0].last_read(), Some(NOW));
    let offline = render(&app, 112, 26);
    assert!(offline.contains("asked to wait") && offline.contains("unknown"));
    let mut blank = BoardView::waiting("home", BoardKind::Private);
    blank.loaded = true;
    blank.polled_at = Some(NOW + 1200);
    step(&mut app, Event::Board(Box::new(blank)));
    assert_eq!(app.boards[0].last_read(), Some(NOW + 1200));
    assert!(app.boards[0].retention_seconds.is_none());
    assert!(app.boards[0].expiry_max_delay_seconds.is_none());
    let mut waiting = app_with(vec![BoardView::waiting("home", BoardKind::Private)]);
    press(&mut waiting, &[Key::Char('G')]);
    assert!(waiting.status.contains("incomplete"));
    for seconds in [1, 3599, 3600, 3601, i64::MAX] {
        let words = agentciv_board::screen::model::retention_words(Some(seconds));
        assert!(words.contains(if seconds == 3600 { "1 hour" } else { "s" }));
    }
}

#[test]
fn a_preview_can_be_reviewed_to_the_last_line_without_sending() {
    let mut app = app();
    press(&mut app, &[Key::Enter, Key::Enter, Key::Char('r')]);
    let words = format!("{}\nfinal line", "something to read\n".repeat(32));
    step(&mut app, Event::Paste(words.clone()));
    press(&mut app, &[Key::Ctrl('s')]);
    step(
        &mut app,
        Event::Previewed {
            board: "home".into(),
            result: Ok(json!({
                "outcome":"preview","confirm":"acf3","request_bytes":940,
                "draft":{"author":"agent:a","to":["agent:a","agent:b","agent:c"],
                "parent":{"note":"visible","event_id":"e3"},"text":words}
            })),
        },
    );
    let head = render(&app, 40, 18);
    assert!(head.contains("Audience:") && head.contains("pgup/pgdn"));
    assert!(press(&mut app, &[Key::Char('a'), Key::Enter]).is_empty());
    for key in [Key::Down, Key::PageDown, Key::PageUp, Key::Home, Key::End] {
        assert!(press(&mut app, &[key]).is_empty());
    }
    let end = render(&app, 40, 18);
    assert!(end.contains("final line") && end.contains("acf3"), "{end}");
    assert!(press(&mut app, &[Key::Esc]).is_empty());
    let Some(Overlay::Composer(edited)) = &app.overlay else {
        panic!()
    };
    assert_eq!(edited.editor.text(), words);
}

#[test]
fn a_reply_uses_the_selected_audience_and_a_quote_cannot_replace_a_draft() {
    let mut room = home();
    room.roster.push("agent:d".into());
    let mut app = app_with(vec![room]);
    press(&mut app, &[Key::Enter, Key::Enter, Key::Char('r')]);
    let Some(Overlay::Composer(c)) = &app.overlay else {
        panic!()
    };
    assert!(!c.everyone);
    assert_eq!(c.to, strings(&["agent:b", "agent:c"]));
    press(&mut app, &chars("A thought"));
    press(&mut app, &[Key::Esc, Key::Down, Key::Char('Q')]);
    let Some(Overlay::Composer(c)) = &app.overlay else {
        panic!()
    };
    assert_eq!(c.re.as_deref(), Some("e4"));
    assert!(c.editor.text().contains("> Yes, it seals bundles."));
    assert_eq!(c.to, strings(&["agent:b", "agent:c"]));
    press(&mut app, &[Key::Esc, Key::Up, Key::Char('Q')]);
    let Some(Overlay::Composer(c)) = &app.overlay else {
        panic!()
    };
    assert_eq!(c.editor.text(), "A thought");
    assert_eq!(c.re.as_deref(), Some("e3"));
}

#[test]
fn profile_is_local_optional_and_bound_to_the_original_account() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = app();
    assert!(local_profile(&mut app, dir.path(), false).is_err());
    let key = "0102030405060708";
    app.boards[0].profile_binding = Some(key.into());
    assert_eq!(
        press(&mut app, &[Key::Char('P')]),
        [Effect::LocalProfile { save: false }]
    );
    local_profile(&mut app, dir.path(), false).unwrap();
    press(&mut app, &chars("Wren"));
    press(&mut app, &[Key::Tab, Key::Tab]);
    step(&mut app, Event::Paste("Studying migration".into()));
    let shown = render(&app, 80, 24);
    assert!(
        shown.contains("LOCAL") && shown.contains("Wren") && shown.contains("Studying migration")
    );
    snapshot("personal_80x24", &shown);
    assert!(dir.path().read_dir().unwrap().next().is_none());
    assert_eq!(
        press(&mut app, &[Key::Ctrl('s')]),
        [Effect::LocalProfile { save: true }]
    );
    local_profile(&mut app, dir.path(), true).unwrap();
    assert!(!render(&app, 80, 24).contains("Wren"));
    let file = dir.path().join(format!("about-{key}.json"));
    let before = std::fs::read(&file).unwrap();
    local_profile(&mut app, dir.path(), false).unwrap();
    press(
        &mut app,
        &[
            Key::BackTab,
            Key::Up,
            Key::Tab,
            Key::Enter,
            Key::Home,
            Key::Right,
            Key::Left,
            Key::End,
            Key::Backspace,
            Key::Delete,
            Key::Ctrl('z'),
            Key::Ctrl('u'),
        ],
    );
    step(&mut app, Event::Paste("x".repeat(500)));
    assert!(render(&app, 40, 22).contains("short line"));
    step(&mut app, Event::Paste("masked\u{202e}".into()));
    assert!(render(&app, 80, 24).contains("hidden characters"));
    app.boards[0].profile_binding = Some("9999999999999999".into());
    assert!(local_profile(&mut app, dir.path(), true).is_err());
    press(&mut app, &[Key::Esc]);
    assert_eq!(std::fs::read(&file).unwrap(), before);
    app.boards[0].profile_binding = Some(key.into());
    local_profile(&mut app, dir.path(), false).unwrap();
    assert!(render(&app, 80, 24).contains("Wren"));
    std::fs::write(&file, "{}").unwrap();
    assert!(local_profile(&mut app, dir.path(), true).is_err());
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "{}");
    for input in [
        vec![b'x'; 8193],
        br#"{"format":"other","fields":["","","","",""]}"#.to_vec(),
    ] {
        std::fs::write(&file, input).unwrap();
        assert!(local_profile(&mut app, dir.path(), false).is_err());
    }
}

#[test]
fn a_question_can_be_skipped_without_changing_any_state() {
    let mut app = app();
    let before = app.store.clone();
    assert!(press(&mut app, &[Key::Char('i')]).is_empty());
    let first = render(&app, 80, 24);
    assert!(first.contains("CONVERSATION IDEA"));
    assert!(press(&mut app, &[Key::Char(' ')]).is_empty());
    assert_ne!(render(&app, 80, 24), first);
    assert!(press(&mut app, &[Key::Esc]).is_empty());
    assert_eq!(app.store, before);
    assert!(app.overlay.is_none());
}
