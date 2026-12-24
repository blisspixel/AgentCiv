use std::env;
use std::io::Write;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use agentciv_host::backup::{
    RestoreArgs, SnapshotArgs, restore as run_backup_restore, snapshot as run_backup_snapshot,
    verify_snapshot as run_backup_verify,
};
use agentciv_host::listener::{BoundedListener, DEFAULT_LIMITS};
use agentciv_host::mls_relay::{DEFAULT_RETENTION_SECONDS, MlsRelayStore, PROFILE_ID, RelayConfig};
use agentciv_host::mls_relay_http::{self, MlsRelayState};
use agentciv_host::setup::{
    InitArgs, InviteArgs, check as run_setup_check, init as run_setup_init,
    invite as run_setup_invite,
};
use agentciv_host::{Visibility, load_checkpoint_signing_key, load_config, serve};
use serde_json::json;
use tokio::net::TcpListener;

const USAGE: &str = "usage: agentciv-host --config CONFIG\n\
       agentciv-host init --state DIR --world ID --member PRINCIPAL [OPTIONS]\n\
       agentciv-host invite --state DIR --member PRINCIPAL [OPTIONS]\n\
       agentciv-host check --config CONFIG [--json]\n\
       agentciv-host snapshot --config CONFIG --out DIR [--snapshot-id ID] [--json]\n\
       agentciv-host verify-snapshot --snapshot DIR [--json]\n\
       agentciv-host restore --snapshot DIR --config CONFIG --out-state DIR [OPTIONS]\n\
       agentciv-host mls-relay --db PATH [OPTIONS]\n\
A configuration file (--config) is produced by `agentciv-host init` or the local room wrapper (docs/LOCAL_ENCOUNTER.md).";

const INIT_USAGE: &str = "usage: agentciv-host init --state DIR --world WORLD_ID --member PRINCIPAL [OPTIONS]\n\
Initialize a loopback HTTP Commons host configuration and private client profile files.\n\
Options:\n\
  --state DIR                  Required private room state directory\n\
  --world WORLD_ID             Required world identifier (e.g. civ:studio)\n\
  --member PRINCIPAL           Read+write participant principal (repeatable)\n\
  --reader PRINCIPAL           Read-only participant principal (repeatable)\n\
  --title TITLE                Room title (default: AgentCiv Commons)\n\
  --listen ADDR                Loopback socket IP:PORT (default: 127.0.0.1:8787)\n\
  --public-origin URL          Optional canonical https://origin[:port] behind a TLS proxy\n\
  --visibility VIS             addressed | members | sender_only (default: addressed)\n\
  --retention-seconds N        Minimum retention in seconds (default: 86400)\n\
  --max-payload-bytes N        Max request payload bytes (default: 65536)\n\
  --charter PATH               Optional charter text/markdown file path\n\
  --oversight-notice PATH      Optional oversight notice JSON file path\n\
  --attachments-dir PATH       Optional private attachment directory (disabled by default)\n\
  --json                       Print JSON summary (never prints bearer tokens)\n\
  --help, -h                   Show this help message";

const INVITE_USAGE: &str = "usage: agentciv-host invite --state DIR --member PRINCIPAL [OPTIONS]\n\
Mint a credential for one new participant and emit a private client profile file.\n\
Options:\n\
  --state DIR                  Required existing room state directory\n\
  --member PRINCIPAL           Required new participant principal\n\
  --read-only                  Grant read access without write access\n\
  --out FILE                   Optional destination client JSON file (refuses overwrite)\n\
  --json                       Print JSON summary (never prints bearer tokens)\n\
  --help, -h                   Show this help message";

const CHECK_USAGE: &str = "usage: agentciv-host check --config CONFIG [--json]\n\
Validate configuration, database readiness, and optional attachment storage state.\n\
Options:\n\
  --config CONFIG              Required host configuration JSON file\n\
  --json                       Print structured JSON report\n\
  --help, -h                   Show this help message";

const SNAPSHOT_USAGE: &str = "usage: agentciv-host snapshot --config CONFIG --out DIR [OPTIONS]\n\
Create a paired SQLite and attachment object snapshot without copying secrets.\n\
Options:\n\
  --config CONFIG              Required host configuration JSON file\n\
  --out DIR                    Required private destination parent directory\n\
  --snapshot-id ID             Optional ASCII snapshot identifier ([A-Za-z0-9._-], <=64)\n\
  --json                       Print structured JSON summary\n\
  --help, -h                   Show this help message";

const VERIFY_SNAPSHOT_USAGE: &str = "usage: agentciv-host verify-snapshot --snapshot DIR [--json]\n\
Verify snapshot manifest, SQLite integrity/hash, and attachment object parity.\n\
Options:\n\
  --snapshot DIR               Required snapshot directory containing manifest.json\n\
  --json                       Print structured JSON verification report\n\
  --help, -h                   Show this help message";

const RESTORE_USAGE: &str = "usage: agentciv-host restore --snapshot DIR --config CONFIG --out-state DIR [OPTIONS]\n\
Restore a verified snapshot into a fresh state directory while preserving current grants from --config.\n\
Options:\n\
  --snapshot DIR               Required verified snapshot directory\n\
  --config CONFIG              Required authoritative current host configuration JSON file\n\
  --out-state DIR              Required absent or empty private state directory\n\
  --allow-chat-only-on-attachment-mismatch  Restore verified chat with attachments disabled on object mismatch\n\
  --json                       Print structured JSON summary (never prints bearer tokens)\n\
  --help, -h                   Show this help message";

const MLS_RELAY_USAGE: &str = "usage: agentciv-host mls-relay --db PATH [OPTIONS]\n\
Run the opt-in loopback PQ-MLS Delivery Service relay (mls-relay/0.1-draft).\n\
Options:\n\
  --db PATH                    Required SQLite database path\n\
  --host ADDR                  Loopback bind IP (127.0.0.1 or ::1; default: 127.0.0.1)\n\
  --port PORT                  TCP port (0..=65535, 0 for ephemeral; default: 8788)\n\
  --retention-seconds SECONDS  Hard TTL in seconds (60..=86400; default: 86400)\n\
  --writes-enabled             Enable mutating relay routes (default: disabled / 503)\n\
  --checkpoint-signing-key PATH Optional seal key file for signed per-group checkpoint heads\n\
  --help, -h                   Show this help message";

const MIN_RETENTION_SECONDS: i64 = 60;
const DEFAULT_MLS_RELAY_PORT: u16 = 8788;

#[derive(Debug, Eq, PartialEq)]
struct MlsRelayCliArgs {
    db: PathBuf,
    host: IpAddr,
    port: u16,
    retention_seconds: i64,
    writes_enabled: bool,
    checkpoint_signing_key: Option<PathBuf>,
}

#[derive(Debug, Eq, PartialEq)]
enum MlsRelayParseOutcome {
    Help,
    Run(MlsRelayCliArgs),
}

fn parse_mls_relay_args<I>(mut args: I) -> Result<MlsRelayParseOutcome, String>
where
    I: Iterator<Item = String>,
{
    let mut db: Option<PathBuf> = None;
    let mut host: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);
    let mut port: u16 = DEFAULT_MLS_RELAY_PORT;
    let mut retention_seconds: i64 = DEFAULT_RETENTION_SECONDS;
    let mut writes_enabled = false;
    let mut checkpoint_signing_key: Option<PathBuf> = None;

    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--help" | "-h" => return Ok(MlsRelayParseOutcome::Help),
            "--db" => {
                let value = args
                    .next()
                    .ok_or_else(|| "missing value for --db".to_owned())?;
                if value.is_empty() {
                    return Err("--db path must not be empty".to_owned());
                }
                if db.is_some() {
                    return Err("duplicate --db flag".to_owned());
                }
                db = Some(PathBuf::from(value));
            }
            "--host" => {
                let value = args
                    .next()
                    .ok_or_else(|| "missing value for --host".to_owned())?;
                let parsed = value
                    .parse::<IpAddr>()
                    .map_err(|_| format!("invalid --host IP address: {value}"))?;
                if parsed != IpAddr::V4(Ipv4Addr::LOCALHOST)
                    && parsed != IpAddr::V6(Ipv6Addr::LOCALHOST)
                {
                    return Err(format!(
                        "--host must be a loopback IP (127.0.0.1 or ::1), got: {value}"
                    ));
                }
                host = parsed;
            }
            "--port" => {
                let value = args
                    .next()
                    .ok_or_else(|| "missing value for --port".to_owned())?;
                port = value
                    .parse::<u16>()
                    .map_err(|_| format!("invalid --port value (expected 0..=65535): {value}"))?;
            }
            "--retention-seconds" => {
                let value = args
                    .next()
                    .ok_or_else(|| "missing value for --retention-seconds".to_owned())?;
                let parsed = value.parse::<i64>().map_err(|_| {
                    format!("invalid --retention-seconds value (expected integer): {value}")
                })?;
                if !(MIN_RETENTION_SECONDS..=DEFAULT_RETENTION_SECONDS).contains(&parsed) {
                    return Err(format!(
                        "--retention-seconds must be within {MIN_RETENTION_SECONDS}..={DEFAULT_RETENTION_SECONDS}, got: {parsed}"
                    ));
                }
                retention_seconds = parsed;
            }
            "--writes-enabled" => {
                writes_enabled = true;
            }
            "--checkpoint-signing-key" => {
                let value = args
                    .next()
                    .ok_or_else(|| "missing value for --checkpoint-signing-key".to_owned())?;
                if value.is_empty() {
                    return Err("--checkpoint-signing-key path must not be empty".to_owned());
                }
                if checkpoint_signing_key.is_some() {
                    return Err("duplicate --checkpoint-signing-key flag".to_owned());
                }
                checkpoint_signing_key = Some(PathBuf::from(value));
            }
            other => {
                return Err(format!("unknown argument for mls-relay: {other}"));
            }
        }
    }

    let Some(db) = db else {
        return Err("missing required --db PATH".to_owned());
    };

    Ok(MlsRelayParseOutcome::Run(MlsRelayCliArgs {
        db,
        host,
        port,
        retention_seconds,
        writes_enabled,
        checkpoint_signing_key,
    }))
}

fn origin_for_socket(addr: SocketAddr) -> String {
    match addr {
        SocketAddr::V4(v4) => format!("http://{v4}"),
        SocketAddr::V6(v6) => format!("http://[{}]:{}", v6.ip(), v6.port()),
    }
}

enum SubcommandParse<T> {
    Help,
    Run(T),
}

fn next_flag_value(flag: &str, args: &mut dyn Iterator<Item = String>) -> Result<String, String> {
    let val = args
        .next()
        .ok_or_else(|| format!("missing value for {flag}"))?;
    if val.is_empty() {
        return Err(format!("{flag} value must not be empty"));
    }
    Ok(val)
}

fn parse_init_args<I>(mut args: I) -> Result<SubcommandParse<InitArgs>, String>
where
    I: Iterator<Item = String>,
{
    let mut out = InitArgs::default();
    let mut state: Option<PathBuf> = None;
    let mut world_id: Option<String> = None;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--help" | "-h" => return Ok(SubcommandParse::Help),
            "--state" => {
                if state.is_some() {
                    return Err("duplicate --state flag".to_owned());
                }
                state = Some(PathBuf::from(next_flag_value("--state", &mut args)?));
            }
            "--world" => {
                if world_id.is_some() {
                    return Err("duplicate --world flag".to_owned());
                }
                world_id = Some(next_flag_value("--world", &mut args)?);
            }
            "--member" => out.members.push(next_flag_value("--member", &mut args)?),
            "--reader" => out.readers.push(next_flag_value("--reader", &mut args)?),
            "--title" => out.title = next_flag_value("--title", &mut args)?,
            "--listen" => {
                let raw = next_flag_value("--listen", &mut args)?;
                out.listen = raw
                    .parse()
                    .map_err(|_| format!("invalid --listen IP:PORT address: {raw}"))?;
            }
            "--port" => {
                let raw = next_flag_value("--port", &mut args)?;
                let port: u16 = raw
                    .parse()
                    .map_err(|_| format!("invalid --port number: {raw}"))?;
                out.listen.set_port(port);
            }
            "--public-origin" => {
                out.public_origin = Some(next_flag_value("--public-origin", &mut args)?);
            }
            "--visibility" => {
                let raw = next_flag_value("--visibility", &mut args)?;
                out.visibility = match raw.as_str() {
                    "addressed" => Visibility::Addressed,
                    "members" => Visibility::Members,
                    "sender_only" => Visibility::SenderOnly,
                    _ => return Err(format!("invalid --visibility value: {raw}")),
                };
            }
            "--retention-seconds" => {
                let raw = next_flag_value("--retention-seconds", &mut args)?;
                out.retention_seconds = raw
                    .parse()
                    .map_err(|_| format!("invalid --retention-seconds integer: {raw}"))?;
            }
            "--max-payload-bytes" => {
                let raw = next_flag_value("--max-payload-bytes", &mut args)?;
                out.max_payload_bytes = raw
                    .parse()
                    .map_err(|_| format!("invalid --max-payload-bytes integer: {raw}"))?;
            }
            "--charter" => {
                out.charter_path = Some(PathBuf::from(next_flag_value("--charter", &mut args)?));
            }
            "--oversight-notice" => {
                out.oversight_notice_path = Some(PathBuf::from(next_flag_value(
                    "--oversight-notice",
                    &mut args,
                )?));
            }
            "--attachments-dir" => {
                out.attachments_dir = Some(PathBuf::from(next_flag_value(
                    "--attachments-dir",
                    &mut args,
                )?));
            }
            "--json" => out.json = true,
            other => return Err(format!("unknown argument for init: {other}")),
        }
    }
    out.state = state.ok_or_else(|| "missing required --state DIR".to_owned())?;
    out.world_id = world_id.ok_or_else(|| "missing required --world WORLD_ID".to_owned())?;
    Ok(SubcommandParse::Run(out))
}

fn parse_invite_args<I>(mut args: I) -> Result<SubcommandParse<InviteArgs>, String>
where
    I: Iterator<Item = String>,
{
    let mut state: Option<PathBuf> = None;
    let mut member: Option<String> = None;
    let mut read_only = false;
    let mut out: Option<PathBuf> = None;
    let mut json = false;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--help" | "-h" => return Ok(SubcommandParse::Help),
            "--state" => {
                if state.is_some() {
                    return Err("duplicate --state flag".to_owned());
                }
                state = Some(PathBuf::from(next_flag_value("--state", &mut args)?));
            }
            "--member" => {
                if member.is_some() {
                    return Err("duplicate --member flag".to_owned());
                }
                member = Some(next_flag_value("--member", &mut args)?);
            }
            "--read-only" => read_only = true,
            "--out" => {
                if out.is_some() {
                    return Err("duplicate --out flag".to_owned());
                }
                out = Some(PathBuf::from(next_flag_value("--out", &mut args)?));
            }
            "--json" => json = true,
            other => return Err(format!("unknown argument for invite: {other}")),
        }
    }
    Ok(SubcommandParse::Run(InviteArgs {
        state: state.ok_or_else(|| "missing required --state DIR".to_owned())?,
        member: member.ok_or_else(|| "missing required --member PRINCIPAL".to_owned())?,
        read_only,
        out,
        json,
    }))
}

fn parse_check_args<I>(mut args: I) -> Result<SubcommandParse<(PathBuf, bool)>, String>
where
    I: Iterator<Item = String>,
{
    let mut config: Option<PathBuf> = None;
    let mut json = false;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--help" | "-h" => return Ok(SubcommandParse::Help),
            "--config" => {
                if config.is_some() {
                    return Err("duplicate --config flag".to_owned());
                }
                config = Some(PathBuf::from(next_flag_value("--config", &mut args)?));
            }
            "--json" => json = true,
            other => return Err(format!("unknown argument for check: {other}")),
        }
    }
    let config = config.ok_or_else(|| "missing required --config CONFIG".to_owned())?;
    Ok(SubcommandParse::Run((config, json)))
}

fn run_init<I>(args: I) -> ExitCode
where
    I: Iterator<Item = String>,
{
    let parsed = match parse_init_args(args) {
        Ok(SubcommandParse::Help) => {
            println!("{INIT_USAGE}");
            return ExitCode::SUCCESS;
        }
        Ok(SubcommandParse::Run(parsed)) => parsed,
        Err(error) => {
            eprintln!("error: {error}\n{INIT_USAGE}");
            return ExitCode::FAILURE;
        }
    };
    let report = match run_setup_init(&parsed) {
        Ok(report) => report,
        Err(error) => {
            eprintln!("error: {error}");
            return ExitCode::FAILURE;
        }
    };
    if parsed.json {
        println!(
            "{}",
            serde_json::to_string_pretty(&report).expect("init report JSON")
        );
    } else {
        println!("initialized {} ({})", report.world_id, report.state);
        println!("config: {}", report.config_path);
        println!("attachments: {}", report.attachments_state);
        for client in &report.clients {
            println!(
                "client ({}, read={}, write={}): {}",
                client.principal, client.read, client.write, client.client_file
            );
        }
        println!(
            "next step: agentciv-host check --config {}",
            report.config_path
        );
        println!("start host: agentciv-host --config {}", report.config_path);
        if let Some(first) = report.clients.first() {
            println!(
                "open board: agentciv-board welcome --config {}",
                first.client_file
            );
        }
    }
    ExitCode::SUCCESS
}

fn run_invite<I>(args: I) -> ExitCode
where
    I: Iterator<Item = String>,
{
    let parsed = match parse_invite_args(args) {
        Ok(SubcommandParse::Help) => {
            println!("{INVITE_USAGE}");
            return ExitCode::SUCCESS;
        }
        Ok(SubcommandParse::Run(parsed)) => parsed,
        Err(error) => {
            eprintln!("error: {error}\n{INVITE_USAGE}");
            return ExitCode::FAILURE;
        }
    };
    let report = match run_setup_invite(&parsed) {
        Ok(report) => report,
        Err(error) => {
            eprintln!("error: {error}");
            return ExitCode::FAILURE;
        }
    };
    if parsed.json {
        println!(
            "{}",
            serde_json::to_string_pretty(&report).expect("invite report JSON")
        );
    } else {
        println!(
            "invited {} (read={}, write={}) in {}",
            report.principal, report.read, report.write, report.world_id
        );
        println!("client profile: {}", report.client_file);
        println!(
            "next step: restart agentciv-host --config {}",
            report.config_path
        );
        println!(
            "then verify: agentciv-board welcome --config {}",
            report.client_file
        );
    }
    ExitCode::SUCCESS
}

fn run_check<I>(args: I) -> ExitCode
where
    I: Iterator<Item = String>,
{
    let (config_path, as_json) = match parse_check_args(args) {
        Ok(SubcommandParse::Help) => {
            println!("{CHECK_USAGE}");
            return ExitCode::SUCCESS;
        }
        Ok(SubcommandParse::Run(parsed)) => parsed,
        Err(error) => {
            eprintln!("error: {error}\n{CHECK_USAGE}");
            return ExitCode::FAILURE;
        }
    };
    let report = run_setup_check(&config_path);
    if as_json {
        println!(
            "{}",
            serde_json::to_string_pretty(&report).expect("check report JSON")
        );
    } else {
        println!(
            "status: {} (chat_ready={}, attachments={})",
            if report.ok { "ok" } else { "error" },
            report.chat_ready,
            report.attachments_state.as_str()
        );
        if let Some(world) = &report.world_id {
            println!("world: {world}");
        }
        for issue in &report.issues {
            println!("issue: {issue}");
        }
    }
    if report.ok {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

fn parse_snapshot_args<I>(mut args: I) -> Result<SubcommandParse<SnapshotArgs>, String>
where
    I: Iterator<Item = String>,
{
    let mut config: Option<PathBuf> = None;
    let mut out: Option<PathBuf> = None;
    let mut snapshot_id: Option<String> = None;
    let mut json = false;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--help" | "-h" => return Ok(SubcommandParse::Help),
            "--config" => {
                if config.is_some() {
                    return Err("duplicate --config flag".to_owned());
                }
                config = Some(PathBuf::from(next_flag_value("--config", &mut args)?));
            }
            "--out" => {
                if out.is_some() {
                    return Err("duplicate --out flag".to_owned());
                }
                out = Some(PathBuf::from(next_flag_value("--out", &mut args)?));
            }
            "--snapshot-id" => {
                if snapshot_id.is_some() {
                    return Err("duplicate --snapshot-id flag".to_owned());
                }
                snapshot_id = Some(next_flag_value("--snapshot-id", &mut args)?);
            }
            "--json" => json = true,
            other => return Err(format!("unknown argument for snapshot: {other}")),
        }
    }
    Ok(SubcommandParse::Run(SnapshotArgs {
        config: config.ok_or_else(|| "missing required --config CONFIG".to_owned())?,
        out: out.ok_or_else(|| "missing required --out DIR".to_owned())?,
        snapshot_id,
        json,
    }))
}

fn parse_verify_snapshot_args<I>(mut args: I) -> Result<SubcommandParse<(PathBuf, bool)>, String>
where
    I: Iterator<Item = String>,
{
    let mut snapshot: Option<PathBuf> = None;
    let mut json = false;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--help" | "-h" => return Ok(SubcommandParse::Help),
            "--snapshot" => {
                if snapshot.is_some() {
                    return Err("duplicate --snapshot flag".to_owned());
                }
                snapshot = Some(PathBuf::from(next_flag_value("--snapshot", &mut args)?));
            }
            "--json" => json = true,
            other => return Err(format!("unknown argument for verify-snapshot: {other}")),
        }
    }
    Ok(SubcommandParse::Run((
        snapshot.ok_or_else(|| "missing required --snapshot DIR".to_owned())?,
        json,
    )))
}

fn parse_restore_args<I>(mut args: I) -> Result<SubcommandParse<RestoreArgs>, String>
where
    I: Iterator<Item = String>,
{
    let mut snapshot: Option<PathBuf> = None;
    let mut config: Option<PathBuf> = None;
    let mut out_state: Option<PathBuf> = None;
    let mut allow_chat_only = false;
    let mut json = false;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--help" | "-h" => return Ok(SubcommandParse::Help),
            "--snapshot" => {
                if snapshot.is_some() {
                    return Err("duplicate --snapshot flag".to_owned());
                }
                snapshot = Some(PathBuf::from(next_flag_value("--snapshot", &mut args)?));
            }
            "--config" => {
                if config.is_some() {
                    return Err("duplicate --config flag".to_owned());
                }
                config = Some(PathBuf::from(next_flag_value("--config", &mut args)?));
            }
            "--out-state" => {
                if out_state.is_some() {
                    return Err("duplicate --out-state flag".to_owned());
                }
                out_state = Some(PathBuf::from(next_flag_value("--out-state", &mut args)?));
            }
            "--allow-chat-only-on-attachment-mismatch" => allow_chat_only = true,
            "--json" => json = true,
            other => return Err(format!("unknown argument for restore: {other}")),
        }
    }
    Ok(SubcommandParse::Run(RestoreArgs {
        snapshot: snapshot.ok_or_else(|| "missing required --snapshot DIR".to_owned())?,
        config: config.ok_or_else(|| "missing required --config CONFIG".to_owned())?,
        out_state: out_state.ok_or_else(|| "missing required --out-state DIR".to_owned())?,
        allow_chat_only_on_attachment_mismatch: allow_chat_only,
        json,
    }))
}

fn run_snapshot<I>(args: I) -> ExitCode
where
    I: Iterator<Item = String>,
{
    let parsed = match parse_snapshot_args(args) {
        Ok(SubcommandParse::Help) => {
            println!("{SNAPSHOT_USAGE}");
            return ExitCode::SUCCESS;
        }
        Ok(SubcommandParse::Run(parsed)) => parsed,
        Err(error) => {
            eprintln!("error: {error}\n{SNAPSHOT_USAGE}");
            return ExitCode::FAILURE;
        }
    };
    let report = match run_backup_snapshot(&parsed) {
        Ok(report) => report,
        Err(error) => {
            eprintln!("error: {error}");
            return ExitCode::FAILURE;
        }
    };
    if parsed.json {
        println!(
            "{}",
            serde_json::to_string_pretty(&report).expect("snapshot report JSON")
        );
    } else {
        println!(
            "snapshot {} ({}) -> {}",
            report.snapshot_id, report.world_id, report.snapshot_dir
        );
        println!(
            "database: {} bytes ({})",
            report.database_bytes, report.database_sha256
        );
        println!(
            "attachments: enabled={}, objects={}, bytes={}",
            report.attachments_enabled, report.object_count, report.total_object_bytes
        );
    }
    ExitCode::SUCCESS
}

fn run_verify_snapshot<I>(args: I) -> ExitCode
where
    I: Iterator<Item = String>,
{
    let (snapshot_dir, as_json) = match parse_verify_snapshot_args(args) {
        Ok(SubcommandParse::Help) => {
            println!("{VERIFY_SNAPSHOT_USAGE}");
            return ExitCode::SUCCESS;
        }
        Ok(SubcommandParse::Run(parsed)) => parsed,
        Err(error) => {
            eprintln!("error: {error}\n{VERIFY_SNAPSHOT_USAGE}");
            return ExitCode::FAILURE;
        }
    };
    let report = run_backup_verify(&snapshot_dir);
    if as_json {
        println!(
            "{}",
            serde_json::to_string_pretty(&report).expect("verify-snapshot report JSON")
        );
    } else {
        println!(
            "status: {} (database_ok={}, attachments_ok={}, objects={})",
            if report.ok { "ok" } else { "error" },
            report.database_ok,
            report.attachments_ok,
            report.object_count
        );
        for issue in &report.issues {
            println!("issue: {issue}");
        }
    }
    if report.ok {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

fn run_restore<I>(args: I) -> ExitCode
where
    I: Iterator<Item = String>,
{
    let parsed = match parse_restore_args(args) {
        Ok(SubcommandParse::Help) => {
            println!("{RESTORE_USAGE}");
            return ExitCode::SUCCESS;
        }
        Ok(SubcommandParse::Run(parsed)) => parsed,
        Err(error) => {
            eprintln!("error: {error}\n{RESTORE_USAGE}");
            return ExitCode::FAILURE;
        }
    };
    let report = match run_backup_restore(&parsed) {
        Ok(report) => report,
        Err(error) => {
            eprintln!("error: {error}");
            return ExitCode::FAILURE;
        }
    };
    if parsed.json {
        println!(
            "{}",
            serde_json::to_string_pretty(&report).expect("restore report JSON")
        );
    } else {
        println!(
            "restored {} ({}) into {}",
            report.snapshot_id, report.world_id, report.out_state
        );
        println!("config: {}", report.config_path);
        println!(
            "attachments: {} (objects={})",
            report.attachments_state, report.restored_objects
        );
        for item in &report.revoked_since_snapshot {
            println!("grant change preserved from config: {item}");
        }
        for issue in &report.issues {
            println!("issue: {issue}");
        }
    }
    ExitCode::SUCCESS
}

fn run_mls_relay<I>(args: I) -> ExitCode
where
    I: Iterator<Item = String>,
{
    let parsed = match parse_mls_relay_args(args) {
        Ok(MlsRelayParseOutcome::Help) => {
            println!("{MLS_RELAY_USAGE}");
            return ExitCode::SUCCESS;
        }
        Ok(MlsRelayParseOutcome::Run(parsed)) => parsed,
        Err(error) => {
            eprintln!("error: {error}\n{MLS_RELAY_USAGE}");
            return ExitCode::FAILURE;
        }
    };

    let config = RelayConfig {
        writes_enabled: parsed.writes_enabled,
        retention_seconds: parsed.retention_seconds,
    };
    let store = match MlsRelayStore::open(&parsed.db, config) {
        Ok(store) => store,
        Err(error) => {
            eprintln!("failed to open mls-relay store: {error}");
            return ExitCode::FAILURE;
        }
    };
    let mut state = MlsRelayState::new(store);
    if let Some(key_path) = &parsed.checkpoint_signing_key {
        match load_checkpoint_signing_key(key_path) {
            Ok(Some(key)) => match state.try_with_checkpoint_signing_key(key, Vec::new()) {
                Ok(next_state) => state = next_state,
                Err(error) => {
                    eprintln!("invalid checkpoint signing key: {error}");
                    return ExitCode::FAILURE;
                }
            },
            Ok(None) => {}
            Err(error) => {
                eprintln!("{error}");
                return ExitCode::FAILURE;
            }
        }
    }

    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(error) => {
            eprintln!("runtime failed: {error}");
            return ExitCode::FAILURE;
        }
    };

    match runtime.block_on(serve_mls_relay(
        SocketAddr::new(parsed.host, parsed.port),
        state,
        config,
    )) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

async fn serve_mls_relay(
    listen: SocketAddr,
    state: MlsRelayState,
    config: RelayConfig,
) -> Result<(), String> {
    let listener = TcpListener::bind(listen)
        .await
        .map_err(|error| format!("could not bind {listen}: {error}"))?;
    let bound = listener
        .local_addr()
        .map_err(|error| format!("could not inspect bound address: {error}"))?;
    let origin = origin_for_socket(bound);
    let readiness = json!({
        "outcome": "serving",
        "profile": PROFILE_ID,
        "origin": origin,
        "writes_enabled": config.writes_enabled,
        "retention_seconds": config.retention_seconds
    });
    println!("{readiness}");
    let _ = std::io::stdout().flush();

    let _ = state.prune_now().await;
    let prune_state = state.clone();
    let prune_task = tokio::spawn(async move {
        let mut interval = tokio::time::interval(std::time::Duration::from_secs(60));
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        interval.tick().await;
        loop {
            interval.tick().await;
            let _ = prune_state.prune_now().await;
        }
    });

    let listener = BoundedListener::new(listener, DEFAULT_LIMITS);
    let result = axum::serve(listener, mls_relay_http::router(state))
        .with_graceful_shutdown(std::future::pending::<()>())
        .await
        .map_err(|error| format!("mls-relay server error: {error}"));
    prune_task.abort();
    result
}

fn main() -> ExitCode {
    let mut args = env::args().skip(1);
    let first = args.next();
    match first.as_deref() {
        Some("init") => return run_init(args),
        Some("invite") => return run_invite(args),
        Some("check") => return run_check(args),
        Some("snapshot") => return run_snapshot(args),
        Some("verify-snapshot") => return run_verify_snapshot(args),
        Some("restore") => return run_restore(args),
        Some("mls-relay") => return run_mls_relay(args),
        _ => {}
    }

    let (flag, path) = (first, args.next());
    if path.is_none() {
        match flag.as_deref() {
            Some("--help" | "-h") => {
                println!(
                    "{USAGE}\nOptions: --help, --version\nSubcommands: init, invite, check, snapshot, verify-snapshot, restore, mls-relay"
                );
                return ExitCode::SUCCESS;
            }
            Some("--version" | "-V") => {
                println!("agentciv-host {}", env!("CARGO_PKG_VERSION"));
                return ExitCode::SUCCESS;
            }
            _ => {}
        }
    }
    let (Some(flag), Some(path)) = (flag, path) else {
        eprintln!("{USAGE}");
        return ExitCode::FAILURE;
    };
    if flag != "--config" || args.next().is_some() {
        eprintln!("{USAGE}");
        return ExitCode::FAILURE;
    }
    let config = match load_config(Path::new(&path)) {
        Ok(config) => config,
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::FAILURE;
        }
    };
    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(error) => {
            eprintln!("runtime failed: {error}");
            return ExitCode::FAILURE;
        }
    };
    match runtime.block_on(serve(config)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn to_strings(items: &[&str]) -> std::vec::IntoIter<String> {
        items
            .iter()
            .map(|item| (*item).to_owned())
            .collect::<Vec<_>>()
            .into_iter()
    }

    #[test]
    fn parse_mls_relay_args_defaults_and_opt_in_flags() {
        let parsed = parse_mls_relay_args(to_strings(&["--db", "/tmp/relay.sqlite"]))
            .expect("valid minimal args");
        assert_eq!(
            parsed,
            MlsRelayParseOutcome::Run(MlsRelayCliArgs {
                db: PathBuf::from("/tmp/relay.sqlite"),
                host: IpAddr::V4(Ipv4Addr::LOCALHOST),
                port: DEFAULT_MLS_RELAY_PORT,
                retention_seconds: DEFAULT_RETENTION_SECONDS,
                writes_enabled: false,
                checkpoint_signing_key: None,
            })
        );

        let custom = parse_mls_relay_args(to_strings(&[
            "--db",
            "/tmp/relay.sqlite",
            "--host",
            "::1",
            "--port",
            "0",
            "--retention-seconds",
            "3600",
            "--writes-enabled",
            "--checkpoint-signing-key",
            "/tmp/head.key.json",
        ]))
        .expect("valid custom args");
        assert_eq!(
            custom,
            MlsRelayParseOutcome::Run(MlsRelayCliArgs {
                db: PathBuf::from("/tmp/relay.sqlite"),
                host: IpAddr::V6(Ipv6Addr::LOCALHOST),
                port: 0,
                retention_seconds: 3600,
                writes_enabled: true,
                checkpoint_signing_key: Some(PathBuf::from("/tmp/head.key.json")),
            })
        );

        assert_eq!(
            parse_mls_relay_args(to_strings(&["--help"])),
            Ok(MlsRelayParseOutcome::Help)
        );
        assert_eq!(
            parse_mls_relay_args(to_strings(&["-h"])),
            Ok(MlsRelayParseOutcome::Help)
        );
    }

    #[test]
    fn parse_mls_relay_args_rejects_invalid_and_non_loopback_inputs() {
        for bad in [
            &[][..],
            &["--db"][..],
            &["--db", ""][..],
            &["--db", "a.db", "--db", "b.db"][..],
            &["--db", "a.db", "--host"][..],
            &["--db", "a.db", "--host", "0.0.0.0"][..],
            &["--db", "a.db", "--host", "::"][..],
            &["--db", "a.db", "--host", "127.0.0.2"][..],
            &["--db", "a.db", "--host", "example.com"][..],
            &["--db", "a.db", "--port"][..],
            &["--db", "a.db", "--port", "70000"][..],
            &["--db", "a.db", "--retention-seconds"][..],
            &["--db", "a.db", "--retention-seconds", "59"][..],
            &["--db", "a.db", "--retention-seconds", "86401"][..],
            &["--db", "a.db", "--retention-seconds", "abc"][..],
            &["--db", "a.db", "--unknown"][..],
        ] {
            assert!(
                parse_mls_relay_args(to_strings(bad)).is_err(),
                "expected error for args {bad:?}"
            );
        }
    }

    #[test]
    fn origin_for_socket_formats_ipv4_and_ipv6() {
        let v4 = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 8788);
        let v6 = SocketAddr::new(IpAddr::V6(Ipv6Addr::LOCALHOST), 9000);
        assert_eq!(origin_for_socket(v4), "http://127.0.0.1:8788");
        assert_eq!(origin_for_socket(v6), "http://[::1]:9000");
    }

    #[test]
    fn parse_init_invite_and_check_args_validate_required_and_optional_flags() {
        let init_parsed = parse_init_args(to_strings(&[
            "--state",
            "/tmp/room",
            "--world",
            "civ:studio",
            "--member",
            "agent:one",
            "--reader",
            "agent:two",
            "--port",
            "8799",
            "--visibility",
            "members",
            "--json",
        ]))
        .unwrap();
        let SubcommandParse::Run(init_args) = init_parsed else {
            panic!("expected run");
        };
        assert_eq!(init_args.world_id, "civ:studio");
        assert_eq!(init_args.listen.port(), 8799);
        assert_eq!(init_args.visibility, Visibility::Members);
        assert!(init_args.json);

        assert!(parse_init_args(to_strings(&["--world", "civ:x"])).is_err());
        assert!(parse_init_args(to_strings(&["--state", "/tmp/x"])).is_err());
        assert!(matches!(
            parse_init_args(to_strings(&["--help"])),
            Ok(SubcommandParse::Help)
        ));

        let inv_parsed = parse_invite_args(to_strings(&[
            "--state",
            "/tmp/room",
            "--member",
            "agent:three",
            "--read-only",
            "--out",
            "/tmp/c3.json",
        ]))
        .unwrap();
        let SubcommandParse::Run(inv_args) = inv_parsed else {
            panic!("expected run");
        };
        assert!(inv_args.read_only);
        assert_eq!(inv_args.member, "agent:three");
        assert!(parse_invite_args(to_strings(&["--state", "/tmp/r"])).is_err());

        let chk_parsed =
            parse_check_args(to_strings(&["--config", "/tmp/c.json", "--json"])).unwrap();
        let SubcommandParse::Run((cfg, as_json)) = chk_parsed else {
            panic!("expected run");
        };
        assert_eq!(cfg, PathBuf::from("/tmp/c.json"));
        assert!(as_json);
        assert!(parse_check_args(to_strings(&[])).is_err());

        let snap_parsed = parse_snapshot_args(to_strings(&[
            "--config",
            "/tmp/c.json",
            "--out",
            "/tmp/backups",
            "--snapshot-id",
            "snap-1",
            "--json",
        ]))
        .unwrap();
        let SubcommandParse::Run(snap_args) = snap_parsed else {
            panic!("expected run");
        };
        assert_eq!(snap_args.snapshot_id.as_deref(), Some("snap-1"));
        assert!(snap_args.json);
        assert!(parse_snapshot_args(to_strings(&["--config", "/tmp/c.json"])).is_err());
        assert!(parse_snapshot_args(to_strings(&["--unknown"])).is_err());

        let ver_parsed =
            parse_verify_snapshot_args(to_strings(&["--snapshot", "/tmp/snap-1", "--json"]))
                .unwrap();
        let SubcommandParse::Run((ver_dir, ver_json)) = ver_parsed else {
            panic!("expected run");
        };
        assert_eq!(ver_dir, PathBuf::from("/tmp/snap-1"));
        assert!(ver_json);
        assert!(parse_verify_snapshot_args(to_strings(&[])).is_err());

        let rest_parsed = parse_restore_args(to_strings(&[
            "--snapshot",
            "/tmp/snap-1",
            "--config",
            "/tmp/c.json",
            "--out-state",
            "/tmp/restored",
            "--allow-chat-only-on-attachment-mismatch",
            "--json",
        ]))
        .unwrap();
        let SubcommandParse::Run(rest_args) = rest_parsed else {
            panic!("expected run");
        };
        assert!(rest_args.allow_chat_only_on_attachment_mismatch);
        assert!(rest_args.json);
        assert!(parse_restore_args(to_strings(&["--snapshot", "/tmp/s"])).is_err());
    }
}
