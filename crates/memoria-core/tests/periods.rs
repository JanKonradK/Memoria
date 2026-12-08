//! Game-day periods: `shared/test/periods.test.ts`, DST boundaries included.

mod common;

use common::{game, task, utc};
use memoria_core::periods::{
    CustomCadence, PeriodError, ResetRules, current_monthly_period_start, custom_period_key, daily_period_key,
    last_weekly_reset, monthly_period_key, next_custom_reset, next_daily_reset, next_monthly_reset, next_weekly_reset,
    task_next_reset, weekly_period_key,
};
use memoria_core::time::{Zone, ZonedTime};
use memoria_core::types::{Cadence, Game};

/// Europe server: fixed UTC+1, daily reset 04:00 server time = 03:00 UTC.
fn eu() -> ResetRules {
    ResetRules::from(&game())
}

fn rules(tz: &str, daily: i64, weekly: i64, monthly: i64) -> ResetRules {
    ResetRules::from(&Game {
        tz: tz.into(),
        daily_reset_hour: daily,
        weekly_reset_day: weekly,
        monthly_reset_day: monthly,
        ..game()
    })
}

#[test]
fn daily_periods_roll_over_exactly_at_reset() {
    let g = eu();
    assert_eq!(daily_period_key(&g, utc("2026-07-02T02:59:00")), "D2026-07-01");
    assert_eq!(daily_period_key(&g, utc("2026-07-02T03:00:00")), "D2026-07-02");
    assert_eq!(
        next_daily_reset(&g, utc("2026-07-02T02:59:00")),
        utc("2026-07-02T03:00:00")
    );
    assert_eq!(
        next_daily_reset(&g, utc("2026-07-02T03:00:00")),
        utc("2026-07-03T03:00:00")
    );
}

#[test]
fn weekly_periods_key_by_the_reset_day() {
    let g = eu();
    // 2026-07-02 is a Thursday.
    assert_eq!(weekly_period_key(&g, utc("2026-07-02T12:00:00")), "W2026-06-29");
    // Monday 03:00 server, one hour before reset.
    assert_eq!(weekly_period_key(&g, utc("2026-07-06T02:00:00")), "W2026-06-29");
    assert_eq!(weekly_period_key(&g, utc("2026-07-06T03:00:00")), "W2026-07-06");
    assert_eq!(
        next_weekly_reset(&g, utc("2026-07-02T12:00:00")),
        Ok(utc("2026-07-06T03:00:00"))
    );
    assert_eq!(
        next_weekly_reset(&g, utc("2026-07-06T02:00:00")),
        Ok(utc("2026-07-06T03:00:00"))
    );
    assert_eq!(
        next_weekly_reset(&g, utc("2026-07-06T03:00:00")),
        Ok(utc("2026-07-13T03:00:00"))
    );
}

#[test]
fn keeps_the_fallback_for_an_invalid_persisted_weekday() {
    let broken = rules("Etc/GMT-1", 4, 0, 1);
    let now = utc("2026-07-02T12:00:00");
    assert_eq!(last_weekly_reset(&broken, now), now);
    assert_eq!(next_weekly_reset(&broken, now), Err(PeriodError::NoWeeklyReset));
    assert_eq!(
        PeriodError::NoWeeklyReset.to_string(),
        "nextWeeklyReset: no reset found within 8 days"
    );
    // A screen asking for the task's reset gets NaN instead of an exception.
    let weekly = memoria_core::types::Task {
        cadence: Cadence::Weekly,
        ..task()
    };
    assert!(task_next_reset(&broken, &weekly, now).is_nan());
}

#[test]
fn brackets_the_current_week() {
    let g = eu();
    assert_eq!(
        last_weekly_reset(&g, utc("2026-07-02T12:00:00")),
        utc("2026-06-29T03:00:00")
    );
    assert_eq!(
        last_weekly_reset(&g, utc("2026-07-06T02:00:00")),
        utc("2026-06-29T03:00:00")
    );
    // The boundary itself belongs to the new week.
    assert_eq!(
        last_weekly_reset(&g, utc("2026-07-06T03:00:00")),
        utc("2026-07-06T03:00:00")
    );
}

#[test]
fn monthly_periods_keep_the_first_pre_reset_in_the_previous_month() {
    let g = eu();
    assert_eq!(monthly_period_key(&g, utc("2026-07-01T02:00:00")), "M2026-06");
    assert_eq!(monthly_period_key(&g, utc("2026-07-01T03:00:00")), "M2026-07");
    assert_eq!(
        next_monthly_reset(&g, utc("2026-07-15T00:00:00")),
        utc("2026-08-01T03:00:00")
    );
    assert_eq!(
        next_monthly_reset(&g, utc("2026-07-01T02:00:00")),
        utc("2026-07-01T03:00:00")
    );
}

/// (monthlyResetDay, [(before, boundary, previousKey, currentKey, previousStart, next)])
type MonthlyCase = (
    i64,
    [(
        &'static str,
        &'static str,
        &'static str,
        &'static str,
        &'static str,
        &'static str,
    ); 3],
);

#[test]
fn clamps_an_out_of_range_monthly_reset_day_consistently() {
    let cases: [MonthlyCase; 3] = [
        (
            31,
            [
                (
                    "2026-04-28T02:59:00",
                    "2026-04-28T03:00:00",
                    "M2026-03",
                    "M2026-04",
                    "2026-03-28T03:00:00",
                    "2026-05-28T03:00:00",
                ),
                (
                    "2026-05-28T02:59:00",
                    "2026-05-28T03:00:00",
                    "M2026-04",
                    "M2026-05",
                    "2026-04-28T03:00:00",
                    "2026-06-28T03:00:00",
                ),
                (
                    "2026-12-28T02:59:00",
                    "2026-12-28T03:00:00",
                    "M2026-11",
                    "M2026-12",
                    "2026-11-28T03:00:00",
                    "2027-01-28T03:00:00",
                ),
            ],
        ),
        (
            0,
            [
                (
                    "2026-04-01T02:59:00",
                    "2026-04-01T03:00:00",
                    "M2026-03",
                    "M2026-04",
                    "2026-03-01T03:00:00",
                    "2026-05-01T03:00:00",
                ),
                (
                    "2026-05-01T02:59:00",
                    "2026-05-01T03:00:00",
                    "M2026-04",
                    "M2026-05",
                    "2026-04-01T03:00:00",
                    "2026-06-01T03:00:00",
                ),
                (
                    "2027-01-01T02:59:00",
                    "2027-01-01T03:00:00",
                    "M2026-12",
                    "M2027-01",
                    "2026-12-01T03:00:00",
                    "2027-02-01T03:00:00",
                ),
            ],
        ),
        (
            -5,
            [
                (
                    "2026-04-01T02:59:00",
                    "2026-04-01T03:00:00",
                    "M2026-03",
                    "M2026-04",
                    "2026-03-01T03:00:00",
                    "2026-05-01T03:00:00",
                ),
                (
                    "2026-05-01T02:59:00",
                    "2026-05-01T03:00:00",
                    "M2026-04",
                    "M2026-05",
                    "2026-04-01T03:00:00",
                    "2026-06-01T03:00:00",
                ),
                (
                    "2027-01-01T02:59:00",
                    "2027-01-01T03:00:00",
                    "M2026-12",
                    "M2027-01",
                    "2026-12-01T03:00:00",
                    "2027-02-01T03:00:00",
                ),
            ],
        ),
    ];
    for (day, boundaries) in cases {
        let g = rules("Etc/GMT-1", 4, 1, day);
        for (before, boundary, previous_key, current_key, previous_start, next) in boundaries {
            let (before, at) = (utc(before), utc(boundary));
            assert_eq!(monthly_period_key(&g, before), previous_key, "day {day}");
            assert_eq!(
                current_monthly_period_start(&g, before),
                utc(previous_start),
                "day {day}"
            );
            assert_eq!(next_monthly_reset(&g, before), at, "day {day}");
            assert_eq!(monthly_period_key(&g, at), current_key, "day {day}");
            assert_eq!(current_monthly_period_start(&g, at), at, "day {day}");
            assert_eq!(next_monthly_reset(&g, at), utc(next), "day {day}");
        }
    }
}

#[test]
fn custom_intervals_group_days_into_buckets() {
    let g = eu();
    let cadence = CustomCadence {
        anchor_at: utc("2026-07-01T10:00:00"),
        interval_days: 2.0,
    };
    assert_eq!(custom_period_key(&g, cadence, utc("2026-07-01T12:00:00")), "C0");
    assert_eq!(custom_period_key(&g, cadence, utc("2026-07-02T12:00:00")), "C0");
    assert_eq!(custom_period_key(&g, cadence, utc("2026-07-03T12:00:00")), "C1");
    assert_eq!(
        next_custom_reset(&g, cadence, utc("2026-07-02T12:00:00")),
        utc("2026-07-03T03:00:00")
    );
    // Before the anchor the index counts down, as luxon's negative diff does.
    assert_eq!(custom_period_key(&g, cadence, utc("2026-06-28T12:00:00")), "C-2");
}

#[test]
fn uses_one_daily_reset_at_the_first_repeated_hour() {
    let london = rules("Europe/London", 1, 1, 1);
    let boundary = utc("2026-10-25T00:00:00");
    assert_eq!(next_daily_reset(&london, utc("2026-10-24T02:30:00")), boundary);
    assert_eq!(next_daily_reset(&london, boundary - 1.0), boundary);
    for now in [boundary, utc("2026-10-25T00:30:00"), utc("2026-10-25T01:30:00")] {
        assert_eq!(daily_period_key(&london, now), "D2026-10-25");
        assert_eq!(next_daily_reset(&london, now), utc("2026-10-26T01:00:00"));
    }
}

#[test]
fn uses_the_first_repeated_sunday_hour_for_weekly_resets() {
    let london = rules("Europe/London", 1, 7, 1);
    assert_eq!(
        last_weekly_reset(&london, utc("2026-10-25T01:30:00")),
        utc("2026-10-25T00:00:00")
    );
    let new_york = rules("America/New_York", 1, 7, 1);
    assert_eq!(
        next_weekly_reset(&new_york, utc("2026-10-25T06:00:00")),
        Ok(utc("2026-11-01T05:00:00"))
    );
}

#[test]
fn tracks_the_local_reset_hour_across_spring_forward() {
    // Dokkan-style: US Pacific, 17:00 reset. US DST starts 2026-03-08.
    let dokkan = rules("America/Los_Angeles", 17, 1, 1);
    assert_eq!(
        next_daily_reset(&dokkan, utc("2026-03-07T20:00:00")),
        utc("2026-03-08T01:00:00")
    );
    assert_eq!(
        next_daily_reset(&dokkan, utc("2026-03-08T02:00:00")),
        utc("2026-03-09T00:00:00")
    );
}

#[test]
fn keeps_warsaw_boundaries_at_four_local_through_dst() {
    let warsaw = rules("Europe/Warsaw", 4, 7, 1);
    // Fall back: 03:00 CET = 02:00Z; 04:00 CET = 03:00Z.
    assert_eq!(daily_period_key(&warsaw, utc("2026-10-25T02:00:00")), "D2026-10-24");
    assert_eq!(daily_period_key(&warsaw, utc("2026-10-25T02:59:59")), "D2026-10-24");
    assert_eq!(daily_period_key(&warsaw, utc("2026-10-25T03:00:00")), "D2026-10-25");
    // Spring forward: 03:00 CEST = 01:00Z; 04:00 CEST = 02:00Z.
    assert_eq!(daily_period_key(&warsaw, utc("2026-03-29T01:00:00")), "D2026-03-28");
    assert_eq!(daily_period_key(&warsaw, utc("2026-03-29T01:59:59")), "D2026-03-28");
    assert_eq!(daily_period_key(&warsaw, utc("2026-03-29T02:00:00")), "D2026-03-29");
    // The weekly boundary holds too.
    assert_eq!(weekly_period_key(&warsaw, utc("2026-10-25T02:00:00")), "W2026-10-18");
    assert_eq!(
        next_weekly_reset(&warsaw, utc("2026-10-25T02:00:00")),
        Ok(utc("2026-10-25T03:00:00"))
    );
    assert_eq!(weekly_period_key(&warsaw, utc("2026-10-25T03:00:00")), "W2026-10-25");
    assert_eq!(
        next_weekly_reset(&warsaw, utc("2026-10-25T03:00:00")),
        Ok(utc("2026-11-01T03:00:00"))
    );
}

#[test]
fn spans_a_fall_back_week_as_169_real_hours() {
    let warsaw = rules("Europe/Warsaw", 4, 7, 1);
    let midweek = utc("2026-10-22T12:00:00");
    let start = last_weekly_reset(&warsaw, midweek);
    let end = next_weekly_reset(&warsaw, midweek).unwrap();
    assert_eq!(start, utc("2026-10-18T02:00:00"));
    assert_eq!(end, utc("2026-10-25T03:00:00"));
    assert_eq!((end - start) / 3_600_000.0, 169.0);
    assert_eq!(weekly_period_key(&warsaw, midweek), "W2026-10-18");
}

#[test]
fn keeps_custom_cadences_at_four_local_through_fall_back() {
    let warsaw = rules("Europe/Warsaw", 4, 7, 1);
    let cadence = CustomCadence {
        anchor_at: utc("2026-10-18T02:00:00"),
        interval_days: 7.0,
    };
    assert_eq!(custom_period_key(&warsaw, cadence, utc("2026-10-25T02:00:00")), "C0");
    assert_eq!(
        next_custom_reset(&warsaw, cadence, utc("2026-10-25T02:00:00")),
        utc("2026-10-25T03:00:00")
    );
    assert_eq!(custom_period_key(&warsaw, cadence, utc("2026-10-25T03:00:00")), "C1");
}

#[test]
fn fixed_offset_servers_ignore_seasonal_transitions() {
    let g = eu();
    for (date, previous) in [("2026-03-29", "2026-03-28"), ("2026-10-25", "2026-10-24")] {
        assert_eq!(
            daily_period_key(&g, utc(&format!("{date}T02:59:59"))),
            format!("D{previous}")
        );
        assert_eq!(
            daily_period_key(&g, utc(&format!("{date}T03:00:00"))),
            format!("D{date}")
        );
        assert_eq!(
            next_daily_reset(&g, utc(&format!("{date}T02:59:59"))),
            utc(&format!("{date}T03:00:00"))
        );
    }
}

#[test]
fn reads_an_unknown_zone_as_luxon_does() {
    let nowhere = rules("Mars/Olympus", 4, 1, 1);
    let now = utc("2026-07-02T12:00:00");
    assert_eq!(daily_period_key(&nowhere, now), "Dnull");
    assert_eq!(monthly_period_key(&nowhere, now), "Mnull");
    assert!(next_daily_reset(&nowhere, now).is_nan());
    assert!(next_weekly_reset(&nowhere, now).is_err());
}

/// Where luxon and jiff's "compatible" rule disagree: a day step back onto a
/// fall-back night keeps the offset the instant had (luxon `fixOffset`).
#[test]
fn steps_days_with_luxons_offset_guess_not_jiffs_disambiguation() {
    let new_york = Zone::get("America/New_York").unwrap();
    // 01:30 EST on Monday 2 Nov 2026, the day after the repeated 01:00 hour.
    let monday = ZonedTime::from_millis(utc("2026-11-02T06:30:00"), &new_york).unwrap();
    let sunday = monday.plus_days(-1.0).unwrap();
    // luxon keeps EST (the second 01:30); jiff's compatible rule would pick EDT, an hour earlier.
    assert_eq!(sunday.to_millis(), utc("2026-11-01T06:30:00"));
    assert_eq!(sunday.hh_mm(), "01:30");
    // Spring forward: 02:30 does not exist; luxon moves past the gap.
    let before = ZonedTime::from_millis(utc("2026-03-07T07:30:00"), &new_york).unwrap();
    let gap = before.plus_days(1.0).unwrap();
    assert_eq!(gap.to_millis(), utc("2026-03-08T07:30:00"));
    assert_eq!(gap.hh_mm(), "03:30");
}
