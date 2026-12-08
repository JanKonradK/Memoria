//! Zoned wall-clock arithmetic with luxon's exact semantics, and duration text.
//!
//! `shared/src` does every calendar step with luxon 3. Its DST handling is not
//! jiff's: luxon resolves a wall time by guessing the offset the instant had
//! *before* the step and correcting at most twice (`fixOffset`). Usually that
//! agrees with jiff's "compatible" disambiguation, but not always — stepping a
//! day back onto the repeated hour of a fall-back night keeps the later offset
//! in luxon. [`ZonedTime`] reproduces luxon's algorithm over jiff's time zone
//! database, so reset times and day keys match the JS app to the millisecond.
//!
//! Instants are epoch milliseconds as `f64`, the JS number they come from.

use jiff::Timestamp;
use jiff::tz::TimeZone;

pub use crate::js::js_round;

pub const MINUTE_MS: f64 = 60_000.0;
pub const HOUR_MS: f64 = 3_600_000.0;
pub const DAY_MS: f64 = 86_400_000.0;
const DAY: i64 = 86_400_000;

/// An IANA time zone from the bundled database.
#[derive(Clone, Debug)]
pub struct Zone(TimeZone);

impl Zone {
    /// The zone named `name` (case-insensitive, as `Intl` reads it), if it exists.
    pub fn get(name: &str) -> Option<Zone> {
        TimeZone::get(name).ok().map(Zone)
    }

    pub fn utc() -> Zone {
        Zone(TimeZone::UTC)
    }

    /// luxon's `IANAZone.isValidZone`.
    pub fn is_valid(name: &str) -> bool {
        Zone::get(name).is_some()
    }

    /// The zone's UTC offset at `ts`, in ms (luxon `zone.offset(ts)`, which reads `new Date(ts)`).
    fn offset_ms(&self, ts: f64) -> Option<i64> {
        let ms = ts.trunc();
        if !ms.is_finite() {
            return None;
        }
        let at = Timestamp::from_millisecond(ms as i64).ok()?;
        Some(i64::from(self.0.to_offset(at).seconds()) * 1000)
    }
}

/// A wall-clock reading: luxon's `DateTime#c`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Civil {
    pub year: i64,
    pub month: i64,
    pub day: i64,
    pub hour: i64,
    pub minute: i64,
    pub second: i64,
    pub millisecond: i64,
}

/// A luxon `DateTime` in one zone: the instant, and the offset luxon resolved for it.
#[derive(Clone, Debug)]
pub struct ZonedTime {
    ts: f64,
    offset: i64,
    zone: Zone,
}

impl PartialEq for ZonedTime {
    /// luxon compares DateTimes by `valueOf()`.
    fn eq(&self, other: &Self) -> bool {
        self.ts == other.ts
    }
}

impl ZonedTime {
    /// `DateTime.fromMillis(ms, { zone })`. None where luxon is invalid (or out of jiff's range).
    pub fn from_millis(ms: f64, zone: &Zone) -> Option<ZonedTime> {
        let offset = zone.offset_ms(ms)?;
        Some(ZonedTime {
            ts: ms,
            offset,
            zone: zone.clone(),
        })
    }

    /// `toMillis()`.
    pub fn to_millis(&self) -> f64 {
        self.ts
    }

    pub fn zone(&self) -> &Zone {
        &self.zone
    }

    /// The wall clock (`tsToObj`).
    pub fn civil(&self) -> Civil {
        civil_from_local((self.ts + self.offset as f64).trunc() as i64)
    }

    pub fn hour(&self) -> i64 {
        self.civil().hour
    }

    pub fn minute(&self) -> i64 {
        self.civil().minute
    }

    pub fn day(&self) -> i64 {
        self.civil().day
    }

    /// ISO weekday, 1 = Monday … 7 = Sunday.
    pub fn weekday(&self) -> i64 {
        let local = (self.ts + self.offset as f64).trunc() as i64;
        (local.div_euclid(DAY) + 3).rem_euclid(7) + 1
    }

    /// `toISODate()`: `2026-07-01`.
    pub fn iso_date(&self) -> String {
        let c = self.civil();
        format!("{}-{:02}-{:02}", pad_year(c.year), c.month, c.day)
    }

    /// `toFormat('yyyy-LL')`.
    pub fn year_month(&self) -> String {
        let c = self.civil();
        format!("{}-{:02}", pad_year(c.year), c.month)
    }

    /// `toFormat('HH:mm')`.
    pub fn hh_mm(&self) -> String {
        let c = self.civil();
        format!("{:02}:{:02}", c.hour, c.minute)
    }

    /// `objToTS(c, this.o, zone)`: a wall time resolved from this instant's offset.
    fn resolve(&self, c: Civil) -> Option<ZonedTime> {
        let (ts, offset) = fix_offset(local_ts(c), self.offset, &self.zone)?;
        Some(ZonedTime {
            ts,
            offset,
            zone: self.zone.clone(),
        })
    }

    /// `set({ hour, minute, second, millisecond })`.
    pub fn set_time(&self, hour: i64, minute: i64, second: i64, millisecond: i64) -> Option<ZonedTime> {
        self.resolve(Civil {
            hour,
            minute,
            second,
            millisecond,
            ..self.civil()
        })
    }

    /// `set({ day })`: an out-of-month day rolls over, as `Date.UTC` does.
    pub fn set_day(&self, day: i64) -> Option<ZonedTime> {
        self.resolve(Civil { day, ..self.civil() })
    }

    /// `startOf('day')`.
    pub fn start_of_day(&self) -> Option<ZonedTime> {
        self.set_time(0, 0, 0, 0)
    }

    /// `startOf('month')`.
    pub fn start_of_month(&self) -> Option<ZonedTime> {
        self.resolve(Civil {
            day: 1,
            hour: 0,
            minute: 0,
            second: 0,
            millisecond: 0,
            ..self.civil()
        })
    }

    /// `plus({ days })`: calendar days keep the wall time; a fraction of a day is 24 real hours.
    pub fn plus_days(&self, days: f64) -> Option<ZonedTime> {
        let whole = days.trunc();
        let c = self.civil();
        let day = c.day.min(days_in_month(c.year, c.month)) + whole as i64;
        let moved = self.resolve(Civil { day, ..c })?;
        moved.plus_millis((days - whole) * DAY_MS)
    }

    /// `plus({ months })`: the day clamps to the target month's length.
    pub fn plus_months(&self, months: i64) -> Option<ZonedTime> {
        let c = self.civil();
        let month = c.month + months;
        self.resolve(Civil {
            month,
            day: c.day.min(days_in_month(c.year, month)),
            ..c
        })
    }

    /// `plus({ minutes })` and other time units: real milliseconds, offset re-read.
    pub fn plus_millis(&self, ms: f64) -> Option<ZonedTime> {
        if ms == 0.0 {
            return Some(self.clone());
        }
        ZonedTime::from_millis(self.ts + ms, &self.zone)
    }

    /// `this.diff(other, 'days').days`, including luxon's fractional remainder.
    pub fn diff_days(&self, other: &ZonedTime) -> Option<f64> {
        let other_is_later = other.ts > self.ts;
        let (earlier, later) = if other_is_later { (self, other) } else { (other, self) };
        // dayDiff: both wall clocks read as UTC, floored to the day.
        let day_start = |t: &ZonedTime| ((t.ts + t.offset as f64).trunc() as i64).div_euclid(DAY);
        let mut days = day_start(later) - day_start(earlier);
        let mut high_water = earlier.plus_days(days as f64)?;
        let cursor;
        let mut same_object = false;
        if high_water.ts > later.ts {
            days -= 1;
            let mut back = earlier.plus_days(days as f64)?;
            if back.ts > later.ts {
                high_water = back;
                days -= 1;
                back = earlier.plus_days(days as f64)?;
            }
            cursor = back;
        } else {
            cursor = high_water.clone();
            same_object = true;
        }
        let remaining = later.ts - cursor.ts;
        if high_water.ts < later.ts {
            high_water = cursor.plus_days(1.0)?;
            same_object = false;
        }
        let mut result = days as f64;
        if !same_object {
            result += remaining / (high_water.ts - cursor.ts);
        }
        Some(if other_is_later { -result } else { result })
    }
}

/// luxon `fixOffset`: guess with the old offset, correct once, and in a gap keep the wall time.
fn fix_offset(local: f64, guess: i64, zone: &Zone) -> Option<(f64, i64)> {
    let mut utc = local - guess as f64;
    let o2 = zone.offset_ms(utc)?;
    if guess == o2 {
        return Some((utc, guess));
    }
    utc -= (o2 - guess) as f64;
    let o3 = zone.offset_ms(utc)?;
    if o2 == o3 {
        return Some((utc, o2));
    }
    Some((local - o2.min(o3) as f64, o2.max(o3)))
}

/// `objToLocalTS`: `Date.UTC` of a wall clock, overflowing months and days rolling over.
fn local_ts(c: Civil) -> f64 {
    let month0 = c.month - 1;
    let year = c.year + month0.div_euclid(12);
    let month = month0.rem_euclid(12) + 1;
    let days = days_from_civil(year, month, 1) + c.day - 1;
    (days * DAY + c.hour * 3_600_000 + c.minute * 60_000 + c.second * 1000 + c.millisecond) as f64
}

fn civil_from_local(local: i64) -> Civil {
    let days = local.div_euclid(DAY);
    let time = local.rem_euclid(DAY);
    let (year, month, day) = civil_from_days(days);
    Civil {
        year,
        month,
        day,
        hour: time / 3_600_000,
        minute: time / 60_000 % 60,
        second: time / 1000 % 60,
        millisecond: time % 1000,
    }
}

/// luxon `daysInMonth`, which accepts a month outside 1–12.
pub fn days_in_month(year: i64, month: i64) -> i64 {
    let mod_month = (month - 1).rem_euclid(12) + 1;
    let mod_year = year + (month - mod_month) / 12;
    match mod_month {
        2 if is_leap_year(mod_year) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

fn is_leap_year(year: i64) -> bool {
    year % 4 == 0 && (year % 100 != 0 || year % 400 == 0)
}

/// Days since 1970-01-01 of a proleptic Gregorian date (Howard Hinnant's algorithm).
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (month + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

/// luxon pads years to four digits and signs six-digit years.
fn pad_year(year: i64) -> String {
    if (0..=9999).contains(&year) {
        format!("{year:04}")
    } else if year < 0 {
        format!("-{:06}", -year)
    } else {
        format!("+{year:06}")
    }
}

/// `fmtDur` (app/src/util.ts): "2d 4h", "1h 05m", "12m", "<1m"; "now" at or past zero.
pub fn fmt_dur(ms: f64) -> String {
    if ms <= 0.0 {
        return "now".into();
    }
    let total_min = (ms / MINUTE_MS).floor();
    let d = (total_min / 1440.0).floor();
    let h = ((total_min % 1440.0) / 60.0).floor();
    let m = total_min % 60.0;
    if d > 0.0 {
        format!("{d}d {h}h")
    } else if h > 0.0 {
        format!("{h}h {m:02}m")
    } else if m > 0.0 {
        format!("{m}m")
    } else {
        "<1m".into()
    }
}

/// A step's countdown (`countdown`, step-format.ts): "1h 00m", "45m", "1d 4h"; "Now" when due.
pub fn countdown(ms: f64) -> String {
    if ms <= 0.0 { "Now".into() } else { fmt_dur(ms) }
}

/// A side row's countdown (`shortLeft`): whole days past a day ("2d", "~16d"), else [`fmt_dur`].
pub fn short_left(ms: f64, estimated: bool) -> String {
    if ms <= 0.0 {
        return "Now".into();
    }
    let text = if ms >= DAY_MS {
        format!("{}d", js_round(ms / DAY_MS))
    } else {
        fmt_dur(ms)
    };
    if estimated { format!("~{text}") } else { text }
}

/// `hhmm`: the wall-clock time of `at` in `zone`; luxon's "Invalid DateTime" for a bad zone or instant.
pub fn hhmm(at: f64, zone: &str) -> String {
    Zone::get(zone)
        .and_then(|zone| ZonedTime::from_millis(at, &zone))
        .map_or_else(|| "Invalid DateTime".into(), |t| t.hh_mm())
}
