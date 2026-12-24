use agentciv_reader::http::{Config, MAX_CONFIG_BYTES, read, sync};
use agentciv_reader::{Error, Result};
use std::fs::File;
use std::io::{Read, Write};
use std::process::ExitCode;

fn input(path: &str, maximum: usize) -> Result<String> {
    let mut bytes = Vec::new();
    File::open(path)
        .map_err(|_| Error::InputUnavailable)?
        .take((maximum + 1) as u64)
        .read_to_end(&mut bytes)
        .map_err(|_| Error::InputUnavailable)?;
    if bytes.len() > maximum {
        return Err(Error::InputLimit);
    }
    String::from_utf8(bytes).map_err(|_| Error::InvalidUtf8)
}

/// Evaluate peer lists and keep the rollback cache when one is named. The cache is written
/// only after the view passed its schema, so a refused run leaves the previous cache.
fn peers(config: &str, saved: Option<&str>, cache_path: Option<&str>) -> Result<serde_json::Value> {
    use agentciv_reader::peers::{
        MAX_PEER_CONFIG_BYTES, PeerCache, PeerConfig, fetch_peers, review, view_json,
    };
    let config = PeerConfig::parse(&input(config, MAX_PEER_CONFIG_BYTES)?)?;
    let cache = cache_path
        .map(|path| PeerCache::load(std::path::Path::new(path)))
        .transpose()?
        .flatten();
    let now = config.evaluation_time();
    let outcome = match saved {
        Some(path) => review(
            &config,
            &input(path, agentciv_archive::MAX_INPUT_BYTES)?,
            cache.as_ref(),
            now,
        )?,
        None => fetch_peers(&config, cache.as_ref(), now)?,
    };
    let view = view_json(&outcome.view)?;
    if let Some(path) = cache_path {
        outcome.cache.write(std::path::Path::new(path))?;
    }
    Ok(view)
}

fn run(args: &[String]) -> Result<(serde_json::Value, bool)> {
    let ok = |value: serde_json::Value| Ok((value, true));
    match args {
        [command, config] if command == "fetch-peers" => ok(peers(config, None, None)?),
        [command, config, cache] if command == "fetch-peers" => {
            ok(peers(config, None, Some(cache))?)
        }
        [command, config, saved] if command == "peers" => ok(peers(config, Some(saved), None)?),
        [command, config, saved, cache] if command == "peers" => {
            ok(peers(config, Some(saved), Some(cache))?)
        }
        [command, path] if command == "check-request" => {
            agentciv_reader::requests::check(&input(
                path,
                agentciv_reader::requests::MAX_REQUEST_BYTES,
            )?)?;
            ok(serde_json::json!({
                "outcome": "valid", "scope": "request_syntax", "acceptance": "not_established"
            }))
        }
        [command, path] if command == "read" => {
            let result = read(&Config::parse(&input(path, MAX_CONFIG_BYTES)?)?)?;
            ok(serde_json::to_value(result).map_err(|_| Error::Output)?)
        }
        [command, path, previous] if command == "sync" => {
            let result = sync(
                &Config::parse(&input(path, MAX_CONFIG_BYTES)?)?,
                &input(previous, agentciv_archive::MAX_INPUT_BYTES)?,
            )?;
            ok(serde_json::to_value(result).map_err(|_| Error::Output)?)
        }
        [command, path] if command == "changes" => {
            let result = agentciv_reader::changes::read_changes(
                &Config::parse(&input(path, MAX_CONFIG_BYTES)?)?,
                None,
            )?;
            ok(serde_json::to_value(result).map_err(|_| Error::Output)?)
        }
        [command, path, previous] if command == "changes" => {
            let result = agentciv_reader::changes::resume_changes(
                &Config::parse(&input(path, MAX_CONFIG_BYTES)?)?,
                &input(previous, agentciv_archive::MAX_INPUT_BYTES)?,
            )?;
            ok(serde_json::to_value(result).map_err(|_| Error::Output)?)
        }
        [command, path, query] if command == "offers-page" => {
            ok(agentciv_reader::offers::project_page(
                &input(path, agentciv_archive::MAX_INPUT_BYTES)?,
                query,
                None,
            )?)
        }
        [command, path, query, continuation] if command == "offers-page" => {
            ok(agentciv_reader::offers::project_page(
                &input(path, agentciv_archive::MAX_INPUT_BYTES)?,
                query,
                Some(continuation),
            )?)
        }
        [command, path, query] if command == "offers" => ok(agentciv_reader::offers::project(
            &input(path, agentciv_archive::MAX_INPUT_BYTES)?,
            query,
        )?),
        [command, path] if command == "corrections" => ok(agentciv_reader::corrections::project(
            &input(path, agentciv_archive::MAX_INPUT_BYTES)?,
        )?),
        [command, path] if command == "inspect-referral" => ok(agentciv_reader::referral::inspect(
            &input(path, agentciv_reader::referral::MAX_REFERRAL_BYTES)?,
        )?),
        [command, config] if command == "fetch-referral" => {
            agentciv_reader::referral_fetch::fetch_referral_command(&input(
                config,
                agentciv_reader::referral_fetch::MAX_FETCH_REFERRAL_CONFIG_BYTES,
            )?)
        }
        [command, head, policy] if command == "verify-checkpoint-head" => {
            agentciv_reader::checkpoint_cli::verify_head_command(
                &input(head, agentciv_reader::checkpoint::MAX_SIGNED_HEAD_BYTES)?,
                &input(
                    policy,
                    agentciv_reader::checkpoint_cli::MAX_HEAD_POLICY_BYTES,
                )?,
            )
        }
        [command, first, second, policy] if command == "compare-checkpoint-heads" => {
            agentciv_reader::checkpoint_cli::compare_heads_command(
                &input(first, agentciv_reader::checkpoint::MAX_SIGNED_HEAD_BYTES)?,
                &input(second, agentciv_reader::checkpoint::MAX_SIGNED_HEAD_BYTES)?,
                &input(
                    policy,
                    agentciv_reader::checkpoint_cli::MAX_HEAD_POLICY_BYTES,
                )?,
                None,
            )
        }
        [command, first, second, policy, proof] if command == "compare-checkpoint-heads" => {
            agentciv_reader::checkpoint_cli::compare_heads_command(
                &input(first, agentciv_reader::checkpoint::MAX_SIGNED_HEAD_BYTES)?,
                &input(second, agentciv_reader::checkpoint::MAX_SIGNED_HEAD_BYTES)?,
                &input(
                    policy,
                    agentciv_reader::checkpoint_cli::MAX_HEAD_POLICY_BYTES,
                )?,
                Some(&input(
                    proof,
                    agentciv_reader::checkpoint_cli::MAX_PROOF_BYTES,
                )?),
            )
        }
        [command, config] if command == "fetch-checkpoint" => {
            agentciv_reader::checkpoint_cli::fetch_checkpoint_command(
                &input(
                    config,
                    agentciv_reader::checkpoint_cli::MAX_FETCH_CHECKPOINT_CONFIG_BYTES,
                )?,
                None,
            )
        }
        [command, config, previous] if command == "fetch-checkpoint" => {
            agentciv_reader::checkpoint_cli::fetch_checkpoint_command(
                &input(
                    config,
                    agentciv_reader::checkpoint_cli::MAX_FETCH_CHECKPOINT_CONFIG_BYTES,
                )?,
                Some(&input(
                    previous,
                    agentciv_reader::checkpoint::MAX_SIGNED_HEAD_BYTES,
                )?),
            )
        }
        [command, path] if command == "inspect-webfinger" => ok(
            agentciv_reader::webfinger::inspect_webfinger_file(std::path::Path::new(path))?,
        ),
        [command, path] if command == "locate-room" => {
            use agentciv_reader::locate::{LocateConfig, MAX_LOCATE_CONFIG_BYTES, locate};
            ok(locate(&LocateConfig::parse(&input(
                path,
                MAX_LOCATE_CONFIG_BYTES,
            )?)?)?)
        }
        [command, case, witness] if command == "check-memory-edits" => {
            use agentciv_reader::memory_edits::{MAX_CASE_BYTES, MAX_WITNESS_BYTES, check};
            ok(check(
                &input(case, MAX_CASE_BYTES)?,
                &input(witness, MAX_WITNESS_BYTES)?,
            )?)
        }
        [command, path] if command == "quarantine-view" => ok(
            agentciv_reader::quarantine::project(&input(path, agentciv_archive::MAX_INPUT_BYTES)?)?,
        ),
        _ => Err(Error::Configuration),
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args == ["--version"] {
        println!("agentciv-reader {}", env!("CARGO_PKG_VERSION"));
        return ExitCode::SUCCESS;
    }
    if args == ["--help"] || args == ["-h"] {
        println!(
            "Usage:\n  agentciv-reader read CONFIG\n  agentciv-reader sync CONFIG PREVIOUS_READ_RESULT\n  agentciv-reader changes CONFIG [PREVIOUS_CHANGES_RESULT]\n  agentciv-reader offers READ_RESULT QUERY\n  agentciv-reader offers-page READ_RESULT QUERY [CONTINUATION]\n  agentciv-reader corrections READ_RESULT\n  agentciv-reader check-request REQUEST_FILE\n  agentciv-reader inspect-referral REFERRAL_FILE\n  agentciv-reader fetch-referral REFERRAL_CONFIG\n  agentciv-reader verify-checkpoint-head HEAD POLICY\n  agentciv-reader compare-checkpoint-heads FIRST SECOND POLICY [PROOF]\n  agentciv-reader fetch-checkpoint CONFIG [PREVIOUS_HEAD]\n  agentciv-reader inspect-webfinger JRD_FILE\n  agentciv-reader quarantine-view READ_RESULT\n  agentciv-reader fetch-peers PEER_CONFIG [CACHE]\n  agentciv-reader peers PEER_CONFIG PEER_VIEW [CACHE]\n  agentciv-reader locate-room LOCATE_CONFIG\n  agentciv-reader check-memory-edits CASE WITNESS\n\nCommands:\n  read                Read bounded loopback history, preserving exact originals.\n  sync                Validate a private saved prefix and fetch new events.\n  changes             Read bounded change stream while preserving originals.\n  offers              Inspect example activities offline from a complete read.\n  offers-page         Page activities offline with observation-bound cursor.\n  corrections         List visible work citing objected or superseded work.\n  check-request       Check request syntax offline; acceptance not established.\n  inspect-referral    Validate referral structure, base64, key id, and digest.\n  fetch-referral      Fetch a loopback signed referral against pinned keys.\n  verify-checkpoint-head   Verify a signed checkpoint head offline.\n  compare-checkpoint-heads Compare two signed heads for split_view evidence.\n  fetch-checkpoint    Fetch and verify a loopback signed checkpoint head.\n  inspect-webfinger   Validate RFC 7033 WebFinger JRD structure and URI hygiene.\n  quarantine-view     Wrap a saved read in CaMeL-Lite untrusted provenance tags.\n  fetch-peers         Follow signed peer lists from chosen seeds within budgets.\n  peers               Re-verify and re-filter a saved peer view offline.\n  locate-room         Ask one WebFinger host where a room's descriptor is.\n  check-memory-edits  Flag memory leaf changes lacking a signed edit record.\n\nConfig fields:\n  origin, token, world; optional traversal, budgets and prefix_validation.\n  Peer config: seeds; optional public_https (off by default), allow, block,\n  budgets and evaluate_at.\n  Locate config: resource (room origin or world id); optional\n  webfinger_origin, public_https (off by default) and budgets.\n\nCopying:\n  Reading grants no copying permission. Keep private configurations private."
        );
        return ExitCode::SUCCESS;
    }
    let valid_usage = matches!(args.as_slice(), [command, _] if matches!(
        command.as_str(),
        "read"
            | "changes"
            | "corrections"
            | "check-request"
            | "inspect-referral"
            | "fetch-referral"
            | "fetch-checkpoint"
            | "inspect-webfinger"
            | "quarantine-view"
            | "fetch-peers"
            | "locate-room"
    )) || matches!(args.as_slice(), [command, _, _] if matches!(
        command.as_str(),
        "sync"
            | "changes"
            | "offers"
            | "offers-page"
            | "fetch-peers"
            | "peers"
            | "check-memory-edits"
            | "verify-checkpoint-head"
            | "fetch-checkpoint"
    )) || matches!(args.as_slice(), [command, _, _, _] if matches!(
        command.as_str(),
        "offers-page" | "peers" | "compare-checkpoint-heads"
    )) || matches!(args.as_slice(), [command, _, _, _, _] if matches!(
        command.as_str(),
        "compare-checkpoint-heads"
    ));
    if !valid_usage {
        eprintln!(
            "{}",
            serde_json::json!({"outcome":"failed", "code":"usage",
            "usage":"agentciv-reader read CONFIG | sync CONFIG PREVIOUS_READ_RESULT | changes CONFIG [PREVIOUS_CHANGES_RESULT] | offers READ_RESULT QUERY | offers-page READ_RESULT QUERY [CONTINUATION] | corrections READ_RESULT | check-request REQUEST_FILE | inspect-referral REFERRAL_FILE | fetch-referral REFERRAL_CONFIG | verify-checkpoint-head HEAD_FILE POLICY_FILE | compare-checkpoint-heads FIRST_HEAD SECOND_HEAD POLICY_FILE [PROOF_FILE] | fetch-checkpoint CHECKPOINT_CONFIG [PREVIOUS_HEAD] | inspect-webfinger JRD_FILE | quarantine-view READ_RESULT | fetch-peers PEER_CONFIG [CACHE] | peers PEER_CONFIG PEER_VIEW [CACHE] | locate-room LOCATE_CONFIG | check-memory-edits CASE WITNESS",
            "help":"agentciv-reader --help"})
        );
        return ExitCode::from(2);
    }
    let outcome = run(&args).and_then(|(result, success)| {
        let bytes = serde_json::to_vec(&result).map_err(|_| Error::Output)?;
        let mut stdout = std::io::stdout().lock();
        stdout
            .write_all(&bytes)
            .and_then(|()| stdout.flush())
            .map_err(|_| Error::Output)?;
        Ok(success)
    });
    match outcome {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(error) => {
            let failure = serde_json::json!({"outcome":"failed","code":error.code()});
            eprintln!("{failure}");
            ExitCode::FAILURE
        }
    }
}
