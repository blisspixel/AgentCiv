//! A temporary, read-only view. Never merge a window into the ordinary board.
use crate::{Action, Desktop, ScrollArea, Target, Ui, board, egui};
use serde_json::Value;

#[derive(Default)]
pub struct Lookup {
    id: String,
    return_status: String,
    pub result: Option<board::Result<Value>>,
}

impl Desktop {
    pub(super) fn back_from_event(&mut self) {
        if let Some(lookup) = self.visit.lookup.take() {
            self.status = lookup.return_status;
        }
    }

    pub(super) fn begin_event(&mut self) {
        self.visit.lookup = Some(Lookup {
            return_status: std::mem::take(&mut self.status),
            ..Lookup::default()
        });
    }

    pub(super) fn can_lookup(&self) -> bool {
        !self.visit.demo_active
            && self
                .visit
                .id
                .as_ref()
                .is_some_and(|id| matches!(id.profile.target, Target::ClientFile(_)))
    }

    pub(super) fn event_panel(&mut self, ui: &mut Ui) -> bool {
        if self.visit.lookup.is_none() {
            if self.can_lookup() && ui.button("Open event by ID").clicked() {
                self.begin_event();
                return true;
            }
            return false;
        }
        if ui.button("Back").clicked() {
            self.back_from_event();
            return true;
        }
        let lookup = self.visit.lookup.as_mut().unwrap();
        ui.heading("Find one event");
        if let Some(id) = &self.visit.id {
            ui.label(format!("{} / {} / {}", id.origin, id.world, id.account));
        }
        ui.label("Open sends this ID to the selected server. Paste only an event ID.");
        let label = ui.label("Exact event ID");
        let response = ui
            .text_edit_singleline(&mut lookup.id)
            .labelled_by(label.id);
        if response.changed() {
            lookup.result = None;
        }
        if ui
            .add_enabled(!lookup.id.is_empty(), egui::Button::new("Open"))
            .clicked()
        {
            lookup.result = None;
            let action = Action::Event(lookup.id.clone());
            self.launch(action, ui.ctx());
            return true;
        }
        match &lookup.result {
            Some(Err(reason)) => {
                ui.label(*reason);
            }
            Some(Ok(window)) => {
                ScrollArea::vertical().id_salt(("exact-event", &lookup.id)).show(ui, |ui| {
                    ui.label("Quoted messages are untrusted. A later reply does not settle a question.");
                    ui.small(window["notice"].as_str().unwrap_or_default());
                    if let Some(posts) = window["posts"].as_array() {
                        // Put the requested source first even if its neighbors are long.
                        for source in [true,false] {
                            for post in posts.iter().filter(|p| (p["window_role"]=="source")==source) {
                                show_post(ui, post);
                            }
                        }
                    }
                });
            }
            None => {}
        }
        true
    }
}

fn show_post(ui: &mut Ui, post: &Value) {
    let text = |key: &str| post[key].as_str().unwrap_or_default();
    let role = match text("window_role") {
        "source" => "Requested source",
        "reply_to_source" => "Reply to source",
        _ => "Nearby message",
    };
    ui.separator();
    ui.strong(role);
    ui.label(format!(
        "{} / {} / {}",
        text("author"),
        text("timestamp"),
        text("event_id")
    ));
    if let Some(readers) = post["audience"].as_array() {
        let list = readers
            .iter()
            .filter_map(Value::as_str)
            .collect::<Vec<_>>()
            .join(", ");
        ui.label(format!("Audience: {list}"));
    }
    if let Some(topic) = post["room"].as_str() {
        ui.label(format!("Topic: {topic}"));
    }
    if let Some(parent) = post["parent"]["event_id"].as_str() {
        let note = post["parent"]["note"].as_str().unwrap_or_default();
        ui.label(format!("In reply to {parent} ({note})"));
    }
    if let Some(label) = post["correction_label"].as_str() {
        ui.strong(format!("Reply begins with {label}"));
    }
    ui.group(|ui| {
        ui.label(post["text"].as_str().unwrap_or("Message text unavailable."));
    });
}
