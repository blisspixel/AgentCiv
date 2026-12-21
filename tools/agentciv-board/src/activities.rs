//! Server labels are inert. A launch uses only a holder's exact local mapping.
use crate::text::plain;
pub use agentciv_activities::{Activity, CAPABILITY, Launch, valid};
use serde::Deserialize;
use serde_json::Value;
use std::{
    io::Read,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

pub fn catalog(advertised: bool, value: &Value, token: &str) -> Vec<Activity> {
    if !advertised
        || !value
            .as_array()
            .is_some_and(|a| a.len() <= agentciv_activities::LIMIT)
    {
        return vec![];
    }
    let Ok(list) = serde_json::from_value::<Vec<Activity>>(value.clone()) else {
        return vec![];
    };
    if !valid(&list)
        || list.iter().any(|a| {
            [&a.id, &a.name, &a.description]
                .iter()
                .any(|s| (!token.is_empty() && s.contains(token)) || plain(s, false) != s.as_str())
        })
    {
        return vec![];
    }
    list
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Mapping {
    binding: String,
    id: String,
    launch: Launch,
    program: PathBuf,
}

fn mapped(raw: &[u8], binding: &str, activity: &Activity) -> Option<PathBuf> {
    if binding.is_empty() || raw.len() > 65536 {
        return None;
    }
    let rows: Vec<Mapping> = serde_json::from_slice(raw).ok()?;
    let mut matches = rows
        .into_iter()
        .filter(|m| m.binding == binding && m.id == activity.id && m.launch == activity.launch);
    let path = matches.next()?.program;
    if matches.next().is_some() || !path.is_absolute() {
        return None;
    }
    #[cfg(windows)]
    {
        use std::path::{Component, Prefix};
        let Component::Prefix(prefix) = path.components().next()? else {
            return None;
        };
        if !matches!(prefix.kind(), Prefix::Disk(_))
            || !path.extension()?.eq_ignore_ascii_case("exe")
        {
            return None;
        }
    }
    Some(path)
}

pub fn program(root: &Path, binding: &str, activity: &Activity) -> Option<PathBuf> {
    let mut bytes = Vec::new();
    std::fs::File::open(root.join("activity-launchers.json"))
        .ok()?
        .take(65537)
        .read_to_end(&mut bytes)
        .ok()?;
    let path = mapped(&bytes, binding, activity)?;
    std::fs::symlink_metadata(&path)
        .ok()?
        .is_file()
        .then_some(path)
}

fn command(path: &Path) -> Command {
    let mut cmd = Command::new(path);
    cmd.env_clear()
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    for key in [
        "SystemRoot",
        "HOME",
        "USERPROFILE",
        "LOCALAPPDATA",
        "APPDATA",
        "DISPLAY",
        "WAYLAND_DISPLAY",
        "XDG_RUNTIME_DIR",
        "XAUTHORITY",
        "TMPDIR",
        "TEMP",
        "TMP",
    ] {
        if let Some(value) = std::env::var_os(key) {
            cmd.env(key, value);
        }
    }
    if let Some(parent) = path.parent() {
        cmd.current_dir(parent);
    }
    cmd
}

/// Called only for a deliberate local action. A started program is not proof of a connection.
pub fn launch(root: &Path, binding: &str, activity: &Activity) -> &'static str {
    let Some(path) = program(root, binding, activity) else {
        return "No matching local launcher. Nothing started.";
    };
    match command(&path).spawn() {
        Ok(mut child) => {
            std::thread::spawn(move || {
                let _ = child.wait();
            });
            "Started the local launcher. Game access is separate."
        }
        Err(_) => "The local launcher could not start.",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn discovery_cannot_supply_programs_or_credentials() {
        let mut value = json!([{"id":"garden","launch":"local","name":"Garden","description":"Ask a question"}]);
        assert!(catalog(false, &value, "").is_empty());
        assert!(catalog(true, &value, "Garden").is_empty());
        let a = catalog(true, &value, "").pop().unwrap();
        value[0]["program"] = json!("do something");
        assert!(catalog(true, &value, "").is_empty());
        let root = tempfile::tempdir().unwrap();
        assert!(launch(root.path(), "x", &a).contains("Nothing"));
        let exe = root.path().join("game.exe");
        std::fs::write(&exe, "test").unwrap();
        let map = json!({"binding":"x","id":"garden","launch":"local","program":exe});
        let bytes = serde_json::to_vec(&json!([map])).unwrap();
        assert!(mapped(&bytes, "y", &a).is_none());
        assert!(
            mapped(
                &bytes,
                "x",
                &Activity {
                    launch: Launch::Tunnel,
                    ..a.clone()
                }
            )
            .is_none()
        );
        assert!(mapped(&serde_json::to_vec(&json!([map, map])).unwrap(), "x", &a).is_none());
        assert!(mapped(&vec![0; 65537], "x", &a).is_none());
        for path in [
            "game.exe",
            "//server/share/game.exe",
            r"\\server\share\game.exe",
            r"C:\test.cmd",
        ] {
            let mut bad = map.clone();
            bad["program"] = json!(path);
            // Unix allows leading double slashes as local absolute paths.
            if cfg!(windows) || !path.starts_with('/') {
                assert!(mapped(&serde_json::to_vec(&json!([bad])).unwrap(), "x", &a).is_none());
            }
        }
        std::fs::write(root.path().join("activity-launchers.json"), bytes).unwrap();
        let path = program(root.path(), "x", &a).unwrap();
        let cmd = command(&path);
        assert_eq!(cmd.get_program(), exe);
        assert_eq!(cmd.get_args().count(), 0);
        assert!(
            cmd.get_envs()
                .all(|(k, _)| !k.to_string_lossy().contains("TOKEN"))
        );
    }
}
