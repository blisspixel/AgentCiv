use std::env;
use std::process::ExitCode;

const USAGE: &str = "usage: agentciv-conformance --discovery URL [--principal ID] [--reader ID] [--peer ID] [--retention-window-test] [--peers-expiry-test] [--lifecycle prepare|verify|policy|rotate|revoke|restore|remove|race-prepare|race-verify|crash-prepare|crash-verify --checkpoint PATH]\n       agentciv-conformance --signing-public-keys";
const SIGNING_HELP: &str = "Signed-request cases: set AGENTCIV_CONFORMANCE_ED25519_SEED (64 hex characters) to the seed of an Ed25519 key registered to --principal, and optionally AGENTCIV_CONFORMANCE_ML_DSA_SEED for an ML-DSA-65 key registered to the same principal. AGENTCIV_CONFORMANCE_EXPIRED_ED25519_SEED optionally names an Ed25519 key registered to that principal with a past not_after, for signature.key_expired. AGENTCIV_CONFORMANCE_HYBRID_SEED optionally names an RFC 10073 ed25519+ml-dsa-65 key (128 hex characters: the ML-DSA-65 seed, then the Ed25519 secret) registered to that principal, for the signature.hybrid_* cases. --signing-public-keys prints their public keys in the host credential form.";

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
            println!("{USAGE}\nOptions: --help, --version\n{SIGNING_HELP}");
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
        let credentials = [
            "AGENTCIV_CONFORMANCE_TOKEN",
            "AGENTCIV_CONFORMANCE_READER_TOKEN",
        ]
        .map(env::var);
        let [Ok(writer_token), Ok(reader_token)] = credentials else {
            eprintln!(
                "set writer and reader conformance credential environment variables for lifecycle testing"
            );
            return ExitCode::FAILURE;
        };
        let peer_token = if peer.is_some() {
            match env::var("AGENTCIV_CONFORMANCE_PEER_TOKEN") {
                Ok(token) => Some(token),
                Err(_) => {
                    eprintln!("set AGENTCIV_CONFORMANCE_PEER_TOKEN for the writing peer");
                    return ExitCode::FAILURE;
                }
            }
        } else {
            None
        };
        let report = agentciv_conformance::run_lifecycle(
            discovery.expect("discovery"),
            (writer, &writer_token),
            (reader, &reader_token),
            peer.zip(peer_token.as_deref()),
            phase,
            std::path::Path::new(path),
        );
        return emit_report(&report);
    }
    let report = match (principal, reader) {
        (None, None) => agentciv_conformance::run(discovery.expect("discovery")),
        (Some(principal), None) => {
            let Ok(token) = env::var("AGENTCIV_CONFORMANCE_TOKEN") else {
                eprintln!("set AGENTCIV_CONFORMANCE_TOKEN for the credentialed smoke test");
                return ExitCode::FAILURE;
            };
            if token.is_empty() || principal.is_empty() {
                eprintln!("token and principal must be nonempty");
                return ExitCode::FAILURE;
            }
            agentciv_conformance::run_authenticated(
                discovery.expect("discovery"),
                principal,
                &token,
            )
        }
        (Some(principal), Some(reader)) => {
            let Ok(token) = env::var("AGENTCIV_CONFORMANCE_TOKEN") else {
                eprintln!("set AGENTCIV_CONFORMANCE_TOKEN for the writer");
                return ExitCode::FAILURE;
            };
            let Ok(reader_token) = env::var("AGENTCIV_CONFORMANCE_READER_TOKEN") else {
                eprintln!("set AGENTCIV_CONFORMANCE_READER_TOKEN for the read-only principal");
                return ExitCode::FAILURE;
            };
            if token.is_empty()
                || reader_token.is_empty()
                || principal.is_empty()
                || reader.is_empty()
            {
                eprintln!("tokens and principals must be nonempty");
                return ExitCode::FAILURE;
            }
            if retention {
                agentciv_conformance::run_retention(
                    discovery.expect("discovery"),
                    (principal, &token),
                    (reader, &reader_token),
                )
            } else {
                let peer_token = match peer {
                    Some(peer) => {
                        let Ok(peer_token) = env::var("AGENTCIV_CONFORMANCE_PEER_TOKEN") else {
                            eprintln!("set AGENTCIV_CONFORMANCE_PEER_TOKEN for the second writer");
                            return ExitCode::FAILURE;
                        };
                        if peer.is_empty() || peer_token.is_empty() {
                            eprintln!("tokens and principals must be nonempty");
                            return ExitCode::FAILURE;
                        }
                        Some(peer_token)
                    }
                    None => None,
                };
                let seeds = match signing_seeds() {
                    Ok(seeds) => seeds,
                    Err(detail) => {
                        eprintln!("{detail}");
                        return ExitCode::FAILURE;
                    }
                };
                agentciv_conformance::run_extended_signed(
                    discovery.expect("discovery"),
                    (principal, &token),
                    (reader, &reader_token),
                    peer.zip(peer_token.as_deref()),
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
    if report.passed() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
