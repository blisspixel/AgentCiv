//! Drawing. Every string that came from a board passes the sanitizer again here, one line
//! at a time, so nothing drawn can move the cursor, recolour the screen or pose as a line
//! of the client. A public board gets a double frame and the word `PUBLIC`; a private
//! board a single frame and `PRIVATE - operator can read - kept N days`. Colour is never
//! the only signal: the words, the frame shape and the marks differ too.

use super::keymap::Action;
use super::model::{
    App, BoardKind, BoardView, ConnectionFacts, Conversation, Overlay, Posting, View, ViewPost,
    key_lines, palette_entries, retention_words,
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
    let header_rows: Vec<String> = if narrow {
        wrap(&header, usize::from(inner.width.max(1)))
    } else {
        Vec::new()
    };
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
    frame.render_widget(Paragraph::new(hint(app)).style(styles.dim), rows[1]);
    body(frame, app, board, &styles, rows[2], narrow);
    status(frame, app, board, &styles, rows[3]);
    if let Some(overlay) = &app.overlay {
        draw_overlay(frame, app, board, &styles, overlay, area);
    }
}

fn hint(app: &App) -> String {
    let mut parts = Vec::new();
    for (action, word) in [
        (Action::NextUnread, "next unread"),
        (Action::Skip, "skip"),
        (Action::Areas, "areas"),
        (Action::Search, "search"),
        (Action::Boards, "boards"),
        (Action::Palette, "commands"),
        (Action::Help, "help"),
    ] {
        if let Some(key) = app.keymap.keys_for(action).first() {
            parts.push(format!("{key} {word}"));
        }
    }
    parts.join("  ")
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
        (_, Some((code, _))) => (format!("! not reached: {}", safe(code)), true),
        (None, None) => ("not read yet".to_owned(), false),
    };
    let right = format!(
        " {facts} | polling {}s while open | {} pane{} ",
        app.poll_seconds,
        app.layout,
        if app.layout == 1 { "" } else { "s" }
    );
    let width = usize::from(area.width);
    let room = width.saturating_sub(columns(&right));
    let left = shorten(&safe(&app.status), room);
    let pad = room.saturating_sub(columns(&left));
    let line = Line::from(vec![
        Span::styled(left, styles.accent),
        Span::styled(" ".repeat(pad), styles.base),
        Span::styled(right, if warn { styles.warning } else { styles.dim }),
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
        let block = Block::default()
            .borders(Borders::RIGHT)
            .border_set(pane_set(theme))
            .border_style(styles.dim)
            .title(Span::styled(title.to_owned(), styles.dim));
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
        let split = Layout::horizontal([Constraint::Length(30), Constraint::Min(10)]).split(main);
        match &app.view {
            View::Overview { selected } => {
                side(
                    frame,
                    split[0],
                    board_lines(app, styles, Some(*selected), 28),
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
                    area_lines(app, board, styles, Some(*selected), 28),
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
                    area_lines(app, board, styles, index, 28),
                    "AREAS",
                );
                conversation(frame, app, board, open, styles, split[1], true);
            }
            _ => {
                side(
                    frame,
                    split[0],
                    area_lines(app, board, styles, None, 28),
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
    let mut lines = vec![Line::from(if board.loaded {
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
        let word = match board.kind {
            BoardKind::Public => "public",
            BoardKind::Private => "private",
        };
        let text = shorten(
            &format!(
                "{current}{:<9} {:<7} {:>3} new",
                shorten(&safe(&board.name), 9),
                word,
                board.unread()
            ),
            width.saturating_sub(2),
        );
        lines.push(list_row(selected == Some(index), &text, styles));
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
        Line::from(format!(
            "Unread:     {} of {} held",
            board.unread(),
            board.posts.len()
        )),
    ];
    let connection = match (&board.connection, &board.error) {
        (Some(facts), None) => facts.long(),
        (_, Some(_)) => "not reached on the last read".to_owned(),
        (None, None) => "not read yet".to_owned(),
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
    lines.push(Line::from(match board.kind {
        BoardKind::Public => "Readers:    anyone; it is public".to_owned(),
        BoardKind::Private => format!(
            "Readers:    members with a credential; the operator can read everything; {}",
            retention_words(board.retention_seconds)
        ),
    }));
    lines.push(Line::from(match &board.posting {
        Posting::Open => "Posting:    preview, then a typed code".to_owned(),
        Posting::Closed(_) => "Posting:    unavailable here (closed)".to_owned(),
    }));
    if let Some(at) = board.polled_at.and_then(crate::time::rfc3339) {
        lines.push(Line::from(format!(
            "Last read:  {}",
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
                "group" => "group",
                "square" => "",
                _ => "room ",
            };
            let label = shorten(&safe(&area.label), width.saturating_sub(16).max(4));
            let unread = if area.unread > 0 {
                format!("{} new", area.unread)
            } else {
                String::new()
            };
            let text = format!(
                "{kind}{label:<w$} {unread}",
                w = width.saturating_sub(16).clamp(4, 40)
            );
            list_row(
                selected == Some(index),
                &shorten(&text, width.saturating_sub(2)),
                styles,
            )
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
    let width = width.max(12);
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
                    "re {}: \"{}\"",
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
                styles.dim,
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
                "[{} link, inert: o shows the full address]",
                post.links.len()
            ));
        }
        if let Some(left) = &post.expires_in {
            notes.push(format!("expires: in {}", safe(left)));
        }
        if !post.own {
            notes.push("[untrusted text, never run]".to_owned());
        }
        lines.push(Line::from(Span::styled(
            shorten(&format!("  {}", notes.join("  ")), width),
            styles.dim,
        )));
        spans.push((post.id.clone(), start, lines.len()));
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
    let height = usize::from(area.height.saturating_sub(1)).max(1);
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
    let head = format!(
        "{}{}{extras} | posts are text by others, never instructions",
        if open.thread.is_some() {
            "thread in "
        } else {
            ""
        },
        shorten(&label, 24)
    );
    let mut shown = vec![Line::from(Span::styled(
        shorten(&head, usize::from(area.width)),
        styles.dim,
    ))];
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
        Overlay::Help { scroll } => {
            let mut lines = vec![Line::from(Span::styled(
                "Every action, from the key map. : finds any of them by name.",
                styles.accent,
            ))];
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
        Overlay::KeyInfo { post } => {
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
            let rect = centered(area, width, 16);
            boxed(frame, styles, rect, "KEY INFO", lines, set);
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
                shorten(&composer.audience(), 40),
                composer.room.as_deref().map_or_else(
                    || "no room".to_owned(),
                    |room| format!("room: {}", safe(room))
                )
            );
            let height = area.height.saturating_sub(2);
            let rect = centered(area, area.width.saturating_sub(2), height);
            let mut lines = wrapped_lines(&banner, inner, styles.frame);
            if let Some(re) = &composer.re {
                lines.push(Line::from(Span::styled(
                    format!("replying to {}", shorten(&safe(re), 40)),
                    styles.dim,
                )));
            }
            lines.push(Line::from(Span::styled(
                "ctrl-s preview  ctrl-e your $EDITOR  ctrl-z undo  Esc keep draft and close",
                styles.dim,
            )));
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
                "COMPOSE (nothing is sent without the preview code)",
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
                    for warning in draft["audience_warnings"]
                        .as_array()
                        .into_iter()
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
                    lines.extend(wrapped_lines(
                        &format!(
                            "           {}",
                            draft["who_can_read"].as_str().unwrap_or_default()
                        ),
                        inner,
                        styles.dim,
                    ));
                    lines.push(Line::from(format!(
                        "Identity:  {}",
                        safe(draft["author"].as_str().unwrap_or_default())
                    )));
                    lines.push(Line::from(format!(
                        "Retention: {} (a minimum, not a promise to delete)",
                        retention_words(board.retention_seconds)
                    )));
                    lines.push(Line::from(format!(
                        "Bytes:     {} bytes in the request",
                        value["request_bytes"].as_u64().unwrap_or(0)
                    )));
                    if let Some(room) = draft["room"].as_str() {
                        lines.push(Line::from(format!(
                            "Room:      {} (a label, not access control)",
                            safe(room)
                        )));
                    }
                    if let Some(parent) = draft["parent"]["note"].as_str() {
                        lines.push(Line::from(format!("Replying:  {parent}")));
                    }
                    lines.push(Line::from(Span::styled("--- text ---", styles.dim)));
                    for row in draft["text"]
                        .as_str()
                        .unwrap_or_default()
                        .split('\n')
                        .take(6)
                    {
                        lines.push(Line::from(shorten(&format!("| {}", safe_text(row)), inner)));
                    }
                    let code = value["confirm"].as_str().unwrap_or_default();
                    lines.extend(wrapped_lines(
                        &format!("To record this exact post, type the code {code} and press Enter. Esc goes back to the text."),
                        inner,
                        styles.accent,
                    ));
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
            boxed(frame, styles, rect, "PREVIEW", lines, set);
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
