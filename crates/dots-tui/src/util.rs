//! Small helpers: reading JSON fields, times and plurals.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::Value;

/// A string field (`""` when missing or not a string).
pub fn s<'a>(v: &'a Value, key: &str) -> &'a str {
    v.get(key).and_then(Value::as_str).unwrap_or("")
}

/// An optional string field (missing, null and `""` are `None`).
pub fn opt<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    v.get(key).and_then(Value::as_str).filter(|s| !s.is_empty())
}

/// An array field (empty when missing).
pub fn arr<'a>(v: &'a Value, key: &str) -> &'a [Value] {
    v.get(key)
        .and_then(Value::as_array)
        .map_or(&[], Vec::as_slice)
}

pub fn num(v: &Value, key: &str) -> u64 {
    v.get(key).and_then(Value::as_u64).unwrap_or(0)
}

/// A JSON scalar as text (`true`, `15`, `"x"` -> `x`).
pub fn scalar(v: &Value) -> String {
    match v {
        Value::Null => String::new(),
        Value::String(s) => s.clone(),
        Value::Array(a) => a.iter().map(scalar).collect::<Vec<_>>().join(", "),
        other => other.to_string(),
    }
}

pub fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// Parse an RFC 3339 UTC time (`2026-11-29T17:32:58Z`, fractions and offsets accepted).
pub fn parse_time(text: &str) -> Option<SystemTime> {
    let b = text.as_bytes();
    if b.len() < 19 || b[4] != b'-' || b[7] != b'-' || (b[10] != b'T' && b[10] != b' ') {
        return None;
    }
    let n = |r: std::ops::Range<usize>| text.get(r)?.parse::<i64>().ok();
    let (y, mo, d) = (n(0..4)?, n(5..7)?, n(8..10)?);
    let (h, mi, sec) = (n(11..13)?, n(14..16)?, n(17..19)?);
    let mut rest = &text[19..];
    if let Some(r) = rest.strip_prefix('.') {
        rest = r.trim_start_matches(|c: char| c.is_ascii_digit());
    }
    let offset = match rest {
        "" | "Z" | "z" => 0,
        r if r.len() == 6 && (r.starts_with('+') || r.starts_with('-')) => {
            let sign = if r.starts_with('-') { -1 } else { 1 };
            let oh: i64 = r.get(1..3)?.parse().ok()?;
            let om: i64 = r.get(4..6)?.parse().ok()?;
            sign * (oh * 3600 + om * 60)
        }
        _ => return None,
    };
    let days = days_from_civil(y, mo, d);
    let secs = days * 86_400 + h * 3600 + mi * 60 + sec - offset;
    u64::try_from(secs)
        .ok()
        .map(|s| UNIX_EPOCH + Duration::from_secs(s))
}

/// Days since 1970-01-01 (Howard Hinnant's algorithm).
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// `2026-11-29 17:32` (UTC).
pub fn format_time(t: SystemTime) -> String {
    let secs = t.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs()) as i64;
    let (y, m, d) = civil_from_days(secs.div_euclid(86_400));
    let rem = secs.rem_euclid(86_400);
    format!(
        "{y:04}-{m:02}-{d:02} {:02}:{:02}",
        rem / 3600,
        rem % 3600 / 60
    )
}

/// `Nov 29 14:02` in local time (`offset` seconds east of UTC), with the year when it is not
/// the year of `now`.
pub fn format_local(t: SystemTime, offset: i64, now: SystemTime) -> String {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let local =
        |t: SystemTime| t.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs()) as i64 + offset;
    let secs = local(t);
    let (y, m, d) = civil_from_days(secs.div_euclid(86_400));
    let (ny, _, _) = civil_from_days(local(now).div_euclid(86_400));
    let rem = secs.rem_euclid(86_400);
    let month = MONTHS[(m as usize).clamp(1, 12) - 1];
    let year = if y == ny {
        String::new()
    } else {
        format!(" {y}")
    };
    format!(
        "{month} {d:>2}{year} {:02}:{:02}",
        rem / 3600,
        rem % 3600 / 60
    )
}

/// `just now`, `5m ago`, `3h ago`, `yesterday`, `4d ago`, then the date (UX §3.3).
pub fn ago(t: SystemTime, now: SystemTime) -> String {
    let secs = now.duration_since(t).map_or(0, |d| d.as_secs());
    match secs {
        0..=59 => "just now".into(),
        60..=3599 => format!("{}m ago", secs / 60),
        3600..=86_399 => format!("{}h ago", secs / 3600),
        86_400..=172_799 => "yesterday".into(),
        172_800..=604_799 => format!("{}d ago", secs / 86_400),
        _ => format_time(t)[..10].to_string(),
    }
}

/// A version as a list shows it: a full commit hash (git sources) shortened to 8 characters,
/// like the run revisions; anything else as is.
pub fn short_version(v: &str) -> &str {
    if v.len() >= 20 && v.bytes().all(|b| b.is_ascii_hexdigit()) {
        &v[..8]
    } else {
        v
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn commit_hashes_are_shortened() {
        use super::short_version;
        assert_eq!(
            short_version("8d0522ed5da45b53aa0e3c5c2f6bd0d4d0e8d0f1"),
            "8d0522ed"
        );
        assert_eq!(short_version("10.2.0"), "10.2.0");
        assert_eq!(short_version("4f67db6"), "4f67db6");
        assert_eq!(short_version("0.1.0.11+b631cca"), "0.1.0.11+b631cca");
    }

    use super::*;

    #[test]
    fn times_round_trip() {
        let t = parse_time("2026-11-29T17:32:58Z").unwrap();
        assert_eq!(format_time(t), "2026-11-29 17:32");
        assert_eq!(parse_time("2026-11-29T19:32:58.123+02:00"), Some(t));
        assert_eq!(parse_time("soon"), None);
    }

    #[test]
    fn local_times() {
        let t = parse_time("2026-11-29T12:02:00Z").unwrap();
        let now = parse_time("2026-11-30T09:00:00Z").unwrap();
        assert_eq!(format_local(t, 7200, now), "Nov 29 14:02");
        assert_eq!(format_local(t, -13 * 3600, now), "Nov 28 23:02");
        let later = parse_time("2027-01-02T00:00:00Z").unwrap();
        assert_eq!(format_local(t, 0, later), "Nov 29 2026 12:02");
    }

    #[test]
    fn relative_times() {
        let now = parse_time("2026-11-29T12:00:00Z").unwrap();
        let at = |s: &str| ago(parse_time(s).unwrap(), now);
        assert_eq!(at("2026-11-29T11:59:30Z"), "just now");
        assert_eq!(at("2026-11-29T11:50:00Z"), "10m ago");
        assert_eq!(at("2026-11-29T09:00:00Z"), "3h ago");
        assert_eq!(at("2026-11-28T09:00:00Z"), "yesterday");
        assert_eq!(at("2026-11-25T12:00:00Z"), "4d ago");
        assert_eq!(at("2026-10-02T12:00:00Z"), "2026-10-02");
    }
}
