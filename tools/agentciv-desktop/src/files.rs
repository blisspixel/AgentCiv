//! Every transfer has its own button. No network or file access during layout.
use crate::{Action, ViewPost, board, egui};
use agentciv_board::{
    attachments::{self, Offer},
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
    Command(Vec<String>),
    Picture(String),
    Audio(String),
}
pub enum Reply {
    Offer(String),
    Info(Value),
    Picture(egui::ColorImage),
    Sound(Vec<u8>),
    Failed(&'static str),
}
pub fn run(s: &mut Session, req: Request) -> Reply {
    try_request(s, req).unwrap_or_else(Reply::Failed)
}
fn try_request(s: &mut Session, req: Request) -> board::Result<Reply> {
    match req {
        Request::Prepare(path) => attachments::offer(s, Path::new(&path))
            .map(|o| Reply::Offer(o.text()))
            .map_err(|_| "Check the file, name, type and board size limit."),
        Request::Command(args) => attachments::command(s, &args)
            .map(Reply::Info)
            .map_err(|e| match e.code {
                "attachment_full" => "File store full. Ordinary messages still work.",
                "transfer_unknown" => "Transfer interrupted. Check availability before retrying.",
                "file_changed" => "Review the file and its readers again.",
                _ => "Check access, availability, path and file type. The note remains separate.",
            }),
        Request::Picture(id) => {
            let (doc, bytes) = attachments::download(s, &id).map_err(|_| "Picture unavailable.")?;
            if doc["file"]["media_type"] != "image/png" {
                return Err("Not a picture.");
            }
            let img =
                attachments::picture(&bytes).ok_or("Cannot display this picture within limits.")?;
            let size = [img.width() as usize, img.height() as usize];
            Ok(Reply::Picture(egui::ColorImage::from_rgba_unmultiplied(
                size, &img,
            )))
        }
        Request::Audio(id) => {
            let (doc, bytes) = attachments::download(s, &id).map_err(|_| "Audio unavailable.")?;
            if !matches!(
                doc["file"]["media_type"].as_str(),
                Some("audio/mpeg" | "audio/wav")
            ) {
                return Err("Not audio.");
            }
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

pub struct Panel {
    id: String,
    file: Offer,
    own: bool,
    source: String,
    destination: String,
    code: String,
    result: Value,
    picture: Option<egui::TextureHandle>,
    pending: Option<egui::ColorImage>,
    audio: Option<Player>,
}
impl Panel {
    pub fn new(post: &ViewPost) -> Option<Self> {
        let file = Offer::parse(post.exact_text()?)?;
        Some(Self {
            id: post.id.clone(),
            file,
            own: post.own,
            source: String::new(),
            destination: String::new(),
            code: String::new(),
            result: Value::Null,
            picture: None,
            pending: None,
            audio: None,
        })
    }
    pub fn receive(&mut self, reply: Reply, status: &mut String) {
        self.code.clear();
        self.result = Value::Null;
        match reply {
            Reply::Info(mut v) => {
                // Review can race an upload from another client. Drop the
                // obsolete code from both the summary and the submit control.
                if (!self.own || v["ready"] != false) && v["confirm"].is_string() {
                    v["confirm"] = Value::Null;
                    if v["ready"] == true {
                        *status = "File already available. No upload needed.".into();
                    }
                }
                self.result = v;
            }
            Reply::Picture(p) => self.pending = Some(p),
            Reply::Sound(bytes) => {
                self.audio = start(bytes);
                *status = if self.audio.is_some() {
                    "Audio requested."
                } else {
                    "Player unavailable."
                }
                .into();
            }
            Reply::Failed(message) => *status = message.into(),
            Reply::Offer(_) => {}
        }
    }
    fn command(&self, verb: &str, extra: &[String]) -> Action {
        let mut args = vec![verb.to_owned(), self.id.clone()];
        args.extend_from_slice(extra);
        Action::File(Request::Command(args))
    }
    pub fn draw(&mut self, ui: &mut egui::Ui) -> Option<Action> {
        let mut action = None;
        ui.heading(&self.file.name);
        ui.label(format!(
            "{}   {} bytes",
            self.file.media_type, self.file.bytes
        ));
        ui.small(format!("SHA-256  {}", self.file.sha256));
        ui.small(&self.id);
        ui.label("The publisher supplies this label. Saving, viewing and listening each fetch bytes only on request.");
        if let Some(p) = self.pending.take() {
            self.picture = Some(ui.ctx().load_texture("File", p, Default::default()));
        }
        if let Some(texture) = &self.picture {
            ui.add(egui::Image::new(texture).shrink_to_fit());
        }
        ui.horizontal_wrapped(|ui| {
            if ui.button("Check availability").clicked() {
                action = Some(self.command("info", &[]))
            }
            if self.file.media_type.starts_with("text/") {
                if ui.button("Read as plain text").clicked() {
                    action = Some(self.command("read", &[]))
                }
                if let Some(offset) = self.result["next_offset"].as_u64()
                    && ui.button("Next text page").clicked()
                {
                    action = Some(self.command("read", &[offset.to_string()]));
                }
            }
            if self.file.media_type == "image/png" && ui.button("View picture").clicked() {
                action = Some(Action::File(Request::Picture(self.id.clone())));
            }
            if self.file.media_type.starts_with("audio/") {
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
                    action = Some(Action::File(Request::Audio(self.id.clone())));
                }
            }
        });
        if self.own && self.result["ready"] != true {
            let source = ui.label("Upload from the original local file");
            if self.file.media_type == "image/png" {
                ui.small("Use the original JPEG or PNG. The reviewed copy is a PNG.");
            }
            if ui
                .text_edit_singleline(&mut self.source)
                .labelled_by(source.id)
                .changed()
            {
                self.result = Value::Null;
                self.code.clear();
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
            ui.label(attachments::summary(&self.result));
        }
        if let Some(code) = self.result["confirm"].as_str() {
            let confirmation = ui.label("Check the readers above. Type the upload code.");
            ui.text_edit_singleline(&mut self.code)
                .labelled_by(confirmation.id);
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
