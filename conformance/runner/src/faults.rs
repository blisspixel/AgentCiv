//! Loopback fault-injection scenario server (`agentciv-conformance serve-scenario`, `#589`).
//!
//! Reads a JSON manifest validated by `schemas/client-fault-scenario.schema.json`,
//! serves scripted HTTP responses and controlled transport faults over loopback TCP,
//! and records a credential-free request transcript for cross-client comparisons.

use agentciv_archive::parse_unique;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::fs;
use std::io::{Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::path::Path;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

const SCENARIO_SCHEMA: &str = include_str!("../../../schemas/client-fault-scenario.schema.json");
const MAX_MANIFEST_BYTES: usize = 512 * 1024;
const MAX_REQUEST_HEAD_BYTES: usize = 64 * 1024;
const MAX_REQUEST_BODY_BYTES: usize = 256 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Complete,
    PositionLost,
    Rebuilt,
    Capacity,
    Wait,
    NotRecorded,
    Uncertain,
    Refused,
}

impl Outcome {
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "complete" => Some(Self::Complete),
            "position_lost" => Some(Self::PositionLost),
            "rebuilt" => Some(Self::Rebuilt),
            "capacity" => Some(Self::Capacity),
            "wait" => Some(Self::Wait),
            "not_recorded" => Some(Self::NotRecorded),
            "uncertain" => Some(Self::Uncertain),
            "refused" => Some(Self::Refused),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Complete => "complete",
            Self::PositionLost => "position_lost",
            Self::Rebuilt => "rebuilt",
            Self::Capacity => "capacity",
            Self::Wait => "wait",
            Self::NotRecorded => "not_recorded",
            Self::Uncertain => "uncertain",
            Self::Refused => "refused",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScenarioStep {
    pub method: String,
    pub path_prefix: String,
    pub status: u16,
    pub headers: BTreeMap<String, String>,
    pub body: Option<Value>,
    pub body_raw: Option<String>,
    pub truncate_bytes: Option<usize>,
    pub close_without_response: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Scenario {
    pub format: String,
    pub id: String,
    pub title: String,
    pub source_behavior: String,
    pub world_id: String,
    pub expected_outcome: Outcome,
    pub must_not: Vec<String>,
    pub steps: Vec<ScenarioStep>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecordedRequest {
    pub step_index: usize,
    pub method: String,
    pub path: String,
    pub matched: bool,
    pub served_status: Option<u16>,
    pub closed_without_response: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScenarioTranscript {
    pub scenario_id: String,
    pub world_id: String,
    pub expected_outcome: Outcome,
    pub listen_origin: String,
    pub served_steps: usize,
    pub total_steps: usize,
    pub completed: bool,
    pub requests: Vec<RecordedRequest>,
}

impl ScenarioTranscript {
    pub fn to_json_value(&self) -> Value {
        json!({
            "scenario_id": self.scenario_id,
            "world_id": self.world_id,
            "expected_outcome": self.expected_outcome.as_str(),
            "listen_origin": self.listen_origin,
            "served_steps": self.served_steps,
            "total_steps": self.total_steps,
            "completed": self.completed,
            "requests": self.requests.iter().map(|req| json!({
                "step_index": req.step_index,
                "method": req.method,
                "path": req.path,
                "matched": req.matched,
                "served_status": req.served_status,
                "closed_without_response": req.closed_without_response,
            })).collect::<Vec<Value>>(),
        })
    }
}

fn scenario_validator() -> &'static jsonschema::Validator {
    static VALIDATOR: OnceLock<jsonschema::Validator> = OnceLock::new();
    VALIDATOR.get_or_init(|| {
        let schema: Value =
            serde_json::from_str(SCENARIO_SCHEMA).expect("bundled scenario schema parses");
        jsonschema::options()
            .should_validate_formats(true)
            .build(&schema)
            .expect("bundled scenario schema compiles")
    })
}

/// Load and validate one client fault-injection scenario manifest.
pub fn load_scenario(path: &Path) -> Result<Scenario, String> {
    let meta = fs::symlink_metadata(path)
        .map_err(|_| format!("scenario manifest not found: {}", path.display()))?;
    if meta.file_type().is_symlink() || !meta.file_type().is_file() {
        return Err(format!(
            "scenario manifest must be a regular file: {}",
            path.display()
        ));
    }
    if meta.len() > MAX_MANIFEST_BYTES as u64 {
        return Err("scenario manifest exceeds 512 KiB limit".to_owned());
    }
    let raw = fs::read_to_string(path)
        .map_err(|_| format!("failed to read scenario manifest: {}", path.display()))?;
    parse_scenario_str(&raw)
}

/// Parse and schema-validate a client fault-injection scenario manifest string.
pub fn parse_scenario_str(raw: &str) -> Result<Scenario, String> {
    if raw.len() > MAX_MANIFEST_BYTES {
        return Err("scenario manifest exceeds 512 KiB limit".to_owned());
    }
    let parsed = parse_unique(raw).map_err(|e| format!("invalid scenario JSON: {e}"))?;
    if !scenario_validator().is_valid(&parsed) {
        return Err(
            "scenario manifest failed client-fault-scenario.schema.json validation".to_owned(),
        );
    }
    let req_str = |obj: &Value, key: &str| -> Result<String, String> {
        obj.get(key)
            .and_then(Value::as_str)
            .map(str::to_owned)
            .ok_or_else(|| format!("missing string field {key}"))
    };
    let expected_str = req_str(&parsed, "expected_outcome")?;
    let expected_outcome = Outcome::parse(&expected_str)
        .ok_or_else(|| format!("unknown expected_outcome: {expected_str}"))?;
    let must_not = parsed
        .get("must_not")
        .and_then(Value::as_array)
        .ok_or("missing must_not array")?
        .iter()
        .map(|item| {
            item.as_str()
                .map(str::to_owned)
                .ok_or("invalid must_not item")
        })
        .collect::<Result<Vec<String>, _>>()?;
    let raw_steps = parsed
        .get("steps")
        .and_then(Value::as_array)
        .ok_or("missing steps array")?;
    let mut steps = Vec::with_capacity(raw_steps.len());
    for (idx, step) in raw_steps.iter().enumerate() {
        let status_u64 = step
            .get("status")
            .and_then(Value::as_u64)
            .ok_or_else(|| format!("step {idx} missing integer status"))?;
        let status =
            u16::try_from(status_u64).map_err(|_| format!("step {idx} status out of range"))?;
        let mut headers = BTreeMap::new();
        if let Some(hdr_map) = step.get("headers").and_then(Value::as_object) {
            for (k, v) in hdr_map {
                headers.insert(
                    k.clone(),
                    v.as_str()
                        .ok_or_else(|| format!("step {idx} header {k} must be a string"))?
                        .to_owned(),
                );
            }
        }
        let body = step.get("body").cloned();
        let body_raw = step
            .get("body_raw")
            .and_then(Value::as_str)
            .map(str::to_owned);
        let truncate_bytes = match step.get("truncate_bytes").and_then(Value::as_u64) {
            Some(n) => Some(
                usize::try_from(n).map_err(|_| format!("step {idx} truncate_bytes overflow"))?,
            ),
            None => None,
        };
        let close_without_response = step
            .get("close_without_response")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        if body.is_some() && body_raw.is_some() {
            return Err(format!(
                "scenario step {idx} cannot set both body and body_raw"
            ));
        }
        if close_without_response && (body.is_some() || body_raw.is_some()) {
            return Err(format!(
                "scenario step {idx} with close_without_response cannot set body or body_raw"
            ));
        }
        steps.push(ScenarioStep {
            method: req_str(step, "method")?,
            path_prefix: req_str(step, "path_prefix")?,
            status,
            headers,
            body,
            body_raw,
            truncate_bytes,
            close_without_response,
        });
    }

    Ok(Scenario {
        format: req_str(&parsed, "format")?,
        id: req_str(&parsed, "id")?,
        title: req_str(&parsed, "title")?,
        source_behavior: req_str(&parsed, "source_behavior")?,
        world_id: req_str(&parsed, "world_id")?,
        expected_outcome,
        must_not,
        steps,
    })
}

fn path_matches(actual: &str, prefix: &str) -> bool {
    if prefix == "/" {
        return actual.starts_with('/');
    }
    actual == prefix
        || actual.starts_with(&format!("{prefix}?"))
        || actual.starts_with(&format!("{prefix}/"))
}

fn status_reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        409 => "Conflict",
        410 => "Gone",
        412 => "Precondition Failed",
        422 => "Unprocessable Entity",
        429 => "Too Many Requests",
        500 => "Internal Server Error",
        503 => "Service Unavailable",
        _ => "Status",
    }
}

fn read_http_request(stream: &mut TcpStream) -> Result<(String, String), String> {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 2048];
    let head_end = loop {
        let n = stream
            .read(&mut chunk)
            .map_err(|e| format!("read request failed: {e}"))?;
        if n == 0 {
            return Err("unexpected EOF before HTTP request headers".to_owned());
        }
        buf.extend_from_slice(&chunk[..n]);
        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break pos + 4;
        }
        if buf.len() >= MAX_REQUEST_HEAD_BYTES {
            return Err("HTTP request headers exceeded 64 KiB limit".to_owned());
        }
    };
    let head_str = std::str::from_utf8(&buf[..head_end])
        .map_err(|_| "HTTP request headers were not valid UTF-8".to_owned())?;
    let mut lines = head_str.split("\r\n");
    let request_line = lines.next().ok_or("missing HTTP request line")?;
    let mut parts = request_line.split_whitespace();
    let method = parts.next().ok_or("missing HTTP method")?.to_owned();
    let path = parts.next().ok_or("missing HTTP path")?.to_owned();

    let mut content_length: usize = 0;
    for line in lines {
        if let Some((name, value)) = line.split_once(':')
            && name.trim().eq_ignore_ascii_case("content-length")
        {
            content_length = value
                .trim()
                .parse::<usize>()
                .map_err(|_| "invalid Content-Length".to_owned())?;
            if content_length > MAX_REQUEST_BODY_BYTES {
                return Err("request body exceeded 256 KiB limit".to_owned());
            }
        }
    }
    let already_read = buf.len().saturating_sub(head_end);
    let mut remaining = content_length.saturating_sub(already_read);
    while remaining > 0 {
        let to_read = remaining.min(chunk.len());
        let n = stream
            .read(&mut chunk[..to_read])
            .map_err(|e| format!("read request body failed: {e}"))?;
        if n == 0 {
            break;
        }
        remaining = remaining.saturating_sub(n);
    }
    Ok((method, path))
}

fn write_step_response(
    stream: &mut TcpStream,
    step: &ScenarioStep,
    origin: &str,
) -> Result<(), String> {
    if step.close_without_response {
        let _ = stream.shutdown(Shutdown::Both);
        return Ok(());
    }
    let body_bytes = if let Some(raw) = &step.body_raw {
        raw.replace("{{origin}}", origin).into_bytes()
    } else if let Some(json_body) = &step.body {
        let serialized = serde_json::to_string(json_body)
            .map_err(|_| "failed to serialize response JSON".to_owned())?;
        serialized.replace("{{origin}}", origin).into_bytes()
    } else {
        Vec::new()
    };

    let mut head = format!(
        "HTTP/1.1 {} {}\r\n",
        step.status,
        status_reason(step.status)
    );
    let mut has_content_type = false;
    let mut has_connection = false;
    for (name, value) in &step.headers {
        if name.eq_ignore_ascii_case("content-type") {
            has_content_type = true;
        }
        if name.eq_ignore_ascii_case("connection") {
            has_connection = true;
        }
        if !name.eq_ignore_ascii_case("content-length") {
            head.push_str(&format!("{name}: {value}\r\n"));
        }
    }
    if !has_content_type && !body_bytes.is_empty() {
        head.push_str("Content-Type: application/json\r\n");
    }
    if !has_connection {
        head.push_str("Connection: close\r\n");
    }
    head.push_str(&format!("Content-Length: {}\r\n\r\n", body_bytes.len()));

    let _ = stream.write_all(head.as_bytes());
    let send_len = step
        .truncate_bytes
        .map(|limit| limit.min(body_bytes.len()))
        .unwrap_or(body_bytes.len());
    let _ = stream.write_all(&body_bytes[..send_len]);
    let _ = stream.flush();
    let _ = stream.shutdown(Shutdown::Both);
    Ok(())
}

/// Serve all scripted steps of a fault scenario on a loopback TCP listener.
pub fn serve_scenario(
    scenario: &Scenario,
    listen: SocketAddr,
    timeout: Duration,
    report_path: Option<&Path>,
) -> Result<ScenarioTranscript, String> {
    if !listen.ip().is_loopback() {
        return Err("serve-scenario refuses non-loopback bind addresses".to_owned());
    }
    if timeout < Duration::from_secs(1) {
        return Err("timeout must be at least 1 second".to_owned());
    }
    let listener =
        TcpListener::bind(listen).map_err(|e| format!("failed to bind {listen}: {e}"))?;
    let local_addr = listener
        .local_addr()
        .map_err(|e| format!("failed to inspect listener address: {e}"))?;
    listener
        .set_nonblocking(true)
        .map_err(|e| format!("failed to configure listener: {e}"))?;

    let origin = format!("http://{local_addr}");
    println!("discovery {origin}/.well-known/agentciv");
    let _ = std::io::stdout().flush();

    let deadline = Instant::now() + timeout;
    let mut step_idx = 0usize;
    let mut requests = Vec::new();
    let mut mismatch = false;

    while step_idx < scenario.steps.len() && Instant::now() < deadline {
        match listener.accept() {
            Ok((mut stream, _)) => {
                let _ = stream.set_nonblocking(false);
                let remaining = deadline
                    .saturating_duration_since(Instant::now())
                    .min(Duration::from_secs(5));
                let _ = stream.set_read_timeout(Some(remaining.max(Duration::from_millis(100))));
                let _ = stream.set_write_timeout(Some(remaining.max(Duration::from_millis(100))));
                let Ok((method, path)) = read_http_request(&mut stream) else {
                    continue;
                };
                let step = &scenario.steps[step_idx];
                if method != step.method || !path_matches(&path, &step.path_prefix) {
                    let err_body = r#"{"code":"unexpected_request","status":500}"#;
                    let head = format!(
                        "HTTP/1.1 500 Internal Server Error\r\nContent-Type: application/problem+json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        err_body.len(),
                        err_body
                    );
                    let _ = stream.write_all(head.as_bytes());
                    let _ = stream.flush();
                    let _ = stream.shutdown(Shutdown::Both);
                    requests.push(RecordedRequest {
                        step_index: step_idx,
                        method,
                        path,
                        matched: false,
                        served_status: Some(500),
                        closed_without_response: false,
                    });
                    mismatch = true;
                    break;
                }
                write_step_response(&mut stream, step, &origin)?;
                requests.push(RecordedRequest {
                    step_index: step_idx,
                    method,
                    path,
                    matched: true,
                    served_status: if step.close_without_response {
                        None
                    } else {
                        Some(step.status)
                    },
                    closed_without_response: step.close_without_response,
                });
                step_idx += 1;
            }
            Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(5));
            }
            Err(err) => {
                return Err(format!("accept failed: {err}"));
            }
        }
    }

    let transcript = ScenarioTranscript {
        scenario_id: scenario.id.clone(),
        world_id: scenario.world_id.clone(),
        expected_outcome: scenario.expected_outcome,
        listen_origin: origin,
        served_steps: step_idx,
        total_steps: scenario.steps.len(),
        completed: !mismatch && step_idx == scenario.steps.len(),
        requests,
    };

    if let Some(out) = report_path {
        if let Ok(meta) = fs::symlink_metadata(out)
            && meta.file_type().is_symlink()
        {
            return Err(format!("refusing symlink report path: {}", out.display()));
        }
        let json_bytes = serde_json::to_vec_pretty(&transcript.to_json_value())
            .map_err(|_| "failed to serialize transcript".to_owned())?;
        fs::write(out, json_bytes)
            .map_err(|e| format!("failed to write transcript {}: {e}", out.display()))?;
    }
    Ok(transcript)
}
