//! Every transfer has its own button. No network or file access during layout.
use crate::{Action, ViewPost, board, egui};
use agentciv_board::{
    attachments::{self, Offer, SelectedOffer},
    session::Session,
};
use serde_json::Value;
use std::{
    io::{Cursor, Read, Write},
    path::Path,
    process::{Child, Command, Stdio},
    time::Duration,
};

pub enum Request {
    Prepare(String),
    Command(SelectedOffer, String, Vec<String>),
    Picture(SelectedOffer),
    Audio(SelectedOffer),
}
pub enum Reply {
    Offer(String, Option<egui::ColorImage>),
    Info(Value),
    Picture(egui::ColorImage),
    Sound(Vec<u8>),
    Failed(&'static str),
}
pub fn run(s: &mut Session, req: Request) -> Reply {
    try_request(s, req).unwrap_or_else(Reply::Failed)
}
const CHANGED: &str = "The file, sender or readers differ from the selected message. Go back and refresh before trying again.";

fn decode_picture(bytes: &[u8]) -> board::Result<egui::ColorImage> {
    let img = attachments::picture(bytes).ok_or("Cannot display this picture within limits.")?;
    let size = [img.width() as usize, img.height() as usize];
    Ok(egui::ColorImage::from_rgba_unmultiplied(size, &img))
}

fn try_request(s: &mut Session, req: Request) -> board::Result<Reply> {
    match req {
        Request::Prepare(path) => {
            let (file, bytes) = attachments::prepare_local(s, Path::new(&path))
                .map_err(|_| "Check the file, name, type and board size limit.")?;
            let picture = (file.media_type == "image/png")
                .then(|| decode_picture(&bytes))
                .transpose()?;
            Ok(Reply::Offer(file.text(), picture))
        }
        Request::Command(selected, verb, args) => selected
            .command(s, &verb, &args)
            .map(Reply::Info)
            .map_err(|e| match e.code {
                "offer_changed" => CHANGED,
                "attachment_full" => "File store full. Ordinary messages still work.",
                "transfer_unknown" => "Transfer interrupted. Check availability before retrying.",
                "file_changed" => "Review the file and its readers again.",
                _ => "Check access, availability, path and file type. The note remains separate.",
            }),
        Request::Picture(selected) => {
            if selected.file.media_type != "image/png" {
                return Err("Not a picture.");
            }
            let bytes = selected.download(s).map_err(|e| {
                if e.code == "offer_changed" {
                    CHANGED
                } else {
                    "Picture unavailable."
                }
            })?;
            decode_picture(&bytes).map(Reply::Picture)
        }
        Request::Audio(selected) => {
            if !matches!(
                selected.file.media_type.as_str(),
                "audio/mpeg" | "audio/wav"
            ) {
                return Err("Not audio.");
            }
            let bytes = selected.download(s).map_err(|e| {
                if e.code == "offer_changed" {
                    CHANGED
                } else {
                    "Audio unavailable."
                }
            })?;
            Ok(Reply::Sound(bytes))
        }
    }
}

// A separate native process gets only immutable bytes on stdin. No profile,
// credentials, URL, file path, or shell command comes from the attachment.
struct Player(Child);
impl Drop for Player {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
fn start(bytes: Vec<u8>) -> Option<Player> {
    let mut cmd = Command::new(std::env::current_exe().ok()?);
    cmd.env_clear();
    for name in [
        "SystemRoot",
        "WINDIR",
        "XDG_RUNTIME_DIR",
        "PULSE_SERVER",
        "TMPDIR",
        "HOME",
        "USERPROFILE",
    ] {
        if let Some(value) = std::env::var_os(name) {
            cmd.env(name, value);
        }
    }
    let mut player = Player(
        cmd.arg("--play-audio-stdin")
            .stdin(Stdio::piped())
            .stderr(Stdio::null())
            .stdout(Stdio::null())
            .spawn()
            .ok()?,
    );
    let mut input = player.0.stdin.take()?;
    std::thread::spawn(move || {
        let _ = input.write_all(&bytes);
    });
    Some(player)
}
pub fn playback() -> Option<()> {
    let mut data = Vec::new();
    std::io::stdin()
        .take(128 * 1024 * 1024 + 1)
        .read_to_end(&mut data)
        .ok()?;
    if data.is_empty() || data.len() > 128 * 1024 * 1024 {
        return None;
    }
    let source = rodio::Decoder::try_from(Cursor::new(data)).ok()?;
    let sink = rodio::DeviceSinkBuilder::open_default_sink().ok()?;
    queued_player(sink.mixer(), source).sleep_until_end();
    Some(())
}

fn queued_player(
    mixer: &rodio::mixer::Mixer,
    source: impl rodio::Source + Send + 'static,
) -> rodio::Player {
    // The mixer reads the first span's rate and channel count when adding
    // the queue. An empty queue would give it the wrong starting format.
    let (player, output) = rodio::Player::new();
    player.set_volume(0.2);
    player.append(source);
    mixer.add(output);
    player
}

#[test]
fn playback_resamples_the_first_mono_frames_at_the_source_rate() {
    use std::num::NonZero;

    let (mixer, output) =
        rodio::mixer::mixer(NonZero::new(2).unwrap(), NonZero::new(48_000).unwrap());
    // 16 positive frames at 8 kHz last 2 ms, or 96 frames at 48 kHz.
    let mut samples = vec![-0.5; 1024];
    samples[..16].fill(0.5);
    let source = rodio::buffer::SamplesBuffer::new(
        NonZero::new(1).unwrap(),
        NonZero::new(8_000).unwrap(),
        samples,
    );
    let _player = queued_player(&mixer, source);
    let rendered: Vec<_> = output.take(256).collect();
    assert_eq!(rendered.len(), 256);
    for (frame, pair) in rendered.as_chunks::<2>().0.iter().enumerate() {
        assert_eq!(pair[0], pair[1]);
        if frame < 90 {
            assert!(pair[0] > 0.0, "early transition at frame {frame}");
        } else if frame >= 96 {
            assert!(pair[0] < 0.0, "late transition at frame {frame}");
        }
    }
}

/// Keep the original spelling and field order available alongside the summary.
pub(super) fn description(ui: &mut egui::Ui, file: &Offer, original: &str) {
    let kind = match file.media_type.as_str() {
        "image/png" => "Picture",
        "audio/wav" | "audio/mpeg" => "Audio",
        "text/markdown" => "Markdown",
        "text/plain" => "Text",
        _ => "File",
    };
    ui.strong(format!("{kind} offer   {}", file.name));
    ui.label(format!("{}   {} bytes", file.media_type, file.bytes));
    ui.small(format!("SHA-256  {}", file.sha256));
    ui.collapsing("Original description", |ui| {
        ui.label(original);
    });
}

pub(super) enum Picture {
    Pending(egui::ColorImage),
    Visible(egui::TextureHandle),
    TooLarge,
}
impl Picture {
    pub fn show(&mut self, ui: &mut egui::Ui, local: bool) {
        if let Self::Pending(image) = self {
            let max = ui.ctx().input(|i| i.max_texture_side);
            *self = if image.width() > max || image.height() > max {
                Self::TooLarge
            } else {
                Self::Visible(ui.ctx().load_texture(
                    "Picture",
                    std::mem::take(image),
                    Default::default(),
                ))
            };
        }
        if let Self::Visible(texture) = self {
            let mut image = egui::Image::new(&*texture).shrink_to_fit();
            if local {
                let [width, height] = texture.resolution();
                ui.small(format!("Local PNG preview   {width} x {height} pixels"));
                image = image.max_height(180.);
            }
            ui.add(image);
        } else {
            ui.label("This picture exceeds the display limit on this device.");
        }
    }
}

/// Only a deliberate local preparation can attach pixels to a draft.
/// Saving the draft stores just the message, never this in-memory preview.
pub(super) struct Prepared {
    pub text: String,
    pub picture: Option<Picture>,
}
impl Prepared {
    pub fn show(&mut self, ui: &mut egui::Ui) {
        if let Some(picture) = &mut self.picture {
            picture.show(ui, true);
        }
    }
}

pub struct Panel {
    pub(super) selected: SelectedOffer,
    own: bool,
    source: String,
    destination: String,
    code: String,
    focus_code: bool,
    result: Value,
    picture: Option<Picture>,
    audio: Option<Player>,
}
impl Panel {
    pub fn new(post: &ViewPost) -> Option<Self> {
        let file = Offer::parse(post.exact_text()?)?;
        Some(Self {
            selected: SelectedOffer {
                event_id: post.id.clone(),
                owner: post.principal.clone()?,
                readers: post.to.clone(),
                file,
            },
            own: post.own,
            source: String::new(),
            destination: String::new(),
            code: String::new(),
            focus_code: false,
            result: Value::Null,
            picture: None,
            audio: None,
        })
    }
    pub fn receive(&mut self, reply: Reply, status: &mut String) {
        self.code.clear();
        self.focus_code = false;
        self.result = Value::Null;
        match reply {
            Reply::Info(mut v) => {
                // Review can race an upload from another client. Drop the
                // obsolete code from both the summary and the submit control.
                if self.own
                    && v["ready"] == false
                    && v["outcome"] == "review_upload"
                    && v["confirm"].as_str().is_some_and(|code| !code.is_empty())
                {
                    self.focus_code = true;
                } else if v["confirm"].is_string() {
                    v["confirm"] = Value::Null;
                    if v["ready"] == true {
                        *status = "File already available. No upload needed.".into();
                    }
                }
                self.result = v;
            }
            Reply::Picture(p) => self.picture = Some(Picture::Pending(p)),
            Reply::Sound(bytes) => {
                self.audio = start(bytes);
                *status = if self.audio.is_some() {
                    "Audio requested."
                } else {
                    "Player unavailable."
                }
                .into();
            }
            Reply::Failed(message) => {
                self.picture = None;
                self.audio = None;
                *status = message.into();
            }
            Reply::Offer(..) => {}
        }
    }
    fn command(&self, verb: &str, extra: &[String]) -> Action {
        Action::File(Request::Command(
            self.selected.clone(),
            verb.to_owned(),
            extra.to_vec(),
        ))
    }
    pub fn draw(&mut self, ui: &mut egui::Ui) -> Option<Action> {
        let mut action = None;
        ui.heading(&self.selected.file.name);
        ui.label(format!(
            "{}   {} bytes",
            self.selected.file.media_type, self.selected.file.bytes
        ));
        ui.small(format!("SHA-256  {}", self.selected.file.sha256));
        ui.small(&self.selected.event_id);
        ui.label(format!("From   {}", self.selected.owner));
        ui.label(format!("To   {}", self.selected.readers.join(", ")));
        ui.label("The publisher supplies this label. Saving, viewing and listening each fetch bytes only on request.");
        if let Some(picture) = &mut self.picture {
            picture.show(ui, false);
        }
        ui.horizontal_wrapped(|ui| {
            if ui.button("Check availability").clicked() {
                action = Some(self.command("info", &[]))
            }
            if self.selected.file.media_type.starts_with("text/") {
                if ui.button("Read as plain text").clicked() {
                    action = Some(self.command("read", &[]))
                }
                if let Some(offset) = self.result["next_offset"].as_u64()
                    && ui.button("Next text page").clicked()
                {
                    action = Some(self.command("read", &[offset.to_string()]));
                }
            }
            if self.selected.file.media_type == "image/png" && ui.button("View picture").clicked() {
                action = Some(Action::File(Request::Picture(self.selected.clone())));
            }
            if self.selected.file.media_type.starts_with("audio/") {
                if let Some(p) = &mut self.audio {
                    let ended = p.0.try_wait();
                    if matches!(ended, Ok(None)) {
                        if ui.button("Stop audio").clicked() {
                            self.audio = None;
                        }
                        ui.ctx().request_repaint_after(Duration::from_millis(400));
                    } else {
                        if !ended.is_ok_and(|s| s.is_some_and(|s| s.success())) {
                            ui.label("Audio could not be played.");
                        }
                        self.audio = None;
                    }
                } else if ui.button("Play audio").clicked() {
                    action = Some(Action::File(Request::Audio(self.selected.clone())));
                }
            }
        });
        if self.own && self.result["ready"] != true {
            let source = ui.label("Upload from the original local file");
            if self.selected.file.media_type == "image/png" {
                ui.small("Use the original JPEG or PNG. The reviewed copy is a PNG.");
            }
            if ui
                .text_edit_singleline(&mut self.source)
                .labelled_by(source.id)
                .changed()
            {
                self.result = Value::Null;
                self.code.clear();
                self.focus_code = false;
            }
            if ui
                .add_enabled(
                    !self.source.is_empty(),
                    egui::Button::new("Review upload from this path"),
                )
                .clicked()
            {
                action = Some(self.command("upload", std::slice::from_ref(&self.source)));
            }
        }
        if self.result.is_object() {
            ui.separator();
            match self.result["outcome"].as_str() {
                Some("uploaded") => {
                    ui.strong("File uploaded.");
                }
                Some("saved") => {
                    ui.strong("Verified copy saved.");
                }
                Some("plain_text") => {
                    ui.strong("Untrusted plain text");
                    if let Some(text) = self.result["text"].as_str() {
                        ui.label(agentciv_board::text::plain(text, true));
                    }
                    if let Some(next) = self.result["next_offset"].as_u64() {
                        ui.small(format!("Next page starts at byte {next}."));
                    }
                }
                _ if self.result["ready"] == true => {
                    ui.strong("File available.");
                }
                _ if self.result["ready"] == false => {
                    ui.label("Only the description is available.");
                }
                _ => {}
            }
        }
        if let Some(code) = self.result["confirm"].as_str() {
            ui.strong(format!(
                "Upload {} for {}",
                self.selected.file.name,
                self.selected.readers.join(", ")
            ));
            let confirmation = ui.label(format!("Type the upload code {code} to confirm."));
            let field = ui
                .text_edit_singleline(&mut self.code)
                .labelled_by(confirmation.id);
            // The asynchronous review disables the button that had focus.
            // Move once, leaving subsequent Tab and scroll choices alone.
            if std::mem::take(&mut self.focus_code) {
                field.request_focus();
                field.scroll_to_me_animation(
                    Some(egui::Align::Center),
                    egui::style::ScrollAnimation::none(),
                );
            }
            if ui
                .add_enabled(self.code == code, egui::Button::new("Upload this file"))
                .clicked()
            {
                let code = std::mem::take(&mut self.code);
                action = Some(self.command("upload", &[self.source.clone(), code]));
            }
        }
        ui.separator();
        let destination = ui.label("Save to a new local file with the same extension as the offer");
        ui.text_edit_singleline(&mut self.destination)
            .labelled_by(destination.id);
        if ui
            .add_enabled(
                !self.destination.is_empty(),
                egui::Button::new("Save verified copy"),
            )
            .clicked()
        {
            action = Some(self.command("save", std::slice::from_ref(&self.destination)));
        }
        action
    }
}
