use agentciv_board::{
    attachments,
    screen::theme::{self, Theme, Tone},
    state::replace_private,
    text::clean_line,
};
use eframe::egui::{self, Color32};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    io::Read,
    path::{Component, Path},
};

const MAX_LOGO_BYTES: usize = 65_536;
const MAX_LOGO_DIM: u32 = 256;

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Branding {
    pub title: String,
    pub welcome: String,
    pub mark: String,
    pub logo_file: String,
    pub theme: String,
    pub require_pq_tls: bool,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    pub theme: String,
    pub percent: u16,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: "native/system".into(),
            percent: 100,
        }
    }
}

fn file<T: serde::de::DeserializeOwned>(path: &Path) -> Option<T> {
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .ok()?
        .take(65537)
        .read_to_end(&mut bytes)
        .ok()?;
    (bytes.len() <= 65536)
        .then(|| serde_json::from_slice(&bytes).ok())
        .flatten()
}

fn has_only_stripped_png_chunks(bytes: &[u8]) -> bool {
    const SIG: [u8; 8] = [137, 80, 78, 71, 13, 10, 26, 10];
    if bytes.len() < 8 || bytes[..8] != SIG {
        return false;
    }
    let mut pos = 8usize;
    let mut saw_ihdr = false;
    let mut saw_idat = false;
    let mut saw_iend = false;
    while pos + 12 <= bytes.len() {
        let len = u32::from_be_bytes([bytes[pos], bytes[pos + 1], bytes[pos + 2], bytes[pos + 3]])
            as usize;
        let kind = &bytes[pos + 4..pos + 8];
        let next = pos.saturating_add(12).saturating_add(len);
        if next > bytes.len() || saw_iend {
            return false;
        }
        match kind {
            b"IHDR" if !saw_ihdr && len == 13 => saw_ihdr = true,
            b"IDAT" if saw_ihdr => saw_idat = true,
            b"IEND" if saw_ihdr && saw_idat && len == 0 => saw_iend = true,
            _ => return false,
        }
        pos = next;
    }
    pos == bytes.len() && saw_iend
}

pub fn load_logo(root: &Path, logo_file: &str) -> Result<Option<egui::ColorImage>, &'static str> {
    if logo_file.is_empty() {
        return Ok(None);
    }
    if logo_file.chars().any(char::is_control)
        || logo_file.contains("://")
        || logo_file.starts_with('/')
        || logo_file.starts_with('\\')
    {
        return Err("Logo path must be a relative filename inside the profile directory.");
    }
    let rel = Path::new(logo_file);
    if !rel
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("png"))
        || rel.components().any(|c| !matches!(c, Component::Normal(_)))
    {
        return Err("Logo must be a relative .png file inside the profile directory.");
    }
    let canon_root = std::fs::canonicalize(root).map_err(|_| "Missing profile directory.")?;
    let candidate = root.join(rel);
    if std::fs::symlink_metadata(&candidate).is_err() {
        return Err("Logo file not found.");
    }
    let canon_file = std::fs::canonicalize(&candidate).map_err(|_| "Logo file unreadable.")?;
    if !canon_file.starts_with(&canon_root) {
        return Err("Logo path escapes profile directory.");
    }
    let mut bytes = Vec::new();
    std::fs::File::open(&canon_file)
        .map_err(|_| "Logo file could not be opened.")?
        .take((MAX_LOGO_BYTES + 1) as u64)
        .read_to_end(&mut bytes)
        .map_err(|_| "Logo file could not be read.")?;
    if bytes.len() > MAX_LOGO_BYTES || !has_only_stripped_png_chunks(&bytes) {
        return Err("Logo must be a stripped PNG at most 64 KiB.");
    }
    let img = attachments::picture(&bytes).ok_or("Invalid PNG logo.")?;
    if !(1..=MAX_LOGO_DIM).contains(&img.width()) || !(1..=MAX_LOGO_DIM).contains(&img.height()) {
        return Err("Logo dimensions must be between 1 and 256 pixels.");
    }
    Ok(Some(egui::ColorImage::from_rgba_unmultiplied(
        [img.width() as usize, img.height() as usize],
        &img,
    )))
}

pub fn branding(root: &Path) -> Option<BTreeMap<String, Branding>> {
    let path = root.join("desktop-servers.json");
    if !path.try_exists().ok()? {
        return Some(BTreeMap::new());
    }
    let map: BTreeMap<String, Branding> = file(&path)?;
    map.values()
        .all(|b| {
            [
                (&b.title, 64),
                (&b.mark, 8),
                (&b.welcome, 512),
                (&b.theme, 64),
            ]
            .iter()
            .all(|(v, n)| v.is_empty() || clean_line(v, *n))
                && load_logo(root, &b.logo_file).is_ok()
        })
        .then_some(map)
}

pub fn branding_logos(
    root: &Path,
    map: &BTreeMap<String, Branding>,
) -> BTreeMap<String, egui::ColorImage> {
    let mut out = BTreeMap::new();
    for (name, item) in map {
        if let Ok(Some(img)) = load_logo(root, &item.logo_file) {
            out.insert(name.clone(), img);
        }
    }
    out
}

pub fn themes(root: &Path) -> Vec<Theme> {
    let mut themes = theme::built_in();
    for t in theme::load_directory(&root.join("themes")).0 {
        if t.refused.is_none() && !themes.iter().any(|x| x.name == t.name) {
            themes.push(t)
        }
    }
    themes
}

fn color(tone: Tone) -> Option<Color32> {
    match tone {
        Tone::Rgb(r, g, b) => Some(Color32::from_rgb(r, g, b)),
        Tone::Ansi(i) => {
            let (r, g, b) = theme::ANSI[usize::from(i.min(15))];
            Some(Color32::from_rgb(r, g, b))
        }
        Tone::Default => None,
    }
}

// Slashes cannot occur in Board palette names. Existing local themes named
// "system", "light" or "dark" therefore keep their meaning.
pub const NATIVE: [(&str, &str); 3] = [
    ("native/system", "System"),
    ("native/light", "Light"),
    ("native/dark", "Dark"),
];

impl Settings {
    pub fn available(&self, themes: &[Theme]) -> bool {
        NATIVE.iter().any(|(name, _)| *name == self.theme)
            || themes.iter().any(|t| t.name == self.theme)
    }

    pub fn load(root: &Path, themes: &[Theme]) -> Self {
        file::<Self>(&root.join("desktop-settings.json"))
            .filter(|s| (80..=180).contains(&s.percent) && s.available(themes))
            .unwrap_or_default()
    }
    pub fn save(&self, root: &Path) -> std::io::Result<()> {
        std::fs::create_dir_all(root)?;
        replace_private(
            &root.join("desktop-settings.json"),
            &serde_json::to_vec(self)?,
        )
    }
    pub fn apply(&self, ctx: &egui::Context, themes: &[Theme]) {
        ctx.set_zoom_factor(f32::from(self.percent) / 100.);
        if let Some(t) = themes.iter().find(|t| t.name == self.theme) {
            let v = visuals(t);
            ctx.set_theme(if v.dark_mode {
                egui::Theme::Dark
            } else {
                egui::Theme::Light
            });
            ctx.set_visuals(v);
            return;
        }
        // Reset both slots so a previous custom palette cannot reappear
        // when the window receives a system preference change.
        for (mode, name) in [
            (egui::Theme::Light, "catppuccin-latte"),
            (egui::Theme::Dark, "nord"),
        ] {
            if let Some(t) = themes.iter().find(|t| t.built_in && t.name == name) {
                let mut v = visuals(t);
                let ink = v.text_color();
                let accent = v.hyperlink_color.lerp_to_gamma(ink, 0.35);
                v.hyperlink_color = accent;
                v.selection.stroke.color = accent;
                v.selection.bg_fill = v.panel_fill.lerp_to_gamma(accent, 0.16);
                for (state, tint, width) in [
                    (&mut v.widgets.inactive, 0.04, 1.),
                    (&mut v.widgets.hovered, 0.08, 2.),
                    (&mut v.widgets.active, 0.12, 2.),
                ] {
                    state.bg_fill = v.panel_fill.lerp_to_gamma(accent, tint);
                    state.weak_bg_fill = state.bg_fill;
                    state.fg_stroke.color = ink;
                    state.bg_stroke = egui::Stroke::new(width, accent);
                }
                ctx.set_visuals_of(mode, v);
            }
        }
        ctx.set_theme(match self.theme.as_str() {
            "native/light" => egui::ThemePreference::Light,
            "native/dark" => egui::ThemePreference::Dark,
            _ => egui::ThemePreference::System,
        });
    }
}

fn visuals(t: &Theme) -> egui::Visuals {
    let p = t.palette;
    let mut v = if theme::luminance(p.background).unwrap_or(0.) > 0.35 {
        egui::Visuals::light()
    } else {
        egui::Visuals::dark()
    };
    if let Some(bg) = color(p.background) {
        v.panel_fill = bg;
        v.window_fill = bg;
        v.extreme_bg_color = bg
    }
    v.override_text_color = color(p.text);
    if let Some(accent) = color(p.accent) {
        v.hyperlink_color = accent;
        v.selection.stroke.color = accent;
        v.selection.bg_fill = accent.gamma_multiply(0.20)
    }
    v
}
