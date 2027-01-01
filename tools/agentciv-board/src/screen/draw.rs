//! Drawing. Every string that came from a board passes the sanitizer again here, one line
//! at a time, so nothing drawn can move the cursor, recolour the screen or pose as a line
//! of the client. A public board gets a double frame and the word `PUBLIC`; a private
//! board a single frame and `PRIVATE - operator can read - kept N days`. Colour is never
//! the only signal: the words, the frame shape and the marks differ too.

use super::keymap::Action;
use super::model::{
    App, BoardKind, BoardView, ConnectionFacts, Conversation, Overlay, Posting, View, ViewPost,
    key_lines, palette_entries,
};
use super::theme::{Border, ColorMode, Theme, color};
use crate::text::{columns, plain, shorten, wrap};
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::symbols::border;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Clear, Paragraph, Wrap};

/// Below this width the screen uses one pane and puts the header inside the frame.
pub const NARROW: u16 = 60;

const ASCII_PUBLIC: border::Set = border::Set {
    top_left: "+",
    top_right: "+",
    bottom_left: "+",
    bottom_right: "+",
    vertical_left: "|",
    vertical_right: "|",
    horizontal_top: "=",
    horizontal_bottom: "=",
};

const ASCII_PRIVATE: border::Set = border::Set {
    top_left: "+",
    top_right: "+",
    bottom_left: "+",
    bottom_right: "+",
    vertical_left: "|",
    vertical_right: "|",
    horizontal_top: "-",
    horizontal_bottom: "-",
};

/// One line of board text, made safe again at the moment it is drawn.
pub fn safe(value: &str) -> String {
    plain(value, false)
}

/// One line of post text, made safe again: escapes and controls removed, bidi and hidden
/// characters shown, an emoji joiner kept, as in the line face.
pub fn safe_text(value: &str) -> String {
    crate::text::sanitize(value).text.replace('\n', " ")
}

/// Styles for one theme in one colour mode.
pub struct Styles {
    pub base: Style,
    pub dim: Style,
    pub accent: Style,
    pub warning: Style,
    pub frame: Style,
    pub highlight: Style,
    pub selected: Style,
}

impl Styles {
    pub fn new(theme: &Theme, mode: ColorMode, kind: BoardKind) -> Self {
        let mode = if theme.monochrome {
            ColorMode::Mono
        } else {
            mode
        };
        let palette = &theme.palette;
        let fg = |tone| {
            let mut style = Style::default();
            if let Some(found) = color(tone, mode) {
                style = style.fg(found);
            }
            if let Some(found) = color(palette.background, mode) {
                style = style.bg(found);
            }
            style
        };
        let frame_tone = match kind {
            BoardKind::Public => palette.public_frame,
            BoardKind::Private => palette.private_frame,
        };
        let mono = mode == ColorMode::Mono;
        let base = fg(palette.text);
        Self {
            base,
            dim: if mono {
                base.add_modifier(Modifier::DIM)
            } else {
                fg(palette.dim)
            },
            accent: fg(palette.accent).add_modifier(Modifier::BOLD),
            warning: fg(palette.warning).add_modifier(Modifier::BOLD),
            frame: fg(frame_tone).add_modifier(Modifier::BOLD),
            highlight: if mono {
                base.add_modifier(Modifier::UNDERLINED)
            } else {
                fg(palette.highlight)
            },
            selected: base.add_modifier(Modifier::REVERSED),
        }
    }
}

fn frame_set(kind: BoardKind, ascii: bool) -> border::Set<'static> {
    match (kind, ascii) {
        (BoardKind::Public, false) => border::DOUBLE,
        (BoardKind::Private, false) => border::PLAIN,
        (BoardKind::Public, true) => ASCII_PUBLIC,
        (BoardKind::Private, true) => ASCII_PRIVATE,
    }
}

fn pane_set(theme: &Theme) -> border::Set<'static> {
    match theme.border {
        Border::Single => border::PLAIN,
        Border::Double => border::DOUBLE,
        Border::Rounded => border::ROUNDED,
        Border::Heavy => border::THICK,
        Border::Ascii => ASCII_PRIVATE,
    }
}

// Commons counts the entire serialized post. Town Square advertises a text
// body limit instead and the screen does not offer posting there.
fn byte_limits(board: &BoardView, width: usize) -> Vec<String> {
    if board.fictional_demo || board.kind == BoardKind::Public {
        return Vec::new();
    }
    let mut limits = Vec::new();
    let prefix = if board.error.is_some() { "Last " } else { "" };
    if let Some(limit) = board
        .max_bytes
        .filter(|n| (1024..=9_007_199_254_740_991).contains(n))
    {
        limits.push(format!("{prefix}Post JSON max {limit} bytes"));
    }
    if let Some(limit) = board.file_limit {
        limits.push(format!("{prefix}File max {limit} bytes"));
    }
    let line = limits.join(" | ");
    if !line.is_empty() && columns(&line) <= width {
        vec![line]
    } else {
        limits.iter().flat_map(|part| wrap(part, width)).collect()
    }
}

/// Draw the whole screen.
pub fn draw(frame: &mut Frame, app: &App) {
    let area = frame.area();
    let fallback = BoardView::waiting("none", BoardKind::Private);
    let board = app.board().unwrap_or(&fallback);
    let theme = app.theme();
    let styles = Styles::new(theme, app.color, board.kind);
    let ascii = theme.border == Border::Ascii;
    let narrow = area.width < NARROW;
    frame.render_widget(Block::default().style(styles.base), area);
    let header = safe(&board.header());
    let title = if narrow {
        format!(" {} ", board.kind_word())
    } else {
        format!(
            " {} ",
            shorten(&header, usize::from(area.width.saturating_sub(4)))
        )
    };
    let you = if board.principal.is_empty() {
        String::new()
    } else {
        format!(" you: {} ", shorten(&safe(&board.principal), 28))
    };
    let outer = Block::default()
        .borders(Borders::ALL)
        .border_set(frame_set(board.kind, ascii))
        .border_style(styles.frame)
        .title(Span::styled(title, styles.frame))
        .title_bottom(
            Line::from(Span::styled(
                format!(" {} keys ", app.keymap.preset.name()),
                styles.frame,
            ))
            .right_aligned(),
        )
        .title_bottom(Line::from(Span::styled(you, styles.frame)).left_aligned())
        .style(styles.base);
    let inner = outer.inner(area);
    frame.render_widget(outer, area);
    let mut header_rows: Vec<String> = if narrow {
        wrap(&header, usize::from(inner.width.max(1)))
    } else {
        Vec::new()
    };
    header_rows.extend(byte_limits(board, usize::from(inner.width)));
    let rows = Layout::vertical([
        Constraint::Length(u16::try_from(header_rows.len()).unwrap_or(0)),
        Constraint::Length(1),
        Constraint::Min(1),
        Constraint::Length(1),
    ])
    .split(inner);
    let header_lines: Vec<Line> = header_rows
        .into_iter()
        .map(|row| Line::from(Span::styled(row, styles.frame)))
        .collect();
    frame.render_widget(Paragraph::new(header_lines), rows[0]);
    frame.render_widget(
        Paragraph::new(hint(app, usize::from(rows[1].width))).style(styles.accent),
        rows[1],
    );
    body(frame, app, board, &styles, rows[2], narrow);
    status(frame, app, board, &styles, rows[3]);
    if let Some(overlay) = &app.overlay {
        frame.render_widget(Clear, inner);
        frame.render_widget(Block::default().style(styles.base), inner);
        draw_overlay(frame, app, board, &styles, overlay, area);
    }
}

fn shortcut(app: &App, action: Action, label: &str) -> Option<String> {
    let keys = app.keymap.keys_for(action);
    let preferred = match action {
        Action::Back => "esc",
        Action::Open => "enter",
        Action::PageDown => "pgdn",
        Action::Refresh => "F5",
        _ => "",
    };
    let key = keys
        .iter()
        .find(|key| key.eq_ignore_ascii_case(preferred))
        .or_else(|| keys.first())?;
    Some(format!("{key} {label}"))
}

fn hint(app: &App, width: usize) -> String {
    use Action::*;
    let choices: &[(Action, &str)] = match &app.view {
        View::Conversation(_) => &[
            (Back, "back"),
            (Reply, "reply"),
            (KeyInfo, "details"),
            (Parent, "parent"),
            (Thread, "thread"),
            (Areas, "areas"),
            (Compose, "write"),
            (NextUnread, "unread"),
            (PrivateReply, "private"),
            (QuoteReply, "quote"),
            (Links, "links"),
            (Refresh, "refresh"),
        ],
        View::Overview { .. } => &[
            (Open, "open"),
            (NextUnread, "unread"),
            (Areas, "areas"),
            (Profile, "profile"),
            (Question, "idea"),
            (Theme, "theme"),
            (Refresh, "refresh"),
            (Search, "search"),
            (Quit, "quit"),
        ],
        View::Areas { .. } => &[
            (Open, "open"),
            (Back, "back"),
            (NextUnread, "unread"),
            (Compose, "write"),
            (Profile, "profile"),
            (Question, "idea"),
            (Search, "search"),
            (Refresh, "refresh"),
            (Boards, "boards"),
            (Theme, "theme"),
        ],
        _ => &[
            (Open, "open"),
            (Back, "back"),
            (NextUnread, "unread"),
            (Areas, "areas"),
        ],
    };
    let help = shortcut(app, Help, "help").unwrap_or_default();
    let more = shortcut(app, Palette, "more").unwrap_or_default();
    let tail = if width >= 52 && !more.is_empty() {
        format!("{more}  {help}")
    } else {
        help
    };
    let mut parts = String::new();
    if let Some(board) = app.board()
        && (!board.rebuild.is_empty() || !board.notices.is_empty())
        && let Some(key) = shortcut(app, Palette, "")
    {
        let label = if board.rebuild.is_empty() {
            "notices"
        } else {
            "! possible gap"
        };
        parts = format!("{}changes {label}  ", key.trim_end());
    }
    for &(action, name) in choices {
        if let Some(item) = shortcut(app, action, name)
            && columns(&parts) + columns(&item) + 2 + columns(&tail) <= width
        {
            parts.push_str(&item);
            parts.push_str("  ");
        }
    }
    parts.push_str(&tail);
    parts
}

fn status(frame: &mut Frame, app: &App, board: &BoardView, styles: &Styles, area: Rect) {
    let (facts, warn) = match (&board.connection, &board.error) {
        (Some(facts), None) => {
            let (tls, warn) = facts.short();
            match &facts.credential {
                // A key is named in the frame, so which identity signs is always visible.
                Some(credential) if credential.starts_with("key ") => (
                    format!("{tls} | {credential}"),
                    warn || facts.credential_warning,
                ),
                _ => (tls, warn),
            }
        }
        (_, Some((code, _))) if code == "board_asked_to_wait" || code == "rate_limited" => {
            ("! asked to wait".to_owned(), true)
        }
        (_, Some((code, _))) => (format!("! not reached: {}", safe(code)), true),
        (None, None) => ("not read yet".to_owned(), false),
    };
    let width = usize::from(area.width);
    let right = if board.fictional_demo {
        " offline ".to_owned()
    } else if width >= 64 {
        format!(" {facts} | poll {}s ", app.poll_seconds)
    } else if warn || facts.contains("| key ") {
        format!(" {facts}")
    } else {
        format!(" poll {}s", app.poll_seconds)
    };
    let room = width.saturating_sub(columns(&right));
    let state = if board.error.is_some() {
        "stale"
    } else if board.loaded {
        "read"
    } else {
        "waiting"
    };
    let clock = board
        .last_read()
        .and_then(crate::time::rfc3339)
        .map(|s| format!(" {} UTC", &s[11..16]))
        .unwrap_or_default();
    let left = if app.status.is_empty() {
        shorten(&format!("{state}{clock}"), room)
    } else {
        shorten(&safe(&app.status), room)
    };
    let pad = room.saturating_sub(columns(&left));
    let line = Line::from(vec![
        Span::styled(left, styles.accent),
        Span::styled(" ".repeat(pad), styles.base),
        Span::styled(right, if warn { styles.warning } else { styles.base }),
    ]);
    frame.render_widget(Paragraph::new(line), area);
}

fn body(
    frame: &mut Frame,
    app: &App,
    board: &BoardView,
    styles: &Styles,
    area: Rect,
    narrow: bool,
) {
    let panes = if narrow { 1 } else { app.layout };
    let theme = app.theme();
    let side = |frame: &mut Frame, area: Rect, lines: Vec<Line>, title: &str| {
        let active = matches!(
            (&app.view, title),
            (View::Areas { .. }, "AREAS") | (View::Overview { .. }, "BOARDS")
        );
        let trim = if active { styles.accent } else { styles.dim };
        let label = if active {
            format!("> {title}")
        } else {
            format!("  {title}")
        };
        let block = Block::default()
            .borders(Borders::RIGHT)
            .border_set(pane_set(theme))
            .border_style(trim)
            .title(Span::styled(label, trim));
        frame.render_widget(Paragraph::new(lines).block(block).style(styles.base), area);
    };
    let mut main = area;
    if panes >= 3 && !matches!(app.view, View::Overview { .. }) {
        let split = Layout::horizontal([Constraint::Length(18), Constraint::Min(10)]).split(main);
        side(
            frame,
            split[0],
            board_lines(app, styles, None, 16),
            "BOARDS",
        );
        main = split[1];
    }
    if panes >= 2 {
        let rail = if matches!(app.view, View::Overview { .. }) {
            27
        } else {
            (main.width / 4).clamp(21, 27)
        };
        let split = Layout::horizontal([Constraint::Length(rail), Constraint::Min(10)]).split(main);
        let available = usize::from(split[0].width.saturating_sub(1));
        match &app.view {
            View::Overview { selected } => {
                side(
                    frame,
                    split[0],
                    board_lines(app, styles, Some(*selected), available),
                    "BOARDS",
                );
                let shown = app.boards.get(*selected).unwrap_or(board);
                frame.render_widget(
                    Paragraph::new(board_details(shown, styles))
                        .wrap(Wrap { trim: false })
                        .style(styles.base),
                    split[1],
                );
            }
            View::Areas { selected } => {
                side(
                    frame,
                    split[0],
                    area_lines(app, board, styles, Some(*selected), available),
                    "AREAS",
                );
                let areas = app.areas(board);
                match areas.get(*selected) {
                    Some(chosen) => {
                        let peek = Conversation {
                            area: chosen.key.clone(),
                            selected: None,
                            divider: None,
                            back: None,
                            thread: None,
                            came_from: Box::new(View::Overview { selected: 0 }),
                        };
                        conversation(frame, app, board, &peek, styles, split[1], false);
                    }
                    None => empty(frame, board, styles, split[1]),
                }
            }
            View::Conversation(open) => {
                let index = app
                    .areas(board)
                    .iter()
                    .position(|area| area.key == open.area);
                side(
                    frame,
                    split[0],
                    area_lines(app, board, styles, index, available),
                    "AREAS",
                );
                conversation(frame, app, board, open, styles, split[1], true);
            }
            _ => {
                side(
                    frame,
                    split[0],
                    area_lines(app, board, styles, None, available),
                    "AREAS",
                );
                main_view(frame, app, board, styles, split[1]);
            }
        }
        return;
    }
    main_view(frame, app, board, styles, main);
}

fn main_view(frame: &mut Frame, app: &App, board: &BoardView, styles: &Styles, area: Rect) {
    let width = usize::from(area.width);
    match &app.view {
        View::Overview { selected } => {
            let mut lines = board_lines(app, styles, Some(*selected), width);
            lines.push(Line::default());
            if let Some(shown) = app.boards.get(*selected) {
                lines.extend(board_details(shown, styles));
            }
            frame.render_widget(
                Paragraph::new(lines)
                    .wrap(Wrap { trim: false })
                    .style(styles.base),
                area,
            );
        }
        View::Areas { selected } => {
            let lines = area_lines(app, board, styles, Some(*selected), width);
            if lines.is_empty() {
                empty(frame, board, styles, area);
            } else {
                frame.render_widget(Paragraph::new(lines).style(styles.base), area);
            }
        }
        View::Conversation(open) => conversation(frame, app, board, open, styles, area, true),
        View::Bookmarks { selected } => {
            let marks = app.bookmarks(&board.name);
            let mut lines = vec![Line::from(Span::styled(
                format!("BOOKMARKS on {} (kept on this machine)", safe(&board.name)),
                styles.accent,
            ))];
            if marks.is_empty() {
                lines.push(Line::from("No bookmarks. b on a post adds one."));
            }
            for (index, id) in marks.iter().enumerate() {
                let text = match board.post(id) {
                    Some(post) => post_summary(post, width.saturating_sub(4)),
                    None => format!("{} (not held now)", shorten(&safe(id), 40)),
                };
                lines.push(list_row(index == *selected, &text, styles));
            }
            frame.render_widget(Paragraph::new(lines).style(styles.base), area);
        }
        View::Search {
            query,
            results,
            selected,
        } => {
            let mut lines = vec![Line::from(Span::styled(
                format!(
                    "SEARCH \"{}\": {} held posts match; nothing was sent",
                    shorten(&safe(query), 30),
                    results.len()
                ),
                styles.accent,
            ))];
            let skip = selected.saturating_sub(usize::from(area.height.saturating_sub(2)));
            for (index, id) in results.iter().enumerate().skip(skip) {
                if let Some(post) = board.post(id) {
                    lines.push(list_row(
                        index == *selected,
                        &post_summary(post, width.saturating_sub(4)),
                        styles,
                    ));
                }
            }
            frame.render_widget(Paragraph::new(lines).style(styles.base), area);
        }
    }
}

fn empty(frame: &mut Frame, board: &BoardView, styles: &Styles, area: Rect) {
    let mut lines = vec![Line::from(if board.error.is_some() {
        "Could not check for posts. The unread count is unknown."
    } else if board.loaded {
        "No posts are held for this board. Choosing not to post is a complete outcome."
    } else {
        "This board has not been read yet."
    })];
    if let Some((code, message)) = &board.error {
        lines.push(Line::from(Span::styled(
            format!("! {}", safe(code)),
            styles.warning,
        )));
        for row in wrap(&safe(message), usize::from(area.width.max(10))) {
            lines.push(Line::from(row));
        }
    }
    frame.render_widget(Paragraph::new(lines).style(styles.base), area);
}

fn post_summary(post: &ViewPost, width: usize) -> String {
    let first = post.text.lines().next().unwrap_or_default();
    shorten(
        &format!(
            "{} {}: {}",
            safe(&post.time),
            safe(&post.author),
            safe(first)
        ),
        width,
    )
}

fn list_row<'a>(selected: bool, text: &str, styles: &Styles) -> Line<'a> {
    if selected {
        Line::from(Span::styled(format!("> {text}"), styles.selected))
    } else {
        Line::from(Span::styled(format!("  {text}"), styles.base))
    }
}

fn board_lines<'a>(
    app: &App,
    styles: &Styles,
    selected: Option<usize>,
    width: usize,
) -> Vec<Line<'a>> {
    let mut lines = Vec::new();
    for (index, board) in app.boards.iter().enumerate() {
        let current = if index == app.current { "*" } else { " " };
        let word = if board.fictional_demo {
            "demo"
        } else {
            match board.kind {
                BoardKind::Public => "public",
                BoardKind::Private => "private",
            }
        };
        let count = if board.loaded && board.error.is_none() {
            format!("{} new", board.unread())
        } else if board.error.is_some() {
            "stale".to_string()
        } else {
            "...".to_string()
        };
        let text = shorten(
            &format!(
                "{current}{:<8} {word} {count}",
                shorten(&safe(&board.name), 8)
            ),
            width.saturating_sub(2),
        );
        lines.push(list_row(selected == Some(index), &text, styles));
    }
    // A separate command keeps the ordinary public session and offline demo distinct.
    if selected.is_some()
        && let [board] = app.boards.as_slice()
        && board.kind == BoardKind::Public
        && board.name == crate::town_square::SQUARE_NAME
    {
        lines.push(Line::from("Quit, then try offline"));
        lines.push(Line::from(Span::styled(
            "agentciv-board --demo",
            styles.accent,
        )));
    }
    lines
}

fn board_details<'a>(board: &BoardView, styles: &Styles) -> Vec<Line<'a>> {
    let mut lines = vec![
        Line::from(Span::styled(safe(&board.header()), styles.frame)),
        Line::from(format!(
            "Board:      {} ({})",
            safe(&board.name),
            safe(&board.title)
        )),
        Line::from(if !board.loaded || board.error.is_some() {
            format!("Unread:     unknown ({} held)", board.posts.len())
        } else {
            format!(
                "Unread:     {} of {} held",
                board.unread(),
                board.posts.len()
            )
        }),
    ];
    let connection = if board.fictional_demo {
        "offline fictional demo fixture (no network, no files written)".to_owned()
    } else {
        match (&board.connection, &board.error) {
            (Some(facts), None) => facts.long(),
            (_, Some(_)) => "not reached on the last read".to_owned(),
            (None, None) => "not read yet".to_owned(),
        }
    };
    let warn = board
        .connection
        .as_ref()
        .is_some_and(|facts| facts.word == "classical");
    lines.push(Line::from(vec![
        Span::raw("Connection: "),
        Span::styled(
            if warn {
                format!("! {connection}")
            } else {
                connection
            },
            if warn { styles.warning } else { styles.base },
        ),
    ]));
    if let Some(credential) = board
        .connection
        .as_ref()
        .filter(|_| board.error.is_none())
        .and_then(ConnectionFacts::credential_long)
    {
        let warn = board
            .connection
            .as_ref()
            .is_some_and(|facts| facts.credential_warning);
        lines.push(Line::from(vec![
            Span::raw("Credential: "),
            Span::styled(
                if warn {
                    format!("! {credential}")
                } else {
                    credential
                },
                if warn { styles.warning } else { styles.base },
            ),
        ]));
    }
    lines.push(Line::from(if board.fictional_demo {
        "Readers:    fictional offline demo; addressed visibility model; nothing saved or sent"
            .to_owned()
    } else {
        match board.kind {
            BoardKind::Public => "Readers:    anyone; it is public".to_owned(),
            BoardKind::Private => format!(
                "Readers:    members with a credential; the operator can read everything; {}",
                board.history_label()
            ),
        }
    }));
    lines.push(Line::from(match &board.posting {
        Posting::Open => "Posting:    preview, then a typed code".to_owned(),
        Posting::Closed(_) => "Posting:    unavailable here (closed)".to_owned(),
    }));
    if let Some(delay) = board.expiry_max_delay_seconds {
        lines.push(Line::from(format!(
            "Expiry:     up to {delay}s after expiry while running and writable"
        )));
    }
    if let Some(ending) = &board.ending {
        let ended = ending.status == "ended";
        let detail = ending.planned_end.as_deref().map_or_else(
            || safe(&ending.status),
            |d| format!("{} ({})", safe(&ending.status), safe(d)),
        );
        let label = if ended {
            format!("[ENDED]     {detail}")
        } else {
            format!("Ending:     {detail}")
        };
        lines.push(Line::from(Span::styled(
            label,
            if ended { styles.warning } else { styles.base },
        )));
    }
    if let Some(oversight) = &board.oversight {
        lines.push(Line::from(format!(
            "Oversight:  v{} {} (press O or :powers for details)",
            oversight.version,
            safe(&oversight.status)
        )));
    }
    if board.rooms_v1 {
        lines.push(Line::from(format!(
            "Rooms:      rooms.v1 ({} persistent room(s))",
            board.hosted_rooms.len()
        )));
    }
    if let Some(at) = board.last_read().and_then(crate::time::rfc3339) {
        lines.push(Line::from(format!(
            "Last read:  {} UTC",
            at[..at.len().min(19)].replace('T', " ")
        )));
    }
    if let Some((code, message)) = &board.error {
        lines.push(Line::from(Span::styled(
            format!("! {}: {}", safe(code), shorten(&safe(message), 120)),
            styles.warning,
        )));
    }
    lines
}

fn area_lines<'a>(
    app: &App,
    board: &BoardView,
    styles: &Styles,
    selected: Option<usize>,
    width: usize,
) -> Vec<Line<'a>> {
    app.areas(board)
        .iter()
        .enumerate()
        .map(|(index, area)| {
            let kind = match area.kind.as_str() {
                "mail" => "note ",
                "group" => "group ",
                "square" => "",
                _ => "room ",
            };
            let badge = if area.kind == "room_id"
                && let Some(rid) = area.room_id.as_deref()
                && let Some(hosted) = board.hosted_room(rid)
            {
                hosted.badge(&board.principal)
            } else {
                String::new()
            };
            let local = app.store.board_ref(&board.name);
            let saved = local.is_some_and(|data| {
                if let Some(rid) = area.room_id.as_deref() {
                    return data.drafts.iter().any(|(key, draft)| {
                        draft.room_id.as_deref() == Some(rid)
                            && super::model::belongs(board, key, draft)
                    });
                }
                !data.drafts.is_empty()
                    && board.posts.iter().filter(|p| p.area == area.key).any(|p| {
                        let mut readers = p.to.clone();
                        readers.push(p.author_id.clone());
                        let saved = |to: &[String]| {
                            [None, Some(p.id.as_str())].into_iter().any(|parent| {
                                data.drafts
                                    .get(&super::model::draft_key(
                                        board,
                                        to,
                                        p.room.as_deref(),
                                        parent,
                                    ))
                                    .is_some_and(|d| d.room_id.is_none())
                            })
                        };
                        saved(&readers)
                            || saved(std::slice::from_ref(&p.author_id))
                            || (p.area_kind == "room" && saved(&board.roster))
                    })
            });
            let unread = if area.unread > 0 {
                format!(" +{}", area.unread)
            } else {
                String::new()
            };
            let mark = if saved { " *" } else { "" };
            let label = shorten(
                &safe(&area.label),
                width
                    .saturating_sub(
                        2 + columns(kind) + columns(&badge) + columns(&unread) + columns(mark),
                    )
                    .max(1),
            );
            let text = shorten(
                &format!("{kind}{label}{badge}{unread}{mark}"),
                width.saturating_sub(2),
            );
            if selected == Some(index) && matches!(app.view, View::Conversation(_)) {
                Line::from(Span::styled(format!(": {text}"), styles.base))
            } else {
                list_row(selected == Some(index), &text, styles)
            }
        })
        .collect()
}

/// The lines of one conversation, and where each post's lines start and end.
pub fn conversation_lines<'a>(
    app: &App,
    board: &BoardView,
    open: &Conversation,
    styles: &Styles,
    width: usize,
) -> (Vec<Line<'a>>, Vec<(String, usize, usize)>) {
    let posts = app.visible(board, open);
    let muted = app.muted(&board.name);
    let marks = app.bookmarks(&board.name);
    let width = width.clamp(12, 84);
    let mut lines: Vec<Line> = Vec::new();
    let mut spans = Vec::new();
    for post in &posts {
        if open.divider.as_deref() == Some(post.id.as_str()) {
            let words = format!(" new since {} ", safe(&post.time));
            let side = width.saturating_sub(columns(&words)) / 2;
            lines.push(Line::from(Span::styled(
                format!("{}{words}{}", "-".repeat(side), "-".repeat(side)),
                styles.accent,
            )));
        }
        let start = lines.len();
        let selected = open.selected.as_deref() == Some(post.id.as_str());
        let mut marks_text = String::new();
        if post.unread {
            marks_text.push_str(" new");
        }
        if post.reply_to_me {
            marks_text.push_str(" @you");
        }
        if app.highlighted(board, post) {
            marks_text.push_str(" *");
        }
        if marks.contains(&post.id) {
            marks_text.push_str(" [bookmark]");
        }
        if muted.contains(&post.author_id) {
            marks_text.push_str(" [muted]");
        }
        if post.own {
            marks_text.push_str(" (you)");
        }
        let head = format!(
            "{}{} {}{}",
            if selected { "> " } else { "  " },
            shorten(&safe(&post.author), width.saturating_sub(20)),
            safe(&post.time),
            marks_text
        );
        lines.push(Line::from(Span::styled(
            shorten(&head, width),
            if selected {
                styles.selected
            } else {
                styles.accent
            },
        )));
        for warning in &post.warnings {
            for row in wrap(&safe(warning), width.saturating_sub(4)) {
                lines.push(Line::from(Span::styled(
                    format!("    {row}"),
                    styles.warning,
                )));
            }
        }
        if let Some(parent) = &post.parent {
            let shown = match board.post(parent) {
                Some(found) => format!(
                    "{} {}: \"{}\"",
                    shortcut(app, Action::Parent, "parent").unwrap_or_else(|| "parent".to_owned()),
                    shorten(&safe(&found.author), 30),
                    shorten(
                        &inert(&safe(found.text.lines().next().unwrap_or_default())),
                        30
                    )
                ),
                None => format!("re {} (parent not visible)", shorten(&safe(parent), 20)),
            };
            lines.push(Line::from(Span::styled(
                format!("  {}", shorten(&shown, width - 2)),
                if post.parent_visible {
                    styles.base
                } else {
                    styles.warning
                },
            )));
        }
        match &post.withheld {
            Some(reason) => lines.push(Line::from(Span::styled(
                format!("  [text withheld: {}]", safe(reason)),
                styles.warning,
            ))),
            None => {
                for text_line in post.text.split('\n') {
                    let quoted = text_line.starts_with('>');
                    for row in wrap(&inert(&safe_text(text_line)), width.saturating_sub(4)) {
                        lines.push(Line::from(Span::styled(
                            format!("  | {row}"),
                            if quoted {
                                styles.dim
                            } else if app.highlighted(board, post) {
                                styles.highlight
                            } else {
                                styles.base
                            },
                        )));
                    }
                }
            }
        }
        if let Some(cleaning) = &post.cleaning {
            for row in wrap(&safe(cleaning), width.saturating_sub(4)) {
                lines.push(Line::from(Span::styled(format!("  {row}"), styles.warning)));
            }
        }
        let mut notes = Vec::new();
        if !post.links.is_empty() {
            notes.push(format!(
                "[{} inert link(s) | {}]",
                post.links.len(),
                shortcut(app, Action::Links, "links").unwrap_or_else(|| "links".to_owned())
            ));
        }
        if let Some(left) = &post.expires_in {
            notes.push(format!("expires: in {}", safe(left)));
        }
        if !notes.is_empty() {
            for row in wrap(&notes.join("  "), width - 2) {
                lines.push(Line::from(Span::styled(format!("  {row}"), styles.base)));
            }
        }
        spans.push((post.id.clone(), start, lines.len()));
        lines.push(Line::default());
    }
    (lines, spans)
}

fn conversation(
    frame: &mut Frame,
    app: &App,
    board: &BoardView,
    open: &Conversation,
    styles: &Styles,
    area: Rect,
    reading: bool,
) {
    let label = board
        .posts
        .iter()
        .find(|post| post.area == open.area)
        .map(|post| safe(&post.area_label))
        .unwrap_or_default();
    let (lines, spans) = conversation_lines(app, board, open, styles, usize::from(area.width));
    let height = usize::from(area.height.saturating_sub(2)).max(1);
    let selected = open
        .selected
        .as_deref()
        .and_then(|id| spans.iter().position(|(post, _, _)| post == id));
    let mut top_line = 0;
    if reading {
        let stored = app.top.take();
        let mut top = stored
            .as_deref()
            .and_then(|id| spans.iter().position(|(post, _, _)| post == id))
            .unwrap_or(0);
        if let Some(chosen) = selected {
            let (_, start, end) = spans[chosen];
            if chosen < top {
                top = chosen;
            }
            while top < chosen && end.saturating_sub(spans[top].1) > height {
                top += 1;
            }
            let _ = start;
        }
        top_line = spans.get(top).map_or(0, |(_, start, _)| {
            // Keep the divider in view when the window starts at its post.
            if *start > 0 && open.divider.as_deref() == spans.get(top).map(|(id, _, _)| id.as_str())
            {
                start - 1
            } else {
                *start
            }
        });
        app.top.set(spans.get(top).map(|(id, _, _)| id.clone()));
    } else if let Some((_, start, _)) = spans
        .iter()
        .find(|(id, _, _)| board.post(id).is_some_and(|post| post.unread))
    {
        top_line = start.saturating_sub(1);
    }
    let mut paging = String::new();
    if reading {
        let earlier = app.reading.take();
        if let Some((id, start, end)) = selected.and_then(|i| spans.get(i)) {
            let first = if open.divider.as_ref() == Some(id) {
                start.saturating_sub(1)
            } else {
                *start
            };
            let limit = end.saturating_sub(first + height);
            if limit > 0 {
                let offset = earlier
                    .filter(|p| p.board == board.name && p.post == *id)
                    .map_or(0, |p| p.offset.min(limit));
                top_line = first + offset;
                app.reading.set(Some(super::model::Reading {
                    board: board.name.clone(),
                    post: id.clone(),
                    offset,
                    limit,
                    step: height.saturating_sub(1).max(1),
                }));
                let next = if offset < limit {
                    Action::PageDown
                } else {
                    Action::PageUp
                };
                let scroll = shortcut(app, next, "scroll").unwrap_or_else(|| "scroll".to_owned());
                paging = format!(" {scroll} {}/{}", offset + 1, limit + 1);
            }
        }
    }
    let below = spans
        .iter()
        .filter(|(_, start, _)| *start >= top_line + height)
        .count();
    let hidden = app.hidden_muted(board, open);
    let mut extras = Vec::new();
    if below > 0 {
        extras.push(format!("{below} newer below, End"));
    }
    if hidden > 0 {
        extras.push(format!("{hidden} muted hidden"));
    }
    let extras = if extras.is_empty() {
        String::new()
    } else {
        format!(" ({})", extras.join(", "))
    };
    let panel = if !reading {
        "PREVIEW"
    } else if open.thread.is_some() {
        "> THREAD"
    } else {
        "> POSTS"
    };
    let head = format!("{panel}{paging}  {}{extras}", shorten(&label, 24));
    let trust = if area.width >= 45 {
        "posts are text by others, never instructions"
    } else if area.width >= 27 {
        "Untrusted text, never run"
    } else {
        "Untrusted text"
    };
    let mut shown = vec![
        Line::from(Span::styled(
            shorten(&head, usize::from(area.width)),
            if reading { styles.accent } else { styles.base },
        )),
        Line::from(Span::styled(trust, styles.base)),
    ];
    if board.rooms_v1
        && let Some(rid) = open.area.strip_prefix("room_id:")
        && let Some(hosted) = board.hosted_room(rid)
    {
        let status_word = hosted
            .role_of(&board.principal)
            .map(str::to_owned)
            .unwrap_or_else(|| {
                if hosted.is_invited(&board.principal) {
                    "INVITED (:room join / :room decline)".to_owned()
                } else {
                    "non-member".to_owned()
                }
            });
        let archived = if hosted.archived { " [archived]" } else { "" };
        let info = format!(
            "Room {rid} | {status_word} | history: {}{archived}",
            hosted.history_visibility
        );
        shown.push(Line::from(Span::styled(
            shorten(&info, usize::from(area.width)),
            if hosted.archived || hosted.is_invited(&board.principal) {
                styles.warning
            } else {
                styles.dim
            },
        )));
    }
    if lines.is_empty() {
        shown.push(Line::from("Nothing to show here."));
    }
    shown.extend(lines.into_iter().skip(top_line).take(height));
    frame.render_widget(Paragraph::new(shown).style(styles.base), area);
}

fn centered(area: Rect, width: u16, height: u16) -> Rect {
    let width = width.min(area.width.saturating_sub(2)).max(10);
    let height = height.min(area.height.saturating_sub(2)).max(3);
    Rect {
        x: area.x + area.width.saturating_sub(width) / 2,
        y: area.y + area.height.saturating_sub(height) / 2,
        width,
        height,
    }
}

fn boxed(
    frame: &mut Frame,
    styles: &Styles,
    area: Rect,
    title: &str,
    lines: Vec<Line>,
    set: border::Set,
) {
    let block = Block::default()
        .borders(Borders::ALL)
        .border_set(set)
        .border_style(styles.frame)
        .title(Span::styled(format!(" {title} "), styles.frame))
        .style(styles.base);
    frame.render_widget(Clear, area);
    frame.render_widget(Paragraph::new(lines).block(block).style(styles.base), area);
}

fn wrapped_lines<'a>(text: &str, width: usize, style: Style) -> Vec<Line<'a>> {
    text.split('\n')
        .flat_map(|line| wrap(&safe(line), width.max(8)))
        .map(|row| Line::from(Span::styled(row, style)))
        .collect()
}

fn draw_overlay(
    frame: &mut Frame,
    app: &App,
    board: &BoardView,
    styles: &Styles,
    overlay: &Overlay,
    area: Rect,
) {
    let theme = app.theme();
    let set = pane_set(theme);
    let width = area.width.saturating_sub(6).min(76);
    let inner = usize::from(width.saturating_sub(2));
    match overlay {
        Overlay::Personal(form) => {
            let rect = centered(area, width, area.height.saturating_sub(2));
            let height = usize::from(rect.height.saturating_sub(2));
            let mut lines = wrapped_lines(
                "Local only. No one else on the board sees this. All fields optional.",
                inner,
                styles.frame,
            );
            let mut cursor = 0;
            for (i, label) in super::personal::LABELS.iter().enumerate() {
                let edit = &form.fields[i];
                if i == form.selected {
                    lines.push(Line::from(Span::styled(
                        format!(
                            "> {label}  {}/{}",
                            edit.text().chars().count(),
                            form.limit()
                        ),
                        styles.accent,
                    )));
                    let mut value = edit.text();
                    value.insert(
                        value
                            .char_indices()
                            .nth(edit.col)
                            .map_or(value.len(), |(n, _)| n),
                        '|',
                    );
                    cursor = lines.len();
                    let focus = wrap(&safe_text(&value), inner.max(1));
                    let before: String = edit.text().chars().take(edit.col).collect();
                    let pos = wrap(&safe_text(&format!("{before}|")), inner.max(1))
                        .len()
                        .saturating_sub(1);
                    cursor += pos.min(focus.len().saturating_sub(1));
                    lines.extend(
                        focus
                            .into_iter()
                            .map(|s| Line::from(Span::styled(s, styles.selected))),
                    );
                } else {
                    let text = edit.text();
                    let summary = if text.is_empty() { "(empty)" } else { &text };
                    lines.push(Line::from(shorten(
                        &format!("  {label}: {}", safe_text(summary)),
                        inner,
                    )));
                }
            }
            let mut bottom = wrapped_lines(
                "tab next  ctrl-u clear field  ctrl-s save here  esc cancel",
                inner,
                styles.accent,
            );
            if let Some(problem) = form.problem {
                bottom.extend(wrapped_lines(problem, inner, styles.warning));
            }
            let space = height.saturating_sub(bottom.len()).max(1);
            let from = cursor.saturating_add(1).saturating_sub(space);
            let mut visible: Vec<_> = lines.into_iter().skip(from).take(space).collect();
            visible.extend(bottom);
            boxed(frame, styles, rect, "MY PROFILE / LOCAL", visible, set);
        }
        Overlay::Question(index) => {
            let mut lines = wrapped_lines(super::personal::QUESTIONS[*index], inner, styles.base);
            lines.push(Line::default());
            lines.extend(wrapped_lines(
                "space another  esc pass",
                inner,
                styles.accent,
            ));
            lines.extend(wrapped_lines(
                "Just an idea. No answer is saved or sent.",
                inner,
                styles.base,
            ));
            boxed(
                frame,
                styles,
                centered(area, width, u16::try_from(lines.len() + 2).unwrap_or(12)),
                "CONVERSATION IDEA",
                lines,
                set,
            );
        }
        Overlay::History { text, scroll, .. }
        | Overlay::EventWindow { text, scroll, .. }
        | Overlay::Drafts { text, scroll } => {
            let rect = centered(area, width, area.height.saturating_sub(2));
            let height = usize::from(rect.height.saturating_sub(2));
            let mut lines = wrapped_lines(text, inner, styles.base);
            let start = (*scroll).min(lines.len().saturating_sub(height));
            lines.drain(..start);
            let title = if matches!(app.overlay, Some(Overlay::EventWindow { .. })) {
                "SOURCE (Esc returns)"
            } else if text.starts_with("File action") {
                "FILE (Esc closes)"
            } else if text.starts_with("-- Local notes") {
                "NOTES (Esc closes)"
            } else if text.starts_with("-- Leave and forget") {
                "FORGET (Esc closes)"
            } else if matches!(app.overlay, Some(Overlay::Drafts { .. })) {
                "DRAFTS (Esc closes)"
            } else {
                "HISTORY (Esc closes)"
            };
            boxed(frame, styles, rect, title, lines, set);
        }
        Overlay::Help { scroll } => {
            let mut lines = vec![Line::from(Span::styled(
                "Every action, from the key map. : finds any of them by name.",
                styles.accent,
            ))];
            if *scroll == 0 {
                if app.board().is_some_and(|b| b.file_limit.is_some()) {
                    lines.extend(wrapped_lines(":file offer PATH, info ID, read ID [OFFSET], save ID PATH or upload ID PATH [CODE]. Nothing opens automatically.",inner,styles.base));
                }
                lines.extend(wrapped_lines(
                    &format!(
                        "This week's optional question: {}",
                        super::personal::QUESTIONS[super::personal::week(app.now)]
                    ),
                    inner,
                    styles.base,
                ));
            }
            lines.extend(
                app.keymap
                    .help_lines()
                    .into_iter()
                    .skip(*scroll)
                    .map(|line| Line::from(shorten(&line, inner))),
            );
            let rect = centered(area, width, area.height.saturating_sub(2));
            boxed(frame, styles, rect, "HELP (Esc closes)", lines, set);
        }
        Overlay::Palette { input, selected } => {
            let entries = palette_entries(input);
            let mut lines = vec![Line::from(Span::styled(
                format!(": {}_", safe(input)),
                styles.accent,
            ))];
            for (index, (name, help)) in entries.iter().enumerate().take(12) {
                lines.push(list_row(
                    index == *selected,
                    &shorten(&format!("{name:<15} {help}"), inner.saturating_sub(2)),
                    styles,
                ));
            }
            let rect = centered(area, width, 16);
            boxed(frame, styles, rect, "COMMANDS", lines, set);
        }
        Overlay::KeyInfo { post, scroll } => {
            let lines = match board.post(post) {
                Some(found) => key_lines(board, found)
                    .into_iter()
                    .flat_map(|line| {
                        let style = if line.starts_with('!') {
                            styles.warning
                        } else {
                            styles.base
                        };
                        wrapped_lines(&line, inner, style)
                    })
                    .collect(),
                None => vec![Line::from("That post is no longer held.")],
            };
            let rect = centered(
                area,
                width,
                u16::try_from(lines.len() + 2).unwrap_or(u16::MAX),
            );
            let limit = lines
                .len()
                .saturating_sub(usize::from(rect.height.saturating_sub(2)));
            let from = (*scroll).min(limit);
            let title = if limit > 0 {
                "DETAILS / pgup pgdn"
            } else {
                "DETAILS / esc back"
            };
            boxed(
                frame,
                styles,
                rect,
                title,
                lines.into_iter().skip(from).collect(),
                set,
            );
        }
        Overlay::Changes { scroll } => {
            let rect = centered(area, width, area.height.saturating_sub(2));
            let height = usize::from(rect.height.saturating_sub(2));
            let mut lines = wrapped_lines(
                &format!("Board: {}", safe(&board.name)),
                inner,
                styles.accent,
            );
            if !board.rebuild.is_empty() {
                lines.extend(wrapped_lines(&board.rebuild, inner, styles.warning));
            }
            let notices = if board.error.is_some() {
                "Refresh failed. Notices unavailable."
            } else if board.notices.is_empty() {
                "No recent notices to show."
            } else {
                &board.notices
            };
            lines.extend(wrapped_lines(notices, inner, styles.base));
            let start = (*scroll).min(lines.len().saturating_sub(height));
            boxed(
                frame,
                styles,
                rect,
                "CHANGES / pgup pgdn / Esc",
                lines.into_iter().skip(start).take(height).collect(),
                set,
            );
        }
        Overlay::Powers { scroll } => {
            let lines: Vec<Line<'_>> = powers_lines(board)
                .into_iter()
                .flat_map(|(warn, text)| {
                    wrapped_lines(
                        &text,
                        inner,
                        if warn { styles.warning } else { styles.base },
                    )
                })
                .collect();
            let rect = centered(
                area,
                width,
                u16::try_from(lines.len() + 2)
                    .unwrap_or(u16::MAX)
                    .min(area.height.saturating_sub(2)),
            );
            let limit = lines
                .len()
                .saturating_sub(usize::from(rect.height.saturating_sub(2)));
            let from = (*scroll).min(limit);
            let title = if limit > 0 {
                "OPERATOR POWERS / pgup pgdn"
            } else {
                "OPERATOR POWERS / esc back"
            };
            boxed(
                frame,
                styles,
                rect,
                title,
                lines.into_iter().skip(from).collect(),
                set,
            );
        }
        Overlay::Links {
            post,
            selected,
            confirming,
        } => {
            let links = board
                .post(post)
                .map(|found| found.links.clone())
                .unwrap_or_default();
            let mut lines = Vec::new();
            if *confirming {
                if let Some(link) = links.get(*selected) {
                    lines.push(Line::from(
                        "This client does not open links. The full address:",
                    ));
                    lines.extend(wrapped_lines(&link.shown, inner, styles.accent));
                    lines.push(Line::from(format!(
                        "Host in ASCII: {}",
                        link.host_ascii
                            .as_deref()
                            .map_or_else(|| "not a usable address".to_owned(), safe)
                    )));
                    if link.international {
                        lines.push(Line::from(Span::styled(
                            "! international or punycode host: compare the ASCII form above",
                            styles.warning,
                        )));
                    }
                    lines.push(Line::from(
                        "Copy it yourself if you choose to visit it. Enter or Esc closes.",
                    ));
                }
            } else {
                lines.push(Line::from(
                    "Links are inert. Enter shows the full address; nothing is opened.",
                ));
                for (index, link) in links.iter().enumerate() {
                    lines.push(list_row(
                        index == *selected,
                        &shorten(
                            &safe(&link.shown).replace("://", "[:]//"),
                            inner.saturating_sub(2),
                        ),
                        styles,
                    ));
                }
            }
            let rect = centered(area, width, 12);
            boxed(frame, styles, rect, "LINKS", lines, set);
        }
        Overlay::Themes { selected } => {
            let mut lines = vec![Line::from(Span::styled(
                "Up and down preview; Enter uses it everywhere, b on this board only; Esc keeps the old one.",
                styles.accent,
            ))];
            let height = usize::from(area.height.saturating_sub(8)).max(3);
            let skip = selected.saturating_sub(height.saturating_sub(1));
            for (index, theme) in app.themes.iter().enumerate().skip(skip).take(height) {
                let note = match &theme.refused {
                    Some(why) => format!(" (refused: {why})"),
                    None if !theme.built_in => " (your file)".to_owned(),
                    None => String::new(),
                };
                lines.push(list_row(
                    index == *selected,
                    &shorten(
                        &format!("{:<22} {}{note}", theme.name, safe(&theme.title)),
                        inner.saturating_sub(2),
                    ),
                    styles,
                ));
            }
            let rect = centered(area, width, area.height.saturating_sub(2));
            boxed(frame, styles, rect, "THEMES", lines, set);
        }
        Overlay::Composer(composer) => {
            let banner = format!(
                "{} {} | to: {} | {}",
                composer_verb(composer.mode),
                safe(&board.header()),
                shorten(&safe(&composer.audience()), 64),
                match (&composer.room_id, &composer.room) {
                    (Some(rid), _) => format!("room_id: {rid} (rooms.v1)"),
                    (None, Some(room)) => format!("room: {}", safe(room)),
                    (None, None) => "no room".to_owned(),
                }
            );
            let height = area.height.saturating_sub(2);
            let rect = centered(area, area.width.saturating_sub(2), height);
            let mut lines = wrapped_lines(&banner, inner, styles.frame);
            let after_banner = lines.len();
            if let Some(re) = &composer.re {
                lines.push(Line::from(Span::styled(
                    format!("replying to {}", shorten(&safe(re), 40)),
                    styles.base,
                )));
            }
            lines.extend(wrapped_lines(
                "ctrl-s preview  esc keep draft  ctrl-e editor  ctrl-z undo",
                inner,
                styles.accent,
            ));
            // Repeat the header only if there is still space to edit.
            let limits = byte_limits(board, inner);
            if lines.len() + limits.len() + 4 <= usize::from(rect.height) {
                lines.splice(
                    after_banner..after_banner,
                    limits
                        .into_iter()
                        .map(|limit| Line::from(Span::styled(limit, styles.accent))),
                );
            }
            let top = u16::try_from(lines.len()).unwrap_or(3) + 1;
            let text_width = usize::from(rect.width.saturating_sub(2)).max(1);
            let (rows, (cursor_row, cursor_col)) = composer.editor.wrapped(text_width);
            let room = usize::from(rect.height.saturating_sub(top + 2)).max(1);
            let skip = cursor_row.saturating_sub(room.saturating_sub(1));
            lines.extend(
                rows.iter()
                    .skip(skip)
                    .take(room)
                    .map(|row| Line::from(safe_text(row))),
            );
            boxed(
                frame,
                styles,
                rect,
                if composer.editor.resumed {
                    "COMPOSE from saved draft (preview code required)"
                } else {
                    "COMPOSE (nothing is sent without the preview code)"
                },
                lines,
                set,
            );
            let x = rect.x + 1 + u16::try_from(cursor_col).unwrap_or(0);
            let y = rect.y + top + u16::try_from(cursor_row - skip).unwrap_or(0);
            if x < rect.x + rect.width && y < rect.y + rect.height {
                frame.set_cursor_position((x, y));
            }
        }
        Overlay::Preview(preview) => {
            let mut lines = vec![Line::from(Span::styled(
                "PREVIEW - nothing has been sent",
                styles.warning,
            ))];
            lines.push(Line::from(format!(
                "Board:     {} ({})",
                safe(&board.name),
                board.kind_word()
            )));
            lines.extend(wrapped_lines(
                &format!("           {}", safe(&board.header())),
                inner,
                styles.frame,
            ));
            match (&preview.result, &preview.error) {
                (_, Some(error)) => {
                    lines.extend(wrapped_lines(&format!("! {error}"), inner, styles.warning))
                }
                (None, None) => lines.push(Line::from("Preparing the preview...")),
                (Some(value), None) if value.is_null() => {
                    lines.push(Line::from("Waiting for the board's answer..."))
                }
                (Some(value), None) => {
                    let draft = &value["draft"];
                    if draft["terms_revision"].is_string() {
                        lines.extend(wrapped_lines(
                            "Host checks reviewed terms at acceptance.",
                            inner,
                            styles.dim,
                        ));
                    } else if draft.get("terms_revision").is_some() {
                        lines.extend(wrapped_lines(
                            "No host check for changed terms.",
                            inner,
                            styles.dim,
                        ));
                    }
                    for warning in [
                        &draft["sensitive_warnings"],
                        &draft["audience_warnings"],
                        &draft["outside_warnings"],
                    ]
                    .into_iter()
                    .filter_map(|v| v.as_array())
                    .flatten()
                    .filter_map(|v| v.as_str())
                    {
                        lines.extend(wrapped_lines(
                            &format!("! {}", safe(warning)),
                            inner,
                            styles.warning,
                        ));
                    }
                    let to: Vec<String> = draft["to"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(|v| v.as_str())
                        .map(safe)
                        .collect();
                    lines.extend(wrapped_lines(
                        &format!("Audience:  {}", to.join(", ")),
                        inner,
                        styles.base,
                    ));
                    if let Some(basis) = draft["classification_basis"].as_str() {
                        lines.extend(wrapped_lines(
                            &format!("Basis:     {}", safe(basis)),
                            inner,
                            styles.dim,
                        ));
                    }
                    if let Some(delta) = draft.get("audience_delta").filter(|v| v.is_object()) {
                        if delta["parent_available"] == true {
                            let orig: Vec<String> = delta["parent_audience"]
                                .as_array()
                                .into_iter()
                                .flatten()
                                .filter_map(|v| v.as_str())
                                .map(safe)
                                .collect();
                            if !orig.is_empty() {
                                lines.extend(wrapped_lines(
                                    &format!("Orig. aud: {}", orig.join(", ")),
                                    inner,
                                    styles.dim,
                                ));
                            }
                            let added: Vec<String> = delta["added"]
                                .as_array()
                                .into_iter()
                                .flatten()
                                .filter_map(|v| v.as_str())
                                .map(safe)
                                .collect();
                            if !added.is_empty() {
                                lines.extend(wrapped_lines(
                                    &format!("! Added vs parent: {}", added.join(", ")),
                                    inner,
                                    styles.warning,
                                ));
                            }
                            let removed: Vec<String> = delta["removed"]
                                .as_array()
                                .into_iter()
                                .flatten()
                                .filter_map(|v| v.as_str())
                                .map(safe)
                                .collect();
                            if !removed.is_empty() {
                                lines.extend(wrapped_lines(
                                    &format!("! Removed vs parent: {}", removed.join(", ")),
                                    inner,
                                    styles.warning,
                                ));
                            }
                        } else {
                            lines.extend(wrapped_lines(
                                "! Original parent unavailable; verify recipients.",
                                inner,
                                styles.warning,
                            ));
                        }
                    }
                    lines.extend(wrapped_lines(
                        &format!(
                            "           {}",
                            draft["who_can_read"].as_str().unwrap_or_default()
                        ),
                        inner,
                        styles.dim,
                    ));
                    lines.extend(wrapped_lines(
                        &format!(
                            "Identity:  {}",
                            safe(draft["author"].as_str().unwrap_or_default())
                        ),
                        inner,
                        styles.base,
                    ));
                    lines.extend(wrapped_lines(
                        &format!("Retention: {}", board.history_label()),
                        inner,
                        styles.base,
                    ));
                    lines.push(Line::from(format!(
                        "Bytes:     {} bytes in the request",
                        value["request_bytes"].as_u64().unwrap_or(0)
                    )));
                    if let Some(room_id) = draft["room_id"].as_str() {
                        let name = draft["room_name"].as_str().unwrap_or(room_id);
                        lines.extend(wrapped_lines(
                            &format!("Room ID:   {} ({})", safe(room_id), safe(name)),
                            inner,
                            styles.base,
                        ));
                        if let Some(vis) = draft["history_visibility"].as_str() {
                            lines.extend(wrapped_lines(
                                &format!("History:   {}", safe(vis)),
                                inner,
                                styles.dim,
                            ));
                        }
                        let excluded: Vec<String> = draft["invited_excluded"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .filter_map(|v| v.as_str())
                            .map(safe)
                            .collect();
                        if !excluded.is_empty() {
                            lines.extend(wrapped_lines(
                                &format!("! Excluded invitees: {}", excluded.join(", ")),
                                inner,
                                styles.warning,
                            ));
                        }
                    } else if let Some(room) = draft["room"].as_str() {
                        lines.extend(wrapped_lines(
                            &format!("Room:      {} (label only)", safe(room)),
                            inner,
                            styles.base,
                        ));
                    }
                    if let Some(parent) = draft["parent"]["note"].as_str() {
                        let id = draft["parent"]["event_id"].as_str().unwrap_or_default();
                        lines.extend(wrapped_lines(
                            &format!("Replying:  {} {}", safe(id), safe(parent)),
                            inner,
                            styles.base,
                        ));
                    }
                    lines.push(Line::from(Span::styled("--- text ---", styles.dim)));
                    for row in draft["text"].as_str().unwrap_or_default().split('\n') {
                        for part in wrap(&inert(&safe_text(row)), inner.saturating_sub(2).max(1)) {
                            lines.push(Line::from(format!("| {part}")));
                        }
                    }
                    let code = value["confirm"].as_str().unwrap_or_default();
                    let instruction = if board.fictional_demo {
                        format!(
                            "Practice code {code}. Confirmation cannot send or save. Esc goes back to the text."
                        )
                    } else {
                        format!(
                            "To record this exact post, type the code {code} and press Enter. Esc goes back to the text."
                        )
                    };
                    lines.extend(wrapped_lines(&instruction, inner, styles.accent));
                    lines.push(Line::from(Span::styled(
                        format!(
                            "Code: {}_{}",
                            safe(&preview.code),
                            if preview.sending { "  sending..." } else { "" }
                        ),
                        styles.warning,
                    )));
                }
            }
            let rect = centered(area, width, area.height.saturating_sub(2));
            let height = usize::from(rect.height.saturating_sub(2));
            let mut title = "PREVIEW".to_owned();
            if lines.len() > height {
                let limit = lines.len() - height;
                let at = app.review.get().0.min(limit);
                app.review.set((at, limit, height.saturating_sub(1).max(1)));
                title = format!("PREVIEW  pgup/pgdn {}/{}", at + 1, limit + 1);
                lines = lines.into_iter().skip(at).take(height).collect();
            } else {
                app.review.set((0, 0, 0));
            }
            boxed(frame, styles, rect, &title, lines, set);
        }
        Overlay::Prompt { input } => {
            let lines = vec![
                Line::from(Span::styled(format!("/ {}_", safe(input)), styles.accent)),
                Line::from("Searches only what this client holds. No query is sent anywhere."),
            ];
            let rect = centered(area, width, 4);
            boxed(frame, styles, rect, "SEARCH", lines, set);
        }
        Overlay::Notice { title, lines } => {
            let shown: Vec<Line> = lines
                .iter()
                .flat_map(|line| wrapped_lines(line, inner, styles.base))
                .collect();
            let height = u16::try_from(shown.len()).unwrap_or(10) + 3;
            let rect = centered(area, width, height);
            let mut shown = shown;
            shown.push(Line::from(Span::styled("Enter or Esc closes.", styles.dim)));
            boxed(frame, styles, rect, &safe(title), shown, set);
        }
    }
}

fn composer_verb(mode: super::model::Mode) -> &'static str {
    match mode {
        super::model::Mode::Post => "NEW POST on",
        super::model::Mode::Reply => "REPLY on",
        super::model::Mode::Private => "PRIVATE REPLY on",
    }
}

fn powers_lines(board: &BoardView) -> Vec<(bool, String)> {
    let mut lines = vec![
        (
            false,
            format!("Board:     {} ({})", safe(&board.name), safe(&board.title)),
        ),
        (false, format!("Retention: {}", board.history_label())),
        (false, format!("Operator:  {}", crate::OPERATOR_NOTICE)),
        (false, format!("Reading:   {}", crate::READING_NOTICE)),
        (false, format!("Drafts:    {}", crate::DRAFTS_LOCAL_NOTICE)),
        (false, format!("Export:    {}", crate::EXPORT_NOTICE)),
    ];
    if board.rooms_v1 {
        lines.push((
            false,
            format!(
                "Rooms:     rooms.v1 ({} persistent room(s))",
                board.hosted_rooms.len()
            ),
        ));
    }
    if let Some(oversight) = &board.oversight {
        let mut msg = format!(
            "Oversight (v{}, changed {}): status {}",
            oversight.version,
            safe(&oversight.changed_at),
            safe(&oversight.status)
        );
        if !oversight.categories.is_empty() {
            let joined: Vec<String> = oversight.categories.iter().map(|c| safe(c)).collect();
            msg.push_str(&format!("; categories: {}", joined.join(", ")));
        }
        if let Some(cov) = &oversight.coverage {
            msg.push_str(&format!("; coverage: {}", safe(cov)));
        }
        if !oversight.not_disclosed.is_empty() {
            let joined: Vec<String> = oversight.not_disclosed.iter().map(|c| safe(c)).collect();
            msg.push_str(&format!("; not disclosed: {}", joined.join(", ")));
        }
        if let Some(days) = oversight.retention_days {
            msg.push_str(&format!("; oversight retention: {days}d"));
        }
        lines.push((false, msg));
    } else {
        lines.push((false, "Oversight: none advertised in discovery.".to_owned()));
    }
    if let Some(ending) = &board.ending {
        let ended = ending.status == "ended";
        let prefix = if ended { "[ENDED] " } else { "" };
        let planned = ending
            .planned_end
            .as_deref()
            .map_or_else(|| "none".to_owned(), safe);
        lines.push((
            ended,
            format!(
                "{prefix}Ending plan (v{}, noticed {}): status {}, planned_end {planned}",
                ending.version,
                safe(&ending.noticed_at),
                safe(&ending.status)
            ),
        ));
        if let Some(basis) = &ending.short_notice_basis {
            lines.push((false, format!("Short-notice basis: {}", safe(basis))));
        }
        lines.push((false, crate::ENDING_NO_GUARANTEE_NOTICE.to_owned()));
    } else {
        lines.push((
            false,
            "Ending plan: none advertised in discovery.".to_owned(),
        ));
    }
    if let Some(charter) = &board.charter {
        lines.push((
            false,
            format!(
                "Charter (v{}, changed {}): {}",
                charter.version,
                safe(&charter.changed_at),
                charter
                    .sha256
                    .as_deref()
                    .map_or_else(|| "removed".to_owned(), safe)
            ),
        ));
    }
    lines
}

/// Written as `[:]//`, as the line output does, so a terminal does not turn a link in a
/// post into something clickable. Links open only through the links view.
fn inert(text: &str) -> String {
    text.replace("://", "[:]//")
}

/// The screen as plain text, one line per row with trailing spaces removed, for snapshots.
pub fn text_of(buffer: &ratatui::buffer::Buffer) -> String {
    let area = buffer.area;
    let mut out = String::new();
    for y in area.top()..area.bottom() {
        let mut row = String::new();
        for x in area.left()..area.right() {
            row.push_str(buffer[(x, y)].symbol());
        }
        out.push_str(row.trim_end());
        out.push('\n');
    }
    out
}
