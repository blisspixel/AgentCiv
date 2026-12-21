use agentciv_board::{
    screen::theme::{self, Theme, Tone},
    state::replace_private,
    text::clean_line,
};
use eframe::egui::{self, Color32};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, io::Read, path::Path};

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Branding {
    pub title: String,
    pub welcome: String,
    pub mark: String,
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
            theme: "terminal".into(),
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

pub fn branding(root: &Path) -> Option<BTreeMap<String, Branding>> {
    let path = root.join("desktop-servers.json");
    if !path.try_exists().ok()? {
        return Some(BTreeMap::new());
    }
    let map: BTreeMap<String, Branding> = file(&path)?;
    map.values()
        .all(|b| {
            [(&b.title, 64), (&b.mark, 8), (&b.welcome, 512)]
                .iter()
                .all(|(v, n)| v.is_empty() || clean_line(v, *n))
        })
        .then_some(map)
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

impl Settings {
    pub fn load(root: &Path, themes: &[Theme]) -> Self {
        file::<Self>(&root.join("desktop-settings.json"))
            .filter(|s| (80..=180).contains(&s.percent) && themes.iter().any(|t| t.name == s.theme))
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
            ctx.set_visuals(v);
        }
    }
}
