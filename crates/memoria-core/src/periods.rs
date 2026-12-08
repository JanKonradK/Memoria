//! Game-day periods and reset moments (`shared/src/periods.ts`).
//!
//! A game's day runs from its reset hour, in its server's zone. Every step is
//! taken on the wall clock ([`ZonedTime`]), so a 04:00 reset stays at 04:00
//! local through DST and a fall-back week lasts 169 real hours.
//!
//! Where luxon would be invalid (an unknown zone, an instant out of range) the
//! keys read `…null` and the moments are NaN, exactly as in JS. One deliberate
//! difference: JS throws when a weekday outside 1–7 finds no weekly reset;
//! [`next_weekly_reset`] returns an error, and [`task_next_reset`] NaN, so one
//! unnormalized game cannot take down a whole screen. Normalized documents
//! clamp the weekday, so the case never arises there.

use crate::time::{Zone, ZonedTime};
use crate::types::{Cadence, Game, Task};

/// The reset rules of one game (`Pick<Game, 'tz' | 'dailyResetHour' | …>`).
#[derive(Debug, Clone, PartialEq)]
pub struct ResetRules {
    pub tz: String,
    pub daily_reset_hour: i64,
    pub weekly_reset_day: i64,
    pub monthly_reset_day: i64,
}

impl From<&Game> for ResetRules {
    fn from(game: &Game) -> Self {
        ResetRules {
            tz: game.tz.clone(),
            daily_reset_hour: game.daily_reset_hour,
            weekly_reset_day: game.weekly_reset_day,
            monthly_reset_day: game.monthly_reset_day,
        }
    }
}

/// The custom cadence of a task (`Pick<Task, 'anchorAt' | 'intervalDays'>`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CustomCadence {
    pub anchor_at: f64,
    pub interval_days: f64,
}

impl From<&Task> for CustomCadence {
    fn from(task: &Task) -> Self {
        CustomCadence {
            anchor_at: task.anchor_at,
            interval_days: task.interval_days,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PeriodError {
    #[error("nextWeeklyReset: no reset found within 8 days")]
    NoWeeklyReset,
}

/// Server-local time for an instant.
fn zoned(game: &ResetRules, at: f64) -> Option<ZonedTime> {
    ZonedTime::from_millis(at, &Zone::get(&game.tz)?)
}

/// The current game day's calendar date: before the reset hour it is still yesterday.
fn shifted_now(game: &ResetRules, now: f64) -> Option<ZonedTime> {
    let dt = zoned(game, now)?;
    if dt.hour() < game.daily_reset_hour {
        dt.plus_days(-1.0)
    } else {
        Some(dt)
    }
}

/// Resolve from midnight so the first repeated DST hour is the reset on every call.
fn at_hour(day: &ZonedTime, hour: i64) -> Option<ZonedTime> {
    day.start_of_day()?.set_time(hour, 0, 0, 0)
}

/// Persisted state can bypass validation; 1–28 gives every month the same reset date.
fn monthly_reset_day(game: &ResetRules) -> i64 {
    game.monthly_reset_day.clamp(1, 28)
}

fn millis(time: Option<ZonedTime>) -> f64 {
    time.map_or(f64::NAN, |t| t.to_millis())
}

fn key(prefix: char, text: Option<String>) -> String {
    format!("{prefix}{}", text.as_deref().unwrap_or("null"))
}

pub fn daily_period_key(game: &ResetRules, now: f64) -> String {
    key('D', shifted_now(game, now).map(|s| s.iso_date()))
}

pub fn weekly_period_key(game: &ResetRules, now: f64) -> String {
    let start = shifted_now(game, now).and_then(|s| {
        let days_since_reset = (s.weekday() - game.weekly_reset_day + 7) % 7;
        s.plus_days(-(days_since_reset as f64))
    });
    key('W', start.map(|s| s.iso_date()))
}

pub fn monthly_period_key(game: &ResetRules, now: f64) -> String {
    let month = shifted_now(game, now).and_then(|s| {
        if s.day() >= monthly_reset_day(game) {
            Some(s)
        } else {
            s.plus_months(-1)
        }
    });
    key('M', month.map(|m| m.year_month()))
}

/// The reset moment on the monthly day, `months` from the month of `dt`.
fn monthly_reset_at(game: &ResetRules, dt: &ZonedTime, months: i64) -> Option<ZonedTime> {
    let day = dt
        .start_of_month()?
        .plus_months(months)?
        .set_day(monthly_reset_day(game))?;
    at_hour(&day, game.daily_reset_hour)
}

pub fn next_daily_reset(game: &ResetRules, now: f64) -> f64 {
    millis(zoned(game, now).and_then(|dt| {
        let reset = at_hour(&dt, game.daily_reset_hour)?;
        if reset.to_millis() <= now {
            at_hour(&dt.plus_days(1.0)?, game.daily_reset_hour)
        } else {
            Some(reset)
        }
    }))
}

/// Walk days from midnight so a repeated DST hour gives the same reset from either side.
fn weekly_reset_at(game: &ResetRules, now: f64, direction: i8) -> Option<f64> {
    let mut day = zoned(game, now)?.start_of_day()?;
    for _ in 0..=7 {
        let candidate = at_hour(&day, game.daily_reset_hour)?.to_millis();
        let on_side = if direction == 1 {
            candidate > now
        } else {
            candidate <= now
        };
        if day.weekday() == game.weekly_reset_day && on_side {
            return Some(candidate);
        }
        day = day.plus_days(f64::from(direction))?.start_of_day()?;
    }
    None
}

pub fn next_weekly_reset(game: &ResetRules, now: f64) -> Result<f64, PeriodError> {
    weekly_reset_at(game, now, 1).ok_or(PeriodError::NoWeeklyReset)
}

/// When the current weekly period began: the latest weekly reset at or before `now`.
pub fn last_weekly_reset(game: &ResetRules, now: f64) -> f64 {
    weekly_reset_at(game, now, -1).unwrap_or(now)
}

pub fn current_monthly_period_start(game: &ResetRules, now: f64) -> f64 {
    millis(zoned(game, now).and_then(|dt| {
        let this_month = monthly_reset_at(game, &dt, 0)?;
        if this_month.to_millis() > now {
            monthly_reset_at(game, &dt, -1)
        } else {
            Some(this_month)
        }
    }))
}

pub fn next_monthly_reset(game: &ResetRules, now: f64) -> f64 {
    millis(zoned(game, now).and_then(|dt| {
        let this_month = monthly_reset_at(game, &dt, 0)?;
        if this_month.to_millis() <= now {
            monthly_reset_at(game, &dt, 1)
        } else {
            Some(this_month)
        }
    }))
}

/// The game day a custom cadence counts its intervals from.
fn custom_anchor_day(game: &ResetRules, task: CustomCadence) -> Option<ZonedTime> {
    shifted_now(game, task.anchor_at)?.start_of_day()
}

fn custom_period_index(game: &ResetRules, task: CustomCadence, now: f64) -> f64 {
    let days = shifted_now(game, now)
        .and_then(|s| s.start_of_day())
        .zip(custom_anchor_day(game, task))
        .and_then(|(today, anchor)| today.diff_days(&anchor))
        .map_or(f64::NAN, f64::floor);
    (days / task.interval_days.max(1.0)).floor()
}

pub fn custom_period_key(game: &ResetRules, task: CustomCadence, now: f64) -> String {
    let index = custom_period_index(game, task, now);
    format!("C{}", crate::js::js_number_string(index))
}

pub fn next_custom_reset(game: &ResetRules, task: CustomCadence, now: f64) -> f64 {
    let periods = custom_period_index(game, task, now) + 1.0;
    // A wall-clock set keeps the reset hour when the interval crosses DST.
    millis(
        custom_anchor_day(game, task)
            .and_then(|anchor| anchor.plus_days(periods * task.interval_days.max(1.0)))
            .and_then(|day| at_hour(&day, game.daily_reset_hour)),
    )
}

/// The period key of a task, by its cadence.
pub fn task_period_key(game: &ResetRules, task: &Task, now: f64) -> String {
    match task.cadence {
        Cadence::Daily => daily_period_key(game, now),
        Cadence::Weekly => weekly_period_key(game, now),
        Cadence::Monthly => monthly_period_key(game, now),
        Cadence::Custom => custom_period_key(game, task.into(), now),
    }
}

/// When a task's current period ends. NaN where JS would throw or be invalid.
pub fn task_next_reset(game: &ResetRules, task: &Task, now: f64) -> f64 {
    match task.cadence {
        Cadence::Daily => next_daily_reset(game, now),
        Cadence::Weekly => next_weekly_reset(game, now).unwrap_or(f64::NAN),
        Cadence::Monthly => next_monthly_reset(game, now),
        Cadence::Custom => next_custom_reset(game, task.into(), now),
    }
}
