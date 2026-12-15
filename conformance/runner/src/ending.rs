//! Optional `world.ending` checks: the descriptor's planned ending is well formed, respects the
//! notice period unless it states a basis, and is the same for every reader; every reader can
//! find the `ending.noticed` event that matches it. The runner does not judge the basis, and a
//! notice is not a promise that the world runs until the planned end.
use super::*;

pub const ENDING_CASES: [&str; 2] = ["ending.descriptor", "ending.event_visible"];
const CAPABILITY: &str = "world.ending";
/// The notice period in seconds: 30 days (docs/ENDING_NOTICE.md).
const NOTICE_PERIOD_SECONDS: i64 = 30 * 86_400;

fn advertised(world: &Value) -> bool {
    world["capabilities"]
        .as_array()
        .is_some_and(|items| items.iter().any(|item| item == CAPABILITY))
}

/// Seconds since 1970 for a UTC timestamp spelled exactly `YYYY-MM-DDTHH:MM:SSZ`.
fn utc_seconds(text: &str) -> Option<i64> {
    let bytes = text.as_bytes();
    if bytes.len() != 20 {
        return None;
    }
    for (index, byte) in bytes.iter().enumerate() {
        let ok = match index {
            4 | 7 => *byte == b'-',
            10 => *byte == b'T',
            13 | 16 => *byte == b':',
            19 => *byte == b'Z',
            _ => byte.is_ascii_digit(),
        };
        if !ok {
            return None;
        }
    }
    let number = |start: usize, end: usize| text[start..end].parse::<i64>().ok();
    let (year, month, day) = (number(0, 4)?, number(5, 7)?, number(8, 10)?);
    let (hour, minute, second) = (number(11, 13)?, number(14, 16)?, number(17, 19)?);
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let month_days = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return None,
    };
    if day < 1 || day > month_days || hour > 23 || minute > 59 || second > 59 {
        return None;
    }
    // Days from civil, proleptic Gregorian.
    let shifted = if month <= 2 { year - 1 } else { year };
    let era = shifted.div_euclid(400);
    let year_of_era = shifted - era * 400;
    let month_index = (month + 9) % 12;
    let day_of_year = (153 * month_index + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    let days = era * 146_097 + day_of_era - 719_468;
    Some(days * 86_400 + hour * 3600 + minute * 60 + second)
}

pub(super) fn run(
    world: &Value,
    discovery: &Url,
    ctx: &CollaborationRun<'_>,
    cases: &mut Vec<Case>,
) {
    if !advertised(world) {
        cases.extend(
            ENDING_CASES.map(|id| Case::skipped_optional(id, "world.ending is not advertised")),
        );
        return;
    }
    let pointer = &world["ending"];
    cases.push(result_case(
        ENDING_CASES[0],
        descriptor(ctx, discovery, pointer),
    ));
    cases.push(result_case(ENDING_CASES[1], event_visible(ctx, pointer)));
}

/// The `ending` object is well formed and the same for the writer, the read-only reader, the
/// peer when given, and an unauthenticated request.
fn descriptor(ctx: &CollaborationRun<'_>, discovery: &Url, pointer: &Value) -> Result<(), String> {
    check_shape(pointer)?;
    let readers = [Some(ctx.writer), Some(ctx.reader), ctx.peer];
    let tokens = readers
        .into_iter()
        .map(|party| party.map(|party| party.token))
        .chain(std::iter::once(None));
    for token in tokens {
        let request = ctx.client.get(discovery.clone());
        let request = match token {
            Some(token) => request.bearer_auth(token),
            None => request,
        };
        let response = request
            .send()
            .map_err(|error| format!("discovery request failed: {error}"))?;
        if response.status() != StatusCode::OK {
            return Err(format!("discovery returned HTTP {}", response.status()));
        }
        let described = read_json(response, "application/json")?;
        if described["ending"] != *pointer {
            return Err("a reader received a different ending notice in discovery".to_owned());
        }
    }
    Ok(())
}

/// Version, notice time, planned end, and basis are consistent: a current planned end is after
/// the time it was noticed, and one less than the notice period after it states a basis.
fn check_shape(pointer: &Value) -> Result<(), String> {
    let version = pointer["version"].as_u64().unwrap_or(0);
    let noticed = pointer["noticed_at"]
        .as_str()
        .and_then(utc_seconds)
        .ok_or("descriptor ending has no usable notice time")?;
    if version == 0 {
        return Err("descriptor ending has no usable version".to_owned());
    }
    let basis = &pointer["short_notice_basis"];
    let basis_present = match basis {
        Value::Null => false,
        Value::String(text) if (1..=500).contains(&text.chars().count()) => true,
        _ => return Err("descriptor ending basis is not 1 to 500 characters or null".to_owned()),
    };
    match &pointer["planned_end"] {
        Value::Null => {
            if basis_present {
                return Err("a removed ending still states a basis".to_owned());
            }
        }
        Value::String(text) => {
            let end = utc_seconds(text).ok_or("descriptor planned end is not UTC")?;
            if end <= noticed {
                return Err("planned end is not after the time it was noticed".to_owned());
            }
            if !basis_present && end - noticed < NOTICE_PERIOD_SECONDS {
                return Err(
                    "planned end is less than 30 days after notice and states no basis".to_owned(),
                );
            }
        }
        _ => return Err("descriptor planned end is not a string or null".to_owned()),
    }
    Ok(())
}

/// Each credentialed reader finds `ending.noticed` events without an actor, one per version in
/// increasing order, and the latest matches the descriptor and its notice time.
fn event_visible(ctx: &CollaborationRun<'_>, pointer: &Value) -> Result<(), String> {
    let readers = [Some(ctx.writer), Some(ctx.reader), ctx.peer];
    let mut seen_notices: Option<Vec<Value>> = None;
    for party in readers.into_iter().flatten() {
        let notices: Vec<_> = read_history(ctx, party.token)?
            .into_iter()
            .filter(|event| event["kind"] == "ending.noticed")
            .collect();
        let Some(latest) = notices.last() else {
            return Err(format!(
                "{} cannot see an ending.noticed event",
                party.principal
            ));
        };
        let versions: Vec<_> = notices
            .iter()
            .map(|event| event["body"]["ending"]["version"].as_u64().unwrap_or(0))
            .collect();
        if notices.iter().any(|event| !event["actor"].is_null())
            || versions.first() != Some(&1)
            || versions.windows(2).any(|pair| pair[1] != pair[0] + 1)
        {
            return Err("ending.noticed events have an actor or skip a version".to_owned());
        }
        let record = &latest["body"]["ending"];
        if record["version"] != pointer["version"]
            || record["planned_end"] != pointer["planned_end"]
            || record["short_notice_basis"] != pointer["short_notice_basis"]
            || latest["timestamp"] != pointer["noticed_at"]
        {
            return Err("the latest ending.noticed event does not match the descriptor".to_owned());
        }
        if let Some(earlier) = &seen_notices {
            if earlier != &notices {
                return Err("readers see different ending.noticed events".to_owned());
            }
        } else {
            seen_notices = Some(notices);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
