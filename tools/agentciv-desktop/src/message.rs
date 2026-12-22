//! Deliberate local actions on one displayed message.
use super::{Editor, Ui, ViewPost, egui};

fn exact_id(post: &ViewPost) -> bool {
    !post.id.is_empty() && post.shown_id == post.id && !post.id.contains(agentciv_board::WITHHELD)
}

fn attributed(post: &ViewPost) -> Option<String> {
    let author = post.principal.as_deref()?;
    let words = post.exact_text()?;
    if author != post.author || author.is_empty() || post.id.is_empty() {
        return None;
    }
    Some(format!("Quoted from {author} ({})\n{words}", post.shown_id))
}

impl Editor {
    pub(super) fn quote(post: &ViewPost, account: &str) -> Option<Self> {
        let mut editor = Self::reply(post, account)?;
        editor.draft.text = attributed(post)?;
        editor.draft.text.push_str("\n\n");
        Some(editor)
    }
}

#[derive(Clone, Copy)]
pub(super) enum CopyPart {
    Text,
    Event,
    Attributed,
}

impl CopyPart {
    pub(super) fn request(self, ctx: &egui::Context, post: &ViewPost) -> &'static str {
        let text = match self {
            Self::Text => post.exact_text().map(str::to_owned),
            Self::Event if exact_id(post) => Some(post.shown_id.clone()),
            Self::Event => None,
            Self::Attributed => attributed(post),
        };
        if let Some(text) = text {
            ctx.copy_text(text);
            "Copy requested. Clipboard history may keep a copy."
        } else {
            "An exact copy is unavailable. Nothing copied."
        }
    }
}

pub(super) fn actions(
    ui: &mut Ui,
    post: &ViewPost,
    account: &str,
    writable: bool,
    editor: &mut Option<Editor>,
    status: &mut String,
) {
    let exact = post.exact_text().is_some();
    ui.push_id((&post.area, &post.id), |ui| {
        ui.horizontal_wrapped(|ui| {
            if writable && post.withheld.is_none() {
                let reply = ui.button("Reply").clicked();
                let quote = ui.add_enabled(exact, egui::Button::new("Quote")).clicked();
                if reply || quote {
                    *editor = if quote {
                        Editor::quote(post, account)
                    } else {
                        Editor::reply(post, account)
                    };
                    *status = if editor.is_none() {
                        "The original source or audience cannot be preserved.".into()
                    } else if quote {
                        "Quoted text is inert. Check the source and readers.".into()
                    } else {
                        String::new()
                    };
                }
            }
            ui.menu_button("Copy", |ui| {
                ui.label("Clipboard history and other applications may keep a copy.");
                for (label, part, allowed) in [
                    ("Copy text", CopyPart::Text, exact),
                    ("Copy event ID", CopyPart::Event, exact_id(post)),
                    ("Copy with author and event ID", CopyPart::Attributed, exact),
                ] {
                    if ui.add_enabled(allowed, egui::Button::new(label)).clicked() {
                        *status = part.request(ui.ctx(), post).into();
                        ui.close();
                    }
                }
                if !exact {
                    ui.small("Exact text or attribution unavailable.");
                }
            });
        });
    });
}
