//! Themes for the screen face: built-in palettes, theme files, colour degradation and the
//! contrast check.
//!
//! A theme changes colours and pane borders only. It cannot remove the `PUBLIC` or
//! `PRIVATE` header words, the unverified-handle label or the warning marks, because those
//! are drawn as text whatever the theme says. The outer frame stays double for a public
//! board and single for a private one in every theme.
//!
//! The built-in palettes are this project's own approximations, chosen from public
//! descriptions of each family (amber and green phosphor monitors, text-mode PCs, and
//! modern editor palettes). They are not the published values of those projects.
//!
//! A theme file is parsed as data and never run. Every string in it passes the same
//! sanitizer as board text.

use crate::text::{clean_line, plain, shorten};
use agentciv_archive::parse_unique;
use ratatui::style::Color;
use serde::Deserialize;
use serde_json::json;
use std::path::Path;

pub const THEME_FORMAT: &str = "agentciv-board-theme/0.1-draft";
pub const MAX_THEME_BYTES: usize = 16_384;
pub const MAX_THEME_FILES: usize = 64;
/// Text, warnings and the board-kind header need this contrast against the background.
pub const MIN_TEXT_CONTRAST: f64 = 4.5;
/// Dim text, accents and highlights need at least this much.
pub const MIN_SOFT_CONTRAST: f64 = 3.0;

/// One colour as a theme names it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Tone {
    Rgb(u8, u8, u8),
    /// One of the terminal's own 16 colours, 0 to 15.
    Ansi(u8),
    /// The terminal's default foreground or background.
    Default,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Palette {
    pub background: Tone,
    pub text: Tone,
    pub dim: Tone,
    pub accent: Tone,
    pub warning: Tone,
    pub public_frame: Tone,
    pub private_frame: Tone,
    pub highlight: Tone,
}

/// Border style for panes inside the frame.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Border {
    Single,
    Double,
    Rounded,
    Heavy,
    Ascii,
}

impl Border {
    pub fn name(self) -> &'static str {
        match self {
            Self::Single => "single",
            Self::Double => "double",
            Self::Rounded => "rounded",
            Self::Heavy => "heavy",
            Self::Ascii => "ascii",
        }
    }

    fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "single" => Self::Single,
            "double" => Self::Double,
            "rounded" => Self::Rounded,
            "heavy" => Self::Heavy,
            "ascii" => Self::Ascii,
            _ => return None,
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Theme {
    /// Short name, used by `:theme NAME` and in the store.
    pub name: String,
    pub title: String,
    pub palette: Palette,
    pub border: Border,
    /// No colour at all, only bold, underline and reverse.
    pub monochrome: bool,
    pub built_in: bool,
    /// Why the contrast check refuses this theme, if it does.
    pub refused: Option<String>,
}

/// How many colours the terminal gets.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ColorMode {
    TrueColor,
    Ansi256,
    Ansi16,
    Mono,
}

impl ColorMode {
    pub fn name(self) -> &'static str {
        match self {
            Self::TrueColor => "truecolor",
            Self::Ansi256 => "256",
            Self::Ansi16 => "16",
            Self::Mono => "none",
        }
    }
}

/// Pick the colour mode from `--color` and the environment. An explicit `--color` wins;
/// otherwise a non-empty `NO_COLOR` means no colour, then `COLORTERM` and `TERM` decide.
pub fn detect(flag: Option<&str>, env: &dyn Fn(&str) -> Option<String>) -> Option<ColorMode> {
    match flag {
        Some("truecolor" | "24bit") => return Some(ColorMode::TrueColor),
        Some("256") => return Some(ColorMode::Ansi256),
        Some("16") => return Some(ColorMode::Ansi16),
        Some("none" | "never" | "mono") => return Some(ColorMode::Mono),
        Some("auto") | None => {}
        Some(_) => return None,
    }
    let set = |name: &str| env(name).filter(|value| !value.is_empty());
    if set("NO_COLOR").is_some() {
        return Some(ColorMode::Mono);
    }
    let term = set("TERM").unwrap_or_default();
    if term == "dumb" {
        return Some(ColorMode::Mono);
    }
    let colorterm = set("COLORTERM").unwrap_or_default().to_ascii_lowercase();
    if colorterm == "truecolor" || colorterm == "24bit" || set("WT_SESSION").is_some() {
        return Some(ColorMode::TrueColor);
    }
    if term.contains("256color") {
        return Some(ColorMode::Ansi256);
    }
    Some(ColorMode::Ansi16)
}

/// The usual xterm values of the 16 terminal colours, for matching and for contrast.
/// Reference colours for renderers without a terminal palette.
pub const ANSI: [(u8, u8, u8); 16] = [
    (0, 0, 0),
    (205, 0, 0),
    (0, 205, 0),
    (205, 205, 0),
    (0, 0, 238),
    (205, 0, 205),
    (0, 205, 205),
    (229, 229, 229),
    (127, 127, 127),
    (255, 0, 0),
    (0, 255, 0),
    (255, 255, 0),
    (92, 92, 255),
    (255, 0, 255),
    (0, 255, 255),
    (255, 255, 255),
];

fn distance(left: (u8, u8, u8), right: (u8, u8, u8)) -> u32 {
    let d = |a: u8, b: u8| (i32::from(a) - i32::from(b)).unsigned_abs();
    let (r, g, b) = (d(left.0, right.0), d(left.1, right.1), d(left.2, right.2));
    r * r + g * g + b * b
}

/// The nearest of the 16 terminal colours.
pub fn nearest_16(rgb: (u8, u8, u8)) -> u8 {
    let mut best = 0;
    for (index, value) in ANSI.iter().enumerate() {
        if distance(rgb, *value) < distance(rgb, ANSI[best]) {
            best = index;
        }
    }
    u8::try_from(best).unwrap_or(0)
}

/// The nearest entry of the 256-colour palette's colour cube (16 to 231) or grey ramp
/// (232 to 255).
pub fn nearest_256(rgb: (u8, u8, u8)) -> u8 {
    const LEVELS: [u8; 6] = [0, 95, 135, 175, 215, 255];
    let level = |value: u8| {
        let mut best = 0;
        for (index, step) in LEVELS.iter().enumerate() {
            if value.abs_diff(*step) < value.abs_diff(LEVELS[best]) {
                best = index;
            }
        }
        best
    };
    let (r, g, b) = (level(rgb.0), level(rgb.1), level(rgb.2));
    let cube = (LEVELS[r], LEVELS[g], LEVELS[b]);
    let cube_index = 16 + 36 * r + 6 * g + b;
    let average = (u32::from(rgb.0) + u32::from(rgb.1) + u32::from(rgb.2)) / 3;
    let grey_step = (average.saturating_sub(3) / 10).min(23);
    let grey_value = u8::try_from(8 + grey_step * 10).unwrap_or(238);
    let grey = (grey_value, grey_value, grey_value);
    let pick = if distance(rgb, grey) < distance(rgb, cube) {
        232 + grey_step as usize
    } else {
        cube_index
    };
    u8::try_from(pick).unwrap_or(15)
}

/// The terminal colour for one tone in one mode. `None` in monochrome.
pub fn color(tone: Tone, mode: ColorMode) -> Option<Color> {
    match (mode, tone) {
        (ColorMode::Mono, _) => None,
        (_, Tone::Default) => Some(Color::Reset),
        (_, Tone::Ansi(index)) => Some(Color::Indexed(index.min(15))),
        (ColorMode::TrueColor, Tone::Rgb(r, g, b)) => Some(Color::Rgb(r, g, b)),
        (ColorMode::Ansi256, Tone::Rgb(r, g, b)) => Some(Color::Indexed(nearest_256((r, g, b)))),
        (ColorMode::Ansi16, Tone::Rgb(r, g, b)) => Some(Color::Indexed(nearest_16((r, g, b)))),
    }
}

/// WCAG relative luminance. `None` for the terminal's own default, which cannot be known.
pub fn luminance(tone: Tone) -> Option<f64> {
    let (r, g, b) = match tone {
        Tone::Rgb(r, g, b) => (r, g, b),
        Tone::Ansi(index) => ANSI[usize::from(index.min(15))],
        Tone::Default => return None,
    };
    let channel = |value: u8| {
        let value = f64::from(value) / 255.0;
        if value <= 0.039_28 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    };
    Some(0.2126 * channel(r) + 0.7152 * channel(g) + 0.0722 * channel(b))
}

/// WCAG contrast ratio, from 1 to 21. `None` when either side is the terminal default.
pub fn contrast(left: Tone, right: Tone) -> Option<f64> {
    let (a, b) = (luminance(left)?, luminance(right)?);
    let (light, dark) = if a > b { (a, b) } else { (b, a) };
    Some((light + 0.05) / (dark + 0.05))
}

/// Why a palette would leave warnings, text or the board-kind header unreadable. A
/// palette on the terminal's own background cannot be measured and is accepted.
pub fn check(palette: &Palette) -> Option<String> {
    let roles = [
        ("text", palette.text, MIN_TEXT_CONTRAST),
        ("warnings", palette.warning, MIN_TEXT_CONTRAST),
        (
            "the public board header",
            palette.public_frame,
            MIN_TEXT_CONTRAST,
        ),
        (
            "the private board header",
            palette.private_frame,
            MIN_TEXT_CONTRAST,
        ),
        ("dim text", palette.dim, MIN_SOFT_CONTRAST),
        ("accents", palette.accent, MIN_SOFT_CONTRAST),
        ("highlights", palette.highlight, MIN_SOFT_CONTRAST),
    ];
    for (role, tone, minimum) in roles {
        if let Some(ratio) = contrast(tone, palette.background)
            && ratio < minimum
        {
            return Some(format!(
                "{role} would be unreadable (contrast {ratio:.1}:1, at least {minimum:.1}:1 needed)"
            ));
        }
    }
    None
}

const fn rgb(value: u32) -> Tone {
    Tone::Rgb((value >> 16) as u8, (value >> 8) as u8, value as u8)
}

#[allow(clippy::too_many_arguments)]
const fn palette(
    background: u32,
    text: u32,
    dim: u32,
    accent: u32,
    warning: u32,
    public_frame: u32,
    private_frame: u32,
    highlight: u32,
) -> Palette {
    Palette {
        background: rgb(background),
        text: rgb(text),
        dim: rgb(dim),
        accent: rgb(accent),
        warning: rgb(warning),
        public_frame: rgb(public_frame),
        private_frame: rgb(private_frame),
        highlight: rgb(highlight),
    }
}

/// (name, title, palette, border). Values are this project's own.
const BUILT_IN: &[(&str, &str, Palette, Border)] = &[
    (
        "amber",
        "Amber monochrome monitor",
        palette(
            0x0c0800, 0xffb000, 0xb87a00, 0xffcc55, 0xfff0c8, 0xffc23d, 0xe09a00, 0xffe4a0,
        ),
        Border::Single,
    ),
    (
        "green-phosphor",
        "Green phosphor monitor",
        palette(
            0x020c02, 0x33ff66, 0x1fa83f, 0x8dffaa, 0xe6ffe6, 0x66ff88, 0x2fd65a, 0xc8ffd4,
        ),
        Border::Single,
    ),
    (
        "white-phosphor",
        "White phosphor monitor",
        palette(
            0x0b0c10, 0xe8eef2, 0x9aa3a8, 0xffffff, 0xfff6a0, 0xffffff, 0xc9d1d6, 0xfffbe0,
        ),
        Border::Single,
    ),
    (
        "ibm-blue",
        "Text-mode PC, blue and grey",
        palette(
            0x0000a8, 0xc8c8c8, 0x8a8aff, 0xffffff, 0xffff55, 0xffffff, 0x55ffff, 0xffff55,
        ),
        Border::Double,
    ),
    (
        "cga",
        "CGA cyan, magenta and white",
        palette(
            0x000000, 0xffffff, 0xaaaaaa, 0x55ffff, 0xff55ff, 0x55ffff, 0xff55ff, 0xffffff,
        ),
        Border::Single,
    ),
    (
        "home-8bit",
        "8-bit home computer, blue and light blue",
        palette(
            0x3e31a2, 0xbcbcff, 0x9c9ce8, 0xd8d8ff, 0xffff80, 0xffffff, 0x9ad7ff, 0xffff80,
        ),
        Border::Single,
    ),
    (
        "tokyo-night",
        "Tokyo Night style, night city blues",
        palette(
            0x1b1d2b, 0xc4cbf0, 0x6f789e, 0x7ea6f7, 0xffa363, 0x7dcfff, 0xbb9af7, 0xe0c070,
        ),
        Border::Rounded,
    ),
    (
        "catppuccin-latte",
        "Catppuccin style, latte (light)",
        palette(
            0xeff1f5, 0x4c4f69, 0x6c6f85, 0x1e66f5, 0xb03a10, 0x1a5fd0, 0x7d3fc8, 0x8a5a00,
        ),
        Border::Rounded,
    ),
    (
        "catppuccin-frappe",
        "Catppuccin style, frappe",
        palette(
            0x303446, 0xc6d0f5, 0x8b91ad, 0x8caaee, 0xef9f76, 0x99d1db, 0xca9ee6, 0xe5c890,
        ),
        Border::Rounded,
    ),
    (
        "catppuccin-macchiato",
        "Catppuccin style, macchiato",
        palette(
            0x24273a, 0xcad3f5, 0x8a90ad, 0x8aadf4, 0xf5a97f, 0x91d7e3, 0xc6a0f6, 0xeed49f,
        ),
        Border::Rounded,
    ),
    (
        "catppuccin-mocha",
        "Catppuccin style, mocha",
        palette(
            0x1e1e2e, 0xcdd6f4, 0x8088a6, 0x89b4fa, 0xfab387, 0x94e2d5, 0xcba6f7, 0xf9e2af,
        ),
        Border::Rounded,
    ),
    (
        "gruvbox",
        "Gruvbox style, warm retro dark",
        palette(
            0x29292a, 0xebdcb2, 0xa39584, 0x84a598, 0xf88a3a, 0x8ec07c, 0xd3869b, 0xfabd2f,
        ),
        Border::Single,
    ),
    (
        "nord",
        "Nord style, arctic blue",
        palette(
            0x2e3440, 0xe5e9f0, 0x98a2b5, 0x88c0d0, 0xebcb8b, 0x8fbcbb, 0xc39ebd, 0xebcb8b,
        ),
        Border::Rounded,
    ),
    (
        "everforest",
        "Everforest style, soft forest green",
        palette(
            0x2d353b, 0xd3c6aa, 0x8f9a8f, 0x7fbbb3, 0xe69875, 0xa7c080, 0xd699b6, 0xdbbc7f,
        ),
        Border::Rounded,
    ),
    (
        "rose-pine",
        "Rose Pine style, muted rose on deep violet",
        palette(
            0x191724, 0xe0def4, 0x7a7694, 0x9ccfd8, 0xf6c177, 0xc4a7e7, 0xebbcba, 0xe0a0b0,
        ),
        Border::Rounded,
    ),
    (
        "kanagawa",
        "Kanagawa style, ink and wave",
        palette(
            0x1f1f28, 0xdcd7ba, 0x7a7970, 0x7e9cd8, 0xffa066, 0x7fb4ca, 0x9d87c0, 0xe6c384,
        ),
        Border::Single,
    ),
    (
        "solarized",
        "Solarized style, dark",
        palette(
            0x002b36, 0x93a1a1, 0x6a8088, 0x2e8fd6, 0xe8743a, 0x2aa198, 0xa7a9f0, 0xb58900,
        ),
        Border::Single,
    ),
    (
        "high-contrast-dark",
        "High contrast, dark",
        palette(
            0x000000, 0xffffff, 0xd0d0d0, 0x00ffff, 0xffff00, 0xffffff, 0x00ff00, 0xff80ff,
        ),
        Border::Heavy,
    ),
    (
        "high-contrast-light",
        "High contrast, light",
        palette(
            0xffffff, 0x000000, 0x303030, 0x0000c0, 0xa00000, 0x000000, 0x004000, 0x600080,
        ),
        Border::Heavy,
    ),
];

pub const TERMINAL_THEME: &str = "terminal";
pub const MONOCHROME_THEME: &str = "monochrome";

/// Every built-in theme, the contrast check already applied.
pub fn built_in() -> Vec<Theme> {
    let mut themes: Vec<Theme> = vec![
        Theme {
            name: TERMINAL_THEME.to_owned(),
            title: "Terminal palette: only the terminal's own 16 colours".to_owned(),
            palette: Palette {
                background: Tone::Default,
                text: Tone::Default,
                dim: Tone::Ansi(8),
                accent: Tone::Ansi(6),
                warning: Tone::Ansi(11),
                public_frame: Tone::Ansi(14),
                private_frame: Tone::Ansi(13),
                highlight: Tone::Ansi(11),
            },
            border: Border::Single,
            monochrome: false,
            built_in: true,
            refused: None,
        },
        Theme {
            name: MONOCHROME_THEME.to_owned(),
            title: "Monochrome: no colour at all (also chosen by NO_COLOR)".to_owned(),
            palette: Palette {
                background: Tone::Default,
                text: Tone::Default,
                dim: Tone::Default,
                accent: Tone::Default,
                warning: Tone::Default,
                public_frame: Tone::Default,
                private_frame: Tone::Default,
                highlight: Tone::Default,
            },
            border: Border::Single,
            monochrome: true,
            built_in: true,
            refused: None,
        },
    ];
    for (name, title, palette, border) in BUILT_IN {
        themes.push(Theme {
            name: (*name).to_owned(),
            title: (*title).to_owned(),
            palette: *palette,
            border: *border,
            monochrome: false,
            built_in: true,
            refused: check(palette),
        });
    }
    themes
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ThemeFile {
    format: String,
    name: String,
    title: Option<String>,
    palette: PaletteFile,
    border: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PaletteFile {
    background: String,
    text: String,
    dim: String,
    accent: String,
    warning: String,
    public_frame: String,
    private_frame: String,
    highlight: String,
}

/// `#rrggbb`, `ansi:N` (0 to 15) or `default`.
pub fn parse_tone(value: &str) -> Option<Tone> {
    if value == "default" {
        return Some(Tone::Default);
    }
    if let Some(index) = value.strip_prefix("ansi:") {
        return index.parse::<u8>().ok().filter(|n| *n < 16).map(Tone::Ansi);
    }
    let hex = value.strip_prefix('#')?;
    if hex.len() != 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let number = u32::from_str_radix(hex, 16).ok()?;
    Some(rgb(number))
}

pub fn tone_name(tone: Tone) -> String {
    match tone {
        Tone::Rgb(r, g, b) => format!("#{r:02x}{g:02x}{b:02x}"),
        Tone::Ansi(index) => format!("ansi:{index}"),
        Tone::Default => "default".to_owned(),
    }
}

/// Parse one theme file. It is data: nothing in it is run, and its strings are cleaned.
pub fn parse_theme(input: &str) -> Result<Theme, String> {
    if input.len() > MAX_THEME_BYTES {
        return Err("the file is larger than 16 KiB".to_owned());
    }
    let value = parse_unique(input).map_err(|_| "it is not one JSON object".to_owned())?;
    let file: ThemeFile = serde_json::from_value(value)
        .map_err(|_| "it holds a member this client does not know, or misses one".to_owned())?;
    if file.format != THEME_FORMAT {
        return Err("it has another format".to_owned());
    }
    if !crate::profiles::valid_name(&file.name) {
        return Err("its name is not 1 to 32 lowercase letters, digits, - or _".to_owned());
    }
    let title = file.title.unwrap_or_else(|| file.name.clone());
    if !clean_line(&title, 256) {
        return Err("its title is not a plain line".to_owned());
    }
    let tone = |value: &str| {
        parse_tone(value).ok_or_else(|| {
            format!(
                "\"{}\" is not a colour (#rrggbb, ansi:N or default)",
                shorten(&plain(value, false), 24)
            )
        })
    };
    let given = &file.palette;
    let palette = Palette {
        background: tone(&given.background)?,
        text: tone(&given.text)?,
        dim: tone(&given.dim)?,
        accent: tone(&given.accent)?,
        warning: tone(&given.warning)?,
        public_frame: tone(&given.public_frame)?,
        private_frame: tone(&given.private_frame)?,
        highlight: tone(&given.highlight)?,
    };
    let border = match file.border.as_deref() {
        None => Border::Single,
        Some(name) => Border::parse(name).ok_or_else(|| {
            "its border is not single, double, rounded, heavy or ascii".to_owned()
        })?,
    };
    Ok(Theme {
        name: file.name,
        title: shorten(&title, 64),
        refused: check(&palette),
        palette,
        border,
        monochrome: false,
        built_in: false,
    })
}

/// A theme as a theme file, a starting point for one's own.
pub fn export(theme: &Theme) -> String {
    let p = &theme.palette;
    let value = json!({
        "format": THEME_FORMAT,
        "name": theme.name,
        "title": theme.title,
        "border": theme.border.name(),
        "palette": {
            "background": tone_name(p.background),
            "text": tone_name(p.text),
            "dim": tone_name(p.dim),
            "accent": tone_name(p.accent),
            "warning": tone_name(p.warning),
            "public_frame": tone_name(p.public_frame),
            "private_frame": tone_name(p.private_frame),
            "highlight": tone_name(p.highlight),
        },
    });
    serde_json::to_string_pretty(&value).unwrap_or_default() + "\n"
}

/// Theme files in `directory` (`*.json`, at most 64, in name order). A file that cannot
/// be used is reported by name and skipped; a file naming a built-in theme is skipped.
pub fn load_directory(directory: &Path) -> (Vec<Theme>, Vec<String>) {
    let mut themes = Vec::new();
    let mut problems = Vec::new();
    let Ok(entries) = std::fs::read_dir(directory) else {
        return (themes, problems);
    };
    let mut paths: Vec<_> = entries
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| path.extension().is_some_and(|ext| ext == "json"))
        .collect();
    paths.sort();
    let built: Vec<String> = built_in().into_iter().map(|theme| theme.name).collect();
    for path in paths.into_iter().take(MAX_THEME_FILES) {
        let shown = plain(
            &path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default(),
            false,
        );
        let read = std::fs::metadata(&path)
            .ok()
            .filter(|meta| meta.len() <= MAX_THEME_BYTES as u64)
            .and_then(|_| std::fs::read_to_string(&path).ok());
        match read
            .ok_or_else(|| "it could not be read".to_owned())
            .and_then(|text| parse_theme(&text))
        {
            Ok(theme) if built.contains(&theme.name) => {
                problems.push(format!(
                    "theme file {shown} not used: it names a built-in theme"
                ));
            }
            Ok(theme) => themes.push(theme),
            Err(why) => problems.push(format!("theme file {shown} not used: {why}")),
        }
    }
    (themes, problems)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env(pairs: &'static [(&'static str, &'static str)]) -> impl Fn(&str) -> Option<String> {
        move |name| {
            pairs
                .iter()
                .find(|(key, _)| *key == name)
                .map(|(_, value)| (*value).to_owned())
        }
    }

    #[test]
    fn every_built_in_theme_passes_the_contrast_check() {
        let themes = built_in();
        assert_eq!(themes.len(), 21);
        for theme in &themes {
            assert_eq!(theme.refused, None, "{}", theme.name);
        }
        let names: Vec<&str> = themes.iter().map(|theme| theme.name.as_str()).collect();
        for wanted in [
            "amber",
            "green-phosphor",
            "white-phosphor",
            "ibm-blue",
            "cga",
            "home-8bit",
            "tokyo-night",
            "catppuccin-latte",
            "catppuccin-frappe",
            "catppuccin-macchiato",
            "catppuccin-mocha",
            "gruvbox",
            "nord",
            "everforest",
            "rose-pine",
            "kanagawa",
            "solarized",
            "high-contrast-dark",
            "high-contrast-light",
            "monochrome",
            "terminal",
        ] {
            assert!(names.contains(&wanted), "{wanted}");
        }
    }

    #[test]
    fn contrast_refuses_unreadable_warnings_and_headers() {
        let mut readable = BUILT_IN[0].2;
        assert_eq!(check(&readable), None);
        readable.warning = Tone::Rgb(0x20, 0x18, 0x00);
        let why = check(&readable).unwrap();
        assert!(why.starts_with("warnings would be unreadable"), "{why}");
        let mut header = BUILT_IN[0].2;
        header.public_frame = header.background;
        assert!(check(&header).unwrap().contains("public board header"));
        let mut private = BUILT_IN[0].2;
        private.private_frame = Tone::Rgb(0x10, 0x10, 0x10);
        assert!(check(&private).unwrap().contains("private board header"));
        // The terminal's own background cannot be measured, so it is accepted.
        let mut unknown = header;
        unknown.background = Tone::Default;
        assert_eq!(check(&unknown), None);
        assert!((contrast(rgb(0), rgb(0xffffff)).unwrap() - 21.0).abs() < 0.01);
        assert_eq!(contrast(Tone::Default, rgb(0)), None);
        assert!(luminance(Tone::Ansi(15)).unwrap() > 0.99);
    }

    #[test]
    fn colour_degrades_from_true_colour_to_256_to_16_to_none() {
        assert_eq!(
            detect(None, &env(&[("COLORTERM", "truecolor"), ("TERM", "xterm")])),
            Some(ColorMode::TrueColor)
        );
        assert_eq!(
            detect(None, &env(&[("WT_SESSION", "x")])),
            Some(ColorMode::TrueColor)
        );
        assert_eq!(
            detect(None, &env(&[("TERM", "xterm-256color")])),
            Some(ColorMode::Ansi256)
        );
        assert_eq!(
            detect(None, &env(&[("TERM", "xterm")])),
            Some(ColorMode::Ansi16)
        );
        assert_eq!(detect(None, &env(&[])), Some(ColorMode::Ansi16));
        assert_eq!(
            detect(None, &env(&[("TERM", "dumb"), ("COLORTERM", "truecolor")])),
            Some(ColorMode::Mono)
        );
        assert_eq!(
            detect(None, &env(&[("NO_COLOR", "1"), ("COLORTERM", "truecolor")])),
            Some(ColorMode::Mono)
        );
        // An empty NO_COLOR is not set, and --color wins over the environment.
        assert_eq!(
            detect(None, &env(&[("NO_COLOR", ""), ("COLORTERM", "24bit")])),
            Some(ColorMode::TrueColor)
        );
        assert_eq!(
            detect(Some("256"), &env(&[("NO_COLOR", "1")])),
            Some(ColorMode::Ansi256)
        );
        assert_eq!(detect(Some("16"), &env(&[])), Some(ColorMode::Ansi16));
        assert_eq!(detect(Some("none"), &env(&[])), Some(ColorMode::Mono));
        assert_eq!(
            detect(Some("truecolor"), &env(&[])),
            Some(ColorMode::TrueColor)
        );
        assert_eq!(
            detect(Some("auto"), &env(&[("TERM", "xterm-256color")])),
            Some(ColorMode::Ansi256)
        );
        assert_eq!(detect(Some("rainbow"), &env(&[])), None);

        let amber = Tone::Rgb(0xff, 0xb0, 0x00);
        assert_eq!(
            color(amber, ColorMode::TrueColor),
            Some(Color::Rgb(0xff, 0xb0, 0x00))
        );
        assert_eq!(color(amber, ColorMode::Ansi256), Some(Color::Indexed(214)));
        assert_eq!(color(amber, ColorMode::Ansi16), Some(Color::Indexed(3)));
        assert_eq!(color(amber, ColorMode::Mono), None);
        assert_eq!(color(Tone::Default, ColorMode::Ansi16), Some(Color::Reset));
        assert_eq!(
            color(Tone::Ansi(3), ColorMode::TrueColor),
            Some(Color::Indexed(3))
        );
        assert_eq!(nearest_256((0x80, 0x80, 0x80)), 244);
        assert_eq!(nearest_256((0, 0, 0)), 16);
        assert_eq!(nearest_16((0, 0, 0)), 0);
        assert_eq!(nearest_16((250, 250, 250)), 15);
        for mode in [
            ColorMode::TrueColor,
            ColorMode::Ansi256,
            ColorMode::Ansi16,
            ColorMode::Mono,
        ] {
            assert!(!mode.name().is_empty());
        }
    }

    #[test]
    fn theme_files_are_parsed_as_data_and_checked() {
        let amber = built_in().into_iter().find(|t| t.name == "amber").unwrap();
        let mut text = export(&amber).replace("\"amber\"", "\"mine\"");
        let mine = parse_theme(&text).unwrap();
        assert_eq!(mine.palette, amber.palette);
        assert_eq!(mine.name, "mine");
        assert!(!mine.built_in);
        text = text.replace("\"single\"", "\"ascii\"");
        assert_eq!(parse_theme(&text).unwrap().border, Border::Ascii);
        let unreadable = text.replace("#fff0c8", "#0c0800");
        assert!(parse_theme(&unreadable).unwrap().refused.is_some());
        for (from, to, why) in [
            ("\"mine\"", "\"Mine Theme\"", "name"),
            ("#ffb000", "red", "not a colour"),
            ("#ffb000", "ansi:16", "not a colour"),
            ("#ffb000", "#ffb00", "not a colour"),
            ("\"ascii\"", "\"wavy\"", "border"),
            (THEME_FORMAT, "other/1", "another format"),
            ("\"border\"", "\"run\": \"x\", \"border\"", "member"),
        ] {
            let broken = text.replace(from, to);
            let error = parse_theme(&broken).unwrap_err();
            assert!(error.contains(why), "{error}");
        }
        let escaped = text.replace("Amber monochrome monitor", "a\\u001b[2Jb");
        assert!(parse_theme(&escaped).unwrap_err().contains("title"));
        assert!(parse_theme("[]").is_err());
        assert!(parse_theme(&" ".repeat(MAX_THEME_BYTES + 1)).is_err());
        assert_eq!(parse_tone("ansi:3"), Some(Tone::Ansi(3)));
        assert_eq!(parse_tone("default"), Some(Tone::Default));
        assert_eq!(parse_tone("#GGGGGG"), None);
        assert_eq!(tone_name(Tone::Ansi(2)), "ansi:2");
        assert_eq!(tone_name(Tone::Default), "default");
        for border in [
            Border::Single,
            Border::Double,
            Border::Rounded,
            Border::Heavy,
            Border::Ascii,
        ] {
            assert_eq!(Border::parse(border.name()), Some(border));
        }

        let directory = tempfile::tempdir().unwrap();
        std::fs::write(directory.path().join("a-mine.json"), &text).unwrap();
        std::fs::write(directory.path().join("b-broken.json"), "{").unwrap();
        std::fs::write(directory.path().join("c-amber.json"), export(&amber)).unwrap();
        std::fs::write(directory.path().join("ignored.txt"), "x").unwrap();
        let (themes, problems) = load_directory(directory.path());
        assert_eq!(themes.len(), 1);
        assert_eq!(problems.len(), 2, "{problems:?}");
        assert!(problems[1].contains("built-in"));
        let (none, quiet) = load_directory(&directory.path().join("missing"));
        assert!(none.is_empty() && quiet.is_empty());
    }
}
