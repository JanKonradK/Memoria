//! Display helpers for times the view model hands over as epoch milliseconds.
//!
//! Every calculation that decides *what* is due stays in the backend
//! (`memoria-core`); these only turn its numbers into the short strings the
//! rows show: `2d 4h`, `04:00`, `Fri 12 Dec`.

/// Epoch milliseconds, the unit every time in the view model uses.
pub type Millis = i64;

pub const MINUTE: Millis = 60_000;
pub const HOUR: Millis = 60 * MINUTE;
pub const DAY: Millis = 24 * HOUR;

/// Under this, a deadline turns warm.
pub const URGENT: Millis = 2 * HOUR;

const WEEKDAYS: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// How urgent a deadline reads: the `data-tone` every countdown carries.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Tone {
    /// Nothing to count down to.
    Idle,
    Calm,
    Warn,
    Danger,
}

impl Tone {
    /// The tone of a deadline `left` milliseconds away.
    pub fn of(left: Option<Millis>) -> Self {
        match left {
            None => Tone::Idle,
            Some(left) if left <= 0 => Tone::Danger,
            Some(left) if left < URGENT => Tone::Warn,
            Some(_) => Tone::Calm,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Tone::Idle => "idle",
            Tone::Calm => "calm",
            Tone::Warn => "warn",
            Tone::Danger => "danger",
        }
    }
}

/// `2d 4h`, `3h 12m`, `45m`, `<1m`, or `Now` once it has passed.
pub fn countdown(left: Millis) -> String {
    if left <= 0 {
        return "Now".into();
    }
    let days = left / DAY;
    let hours = (left % DAY) / HOUR;
    let minutes = (left % HOUR) / MINUTE;
    match (days, hours, minutes) {
        (0, 0, 0) => "<1m".into(),
        (0, 0, m) => format!("{m}m"),
        (0, h, 0) => format!("{h}h"),
        (0, h, m) => format!("{h}h {m}m"),
        (d, 0, _) => format!("{d}d"),
        (d, h, _) => format!("{d}d {h}h"),
    }
}

/// `3m ago`, `5h ago`, `2d ago`, or `just now`.
pub fn ago(elapsed: Millis) -> String {
    if elapsed < MINUTE {
        "just now".into()
    } else if elapsed < HOUR {
        format!("{}m ago", elapsed / MINUTE)
    } else if elapsed < DAY {
        format!("{}h ago", elapsed / HOUR)
    } else {
        format!("{}d ago", elapsed / DAY)
    }
}

/// Local wall-clock minutes since midnight for `at` under a fixed offset.
pub fn local_minutes(at: Millis, utc_offset_minutes: i32) -> u32 {
    let local = at + Millis::from(utc_offset_minutes) * MINUTE;
    (local.rem_euclid(DAY) / MINUTE) as u32
}

/// `04:00`: a 24-hour clock under a fixed offset.
pub fn clock(at: Millis, utc_offset_minutes: i32) -> String {
    hhmm(local_minutes(at, utc_offset_minutes))
}

/// `23:30` for minutes since midnight.
pub fn hhmm(minutes: u32) -> String {
    format!("{:02}:{:02}", (minutes / 60) % 24, minutes % 60)
}

/// `"23:30"` back to minutes since midnight.
pub fn parse_hhmm(text: &str) -> Option<u32> {
    let (h, m) = text.trim().split_once(':')?;
    let (h, m): (u32, u32) = (h.parse().ok()?, m.parse().ok()?);
    (h < 24 && m < 60).then_some(h * 60 + m)
}

/// A local calendar date.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CivilDate {
    pub year: i32,
    pub month: u32,
    pub day: u32,
}

impl CivilDate {
    /// The local date `at` falls on under a fixed offset.
    pub fn of(at: Millis, utc_offset_minutes: i32) -> Self {
        Self::from_days(local_day(at, utc_offset_minutes))
    }

    /// Days since 1970-01-01 to a date (Howard Hinnant's `civil_from_days`).
    pub fn from_days(days: i64) -> Self {
        let z = days + 719_468;
        let era = z.div_euclid(146_097);
        let doe = z.rem_euclid(146_097);
        let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
        let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
        let year = (yoe + era * 400 + i64::from(month <= 2)) as i32;
        Self { year, month, day }
    }

    /// The date back to days since 1970-01-01 (`days_from_civil`).
    pub fn to_days(self) -> i64 {
        let year = i64::from(self.year) - i64::from(self.month <= 2);
        let era = year.div_euclid(400);
        let yoe = year.rem_euclid(400);
        let month = i64::from(self.month);
        let doy = (153 * (if month > 2 { month - 3 } else { month + 9 }) + 2) / 5 + i64::from(self.day) - 1;
        let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
        era * 146_097 + doe - 719_468
    }

    /// 0 = Monday … 6 = Sunday.
    pub fn weekday(self) -> usize {
        (self.to_days() + 3).rem_euclid(7) as usize
    }

    pub fn days_in_month(self) -> u32 {
        let next = if self.month == 12 {
            CivilDate {
                year: self.year + 1,
                month: 1,
                day: 1,
            }
        } else {
            CivilDate {
                year: self.year,
                month: self.month + 1,
                day: 1,
            }
        };
        (next.to_days() - CivilDate { day: 1, ..self }.to_days()) as u32
    }

    pub fn month_name(self) -> &'static str {
        MONTHS[(self.month as usize).clamp(1, 12) - 1]
    }

    /// `Fri 12 Dec`.
    pub fn label(self) -> String {
        format!("{} {} {}", WEEKDAYS[self.weekday()], self.day, self.month_name())
    }
}

/// Local days since 1970-01-01 under a fixed offset.
pub fn local_day(at: Millis, utc_offset_minutes: i32) -> i64 {
    (at + Millis::from(utc_offset_minutes) * MINUTE).div_euclid(DAY)
}

/// The epoch millisecond a local day begins.
pub fn day_start(day: i64, utc_offset_minutes: i32) -> Millis {
    day * DAY - Millis::from(utc_offset_minutes) * MINUTE
}

/// `Fri 12 Dec` for the local date of `at`.
pub fn day_label(at: Millis, utc_offset_minutes: i32) -> String {
    CivilDate::of(at, utc_offset_minutes).label()
}

/// Weekday initials, Monday first, for a month grid's header.
pub fn weekday_initials() -> [&'static str; 7] {
    WEEKDAYS
}

/// `0.42` → `42`: a fraction as a whole percentage, clamped.
pub fn percent(fraction: f64) -> u32 {
    (fraction.clamp(0.0, 1.0) * 100.0).round() as u32
}

/// 1,240 → `1.2k`: a reserve's figure has to fit under its pill.
pub fn compact_count(value: u32) -> String {
    if value < 1000 {
        return value.to_string();
    }
    let k = f64::from(value) / 1000.0;
    if k >= 10.0 {
        format!("{}k", k.round())
    } else {
        format!("{}k", (k * 10.0).floor() / 10.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn countdowns_read_short() {
        assert_eq!(countdown(0), "Now");
        assert_eq!(countdown(30_000), "<1m");
        assert_eq!(countdown(45 * MINUTE), "45m");
        assert_eq!(countdown(3 * HOUR), "3h");
        assert_eq!(countdown(3 * HOUR + 12 * MINUTE), "3h 12m");
        assert_eq!(countdown(2 * DAY + 4 * HOUR + 5 * MINUTE), "2d 4h");
        assert_eq!(countdown(DAY + 5 * MINUTE), "1d");
    }

    #[test]
    fn civil_dates_round_trip() {
        let date = CivilDate::from_days(20_430);
        assert_eq!(CivilDate::from_days(date.to_days()), date);
        assert_eq!(
            CivilDate::from_days(0),
            CivilDate {
                year: 1970,
                month: 1,
                day: 1
            }
        );
        assert_eq!(
            CivilDate {
                year: 1970,
                month: 1,
                day: 1
            }
            .weekday(),
            3
        );
        let dec = CivilDate {
            year: 2026,
            month: 12,
            day: 8,
        };
        assert_eq!(dec.label(), "Tue 8 Dec");
        assert_eq!(dec.days_in_month(), 31);
        assert_eq!(
            CivilDate {
                year: 2028,
                month: 2,
                day: 1
            }
            .days_in_month(),
            29
        );
    }

    #[test]
    fn clocks_follow_the_offset() {
        let midnight = CivilDate {
            year: 2026,
            month: 12,
            day: 8,
        }
        .to_days()
            * DAY;
        assert_eq!(clock(midnight + 4 * HOUR, 0), "04:00");
        assert_eq!(clock(midnight + 4 * HOUR, 60), "05:00");
        assert_eq!(clock(midnight, -90), "22:30");
        assert_eq!(parse_hhmm("23:30"), Some(1410));
        assert_eq!(parse_hhmm("24:00"), None);
    }

    #[test]
    fn tones_and_counts() {
        assert_eq!(Tone::of(None), Tone::Idle);
        assert_eq!(Tone::of(Some(-1)), Tone::Danger);
        assert_eq!(Tone::of(Some(HOUR)), Tone::Warn);
        assert_eq!(Tone::of(Some(5 * HOUR)), Tone::Calm);
        assert_eq!(compact_count(999), "999");
        assert_eq!(compact_count(1240), "1.2k");
        assert_eq!(compact_count(12_600), "13k");
    }
}
