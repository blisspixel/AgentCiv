//! Unix seconds and RFC 3339 times in UTC, without a date library.

use std::time::{SystemTime, UNIX_EPOCH};

/// The latest time this client writes or reads: 9999-12-31T23:59:59Z.
pub const MAX_UNIX: i64 = 253_402_300_799;

/// The current time in Unix seconds. A clock before 1970 reads as 0.
pub fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| {
            i64::try_from(elapsed.as_secs()).unwrap_or(MAX_UNIX)
        })
}

fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let yoe = year.rem_euclid(400);
    let mp = if month > 2 { month - 3 } else { month + 9 };
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// `YYYY-MM-DDTHH:MM:SSZ`, or `None` outside 1970 to 9999.
pub fn rfc3339(unix: i64) -> Option<String> {
    if !(0..=MAX_UNIX).contains(&unix) {
        return None;
    }
    let (days, seconds) = (unix.div_euclid(86_400), unix.rem_euclid(86_400));
    let (year, month, day) = civil_from_days(days);
    Some(format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        seconds / 3600,
        seconds % 3600 / 60,
        seconds % 60
    ))
}

/// Read back exactly the form [`rfc3339`] writes.
pub fn parse_rfc3339(value: &str) -> Option<i64> {
    let bytes = value.as_bytes();
    if bytes.len() != 20
        || bytes[4] != b'-'
        || bytes[7] != b'-'
        || bytes[10] != b'T'
        || bytes[13] != b':'
        || bytes[16] != b':'
        || bytes[19] != b'Z'
    {
        return None;
    }
    let number = |range: std::ops::Range<usize>| -> Option<i64> {
        let digits = value.get(range)?;
        digits
            .bytes()
            .all(|b| b.is_ascii_digit())
            .then(|| digits.parse().ok())
            .flatten()
    };
    let (year, month, day) = (number(0..4)?, number(5..7)?, number(8..10)?);
    let (hour, minute, second) = (number(11..13)?, number(14..16)?, number(17..19)?);
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) || hour > 23 || minute > 59 {
        return None;
    }
    if second > 59 {
        return None;
    }
    let unix = days_from_civil(year, month, day) * 86_400 + hour * 3600 + minute * 60 + second;
    // A day that does not exist in its month (31 April) does not survive the round trip.
    (rfc3339(unix).as_deref() == Some(value)).then_some(unix)
}

/// A short countdown such as `23h 59m`, `4m 10s` or `expired`.
pub fn countdown(seconds: i64) -> String {
    match seconds {
        ..=0 => "expired".to_owned(),
        1..=3599 => format!("{}m {}s", seconds / 60, seconds % 60),
        _ => format!("{}h {}m", seconds / 3600, seconds % 3600 / 60),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_round_trip_and_bad_forms_are_refused() {
        assert_eq!(rfc3339(0).as_deref(), Some("1970-01-01T00:00:00Z"));
        assert_eq!(
            rfc3339(951_782_400).as_deref(),
            Some("2000-02-29T00:00:00Z")
        );
        assert_eq!(
            rfc3339(1_797_638_400).as_deref(),
            Some("2026-12-19T00:00:00Z")
        );
        assert_eq!(rfc3339(MAX_UNIX).as_deref(), Some("9999-12-31T23:59:59Z"));
        assert_eq!(rfc3339(-1), None);
        assert_eq!(rfc3339(MAX_UNIX + 1), None);
        for unix in [
            0,
            59,
            86_399,
            951_782_400,
            1_797_638_400,
            4_102_444_800,
            MAX_UNIX,
        ] {
            assert_eq!(parse_rfc3339(&rfc3339(unix).unwrap()), Some(unix));
        }
        for bad in [
            "",
            "2026-12-19 00:00:00Z",
            "2026-12-19T00:00:00+00:00",
            "2026-13-01T00:00:00Z",
            "2026-04-31T00:00:00Z",
            "2026-12-19T24:00:00Z",
            "2026-12-19T23:60:00Z",
            "2026-12-19T23:59:60Z",
            "2026-1a-19T00:00:00Z",
            "+026-12-19T00:00:00Z",
        ] {
            assert_eq!(parse_rfc3339(bad), None, "{bad}");
        }
        assert!(now() > 1_700_000_000);
    }

    #[test]
    fn countdowns_are_short() {
        assert_eq!(countdown(-5), "expired");
        assert_eq!(countdown(0), "expired");
        assert_eq!(countdown(250), "4m 10s");
        assert_eq!(countdown(86_399), "23h 59m");
    }
}
