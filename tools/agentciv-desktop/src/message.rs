//! Deliberate local actions on one displayed message.
use super::{Editor, Ui, ViewPost, egui};

pub(super) fn exact_id(post: &ViewPost) -> bool {
    !post.id.is_empty() && post.shown_id == post.id && !post.id.contains(agentciv_board::WITHHELD)
}

/// Resolve locally on each frame. Never keep a stale copy in a draft.
pub(super) fn reply_source<'a>(posts: &'a [ViewPost], id: &str) -> Option<&'a ViewPost> {
    let mut matches = posts.iter().filter(|p| p.id == id);
    let post = matches.next()?;
    if matches.next().is_some()
        || !exact_id(post)
        || post.exact_text().is_none()
        || post.principal.as_deref() != Some(post.author.as_str())
        || post.author.is_empty()
    {
        return None;
    }
    Some(post)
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

    pub(super) fn quote_guarded(
        post: &ViewPost,
        account: &str,
        marked_not_for_outside: bool,
        confirmed: bool,
    ) -> std::result::Result<Self, &'static str> {
        if marked_not_for_outside && !confirmed {
            return Err(
                "This post is marked not for outside on this device. Confirm before quoting it.",
            );
        }
        Self::quote(post, account).ok_or("The original source or audience cannot be preserved.")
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
        self.request_guarded(ctx, post, false, true)
    }

    pub(super) fn request_guarded(
        self,
        ctx: &egui::Context,
        post: &ViewPost,
        marked_not_for_outside: bool,
        confirmed: bool,
    ) -> &'static str {
        if marked_not_for_outside && !confirmed && !matches!(self, Self::Event) {
            return "Marked not for outside on this device. Confirm before copying text.";
        }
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

#[derive(Default)]
pub(super) struct OutsideGuard {
    pub(super) pending_quote: Option<String>,
    pub(super) pending_copy: Option<(String, CopyPart)>,
}

#[cfg(test)]
pub(super) fn actions(
    ui: &mut Ui,
    post: &ViewPost,
    account: &str,
    writable: bool,
    editor: &mut Option<Editor>,
    status: &mut String,
) {
    let mut guard = OutsideGuard::default();
    guarded_actions(
        ui, post, account, writable, false, &mut guard, editor, status,
    );
}

#[allow(clippy::too_many_arguments)]
pub(super) fn guarded_actions(
    ui: &mut Ui,
    post: &ViewPost,
    account: &str,
    writable: bool,
    marked_not_for_outside: bool,
    guard: &mut OutsideGuard,
    editor: &mut Option<Editor>,
    status: &mut String,
) {
    let exact = post.exact_text().is_some();
    ui.push_id((&post.area, &post.id), |ui| {
        ui.horizontal_wrapped(|ui| {
            if writable && post.withheld.is_none() {
                let reply = ui.add_enabled(exact_id(post), egui::Button::new("Reply")).clicked();
                let quote = ui.add_enabled(exact, egui::Button::new("Quote")).clicked();
                if reply {
                    *editor = Editor::reply(post, account);
                    *status = if editor.is_none() {
                        "The original source or audience cannot be preserved.".into()
                    } else {
                        String::new()
                    };
                } else if quote {
                    match Editor::quote_guarded(post, account, marked_not_for_outside, false) {
                        Ok(built) => {
                            *editor = Some(built);
                            *status = "Quoted text is inert. Check the source and readers.".into();
                        }
                        Err(reason) => {
                            guard.pending_quote = Some(post.id.clone());
                            *status = reason.into();
                        }
                    }
                }
            }
            ui.menu_button("Copy", |ui| {
                ui.label("Clipboard history and other applications may keep a copy.");
                if marked_not_for_outside {
                    ui.strong(
                        "Marked not for outside on this device. Copying text requires confirmation.",
                    );
                }
                for (label, part, allowed) in [
                    ("Copy text", CopyPart::Text, exact),
                    ("Copy event ID", CopyPart::Event, exact_id(post)),
                    (
                        "Copy with author and event ID",
                        CopyPart::Attributed,
                        exact,
                    ),
                ] {
                    if ui.add_enabled(allowed, egui::Button::new(label)).clicked() {
                        if marked_not_for_outside && !matches!(part, CopyPart::Event) {
                            guard.pending_copy = Some((post.id.clone(), part));
                            *status =
                                "Marked not for outside on this device. Confirm before copying text."
                                    .into();
                        } else {
                            *status = part.request(ui.ctx(), post).into();
                        }
                        ui.close();
                    }
                }
                if !exact {
                    ui.small("Exact text or attribution unavailable.");
                }
            });
        });
        if marked_not_for_outside && guard.pending_quote.as_deref() == Some(post.id.as_str()) {
            ui.group(|ui| {
                ui.strong(
                    "Marked not for outside on this device. Quoting may share outside the original readers.",
                );
                ui.horizontal_wrapped(|ui| {
                    if ui.button("Confirm Quote anyway").clicked() {
                        guard.pending_quote = None;
                        match Editor::quote_guarded(post, account, true, true) {
                            Ok(built) => {
                                *editor = Some(built);
                                *status =
                                    "Quoted marked text. Review readers carefully before sending."
                                        .into();
                            }
                            Err(reason) => *status = reason.into(),
                        }
                    }
                    if ui.button("Keep closed").clicked() {
                        guard.pending_quote = None;
                        status.clear();
                    }
                });
            });
        }
        if marked_not_for_outside
            && let Some((copy_id, part)) = &guard.pending_copy
            && copy_id == &post.id
        {
            let chosen = *part;
            ui.group(|ui| {
                ui.strong(
                    "Marked not for outside on this device. Copying writes to the system clipboard.",
                );
                ui.horizontal_wrapped(|ui| {
                    if ui.button("Confirm Copy text anyway").clicked() {
                        guard.pending_copy = None;
                        *status = chosen.request_guarded(ui.ctx(), post, true, true).into();
                    }
                    if ui.button("Do not copy").clicked() {
                        guard.pending_copy = None;
                        status.clear();
                    }
                });
            });
        }
    });
}
