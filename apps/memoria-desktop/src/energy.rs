//! Energy projection and the figures Today prints. The regen path of
//! `projectEnergy` (shared/src/energy.ts) and the formats of
//! app/src/components/today/step-format.ts, kept here only until
//! crates/memoria-core carries them.

use jiff::Timestamp;
use jiff::tz::TimeZone;

pub const MINUTE: i64 = 60_000;
pub const HOUR: i64 = 60 * MINUTE;
pub const DAY: i64 = 24 * HOUR;

/// A stamina bar: Trailblaze Power, Waveplates, Original Resin…
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bar {
    pub cap: u32,
    /// Minutes per point; 0 for a counter the player fills by hand.
    pub regen_minutes: u32,
    /// Overflow storage that fills while the bar sits at cap; 0 for none.
    pub reserve_cap: u32,
    /// Minutes per reserve point; twice the bar's when unset.
    pub reserve_regen_minutes: Option<u32>,
}

impl Bar {
    pub const fn regen(cap: u32, regen_minutes: u32) -> Self {
        Self {
            cap,
            regen_minutes,
            reserve_cap: 0,
            reserve_regen_minutes: None,
        }
    }

    pub const fn counter(cap: u32) -> Self {
        Self::regen(cap, 0)
    }

    pub const fn with_reserve(self, reserve_cap: u32, reserve_regen_minutes: Option<u32>) -> Self {
        Self {
            reserve_cap,
            reserve_regen_minutes,
            ..self
        }
    }

    fn period_ms(&self) -> i64 {
        i64::from(self.regen_minutes) * MINUTE
    }

    fn reserve_period_ms(&self) -> i64 {
        i64::from(self.reserve_regen_minutes.unwrap_or(self.regen_minutes * 2)) * MINUTE
    }
}

/// What the player last read off the game.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Reading {
    pub value: u32,
    pub taken_at: i64,
    pub reserve: Option<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Projection {
    pub value: u32,
    pub is_full: bool,
    /// When the bar caps; None once full or for a counter.
    pub full_at: Option<i64>,
    /// Points regenerated past the cap since the reading: wasted.
    pub overflow: u32,
    /// The reserve's projected level; None for a bar without one.
    pub reserve: Option<u32>,
    pub reserve_full_at: Option<i64>,
}

pub fn project(bar: &Bar, reading: &Reading, now: i64) -> Projection {
    let period = bar.period_ms();
    if period <= 0 {
        return Projection {
            value: reading.value,
            is_full: reading.value >= bar.cap,
            full_at: None,
            overflow: 0,
            reserve: None,
            reserve_full_at: None,
        };
    }
    // The reserve fills only while the bar sits at cap.
    let reserve_since = |cap_since: i64| -> (Option<u32>, Option<i64>) {
        if bar.reserve_cap == 0 {
            return (None, None);
        }
        let base = reading.reserve.unwrap_or(0).min(bar.reserve_cap);
        let per = bar.reserve_period_ms();
        let gained = if per > 0 { (now - cap_since).max(0) / per } else { 0 };
        let reserve = (i64::from(base) + gained).min(i64::from(bar.reserve_cap)) as u32;
        let full_at =
            (reserve < bar.reserve_cap && per > 0).then(|| cap_since + i64::from(bar.reserve_cap - base) * per);
        (Some(reserve), full_at)
    };
    let elapsed = (now - reading.taken_at).max(0);
    if reading.value >= bar.cap {
        let (reserve, reserve_full_at) = reserve_since(reading.taken_at);
        return Projection {
            value: reading.value,
            is_full: true,
            full_at: None,
            overflow: (elapsed / period) as u32,
            reserve,
            reserve_full_at,
        };
    }
    let raw = i64::from(reading.value) + elapsed / period;
    let value = raw.min(i64::from(bar.cap)) as u32;
    let full_at = reading.taken_at + i64::from(bar.cap - reading.value) * period;
    let (reserve, reserve_full_at) = reserve_since(full_at);
    Projection {
        value,
        is_full: value >= bar.cap,
        full_at: (value < bar.cap).then_some(full_at),
        overflow: (raw - i64::from(bar.cap)).max(0) as u32,
        reserve,
        reserve_full_at,
    }
}

/// The next daily reset at `hour` in a fixed UTC offset (`Etc/GMT-1` is +1).
pub fn next_daily_reset(now: i64, offset_hours: i8, hour: u8) -> i64 {
    let offset = i64::from(offset_hours) * HOUR;
    let local = now + offset;
    let mut reset = local.div_euclid(DAY) * DAY + i64::from(hour) * HOUR;
    if reset <= local {
        reset += DAY;
    }
    reset - offset
}

/// `fmtDur` (app/src/util.ts): "1d 4h", "6h 05m", "45m", "<1m", "now".
pub fn fmt_dur(ms: i64) -> String {
    if ms <= 0 {
        return "now".into();
    }
    let total = ms / MINUTE;
    let (d, h, m) = (total / 1440, (total % 1440) / 60, total % 60);
    match (d, h, m) {
        (d, h, _) if d > 0 => format!("{d}d {h}h"),
        (_, h, m) if h > 0 => format!("{h}h {m:02}m"),
        (_, _, m) if m > 0 => format!("{m}m"),
        _ => "<1m".into(),
    }
}

/// A step's countdown pill: "Now" once due.
pub fn countdown(ms: i64) -> String {
    if ms <= 0 { "Now".into() } else { fmt_dur(ms) }
}

/// 1,240 → 1.2k: a reserve's figure has to fit under the pill.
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

fn zoned(at: i64, zone: &TimeZone) -> Option<jiff::ZonedDateTime> {
    Some(Timestamp::from_millisecond(at).ok()?.to_zoned_datetime(zone.clone()))
}

/// "14:30" in `zone`.
pub fn hhmm(at: i64, zone: &TimeZone) -> String {
    zoned(at, zone).map_or_else(|| "--:--".into(), |z| z.strftime("%H:%M").to_string())
}

/// "14:30:05", for the live tick.
pub fn hhmmss(at: i64, zone: &TimeZone) -> String {
    zoned(at, zone).map_or_else(|| "--:--:--".into(), |z| z.strftime("%H:%M:%S").to_string())
}

/// "Thu 21:00" within the week, "Wed 25 Nov" a week or more out.
pub fn week_when(at: i64, now: i64, zone: &TimeZone) -> String {
    let format = if at - now >= 6 * DAY { "%a %-d %b" } else { "%a %H:%M" };
    zoned(at, zone).map_or_else(String::new, |z| z.strftime(format).to_string())
}

pub fn same_day(a: i64, b: i64, zone: &TimeZone) -> bool {
    match (zoned(a, zone), zoned(b, zone)) {
        (Some(a), Some(b)) => a.date() == b.date(),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const T0: i64 = 1_765_000_000_000;
    const TRAILBLAZE: Bar = Bar::regen(300, 6).with_reserve(2400, Some(18));

    fn read(value: u32, reserve: Option<u32>) -> Reading {
        Reading {
            value,
            taken_at: T0,
            reserve,
        }
    }

    #[test]
    fn a_filling_bar_counts_whole_points_and_its_cap_time() {
        let p = project(&TRAILBLAZE, &read(262, Some(1200)), T0 + 13 * MINUTE);
        assert_eq!(p.value, 264);
        assert!(!p.is_full);
        assert_eq!(p.full_at, Some(T0 + 38 * 6 * MINUTE));
        assert_eq!(p.overflow, 0);
        // The reserve waits for the cap.
        assert_eq!(p.reserve, Some(1200));
        assert_eq!(p.reserve_full_at, Some(T0 + 38 * 6 * MINUTE + 1200 * 18 * MINUTE));
    }

    #[test]
    fn a_capped_bar_overflows_into_its_reserve() {
        let waveplates = Bar::regen(240, 6).with_reserve(480, None);
        let p = project(&waveplates, &read(240, Some(100)), T0 + 61 * MINUTE);
        assert!(p.is_full);
        assert_eq!(p.full_at, None);
        assert_eq!(p.overflow, 10);
        // Twice the bar's period by default: 12 minutes a point.
        assert_eq!(p.reserve, Some(105));
        let later = project(
            &waveplates,
            &read(200, Some(470)),
            T0 + 40 * 6 * MINUTE + 10 * 12 * MINUTE + 1,
        );
        assert_eq!(
            (later.value, later.reserve, later.reserve_full_at),
            (240, Some(480), None)
        );
    }

    #[test]
    fn passing_the_cap_since_the_reading_counts_as_overflow() {
        let p = project(&Bar::regen(200, 8), &read(190, None), T0 + 100 * 8 * MINUTE);
        assert_eq!((p.value, p.is_full, p.overflow, p.full_at), (200, true, 90, None));
        assert_eq!(p.reserve, None);
    }

    #[test]
    fn counters_and_clock_skew_hold_still() {
        let p = project(&Bar::counter(5), &read(3, None), T0 + DAY);
        assert_eq!((p.value, p.is_full, p.full_at), (3, false, None));
        // A reading from the future gains nothing.
        let early = project(&Bar::regen(24, 60), &read(21, None), T0 - HOUR);
        assert_eq!((early.value, early.full_at), (21, Some(T0 + 3 * HOUR)));
    }

    #[test]
    fn daily_resets_land_on_the_servers_hour() {
        // 2025-12-06 05:46:40 UTC is 06:46 at UTC+1: today's 04:00 has passed.
        let next = next_daily_reset(T0, 1, 4);
        assert_eq!((next + HOUR).rem_euclid(DAY), 4 * HOUR);
        assert!(next > T0 && next - T0 <= DAY);
        // Exactly on the hour moves to the next day.
        assert_eq!(next_daily_reset(next, 1, 4), next + DAY);
        assert_eq!(next_daily_reset(next - 1, 1, 4), next);
        assert_eq!((next_daily_reset(T0, 9, 5) + 9 * HOUR).rem_euclid(DAY), 5 * HOUR);
    }

    #[test]
    fn durations_read_like_the_app() {
        assert_eq!(fmt_dur(0), "now");
        assert_eq!(fmt_dur(30_000), "<1m");
        assert_eq!(fmt_dur(45 * MINUTE), "45m");
        assert_eq!(fmt_dur(HOUR), "1h 00m");
        assert_eq!(fmt_dur(6 * HOUR + 36 * MINUTE + 59_999), "6h 36m");
        assert_eq!(fmt_dur(DAY + 4 * HOUR + 5 * MINUTE), "1d 4h");
        assert_eq!(countdown(-5), "Now");
        assert_eq!(countdown(228 * MINUTE), "3h 48m");
    }

    #[test]
    fn counts_compact_under_the_pill() {
        assert_eq!(compact_count(999), "999");
        assert_eq!(compact_count(1240), "1.2k");
        assert_eq!(compact_count(2400), "2.4k");
        assert_eq!(compact_count(12_600), "13k");
    }

    #[test]
    fn clocks_format_in_the_given_zone() {
        let utc = TimeZone::UTC;
        assert_eq!(hhmm(T0, &utc), "05:46");
        assert_eq!(hhmmss(T0, &utc), "05:46:40");
        assert_eq!(week_when(T0 + 2 * DAY, T0, &utc), "Mon 05:46");
        assert_eq!(week_when(T0 + 7 * DAY, T0, &utc), "Sat 13 Dec");
        assert!(same_day(T0, T0 + HOUR, &utc));
        assert!(!same_day(T0, T0 + DAY, &utc));
    }
}
