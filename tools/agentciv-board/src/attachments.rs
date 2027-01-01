//! File actions are explicit. A message or file name never selects a local path.
use crate::{
    BoardError, Result, refuse,
    session::Session,
    text::{clean_line, plain},
};
use agentciv_attachments::{CHUNK, digest, key, prepare};
pub use agentciv_attachments::{Offer, picture};
use serde_json::{Value, json};
use std::{io::Write, path::Path};

pub enum Operation<'a> {
    Metadata,
    Upload(&'a [u8]),
    Range(u64, u64),
}
pub(crate) fn unsupported() -> BoardError {
    refuse(
        "files_unavailable",
        "This board does not offer files. No file transferred.",
    )
}
fn invalid() -> BoardError {
    refuse(
        "invalid_file",
        "Check the file, event, size, type and readers. No file opened or played.",
    )
}
fn absent() -> BoardError {
    refuse(
        "file_unavailable",
        "File unavailable. Check access or try again later.",
    )
}
/// Prepare a description and its exact checked bytes in one read. A client
/// can preview the normalized picture without opening the source twice.
/// Upload still reads the selected path again and checks the recorded offer.
pub fn prepare_local(s: &mut Session, path: &Path) -> Result<(Offer, Vec<u8>)> {
    let info = s.info()?;
    let cap = info
        .file_limit
        .filter(|_| info.visibility == "addressed")
        .ok_or_else(unsupported)?;
    let (file, bytes) = prepare(path, cap).ok_or_else(invalid)?;
    let token = s.client.token.as_bytes();
    if !token.is_empty()
        && (file.text().contains(&s.client.token) || bytes.windows(token.len()).any(|w| w == token))
    {
        return Err(refuse(
            "credential_in_file",
            "This file appears to contain the board credential.",
        ));
    }
    Ok((file, bytes))
}
pub fn offer(s: &mut Session, path: &Path) -> Result<Offer> {
    prepare_local(s, path).map(|v| v.0)
}
fn transfer(s: &mut Session, id: &str, op: Operation<'_>) -> Result<Vec<u8>> {
    let range = matches!(op, Operation::Range(..));
    let (status, bytes) = s.backend.attachment(id, op)?;
    match status {
        200 if !range => Ok(bytes),
        206 if range => Ok(bytes),
        507 => Err(refuse(
            "attachment_full",
            "File storage limit reached. Ordinary messages remain available.",
        )),
        _ => Err(absent()),
    }
}
pub fn metadata(s: &mut Session, id: &str) -> Result<Value> {
    key(id).ok_or_else(invalid)?;
    let info = s.info()?;
    if info.file_limit.is_none() || info.visibility != "addressed" {
        return Err(unsupported());
    }
    let bytes = transfer(s, id, Operation::Metadata)?;
    if bytes.len() > 64 * 1024 {
        return Err(invalid());
    }
    let doc: Value = serde_json::from_slice(&bytes).map_err(|_| invalid())?;
    let file: Offer = serde_json::from_value(doc["file"].clone()).map_err(|_| invalid())?;
    let owner = doc["owner"]
        .as_str()
        .filter(|v| clean_line(v, 1024))
        .ok_or_else(invalid)?;
    let readers: Vec<String> =
        serde_json::from_value(doc["readers"].clone()).map_err(|_| invalid())?;
    if !file.valid()
        || doc["event_id"] != id
        || !doc["ready"].is_boolean()
        || readers.is_empty()
        || readers.iter().any(|v| !clean_line(v, 1024))
        || (owner != s.client.principal && !readers.contains(&s.client.principal))
    {
        return Err(invalid());
    }
    let mut output = s.base("file");
    output["owner"] = json!(owner);
    output["readers"] = json!(readers);
    output["event_id"] = json!(id);
    output["file"] = json!(file);
    output["ready"] = doc["ready"].clone();
    output["outcome"] = json!("metadata");
    if !s.client.token.is_empty() && output.to_string().contains(&s.client.token) {
        return Err(invalid());
    }
    Ok(output)
}

fn fetch(s: &mut Session, info: &Value) -> Result<Vec<u8>> {
    if info["ready"] != true {
        return Err(absent());
    }
    let id = info["event_id"].as_str().ok_or_else(invalid)?;
    let file: Offer = serde_json::from_value(info["file"].clone()).map_err(|_| invalid())?;
    let mut fetched = Vec::with_capacity(file.bytes as usize);
    for start in (0..file.bytes).step_by(CHUNK as usize) {
        let end = (start + CHUNK).min(file.bytes) - 1;
        let part = transfer(s, id, Operation::Range(start, end))?;
        if part.len() as u64 != end - start + 1 {
            return Err(invalid());
        }
        fetched.extend_from_slice(&part);
    }
    if !file.matches(&fetched) {
        return Err(invalid());
    }
    Ok(fetched)
}
pub fn download(s: &mut Session, id: &str) -> Result<(Value, Vec<u8>)> {
    let info = metadata(s, id)?;
    let bytes = fetch(s, &info)?;
    Ok((info, bytes))
}
/// The exact description and recipients from a selected addressed message.
/// The host still checks current access on every request.
#[derive(Clone)]
pub struct SelectedOffer {
    pub event_id: String,
    pub owner: String,
    pub readers: Vec<String>,
    pub file: Offer,
}

impl SelectedOffer {
    fn checked_metadata(&self, s: &mut Session) -> Result<Value> {
        // metadata checks the event ID. Use this same response for the action,
        // including when the selected message came from a history page.
        let v = metadata(s, &self.event_id)?;
        if v["owner"] != self.owner
            || v["readers"] != json!(self.readers)
            || v["file"] != json!(self.file)
        {
            return Err(refuse(
                "offer_changed",
                "The file, sender or readers differ from the selected message.",
            ));
        }
        Ok(v)
    }

    pub fn download(&self, s: &mut Session) -> Result<Vec<u8>> {
        let v = self.checked_metadata(s)?;
        fetch(s, &v)
    }

    pub fn command(&self, s: &mut Session, op: &str, tail: &[String]) -> Result<Value> {
        let v = self.checked_metadata(s)?;
        perform(s, op, &self.event_id, tail, v)
    }
}

fn save(dest: &Path, file: &Offer, data: &[u8]) -> Result<()> {
    let ext = |p: &Path| {
        p.extension()
            .and_then(|s| s.to_str())
            .map(str::to_lowercase)
    };
    if dest.symlink_metadata().is_ok()
        || dest
            .file_name()
            .and_then(|s| s.to_str())
            .is_none_or(|name| name.contains(':'))
        || ext(dest) != ext(Path::new(&file.name))
    {
        return Err(invalid());
    }
    let parent = dest
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let failure = || {
        refuse(
            "save_failed",
            "Choose a new file in a trusted directory. The extension must match the offer.",
        )
    };
    let mut tmp = tempfile::NamedTempFile::new_in(parent).map_err(|_| failure())?;
    tmp.write_all(data)
        .and_then(|()| tmp.as_file().sync_all())
        .map_err(|_| failure())?;
    tmp.persist_noclobber(dest).map_err(|_| failure())?;
    Ok(())
}
fn text_page(data: &[u8], start: usize) -> Result<(String, Option<usize>)> {
    let text = std::str::from_utf8(data).map_err(|_| invalid())?;
    if start >= text.len() || !text.is_char_boundary(start) {
        return Err(invalid());
    }
    let end = text.floor_char_boundary((start + 4096).min(text.len()));
    Ok((
        plain(&text[start..end], true),
        (end < text.len()).then_some(end),
    ))
}
pub fn command(s: &mut Session, args: &[String]) -> Result<Value> {
    let [op, id, tail @ ..] = args else {
        return Err(invalid());
    };
    let v = metadata(s, id)?;
    perform(s, op, id, tail, v)
}

fn perform(s: &mut Session, op: &str, id: &str, tail: &[String], mut v: Value) -> Result<Value> {
    let file: Offer = serde_json::from_value(v["file"].clone()).map_err(|_| invalid())?;
    match (op, tail) {
        ("info", []) => {}
        ("read", [] | [_]) if file.media_type.starts_with("text/") => {
            let offset = tail
                .first()
                .map(|v| v.parse().map_err(|_| invalid()))
                .transpose()?
                .unwrap_or(0);
            let (text, next) = text_page(&fetch(s, &v)?, offset)?;
            v["text"] = json!(s.scrub(&text));
            v["next_offset"] = json!(next);
            v["outcome"] = json!("plain_text");
        }
        ("save", [path]) => {
            save(Path::new(path), &file, &fetch(s, &v)?)?;
            v["outcome"] = json!("saved");
        }
        ("upload", [path, rest @ ..]) if rest.len() <= 1 && v["owner"] == s.client.principal => {
            if s.state
                .pending
                .as_ref()
                .is_some_and(|p| p.status != "draft")
            {
                return Err(crate::drafts::locked());
            }
            let (local, data) = prepare_local(s, Path::new(path))?;
            if file != local {
                return Err(invalid());
            }
            let code = digest(
                json!([
                    s.client.origin,
                    s.client.world,
                    id,
                    v["owner"],
                    v["readers"],
                    file
                ])
                .to_string()
                .as_bytes(),
            );
            let code = &code[..12];
            if rest.is_empty() {
                v["confirm"] = json!(code);
                v["outcome"] = json!("review_upload");
            } else {
                if rest[0] != code {
                    return Err(refuse(
                        "file_changed",
                        "Review the file and readers again. No bytes uploaded.",
                    ));
                }
                let result = transfer(s, id, Operation::Upload(&data))?;
                let receipt: Value = serde_json::from_slice(&result).map_err(|_| absent())?;
                if receipt["file"] != v["file"] || receipt["ready"] != true {
                    return Err(absent());
                }
                v["outcome"] = json!("uploaded");
                v["ready"] = json!(true);
            }
        }
        _ => return Err(invalid()),
    }
    Ok(v)
}
pub fn summary(v: &Value) -> String {
    let mut out = format!(
        "{}   {}\n{}\nFrom {}   To {}\nReady: {}   {}",
        v["file"]["name"].as_str().unwrap_or(""),
        v["event_id"].as_str().unwrap_or(""),
        v["file"],
        v["owner"],
        v["readers"],
        v["ready"],
        v["outcome"]
    );
    if let Some(code) = v["confirm"].as_str() {
        out.push_str(&format!(
            "\nReview the original readers and file. Upload code {code}"
        ))
    }
    if let Some(text) = v["text"].as_str() {
        out.push_str("\nUntrusted plain text\n");
        out.push_str(text);
    }
    if let Some(next) = v["next_offset"].as_u64() {
        out.push_str(&format!("\nContinue at byte {next}"))
    }
    plain(&out, true)
}
