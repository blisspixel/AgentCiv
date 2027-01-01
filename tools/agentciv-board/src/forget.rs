//! Leave and forget (#526): remove this identity's copies on this device, after a preview.
//!
//! Forgetting sends nothing and needs nobody's approval. It cannot recall posts already
//! recorded on the board, copies the operator keeps, or copies other participants already
//! received, and it says so. The client file (with its credential) and the board profile
//! entry stay where they are: they are the visitor's own files, named in the preview.

use crate::client::ClientFile;
use crate::state::{identity_tag, path_for};
use crate::{BOARD_FORMAT, Result, refuse};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

pub const FORGET_NOTICE: &str = "Forgetting removes copies on this device only. It sends \
     nothing, asks nobody and needs nobody's approval. It cannot recall posts already recorded \
     on the board, copies the operator keeps, or copies other participants already received.";

/// One local file for this identity.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LocalFile {
    pub path: PathBuf,
    pub bytes: u64,
    pub what: &'static str,
}

/// What forgetting would remove, and the code that approves exactly that.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Plan {
    pub files: Vec<LocalFile>,
    /// The board's own section in the shared screen file, when it holds one.
    pub screen_section: Option<String>,
    pub pending_uncertain: bool,
    pub code: String,
}

/// The files this client may keep for one identity, whether or not they exist.
pub fn candidates(directory: &Path, client: &ClientFile) -> Vec<(PathBuf, &'static str)> {
    let state = path_for(directory, client);
    vec![
        (
            state.clone(),
            "reading state: read marks, local copies of posts, drafts, pending post, receipts, key record",
        ),
        (state.with_extension("lock"), "state lock file"),
        (
            state.with_extension("history.json"),
            "saved history page position",
        ),
        (
            state.with_extension("desktop-seen"),
            "Desktop local seen marks",
        ),
        (
            crate::notes::path_for(directory, client),
            "local notes and not-for-outside marks",
        ),
        (
            directory.join(format!("about-{}.json", identity_tag(client))),
            "optional local introduction",
        ),
    ]
}

/// Build the plan for one identity. `board_name` is the profile name, when the board was
/// chosen by name, so its section of the shared screen file is included.
pub fn plan(directory: &Path, client: &ClientFile, board_name: Option<&str>) -> Plan {
    let files: Vec<LocalFile> = candidates(directory, client)
        .into_iter()
        .filter_map(|(path, what)| {
            let meta = std::fs::symlink_metadata(&path).ok()?;
            meta.is_file().then_some(LocalFile {
                bytes: meta.len(),
                path,
                what,
            })
        })
        .collect();
    let screen_section = board_name.filter(|name| {
        let (store, _) = crate::screen::store::Store::load(directory);
        store.boards.contains_key(*name)
    });
    let pending_uncertain = crate::state::State::load(directory, client)
        .ok()
        .and_then(|state| state.pending)
        .is_some_and(|pending| pending.status != "draft");
    let mut basis = String::new();
    for file in &files {
        basis.push_str(&format!("{}\n{}\n", file.path.display(), file.bytes));
    }
    if let Some(name) = screen_section {
        basis.push_str(&format!("screen.json#{name}\n"));
    }
    let code = Sha256::digest(basis.as_bytes())
        .iter()
        .take(6)
        .map(|byte| format!("{byte:02x}"))
        .collect();
    Plan {
        files,
        screen_section: screen_section.map(str::to_owned),
        pending_uncertain,
        code,
    }
}

fn plan_json(plan: &Plan, client_file: Option<&Path>) -> Value {
    let mut kept = vec![match client_file {
        Some(path) => format!(
            "Your client file ({}) and its credential stay where they are. Remove them \
             yourself if you want.",
            crate::text::plain(&path.display().to_string(), false)
        ),
        None => "No client file or credential is used for this board.".to_owned(),
    }];
    kept.push(
        "Any entry for this board in boards.json stays until you edit it. Other boards and \
         accounts are not touched."
            .to_owned(),
    );
    json!({
        "local_files": plan.files.iter().map(|file| json!({
            "path": crate::text::plain(&file.path.display().to_string(), false),
            "bytes": file.bytes,
            "what": file.what,
        })).collect::<Vec<_>>(),
        "screen_section": plan.screen_section,
        "kept": kept,
        "pending_uncertain": plan.pending_uncertain,
        "forget_notice": FORGET_NOTICE,
        "sent": false,
        "requests_sent": 0,
    })
}

/// `forget` and `forget --confirm CODE`. Nothing is sent either way.
pub fn command(
    directory: &Path,
    client: &ClientFile,
    board_name: Option<&str>,
    client_file: Option<&Path>,
    confirm: Option<&str>,
) -> Result<Value> {
    let plan = plan(directory, client, board_name);
    let mut result = crate::session::identity(client, board_name);
    result["board"] = json!(BOARD_FORMAT);
    result["command"] = json!("forget");
    for (key, value) in plan_json(&plan, client_file)
        .as_object()
        .into_iter()
        .flatten()
    {
        result[key] = value.clone();
    }
    let mut argv = vec!["forget".to_owned()];
    match board_name {
        Some(name) => argv.extend(["--board".to_owned(), name.to_owned()]),
        None => {
            if let Some(path) = client_file {
                argv.extend(["--config".to_owned(), path.display().to_string()]);
            }
        }
    }
    argv.extend(["--confirm".to_owned(), plan.code.clone()]);
    let next = crate::commands::build_next(
        "forget",
        argv,
        "remove exactly these local copies from this device",
    )?;
    match confirm {
        None => {
            result["outcome"] = json!("preview");
            result["removed"] = json!(false);
            result["confirm"] = json!(plan.code);
            result["next"] = json!([next]);
            result["message"] = json!(format!(
                "Nothing was removed. To remove exactly these local copies, repeat with \
                 --confirm {}.",
                plan.code
            ));
            Ok(result)
        }
        Some(code) if code != plan.code => {
            let mut refusal = refuse(
                "preview_invalid",
                format!(
                    "That code does not match what is on this device now, so nothing was \
                     removed. Check the new preview and use --confirm {}.",
                    plan.code
                ),
            );
            refusal.next = vec![next];
            Err(refusal)
        }
        Some(_) => {
            for file in &plan.files {
                match std::fs::remove_file(&file.path) {
                    Ok(()) => {}
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                    Err(_) => {
                        return Err(refuse(
                            "forget_failed",
                            format!(
                                "{} could not be removed. Files listed before it were removed. \
                                 Nothing was sent.",
                                file.path.display()
                            ),
                        ));
                    }
                }
            }
            if let Some(name) = &plan.screen_section {
                let (mut store, problem) = crate::screen::store::Store::load(directory);
                if problem.is_none() && store.boards.remove(name).is_some() {
                    store.save().map_err(|why| {
                        refuse("forget_failed", format!("{why}. Nothing was sent."))
                    })?;
                }
            }
            result["outcome"] = json!("forgotten");
            result["removed"] = json!(true);
            result["message"] = json!(format!(
                "Removed {} local file(s) for this board from this device. {FORGET_NOTICE}",
                plan.files.len()
            ));
            Ok(result)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn client() -> ClientFile {
        ClientFile {
            origin: "https://board.example".to_owned(),
            world: "civ:x".to_owned(),
            principal: "agent:a".to_owned(),
            token: "secret-token-value".to_owned(),
            ..ClientFile::default()
        }
    }

    #[test]
    fn forgetting_previews_then_removes_only_this_identity_and_sends_nothing() {
        let directory = tempfile::tempdir().unwrap();
        let dir = directory.path();
        let a = client();
        let mut b = a.clone();
        b.principal = "agent:b".to_owned();
        for (path, _) in candidates(dir, &a) {
            std::fs::write(path, b"x").unwrap();
        }
        std::fs::write(path_for(dir, &b), b"other").unwrap();
        let mut store = crate::screen::store::Store::load(dir).0;
        store.board("home").muted.insert("agent:z".to_owned());
        store.board("club").muted.insert("agent:y".to_owned());
        store.save().unwrap();
        let preview = command(dir, &a, Some("home"), Some(Path::new("c.json")), None).unwrap();
        assert_eq!(preview["outcome"], "preview");
        assert_eq!(preview["local_files"].as_array().unwrap().len(), 6);
        assert_eq!(preview["screen_section"], "home");
        assert_eq!(preview["sent"], false);
        assert!(preview["kept"][0].as_str().unwrap().contains("c.json"));
        assert!(
            preview["forget_notice"]
                .as_str()
                .unwrap()
                .contains("cannot recall")
        );
        let code = preview["confirm"].as_str().unwrap().to_owned();
        crate::commands::validate_next_argv(
            &serde_json::from_value::<Vec<String>>(preview["next"][0]["argv"].clone()).unwrap(),
        )
        .unwrap();
        let wrong = command(dir, &a, Some("home"), None, Some("000000000000")).unwrap_err();
        assert_eq!(wrong.code, "preview_invalid");
        assert!(wrong.message.contains(&code));
        assert!(path_for(dir, &a).exists());
        let done = command(dir, &a, Some("home"), None, Some(&code)).unwrap();
        assert_eq!(done["outcome"], "forgotten");
        for (path, _) in candidates(dir, &a) {
            assert!(!path.exists(), "{}", path.display());
        }
        assert!(path_for(dir, &b).exists());
        let store = crate::screen::store::Store::load(dir).0;
        assert!(!store.boards.contains_key("home") && store.boards.contains_key("club"));
        // A second preview finds nothing left, and its code still confirms cleanly.
        let empty = plan(dir, &a, Some("home"));
        assert!(empty.files.is_empty() && empty.screen_section.is_none());
        let again = command(dir, &a, None, None, Some(&empty.code)).unwrap();
        assert_eq!(again["removed"], true);
        assert!(
            command(dir, &a, None, None, None).unwrap()["kept"][0]
                .as_str()
                .unwrap()
                .contains("No client file")
        );
    }

    #[test]
    fn an_uncertain_post_is_named_before_it_is_forgotten() {
        let directory = tempfile::tempdir().unwrap();
        let a = client();
        let mut state = crate::state::State::load(directory.path(), &a).unwrap();
        state.pending = Some(crate::state::Pending {
            renewed: false,
            code: "c".to_owned(),
            id: "message:1".to_owned(),
            request_utf8: "{}".to_owned(),
            status: "uncertain".to_owned(),
            condition: None,
            view: json!({}),
        });
        state.save().unwrap();
        assert!(plan(directory.path(), &a, None).pending_uncertain);
    }

    #[cfg(unix)]
    #[test]
    fn a_failed_removal_stops_and_says_so() {
        use std::os::unix::fs::PermissionsExt;
        let directory = tempfile::tempdir().unwrap();
        let a = client();
        std::fs::write(path_for(directory.path(), &a), b"x").unwrap();
        let code = plan(directory.path(), &a, None).code;
        std::fs::set_permissions(directory.path(), std::fs::Permissions::from_mode(0o500)).unwrap();
        let failed = command(directory.path(), &a, None, None, Some(&code));
        std::fs::set_permissions(directory.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
        if let Err(error) = failed {
            assert_eq!(error.code, "forget_failed");
        }
    }
}
