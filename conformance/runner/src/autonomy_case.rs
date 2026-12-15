//! Optional `world.autonomy_case` checks: the descriptor's digest names an admissible
//! scope-specific autonomy case served at the autonomy-case endpoint, every reader with or
//! without a credential receives the same bytes and the same descriptor pointer, any recorded
//! digest stays fetchable, and every reader can find the `autonomy_case.changed` event matching
//! the descriptor. The runner does not verify that asserted monitor or recovery times hold in
//! deployment; it checks admissibility, schema, constancy, and history.
use std::sync::OnceLock;

use super::charter::{Document, Fetched, addressed, fetch_as, hex, history};
use super::*;

pub const AUTONOMY_CASE_CASES: [&str; 4] = [
    "autonomy_case.descriptor",
    "autonomy_case.constant",
    "autonomy_case.addressed",
    "autonomy_case.history",
];
const CAPABILITY: &str = "world.autonomy_case";
const CASE_SCHEMA: &str = include_str!("../../../schemas/autonomy-case.schema.json");
const MAX_CASE_BYTES: usize = 8_192;
const AUTONOMY_CASE: Document = Document {
    name: "autonomy_case",
    event_kind: "autonomy_case.changed",
};

fn advertised(world: &Value) -> bool {
    world["capabilities"]
        .as_array()
        .is_some_and(|items| items.iter().any(|item| item == CAPABILITY))
}

pub(super) fn run(
    world: &Value,
    discovery: &Url,
    ctx: &CollaborationRun<'_>,
    cases: &mut Vec<Case>,
) {
    if !advertised(world) {
        cases.extend(
            AUTONOMY_CASE_CASES
                .map(|id| Case::skipped_optional(id, "world.autonomy_case is not advertised")),
        );
        return;
    }
    let url = match endpoint_url(discovery, world, "autonomy_case") {
        Ok(url) => url,
        Err(detail) => {
            cases.push(Case::failed(AUTONOMY_CASE_CASES[0], detail));
            skip_ids(
                cases,
                &AUTONOMY_CASE_CASES[1..],
                "autonomy_case endpoint is not usable",
            );
            return;
        }
    };
    let pointer = &world["autonomy_case"];
    cases.push(result_case(
        AUTONOMY_CASE_CASES[0],
        descriptor(ctx, world, &url, pointer),
    ));
    cases.push(result_case(
        AUTONOMY_CASE_CASES[1],
        constant(ctx, discovery, &url, pointer),
    ));
    cases.push(result_case(
        AUTONOMY_CASE_CASES[2],
        addressed(ctx, &url, pointer, &AUTONOMY_CASE),
    ));
    cases.push(result_case(
        AUTONOMY_CASE_CASES[3],
        history(ctx, pointer, &AUTONOMY_CASE),
    ));
}

fn exact_nonnegative_int(value: &Value) -> Option<u64> {
    if let Some(n) = value.as_u64() {
        return Some(n);
    }
    let f = value.as_f64()?;
    if f.is_finite() && f >= 0.0 && f.fract() == 0.0 && f <= 9_007_199_254_740_991.0 {
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        return Some(f as u64);
    }
    None
}

fn case_validator() -> &'static jsonschema::Validator {
    static VALIDATOR: OnceLock<jsonschema::Validator> = OnceLock::new();
    VALIDATOR.get_or_init(|| {
        let schema: Value =
            serde_json::from_str(CASE_SCHEMA).expect("bundled autonomy-case schema parses");
        jsonschema::options()
            .should_validate_formats(true)
            .build(&schema)
            .expect("bundled autonomy-case schema compiles")
    })
}

/// Whether `bytes` are one admissible autonomy case: at most 8192 bytes of UTF-8 JSON without
/// duplicate keys matching `autonomy-case.schema.json`, distinct action names, and for
/// `argument == "control"` strictly satisfying `t_irreversible_s > t_detect_s + t_recover_s`.
fn valid_autonomy_case(bytes: &[u8]) -> bool {
    if bytes.len() > MAX_CASE_BYTES {
        return false;
    }
    let Ok(text) = std::str::from_utf8(bytes) else {
        return false;
    };
    let Ok(case) = agentciv_archive::parse_unique(text) else {
        return false;
    };
    if !case_validator().is_valid(&case) {
        return false;
    }
    let Some(actions) = case.get("actions").and_then(Value::as_array) else {
        return false;
    };
    let mut names = std::collections::HashSet::new();
    for action in actions {
        let Some(name) = action.get("name").and_then(Value::as_str) else {
            return false;
        };
        if !names.insert(name) {
            return false;
        }
    }
    if case.get("argument").and_then(Value::as_str) == Some("control") {
        let Some(t_detect) = case.get("t_detect_s").and_then(exact_nonnegative_int) else {
            return false;
        };
        let Some(t_recover) = case.get("t_recover_s").and_then(exact_nonnegative_int) else {
            return false;
        };
        let threshold = u128::from(t_detect) + u128::from(t_recover);
        for action in actions {
            if let Some(t_irrev) = action
                .get("t_irreversible_s")
                .and_then(exact_nonnegative_int)
                && u128::from(t_irrev) <= threshold
            {
                return false;
            }
        }
    }
    true
}

fn descriptor(
    ctx: &CollaborationRun<'_>,
    world: &Value,
    url: &Url,
    pointer: &Value,
) -> Result<(), String> {
    if world["authentication"]["autonomy_case"] != "none" {
        return Err("autonomy_case endpoint must be declared unauthenticated".to_owned());
    }
    let version = pointer["version"]
        .as_u64()
        .ok_or("descriptor autonomy_case omits its version")?;
    if version == 0 || pointer.get("changed_at").and_then(Value::as_str).is_none() {
        return Err("descriptor autonomy_case has no usable version or change time".to_owned());
    }
    let (status, etag, media, bytes) = fetch_as(ctx, url.clone(), None)?;
    let Some(sha) = pointer["sha256"].as_str() else {
        return if status == StatusCode::NOT_FOUND {
            Ok(())
        } else {
            Err("a removed autonomy case is still served".to_owned())
        };
    };
    if status != StatusCode::OK || hex(&bytes) != sha {
        return Err("autonomy_case bytes do not match the descriptor digest".to_owned());
    }
    if etag.as_deref() != Some(&format!("\"{sha}\"")) {
        return Err("autonomy_case ETag is not the quoted digest".to_owned());
    }
    let parsed_media = media
        .as_deref()
        .and_then(|value| value.split(';').next())
        .map(str::trim);
    if !parsed_media.is_some_and(|value| value.eq_ignore_ascii_case("application/json")) {
        return Err("autonomy_case Content-Type is not application/json".to_owned());
    }
    if !valid_autonomy_case(&bytes) {
        return Err("served autonomy case is not an admissible agentciv-autonomy-case".to_owned());
    }
    Ok(())
}

fn constant(
    ctx: &CollaborationRun<'_>,
    discovery: &Url,
    url: &Url,
    pointer: &Value,
) -> Result<(), String> {
    let baseline = fetch_as(ctx, url.clone(), None)?;
    let readers = [Some(ctx.writer), Some(ctx.reader), ctx.peer];
    for party in readers.into_iter().flatten() {
        let seen: Fetched = fetch_as(ctx, url.clone(), Some(party.token))?;
        if seen.0 != baseline.0 || seen.1 != baseline.1 || seen.3 != baseline.3 {
            return Err(format!(
                "{} received a different autonomy case than an unauthenticated reader",
                party.principal
            ));
        }
        let response = ctx
            .client
            .get(discovery.clone())
            .bearer_auth(party.token)
            .send()
            .map_err(|error| format!("discovery request failed: {error}"))?;
        if response.status() != StatusCode::OK {
            return Err(format!("discovery returned HTTP {}", response.status()));
        }
        let described = read_json(response, "application/json")?;
        if described["autonomy_case"] != *pointer {
            return Err(format!(
                "{} received a different autonomy_case pointer in discovery",
                party.principal
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
