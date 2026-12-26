//! CLI interface for the headless persistent Night Station and Workshop spatial room (#492).

use std::env;
use std::path::PathBuf;
use std::process::ExitCode;

use agentciv_room::{
    ExportMode, OperationRequest, RenderFormat, RoomError, RoomStore, ThemeId,
    compare_thread_vs_room,
};
use serde_json::{Value, json};

const EXIT_DONE: u8 = 0;
const EXIT_REFUSED: u8 = 1;
const EXIT_USAGE: u8 = 2;

const USAGE: &str = "usage: agentciv-room <subcommand> [options] [--json]\n\
Subcommands:\n\
  init --state PATH [--theme rain-lit-station|quiet-observatory]\n\
  observe --state PATH --principal ID\n\
  inspect --state PATH --principal ID --id OBJECT_ID\n\
  render --state PATH --principal ID --format ascii|svg\n\
  preview --state PATH --request-json JSON\n\
  apply --state PATH --request-json JSON\n\
  deltas --state PATH --principal ID --since VERSION\n\
  export --state PATH --principal ID --mode public|private\n\
  compare-thread-vs-room";

fn main() -> ExitCode {
    ExitCode::from(run_cli(env::args().skip(1).collect()))
}

fn run_cli(args: Vec<String>) -> u8 {
    let Some(cmd) = args.first().map(String::as_str) else {
        eprintln!("{USAGE}");
        return EXIT_USAGE;
    };
    if matches!(cmd, "--help" | "-h") {
        println!("{USAGE}");
        return EXIT_DONE;
    }

    let mut state_path: Option<PathBuf> = None;
    let mut principal: Option<String> = None;
    let mut object_id: Option<String> = None;
    let mut theme_str: Option<String> = None;
    let mut request_json: Option<String> = None;
    let mut since: Option<u64> = None;
    let mut mode_str: Option<String> = None;
    let mut format_str: Option<String> = None;
    let json_mode = args.iter().any(|arg| arg == "--json");

    let mut idx = 1;
    while idx < args.len() {
        let arg = args[idx].as_str();
        match arg {
            "--json" => {
                idx += 1;
            }
            "--state" => {
                let Ok(val) = next_value(&args, idx, "--state", json_mode) else {
                    return EXIT_USAGE;
                };
                state_path = Some(PathBuf::from(val));
                idx += 2;
            }
            "--principal" => {
                let Ok(val) = next_value(&args, idx, "--principal", json_mode) else {
                    return EXIT_USAGE;
                };
                principal = Some(val.to_owned());
                idx += 2;
            }
            "--id" => {
                let Ok(val) = next_value(&args, idx, "--id", json_mode) else {
                    return EXIT_USAGE;
                };
                object_id = Some(val.to_owned());
                idx += 2;
            }
            "--theme" => {
                let Ok(val) = next_value(&args, idx, "--theme", json_mode) else {
                    return EXIT_USAGE;
                };
                theme_str = Some(val.to_owned());
                idx += 2;
            }
            "--request-json" => {
                let Ok(val) = next_value(&args, idx, "--request-json", json_mode) else {
                    return EXIT_USAGE;
                };
                request_json = Some(val.to_owned());
                idx += 2;
            }
            "--since" => {
                let Ok(val) = next_value(&args, idx, "--since", json_mode) else {
                    return EXIT_USAGE;
                };
                let Ok(ver) = val.parse::<u64>() else {
                    return usage_err("invalid --since integer", json_mode);
                };
                since = Some(ver);
                idx += 2;
            }
            "--mode" => {
                let Ok(val) = next_value(&args, idx, "--mode", json_mode) else {
                    return EXIT_USAGE;
                };
                mode_str = Some(val.to_owned());
                idx += 2;
            }
            "--format" => {
                let Ok(val) = next_value(&args, idx, "--format", json_mode) else {
                    return EXIT_USAGE;
                };
                format_str = Some(val.to_owned());
                idx += 2;
            }
            other => {
                return usage_err(&format!("unknown argument: {other}"), json_mode);
            }
        }
    }

    match cmd {
        "compare-thread-vs-room" => {
            let report = compare_thread_vs_room();
            print_ok(
                json!({"outcome": "ok", "comparison": report}),
                "compare-thread-vs-room completed",
                json_mode,
            )
        }
        "init" => {
            let Some(path) = state_path else {
                return usage_err("init requires --state PATH", json_mode);
            };
            let theme = match theme_str.as_deref() {
                None | Some("rain-lit-station") => ThemeId::RainLitStation,
                Some("quiet-observatory") => ThemeId::QuietObservatory,
                Some(other) => return usage_err(&format!("unknown --theme: {other}"), json_mode),
            };
            match RoomStore::create(&path, theme) {
                Ok(store) => print_ok(
                    json!({
                        "outcome": "ok",
                        "theme": store.state().theme,
                        "scene_version": store.state().scene_version
                    }),
                    &format!(
                        "initialized {} at scene_version {}",
                        theme.as_str(),
                        store.state().scene_version
                    ),
                    json_mode,
                ),
                Err(err) => print_refused(&err, json_mode),
            }
        }
        "observe" => {
            let (Some(path), Some(actor)) = (state_path, principal) else {
                return usage_err(
                    "observe requires --state PATH and --principal ID",
                    json_mode,
                );
            };
            let store = match RoomStore::open(&path) {
                Ok(s) => s,
                Err(err) => return print_refused(&err, json_mode),
            };
            match store.state().observe(&actor) {
                Ok(obs) => print_ok(
                    json!({"outcome": "ok", "observation": obs}),
                    &format!(
                        "scene_version={} landmarks={} workshop={} drafts={}",
                        obs.scene_version,
                        obs.civic_landmarks.len(),
                        obs.workshop_objects.len(),
                        obs.accessible_drafts.len()
                    ),
                    json_mode,
                ),
                Err(err) => print_refused(&err, json_mode),
            }
        }
        "inspect" => {
            let (Some(path), Some(actor), Some(id)) = (state_path, principal, object_id) else {
                return usage_err(
                    "inspect requires --state PATH --principal ID --id OBJECT_ID",
                    json_mode,
                );
            };
            let store = match RoomStore::open(&path) {
                Ok(s) => s,
                Err(err) => return print_refused(&err, json_mode),
            };
            match store.state().inspect(&actor, &id) {
                Ok(obj) => print_ok(
                    json!({"outcome": "ok", "object": obj}),
                    &format!("{} rev={} scope={:?}", obj.id, obj.revision, obj.scope),
                    json_mode,
                ),
                Err(err) => print_refused(&err, json_mode),
            }
        }
        "render" => {
            let (Some(path), Some(actor), Some(raw_fmt)) = (state_path, principal, format_str)
            else {
                return usage_err(
                    "render requires --state PATH --principal ID --format ascii|svg",
                    json_mode,
                );
            };
            let Some(fmt) = RenderFormat::from_str_id(&raw_fmt) else {
                return usage_err(&format!("unknown --format: {raw_fmt}"), json_mode);
            };
            let store = match RoomStore::open(&path) {
                Ok(s) => s,
                Err(err) => return print_refused(&err, json_mode),
            };
            match store.state().render(&actor, fmt) {
                Ok(still) => {
                    if json_mode {
                        print_ok(json!({"outcome": "ok", "render": still}), "", true)
                    } else {
                        print!("{}", still.content);
                        EXIT_DONE
                    }
                }
                Err(err) => print_refused(&err, json_mode),
            }
        }
        "preview" => {
            let (Some(path), Some(raw_req)) = (state_path, request_json) else {
                return usage_err(
                    "preview requires --state PATH and --request-json JSON",
                    json_mode,
                );
            };
            let req: OperationRequest = match serde_json::from_str(&raw_req) {
                Ok(parsed) => parsed,
                Err(err) => return usage_err(&format!("invalid request JSON: {err}"), json_mode),
            };
            let store = match RoomStore::open(&path) {
                Ok(s) => s,
                Err(err) => return print_refused(&err, json_mode),
            };
            match store.state().preview(&req) {
                Ok(report) => print_ok(
                    json!({"outcome": "ok", "preview": report}),
                    &format!(
                        "preview {} on {} (scene {} -> {})",
                        report.action,
                        report.target_id,
                        report.scene_version,
                        report.next_scene_version
                    ),
                    json_mode,
                ),
                Err(err) => print_refused(&err, json_mode),
            }
        }
        "apply" => {
            let (Some(path), Some(raw_req)) = (state_path, request_json) else {
                return usage_err(
                    "apply requires --state PATH and --request-json JSON",
                    json_mode,
                );
            };
            let req: OperationRequest = match serde_json::from_str(&raw_req) {
                Ok(parsed) => parsed,
                Err(err) => return usage_err(&format!("invalid request JSON: {err}"), json_mode),
            };
            let mut store = match RoomStore::open(&path) {
                Ok(s) => s,
                Err(err) => return print_refused(&err, json_mode),
            };
            match store.state_mut().apply(&req) {
                Ok(receipt) => {
                    if let Err(err) = store.save() {
                        return print_refused(&err, json_mode);
                    }
                    print_ok(
                        json!({"outcome": "ok", "receipt": receipt}),
                        &format!(
                            "applied {} op_id={} scene_version={} replayed={}",
                            receipt.action,
                            receipt.op_id,
                            receipt.committed_scene_version,
                            receipt.replayed
                        ),
                        json_mode,
                    )
                }
                Err(err) => print_refused(&err, json_mode),
            }
        }
        "deltas" => {
            let (Some(path), Some(actor), Some(from_ver)) = (state_path, principal, since) else {
                return usage_err(
                    "deltas requires --state PATH --principal ID --since VERSION",
                    json_mode,
                );
            };
            let store = match RoomStore::open(&path) {
                Ok(s) => s,
                Err(err) => return print_refused(&err, json_mode),
            };
            match store.state().deltas_since(&actor, from_ver) {
                Ok(batch) => print_ok(
                    json!({"outcome": "ok", "batch": batch}),
                    &format!(
                        "deltas head={} count={} resnapshot_required={}",
                        batch.head_scene_version,
                        batch.deltas.len(),
                        batch.resnapshot_required
                    ),
                    json_mode,
                ),
                Err(err) => print_refused(&err, json_mode),
            }
        }
        "export" => {
            let (Some(path), Some(actor), Some(mode)) = (state_path, principal, mode_str) else {
                return usage_err(
                    "export requires --state PATH --principal ID --mode public|private",
                    json_mode,
                );
            };
            let export_mode = match mode.as_str() {
                "public" => ExportMode::Public,
                "private" => ExportMode::Private,
                other => return usage_err(&format!("unknown --mode: {other}"), json_mode),
            };
            let store = match RoomStore::open(&path) {
                Ok(s) => s,
                Err(err) => return print_refused(&err, json_mode),
            };
            match store.state().export(&actor, export_mode) {
                Ok(bundle) => print_ok(
                    json!({"outcome": "ok", "export": bundle}),
                    &format!(
                        "export {:?} included={} excluded={}",
                        bundle.mode,
                        bundle.included_ids.len(),
                        bundle.excluded_ids.len()
                    ),
                    json_mode,
                ),
                Err(err) => print_refused(&err, json_mode),
            }
        }
        other => usage_err(&format!("unknown subcommand: {other}"), json_mode),
    }
}

fn next_value<'a>(
    args: &'a [String],
    idx: usize,
    flag: &str,
    json_mode: bool,
) -> Result<&'a str, u8> {
    let Some(val) = args.get(idx + 1) else {
        return Err(usage_err(&format!("missing {flag} value"), json_mode));
    };
    if val.starts_with("--") {
        return Err(usage_err(&format!("missing {flag} value"), json_mode));
    }
    Ok(val.as_str())
}

fn usage_err(msg: &str, json_mode: bool) -> u8 {
    if json_mode {
        println!("{}", json!({"outcome": "usage", "message": msg}));
    } else {
        eprintln!("usage error: {msg}");
    }
    EXIT_USAGE
}

fn print_ok(payload: Value, human: &str, json_mode: bool) -> u8 {
    if json_mode {
        println!("{payload}");
    } else {
        println!("{human}");
    }
    EXIT_DONE
}

fn print_refused(err: &RoomError, json_mode: bool) -> u8 {
    if json_mode {
        println!("{}", json!({"outcome": "refused", "error": err}));
    } else {
        eprintln!(
            "refused: {}",
            serde_json::to_string(err).unwrap_or_default()
        );
    }
    EXIT_REFUSED
}
