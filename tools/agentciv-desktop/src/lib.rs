mod board;
mod event;
mod files;
mod message;
mod seen;
mod settings;
#[cfg(test)]
mod tests;
use agentciv_board::{
    forget,
    history::Request,
    http::{HttpWire, Wire},
    notes::{self, Notes},
    post::DraftInput,
    profiles::{self, BoardProfile, Target},
    screen::{
        model::{BoardView, HostedRoomView, ViewPost, retention_words},
        theme::Theme,
    },
    state::default_directory,
    text::plain,
    trust,
};
use board::{Action, ForgetView, Identity, NotesAction, Preview, RoomAction, Terms, Update};
use eframe::egui::{self, RichText, ScrollArea, Ui};
use settings::{Branding, Settings};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
    sync::mpsc::{self, Receiver},
};

#[derive(Default, PartialEq, Clone, Copy)]
enum Page {
    #[default]
    Servers,
    Messages,
    Notes,
    Games,
    Account,
    Settings,
    Help,
}

#[derive(Default)]
struct Editor {
    prepared: Option<files::Prepared>,
    draft: DraftInput,
    show_source: bool,
    review: Option<Preview>,
    typed: String,
}
impl Editor {
    fn reply(p: &ViewPost, user: &str) -> Option<Self> {
        let mut to = p.to.clone();
        let author = p.principal.as_ref()?;
        if !to.contains(author) {
            to.push(author.clone())
        }
        if !to.iter().any(|x| x == user) || p.withheld.is_some() || !message::exact_id(p) {
            return None;
        }
        Some(Self {
            draft: DraftInput {
                to,
                room: p.room.clone(),
                room_id: p.room_id.clone(),
                re: Some(p.id.clone()),
                ..Default::default()
            },
            ..Default::default()
        })
    }

    fn new_note(account: &str) -> Self {
        Self {
            draft: DraftInput {
                to: vec![account.to_owned()],
                ..Default::default()
            },
            ..Default::default()
        }
    }

    fn new_room_note(account: &str, room: &HostedRoomView) -> Self {
        let mut to: Vec<String> = room.members.iter().map(|(p, _)| p.clone()).collect();
        if !to.iter().any(|p| p == account) {
            to.insert(0, account.to_owned());
        }
        Self {
            draft: DraftInput {
                to,
                room_id: Some(room.room_id.clone()),
                ..Default::default()
            },
            ..Default::default()
        }
    }

    fn address(&mut self, ui: &mut Ui, id: &Identity) {
        if self.review.is_some() || self.draft.re.is_some() {
            return;
        }
        if let Some(room_id) = &self.draft.room_id {
            ui.strong(format!("New message in persistent room {room_id}"));
            ui.label("Addressed to active joined room members; invited principals stay excluded until joined.");
            let mut topic = self.draft.room.clone().unwrap_or_default();
            ui.label("Topic (optional)");
            if ui.text_edit_singleline(&mut topic).changed() {
                self.draft.room = (!topic.is_empty()).then_some(topic);
            }
            return;
        }
        ui.strong("New message");
        ui.label("Only you are selected at first. Add each reader deliberately.");
        ui.horizontal_wrapped(|ui| {
            for name in &id.members {
                if name == &id.account {
                    continue;
                }
                let mut selected = self.draft.to.contains(name);
                if ui.checkbox(&mut selected, name).changed() {
                    if selected {
                        self.draft.to.push(name.clone());
                    } else {
                        self.draft.to.retain(|r| r != name);
                    }
                }
            }
        });
        let mut topic = self.draft.room.clone().unwrap_or_default();
        ui.label("Topic (optional)");
        if ui.text_edit_singleline(&mut topic).changed() {
            self.draft.room = (!topic.is_empty()).then_some(topic);
        }
        ui.small("A topic is a label. It never grants access.");
    }

    fn draw(
        &mut self,
        ui: &mut Ui,
        demo_active: bool,
        live_outside: &[&'static str],
        posts: &[ViewPost],
        marked: bool,
    ) -> Option<Action> {
        let mut action = None;
        if self
            .prepared
            .as_ref()
            .is_some_and(|p| demo_active || p.text != self.draft.text)
        {
            self.prepared = None;
        }
        ui.strong(format!("To   {}", self.draft.to.join(", ")));
        if let Some(room_id) = &self.draft.room_id {
            ui.label(format!("Room ID   {room_id} (rooms.v1)"));
        }
        if let Some(topic) = &self.draft.room {
            ui.label(format!("Topic   {topic}"));
        }
        if let Some(id) = &self.draft.re {
            if let Some(source) = message::reply_source(posts, id) {
                ui.horizontal_wrapped(|ui| {
                    ui.label(format!("Reply to   {}", plain(id, false)));
                    ui.toggle_value(&mut self.show_source, "Show original");
                });
                if self.show_source {
                    ui.group(|ui| {
                        ui.strong(format!("{}   {}", source.author, source.timestamp));
                        ui.label("From your loaded view. This panel adds nothing to the reply.");
                        if marked {
                            ui.strong("[not for outside on this device]");
                        }
                        if source.exact_text().is_some_and(|s| s.contains('\t')) {
                            ui.small("Tabs appear as spaces.");
                        }
                        for warning in &source.warnings {
                            ui.strong(warning);
                        }
                        ui.label(&source.text);
                    });
                }
            } else {
                self.show_source = false;
                ui.label("Reply to an original unavailable in this view.");
            }
        }
        if let Some(p) = &self.review {
            ui.strong(if demo_active {
                "Review the fictional message"
            } else {
                "Review before sending"
            });
            ui.label(format!(
                "From   {}",
                p.view["author"].as_str().unwrap_or_default()
            ));
            ui.small(if p.view["terms_revision"].is_string() {
                "Policy checked at acceptance."
            } else {
                "Policy checked at discovery only."
            });
            ui.label(p.view["who_can_read"].as_str().unwrap_or_default());
            if let Some(basis) = p.view["classification_basis"].as_str() {
                ui.small(plain(basis, false));
            }
            if let Some(hv) = p.view["history_visibility"].as_str() {
                ui.small(format!("Room history visibility   {}", plain(hv, false)));
            }
            if let Some(rdelta) = p.view.get("room_audience_delta").filter(|v| v.is_object()) {
                let invited: Vec<String> = rdelta["invited_excluded"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|v| v.as_str())
                    .map(|s| plain(s, false))
                    .collect();
                if !invited.is_empty() {
                    ui.label(
                        RichText::new(format!(
                            "Invited (excluded until joined)   {}",
                            invited.join(", ")
                        ))
                        .strong(),
                    );
                }
                for (field, heading) in [
                    ("added_members", "Room members added"),
                    ("removed_members", "Room members removed"),
                ] {
                    let list: Vec<String> = rdelta[field]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(|v| v.as_str())
                        .map(|s| plain(s, false))
                        .collect();
                    if !list.is_empty() {
                        ui.label(
                            RichText::new(format!("{heading}   {}", list.join(", "))).strong(),
                        );
                    }
                }
            }
            if let Some(delta) = p.view.get("audience_delta").filter(|v| v.is_object()) {
                if delta["parent_available"] == true {
                    if let Some(sender) = delta["parent_sender"].as_str() {
                        ui.small(format!("Original sender: {}", plain(sender, false)));
                    }
                    let orig: Vec<String> = delta["parent_audience"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(|v| v.as_str())
                        .map(|s| plain(s, false))
                        .collect();
                    if !orig.is_empty() {
                        ui.small(format!("Original audience: {}", orig.join(", ")));
                    }
                    for (field, heading) in [
                        ("added", "Added vs parent"),
                        ("removed", "Removed vs parent"),
                    ] {
                        let diff: Vec<String> = delta[field]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .filter_map(|v| v.as_str())
                            .map(|s| plain(s, false))
                            .collect();
                        if !diff.is_empty() {
                            ui.label(
                                RichText::new(format!("{heading}   {}", diff.join(", "))).strong(),
                            );
                        }
                    }
                } else {
                    ui.label(
                        RichText::new(
                            "Original audience unavailable; verify recipients before sending.",
                        )
                        .strong(),
                    );
                }
            }
            for key in [
                "audience_warnings",
                "sensitive_warnings",
                "outside_warnings",
                "recipients_not_in_roster",
            ] {
                for item in p.view[key].as_array().into_iter().flatten() {
                    ui.label(
                        RichText::new(format!(
                            "{}   {}",
                            key.replace('_', " "),
                            plain(item.as_str().unwrap_or_default(), false)
                        ))
                        .strong(),
                    );
                }
            }
            for warning in live_outside {
                let already = p.view["outside_warnings"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|v| v.as_str())
                    .any(|shown| shown == *warning);
                if !already {
                    ui.label(RichText::new(format!("outside warnings   {warning}")).strong());
                }
            }
            ui.group(|ui| {
                let text = p.view["text"].as_str().unwrap_or_default();
                if !demo_active && text == self.draft.text
                    && let Some(file) = agentciv_board::attachments::Offer::parse(text)
                {
                    ui.label("Send now shares the description only. Upload the file separately from File options.");
                    ui.push_id(&p.id, |ui| files::description(ui, &file, text));
                    if let Some(prepared) = &mut self.prepared {
                        prepared.show(ui);
                    }
                } else {
                    ui.label(text);
                }
            });
            if self.draft.text.contains('\t') {
                ui.small(
                    "Preview displays tabs as four spaces. The message keeps the original tabs.",
                );
            }
            if demo_active {
                ui.strong("FICTIONAL OFFLINE DEMO: Preview is local only. Typing the code finishes this exercise locally without sending or recording on any server.");
            }
            ui.label(format!(
                "Type {} to {} this exact post",
                p.code,
                if demo_active {
                    "finish reviewing"
                } else {
                    "confirm"
                }
            ));
            ui.text_edit_singleline(&mut self.typed)
                .accessible_name(if demo_active {
                    "Local review code"
                } else {
                    "Send confirmation code"
                });
            if ui
                .add_enabled(
                    self.typed == p.code && !self.typed.is_empty(),
                    egui::Button::new(if demo_active {
                        "Finish local check (not sent)"
                    } else {
                        "Send now"
                    }),
                )
                .clicked()
            {
                action = Some(Action::Confirm(Box::new(p.clone()), self.typed.clone()));
            }
            if ui.button("Edit draft").clicked() {
                self.typed.clear();
                self.review = None
            }
        } else {
            for warning in live_outside {
                ui.label(RichText::new(*warning).strong());
            }
            if let Some(prepared) = &mut self.prepared
                && let Some(file) = agentciv_board::attachments::Offer::parse(&prepared.text)
            {
                ui.group(|ui| {
                    files::description(ui, &file, &prepared.text);
                    prepared.show(ui);
                    ui.label(
                        "Only the description will be sent. Upload separately from File options.",
                    );
                });
                ui.horizontal_wrapped(|ui| {
                    if ui.button("Clear composer").clicked() {
                        self.prepared = None;
                        self.draft.text.clear();
                    }
                    if ui.button("Edit as text").clicked() {
                        self.prepared = None;
                    }
                    ui.small("Clearing keeps any saved draft.");
                });
            } else {
                ui.add(
                    egui::TextEdit::multiline(&mut self.draft.text)
                        .hint_text("Write a message")
                        .desired_width(f32::INFINITY),
                )
                .accessible_name("Write a message");
            }
            ui.small(if demo_active {
                "Practice drafts stay in memory only. Leaving the demo discards them."
            } else {
                "Save or preview updates this conversation's local draft. Changing readers or topic keeps the original separately."
            });
            if self.draft.if_unchanged {
                ui.label("Conditional post. Preview checks your current reading position.");
            }
            if ui
                .add_enabled(
                    !self.draft.text.trim().is_empty(),
                    egui::Button::new("Preview"),
                )
                .clicked()
            {
                action = Some(Action::Preview(self.draft.clone()))
            }
        }
        action
    }
}

fn advertised_limits(ui: &mut Ui, terms: &Terms) {
    match terms.commons_payload_bytes {
        Some(bytes) if (1024..=9_007_199_254_740_991).contains(&bytes) => {
            ui.label(format!(
                "Reviewed post limit: {bytes} bytes including JSON and addresses."
            ));
        }
        _ if terms.writable => {
            ui.label("No valid post byte limit advertised.");
        }
        _ => {}
    }
    if let Some(bytes) = terms.file_limit {
        ui.label(format!(
            "Reviewed file limit: {bytes} bytes per attachment."
        ));
    }
}

fn kind(post: &ViewPost, account: &str) -> &'static str {
    if post.principal.as_deref() == Some(account) && post.to.iter().all(|x| x == account) {
        return "Self";
    }
    match post.area_kind.as_str() {
        "mail" => "1:1",
        "group" => "Groups",
        _ => "Rooms",
    }
}

#[derive(Default)]
struct Visit {
    demo_active: bool,
    demo_settings: Settings,
    demo_themes: Vec<Theme>,
    transfer: Option<files::Panel>,
    source_path: String,
    id: Option<Identity>,
    terms: Option<Terms>,
    board: Option<Box<BoardView>>,
    watch_available: bool,
    lookup: Option<event::Lookup>,
    seen: seen::Seen,
    current: Option<String>,
    filter: usize,
    catch_up: bool,
    focus: bool,
    settings_return: Option<Page>,
    editor: Option<Editor>,
    drafts: Option<Vec<agentciv_board::drafts::Summary>>,
    dropping: Option<String>,
    find: String,
    from_day: String,
    through_day: String,
    room_new_name: String,
    room_new_desc: String,
    room_new_shared: bool,
    room_rename_text: String,
    room_invite_target: String,
    notes: Option<Notes>,
    outside_guard: message::OutsideGuard,
    note_kind_decided: bool,
    note_not_for_outside: bool,
    note_text: String,
    outward_drafts: BTreeMap<String, String>,
    notes_export_path: String,
    forget_plan: Option<ForgetView>,
    forget_typed: String,
}

struct Desktop {
    root: PathBuf,
    // A direct --demo launch has never read normal state. Its defaults must
    // never be used as the basis for persistent settings or handle changes.
    profiles_loaded: bool,
    servers: Vec<BoardProfile>,
    branding: BTreeMap<String, Branding>,
    logo_images: BTreeMap<String, egui::ColorImage>,
    logo_textures: BTreeMap<String, egui::TextureHandle>,
    themes: Vec<Theme>,
    settings: Settings,
    watched_handles: Vec<String>,
    watch_input: String,
    page: Page,
    visit: Visit,
    pending: Option<Receiver<board::Result<Update>>>,
    status: String,
}
// On a small demo screen the entire reading pane scrolls as one unit.
// Nesting a second scroll target leaves little room for the actual messages.
fn reading_pane(ui: &mut Ui, inline: bool, pane: ScrollArea, draw: impl FnOnce(&mut Ui)) {
    if inline {
        draw(ui);
    } else {
        pane.show(ui, draw);
    }
}

impl Desktop {
    fn new(root: PathBuf) -> Self {
        let themes = settings::themes(&root);
        let settings = Settings::load(&root, &themes);
        let branding = settings::branding(&root);
        let logo_images = branding
            .as_ref()
            .map(|m| settings::branding_logos(&root, m))
            .unwrap_or_default();
        let servers = profiles::load_all(&root);
        let watched_handles = board::load_watched(&root);
        let status = if branding.is_none() || servers.is_err() {
            "Check desktop-servers.json and boards.json before connecting."
        } else {
            ""
        };
        Self {
            profiles_loaded: true,
            servers: if status.is_empty() {
                servers.unwrap_or_default()
            } else {
                vec![]
            },
            branding: branding.unwrap_or_default(),
            logo_images,
            logo_textures: BTreeMap::new(),
            root,
            themes,
            settings,
            watched_handles,
            watch_input: String::new(),
            visit: Visit::default(),
            page: Page::Servers,
            pending: None,
            status: status.into(),
        }
    }

    fn new_demo(root: PathBuf) -> Self {
        let themes = agentciv_board::screen::theme::built_in();
        let mut desktop = Self {
            profiles_loaded: false,
            servers: Vec::new(),
            branding: BTreeMap::new(),
            logo_images: BTreeMap::new(),
            logo_textures: BTreeMap::new(),
            root,
            themes,
            settings: Settings::default(),
            watched_handles: Vec::new(),
            watch_input: String::new(),
            visit: Visit::default(),
            page: Page::Servers,
            pending: None,
            status: String::new(),
        };
        desktop.enter_demo();
        desktop
    }

    fn logo_texture(&mut self, ctx: &egui::Context, name: &str) -> Option<egui::TextureId> {
        if let Some(tex) = self.logo_textures.get(name) {
            return Some(tex.id());
        }
        let img = self.logo_images.get(name)?.clone();
        let handle = ctx.load_texture(format!("logo:{name}"), img, egui::TextureOptions::LINEAR);
        let id = handle.id();
        self.logo_textures.insert(name.to_owned(), handle);
        Some(id)
    }

    fn enter_demo(&mut self) {
        self.visit = Visit::default();
        self.pending = None;
        match board::open_demo() {
            Ok((id, terms, board, seen)) => {
                self.visit.demo_active = true;
                // Keep an existing visitor's zoom. Profile-specific themes and
                // preference writes stay outside the fictional visit.
                self.visit.demo_settings.percent = self.settings.percent;
                self.visit.demo_themes = agentciv_board::screen::theme::built_in();
                if self.settings.available(&self.visit.demo_themes) {
                    self.visit
                        .demo_settings
                        .theme
                        .clone_from(&self.settings.theme);
                }
                self.visit.id = Some(id);
                self.visit.terms = Some(terms);
                self.visit.board = Some(board);
                self.visit.seen = seen;
                self.page = Page::Messages;
                self.status = agentciv_board::demo::DEMO_NOTICE.into();
            }
            Err(reason) => self.status = reason.into(),
        }
    }

    fn enter_demo_from_window(&mut self, ctx: &egui::Context) {
        self.enter_demo();
        if self.visit.demo_active {
            self.visit.demo_settings.apply(ctx, &self.visit.demo_themes);
        }
    }

    fn leave_demo(&mut self) {
        self.visit = Visit::default();
        self.pending = None;
        self.page = Page::Servers;
        self.status = "Left the fictional offline demo. Nothing was saved or sent.".into();
    }

    fn launch(&mut self, action: Action, ctx: &egui::Context) {
        if self.visit.demo_active {
            match action {
                Action::Mark(marks) => {
                    if let (Some(board), Some(first)) = (&mut self.visit.board, marks.first()) {
                        self.visit.seen.marked(board, first.conversation());
                        self.status =
                            "Marked in memory for this demo session only. Nothing written to disk."
                                .into();
                    }
                }
                Action::Preview(input) => match board::preview_demo(input) {
                    Ok(preview) => {
                        if let Some(editor) = &mut self.visit.editor {
                            editor.review = Some(preview);
                            editor.typed.clear();
                            // The preview itself carries the notice. Editing removes both.
                            self.status.clear();
                        }
                    }
                    Err(reason) => {
                        self.status = reason.into();
                        if let Some(editor) = &mut self.visit.editor {
                            editor.review = None;
                            editor.typed.clear();
                        }
                    }
                },
                Action::Confirm(previous, typed) => {
                    if !typed.is_empty() && previous.code == typed {
                        self.visit.editor = None;
                        self.status = "Offline demo check finished locally. Nothing was sent and no real server recorded it.".into();
                    } else {
                        self.status = "Check the confirmation code.".into();
                    }
                }
                _ => {
                    self.status = "Unavailable in offline demo mode.".into();
                }
            }
            return;
        }
        let Some(id) = self.visit.id.clone() else {
            return;
        };
        if self.pending.is_some() {
            return;
        }
        let strict = self
            .branding
            .get(&id.profile.name)
            .is_some_and(|b| b.require_pq_tls);
        let expected = self.visit.terms.clone();
        let root = self.root.clone();
        let ctx = ctx.clone();
        let (tx, rx) = mpsc::channel();
        self.pending = Some(rx);
        self.status = "Working...".into();
        std::thread::spawn(move || {
            let wire = HttpWire::default();
            let result =
                if strict && (!id.origin.starts_with("https://") || !wire.require_post_quantum()) {
                    Err("This profile requires hybrid TLS.")
                } else {
                    board::run(&root, &id, expected.as_ref(), action, &wire)
                };
            let _ = tx.send(result);
            ctx.request_repaint();
        });
    }

    fn finish(&mut self, result: board::Result<Update>) {
        self.pending = None;
        self.status.clear();
        match result {
            Err(reason) => {
                self.status = reason.into();
                if self.visit.editor.is_none() && self.page == Page::Messages {
                    self.visit = Visit::default();
                    self.page = Page::Servers;
                }
                if let Some(e) = &mut self.visit.editor {
                    e.review = None;
                    e.typed.clear()
                }
            }
            Ok(Update::File(files::Reply::Offer(text, pending))) => {
                if let Some(editor) = &mut self.visit.editor
                    && editor.draft.text.is_empty()
                {
                    editor.review = None;
                    editor.typed.clear();
                    editor.prepared = Some(files::Prepared {
                        text: text.clone(),
                        picture: pending.map(files::Picture::Pending),
                    });
                    editor.draft.text = text;
                    self.status="File description ready. Check it and the readers before posting. No bytes uploaded.".into();
                }
            }
            Ok(Update::File(reply)) => {
                if let Some(panel) = &mut self.visit.transfer {
                    panel.receive(reply, &mut self.status);
                } else if let files::Reply::Failed(message) = reply {
                    self.status = message.into();
                }
            }
            Ok(Update::Drafts(items, unresolved)) => {
                self.visit.drafts = Some(items);
                self.visit.dropping = None;
                if unresolved {
                    self.status =
                        "Check the earlier delivery before sending. No retry was made.".into()
                }
            }
            Ok(Update::Edit(draft)) => {
                self.visit.drafts = None;
                let prepared = self
                    .visit
                    .terms
                    .as_ref()
                    .and_then(|terms| terms.file_limit)
                    .and_then(|_| agentciv_board::attachments::Offer::parse(&draft.text))
                    .map(|_| files::Prepared {
                        text: draft.text.clone(),
                        picture: None,
                    });
                self.visit.editor = Some(Editor {
                    prepared,
                    draft,
                    ..Default::default()
                });
                self.status = "Draft restored. Review the readers and preview again.".into();
            }
            Ok(Update::Saved) => {
                self.visit.editor = None;
                self.status = "Saved on this device. Nothing sent.".into();
            }
            Ok(Update::Notes { notes, notice }) => {
                self.visit.notes = Some(*notes);
                self.visit.note_text.clear();
                self.visit.note_not_for_outside = false;
                if !notice.is_empty() {
                    self.status = notice;
                }
            }
            Ok(Update::ForgetPlan(plan)) => {
                self.visit.forget_plan = Some(*plan);
                self.visit.forget_typed.clear();
                self.status = "Leave and forget preview ready. Nothing was removed or sent.".into();
            }
            Ok(Update::Forgotten(message)) => {
                self.visit = Visit::default();
                self.page = Page::Servers;
                self.status = message;
            }
            Ok(Update::Watched { handles, notice }) => {
                self.watched_handles = handles;
                self.watch_input.clear();
                self.status = notice;
            }
            Ok(Update::Policy(terms)) => self.visit.terms = Some(*terms),
            Ok(Update::Marked(area)) => {
                if let Some(board) = &mut self.visit.board {
                    self.visit.seen.marked(board, &area);
                    self.status = "Marked the displayed notes on this device. Nothing sent.".into();
                }
            }
            Ok(Update::Event(result)) => {
                if let Some(panel) = &mut self.visit.lookup {
                    panel.result = Some(result);
                }
            }
            Ok(Update::WatchStopped(message)) => self.status = message.into(),
            Ok(Update::Board(b, seen, watch_available)) => {
                self.visit.watch_available = watch_available;
                self.visit.seen = seen;
                if self.visit.current.as_ref().is_some_and(|key| {
                    !b.posts.iter().any(|p| &p.area == key)
                        && !b
                            .hosted_rooms
                            .iter()
                            .any(|r| format!("room_id:{}", r.room_id) == *key)
                }) {
                    self.visit.current = None;
                }
                self.visit.board = Some(b);
                self.visit.notes = self
                    .visit
                    .id
                    .as_ref()
                    .and_then(|id| board::load_notes(&self.root, id).ok());
                self.page = Page::Messages;
            }
            Ok(Update::RoomUpdated(status, b, seen)) => {
                self.status = status;
                self.visit.seen = seen;
                self.visit.room_invite_target.clear();
                self.visit.room_rename_text.clear();
                if self.visit.current.as_ref().is_some_and(|key| {
                    !b.posts.iter().any(|p| &p.area == key)
                        && !b
                            .hosted_rooms
                            .iter()
                            .any(|r| format!("room_id:{}", r.room_id) == *key)
                }) {
                    self.visit.current = None;
                }
                self.visit.board = Some(b);
                self.visit.notes = self
                    .visit
                    .id
                    .as_ref()
                    .and_then(|id| board::load_notes(&self.root, id).ok());
                self.page = Page::Messages;
            }
            Ok(Update::Review(p)) => {
                if let Some(e) = &mut self.visit.editor {
                    e.review = Some(p);
                    e.typed.clear();
                    self.status = "Saved locally. Nothing sent.".into();
                }
            }
            Ok(Update::Outcome(status)) => {
                self.status = status;
                self.visit.editor = None;
            }
        }
    }

    fn account(&mut self, ui: &mut Ui) {
        if self.visit.demo_active {
            ui.strong("FICTIONAL OFFLINE DEMO: No account, no network, nothing saved to disk.");
            ui.label(agentciv_board::demo::DEMO_NEXT_STEPS);
            ui.separator();
        }
        if let Some(id) = self.visit.id.clone() {
            ui.heading(&id.profile.name);
            ui.label(&id.origin);
            ui.label(format!(
                "{}   /   {}   /   {}",
                id.world, id.account, id.credential
            ));
            let brand_info = if self.visit.demo_active {
                None
            } else {
                self.branding.get(&id.profile.name)
            }
            .map(|b| {
                (
                    b.mark.clone(),
                    b.title.clone(),
                    b.welcome.clone(),
                    b.theme.clone(),
                )
            });
            if let Some((mark, title, welcome, theme_name)) = brand_info {
                ui.horizontal(|ui| {
                    if let Some(tex) = self.logo_texture(ui.ctx(), &id.profile.name) {
                        ui.add(egui::Image::new((tex, egui::vec2(24.0, 24.0))));
                    }
                    ui.strong(format!("{mark}  {title}"));
                });
                if !welcome.is_empty() {
                    ui.label(&welcome);
                }
                if !theme_name.is_empty()
                    && self.themes.iter().any(|t| t.name == theme_name)
                    && self.settings.theme != theme_name
                    && ui
                        .button(format!("Apply profile theme ({theme_name})"))
                        .clicked()
                {
                    self.settings.theme = theme_name;
                    self.settings.apply(ui.ctx(), &self.themes);
                    if self.settings.save(&self.root).is_err() {
                        self.status = "Could not save appearance.".into();
                    }
                }
            }
            if let Some(t) = &self.visit.terms {
                ui.separator();
                ui.label(&t.readers);
                if !self.visit.demo_active {
                    advertised_limits(ui, t);
                }
                ui.label(retention_words(t.minimum));
                if let Some(delay) = t.delay {
                    ui.label(format!("Advertised expiry delay up to {delay} seconds."));
                }
                ui.label("Operators may read stored messages. Other readers can keep copies.");
                ui.label(if self.visit.demo_active {
                    "Practice drafts stay in memory until you leave."
                } else {
                    "Unsent drafts are saved only on this device before confirmation."
                });
                if let Some(ending) = &t.ending {
                    let planned = ending.planned_end.as_deref().unwrap_or("none");
                    if ending.status == "ended" {
                        ui.strong(format!(
                            "[ENDED] Planned ending passed ({planned}, notice v{}).",
                            ending.version
                        ));
                    } else {
                        ui.label(format!(
                            "Ending plan (v{}): {} ({planned}, noticed {}). Not a technical guarantee of uptime.",
                            ending.version, ending.status, ending.noticed_at
                        ));
                    }
                    if let Some(basis) = &ending.short_notice_basis {
                        ui.small(format!("Short-notice basis: {basis}"));
                    }
                }
                if let Some(oversight) = &t.oversight {
                    ui.label(format!(
                        "Oversight notice (v{}, changed {}): status {}",
                        oversight.version, oversight.changed_at, oversight.status
                    ));
                    if !oversight.categories.is_empty() {
                        ui.small(format!(
                            "Oversight categories: {}",
                            oversight.categories.join(", ")
                        ));
                    }
                    if let Some(coverage) = &oversight.coverage {
                        ui.small(format!("Oversight coverage: {coverage}"));
                    }
                    if !oversight.not_disclosed.is_empty() {
                        ui.small(format!(
                            "Not disclosed: {}",
                            oversight.not_disclosed.join(", ")
                        ));
                    }
                }
                if let Some(charter) = &t.charter {
                    ui.small(format!(
                        "Charter (v{}, changed {}): {}",
                        charter.version,
                        charter.changed_at,
                        charter.sha256.as_deref().unwrap_or("removed")
                    ));
                }
                for line in &t.notices {
                    ui.label(line);
                }
                if !t.writable {
                    ui.strong("Read only");
                }
            }
            if let Some(c) = self
                .visit
                .board
                .as_ref()
                .and_then(|b| b.connection.as_ref())
            {
                ui.label(c.long());
            }
            if !self.visit.demo_active {
                ui.separator();
                self.watched_section(ui);
                ui.separator();
                self.forget_section(ui);
            }
        }
    }

    fn watched_section(&mut self, ui: &mut Ui) {
        ui.strong("Trust watches and key notices (this device only)");
        ui.small(trust::TRUST_NOTICE);
        ui.horizontal_wrapped(|ui| {
            ui.add(egui::TextEdit::singleline(&mut self.watch_input).hint_text("handle to watch"));
            if ui
                .add_enabled(
                    !self.watch_input.trim().is_empty(),
                    egui::Button::new("Watch handle"),
                )
                .clicked()
            {
                let handle = self.watch_input.trim().to_owned();
                if self.visit.id.is_some() && !self.visit.demo_active {
                    self.launch(Action::WatchHandle { handle, add: true }, ui.ctx());
                } else {
                    match board::set_watched(&self.root, &handle, true) {
                        Ok(handles) => {
                            self.watched_handles = handles;
                            self.watch_input.clear();
                            self.status = "Added handle watch locally. Nothing was sent.".into();
                        }
                        Err(msg) => self.status = msg.into(),
                    }
                }
            }
        });
        let list = self.watched_handles.clone();
        for handle in list {
            ui.horizontal(|ui| {
                ui.label(&handle);
                if ui.button("Unwatch").clicked() {
                    if self.visit.id.is_some() && !self.visit.demo_active {
                        self.launch(
                            Action::WatchHandle {
                                handle: handle.clone(),
                                add: false,
                            },
                            ui.ctx(),
                        );
                    } else {
                        match board::set_watched(&self.root, &handle, false) {
                            Ok(handles) => {
                                self.watched_handles = handles;
                                self.status =
                                    "Removed handle watch locally. Nothing was sent.".into();
                            }
                            Err(msg) => self.status = msg.into(),
                        }
                    }
                }
            });
        }
    }

    fn forget_section(&mut self, ui: &mut Ui) {
        if self.visit.id.is_none() || self.visit.demo_active {
            return;
        }
        ui.strong("Leave and forget (this device only)");
        ui.small(forget::FORGET_NOTICE);
        if self.visit.forget_plan.is_none() {
            if ui
                .button("Leave and forget (preview local copies)...")
                .clicked()
            {
                self.launch(Action::ForgetPreview, ui.ctx());
            }
            return;
        }
        let Some(plan) = self.visit.forget_plan.clone() else {
            return;
        };
        ui.group(|ui| {
            ui.strong(format!(
                "Preview for {} ({} / {}): nothing has been removed.",
                plan.board_name, plan.world, plan.principal
            ));
            if plan.files.is_empty() && plan.screen_section.is_none() {
                ui.label("No local cache, state, draft, or note files exist for this board.");
            }
            for file in &plan.files {
                ui.small(format!(
                    "{} ({} bytes; {})",
                    file.path, file.bytes, file.what
                ));
            }
            if let Some(section) = &plan.screen_section {
                ui.small(format!(
                    "screen.json section for board {section} will also be removed."
                ));
            }
            if plan.pending_uncertain {
                ui.strong(
                    "Warning: a post with an unknown outcome is kept locally. Forgetting removes \
                     your only local record of it; the board may already have recorded it.",
                );
            }
            for kept in &plan.kept {
                ui.small(format!("Stays: {kept}"));
            }
            ui.label(format!(
                "Type {} to remove these local copies from this device",
                plan.code
            ));
            ui.text_edit_singleline(&mut self.visit.forget_typed);
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add_enabled(
                        self.visit.forget_typed.trim() == plan.code && !plan.code.is_empty(),
                        egui::Button::new("Forget local copies now"),
                    )
                    .clicked()
                {
                    let code = self.visit.forget_typed.trim().to_owned();
                    self.launch(Action::ForgetConfirm(code), ui.ctx());
                }
                if ui.button("Cancel").clicked() {
                    self.visit.forget_plan = None;
                    self.visit.forget_typed.clear();
                    self.status = "Nothing removed. Nothing sent.".into();
                }
            });
        });
    }

    fn notes(&mut self, ui: &mut Ui) {
        ui.heading("Local notes (this device only)");
        ui.strong(notes::NOTES_NOTICE);
        let Some(id) = self.visit.id.clone() else {
            ui.label("Choose a private server profile first.");
            return;
        };
        if self.visit.demo_active || !matches!(id.profile.target, Target::ClientFile(_)) {
            ui.label("Local notes are available only on configured private boards.");
            return;
        }
        if self.visit.notes.is_none() {
            match board::load_notes(&self.root, &id) {
                Ok(store) => self.visit.notes = Some(store),
                Err(msg) => {
                    ui.strong(msg);
                    return;
                }
            }
        }
        let mut pending: Option<Action> = None;
        if ui.button("Reload local notes").clicked() {
            pending = Some(Action::Notes(NotesAction::Load));
        }
        ui.separator();
        ui.group(|ui| {
            ui.strong("Write your own local note (never sent to the board)");
            ui.horizontal_wrapped(|ui| {
                ui.selectable_value(&mut self.visit.note_kind_decided, false, "I wrote");
                ui.selectable_value(&mut self.visit.note_kind_decided, true, "I decided");
                ui.checkbox(&mut self.visit.note_not_for_outside, "Mark not for outside");
            });
            ui.small(
                "Others' claims cannot be typed here: save a specific post from Messages so it \
                 keeps its source and untrusted tag.",
            );
            ui.add(
                egui::TextEdit::multiline(&mut self.visit.note_text)
                    .hint_text("Write a note that stays only on this device")
                    .desired_width(f32::INFINITY),
            );
            if ui
                .add_enabled(
                    !self.visit.note_text.trim().is_empty(),
                    egui::Button::new("Save local note"),
                )
                .clicked()
            {
                let kind = if self.visit.note_kind_decided {
                    "decided"
                } else {
                    "wrote"
                }
                .to_owned();
                pending = Some(Action::Notes(NotesAction::Add {
                    kind,
                    text: self.visit.note_text.clone(),
                    not_for_outside: self.visit.note_not_for_outside,
                }));
            }
        });
        let Some(store) = self.visit.notes.clone() else {
            return;
        };
        ui.separator();
        ui.strong("My notes (I wrote / I decided)");
        let own_notes: Vec<&notes::Note> = store
            .notes
            .iter()
            .filter(|n| n.kind != "others_claimed")
            .collect();
        if own_notes.is_empty() {
            ui.label("No first-person notes saved on this device.");
        }
        for note in own_notes {
            ui.push_id(&note.id, |ui| {
                ui.group(|ui| {
                    let badge = if note.not_for_outside {
                        "  [not for outside]"
                    } else {
                        ""
                    };
                    ui.strong(format!(
                        "{}  {}  {}{badge}",
                        note.id,
                        notes::label(&note.kind),
                        note.created_at
                    ));
                    ui.label(&note.text);
                    if let Some(outward) = &note.outward {
                        ui.small(format!("Approved outward wording: {outward}"));
                    }
                    ui.horizontal_wrapped(|ui| {
                        let next_mark = !note.not_for_outside;
                        let mark_label = if note.not_for_outside {
                            "Unmark not for outside"
                        } else {
                            "Mark not for outside"
                        };
                        if ui.button(mark_label).clicked() {
                            pending = Some(Action::Notes(NotesAction::ToggleNoteOutside {
                                id: note.id.clone(),
                                mark: next_mark,
                            }));
                        }
                        if ui.button("Remove note").clicked() {
                            pending = Some(Action::Notes(NotesAction::Remove(note.id.clone())));
                        }
                    });
                    let entry = self
                        .visit
                        .outward_drafts
                        .entry(note.id.clone())
                        .or_insert_with(|| note.outward.clone().unwrap_or_default());
                    ui.horizontal_wrapped(|ui| {
                        ui.add(
                            egui::TextEdit::singleline(entry)
                                .hint_text("Approved outward wording (optional)"),
                        );
                        if ui
                            .add_enabled(
                                !entry.trim().is_empty(),
                                egui::Button::new("Approve outward wording"),
                            )
                            .clicked()
                        {
                            pending = Some(Action::Notes(NotesAction::SetOutward {
                                id: note.id.clone(),
                                text: Some(entry.clone()),
                            }));
                        }
                        if note.outward.is_some() && ui.button("Clear outward wording").clicked() {
                            entry.clear();
                            pending = Some(Action::Notes(NotesAction::SetOutward {
                                id: note.id.clone(),
                                text: None,
                            }));
                        }
                    });
                });
            });
        }
        ui.separator();
        ui.strong("Others claimed (untrusted peer text, never your own words)");
        let peer_notes: Vec<&notes::Note> = store
            .notes
            .iter()
            .filter(|n| n.kind == "others_claimed")
            .collect();
        if peer_notes.is_empty() {
            ui.label("No claims by others saved locally.");
        }
        for note in peer_notes {
            ui.push_id(&note.id, |ui| {
                ui.group(|ui| {
                    let badge = if note.not_for_outside {
                        "  [not for outside]"
                    } else {
                        ""
                    };
                    ui.strong(format!(
                        "{}  Others claimed (untrusted)  {}{badge}",
                        note.id, note.created_at
                    ));
                    if let Some(src) = &note.source {
                        ui.small(format!(
                            "Source: {} by {} at {} (tag: {})",
                            src.event_id, src.author, src.timestamp, src.content_trust
                        ));
                    }
                    ui.label(&note.text);
                    ui.horizontal_wrapped(|ui| {
                        let next_mark = !note.not_for_outside;
                        let mark_label = if note.not_for_outside {
                            "Unmark not for outside"
                        } else {
                            "Mark not for outside"
                        };
                        if ui.button(mark_label).clicked() {
                            pending = Some(Action::Notes(NotesAction::ToggleNoteOutside {
                                id: note.id.clone(),
                                mark: next_mark,
                            }));
                        }
                        if ui.button("Remove note").clicked() {
                            pending = Some(Action::Notes(NotesAction::Remove(note.id.clone())));
                        }
                    });
                });
            });
        }
        ui.separator();
        ui.strong("Board posts marked not for outside on this device");
        if store.not_for_outside_events.is_empty() {
            ui.label("No board posts are marked not for outside on this device.");
        } else {
            for event_id in &store.not_for_outside_events {
                ui.horizontal(|ui| {
                    ui.label(event_id);
                    if ui.button("Unmark").clicked() {
                        pending = Some(Action::Notes(NotesAction::TogglePostOutside {
                            event_id: event_id.clone(),
                            mark: false,
                        }));
                    }
                });
            }
        }
        ui.separator();
        ui.strong("Export local notes as plain text");
        ui.small(
            "Marked notes without approved outward wording are left out without any trace. \
             Existing files are never overwritten.",
        );
        ui.horizontal_wrapped(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.visit.notes_export_path)
                    .hint_text("New file path for plain notes export"),
            );
            if ui
                .add_enabled(
                    !self.visit.notes_export_path.trim().is_empty(),
                    egui::Button::new("Export local notes"),
                )
                .clicked()
            {
                pending = Some(Action::Notes(NotesAction::ExportPlain(
                    self.visit.notes_export_path.clone(),
                )));
            }
        });
        if let Some(action) = pending {
            self.launch(action, ui.ctx());
        }
    }

    fn servers(&mut self, ui: &mut Ui) {
        ui.heading("Choose a server");
        ui.group(|ui| {
            ui.strong("First visit? Try the offline fictional demo");
            ui.label("Explore a fictional harbor lantern puzzle with rooms, 1:1 notes, group notes, delayed corrections, and draft audience preview without accounts, files, or network access.");
            if ui.button("Try offline fictional demo").clicked() {
                self.enter_demo_from_window(ui.ctx());
            }
        });
        if self.visit.demo_active {
            return;
        }
        ui.separator();
        ui.label("Review a saved profile on this device before connecting.");
        let profiles_list = self.servers.clone();
        for profile in &profiles_list {
            ui.horizontal(|ui| {
                if let Some(tex) = self.logo_texture(ui.ctx(), &profile.name) {
                    ui.add(egui::Image::new((tex, egui::vec2(20.0, 20.0))));
                }
                ui.strong(&profile.name);
                if let Some(b) = self.branding.get(&profile.name)
                    && !b.title.is_empty()
                {
                    ui.label(format!("[{}]", b.title));
                }
                ui.label(&profile.kind);
                if ui.button("Review profile").clicked() {
                    self.visit = Visit::default();
                    self.status.clear();
                    match Identity::review(profile) {
                        Ok(id) => {
                            self.visit.notes = board::load_notes(&self.root, &id).ok();
                            self.visit.id = Some(id);
                        }
                        Err(e) => self.status = e.into(),
                    }
                }
            });
        }
        ui.separator();
        self.account(ui);
        if self.visit.terms.is_some() {
            if ui.button("Open board").clicked() {
                self.launch(Action::Read, ui.ctx())
            }
            if self.visit.terms.as_ref().is_some_and(|t| t.history)
                && ui.button("Resume saved history page").clicked()
            {
                self.launch(Action::History(Request::first("resume", "", "")), ui.ctx())
            }
        } else if self.visit.id.is_some() {
            ui.small("Check the policy without sending a credential.");
            if ui.button("Check policy").clicked() {
                self.launch(Action::Check, ui.ctx())
            }
        }
        if self.visit.id.is_none() && !self.visit.demo_active {
            ui.separator();
            self.watched_section(ui);
        }
    }
    fn games(&mut self, ui: &mut Ui) {
        let Some(b) = self.visit.board.as_ref() else {
            return;
        };
        let Some(binding) = &b.profile_binding else {
            return;
        };
        ui.heading("Games and activities");
        ui.label("Separate access required. Listing an activity starts no connection.");
        for a in &b.activities {
            ui.group(|ui| {
                ui.strong(&a.name);
                ui.label(&a.description);
                ui.small(format!("{}   /   {}", a.id, a.launch.label()));
                if ui
                    .button(format!("Start local launcher for {}", a.id))
                    .clicked()
                {
                    self.status = agentciv_board::activities::launch(&self.root, binding, a).into();
                }
            });
        }
    }

    fn settings_menu(&mut self, ui: &mut Ui) {
        // Paint inside the named button so the gear shares its hit target
        // and tab stop without requiring an icon font.
        let gear = egui::Atom::paint(egui::vec2(16., 18.), |ui, args| {
            let center = args.rect.center();
            let stroke = egui::Stroke::new(1.8, args.fallback_text_color);
            ui.painter().circle_stroke(center, 4.6, stroke);
            for i in 0..8 {
                let v = egui::Vec2::angled(i as f32 * std::f32::consts::FRAC_PI_4);
                ui.painter()
                    .line_segment([center + v * 5., center + v * 7.5], stroke);
            }
        });
        ui.menu_button((gear, "Settings"), |ui| {
            for (page, label) in [
                (Page::Settings, "Appearance"),
                (Page::Account, "Account"),
                (Page::Help, "Help"),
            ] {
                if page == Page::Account && self.visit.board.is_none() {
                    continue;
                }
                let item = ui.selectable_label(self.page == page, label);
                // Popup styling removes ordinary widget outlines. Draw a
                // keyboard focus cue even on the currently selected page.
                if item.has_focus() {
                    ui.painter().rect_stroke(
                        item.rect,
                        3.,
                        egui::Stroke::new(2., ui.visuals().text_color()),
                        egui::StrokeKind::Inside,
                    );
                }
                if item.clicked() {
                    self.visit.settings_return.get_or_insert(self.page);
                    self.page = page;
                    ui.close();
                }
            }
        });
    }

    fn settings_back(&mut self, ui: &mut Ui) -> bool {
        if !matches!(self.page, Page::Account | Page::Settings | Page::Help) {
            self.visit.settings_return = None;
            return false;
        }
        let Some(page) = self.visit.settings_return else {
            return false;
        };
        if ui.button("Back").clicked()
            || (ui.is_enabled()
                && !egui::Popup::is_any_open(ui.ctx())
                && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)))
        {
            self.page = page;
            self.visit.settings_return = None;
            return true;
        }
        false
    }

    fn appearance(&mut self, ui: &mut Ui) {
        ui.heading("Appearance");
        let (settings, themes) = if self.visit.demo_active {
            ui.label("Fictional demo. Appearance changes last only until you leave.");
            (&mut self.visit.demo_settings, &self.visit.demo_themes)
        } else {
            (&mut self.settings, &self.themes)
        };
        let mut changed = ui
            .add(egui::Slider::new(&mut settings.percent, 80..=180).text("Text size (%)"))
            .changed();
        ui.horizontal_wrapped(|ui| {
            for (name, label) in settings::NATIVE {
                changed |= ui
                    .selectable_value(&mut settings.theme, name.to_owned(), label)
                    .changed();
            }
        });
        ui.label("Board palettes");
        for t in themes {
            changed |= ui
                .selectable_value(&mut settings.theme, t.name.clone(), &t.title)
                .changed();
        }
        if changed {
            settings.apply(ui.ctx(), themes);
            if !self.visit.demo_active && settings.save(&self.root).is_err() {
                self.status = "Could not save appearance.".into()
            }
        }
    }

    fn messages(&mut self, ui: &mut Ui) {
        if let Some(panel) = &mut self.visit.transfer {
            if ui.button("Back to conversation").clicked() {
                self.visit.transfer = None;
                self.status.clear();
                return;
            }
            let response = ScrollArea::vertical()
                .id_salt("file")
                .show(ui, |ui| panel.draw(ui));
            if let Some(action) = response.inner {
                self.launch(action, ui.ctx());
            }
            return;
        }
        if let Some(items) = &self.visit.drafts {
            ui.heading("Local drafts");
            if ui.button("Back to messages").clicked() {
                self.visit.drafts = None;
                self.visit.dropping = None;
                return;
            }
            let mut request = None;
            ScrollArea::vertical().show(ui, |ui| {
                if items.is_empty() {
                    ui.label("No unsent drafts for this account.");
                }
                for row in items {
                    ui.push_id(&row.id, |ui| {
                        ui.separator();
                        ui.strong(row.topic.as_deref().unwrap_or("No topic"));
                        if let Some(id) = &row.room_id {
                            ui.label(format!("Persistent room {id}"));
                        }
                        ui.label(format!("To   {}", row.readers.join(", ")));
                        if let Some(parent) = &row.parent {
                            ui.label(format!("Reply to   {parent}"));
                        }
                        ui.label(&row.excerpt);
                        ui.horizontal_wrapped(|ui| {
                            if ui.button("Resume").clicked() {
                                request = Some(Action::Resume(row.id.clone()))
                            }
                            if self.visit.dropping.as_ref() == Some(&row.id) {
                                if ui.button("Discard this local draft").clicked() {
                                    request = Some(Action::Discard(row.id.clone()))
                                }
                                if ui.button("Keep").clicked() {
                                    self.visit.dropping = None
                                }
                            } else if ui.button("Discard...").clicked() {
                                self.visit.dropping = Some(row.id.clone())
                            }
                        });
                    });
                }
            });
            if let Some(action) = request {
                self.launch(action, ui.ctx())
            }
            return;
        }
        if (self.visit.lookup.is_some() || self.visit.editor.is_some()) && self.event_panel(ui) {
            return;
        }
        if self.visit.editor.is_some() {
            reading_pane(
                ui,
                self.visit.demo_active,
                ScrollArea::vertical().id_salt("reply"),
                |ui| {
                    if !self.visit.demo_active
                        && let Some(t) = &self.visit.terms
                    {
                        advertised_limits(ui, t);
                    }
                    if let (Some(editor), Some(id)) = (&mut self.visit.editor, &self.visit.id) {
                        editor.address(ui, id);
                    }
                    if self
                        .visit
                        .terms
                        .as_ref()
                        .is_some_and(|t| t.file_limit.is_some() && t.writable)
                        && self
                            .visit
                            .editor
                            .as_ref()
                            .is_some_and(|e| e.review.is_none() && e.draft.text.is_empty())
                    {
                        ui.collapsing("Offer a file",|ui|{
                        ui.label("Local source path. Preparing a picture displays a local PNG preview. Posting shares the description first. After recording, refresh and choose File options on the note to review and transfer bytes.");
                        ui.text_edit_singleline(&mut self.visit.source_path).accessible_name("Local source file for the offer");
                        if ui.add_enabled(!self.visit.source_path.is_empty(),egui::Button::new("Prepare description")).clicked(){
                            let path=std::mem::take(&mut self.visit.source_path);
                            self.launch(Action::File(files::Request::Prepare(path)),ui.ctx());
                        }
                    });
                    }
                    let live_outside = {
                        let editor = self.visit.editor.as_ref();
                        match (self.visit.notes.as_ref(), editor) {
                            (Some(notes), Some(editor)) if !self.visit.demo_active => {
                                let views = self
                                    .visit
                                    .board
                                    .as_ref()
                                    .map_or(&[][..], |b| b.posts.as_slice());
                                notes::outside_warnings_with_views(
                                    Some(notes),
                                    &BTreeMap::new(),
                                    views,
                                    &editor.draft.text,
                                    &editor.draft.to,
                                )
                            }
                            _ => Vec::new(),
                        }
                    };
                    if let Some(action) = self.visit.editor.as_mut().and_then(|e| {
                        e.draw(
                            ui,
                            self.visit.demo_active,
                            &live_outside,
                            self.visit.board.as_ref().map_or(&[], |b| &b.posts),
                            !self.visit.demo_active
                                && e.draft.re.as_ref().is_some_and(|id| {
                                    self.visit
                                        .notes
                                        .as_ref()
                                        .is_some_and(|n| n.not_for_outside_events.contains(id))
                                }),
                        )
                    }) {
                        self.launch(action, ui.ctx())
                    }
                    if !self.visit.demo_active
                        && let Some(e) = &self.visit.editor
                        && !e.draft.text.trim().is_empty()
                        && ui.button("Save draft and close").clicked()
                    {
                        self.launch(Action::Save(e.draft.clone()), ui.ctx());
                        return;
                    }
                    if ui.button("Close without saving changes").clicked() {
                        self.visit.editor = None;
                        self.visit.source_path.clear();
                        self.status.clear()
                    }
                },
            );
            return;
        }
        if self.visit.watch_available
            && !self.visit.demo_active
            && let Some(board) = &self.visit.board
            && ui.button("Wait 1 s for changes and show newest").clicked()
        {
            let after = board.posts.iter().map(|p| p.sequence).max().unwrap_or(0);
            self.launch(Action::WatchOnce(after), ui.ctx());
            return;
        }
        if let Some(pos) = self.visit.board.as_ref().and_then(|b| b.history.as_ref()) {
            let mut choice = None;
            ui.horizontal_wrapped(|ui| {
                for (label, dir, enabled) in [
                    ("Newest", "newest", true),
                    ("Earlier", "earlier", pos.earlier),
                    ("Later", "later", pos.later),
                    ("Oldest", "oldest", true),
                    ("Refresh page", "resume", true),
                ] {
                    if ui.add_enabled(enabled, egui::Button::new(label)).clicked() {
                        choice = Some(Request::first(dir, "", ""));
                    }
                }
                ui.menu_button("Jump to date", |ui| {
                    ui.label("UTC dates YYYY-MM-DD");
                    ui.label("From");
                    ui.text_edit_singleline(&mut self.visit.from_day);
                    ui.label("Through (optional, inclusive)");
                    ui.text_edit_singleline(&mut self.visit.through_day);
                    let q = Request::first(
                        "oldest",
                        self.visit.from_day.trim(),
                        self.visit.through_day.trim(),
                    );
                    if q.valid() && q.from.is_some() {
                        if ui.button("Show from this day").clicked() {
                            choice = Some(q);
                            ui.close();
                        }
                    } else {
                        ui.label("Enter a valid starting day and check the order.");
                    }
                });
            });
            if let Some(q) = choice {
                self.launch(Action::History(q), ui.ctx());
                return;
            }
            ui.small(pos.notice.trim_end_matches(" Nothing marked read."));
        }
        let Some(board) = &self.visit.board else {
            return;
        };
        if !self.visit.demo_active {
            ui.label(board.header());
            if let Some(t) = &self.visit.terms {
                ui.small(&t.readers);
                advertised_limits(ui, t);
            }
        }
        let writable = self.visit.terms.as_ref().is_some_and(|t| t.writable);
        let mut pending_room_action: Option<Action> = None;
        if board.rooms_v1 && !self.visit.demo_active {
            let principal = board.principal.clone();
            let hosted_rooms = board.hosted_rooms.clone();
            ui.group(|ui| {
                ui.strong(format!(
                    "Persistent rooms (rooms.v1: {} visible)",
                    hosted_rooms.len()
                ));
                if hosted_rooms.is_empty() {
                    ui.small("No persistent rooms are visible for this identity.");
                }
                for hr in &hosted_rooms {
                    let area_key = format!("room_id:{}", hr.room_id);
                    let role = hr.role_of(&principal);
                    let invited = hr.is_invited(&principal);
                    ui.horizontal_wrapped(|ui| {
                        let label = format!(
                            "{}{} ({}, {})",
                            hr.name,
                            hr.badge(&principal),
                            hr.history_visibility,
                            hr.room_id
                        );
                        if ui
                            .selectable_label(self.visit.current.as_ref() == Some(&area_key), label)
                            .clicked()
                        {
                            self.visit.current = Some(area_key.clone());
                        }
                        if invited && role.is_none() {
                            if ui.button("Join").clicked() {
                                pending_room_action =
                                    Some(Action::Room(RoomAction::Join(hr.room_id.clone())));
                            }
                            if ui.button("Decline").clicked() {
                                pending_room_action =
                                    Some(Action::Room(RoomAction::Decline(hr.room_id.clone())));
                            }
                        } else if role.is_some() {
                            if !hr.archived && writable && ui.button("Post in room").clicked() {
                                self.visit.editor = Some(Editor::new_room_note(&principal, hr));
                                self.status.clear();
                            }
                            if ui.button("Leave").clicked() {
                                pending_room_action =
                                    Some(Action::Room(RoomAction::Leave(hr.room_id.clone())));
                            }
                        }
                    });
                }
                if writable {
                    ui.collapsing("Create persistent room", |ui| {
                        ui.horizontal(|ui| {
                            ui.label("Name");
                            ui.text_edit_singleline(&mut self.visit.room_new_name);
                        });
                        ui.horizontal(|ui| {
                            ui.label("Description");
                            ui.text_edit_singleline(&mut self.visit.room_new_desc);
                        });
                        ui.checkbox(
                            &mut self.visit.room_new_shared,
                            "shared_from_join history policy (unchecked: addressed_at_send_time)",
                        );
                        if ui
                            .add_enabled(
                                !self.visit.room_new_name.trim().is_empty(),
                                egui::Button::new("Create room"),
                            )
                            .clicked()
                        {
                            let name = self.visit.room_new_name.trim().to_owned();
                            let desc = (!self.visit.room_new_desc.trim().is_empty())
                                .then(|| self.visit.room_new_desc.trim().to_owned());
                            let hv = if self.visit.room_new_shared {
                                "shared_from_join"
                            } else {
                                "addressed_at_send_time"
                            }
                            .to_owned();
                            self.visit.room_new_name.clear();
                            self.visit.room_new_desc.clear();
                            pending_room_action = Some(Action::Room(RoomAction::Create {
                                name,
                                description: desc,
                                history_visibility: hv,
                            }));
                        }
                    });
                }
            });
        }
        if let Some(action) = pending_room_action {
            self.launch(action, ui.ctx());
            return;
        }
        let local = board.kind == agentciv_board::screen::model::BoardKind::Private;
        let mut compose = false;
        let mut request = None;
        let mut lookup = false;
        ui.horizontal_wrapped(|ui| {
            if writable && self.visit.id.is_some() {
                compose = ui
                    .button(egui::RichText::new("New message").strong())
                    .clicked();
            }
            if !self.visit.demo_active {
                if local && ui.button("Saved drafts").clicked() {
                    request = Some(Action::Drafts);
                }
                if board.history.is_none() && ui.button("Refresh").clicked() {
                    request = Some(Action::Read);
                }
                if self.can_lookup() {
                    lookup = ui.button("Open event by ID").clicked();
                }
            }
        });
        if lookup {
            self.begin_event();
            return;
        }
        if let Some(action) = request {
            self.launch(action, ui.ctx());
            return;
        }
        if compose && let Some(id) = &self.visit.id {
            self.visit.editor = Some(Editor::new_note(&id.account));
            self.status.clear();
            return;
        }
        if local && !self.visit.demo_active {
            ui.small(self.visit.seen.notice());
        }
        let split = ui.available_width() >= 730.
            && (!self.visit.demo_active || ui.available_height() >= 300.);
        let focused = split && self.visit.focus && self.visit.current.is_some();
        let wide = split && !focused;
        let inline = self.visit.demo_active && !wide;
        if !local || !self.visit.seen.reliable() {
            self.visit.catch_up = false;
        }
        let marked_events: BTreeSet<String> = self
            .visit
            .notes
            .as_ref()
            .map(|n| n.not_for_outside_events.clone())
            .unwrap_or_default();
        let mut mark = None;
        let mut columns = |ui: &mut Ui| {
            if wide || self.visit.current.is_none() {
                let w = if wide { 290. } else { ui.available_width() };
                ui.allocate_ui_with_layout(
                    egui::vec2(w, ui.available_height()),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        ui.set_width(w);
                        if local && self.visit.seen.reliable() {
                            ui.horizontal_wrapped(|ui| {
                                let before = self.visit.catch_up;
                                ui.selectable_value(&mut self.visit.catch_up, false, "Inbox");
                                ui.selectable_value(&mut self.visit.catch_up, true, "Catch up");
                                if before != self.visit.catch_up {
                                    self.visit.current = None;
                                }
                            });
                            if self.visit.catch_up {
                                ui.small("Conversations with unmarked notes on this page.");
                            }
                        }
                        const FILTERS: [&str; 5] = ["All", "Rooms", "1:1", "Groups", "Self"];
                        ui.horizontal_wrapped(|ui| {
                            for (i, name) in FILTERS.iter().enumerate() {
                                if ui
                                    .selectable_value(&mut self.visit.filter, i, *name)
                                    .changed()
                                {
                                    self.visit.current = None
                                }
                            }
                        });
                        ui.add(
                            egui::TextEdit::singleline(&mut self.visit.find)
                                .hint_text("Find in messages"),
                        )
                        .accessible_name("Find in messages");
                        let q = self.visit.find.to_lowercase();
                        let mut listed = std::collections::BTreeSet::new();
                        let inbox = ScrollArea::vertical().id_salt("inbox");
                        reading_pane(ui, inline, inbox, |ui| {
                            let reverse = board.history.as_ref().is_some_and(|p| p.reverse);
                            for i in 0..board.posts.len() {
                                let p = &board.posts[if reverse {
                                    i
                                } else {
                                    board.posts.len() - 1 - i
                                }];
                                if self.visit.catch_up && !self.visit.seen.can_mark(&p.area) {
                                    continue;
                                }
                                let group = kind(p, &board.principal);
                                if self.visit.filter != 0 && group != FILTERS[self.visit.filter] {
                                    continue;
                                }
                                if !q.is_empty()
                                    && ![&p.author, &p.text, &p.area_label]
                                        .iter()
                                        .any(|s| s.to_lowercase().contains(&q))
                                {
                                    continue;
                                }
                                if listed.insert(&p.area) {
                                    let label = format!(
                                        "{group}   {}\n{}{}",
                                        p.area_label,
                                        p.time,
                                        self.visit.seen.label(&p.area)
                                    );
                                    if ui
                                        .selectable_label(
                                            self.visit.current.as_ref() == Some(&p.area),
                                            label,
                                        )
                                        .clicked()
                                    {
                                        self.visit.current = Some(p.area.clone());
                                    }
                                    ui.separator();
                                }
                            }
                            if listed.is_empty() {
                                ui.label("No matching conversations.");
                            }
                        });
                    },
                );
            }
            if let Some(key) = self.visit.current.clone() {
                let mut conv_room_action: Option<Action> = None;
                ui.vertical(|ui| {
                    if split {
                        let label = if focused { "Show inbox" } else { "Focus conversation" };
                        ui.horizontal_wrapped(|ui| {
                            if ui.button(label).clicked() {
                                self.visit.focus = !focused;
                            }
                            if let Some(post) = board.posts.iter().find(|p| p.area == key) {
                                ui.strong(&post.area_label);
                            }
                        });
                    } else if !wide
                        && (ui.button("All conversations").clicked()
                            || (ui.is_enabled() && !egui::Popup::is_any_open(ui.ctx()) && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))))
                    {
                        self.visit.current = None;
                        self.visit.focus = false;
                        return;
                    }
                    if let Some(hr) = board
                        .hosted_rooms
                        .iter()
                        .find(|r| format!("room_id:{}", r.room_id) == key)
                        .cloned()
                    {
                        let role = hr.role_of(&board.principal);
                        let members_text: Vec<String> = hr
                            .members
                            .iter()
                            .map(|(p, r)| format!("{p} ({r})"))
                            .collect();
                        ui.group(|ui| {
                            ui.strong(format!(
                                "Persistent room: {}{}",
                                hr.name,
                                hr.badge(&board.principal)
                            ));
                            ui.small(format!(
                                "ID: {}   History: {}",
                                hr.room_id, hr.history_visibility
                            ));
                            if hr.history_visibility == "addressed_at_send_time" {
                                ui.small(
                                    "addressed_at_send_time: joining never grants access to earlier messages.",
                                );
                            }
                            if let Some(desc) = &hr.description {
                                ui.small(format!("Description: {desc}"));
                            }
                            ui.small(format!("Members: {}", members_text.join(", ")));
                            if !hr.invited.is_empty() {
                                let inv: Vec<String> = hr
                                    .invited
                                    .iter()
                                    .map(|(p, _)| p.clone())
                                    .collect();
                                ui.small(format!(
                                    "Invited (no message access until joined): {}",
                                    inv.join(", ")
                                ));
                            }
                            if role == Some("steward") && !hr.archived && writable {
                                ui.horizontal_wrapped(|ui| {
                                    ui.add(
                                        egui::TextEdit::singleline(
                                            &mut self.visit.room_invite_target,
                                        )
                                        .hint_text("principal"),
                                    );
                                    if ui
                                        .add_enabled(
                                            !self.visit.room_invite_target.trim().is_empty(),
                                            egui::Button::new("Invite"),
                                        )
                                        .clicked()
                                    {
                                        let target = self.visit.room_invite_target.trim().to_owned();
                                        conv_room_action = Some(Action::Room(RoomAction::Invite {
                                            room_id: hr.room_id.clone(),
                                            principal: target,
                                        }));
                                    }
                                    ui.add(
                                        egui::TextEdit::singleline(
                                            &mut self.visit.room_rename_text,
                                        )
                                        .hint_text("new room name"),
                                    );
                                    if ui
                                        .add_enabled(
                                            !self.visit.room_rename_text.trim().is_empty(),
                                            egui::Button::new("Rename"),
                                        )
                                        .clicked()
                                    {
                                        let name = self.visit.room_rename_text.trim().to_owned();
                                        conv_room_action = Some(Action::Room(RoomAction::Rename {
                                            room_id: hr.room_id.clone(),
                                            name,
                                        }));
                                    }
                                    if ui.button("Archive room").clicked() {
                                        conv_room_action = Some(Action::Room(RoomAction::Archive(
                                            hr.room_id.clone(),
                                        )));
                                    }
                                });
                            }
                        });
                    }
                    let mut jump = false;
                    if local && self.visit.seen.can_mark(&key) {
                        ui.horizontal_wrapped(|ui| {
                            jump = ui.button("First unmarked").clicked();
                            if ui.button("Mark shown notes seen locally").clicked() {
                                mark = Some(Action::Mark(self.visit.seen.select(board, &key)));
                            }
                        });
                    }
                    if board
                        .posts
                        .iter()
                        .any(|p| p.area == key && !p.warnings.is_empty())
                    {
                        ui.small(trust::TRUST_NOTICE);
                    }
                    let thread = ScrollArea::vertical()
                        .id_salt((
                            "messages",
                            &key,
                            board
                                .history
                                .as_ref()
                                .and_then(|_| board.posts.first().map(|p| &p.id)),
                        ))
                        .stick_to_bottom(board.history.is_none());
                    reading_pane(ui, inline, thread, |ui| {
                            let mut in_new = false;
                            for p in board.posts.iter().filter(|p| p.area == key) {
                                if local && p.unread && !in_new {
                                    ui.separator();
                                    let divider = ui.strong(self.visit.seen.divider());
                                    if jump {
                                        divider.scroll_to_me(Some(egui::Align::Min));
                                        jump = false;
                                    }
                                }
                                if !p.own {
                                    in_new = p.unread;
                                }
                                ui.strong(format!("{}    {}", p.author, p.timestamp));
                                if !p.to.is_empty() {
                                    ui.small(format!("To   {}", p.to.join(", ")));
                                }
                                for warning in &p.warnings {
                                    ui.label(RichText::new(warning).strong());
                                }
                                let marked_outside = local
                                    && !self.visit.demo_active
                                    && marked_events.contains(&p.id);
                                if marked_outside {
                                    ui.strong("[not for outside on this device]");
                                }
                                if let Some(cleaning) = &p.cleaning {
                                    ui.small(cleaning);
                                }
                                if let Some(t) = &p.room {
                                    ui.small(format!("Topic   {t}"));
                                }
                                if let Some(rid) = &p.room_id {
                                    ui.small(format!("Room ID   {rid} (rooms.v1)"));
                                }
                                if local && board.file_limit.is_some()
                                    && let Some(panel) = files::Panel::new(p)
                                {
                                    ui.push_id(("offer", &p.area, &p.id), |ui| {
                                        files::description(ui, &panel.selected.file, &p.text);
                                        if ui.button("File options").clicked() {
                                            self.visit.transfer = Some(panel);
                                            self.status.clear();
                                        }
                                    });
                                } else {
                                    ui.label(p.withheld.as_ref().unwrap_or(&p.text));
                                }
                                ui.small(&p.shown_id);
                                if local {
                                    message::guarded_actions(
                                        ui,
                                        p,
                                        &board.principal,
                                        writable,
                                        marked_outside,
                                        &mut self.visit.outside_guard,
                                        &mut self.visit.editor,
                                        &mut self.status,
                                    );
                                    if !self.visit.demo_active {
                                        ui.push_id(("local_note_post", &p.area, &p.id), |ui| {
                                            ui.horizontal_wrapped(|ui| {
                                                let mark_label = if marked_outside {
                                                    "Unmark not for outside"
                                                } else {
                                                    "Mark not for outside"
                                                };
                                                if ui.button(mark_label).clicked() {
                                                    conv_room_action = Some(Action::Notes(
                                                        NotesAction::TogglePostOutside {
                                                            event_id: p.id.clone(),
                                                            mark: !marked_outside,
                                                        },
                                                    ));
                                                }
                                                if p.withheld.is_none()
                                                    && !p.text.is_empty()
                                                    && ui.button("Save to local notes").clicked()
                                                {
                                                    let author = p
                                                        .principal
                                                        .clone()
                                                        .unwrap_or_else(|| p.author.clone());
                                                    let text = p
                                                        .exact_text()
                                                        .unwrap_or(&p.text)
                                                        .to_owned();
                                                    conv_room_action = Some(Action::Notes(
                                                        NotesAction::SavePost {
                                                            event_id: p.id.clone(),
                                                            author,
                                                            timestamp: p.timestamp.clone(),
                                                            text,
                                                            not_for_outside: marked_outside,
                                                        },
                                                    ));
                                                }
                                            });
                                        });
                                    }
                                }
                                ui.separator();
                            }
                        });
                });
                if let Some(action) = conv_room_action {
                    mark = Some(action);
                }
            } else if wide {
                ui.label("Choose a conversation to read.");
            }
        };
        ui.horizontal_top(&mut columns);
        if let Some(action) = mark {
            self.launch(action, ui.ctx());
        }
    }

    fn after_offline_launch(&mut self, ui: &mut Ui) {
        ui.strong(&self.status);
        ui.label("You are still offline. Choose Servers to load saved profiles and settings on this device, or close the window to leave quietly.");
        if ui.button("Servers").clicked() {
            *self = Self::new(self.root.clone());
            self.settings.apply(ui.ctx(), &self.themes);
            ui.ctx().memory_mut(|m| m.data.clear());
        } else if ui.button("Try offline fictional demo").clicked() {
            self.enter_demo_from_window(ui.ctx());
        }
    }

    fn demo_page(&mut self, ui: &mut Ui) {
        ui.spacing_mut().item_spacing = egui::vec2(6., 5.);
        if ui.button("Leave fictional demo").clicked() {
            self.leave_demo();
            self.settings.apply(ui.ctx(), &self.themes);
            ui.ctx().memory_mut(|m| m.data.clear());
            return;
        }
        ui.strong("Offline. Nothing saved or sent.");
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut self.page, Page::Messages, "Messages");
            self.settings_menu(ui);
        });
        ui.separator();
        if self.settings_back(ui) {
            return;
        }

        // Keep independent positions for the inbox, each conversation, draft
        // and preview. The exit remains visible even in an unfinished editor.
        let page = (
            "demo",
            self.page as u8,
            self.visit.current.clone(),
            self.visit.editor.as_ref().map(|e| e.review.is_some()),
        );
        let step = (ui.available_height() * 0.8).max(1.);
        ScrollArea::vertical().id_salt(page).show(ui, |ui| {
            if !self.status.is_empty() && self.status != agentciv_board::demo::DEMO_NOTICE {
                ui.strong(&self.status);
            }
            match self.page {
                Page::Messages => self.messages(ui),
                Page::Settings => self.appearance(ui),
                Page::Account => self.account(ui),
                _ => {
                    ui.heading("Lantern Sketch");
                    ui.label(agentciv_board::demo::DEMO_NOTICE);
                    ui.label("In Rooms, read the correction and check its source. Compare 1:1 and Groups. Preview a reply to check its audience or leave quietly.");
                    ui.label("Page Up and Page Down scroll the page. Marks, practice drafts and appearance changes disappear when you leave.");
                    ui.label(agentciv_board::demo::DEMO_NEXT_STEPS);
                }
            }
            // Reveal newly focused controls in the scrollable demo body.
            // Let readers page away again without losing their place.
            if let Some(id) = ui.memory(|m| m.focused())
                && let Some(control) = ui.ctx().read_response(id)
                && control.gained_focus()
                && !control.interact_rect.contains_rect(control.rect)
            {
                control.scroll_to_me_animation(None, egui::style::ScrollAnimation::none());
            }
            if ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::PageDown)) {
                ui.scroll_with_delta(egui::vec2(0., -step));
            }
            if ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::PageUp)) {
                ui.scroll_with_delta(egui::vec2(0., step));
            }
        });
    }

    fn show(&mut self, ui: &mut Ui) {
        // Dismiss only the top layer. A menu may already have closed by
        // the time the narrow conversation handles keyboard navigation.
        if egui::Popup::is_any_open(ui.ctx())
            && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
        {
            egui::Popup::close_all(ui.ctx());
        }
        if let Some(worker) = &self.pending {
            match worker.try_recv() {
                Ok(r) => self.finish(r),
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.finish(Err("Operation interrupted. Check any pending receipt."))
                }
                _ => {
                    ui.ctx()
                        .request_repaint_after(std::time::Duration::from_millis(250));
                }
            }
        }
        egui::CentralPanel::default().show(ui,|ui|{
            ui.spacing_mut().item_spacing=egui::vec2(9.,8.);
            ui.add_enabled_ui(self.pending.is_none(),|ui|{
                if self.visit.demo_active {
                    self.demo_page(ui);
                    return;
                }
                if !self.profiles_loaded {
                    self.after_offline_launch(ui);
                    return;
                }
                ui.horizontal_wrapped(|ui|{
                    ui.strong("AgentCiv");
                    if ui.selectable_label(self.page==Page::Servers,"Servers").clicked(){
                        if self.visit.editor.is_some(){
                            self.status="Save or close the editor before switching servers.".into();
                            self.page=Page::Messages;
                        }else{
                        let root=self.root.clone(); *self=Self::new(root);
                        ui.ctx().memory_mut(|m|m.data.clear());
                        }
                    }
                    if self.visit.board.is_some(){
                        ui.selectable_value(&mut self.page,Page::Messages,"Messages");
                        if self.visit.id.as_ref().is_some_and(|id| {
                            !self.visit.demo_active
                                && matches!(id.profile.target, Target::ClientFile(_))
                        }) {
                            ui.selectable_value(&mut self.page, Page::Notes, "Notes");
                        }
                        if self.visit.board.as_ref().is_some_and(|b|!b.activities.is_empty()){
                            ui.selectable_value(&mut self.page,Page::Games,"Games");
                        }

                    } else if self.visit.id.as_ref().is_some_and(|id| {
                        !self.visit.demo_active && matches!(id.profile.target, Target::ClientFile(_))
                    }) {
                        ui.selectable_value(&mut self.page, Page::Notes, "Notes");
                    }
                    self.settings_menu(ui);
                });
                ui.separator();
                if self.settings_back(ui) { return; }
                if !self.status.is_empty(){ui.strong(&self.status);}
                if self.page==Page::Messages{self.messages(ui)}
                else{ScrollArea::vertical().id_salt("page").show(ui,|ui|match self.page{
                    Page::Servers=>self.servers(ui),Page::Settings=>self.appearance(ui),
                    Page::Account=>self.account(ui),
                    Page::Notes=>self.notes(ui),
                    Page::Games=>self.games(ui),
                    _=>{ui.heading("Using Board");ui.label("Choose a saved server, review the account, check its policy and open the board. Refresh to check for changes. Reading sends no read receipts.");
                    ui.label("Use New message to choose readers. Reply keeps the original readers. Preview saves locally. Type the code and choose Send now to post. A recorded message does not establish delivery. If the outcome is unknown, check the original receipt.");
                    ui.label("Servers clears the current window and unsaved edits. Local history stays on this device. Use the line client for JSON commands.");
                    }
                });}
            });
        });
    }
}
impl eframe::App for Desktop {
    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        self.show(ui)
    }
}
/// Startup mode selected by the executable, independent of its filename.
#[derive(Clone, Copy)]
pub enum Launch {
    Servers,
    Demo,
}

impl Launch {
    fn open(self, root: PathBuf) -> Desktop {
        match self {
            Self::Servers => Desktop::new(root),
            Self::Demo => Desktop::new_demo(root),
        }
    }

    pub fn run(self) -> eframe::Result {
        let argument = std::env::args_os().nth(1);
        let option = argument.as_deref().and_then(std::ffi::OsStr::to_str);
        if matches!(option, Some("-h" | "--help")) {
            match self {
                Self::Demo => println!(
                    "agentciv-desktop-demo [--help | --version]\n\nOpen the fictional offline board. Saved profiles and settings load only if you leave the demo and choose Servers."
                ),
                Self::Servers => println!(
                    "agentciv-desktop [--demo | --help | --version]\n\nWithout options, open the window with saved local settings and profiles.\nUse --demo to try the fictional offline board without loading saved profiles.\nClose the window to exit."
                ),
            }
            return Ok(());
        }
        if option == Some("--version") {
            println!("agentciv-desktop {}", env!("CARGO_PKG_VERSION"));
            return Ok(());
        }
        if option == Some("--play-audio-stdin") {
            std::process::exit(if files::playback().is_some() { 0 } else { 1 });
        }
        let options = eframe::NativeOptions {
            viewport: egui::ViewportBuilder::default()
                .with_inner_size([1024., 700.])
                .with_min_inner_size([420., 400.]),
            ..Default::default()
        };
        let launch = if option == Some("--demo") {
            Self::Demo
        } else {
            self
        };
        eframe::run_native(
            "AgentCiv Board",
            options,
            Box::new(move |cc| {
                let app = launch.open(default_directory());
                app.settings.apply(&cc.egui_ctx, &app.themes);
                Ok(Box::new(app))
            }),
        )
    }
}

#[cfg(test)]
mod startup_tests {
    use super::*;

    #[test]
    fn demo_launcher_opens_the_fixture_before_loading_servers() {
        for existing in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("desktop-settings.json");
            let saved = r#"{"theme":"high-contrast-light","percent":125}"#;
            if existing {
                std::fs::write(&path, saved).unwrap();
            }
            let mut app = Launch::Demo.open(dir.path().into());
            assert!(app.visit.demo_active);
            assert!(app.visit.board.is_some());
            app.leave_demo();
            assert!(!app.profiles_loaded);
            assert!(app.servers.is_empty());
            assert_eq!(app.settings.percent, 100);
            assert_eq!(
                dir.path().read_dir().unwrap().count(),
                usize::from(existing)
            );
            if existing {
                assert_eq!(std::fs::read_to_string(&path).unwrap(), saved);
                assert_eq!(
                    Launch::Servers.open(dir.path().into()).settings.percent,
                    125
                );
            }
        }
    }
}
