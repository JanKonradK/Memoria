//! Quiet hours, no-alarm windows and the player's day (`quiet.ts`, `play-day.ts`).

use crate::time::{Zone, ZonedTime};
use crate::types::{AlarmFreeWindow, Settings};

/// One stretch of quiet hours, epoch ms.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct QuietWindow {
    pub start: f64,
    pub end: f64,
}

/// True when the player has set quiet hours. Off by default.
pub fn has_quiet_hours(settings: &Settings) -> bool {
    matches!((settings.quiet_start, settings.quiet_end), (Some(start), Some(end)) if start != end)
}

fn local(settings: &Settings, at: f64) -> Option<ZonedTime> {
    let tz = if settings.local_tz.is_empty() {
        "UTC"
    } else {
        &settings.local_tz
    };
    ZonedTime::from_millis(at, &Zone::get(tz)?)
}

/// `startOf('day').set({ hour, minute })` for a minutes-from-midnight value.
fn opening_on(day: &ZonedTime, minutes: i64) -> Option<ZonedTime> {
    day.start_of_day()?
        .set_time(minutes.div_euclid(60), minutes.rem_euclid(60), 0, 0)
}

fn window_from(start: i64, end: i64, opening: &ZonedTime) -> Option<QuietWindow> {
    let length = (end - start + 1440).rem_euclid(1440);
    let close = opening.plus_millis(length as f64 * 60_000.0)?;
    Some(QuietWindow {
        start: opening.to_millis(),
        end: close.to_millis(),
    })
}

/// The quiet window containing `at`, or None outside quiet hours.
pub fn quiet_window_at(settings: &Settings, at: f64) -> Option<QuietWindow> {
    let (Some(start), Some(end)) = (settings.quiet_start, settings.quiet_end) else {
        return None;
    };
    if start == end {
        return None;
    }
    let time = local(settings, at)?;
    let minute = time.hour() * 60 + time.minute();
    let inside = if start < end {
        minute >= start && minute < end
    } else {
        minute >= start || minute < end
    };
    if !inside {
        return None;
    }
    let mut opening = opening_on(&time, start)?;
    if opening.to_millis() > at {
        opening = opening.plus_days(-1.0)?;
    }
    window_from(start, end, &opening)
}

/// The next quiet window that has not started at `now`, or None without quiet hours.
pub fn next_quiet_window(settings: &Settings, now: f64) -> Option<QuietWindow> {
    let (Some(start), Some(end)) = (settings.quiet_start, settings.quiet_end) else {
        return None;
    };
    if start == end {
        return None;
    }
    let time = local(settings, now)?;
    let mut opening = opening_on(&time, start)?;
    if opening.to_millis() <= now {
        opening = opening.plus_days(1.0)?;
    }
    window_from(start, end, &opening)
}

/// When something due at `at` must really be done by: the start of the quiet
/// hours it falls in, unless they have already begun.
pub fn act_by(settings: &Settings, at: f64, now: f64) -> f64 {
    match quiet_window_at(settings, at) {
        Some(window) if window.start > now => window.start,
        _ => at,
    }
}

/// The no-alarm window `at` falls in. A window belongs to the day it starts on,
/// so a Friday 23:00–07:00 window still covers early Saturday.
pub fn alarm_free_window_at(settings: &Settings, at: f64) -> Option<&AlarmFreeWindow> {
    let windows = settings
        .alarm_free_windows
        .as_deref()
        .filter(|windows| !windows.is_empty())?;
    let time = local(settings, at)?;
    let minute = time.hour() * 60 + time.minute();
    let today = time.weekday();
    let yesterday = if today == 1 { 7 } else { today - 1 };
    windows.iter().find(|window| {
        if window.start < window.end {
            window.days.contains(&today) && minute >= window.start && minute < window.end
        } else {
            (window.days.contains(&today) && minute >= window.start)
                || (window.days.contains(&yesterday) && minute < window.end)
        }
    })
}

/// Without quiet hours, an end before 09:00 belongs to the night before.
pub const MORNING_MINUTES: i64 = 9 * 60;
/// Past noon an end is that day's.
const LATEST_MORNING: i64 = 12 * 60;

/// When the player's day begins, in minutes: the end of their quiet hours, else 09:00.
pub fn morning_of(settings: &Settings) -> i64 {
    match settings.quiet_end {
        Some(end) if has_quiet_hours(settings) && end > 0 && end <= LATEST_MORNING => end,
        _ => MORNING_MINUTES,
    }
}

/// Minutes into its home-time day that `at` falls, and that day's midnight.
fn clock_of(at: f64, tz: &str) -> (i64, f64) {
    let reading = Zone::get(tz)
        .and_then(|zone| ZonedTime::from_millis(at, &zone))
        .and_then(|time| Some((time.hour() * 60 + time.minute(), time.start_of_day()?.to_millis())));
    reading.unwrap_or((LATEST_MORNING, at))
}

/// True when `end` falls after midnight and before the morning: its last day is the day before.
pub fn ends_overnight(end: f64, tz: &str, morning: i64) -> bool {
    let (minute, midnight) = clock_of(end, tz);
    end > midnight && minute < morning
}

/// When the last day an event can be played ends: the midnight before an overnight end.
pub fn play_end(end: f64, tz: &str, morning: i64) -> f64 {
    if ends_overnight(end, tz, morning) {
        clock_of(end, tz).1
    } else {
        end
    }
}

/// The end to draw and sort by day: the play end until that midnight has passed.
pub fn shown_end(end: f64, now: f64, tz: &str, morning: i64) -> f64 {
    let last = play_end(end, tz, morning);
    if now >= last { end } else { last }
}

/// Midnight of the player's last day for an event ending at `end`, never before today.
pub fn last_play_day(end: f64, now: f64, tz: &str, morning: i64) -> Option<ZonedTime> {
    let zone = Zone::get(tz)?;
    let day = ZonedTime::from_millis(shown_end(end, now, tz, morning) - 1.0, &zone)?.start_of_day()?;
    let today = ZonedTime::from_millis(now, &zone)?.start_of_day()?;
    Some(if day.to_millis() < today.to_millis() {
        today
    } else {
        day
    })
}
