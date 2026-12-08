//! The zod rules the catalog schemas use, without a regex engine.
//!
//! JS regexes without the `u` flag match UTF-16 code units, and `\d` / `\s`
//! are ASCII digits and JS whitespace; each check below says which pattern it is.

use std::collections::HashSet;

use memoria_core::js::{is_js_whitespace, js_trim, utf16_len};
use memoria_core::time::{Zone, days_in_month};
use serde::de::DeserializeOwned;
use serde_json::Value;

/// A failed rule, named for the field it broke.
pub(crate) type Check = Result<(), String>;

pub(crate) fn ensure(ok: bool, field: &str) -> Check {
    if ok { Ok(()) } else { Err(format!("invalid {field}")) }
}

/// `z.string().min(min).max(max)`.
pub(crate) fn length(value: &str, min: usize, max: usize, field: &str) -> Check {
    ensure((min..=max).contains(&utf16_len(value)), field)
}

/// An optional `z.string().max(max)`.
pub(crate) fn max_length(value: Option<&str>, max: usize, field: &str) -> Check {
    value.map_or(Ok(()), |value| length(value, 0, max, field))
}

/// `z.string().trim().min(1).max(max)`: trims the value, as zod's output does.
pub(crate) fn text(value: &mut String, max: usize, field: &str) -> Check {
    let trimmed = js_trim(value);
    if trimmed.len() != value.len() {
        *value = trimmed.to_owned();
    }
    length(value, 1, max, field)
}

/// [`text`] for each of at most `max_items` values.
pub(crate) fn texts(values: &mut [String], max_items: usize, max: usize, field: &str) -> Check {
    ensure(values.len() <= max_items, field)?;
    values.iter_mut().try_for_each(|value| text(value, max, field))
}

/// `z.number().int().min(min).max(max)` over an integer field.
pub(crate) fn between<T: PartialOrd>(value: T, min: T, max: T, field: &str) -> Check {
    ensure(value >= min && value <= max, field)
}

fn all_bytes(value: &str, allowed: impl Fn(u8) -> bool) -> bool {
    value.bytes().all(allowed)
}

fn slug_byte(byte: u8) -> bool {
    byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-'
}

/// `QUEST_ID_PATTERN`: `^[a-z0-9][a-z0-9-]{0,119}$`.
pub(crate) fn is_quest_id(value: &str) -> bool {
    let first_ok = value.bytes().next().is_some_and(|byte| byte != b'-' && slug_byte(byte));
    first_ok && value.len() <= 120 && all_bytes(value, slug_byte)
}

/// The link index's quest ref: `^[a-z0-9][a-z0-9-]{0,119}(?:\|[^|]{1,60})?$`,
/// a quest id with an optional `|part` of 1–60 code units.
pub(crate) fn is_quest_ref(value: &str) -> bool {
    match value.split_once('|') {
        Some((quest, part)) => is_quest_id(quest) && !part.contains('|') && (1..=60).contains(&utf16_len(part)),
        None => is_quest_id(value),
    }
}

/// `VERSION_PATTERN`: `^\d{1,3}(?:\.\d{1,3}){0,3}$`.
pub(crate) fn is_version(value: &str) -> bool {
    let segments: Vec<&str> = value.split('.').collect();
    segments.len() <= 4
        && segments
            .iter()
            .all(|segment| (1..=3).contains(&segment.len()) && all_bytes(segment, |b| b.is_ascii_digit()))
}

/// `ACHIEVEMENT_FAMILY_PATTERN`: `^[a-z0-9]+:[a-z0-9-]{1,80}$`.
pub(crate) fn is_family(value: &str) -> bool {
    value.split_once(':').is_some_and(|(game, slug)| {
        !game.is_empty()
            && all_bytes(game, |b| b.is_ascii_lowercase() || b.is_ascii_digit())
            && (1..=80).contains(&slug.len())
            && all_bytes(slug, slug_byte)
    })
}

/// `ACHIEVEMENT_ID_PATTERN`: `^[^|\s]{1,120}$`, counted in code units.
pub(crate) fn is_achievement_id(value: &str) -> bool {
    (1..=120).contains(&utf16_len(value)) && !value.chars().any(|c| c == '|' || is_js_whitespace(c))
}

/// `^\d{4}-\d{2}-\d{2}$`, without a calendar check.
pub(crate) fn is_day(value: &str) -> bool {
    let bytes = value.as_bytes();
    bytes.len() == 10
        && bytes.iter().enumerate().all(|(i, byte)| {
            if i == 4 || i == 7 {
                *byte == b'-'
            } else {
                byte.is_ascii_digit()
            }
        })
}

/// Fixed-width ASCII digits at `range`, or None.
fn digits(value: &str, range: std::ops::Range<usize>) -> Option<i64> {
    let part = value.get(range)?;
    (!part.is_empty() && all_bytes(part, |b| b.is_ascii_digit())).then(|| part.parse().ok())?
}

/// A real calendar day `YYYY-MM-DD` at the start of `value`.
fn calendar_day(value: &str) -> bool {
    let (Some(year), Some(month), Some(day)) = (digits(value, 0..4), digits(value, 5..7), digits(value, 8..10)) else {
        return false;
    };
    value.get(4..5) == Some("-")
        && value.get(7..8) == Some("-")
        && (1..=12).contains(&month)
        && (1..=days_in_month(year, month)).contains(&day)
}

/// A feed time, `YYYY-MM-DD HH:mm[:ss]` in server time, that luxon reads as
/// valid: a real calendar day, and 24:00 allowed as the day's end.
pub(crate) fn is_server_time(value: &str) -> bool {
    if !matches!(value.len(), 16 | 19) || value.get(10..11) != Some(" ") || value.get(13..14) != Some(":") {
        return false;
    }
    let second = if value.len() == 19 {
        if value.get(16..17) != Some(":") {
            return false;
        }
        digits(value, 17..19)
    } else {
        Some(0)
    };
    let (Some(hour), Some(minute), Some(second)) = (digits(value, 11..13), digits(value, 14..16), second) else {
        return false;
    };
    let clock = (hour < 24 || (hour == 24 && minute == 0 && second == 0)) && minute < 60 && second < 60;
    calendar_day(value) && clock
}

/// `z.iso.datetime({ offset: true })`: `YYYY-MM-DDTHH:mm:ss[.s+]` then `Z` or `±HH:mm`.
pub(crate) fn is_iso_datetime(value: &str) -> bool {
    let clock = |at: usize, with_seconds: bool| {
        let hour = digits(value, at..at + 2).is_some_and(|h| h < 24);
        let minute = value.get(at + 2..at + 3) == Some(":") && digits(value, at + 3..at + 5).is_some_and(|m| m < 60);
        let second = !with_seconds
            || (value.get(at + 5..at + 6) == Some(":") && digits(value, at + 6..at + 8).is_some_and(|s| s < 60));
        hour && minute && second
    };
    if value.len() < 20 || value.get(10..11) != Some("T") || !calendar_day(value) || !clock(11, true) {
        return false;
    }
    let mut rest = &value[19..];
    if let Some(fraction) = rest.strip_prefix('.') {
        let count = fraction.bytes().take_while(u8::is_ascii_digit).count();
        if count == 0 {
            return false;
        }
        rest = &fraction[count..];
    }
    match rest.as_bytes().first() {
        Some(b'Z') => rest.len() == 1,
        Some(b'+' | b'-') => rest.len() == 6 && clock_offset(&rest[1..]),
        _ => false,
    }
}

fn clock_offset(value: &str) -> bool {
    digits(value, 0..2).is_some_and(|h| h < 24)
        && value.get(2..3) == Some(":")
        && digits(value, 3..5).is_some_and(|m| m < 60)
}

/// A zone luxon's `setZone` accepts: its keywords, `UTC±H[:mm]`, or an IANA name.
pub(crate) fn is_feed_zone(value: &str) -> bool {
    let lowered = value.to_lowercase();
    if matches!(lowered.as_str(), "default" | "local" | "system" | "utc" | "gmt") {
        return true;
    }
    let fixed = lowered
        .strip_prefix("utc")
        .and_then(|rest| rest.strip_prefix(['+', '-']))
        .is_some_and(|offset| {
            let (hours, minutes) = offset.split_once(':').map_or((offset, None), |(h, m)| (h, Some(m)));
            (1..=2).contains(&hours.len())
                && all_bytes(hours, |b| b.is_ascii_digit())
                && minutes.is_none_or(|m| m.len() == 2 && all_bytes(m, |b| b.is_ascii_digit()))
        });
    fixed || Zone::is_valid(value)
}

/// `z.url({ protocol: /^https$/ })`: an `https:` URL the WHATWG parser accepts
/// (approximated: the scheme, then a non-empty host without forbidden code
/// points, and a numeric port).
pub(crate) fn is_https_url(value: &str) -> bool {
    let value: String = value
        .trim_matches(|c: char| c <= ' ')
        .chars()
        .filter(|c| !matches!(c, '\t' | '\n' | '\r'))
        .collect();
    let Some((scheme, rest)) = value.split_once(':') else {
        return false;
    };
    if !scheme.eq_ignore_ascii_case("https") {
        return false;
    }
    let authority = rest
        .trim_start_matches(['/', '\\'])
        .split(['/', '\\', '?', '#'])
        .next()
        .unwrap_or_default();
    let host_port = authority.rsplit_once('@').map_or(authority, |(_, host)| host);
    let (host, port) = match host_port.rsplit_once(':') {
        Some((host, _)) if host.starts_with('[') && !host.ends_with(']') => (host_port, ""),
        Some((host, port)) => (host, port),
        None => (host_port, ""),
    };
    let port_ok =
        all_bytes(port, |b| b.is_ascii_digit()) && port.parse::<u32>().map_or(port.is_empty(), |p| p <= 65_535);
    let host_ok = if let Some(inner) = host.strip_prefix('[').and_then(|h| h.strip_suffix(']')) {
        !inner.is_empty() && all_bytes(inner, |b| b.is_ascii_hexdigit() || b == b':' || b == b'.')
    } else {
        !host.is_empty()
            && !host
                .chars()
                .any(|c| c <= ' ' || c == '\u{7F}' || "#%/:<>?@[\\]^|".contains(c))
    };
    host_ok && port_ok
}

/// One entry of a lenient catalog: typed, then validated.
pub(crate) fn entry<T: DeserializeOwned>(item: &Value, validate: impl FnOnce(&mut T) -> Check) -> Result<T, String> {
    let mut entry = T::deserialize(item).map_err(|error| error.to_string())?;
    validate(&mut entry)?;
    Ok(entry)
}

/// The app loaders' loop: each entry validated alone; a bad one, or one whose
/// identity was already taken, is skipped and counted. Entries without an
/// identity (`None`) are never deduplicated.
pub(crate) fn lenient<T: DeserializeOwned>(
    items: Option<&Value>,
    mut validate: impl FnMut(&mut T) -> Check,
    identity: impl Fn(&T) -> Option<String>,
) -> (Vec<T>, usize) {
    let (mut kept, mut skipped, mut seen) = (Vec::new(), 0, HashSet::new());
    for item in items.and_then(Value::as_array).into_iter().flatten() {
        match entry(item, &mut validate) {
            Ok(entry) if identity(&entry).is_none_or(|id| seen.insert(id)) => kept.push(entry),
            _ => skipped += 1,
        }
    }
    (kept, skipped)
}

/// Every entry valid, or the first failure with its index.
pub(crate) fn each<T>(items: &mut [T], field: &str, mut validate: impl FnMut(&mut T) -> Check) -> Check {
    items
        .iter_mut()
        .enumerate()
        .try_for_each(|(index, item)| validate(item).map_err(|error| format!("{field}[{index}]: {error}")))
}
