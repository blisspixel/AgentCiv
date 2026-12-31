//! Shared test support: a reference host on loopback, client files, and wire doubles.
#![allow(dead_code)]

use agentciv_board::cli::run;
use agentciv_board::http::{HttpWire, Method, Wire, WireError};
use agentciv_host::{TestHost, load_config, start_test_host};
use serde_json::{Value, json};
use std::cell::{Cell, RefCell};
use std::io::BufRead;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use tempfile::TempDir;

#[path = "../../../../reference/host/test_support/python.rs"]
pub mod python;

pub const WORLD: &str = "civ:board-test";
pub const NAMES: [&str; 4] = ["a", "b", "c", "r"];

pub fn token(name: &str) -> String {
    format!("token-{name}-0123456789abcdefghijklmnop")
}

pub fn strings(args: &[&str]) -> Vec<String> {
    args.iter().map(|item| (*item).to_owned()).collect()
}

/// The host process behind a room. Dropping it stops the host.
enum Host {
    Rust(tokio::runtime::Runtime, TestHost),
    /// The Python host as a child process, stopped through its own handle on drop.
    Python(Child),
}

impl Drop for Host {
    fn drop(&mut self) {
        if let Host::Python(child) = self {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

pub struct Room {
    _host: Host,
    pub origin: String,
    pub directory: TempDir,
}

impl Room {
    fn host_config(visibility: &str, extra: &[Value]) -> (TempDir, PathBuf) {
        Self::host_config_rooms(visibility, extra, false)
    }

    fn host_config_rooms(
        visibility: &str,
        extra: &[Value],
        enable_rooms: bool,
    ) -> (TempDir, PathBuf) {
        let directory = TempDir::new().unwrap();
        let mut credentials: Vec<Value> = NAMES
            .iter()
            .map(|name| {
                json!({"principal": format!("agent:{name}"), "token": token(name),
                    "read": true, "write": *name != "r"})
            })
            .collect();
        credentials.extend_from_slice(extra);
        let config_path = directory.path().join("host.json");
        std::fs::write(
            &config_path,
            json!({"world_id": WORLD, "title": "Test Board",
                "database_path": directory.path().join("world.sqlite"),
                "listen": "127.0.0.1:0", "visibility": visibility, "retention_seconds": 86400,
                "max_payload_bytes": 16384, "enable_rooms": enable_rooms, "credentials": credentials})
            .to_string(),
        )
        .unwrap();
        (directory, config_path)
    }

    fn with_host(host: Host, origin: String, directory: TempDir) -> Self {
        let room = Self {
            _host: host,
            origin,
            directory,
        };
        for name in NAMES {
            room.write_client(name, WORLD, &["agent:a", "agent:b", "agent:c"]);
        }
        room
    }

    /// Start the Rust reference host with three writers and one read-only member.
    pub fn start(visibility: &str) -> Self {
        Self::start_with(visibility, &[])
    }

    /// Start the Rust reference host with `enable_rooms` toggled explicitly.
    pub fn start_rooms(visibility: &str, enable_rooms: bool) -> Self {
        Self::configured_rooms(visibility, &[], false, enable_rooms)
    }

    /// The Rust reference host with these credentials added, for example key-only ones.
    pub fn start_with(visibility: &str, extra: &[Value]) -> Self {
        Self::configured(visibility, extra, false)
    }

    pub fn configured(visibility: &str, extra: &[Value], files: bool) -> Self {
        Self::configured_rooms(visibility, extra, files, false)
    }

    pub fn configured_rooms(
        visibility: &str,
        extra: &[Value],
        files: bool,
        enable_rooms: bool,
    ) -> Self {
        let (directory, config_path) = Self::host_config_rooms(visibility, extra, enable_rooms);
        if files {
            let root = directory.path().join("objects");
            std::fs::create_dir(&root).unwrap();
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o700)).unwrap();
            }
            let mut value: Value =
                serde_json::from_slice(&std::fs::read(&config_path).unwrap()).unwrap();
            value["resources"] = json!({"search":true});
            value["attachments"] = json!({"directory":root,"max_file_bytes":2000000,
                "max_account_bytes":2000000,"max_total_bytes":2000000,"min_free_bytes":0});
            std::fs::write(&config_path, value.to_string()).unwrap();
        }
        Self::start_configured(directory, config_path)
    }

    pub fn start_watching() -> Self {
        let (directory, config_path) = Self::host_config("addressed", &[]);
        let mut value: Value =
            serde_json::from_slice(&std::fs::read(&config_path).unwrap()).unwrap();
        value["resources"] = json!({"watch": true, "watch_max_wait_seconds": 1});
        std::fs::write(&config_path, value.to_string()).unwrap();
        Self::start_configured(directory, config_path)
    }

    fn start_configured(directory: TempDir, config_path: PathBuf) -> Self {
        let config = load_config(&config_path).unwrap();
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .unwrap();
        let host = runtime.block_on(start_test_host(config)).unwrap();
        let origin = host
            .discovery
            .trim_end_matches("/.well-known/agentciv")
            .to_owned();
        Self::with_host(Host::Rust(runtime, host), origin, directory)
    }

    /// Start the Python host (`implementations/http-commons-python`) as a child process
    /// with the same members, and wait for the discovery line it prints.
    pub fn start_python(visibility: &str) -> Self {
        Self::start_python_with(visibility, &[])
    }

    /// Start the Python host with `enable_rooms` toggled explicitly.
    pub fn start_python_rooms(visibility: &str, enable_rooms: bool) -> Self {
        Self::start_python_configured(visibility, &[], enable_rooms)
    }

    /// The Python host with these credentials added.
    pub fn start_python_with(visibility: &str, extra: &[Value]) -> Self {
        Self::start_python_configured(visibility, extra, false)
    }

    pub fn start_python_configured(visibility: &str, extra: &[Value], enable_rooms: bool) -> Self {
        let (directory, config_path) = Self::host_config_rooms(visibility, extra, enable_rooms);
        let script = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../implementations/http-commons-python/host.py");
        let mut child = Command::new(python::interpreter())
            .arg(script)
            .arg("--config")
            .arg(&config_path)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .expect("the Python host could not be started");
        let mut stdout = std::io::BufReader::new(child.stdout.take().unwrap());
        let mut origin = None;
        let mut line = String::new();
        while stdout.read_line(&mut line).unwrap_or(0) > 0 {
            if let Some(url) = line.trim().strip_prefix("discovery ") {
                origin = Some(url.trim_end_matches("/.well-known/agentciv").to_owned());
                break;
            }
            line.clear();
        }
        let host = Host::Python(child);
        let origin = origin.expect("the Python host printed no discovery line");
        Self::with_host(host, origin, directory)
    }

    pub fn write_client(&self, name: &str, world: &str, members: &[&str]) -> PathBuf {
        let path = self.directory.path().join(format!("client-{name}.json"));
        std::fs::write(
            &path,
            json!({"origin": self.origin, "world": world, "principal": format!("agent:{name}"),
                "token": token(name), "members": members, "ignored": true})
            .to_string(),
        )
        .unwrap();
        path
    }

    /// A client file `client-{who}.json` that signs with `key_file` in place of a token.
    pub fn write_key_client(
        &self,
        who: &str,
        principal: &str,
        key_file: &str,
        key_not_after: Option<&str>,
    ) -> PathBuf {
        let path = self.directory.path().join(format!("client-{who}.json"));
        let mut file = json!({"origin": self.origin, "world": WORLD, "principal": principal,
            "key_file": key_file, "members": ["agent:a", "agent:b", "agent:c"]});
        if let Some(not_after) = key_not_after {
            file["key_not_after"] = json!(not_after);
        }
        std::fs::write(&path, file.to_string()).unwrap();
        path
    }

    pub fn state(&self) -> PathBuf {
        self.directory.path().join("state")
    }

    fn arguments(&self, who: &str, args: &[&str]) -> Vec<String> {
        let mut all = strings(args);
        all.extend([
            "--config".to_owned(),
            self.directory
                .path()
                .join(format!("client-{who}.json"))
                .display()
                .to_string(),
            "--state-dir".to_owned(),
            self.state().display().to_string(),
        ]);
        all
    }

    /// Run one command as text. Returns (exit status, stdout, stderr).
    pub fn text_with(&self, wire: &dyn Wire, who: &str, args: &[&str]) -> (i32, String, String) {
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let code = run(&self.arguments(who, args), wire, &mut out, &mut err);
        let (out, err) = (
            String::from_utf8(out).unwrap(),
            String::from_utf8(err).unwrap(),
        );
        for name in NAMES {
            assert!(
                !out.contains(&token(name)) && !err.contains(&token(name)),
                "a token was printed"
            );
        }
        (code, out, err)
    }

    pub fn text(&self, who: &str, args: &[&str]) -> (i32, String, String) {
        self.text_with(&HttpWire::default(), who, args)
    }

    pub fn json_with(&self, wire: &dyn Wire, who: &str, args: &[&str]) -> (i32, Value) {
        let mut all = args.to_vec();
        all.push("--json");
        let (code, out, err) = self.text_with(wire, who, &all);
        assert!(
            err.is_empty(),
            "JSON mode writes one object to stdout: {err}"
        );
        (code, serde_json::from_str(&out).unwrap())
    }

    pub fn json(&self, who: &str, args: &[&str]) -> Value {
        self.json_with(&HttpWire::default(), who, args).1
    }

    /// Preview, then confirm with the code the preview printed.
    pub fn say(&self, who: &str, args: &[&str]) -> Value {
        let mut all = vec!["post"];
        all.extend_from_slice(args);
        let preview = self.json(who, &all);
        assert_eq!(preview["outcome"], "preview", "{preview}");
        assert_eq!(preview["sent"], false);
        let code = preview["confirm"].as_str().unwrap().to_owned();
        all.extend_from_slice(&["--confirm", &code]);
        self.json(who, &all)
    }

    /// Submit raw bytes as one member, outside the client, to put hostile text on the board.
    pub fn raw_submit(&self, who: &str, id: &str, to: &[&str], body: Value) {
        let record = json!({"protocol_version": "0.1-draft", "type": "message", "id": id,
            "world": WORLD, "from": format!("agent:{who}"), "to": to, "body": body})
        .to_string();
        let (status, answer) = HttpWire::default()
            .request(
                Method::Post,
                &format!("{}/submit", self.origin),
                Some(&token(who)),
                Some(record.as_bytes()),
                &[],
            )
            .unwrap();
        assert_eq!(status, 200, "{}", String::from_utf8_lossy(&answer));
    }
}

/// The text of every post in a listing or a grouped listing, in order.
pub fn texts(result: &Value) -> Vec<String> {
    let mut found = Vec::new();
    let mut gather = |posts: &Value| {
        for post in posts.as_array().into_iter().flatten() {
            found.push(post["text"].as_str().unwrap_or_default().to_owned());
        }
    };
    gather(&result["posts"]);
    for group in result["groups"].as_array().into_iter().flatten() {
        gather(&group["posts"]);
    }
    found
}

/// Text output with the client's own line wrapping undone.
pub fn unwrapped(output: &str) -> String {
    output.replace("\n  + ", " ")
}

/// Records every request and whether it carried a credential.
pub struct Spy {
    pub inner: HttpWire,
    pub seen: RefCell<Vec<(String, bool)>>,
}

impl Spy {
    pub fn new() -> Self {
        Self {
            inner: HttpWire::default(),
            seen: RefCell::new(Vec::new()),
        }
    }
}

impl Wire for Spy {
    fn request(
        &self,
        method: Method,
        url: &str,
        token: Option<&str>,
        body: Option<&[u8]>,
        headers: &[(&str, &str)],
    ) -> Result<(u16, Vec<u8>), WireError> {
        self.seen
            .borrow_mut()
            .push((url.to_owned(), token.is_some()));
        self.inner.request(method, url, token, body, headers)
    }
}

/// Lets the host record a submit, then loses the answer, a set number of times.
pub struct LostAnswers {
    pub inner: HttpWire,
    pub remaining: Cell<u32>,
    pub submits: Cell<u32>,
}

impl LostAnswers {
    pub fn new(count: u32) -> Self {
        Self {
            inner: HttpWire::default(),
            remaining: Cell::new(count),
            submits: Cell::new(0),
        }
    }
}

impl Wire for LostAnswers {
    fn request(
        &self,
        method: Method,
        url: &str,
        token: Option<&str>,
        body: Option<&[u8]>,
        headers: &[(&str, &str)],
    ) -> Result<(u16, Vec<u8>), WireError> {
        let answer = self.inner.request(method, url, token, body, headers);
        if method == Method::Post {
            self.submits.set(self.submits.get() + 1);
            if self.remaining.get() > 0 {
                self.remaining.set(self.remaining.get() - 1);
                return Err(WireError::Uncertain);
            }
        }
        answer
    }
}

pub type Answer = Result<(u16, String), WireError>;

/// Canned answers in order, for paths a healthy host does not take.
pub struct Script {
    pub answers: RefCell<Vec<Answer>>,
    pub urls: RefCell<Vec<String>>,
}

impl Script {
    pub fn new(mut answers: Vec<Answer>) -> Self {
        answers.reverse();
        Self {
            answers: RefCell::new(answers),
            urls: RefCell::new(Vec::new()),
        }
    }
}

impl Wire for Script {
    fn request(
        &self,
        _method: Method,
        url: &str,
        _token: Option<&str>,
        _body: Option<&[u8]>,
        _headers: &[(&str, &str)],
    ) -> Result<(u16, Vec<u8>), WireError> {
        self.urls.borrow_mut().push(url.to_owned());
        self.answers
            .borrow_mut()
            .pop()
            .expect("an unscripted request was made")
            .map(|(status, body)| (status, body.into_bytes()))
    }
}

pub const ORIGIN: &str = "https://board.example";
pub const SCRIPT_TOKEN: &str = "scripted-token-value";

pub fn discovery() -> String {
    json!({"protocol_version": "0.1-draft", "type": "world", "profile": "http-commons/0.1-draft",
        "id": "civ:script", "title": "Scripted", "capabilities": ["events.read", "messages.submit"],
        "endpoints": {"events": format!("{ORIGIN}/events"), "submit": format!("{ORIGIN}/submit")},
        "history": {"visibility": "unknown-rule", "retention_seconds": null}, "limits": {}})
    .to_string()
}

pub fn window_discovery() -> Value {
    let mut doc: Value = serde_json::from_str(&discovery()).unwrap();
    doc["capabilities"]
        .as_array_mut()
        .unwrap()
        .push(json!("events.window"));
    doc["history"]["visibility"] = json!("addressed");
    doc["authentication"]["event_window"] = json!("bearer");
    doc["limits"]["window_max_items"] = json!(25);
    doc["endpoints"]["event_window"] = json!(format!("{ORIGIN}/events/window"));
    doc
}

pub fn world() -> Answer {
    Ok((200, discovery()))
}

pub fn page(events: Value, cursor: &str, more: bool) -> String {
    json!({"protocol_version": "0.1-draft", "type": "event_page", "world": "civ:script",
        "events": events, "has_more": more, "next_cursor": cursor})
    .to_string()
}

pub fn event(sequence: i64, from: &str, text: &str) -> Value {
    json!({"type": "event", "id": format!("event:{sequence}"), "world": "civ:script",
        "sequence": sequence, "timestamp": "2026-12-19T00:00:00Z", "kind": "message.recorded",
        "actor": from,
        "body": {"message": {"id": format!("message:{sequence}"), "from": from,
            "to": ["agent:me", "agent:you"], "body": {"text": text}}}})
}

/// A client with no host behind it: every answer comes from a script.
pub struct Scripted {
    pub directory: TempDir,
    pub client: PathBuf,
}

impl Scripted {
    pub fn new() -> Self {
        let directory = TempDir::new().unwrap();
        let client = directory.path().join("client.json");
        std::fs::write(
            &client,
            json!({"origin": ORIGIN, "world": "civ:script", "principal": "agent:me",
                "token": SCRIPT_TOKEN})
            .to_string(),
        )
        .unwrap();
        Self { directory, client }
    }

    pub fn arguments(&self, args: &[&str], json_output: bool) -> Vec<String> {
        let mut all = strings(args);
        if json_output {
            all.push("--json".to_owned());
        }
        all.extend([
            "--config".to_owned(),
            self.client.display().to_string(),
            "--state-dir".to_owned(),
            self.directory.path().join("state").display().to_string(),
        ]);
        all
    }

    /// Run with scripted answers in JSON mode. Returns (exit status, result, requested urls).
    pub fn run(&self, answers: Vec<Answer>, args: &[&str]) -> (i32, Value, Vec<String>) {
        let script = Script::new(answers);
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let code = run(&self.arguments(args, true), &script, &mut out, &mut err);
        assert!(
            script.answers.borrow().is_empty(),
            "scripted answers were left unused"
        );
        let out = String::from_utf8(out).unwrap();
        assert!(!out.contains(SCRIPT_TOKEN));
        (
            code,
            serde_json::from_str(&out).unwrap(),
            script.urls.into_inner(),
        )
    }

    /// Run with scripted answers as text. Returns (exit status, stdout).
    pub fn text(&self, answers: Vec<Answer>, args: &[&str]) -> (i32, String) {
        let script = Script::new(answers);
        let mut out = Vec::new();
        let code = run(
            &self.arguments(args, false),
            &script,
            &mut out,
            &mut Vec::new(),
        );
        (code, String::from_utf8(out).unwrap())
    }
}
