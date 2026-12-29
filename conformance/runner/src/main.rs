use std::env;
use std::process::ExitCode;

const USAGE: &str = "usage: agentciv-conformance --discovery URL [--principal ID] [--reader ID] [--peer ID] [--retention-window-test] [--peers-expiry-test] [--rooms-test] [--lifecycle prepare|verify|policy|rotate|revoke|restore|remove|race-prepare|race-verify|crash-prepare|crash-verify --checkpoint PATH]\n       agentciv-conformance serve-scenario MANIFEST [--listen 127.0.0.1:0] [--report FILE] [--timeout-seconds N]\n       agentciv-conformance --signing-public-keys";
const CREDENTIAL_HELP: &str = "Environment variables. Values are read only from the environment and never printed.\nCredentials (bearer tokens):\n  AGENTCIV_CONFORMANCE_TOKEN             token of --principal, the writer (required with --principal)\n  AGENTCIV_CONFORMANCE_READER_TOKEN      token of --reader, a read-only principal (required with --reader)\n  AGENTCIV_CONFORMANCE_PEER_TOKEN        token of --peer, a second writer (required with --peer)\n  AGENTCIV_CONFORMANCE_OLD_READER_TOKEN  replaced reader token (required by --lifecycle rotate)\nWhen the host advertises collaboration.submit, pass --peer and its token; without them the cases that need a second writer are reported as required skips, not tested, and the run does not pass.\nSigning seeds (optional):\n  AGENTCIV_CONFORMANCE_ED25519_SEED\n  AGENTCIV_CONFORMANCE_ML_DSA_SEED\n  AGENTCIV_CONFORMANCE_EXPIRED_ED25519_SEED\n  AGENTCIV_CONFORMANCE_HYBRID_SEED";
const SIGNING_HELP: &str = "Signed-request cases: set AGENTCIV_CONFORMANCE_ED25519_SEED (64 hex characters) to the seed of an Ed25519 key registered to --principal, and optionally AGENTCIV_CONFORMANCE_ML_DSA_SEED for an ML-DSA-65 key registered to the same principal. AGENTCIV_CONFORMANCE_EXPIRED_ED25519_SEED optionally names an Ed25519 key registered to that principal with a past not_after, for signature.key_expired. AGENTCIV_CONFORMANCE_HYBRID_SEED optionally names an RFC 10073 ed25519+ml-dsa-65 key (128 hex characters: the ML-DSA-65 seed, then the Ed25519 secret) registered to that principal, for the signature.hybrid_* cases. --signing-public-keys prints their public keys in the host credential form.";

const WRITER_TOKEN: (&str, &str) = ("AGENTCIV_CONFORMANCE_TOKEN", "--principal");
const READER_TOKEN: (&str, &str) = ("AGENTCIV_CONFORMANCE_READER_TOKEN", "--reader");
const PEER_TOKEN: (&str, &str) = ("AGENTCIV_CONFORMANCE_PEER_TOKEN", "--peer");

/// Read every named credential variable, reporting all unset or empty ones in one error.
fn credentials(wanted: &[(&str, &str)]) -> Result<Vec<String>, String> {
    let mut values = Vec::with_capacity(wanted.len());
    let mut missing = Vec::new();
    for (name, option) in wanted {
        match env::var(name) {
            Ok(value) if !value.is_empty() => values.push(value),
            _ => missing.push(format!("{name} (for {option})")),
        }
    }
    if missing.is_empty() {
        Ok(values)
    } else {
        Err(format!(
            "set nonempty credential environment variables: {}; see --help",
            missing.join(", ")
        ))
    }
}

/// The credential variables a run with these principal options needs.
fn wanted_credentials(peer: bool) -> Vec<(&'static str, &'static str)> {
    let mut wanted = vec![WRITER_TOKEN, READER_TOKEN];
    if peer {
        wanted.push(PEER_TOKEN);
    }
    wanted
}

/// Read the optional signing seeds. `Ok(None)` when no Ed25519 seed is set.
fn signing_seeds() -> Result<Option<agentciv_conformance::SigningSeeds>, String> {
    let ml_dsa = env::var("AGENTCIV_CONFORMANCE_ML_DSA_SEED").ok();
    let expired = env::var("AGENTCIV_CONFORMANCE_EXPIRED_ED25519_SEED").ok();
    let hybrid = env::var("AGENTCIV_CONFORMANCE_HYBRID_SEED").ok();
    match env::var("AGENTCIV_CONFORMANCE_ED25519_SEED") {
        Ok(ed25519) => {
            let mut seeds =
                agentciv_conformance::SigningSeeds::from_hex(&ed25519, ml_dsa.as_deref())?;
            if let Some(expired) = expired {
                seeds = seeds.with_expired_ed25519(&expired)?;
            }
            if let Some(hybrid) = hybrid {
                seeds = seeds.with_hybrid(&hybrid)?;
            }
            Ok(Some(seeds))
        }
        Err(_) if ml_dsa.is_some() || expired.is_some() || hybrid.is_some() => Err(
            "AGENTCIV_CONFORMANCE_ML_DSA_SEED, AGENTCIV_CONFORMANCE_EXPIRED_ED25519_SEED, and AGENTCIV_CONFORMANCE_HYBRID_SEED require AGENTCIV_CONFORMANCE_ED25519_SEED"
                .to_owned(),
        ),
        Err(_) => Ok(None),
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    match args.as_slice() {
        [flag] if flag == "--help" || flag == "-h" => {
            println!("{USAGE}\nOptions: --help, --version\n{CREDENTIAL_HELP}\n{SIGNING_HELP}");
            return ExitCode::SUCCESS;
        }
        [flag] if flag == "--signing-public-keys" => {
            return match signing_seeds() {
                Ok(Some(seeds)) => {
                    println!("{}", seeds.public_keys());
                    ExitCode::SUCCESS
                }
                Ok(None) => {
                    eprintln!("set AGENTCIV_CONFORMANCE_ED25519_SEED");
                    ExitCode::FAILURE
                }
                Err(detail) => {
                    eprintln!("{detail}");
                    ExitCode::FAILURE
                }
            };
        }
        [flag] if flag == "--version" || flag == "-V" => {
            println!("agentciv-conformance {}", env!("CARGO_PKG_VERSION"));
            return ExitCode::SUCCESS;
        }
        [cmd, rest @ ..] if cmd == "serve-scenario" => {
            return run_serve_scenario(rest);
        }
        _ => {}
    }
    let mut discovery = None;
    let mut principal = None;
    let mut reader = None;
    let mut peer = None;
    let mut lifecycle = None;
    let mut checkpoint = None;
    let mut retention = false;
    let mut peers_expiry = false;
    let mut rooms = false;
    let mut index = 0;
    while index < args.len() {
        let value = args.get(index + 1).map(String::as_str);
        match args[index].as_str() {
            "--retention-window-test" => {
                retention = true;
                index += 1;
                continue;
            }
            "--peers-expiry-test" => {
                peers_expiry = true;
                index += 1;
                continue;
            }
            "--rooms-test" => {
                rooms = true;
                index += 1;
                continue;
            }
            "--discovery" => discovery = value,
            "--principal" => principal = value,
            "--reader" => reader = value,
            "--peer" => peer = value,
            "--lifecycle" => lifecycle = value,
            "--checkpoint" => checkpoint = value,
            _ => {
                eprintln!("{USAGE}");
                return ExitCode::FAILURE;
            }
        }
        index += 2;
    }
    if discovery.is_none() || index != args.len() {
        eprintln!("{USAGE}");
        return ExitCode::FAILURE;
    }
    if peers_expiry {
        if principal.is_some()
            || reader.is_some()
            || peer.is_some()
            || retention
            || rooms
            || lifecycle.is_some()
            || checkpoint.is_some()
        {
            eprintln!("the peer list expiry observation takes only --discovery");
            return ExitCode::FAILURE;
        }
        let report = agentciv_conformance::run_peers_expiry(discovery.expect("discovery"));
        return emit_report(&report);
    }
    if peer.is_some() && reader.is_none() {
        eprintln!("--peer requires --reader");
        return ExitCode::FAILURE;
    }
    if rooms
        && (principal.is_none()
            || reader.is_none()
            || retention
            || lifecycle.is_some()
            || checkpoint.is_some())
    {
        eprintln!(
            "rooms testing requires writer and reader, without retention or lifecycle options"
        );
        return ExitCode::FAILURE;
    }
    if retention
        && (principal.is_none()
            || reader.is_none()
            || lifecycle.is_some()
            || checkpoint.is_some()
            || peer.is_some())
    {
        eprintln!(
            "retention testing requires writer and reader, without lifecycle or peer options"
        );
        return ExitCode::FAILURE;
    }
    if lifecycle.is_some() || checkpoint.is_some() {
        let (Some(phase), Some(path), Some(writer), Some(reader)) =
            (lifecycle, checkpoint, principal, reader)
        else {
            eprintln!("lifecycle requires --checkpoint, --principal, and --reader");
            return ExitCode::FAILURE;
        };
        let tokens = match credentials(&wanted_credentials(peer.is_some())) {
            Ok(tokens) => tokens,
            Err(detail) => {
                eprintln!("{detail}");
                return ExitCode::FAILURE;
            }
        };
        let (writer_token, reader_token) = (&tokens[0], &tokens[1]);
        let peer_token = tokens.get(2);
        let report = agentciv_conformance::run_lifecycle(
            discovery.expect("discovery"),
            (writer, writer_token),
            (reader, reader_token),
            peer.zip(peer_token.map(String::as_str)),
            phase,
            std::path::Path::new(path),
        );
        return emit_report(&report);
    }
    let report = match (principal, reader) {
        (None, None) => agentciv_conformance::run(discovery.expect("discovery")),
        (Some(principal), None) => {
            let token = match credentials(&[WRITER_TOKEN]) {
                Ok(mut tokens) => tokens.remove(0),
                Err(detail) => {
                    eprintln!("{detail}");
                    return ExitCode::FAILURE;
                }
            };
            if principal.is_empty() {
                eprintln!("principal must be nonempty");
                return ExitCode::FAILURE;
            }
            agentciv_conformance::run_authenticated(
                discovery.expect("discovery"),
                principal,
                &token,
            )
        }
        (Some(principal), Some(reader)) => {
            let tokens = match credentials(&wanted_credentials(peer.is_some())) {
                Ok(tokens) => tokens,
                Err(detail) => {
                    eprintln!("{detail}");
                    return ExitCode::FAILURE;
                }
            };
            let (token, reader_token) = (&tokens[0], &tokens[1]);
            let peer_token = tokens.get(2).map(String::as_str);
            if principal.is_empty() || reader.is_empty() || peer.is_some_and(str::is_empty) {
                eprintln!("principals must be nonempty");
                return ExitCode::FAILURE;
            }
            if retention {
                agentciv_conformance::run_retention(
                    discovery.expect("discovery"),
                    (principal, token),
                    (reader, reader_token),
                )
            } else if rooms {
                agentciv_conformance::run_rooms(
                    discovery.expect("discovery"),
                    (principal, token),
                    (reader, reader_token),
                    peer.zip(peer_token),
                )
            } else {
                let seeds = match signing_seeds() {
                    Ok(seeds) => seeds,
                    Err(detail) => {
                        eprintln!("{detail}");
                        return ExitCode::FAILURE;
                    }
                };
                agentciv_conformance::run_extended_signed(
                    discovery.expect("discovery"),
                    (principal, token),
                    (reader, reader_token),
                    peer.zip(peer_token),
                    seeds.as_ref(),
                )
            }
        }
        (None, Some(_)) => {
            eprintln!("--reader requires --principal");
            return ExitCode::FAILURE;
        }
    };
    emit_report(&report)
}

fn emit_report(report: &agentciv_conformance::Report) -> ExitCode {
    println!("{}", report.to_json());
    let untested = report.untested_without_peer();
    if untested > 0 {
        eprintln!(
            "setup: the host advertises collaboration.submit, so {untested} required cases need a second writing principal and were not tested; add one to the world, then pass --peer ID and set AGENTCIV_CONFORMANCE_PEER_TOKEN"
        );
    }
    if report.passed() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

fn run_serve_scenario(args: &[String]) -> ExitCode {
    let Some(manifest_arg) = args.first() else {
        eprintln!("{USAGE}");
        return ExitCode::FAILURE;
    };
    let mut listen: std::net::SocketAddr = "127.0.0.1:0".parse().expect("loopback socket");
    let mut report: Option<&std::path::Path> = None;
    let mut timeout_seconds: u64 = 30;
    let mut index = 1usize;
    while index < args.len() {
        let Some(value) = args.get(index + 1) else {
            eprintln!("{USAGE}");
            return ExitCode::FAILURE;
        };
        match args[index].as_str() {
            "--listen" => {
                let Ok(parsed) = value.parse() else {
                    eprintln!("invalid --listen socket address");
                    return ExitCode::FAILURE;
                };
                listen = parsed;
            }
            "--report" => {
                report = Some(std::path::Path::new(value));
            }
            "--timeout-seconds" => {
                let Ok(parsed) = value.parse::<u64>() else {
                    eprintln!("invalid --timeout-seconds value");
                    return ExitCode::FAILURE;
                };
                timeout_seconds = parsed;
            }
            _ => {
                eprintln!("{USAGE}");
                return ExitCode::FAILURE;
            }
        }
        index += 2;
    }

    let scenario =
        match agentciv_conformance::faults::load_scenario(std::path::Path::new(manifest_arg)) {
            Ok(loaded) => loaded,
            Err(detail) => {
                eprintln!("{detail}");
                return ExitCode::FAILURE;
            }
        };
    let transcript = match agentciv_conformance::faults::serve_scenario(
        &scenario,
        listen,
        std::time::Duration::from_secs(timeout_seconds),
        report,
    ) {
        Ok(transcript) => transcript,
        Err(detail) => {
            eprintln!("{detail}");
            return ExitCode::FAILURE;
        }
    };
    if report.is_none()
        && let Ok(encoded) = serde_json::to_string(&transcript.to_json_value())
    {
        println!("{encoded}");
    }
    if transcript.completed {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
