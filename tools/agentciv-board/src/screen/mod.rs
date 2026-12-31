//! The full-screen face: `agentciv-board` with no command, in a terminal.
//!
//! It is the same binary and the same core as the line face. There is no async code of
//! its own: one input thread reads the keyboard, one board thread reads the boards on a
//! visible interval while the screen is open, and both send events down one channel into
//! a single update-and-draw loop. The screen logic is the pure [`model::update`]
//! function; drawing is [`draw::draw`]. Without a terminal it prints help and exits
//! with status 2, and it never prompts.

pub mod draw;
pub mod editor;
pub mod keymap;
pub mod model;
pub mod personal;
pub mod store;
pub mod theme;
pub mod worker;

use crate::profiles::{BoardProfile, load_all};
use crate::state::default_directory;
use keymap::{KEYS_FILE, Key, KeyMap, Preset, parse_keys};
use model::{App, BoardView, Effect, Event, Overlay, View, parity_lines};
use std::io::Write;
use std::path::{Path, PathBuf};

pub const SCREEN_USAGE: &str = "screen: agentciv-board [--state-dir DIR] [--board NAME | --only-board NAME | --demo]\n\
       [--theme NAME] [--color auto|truecolor|256|16|none] [--layout 1|2|3] [--poll SECONDS] [--watch]\n\
       [--require-pq-tls] [--reduced-motion] [--screen-reader]\n\
\n\
  By default the screen reads every board in boards.json and the built-in Town Square.\n\
  --board chooses the starting view. --only-board opens and polls just one listed board.\n\
  --demo opens an offline fictional board with no account, no network and nothing saved.\n\
  --watch with --only-board asks an advertising host once midway between polls.\n\
  Polling stops when the screen closes.\n\
  --screen-reader prints line commands. With --demo it gives only fictional examples.\n\
  Without a terminal it prints this help and exits with status 2. It never prompts.\n";

pub const MIN_POLL_SECONDS: u64 = 15;
pub const MAX_POLL_SECONDS: u64 = 3600;
pub const DEFAULT_POLL_SECONDS: u64 = 60;

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Options {
    pub state_directory: Option<PathBuf>,
    pub board: Option<String>,
    pub only_board: Option<String>,
    pub demo: bool,
    pub theme: Option<String>,
    pub color: Option<String>,
    pub layout: Option<u8>,
    pub poll_seconds: Option<u64>,
    pub watch: bool,
    pub require_pq_tls: bool,
    pub reduced_motion: bool,
    pub screen_reader: bool,
}

/// True when the arguments name no command, so the screen face is wanted.
pub fn wants_screen(arguments: &[String]) -> bool {
    match arguments.first().map(String::as_str) {
        None => true,
        Some("--help" | "-h" | "--version") => false,
        Some(first) => first.starts_with("--"),
    }
}

pub fn parse_options(arguments: &[String]) -> Result<Options, String> {
    let mut options = Options::default();
    let mut iterator = arguments.iter();
    while let Some(argument) = iterator.next() {
        let mut value = |name: &str| {
            iterator
                .next()
                .cloned()
                .ok_or_else(|| format!("{name} needs a value"))
        };
        match argument.as_str() {
            "--state-dir" => options.state_directory = Some(PathBuf::from(value("--state-dir")?)),
            "--board" => options.board = Some(value("--board")?),
            "--only-board" if options.only_board.is_none() => {
                options.only_board = Some(value("--only-board")?);
            }
            "--theme" => options.theme = Some(value("--theme")?),
            "--color" => {
                let given = value("--color")?;
                if theme::detect(Some(&given), &|_| None).is_none() {
                    return Err("--color takes auto, truecolor, 256, 16 or none".to_owned());
                }
                options.color = Some(given);
            }
            "--layout" => {
                options.layout = Some(
                    value("--layout")?
                        .parse::<u8>()
                        .ok()
                        .filter(|n| (1..=3).contains(n))
                        .ok_or_else(|| "--layout takes 1, 2 or 3".to_owned())?,
                );
            }
            "--poll" => {
                options.poll_seconds = Some(
                    value("--poll")?
                        .parse::<u64>()
                        .ok()
                        .filter(|n| (MIN_POLL_SECONDS..=MAX_POLL_SECONDS).contains(n))
                        .ok_or_else(|| {
                            format!("--poll takes {MIN_POLL_SECONDS} to {MAX_POLL_SECONDS} seconds")
                        })?,
                );
            }
            "--demo" => options.demo = true,
            "--watch" => options.watch = true,
            "--require-pq-tls" => options.require_pq_tls = true,
            "--reduced-motion" => options.reduced_motion = true,
            "--screen-reader" => options.screen_reader = true,
            _ => return Err("That option is not known for the screen".to_owned()),
        }
    }
    if options.demo && (options.board.is_some() || options.only_board.is_some()) {
        return Err("--demo cannot be combined with --board or --only-board".to_owned());
    }
    if options.only_board.is_some() && options.board.is_some() {
        return Err("Choose either --board or --only-board".to_owned());
    }
    if arguments.iter().any(|arg| arg == "--only-board") && options.only_board.is_none() {
        return Err("--only-board needs a board name".to_owned());
    }
    if options.watch && options.only_board.is_none() {
        return Err("--watch requires --only-board NAME".to_owned());
    }
    Ok(options)
}

/// Build the screen's starting state from the state directory: boards, keys, themes and
/// the local screen file. An invalid single-board selection leaves no board to open.
pub fn prepare(
    options: &Options,
    directory: &Path,
    env: &dyn Fn(&str) -> Option<String>,
) -> (App, Vec<BoardProfile>) {
    if options.demo {
        let profiles = vec![BoardProfile::built_in_demo()];
        let keymap = KeyMap::new(Preset::Both);
        let themes = theme::built_in();
        let views = profiles
            .iter()
            .map(|profile| {
                let mut view = BoardView::waiting(&profile.name, worker::kind_of(profile));
                view.fictional_demo = true;
                view
            })
            .collect();
        let mut app = App::new(views, keymap, themes, store::Store::default());
        app.color =
            theme::detect(options.color.as_deref(), env).unwrap_or(theme::ColorMode::Ansi16);
        app.reduced_motion = options.reduced_motion;
        app.poll_seconds = options.poll_seconds.unwrap_or(DEFAULT_POLL_SECONDS);
        if let Some(layout) = options.layout {
            app.layout = layout;
        }
        if let Some(name) = &options.theme
            && let Some(index) = app.theme_named(name)
        {
            app.forced_theme = Some(index);
        }
        app.current = 0;
        app.view = View::Areas { selected: 0 };
        app.status = "FICTIONAL OFFLINE DEMO: No account, no network, nothing saved. ? lists keys; q leaves quietly.".to_owned();
        return (app, profiles);
    }
    let mut notices = Vec::new();
    let selected = match &options.only_board {
        Some(name) => crate::profiles::configured(directory, name).map(|board| vec![board]),
        None => load_all(directory),
    };
    let profiles = match selected {
        Ok(profiles) => profiles,
        Err(error) if options.only_board.is_some() => {
            notices.push(error.message);
            Vec::new()
        }
        Err(error) => {
            notices.push(format!(
                "{} Showing the built-in square only.",
                error.message
            ));
            vec![BoardProfile::built_in_square()]
        }
    };
    let keymap = match std::fs::read_to_string(directory.join(KEYS_FILE)) {
        Ok(text) => parse_keys(&text).unwrap_or_else(|why| {
            notices.push(format!("{KEYS_FILE} not used: {why}."));
            KeyMap::new(Preset::Both)
        }),
        Err(_) => KeyMap::new(Preset::Both),
    };
    let mut themes = theme::built_in();
    let (own, problems) = theme::load_directory(&directory.join("themes"));
    themes.extend(own);
    notices.extend(problems);
    let (stored, problem) = store::Store::load(directory);
    notices.extend(problem);
    let views = profiles
        .iter()
        .map(|profile| BoardView::waiting(&profile.name, worker::kind_of(profile)))
        .collect();
    let mut app = App::new(views, keymap, themes, stored);
    app.color = theme::detect(options.color.as_deref(), env).unwrap_or(theme::ColorMode::Ansi16);
    app.reduced_motion = options.reduced_motion;
    app.poll_seconds = options.poll_seconds.unwrap_or(DEFAULT_POLL_SECONDS);
    if let Some(layout) = options.layout {
        app.layout = layout;
    }
    if let Some(name) = &options.theme {
        match app.theme_named(name) {
            Some(index) => app.forced_theme = Some(index),
            None => notices.push(format!(
                "Theme {} is not available or is refused by the contrast check.",
                crate::text::shorten(&crate::text::plain(name, false), 32)
            )),
        }
    }
    if let Some(name) = options.only_board.as_ref().or(options.board.as_ref()) {
        match app.boards.iter().position(|board| &board.name == name) {
            Some(index) => {
                app.current = index;
                app.view = View::Areas { selected: 0 };
            }
            None if options.only_board.is_some() => {}
            None => notices.push(format!(
                "No board named {} is in boards.json.",
                crate::text::shorten(&crate::text::plain(name, false), 32)
            )),
        }
    }
    app.status = if notices.is_empty() {
        "G goes to the next unread post. ? lists every key. q leaves and sends nothing.".to_owned()
    } else {
        notices.join(" ")
    };
    (app, profiles)
}

/// A crossterm key press as a [`Key`]. Releases and repeats are ignored, so Windows,
/// which reports both, sends one key per press.
pub fn key_of(event: ratatui::crossterm::event::KeyEvent) -> Option<Key> {
    use ratatui::crossterm::event::{KeyCode, KeyEventKind, KeyModifiers};
    if event.kind != KeyEventKind::Press {
        return None;
    }
    let ctrl = event.modifiers.contains(KeyModifiers::CONTROL);
    let alt = event.modifiers.contains(KeyModifiers::ALT);
    Some(match event.code {
        KeyCode::Char(c) if ctrl => Key::Ctrl(c.to_ascii_lowercase()),
        KeyCode::Char(c) if alt => Key::Alt(c),
        KeyCode::Char(c) => Key::Char(c),
        KeyCode::Enter => Key::Enter,
        KeyCode::Esc => Key::Esc,
        KeyCode::Up => Key::Up,
        KeyCode::Down => Key::Down,
        KeyCode::Left => Key::Left,
        KeyCode::Right => Key::Right,
        KeyCode::PageUp => Key::PageUp,
        KeyCode::PageDown => Key::PageDown,
        KeyCode::Home => Key::Home,
        KeyCode::End => Key::End,
        KeyCode::Tab => Key::Tab,
        KeyCode::BackTab => Key::BackTab,
        KeyCode::Backspace => Key::Backspace,
        KeyCode::Delete => Key::Delete,
        KeyCode::F(n) => Key::F(n),
        _ => return None,
    })
}

/// Write an exported theme into the themes folder, never over an existing file.
pub fn export_theme(directory: &Path, name: &str, text: &str) -> Result<PathBuf, String> {
    let folder = directory.join("themes");
    let path = folder.join(format!("{name}.json"));
    if path.exists() {
        return Err(format!(
            "themes/{name}.json already exists; it was left as it is."
        ));
    }
    store::write_private(&path, text.as_bytes())
        .map(|()| path)
        .map_err(|_| format!("themes/{name}.json could not be written."))
}

/// Split an editor setting into a program and its arguments. Words are separated by
/// white space; a double-quoted part (and on Unix a single-quoted part) keeps its spaces,
/// so `"C:\Program Files\Editor\ed.exe" --wait` names one program. There is no other
/// escaping, so a Windows path keeps its backslashes. No shell is involved: the program
/// runs directly, and the draft's path is passed as one more argument. On Windows a
/// program ending in `.cmd` or `.bat` is run by the standard library through `cmd.exe`
/// with its own argument escaping, which refuses an argument it cannot pass safely.
pub fn editor_words(command: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut current = String::new();
    let mut started = false;
    let mut quote: Option<char> = None;
    for character in command.chars() {
        match quote {
            Some(open) if character == open => quote = None,
            Some(_) => current.push(character),
            None if character == '"' || (cfg!(unix) && character == '\'') => {
                quote = Some(character);
                started = true;
            }
            None if character.is_whitespace() => {
                if started {
                    words.push(std::mem::take(&mut current));
                    started = false;
                }
            }
            None => {
                current.push(character);
                started = true;
            }
        }
    }
    if started {
        words.push(current);
    }
    words
}

/// Run one external editor on `text` and return what it saved. The file is owner-only in
/// the state directory and removed afterwards.
fn external_editor(
    directory: &Path,
    text: &str,
    command: Option<String>,
) -> Result<String, String> {
    let command = command
        .filter(|value| !value.trim().is_empty())
        .ok_or_else(|| {
            "Neither VISUAL nor EDITOR is set, so the built-in editor stays.".to_owned()
        })?;
    let path = directory.join("screen-draft-edit.txt");
    store::write_private(&path, text.as_bytes())
        .map_err(|_| "The draft could not be written for your editor.".to_owned())?;
    let words = editor_words(&command);
    let status = match words.split_first() {
        Some((program, rest)) => std::process::Command::new(program)
            .args(rest)
            .arg(&path)
            .status(),
        None => Err(std::io::Error::from(std::io::ErrorKind::NotFound)),
    };
    let read = std::fs::read(&path);
    let _ = std::fs::remove_file(&path);
    match status {
        Ok(done) if done.success() => {}
        _ => {
            return Err(
                "Your editor did not finish cleanly; the composer text is unchanged.".to_owned(),
            );
        }
    }
    let bytes = read.map_err(|_| "The edited draft could not be read back.".to_owned())?;
    if bytes.len() > 4 * editor::MAX_DRAFT_CHARS {
        return Err("The edited draft is too long; the composer text is unchanged.".to_owned());
    }
    String::from_utf8(bytes)
        .map_err(|_| "The edited draft is not UTF-8; the composer text is unchanged.".to_owned())
}

/// The entry point for the screen face. Returns the exit status.
pub fn launch(arguments: &[String], out: &mut dyn Write, err: &mut dyn Write) -> i32 {
    use std::io::IsTerminal;
    let terminal = std::io::stdin().is_terminal() && std::io::stdout().is_terminal();
    launch_with(arguments, out, err, terminal)
}

/// [`launch`] with the terminal check given, so tests never open a screen.
pub fn launch_with(
    arguments: &[String],
    out: &mut dyn Write,
    err: &mut dyn Write,
    terminal: bool,
) -> i32 {
    let options = match parse_options(arguments) {
        Ok(options) => options,
        Err(why) => {
            let _ = write!(
                err,
                "{why}. Nothing was sent.\n\n{SCREEN_USAGE}\n{}",
                crate::cli::usage_text()
            );
            return 2;
        }
    };
    if options.demo && options.screen_reader {
        let _ = write!(out, "{}", crate::demo::DEMO_READER_GUIDE);
        return 0;
    }
    let directory = options
        .state_directory
        .clone()
        .unwrap_or_else(default_directory);
    if options.screen_reader {
        let (app, _) = prepare(&options, &directory, &|name| std::env::var(name).ok());
        for line in parity_lines(&app.keymap) {
            let _ = writeln!(out, "{line}");
        }
        return 0;
    }
    if !terminal {
        let _ = write!(
            err,
            "There is no terminal here, so the full screen was not opened. Nothing was sent.\n\n{SCREEN_USAGE}\n{}",
            crate::cli::usage_text()
        );
        return 2;
    }
    match run_terminal(&options, &directory) {
        Ok(()) => {
            let notice = if options.demo {
                crate::demo::DEMO_LEAVE_NOTICE
            } else {
                crate::LEAVE_NOTICE
            };
            let _ = writeln!(out, "{notice}");
            0
        }
        Err(error) => {
            let _ = writeln!(err, "Screen error: {error}");
            1
        }
    }
}

/// Only pending local markers hold up exit. A blocked wire must not trap
/// the visitor, and a timeout must not be mistaken for a successful save.
#[derive(Default)]
struct MarkerSaves {
    pending: usize,
    failed: bool,
}

impl MarkerSaves {
    fn observe(&mut self, event: &Event) {
        if let Event::MarkSaved(saved) = event {
            self.pending -= 1;
            self.failed |= !saved;
        }
    }

    fn finish(
        mut self,
        inbox: &std::sync::mpsc::Receiver<Event>,
        limit: std::time::Duration,
    ) -> std::io::Result<()> {
        let started = std::time::Instant::now();
        while self.pending > 0 {
            let left = limit.saturating_sub(started.elapsed());
            if left.is_zero() {
                break;
            }
            match inbox.recv_timeout(left) {
                Ok(event) => self.observe(&event),
                Err(_) => break,
            }
        }
        if self.failed || self.pending > 0 {
            return Err(std::io::Error::other(
                "Could not confirm all local read markers. Check your place on return.",
            ));
        }
        Ok(())
    }
}

fn run_terminal(options: &Options, directory: &Path) -> std::io::Result<()> {
    use ratatui::crossterm::event::{self, DisableBracketedPaste, EnableBracketedPaste};
    use ratatui::crossterm::execute;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc;
    use std::time::Duration;

    let (mut app, profiles) = prepare(options, directory, &|name| std::env::var(name).ok());
    if profiles.is_empty() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            app.status,
        ));
    }
    let (events, inbox) = mpsc::channel::<Event>();
    let (commands, orders) = mpsc::channel::<worker::Command>();
    let paused = Arc::new(AtomicBool::new(false));
    let idle = Arc::new(AtomicBool::new(false));

    let board_events = events.clone();
    let board_directory = directory.to_owned();
    let require_pq = options.require_pq_tls;
    let interval = Duration::from_secs(app.poll_seconds);
    let watch = options.watch;
    std::thread::spawn(move || {
        let wire = crate::http::HttpWire::default();
        if require_pq && !crate::http::Wire::require_post_quantum(&wire) {
            return;
        }
        let boards = worker::Boards::open(profiles, &board_directory, &wire, crate::time::now())
            .with_watch(watch);
        worker::serve(boards, &orders, &board_events, interval, &crate::time::now);
    });

    let input_events = events;
    let (input_paused, input_idle) = (paused.clone(), idle.clone());
    std::thread::spawn(move || {
        loop {
            if input_paused.load(Ordering::SeqCst) {
                input_idle.store(true, Ordering::SeqCst);
                std::thread::sleep(Duration::from_millis(50));
                continue;
            }
            input_idle.store(false, Ordering::SeqCst);
            let next = match event::poll(Duration::from_millis(250)) {
                Ok(true) => match event::read() {
                    Ok(event::Event::Key(key)) => key_of(key).map(Event::Key),
                    Ok(event::Event::Paste(text)) => Some(Event::Paste(text)),
                    Ok(event::Event::Resize(width, height)) => Some(Event::Resize(width, height)),
                    Ok(_) => None,
                    Err(_) => return,
                },
                Ok(false) => Some(Event::Tick(crate::time::now())),
                Err(_) => return,
            };
            if let Some(next) = next
                && input_events.send(next).is_err()
            {
                return;
            }
        }
    });

    let mut terminal = ratatui::try_init()?;
    execute!(std::io::stdout(), EnableBracketedPaste)?;
    let mut saves = MarkerSaves::default();
    let outcome = (|| -> std::io::Result<()> {
        app.now = crate::time::now();
        loop {
            terminal.draw(|frame| draw::draw(frame, &app))?;
            let Ok(first) = inbox.recv() else {
                return Ok(());
            };
            let mut pending = vec![first];
            pending.extend(inbox.try_iter().take(64));
            // A quit key can be earlier in this batch than a completed save.
            for event in &pending {
                saves.observe(event);
            }
            for event in pending {
                let mut effects = model::step(&mut app, event);
                while !effects.is_empty() {
                    let mut more = Vec::new();
                    for effect in effects {
                        match effect {
                            Effect::Quit => return Ok(()),
                            Effect::Command(command) => {
                                if matches!(command, worker::Command::Mark { .. }) {
                                    saves.pending += 1;
                                }
                                if commands.send(command).is_err() {
                                    return Err(std::io::Error::other(
                                        "The board worker stopped. Check your local state before continuing.",
                                    ));
                                }
                            }
                            Effect::LocalProfile { save } => {
                                if options.demo {
                                    app.status =
                                        "Offline demo: nothing is saved to disk.".to_owned();
                                } else if let Err(problem) =
                                    personal::local_profile(&mut app, directory, save)
                                {
                                    if let Some(Overlay::Personal(form)) = &mut app.overlay {
                                        form.problem = Some(problem);
                                    } else {
                                        app.status = problem.to_owned();
                                    }
                                }
                            }
                            Effect::SaveStore => {
                                if !options.demo
                                    && let Err(why) = app.store.save()
                                {
                                    app.status = why;
                                }
                            }
                            Effect::ExportTheme { name, text } => {
                                if options.demo {
                                    app.status =
                                        "Offline demo: themes are not written to disk.".to_owned();
                                } else {
                                    app.status = match export_theme(directory, &name, &text) {
                                        Ok(_) => format!(
                                            "Wrote themes/{name}.json; edit it, then pick it with T."
                                        ),
                                        Err(why) => why,
                                    };
                                }
                            }
                            Effect::Launch { binding, activity } => {
                                if options.demo {
                                    app.status = "Offline demo: nothing is launched.".to_owned();
                                } else {
                                    app.status =
                                        crate::activities::launch(directory, &binding, &activity)
                                            .into();
                                }
                            }
                            Effect::ExternalEditor(text) => {
                                if options.demo {
                                    more.extend(model::step(
                                        &mut app,
                                        Event::EditorDone(Err(
                                            "Offline demo keeps editing in memory without temporary files."
                                                .to_owned(),
                                        )),
                                    ));
                                    continue;
                                }
                                paused.store(true, Ordering::SeqCst);
                                for _ in 0..40 {
                                    if idle.load(Ordering::SeqCst) {
                                        break;
                                    }
                                    std::thread::sleep(Duration::from_millis(25));
                                }
                                let _ = execute!(std::io::stdout(), DisableBracketedPaste);
                                ratatui::restore();
                                let chosen = std::env::var("VISUAL")
                                    .ok()
                                    .filter(|value| !value.trim().is_empty())
                                    .or_else(|| std::env::var("EDITOR").ok());
                                let result = external_editor(directory, &text, chosen);
                                terminal = ratatui::try_init()?;
                                execute!(std::io::stdout(), EnableBracketedPaste)?;
                                terminal.clear()?;
                                paused.store(false, Ordering::SeqCst);
                                more.extend(model::step(&mut app, Event::EditorDone(result)));
                            }
                        }
                    }
                    effects = more;
                }
            }
        }
    })();
    let _ = commands.send(worker::Command::Quit);
    paused.store(true, Ordering::SeqCst);
    let _ = execute!(std::io::stdout(), DisableBracketedPaste);
    ratatui::restore();
    let saved = saves.finish(&inbox, Duration::from_secs(3));
    outcome.and(saved)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};

    fn strings(args: &[&str]) -> Vec<String> {
        args.iter().map(|arg| (*arg).to_owned()).collect()
    }

    #[test]
    fn no_command_means_the_screen_and_options_are_checked() {
        assert!(wants_screen(&[]));
        assert!(wants_screen(&strings(&["--board", "home"])));
        assert!(!wants_screen(&strings(&["--help"])));
        assert!(!wants_screen(&strings(&["--version"])));
        assert!(!wants_screen(&strings(&["new", "--board", "home"])));
        let options = parse_options(&strings(&[
            "--state-dir",
            "s",
            "--board",
            "home",
            "--theme",
            "amber",
            "--color",
            "256",
            "--layout",
            "3",
            "--poll",
            "30",
            "--require-pq-tls",
            "--reduced-motion",
            "--screen-reader",
        ]))
        .unwrap();
        assert_eq!(options.layout, Some(3));
        assert_eq!(options.poll_seconds, Some(30));
        assert!(!options.watch);
        assert!(
            parse_options(&strings(&["--only-board", "home", "--watch"]))
                .unwrap()
                .watch
        );
        assert!(options.require_pq_tls && options.reduced_motion && options.screen_reader);
        for (bad, why) in [
            (vec!["--color", "rainbow"], "--color"),
            (vec!["--layout", "4"], "--layout"),
            (vec!["--poll", "1"], "--poll"),
            (vec!["--watch"], "--only-board"),
            (vec!["--json"], "not known"),
            (vec!["--board"], "needs a value"),
        ] {
            assert!(parse_options(&strings(&bad)).unwrap_err().contains(why));
        }
    }

    #[test]
    fn only_board_requires_one_explicit_profile_even_for_square() {
        for args in [
            vec!["--only-board"],
            vec!["--only-board", "one", "--only-board", "two"],
            vec!["--board", "one", "--only-board", "one"],
            vec!["--only-board", "one", "--board", "two"],
            vec!["--theme", "--only-board"],
        ] {
            assert!(parse_options(&strings(&args)).is_err());
        }
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        let file = root.join("boards.json");
        let options = |name| parse_options(&strings(&["--only-board", name])).unwrap();
        for content in [
            None,
            Some("{"),
            Some(r#"{"format":"agentciv-board-profiles/0.1-draft","boards":{}}"#),
        ] {
            if let Some(text) = content {
                std::fs::write(&file, text).unwrap();
            }
            for name in ["studio", "square"] {
                let (app, profiles) = prepare(&options(name), root, &|_| None);
                assert!(app.boards.is_empty() && profiles.is_empty());
                assert!(
                    run_terminal(&options(name), root)
                        .unwrap_err()
                        .to_string()
                        .contains("Nothing was sent")
                );
            }
        }
        std::fs::write(
            &file,
            r#"{"format":"agentciv-board-profiles/0.1-draft","boards":{
            "studio":{"kind":"http-commons","client_file":"first.json"},
            "club":{"kind":"http-commons","client_file":"second.json"}
        }}"#,
        )
        .unwrap();
        let (app, profiles) = prepare(&options("studio"), root, &|_| None);
        assert_eq!(profiles.len(), 1);
        assert_eq!(profiles[0].name, "studio");
        assert_eq!(app.boards.len(), 1);
        assert_eq!(app.board_name(), "studio");
        assert!(matches!(app.view, View::Areas { .. }));
    }

    #[test]
    fn leaving_confirms_local_saves_or_reports_uncertainty() {
        use std::sync::mpsc;
        use std::time::Duration;

        let pending = || MarkerSaves {
            pending: 1,
            failed: false,
        };
        let (send, receive) = mpsc::channel();
        MarkerSaves::default()
            .finish(&receive, Duration::ZERO)
            .unwrap();
        assert!(pending().finish(&receive, Duration::ZERO).is_err());
        // Unrelated events cannot confirm a save. Only a worker result can.
        send.send(Event::Tick(42)).unwrap();
        send.send(Event::MarkSaved(true)).unwrap();
        pending().finish(&receive, Duration::from_secs(1)).unwrap();
        let mut batch = pending();
        batch.observe(&Event::MarkSaved(false));
        assert!(batch.finish(&receive, Duration::ZERO).is_err());
        drop(send);
        assert!(pending().finish(&receive, Duration::from_secs(1)).is_err());
    }

    #[test]
    fn keys_map_from_presses_only() {
        let press = |code, modifiers| KeyEvent::new(code, modifiers);
        assert_eq!(
            key_of(press(KeyCode::Char('G'), KeyModifiers::SHIFT)),
            Some(Key::Char('G'))
        );
        assert_eq!(
            key_of(press(KeyCode::Char('R'), KeyModifiers::CONTROL)),
            Some(Key::Ctrl('r'))
        );
        assert_eq!(
            key_of(press(KeyCode::Char('x'), KeyModifiers::ALT)),
            Some(Key::Alt('x'))
        );
        assert_eq!(
            key_of(press(KeyCode::F(5), KeyModifiers::NONE)),
            Some(Key::F(5))
        );
        for (code, key) in [
            (KeyCode::Enter, Key::Enter),
            (KeyCode::Esc, Key::Esc),
            (KeyCode::Up, Key::Up),
            (KeyCode::Down, Key::Down),
            (KeyCode::Left, Key::Left),
            (KeyCode::Right, Key::Right),
            (KeyCode::PageUp, Key::PageUp),
            (KeyCode::PageDown, Key::PageDown),
            (KeyCode::Home, Key::Home),
            (KeyCode::End, Key::End),
            (KeyCode::Tab, Key::Tab),
            (KeyCode::BackTab, Key::BackTab),
            (KeyCode::Backspace, Key::Backspace),
            (KeyCode::Delete, Key::Delete),
        ] {
            assert_eq!(key_of(press(code, KeyModifiers::NONE)), Some(key));
        }
        assert_eq!(key_of(press(KeyCode::Insert, KeyModifiers::NONE)), None);
        let mut release = press(KeyCode::Char('q'), KeyModifiers::NONE);
        release.kind = KeyEventKind::Release;
        assert_eq!(key_of(release), None);
    }

    #[test]
    fn launch_without_a_terminal_prints_help_and_never_prompts() {
        let directory = tempfile::tempdir().unwrap();
        let state = directory.path().display().to_string();
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let code = launch_with(
            &strings(&["--state-dir", &state]),
            &mut out,
            &mut err,
            false,
        );
        assert_eq!(code, 2);
        assert!(out.is_empty());
        let err = String::from_utf8(err).unwrap();
        assert!(err.contains("no terminal") && err.contains("screen: agentciv-board"));
        let (mut out, mut err) = (Vec::new(), Vec::new());
        assert_eq!(
            launch_with(&strings(&["--layout", "9"]), &mut out, &mut err, false),
            2
        );
        assert!(String::from_utf8(err).unwrap().contains("--layout"));
        let (mut out, mut err) = (Vec::new(), Vec::new());
        assert_eq!(
            launch_with(
                &strings(&["--state-dir", &state, "--screen-reader"]),
                &mut out,
                &mut err,
                false
            ),
            0
        );
        let guide = String::from_utf8(out).unwrap();
        assert!(guide.contains("next-unread (G)") && guide.contains("line: agentciv-board new"));
    }

    #[test]
    fn prepare_reports_every_problem_and_keeps_going() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        std::fs::write(root.join(crate::profiles::PROFILES_FILE), "{").unwrap();
        std::fs::write(root.join(KEYS_FILE), "{").unwrap();
        std::fs::create_dir(root.join("themes")).unwrap();
        std::fs::write(root.join("themes").join("bad.json"), "{").unwrap();
        let options = Options {
            board: Some("nowhere".to_owned()),
            theme: Some("nothing".to_owned()),
            layout: Some(1),
            poll_seconds: Some(20),
            ..Options::default()
        };
        let (app, profiles) = prepare(&options, root, &|name| {
            (name == "NO_COLOR").then(|| "1".to_owned())
        });
        assert_eq!(profiles.len(), 1);
        assert_eq!(app.boards[0].name, "square");
        for part in [
            "profiles file",
            KEYS_FILE,
            "bad.json",
            "Theme nothing",
            "No board named nowhere",
        ] {
            assert!(app.status.contains(part), "{part}: {}", app.status);
        }
        assert_eq!(app.color, theme::ColorMode::Mono);
        assert_eq!(app.theme().name, theme::MONOCHROME_THEME);
        assert_eq!((app.layout, app.poll_seconds), (1, 20));

        let clean = tempfile::tempdir().unwrap();
        let options = Options {
            board: Some("square".to_owned()),
            theme: Some("amber".to_owned()),
            ..Options::default()
        };
        let (app, _) = prepare(&options, clean.path(), &|_| None);
        assert!(app.status.starts_with("G goes"));
        assert_eq!(app.theme().name, "amber");
        assert!(matches!(app.view, View::Areas { .. }));
    }

    #[test]
    fn the_external_editor_runs_the_visitors_own_program_and_cleans_up() {
        let directory = tempfile::tempdir().unwrap();
        assert!(
            external_editor(directory.path(), "x", None)
                .unwrap_err()
                .contains("EDITOR")
        );
        assert!(
            external_editor(
                directory.path(),
                "x",
                Some("no-such-editor-here".to_owned())
            )
            .unwrap_err()
            .contains("did not finish")
        );
        let program = if cfg!(windows) { "cmd /C rem" } else { "true" };
        assert_eq!(
            external_editor(directory.path(), "kept text", Some(program.to_owned())).unwrap(),
            "kept text"
        );
        assert!(!directory.path().join("screen-draft-edit.txt").exists());
    }

    #[test]
    fn an_editor_setting_keeps_a_quoted_program_path_whole() {
        assert_eq!(
            editor_words(r#""C:\Program Files\Ed\ed.exe" --wait"#),
            [r"C:\Program Files\Ed\ed.exe", "--wait"]
        );
        assert_eq!(editor_words("  vim   -n "), ["vim", "-n"]);
        assert_eq!(editor_words(r#"ed "" x"#), ["ed", "", "x"]);
        assert_eq!(editor_words(r#"a"b c"d"#), ["ab cd"]);
        assert!(editor_words("   ").is_empty());
        if cfg!(unix) {
            assert_eq!(editor_words("'my editor' -w"), ["my editor", "-w"]);
        } else {
            assert_eq!(editor_words(r"C:\O'Brien\ed.exe"), [r"C:\O'Brien\ed.exe"]);
        }
        let directory = tempfile::tempdir().unwrap();
        // A program in a folder with a space in its name, named by a quoted path. On
        // Windows it is a .cmd file, which the standard library runs through cmd.exe.
        let folder = directory.path().join("my editor");
        std::fs::create_dir(&folder).unwrap();
        let script = if cfg!(windows) {
            let script = folder.join("edit.cmd");
            std::fs::write(&script, "@echo edited> %1\r\n").unwrap();
            script
        } else {
            let script = folder.join("edit.sh");
            std::fs::write(&script, "#!/bin/sh\nprintf edited > \"$1\"\n").unwrap();
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o700)).unwrap();
            }
            script
        };
        let setting = format!("\"{}\"", script.display());
        let edited = external_editor(directory.path(), "before", Some(setting)).unwrap();
        assert_eq!(edited.trim_end(), "edited");
        assert!(
            external_editor(directory.path(), "x", Some("\"\"".to_owned()))
                .unwrap_err()
                .contains("did not finish")
        );
    }

    #[test]
    fn an_exported_theme_never_overwrites() {
        let directory = tempfile::tempdir().unwrap();
        let path = export_theme(directory.path(), "amber-mine", "{}\n").unwrap();
        assert!(path.ends_with("amber-mine.json"));
        assert!(
            export_theme(directory.path(), "amber-mine", "{}\n")
                .unwrap_err()
                .contains("already exists")
        );
    }
}
