//! Runnable participant CLI example for `collaboration.submit` (`#537`).
//!
//! Submits an `artifact_revision`, `objection`, `decline`, or `withdrawal` on
//! `endpoints.collaborate`, checks the host receipt, reads back the stored event
//! (or withdrawal tombstone) from `/events`, and prints verified JSON metadata.

use agentciv_commons::{
    ArtifactCitation, ArtifactRevisionDraft, CheckpointBasis, ClientProfile, CommonsClient,
    CommonsEvent, ContinuityNote, DeclineDraft, HttpWire, OUTSIDE_SYSTEMS_NOT_GRANTED,
    ObjectionDraft, PreparedSubmission, Receipt, SubmitOutcome, WithdrawalDraft,
};
use serde_json::{Map, Value, json};
use std::collections::BTreeSet;
use std::env;
use std::path::PathBuf;
use std::process::ExitCode;

const USAGE: &str = "usage: collaboration_submit <revision|objection|decline|withdrawal> --client-file PATH [OPTIONS]

Commands:
  revision    --client-file PATH --artifact-id ID --to PRINCIPAL [--to ...] --text TEXT
              [--media-type TYPE] [--aim TEXT --resume-hint TEXT]
              [--derived-from-principal P --derived-from-artifact ID --derived-from-revision N]
              [--checkpoint-root SHA256 --checkpoint-max-seq N]
              [--addresses-objection EVENT_ID] [--record-id ID] [--if-unchanged]
  objection   --client-file PATH --artifact-id ID --target-from PRINCIPAL --revision N
              --to PRINCIPAL [--to ...] --text TEXT [--record-id ID] [--if-unchanged]
  decline     --client-file PATH --artifact-id ID --target-from PRINCIPAL --revision N
              --to PRINCIPAL [--to ...] --text TEXT [--record-id ID] [--if-unchanged]
  withdrawal  --client-file PATH --artifact-id ID --target-from PRINCIPAL --revision N
              [--text TEXT] [--record-id ID] [--if-unchanged]";

const MAX_READBACK_PAGES: usize = 50;

#[derive(Clone, Debug, Eq, PartialEq)]
enum Command {
    Help,
    Run {
        client_file: PathBuf,
        if_unchanged: bool,
        act: Box<CollaborationAct>,
    },
}

#[derive(Clone, Debug, Eq, PartialEq)]
enum CollaborationAct {
    Revision {
        artifact_id: String,
        to: Vec<String>,
        media_type: String,
        text: String,
        record_id: Option<String>,
        continuity_note: Option<ContinuityNote>,
        derived_from: Option<ArtifactCitation>,
        basis: Option<CheckpointBasis>,
        addresses_objection: Vec<String>,
    },
    Objection {
        artifact_id: String,
        target_from: String,
        revision: u64,
        to: Vec<String>,
        text: String,
        record_id: Option<String>,
    },
    Decline {
        artifact_id: String,
        target_from: String,
        revision: u64,
        to: Vec<String>,
        text: String,
        record_id: Option<String>,
    },
    Withdrawal {
        artifact_id: String,
        target_from: String,
        revision: u64,
        text: Option<String>,
        record_id: Option<String>,
    },
}

impl CollaborationAct {
    fn as_str(&self) -> &'static str {
        match self {
            Self::Revision { .. } => "artifact_revision",
            Self::Objection { .. } => "objection",
            Self::Decline { .. } => "decline",
            Self::Withdrawal { .. } => "withdrawal",
        }
    }

    fn expected_event_kind(&self) -> &'static str {
        match self {
            Self::Revision { .. } => "artifact.recorded",
            Self::Objection { .. } => "objection.recorded",
            Self::Decline { .. } => "decline.recorded",
            Self::Withdrawal { .. } => "artifact.withdrawn",
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct CliError {
    code: String,
    status: Option<u16>,
    message: String,
}

impl CliError {
    fn new(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            status: None,
            message: message.into(),
        }
    }

    fn with_status(code: impl Into<String>, status: u16, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            status: Some(status),
            message: message.into(),
        }
    }
}

fn next_value(args: &[String], index: &mut usize, flag: &str) -> Result<String, CliError> {
    let next = index.saturating_add(1);
    let Some(val) = args.get(next) else {
        return Err(CliError::new(
            "invalid_args",
            format!("Flag `{flag}` requires a value."),
        ));
    };
    *index = next;
    Ok(val.clone())
}

fn set_once(slot: &mut Option<String>, flag: &str, value: String) -> Result<(), CliError> {
    if slot.replace(value).is_some() {
        return Err(CliError::new(
            "invalid_args",
            format!("Duplicate flag `{flag}`."),
        ));
    }
    Ok(())
}

fn parse_revision(raw: &str, flag: &str) -> Result<u64, CliError> {
    let parsed = raw.parse::<u64>().map_err(|_| {
        CliError::new(
            "invalid_args",
            format!("Flag `{flag}` must be a positive integer >= 1."),
        )
    })?;
    if parsed == 0 {
        return Err(CliError::new(
            "invalid_args",
            format!("Flag `{flag}` must be >= 1."),
        ));
    }
    Ok(parsed)
}

fn require_flag(val: Option<String>, flag: &str) -> Result<String, CliError> {
    val.ok_or_else(|| CliError::new("invalid_args", format!("Missing required `{flag}`.")))
}

fn parse_args(args: &[String]) -> Result<Command, CliError> {
    if args.is_empty() || args.iter().any(|arg| arg == "--help" || arg == "-h") {
        return if args.is_empty() {
            Err(CliError::new("invalid_args", USAGE))
        } else {
            Ok(Command::Help)
        };
    }

    let subcommand = args[0].as_str();
    if !matches!(
        subcommand,
        "revision" | "objection" | "decline" | "withdrawal"
    ) {
        return Err(CliError::new(
            "invalid_args",
            format!("Unknown subcommand `{subcommand}`.\n{USAGE}"),
        ));
    }

    let mut client_file: Option<String> = None;
    let mut artifact_id: Option<String> = None;
    let mut target_from: Option<String> = None;
    let mut revision_raw: Option<String> = None;
    let mut to: Vec<String> = Vec::new();
    let mut media_type: Option<String> = None;
    let mut text: Option<String> = None;
    let mut aim: Option<String> = None;
    let mut resume_hint: Option<String> = None;
    let mut derived_principal: Option<String> = None;
    let mut derived_artifact: Option<String> = None;
    let mut derived_rev_raw: Option<String> = None;
    let mut checkpoint_root: Option<String> = None;
    let mut checkpoint_seq_raw: Option<String> = None;
    let mut addresses_objection: Vec<String> = Vec::new();
    let mut record_id: Option<String> = None;
    let mut if_unchanged = false;

    let mut idx = 1usize;
    while idx < args.len() {
        let flag = args[idx].as_str();
        match flag {
            "--client-file" => {
                let val = next_value(args, &mut idx, flag)?;
                set_once(&mut client_file, flag, val)?;
            }
            "--artifact-id" => {
                let val = next_value(args, &mut idx, flag)?;
                set_once(&mut artifact_id, flag, val)?;
            }
            "--target-from" if subcommand != "revision" => {
                let val = next_value(args, &mut idx, flag)?;
                set_once(&mut target_from, flag, val)?;
            }
            "--revision" if subcommand != "revision" => {
                let val = next_value(args, &mut idx, flag)?;
                set_once(&mut revision_raw, flag, val)?;
            }
            "--to" if subcommand != "withdrawal" => {
                to.push(next_value(args, &mut idx, flag)?);
            }
            "--media-type" if subcommand == "revision" => {
                let val = next_value(args, &mut idx, flag)?;
                set_once(&mut media_type, flag, val)?;
            }
            "--text" => {
                let val = next_value(args, &mut idx, flag)?;
                set_once(&mut text, flag, val)?;
            }
            "--aim" if subcommand == "revision" => {
                let val = next_value(args, &mut idx, flag)?;
                set_once(&mut aim, flag, val)?;
            }
            "--resume-hint" if subcommand == "revision" => {
                let val = next_value(args, &mut idx, flag)?;
                set_once(&mut resume_hint, flag, val)?;
            }
            "--derived-from-principal" if subcommand == "revision" => {
                let val = next_value(args, &mut idx, flag)?;
                set_once(&mut derived_principal, flag, val)?;
            }
            "--derived-from-artifact" if subcommand == "revision" => {
                let val = next_value(args, &mut idx, flag)?;
                set_once(&mut derived_artifact, flag, val)?;
            }
            "--derived-from-revision" if subcommand == "revision" => {
                let val = next_value(args, &mut idx, flag)?;
                set_once(&mut derived_rev_raw, flag, val)?;
            }
            "--checkpoint-root" if subcommand == "revision" => {
                let val = next_value(args, &mut idx, flag)?;
                set_once(&mut checkpoint_root, flag, val)?;
            }
            "--checkpoint-max-seq" if subcommand == "revision" => {
                let val = next_value(args, &mut idx, flag)?;
                set_once(&mut checkpoint_seq_raw, flag, val)?;
            }
            "--addresses-objection" if subcommand == "revision" => {
                addresses_objection.push(next_value(args, &mut idx, flag)?);
            }
            "--record-id" => {
                let val = next_value(args, &mut idx, flag)?;
                set_once(&mut record_id, flag, val)?;
            }
            "--if-unchanged" => {
                if if_unchanged {
                    return Err(CliError::new("invalid_args", "Duplicate `--if-unchanged`."));
                }
                if_unchanged = true;
            }
            other => {
                return Err(CliError::new(
                    "invalid_args",
                    format!("Unsupported flag `{other}` for `{subcommand}`."),
                ));
            }
        }
        idx += 1;
    }

    let client_path = PathBuf::from(require_flag(client_file, "--client-file")?);
    let art_id = require_flag(artifact_id, "--artifact-id")?;

    let act = match subcommand {
        "revision" => {
            let continuity_note = match (aim, resume_hint) {
                (None, None) => None,
                (Some(a), Some(h)) => Some(ContinuityNote {
                    aim: a,
                    resume_hint: h,
                }),
                _ => {
                    return Err(CliError::new(
                        "invalid_args",
                        "`--aim` and `--resume-hint` must be supplied together.",
                    ));
                }
            };
            let derived_from = match (derived_principal, derived_artifact, derived_rev_raw) {
                (None, None, None) => None,
                (Some(p), Some(a), Some(r)) => Some(ArtifactCitation {
                    from: p,
                    artifact_id: a,
                    revision: parse_revision(&r, "--derived-from-revision")?,
                }),
                _ => {
                    return Err(CliError::new(
                        "invalid_args",
                        "`--derived-from-principal`, `--derived-from-artifact`, and `--derived-from-revision` must all be supplied together.",
                    ));
                }
            };
            let basis = match (checkpoint_root, checkpoint_seq_raw) {
                (None, None) => None,
                (Some(root), Some(seq)) => Some(CheckpointBasis {
                    checkpoint_root_sha256: root,
                    max_sequence: parse_revision(&seq, "--checkpoint-max-seq")?,
                }),
                _ => {
                    return Err(CliError::new(
                        "invalid_args",
                        "`--checkpoint-root` and `--checkpoint-max-seq` must be supplied together.",
                    ));
                }
            };
            CollaborationAct::Revision {
                artifact_id: art_id,
                to,
                media_type: media_type.unwrap_or_else(|| "text/markdown".to_owned()),
                text: require_flag(text, "--text")?,
                record_id,
                continuity_note,
                derived_from,
                basis,
                addresses_objection,
            }
        }
        "objection" => CollaborationAct::Objection {
            artifact_id: art_id,
            target_from: require_flag(target_from, "--target-from")?,
            revision: parse_revision(&require_flag(revision_raw, "--revision")?, "--revision")?,
            to,
            text: require_flag(text, "--text")?,
            record_id,
        },
        "decline" => CollaborationAct::Decline {
            artifact_id: art_id,
            target_from: require_flag(target_from, "--target-from")?,
            revision: parse_revision(&require_flag(revision_raw, "--revision")?, "--revision")?,
            to,
            text: require_flag(text, "--text")?,
            record_id,
        },
        "withdrawal" => CollaborationAct::Withdrawal {
            artifact_id: art_id,
            target_from: require_flag(target_from, "--target-from")?,
            revision: parse_revision(&require_flag(revision_raw, "--revision")?, "--revision")?,
            text,
            record_id,
        },
        _ => unreachable!(),
    };

    Ok(Command::Run {
        client_file: client_path,
        if_unchanged,
        act: Box::new(act),
    })
}

fn text_body(text: &str) -> Map<String, Value> {
    let mut map = Map::new();
    map.insert("text".to_owned(), Value::String(text.to_owned()));
    map
}

fn prepare_act<W: HttpWire>(
    client: &mut CommonsClient<W>,
    act: &CollaborationAct,
) -> Result<PreparedSubmission, CliError> {
    let res = match act {
        CollaborationAct::Revision {
            artifact_id,
            to,
            media_type,
            text,
            record_id,
            continuity_note,
            derived_from,
            basis,
            addresses_objection,
        } => client.prepare_artifact_revision(&ArtifactRevisionDraft {
            artifact_id: artifact_id.clone(),
            to: to.clone(),
            media_type: media_type.clone(),
            body: text_body(text),
            id: record_id.clone(),
            continuity_note: continuity_note.clone(),
            derived_from: derived_from.clone(),
            supersedes: Vec::new(),
            basis: basis.clone(),
            addresses_objection: addresses_objection.clone(),
        }),
        CollaborationAct::Objection {
            artifact_id,
            target_from,
            revision,
            to,
            text,
            record_id,
        } => client.prepare_objection(&ObjectionDraft {
            artifact_id: artifact_id.clone(),
            target_from: target_from.clone(),
            revision: *revision,
            to: to.clone(),
            body: text_body(text),
            id: record_id.clone(),
        }),
        CollaborationAct::Decline {
            artifact_id,
            target_from,
            revision,
            to,
            text,
            record_id,
        } => client.prepare_decline(&DeclineDraft {
            artifact_id: artifact_id.clone(),
            target_from: target_from.clone(),
            revision: *revision,
            to: to.clone(),
            body: text_body(text),
            id: record_id.clone(),
        }),
        CollaborationAct::Withdrawal {
            artifact_id,
            target_from,
            revision,
            text,
            record_id,
        } => client.prepare_withdrawal(&WithdrawalDraft {
            artifact_id: artifact_id.clone(),
            target_from: target_from.clone(),
            revision: *revision,
            body: text.as_deref().map(text_body),
            id: record_id.clone(),
        }),
    };
    res.map_err(|err| CliError {
        code: err.code,
        status: err.status,
        message: err.message,
    })
}

fn find_event_by_id<W: HttpWire>(
    client: &mut CommonsClient<W>,
    event_id: &str,
) -> Result<CommonsEvent, CliError> {
    let mut cursor: Option<String> = None;
    let mut seen_cursors = BTreeSet::new();
    for _ in 0..MAX_READBACK_PAGES {
        let page = client
            .events(cursor.as_deref(), false)
            .map_err(|err| CliError {
                code: err.code,
                status: err.status,
                message: err.message,
            })?;
        if let Some(found) = page.events.into_iter().find(|ev| ev.id == event_id) {
            return Ok(found);
        }
        if !page.has_more {
            break;
        }
        if !seen_cursors.insert(page.next_cursor.clone()) {
            return Err(CliError::new(
                "readback_loop",
                "Host returned repeated cursor while verifying receipt.",
            ));
        }
        cursor = Some(page.next_cursor);
    }
    Err(CliError::new(
        "stored_record_unavailable",
        "Receipt event was not found when reading back host history.",
    ))
}

fn verify_readback(
    act: &CollaborationAct,
    principal: &str,
    receipt: &Receipt,
    event: &CommonsEvent,
) -> Result<(), CliError> {
    if event.world != receipt.world || event.sequence != receipt.sequence {
        return Err(CliError::new(
            "stored_record_changed",
            "Readback event world or sequence differs from the host receipt.",
        ));
    }
    let expected_kind = act.expected_event_kind();
    if event.kind != expected_kind {
        return Err(CliError::new(
            "stored_record_changed",
            format!(
                "Expected event kind `{expected_kind}`, observed `{}`.",
                event.kind
            ),
        ));
    }
    match act {
        CollaborationAct::Withdrawal { .. } => {
            if !event.body.as_object().is_some_and(Map::is_empty) {
                return Err(CliError::new(
                    "stored_record_changed",
                    "Withdrawn revision event must carry an empty tombstone body.",
                ));
            }
        }
        CollaborationAct::Revision { .. } => {
            if event.actor != principal {
                return Err(CliError::new(
                    "stored_record_changed",
                    "Readback event actor differs from the submitting principal.",
                ));
            }
            let stored = &event.body["artifact_revision"];
            if stored["id"].as_str() != Some(receipt.record_id.as_str())
                || stored["revision"].as_u64() != receipt.revision
                || receipt.revision.is_none()
            {
                return Err(CliError::new(
                    "stored_record_changed",
                    "Stored artifact_revision id or assigned revision differs from the receipt.",
                ));
            }
        }
        CollaborationAct::Objection { .. } | CollaborationAct::Decline { .. } => {
            if event.actor != principal {
                return Err(CliError::new(
                    "stored_record_changed",
                    "Readback event actor differs from the submitting principal.",
                ));
            }
            let field = act.as_str();
            if event.body[field]["id"].as_str() != Some(receipt.record_id.as_str()) {
                return Err(CliError::new(
                    "stored_record_changed",
                    format!("Stored `{field}` record id differs from the receipt."),
                ));
            }
        }
    }
    Ok(())
}

fn execute_with_client<W: HttpWire>(
    client: &mut CommonsClient<W>,
    if_unchanged: bool,
    act: &CollaborationAct,
) -> Result<Value, CliError> {
    let disc = client.discover().map_err(|err| CliError {
        code: err.code,
        status: err.status,
        message: err.message,
    })?;
    if !disc.capabilities.contains("collaboration.submit") || disc.collaborate_url.is_none() {
        return Err(CliError::new(
            "collaboration_unavailable",
            "Host does not advertise collaboration.submit and endpoints.collaborate.",
        ));
    }

    let condition = if if_unchanged {
        let page = client.events(None, true).map_err(|err| CliError {
            code: err.code,
            status: err.status,
            message: err.message,
        })?;
        Some(page.condition.ok_or_else(|| {
            CliError::new(
                "prefix_condition_unavailable",
                "Host did not return a complete prefix condition for conditional submission.",
            )
        })?)
    } else {
        None
    };

    let prepared = prepare_act(client, act)?;
    let receipt = match client.submit_collaboration(&prepared, condition.as_ref()) {
        SubmitOutcome::Recorded(r) => r,
        SubmitOutcome::Refused {
            code,
            status,
            message,
        } => return Err(CliError::with_status(code, status, message)),
        SubmitOutcome::NotRecorded { code, message } => {
            return Err(CliError::with_status(code, 412, message));
        }
        SubmitOutcome::IdConflict { message } => {
            return Err(CliError::with_status("id_conflict", 409, message));
        }
        SubmitOutcome::NotSent(err) => {
            return Err(CliError {
                code: err.code,
                status: err.status,
                message: err.message,
            });
        }
        SubmitOutcome::Uncertain => {
            return Err(CliError::new(
                "uncertain",
                "Submission outcome is uncertain after transport interruption.",
            ));
        }
        SubmitOutcome::UnusableReceipt => {
            return Err(CliError::with_status(
                "unusable_receipt",
                200,
                "Host returned an unusable collaboration receipt.",
            ));
        }
        SubmitOutcome::Unknown { status, code } => {
            return Err(CliError::with_status(
                code,
                status,
                "Host returned an unexpected status.",
            ));
        }
    };

    let event = find_event_by_id(client, &receipt.event_id)?;
    let principal = client.profile().principal.clone();
    verify_readback(act, &principal, &receipt, &event)?;

    Ok(json!({
        "status": "verified",
        "act": act.as_str(),
        "conditional": condition.is_some(),
        "receipt": {
            "world": receipt.world,
            "record_id": receipt.record_id,
            "event_id": receipt.event_id,
            "sequence": receipt.sequence,
            "revision": receipt.revision,
        },
        "event": {
            "id": event.id,
            "sequence": event.sequence,
            "kind": event.kind,
            "actor": event.actor,
            "content_trust": event.content_trust,
        },
        "outside_systems": OUTSIDE_SYSTEMS_NOT_GRANTED,
    }))
}

fn run_cli(args: &[String]) -> Result<Option<Value>, CliError> {
    match parse_args(args)? {
        Command::Help => Ok(None),
        Command::Run {
            client_file,
            if_unchanged,
            act,
        } => {
            let profile = ClientProfile::load(&client_file).map_err(|err| CliError {
                code: err.code,
                status: err.status,
                message: err.message,
            })?;
            let mut client = CommonsClient::new(profile);
            execute_with_client(&mut client, if_unchanged, &act).map(Some)
        }
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    match run_cli(&args) {
        Ok(None) => {
            println!("{USAGE}");
            ExitCode::SUCCESS
        }
        Ok(Some(doc)) => {
            println!("{doc}");
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!(
                "{}",
                json!({
                    "status": "error",
                    "code": err.code,
                    "http_status": err.status,
                    "message": err.message,
                })
            );
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
#[path = "../../../reference/host/test_support/python.rs"]
mod python;

#[cfg(test)]
mod tests {
    use super::*;
    use agentciv_commons::{Method, WireError};
    use agentciv_host::{TestHost, load_config, start_test_host};
    use std::io::BufRead;
    use std::path::Path;
    use std::process::{Child, Stdio};
    use std::sync::Mutex;
    use tempfile::TempDir;

    const WORLD: &str = "civ:collab-cli-test";

    fn s(items: &[&str]) -> Vec<String> {
        items.iter().map(|item| (*item).to_owned()).collect()
    }

    #[allow(dead_code)]
    enum HostHandle {
        Rust(tokio::runtime::Runtime, TestHost),
        Python(Child),
    }

    impl Drop for HostHandle {
        fn drop(&mut self) {
            if let Self::Python(child) = self {
                let _ = child.kill();
                let _ = child.wait();
            }
        }
    }

    struct Room {
        _host: HostHandle,
        origin: String,
        dir: TempDir,
    }

    impl Room {
        fn setup(extra_python: bool) -> (TempDir, PathBuf) {
            let dir = TempDir::new().unwrap();
            let cfg_path = dir.path().join("host.json");
            let mut creds = vec![
                json!({"principal": "agent:a", "token": "tok-a-0123456789abcdef", "read": true, "write": true}),
                json!({"principal": "agent:b", "token": "tok-b-0123456789abcdef", "read": true, "write": true}),
            ];
            if extra_python {
                creds.push(json!({"principal": "agent:r", "token": "tok-r-0123456789abcdef", "read": true, "write": false}));
            }
            std::fs::write(
                &cfg_path,
                json!({
                    "world_id": WORLD,
                    "title": "Collaboration CLI Test",
                    "database_path": dir.path().join("world.sqlite"),
                    "listen": "127.0.0.1:0",
                    "visibility": "members",
                    "retention_seconds": 86400,
                    "max_payload_bytes": 16384,
                    "credentials": creds,
                })
                .to_string(),
            )
            .unwrap();
            (dir, cfg_path)
        }

        fn start_rust() -> Self {
            let (dir, cfg_path) = Self::setup(false);
            let cfg = load_config(&cfg_path).unwrap();
            let rt = tokio::runtime::Builder::new_multi_thread()
                .worker_threads(1)
                .enable_all()
                .build()
                .unwrap();
            let host = rt.block_on(start_test_host(cfg)).unwrap();
            let origin = host
                .discovery
                .trim_end_matches("/.well-known/agentciv")
                .to_owned();
            Self {
                _host: HostHandle::Rust(rt, host),
                origin,
                dir,
            }
        }

        fn start_python() -> Self {
            let (dir, cfg_path) = Self::setup(true);
            let script = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../../implementations/http-commons-python/host.py");
            let mut child = std::process::Command::new(super::python::interpreter())
                .arg(script)
                .arg("--config")
                .arg(&cfg_path)
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::inherit())
                .spawn()
                .expect("spawn python host");
            let mut stdout = std::io::BufReader::new(child.stdout.take().unwrap());
            let mut line = String::new();
            let mut origin = None;
            while stdout.read_line(&mut line).unwrap_or(0) > 0 {
                if let Some(url) = line.trim().strip_prefix("discovery ") {
                    origin = Some(url.trim_end_matches("/.well-known/agentciv").to_owned());
                    break;
                }
                line.clear();
            }
            Self {
                _host: HostHandle::Python(child),
                origin: origin.expect("python discovery"),
                dir,
            }
        }

        fn write_client_file(&self, who: &str) -> PathBuf {
            let path = self.dir.path().join(format!("client-{who}.json"));
            std::fs::write(
                &path,
                json!({
                    "origin": self.origin,
                    "world": WORLD,
                    "principal": format!("agent:{who}"),
                    "token": format!("tok-{who}-0123456789abcdef"),
                })
                .to_string(),
            )
            .unwrap();
            path
        }
    }

    fn verify_all_acts_against_room(room: &Room) {
        let alice_file = room.write_client_file("a");
        let bob_file = room.write_client_file("b");
        let alice_str = alice_file.to_string_lossy().into_owned();
        let bob_str = bob_file.to_string_lossy().into_owned();

        // 1. Revision with continuity note and --if-unchanged.
        let rev1 = run_cli(&s(&[
            "revision",
            "--client-file",
            &alice_str,
            "--artifact-id",
            "artifact:guide",
            "--to",
            "agent:b",
            "--media-type",
            "text/markdown",
            "--text",
            "Initial guide text",
            "--aim",
            "Document source checks",
            "--resume-hint",
            "Review citations next",
            "--if-unchanged",
        ]))
        .unwrap()
        .unwrap();
        assert_eq!(rev1["status"], "verified");
        assert_eq!(rev1["receipt"]["revision"], 1);
        assert_eq!(rev1["event"]["kind"], "artifact.recorded");
        assert_eq!(rev1["outside_systems"], OUTSIDE_SYSTEMS_NOT_GRANTED);

        // 2. Objection citing Alice's revision 1.
        let obj = run_cli(&s(&[
            "objection",
            "--client-file",
            &bob_str,
            "--artifact-id",
            "artifact:guide",
            "--target-from",
            "agent:a",
            "--revision",
            "1",
            "--to",
            "agent:a",
            "--text",
            "Cite the primary fixture explicitly.",
        ]))
        .unwrap()
        .unwrap();
        assert_eq!(obj["event"]["kind"], "objection.recorded");
        let obj_event_id = obj["receipt"]["event_id"].as_str().unwrap().to_owned();

        // 3. Derived revision addressing the objection.
        let rev_derived = run_cli(&s(&[
            "revision",
            "--client-file",
            &bob_str,
            "--artifact-id",
            "artifact:guide-remix",
            "--to",
            "agent:a",
            "--text",
            "Updated remix addressing objection.",
            "--derived-from-principal",
            "agent:a",
            "--derived-from-artifact",
            "artifact:guide",
            "--derived-from-revision",
            "1",
            "--addresses-objection",
            &obj_event_id,
        ]))
        .unwrap()
        .unwrap();
        assert_eq!(rev_derived["receipt"]["revision"], 1);
        assert_eq!(rev_derived["event"]["kind"], "artifact.recorded");

        // 4. Decline citing Alice's revision 1.
        let dec = run_cli(&s(&[
            "decline",
            "--client-file",
            &bob_str,
            "--artifact-id",
            "artifact:guide",
            "--target-from",
            "agent:a",
            "--revision",
            "1",
            "--to",
            "agent:a",
            "--text",
            "Declining direct upstream edit.",
        ]))
        .unwrap()
        .unwrap();
        assert_eq!(dec["event"]["kind"], "decline.recorded");

        // 5. Forbidden withdrawal by Bob is refused with 403.
        let bad_wdr = run_cli(&s(&[
            "withdrawal",
            "--client-file",
            &bob_str,
            "--artifact-id",
            "artifact:guide",
            "--target-from",
            "agent:a",
            "--revision",
            "1",
        ]))
        .unwrap_err();
        assert_eq!(bad_wdr.status, Some(403));

        // 6. Author withdrawal by Alice verifies tombstone readback.
        let wdr = run_cli(&s(&[
            "withdrawal",
            "--client-file",
            &alice_str,
            "--artifact-id",
            "artifact:guide",
            "--target-from",
            "agent:a",
            "--revision",
            "1",
            "--text",
            "Withdrawn after remix.",
        ]))
        .unwrap()
        .unwrap();
        assert_eq!(wdr["event"]["kind"], "artifact.withdrawn");
        assert_eq!(wdr["receipt"]["event_id"], rev1["receipt"]["event_id"]);
    }

    #[test]
    fn cli_submits_and_verifies_all_collaboration_acts_against_rust_and_python_hosts() {
        let rust_room = Room::start_rust();
        verify_all_acts_against_room(&rust_room);

        let python_room = Room::start_python();
        verify_all_acts_against_room(&python_room);
    }

    #[test]
    fn cli_parser_rejects_invalid_and_partial_flags() {
        assert_eq!(run_cli(&s(&["--help"])).unwrap(), None);
        assert!(parse_args(&[]).is_err());
        assert!(parse_args(&s(&["unknown"])).is_err());
        assert!(parse_args(&s(&["revision", "--client-file"])).is_err());
        assert!(
            parse_args(&s(&[
                "revision",
                "--client-file",
                "a",
                "--client-file",
                "b"
            ]))
            .is_err()
        );
        assert!(parse_args(&s(&["revision", "--client-file", "a", "--bogus", "1"])).is_err());
        assert!(
            parse_args(&s(&[
                "revision",
                "--client-file",
                "a",
                "--if-unchanged",
                "--if-unchanged"
            ]))
            .is_err()
        );
        assert!(
            parse_args(&s(&[
                "revision",
                "--client-file",
                "a",
                "--artifact-id",
                "art",
                "--to",
                "b",
                "--text",
                "hi",
                "--aim",
                "only-aim"
            ]))
            .is_err()
        );
        assert!(
            parse_args(&s(&[
                "revision",
                "--client-file",
                "a",
                "--artifact-id",
                "art",
                "--to",
                "b",
                "--text",
                "hi",
                "--derived-from-principal",
                "a"
            ]))
            .is_err()
        );
        assert!(
            parse_args(&s(&[
                "revision",
                "--client-file",
                "a",
                "--artifact-id",
                "art",
                "--to",
                "b",
                "--text",
                "hi",
                "--checkpoint-root",
                &"0".repeat(64)
            ]))
            .is_err()
        );
        assert!(
            parse_args(&s(&[
                "objection",
                "--client-file",
                "a",
                "--artifact-id",
                "art",
                "--target-from",
                "a",
                "--revision",
                "0",
                "--to",
                "b",
                "--text",
                "x"
            ]))
            .is_err()
        );
        assert!(
            parse_args(&s(&[
                "decline",
                "--client-file",
                "a",
                "--artifact-id",
                "art",
                "--target-from",
                "a",
                "--revision",
                "abc",
                "--to",
                "b",
                "--text",
                "x"
            ]))
            .is_err()
        );
        assert!(
            run_cli(&s(&[
                "withdrawal",
                "--client-file",
                Path::new("missing-client.json").to_str().unwrap(),
                "--artifact-id",
                "art",
                "--target-from",
                "agent:a",
                "--revision",
                "1",
            ]))
            .is_err()
        );

        let parsed = parse_args(&s(&[
            "revision",
            "--client-file",
            "c.json",
            "--artifact-id",
            "art",
            "--to",
            "agent:b",
            "--text",
            "hello",
            "--record-id",
            "rec:1",
            "--checkpoint-root",
            &"a".repeat(64),
            "--checkpoint-max-seq",
            "4",
        ]))
        .unwrap();
        assert!(matches!(parsed, Command::Run { .. }));
    }

    struct ScriptWire(Mutex<Vec<Result<(u16, Vec<u8>), WireError>>>);

    impl HttpWire for ScriptWire {
        fn request(
            &self,
            _method: Method,
            _url: &str,
            _bearer_token: Option<&str>,
            _body: Option<&[u8]>,
            _headers: &[(&str, &str)],
        ) -> Result<(u16, Vec<u8>), WireError> {
            self.0.lock().unwrap().remove(0)
        }
    }

    fn ok_json(doc: Value) -> Result<(u16, Vec<u8>), WireError> {
        Ok((200, doc.to_string().into_bytes()))
    }

    fn world_doc(with_collab: bool) -> Value {
        let caps = if with_collab {
            json!(["events.read", "messages.submit", "collaboration.submit"])
        } else {
            json!(["events.read", "messages.submit"])
        };
        let mut endpoints = json!({
            "events": "http://127.0.0.1:8787/events",
            "submit": "http://127.0.0.1:8787/submit",
        });
        if with_collab {
            endpoints["collaborate"] = json!("http://127.0.0.1:8787/collaborate");
        }
        json!({
            "type": "world",
            "profile": "http-commons/0.1-draft",
            "id": WORLD,
            "title": "Unit",
            "capabilities": caps,
            "endpoints": endpoints,
            "history": {"visibility": "members"},
            "limits": {"max_payload_bytes": 4096},
        })
    }

    #[test]
    fn cli_handles_outcome_and_readback_failures_cleanly() {
        let profile =
            ClientProfile::with_token("http://127.0.0.1:8787", WORLD, "agent:a", "tok").unwrap();
        let rev_act = CollaborationAct::Revision {
            artifact_id: "art:1".to_owned(),
            to: vec!["agent:b".to_owned()],
            media_type: "text/plain".to_owned(),
            text: "hi".to_owned(),
            record_id: Some("rec:1".to_owned()),
            continuity_note: None,
            derived_from: None,
            basis: None,
            addresses_objection: Vec::new(),
        };

        // Missing collaboration capability.
        let mut no_collab = CommonsClient::with_wire(
            profile.clone(),
            ScriptWire(Mutex::new(vec![ok_json(world_doc(false))])),
        );
        assert_eq!(
            execute_with_client(&mut no_collab, false, &rev_act)
                .unwrap_err()
                .code,
            "collaboration_unavailable"
        );

        // Conditional prefix unavailable when has_more=true.
        let mut no_cond = CommonsClient::with_wire(
            profile.clone(),
            ScriptWire(Mutex::new(vec![
                ok_json(world_doc(true)),
                ok_json(json!({
                    "type": "event_page",
                    "protocol_version": "0.1-draft",
                    "world": WORLD,
                    "events": [],
                    "next_cursor": "1",
                    "has_more": true,
                    "prefix_sha256": "0".repeat(64),
                })),
            ])),
        );
        assert_eq!(
            execute_with_client(&mut no_cond, true, &rev_act)
                .unwrap_err()
                .code,
            "prefix_condition_unavailable"
        );

        // Outcomes: Uncertain, UnusableReceipt, IdConflict, NotRecorded, Unknown.
        for (outcome_resp, cond, expected_code) in [
            (Err(WireError::Uncertain), false, "uncertain"),
            (
                ok_json(json!({"type": "receipt"})),
                false,
                "unusable_receipt",
            ),
            (
                Ok((409, json!({"code": "id_conflict"}).to_string().into_bytes())),
                false,
                "id_conflict",
            ),
            (
                Ok((
                    412,
                    json!({"code": "prefix_changed"}).to_string().into_bytes(),
                )),
                true,
                "prefix_changed",
            ),
            (Ok((502, b"{}".to_vec())), false, "http_502"),
        ] {
            let mut responses = vec![ok_json(world_doc(true))];
            if cond {
                responses.push(ok_json(json!({
                    "type": "event_page",
                    "protocol_version": "0.1-draft",
                    "world": WORLD,
                    "events": [],
                    "next_cursor": "1",
                    "has_more": false,
                    "prefix_sha256": "0".repeat(64),
                })));
            }
            responses.push(outcome_resp);
            let mut c =
                CommonsClient::with_wire(profile.clone(), ScriptWire(Mutex::new(responses)));
            assert_eq!(
                execute_with_client(&mut c, cond, &rev_act)
                    .unwrap_err()
                    .code,
                expected_code
            );
        }

        // Readback verification rejects mismatched event or non-empty withdrawal body.
        let good_rcpt_doc = json!({
            "type": "receipt",
            "status": "recorded",
            "world": WORLD,
            "record_id": "rec:1",
            "event_id": "ev:1",
            "sequence": 1,
            "revision": 1,
        });
        let mut bad_readback = CommonsClient::with_wire(
            profile.clone(),
            ScriptWire(Mutex::new(vec![
                ok_json(world_doc(true)),
                ok_json(good_rcpt_doc.clone()),
                ok_json(json!({
                    "type": "event_page",
                    "protocol_version": "0.1-draft",
                    "world": WORLD,
                    "events": [],
                    "next_cursor": "0",
                    "has_more": false,
                })),
            ])),
        );
        assert_eq!(
            execute_with_client(&mut bad_readback, false, &rev_act)
                .unwrap_err()
                .code,
            "stored_record_unavailable"
        );

        let wdr_act = CollaborationAct::Withdrawal {
            artifact_id: "art:1".to_owned(),
            target_from: "agent:a".to_owned(),
            revision: 1,
            text: None,
            record_id: Some("rec:1".to_owned()),
        };
        let mut non_empty_tombstone = CommonsClient::with_wire(
            profile,
            ScriptWire(Mutex::new(vec![
                ok_json(world_doc(true)),
                ok_json(good_rcpt_doc),
                ok_json(json!({
                    "type": "event_page",
                    "protocol_version": "0.1-draft",
                    "world": WORLD,
                    "events": [{
                        "id": "ev:1",
                        "sequence": 1,
                        "timestamp": "2026-12-25T00:00:00Z",
                        "world": WORLD,
                        "kind": "artifact.withdrawn",
                        "actor": "agent:a",
                        "body": {"leftover": true},
                    }],
                    "next_cursor": "1",
                    "has_more": false,
                })),
            ])),
        );
        assert_eq!(
            execute_with_client(&mut non_empty_tombstone, false, &wdr_act)
                .unwrap_err()
                .code,
            "stored_record_changed"
        );
    }
}
