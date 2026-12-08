//! Today Steps: `shared/test/today-steps.test.ts`, `play-day.test.ts`, quiet hours and the step badges.

mod common;

use common::{DAY, HOUR, MIN, event, game_with, resource, snapshot, state as empty_state, task_with, utc};
use memoria_core::checklist::completion_id;
use memoria_core::periods::{ResetRules, task_period_key};
use memoria_core::quiet::{
    MORNING_MINUTES, QuietWindow, act_by, alarm_free_window_at, ends_overnight, last_play_day, morning_of,
    next_quiet_window, play_end, quiet_window_at, shown_end,
};
use memoria_core::today_steps::{
    GroupKind, MarkKind, StepTone, TodayMark, TodayPlan, TodayStep, WeekKind, cadence_noun, group_tone, list_names,
    step_tone, today_steps,
};
use memoria_core::types::{
    AlarmFreeWindow, AppState, Cadence, Completion, EventType, Game, GameEvent, GameLayoutItem, Resource, Settings,
    Snapshot,
};

fn now() -> f64 {
    utc("2026-11-18T14:00:00Z")
}

fn genshin() -> Game {
    game_with("genshin", "Genshin Impact", "UTC", 3, 0.0)
}

fn crumble() -> Game {
    game_with("crumble", "CookieRun: Crumble", "UTC", 15, 1.0)
}

fn nikke() -> Game {
    game_with("nikke", "NIKKE", "UTC", 3, 2.0)
}

/// A regen bar that reads `value` now and fills one point every 8 minutes.
fn bar(id: &str, game_id: &str, value: f64, cap: f64) -> (Resource, Snapshot) {
    let res = Resource {
        id: id.into(),
        game_id: game_id.into(),
        name: format!("{id} energy"),
        cap,
        ..resource()
    };
    let snap = Snapshot {
        id: format!("snap-{id}"),
        resource_id: id.into(),
        ..snapshot(value, now())
    };
    (res, snap)
}

fn quiet_settings(quiet: bool) -> Settings {
    Settings {
        local_tz: "UTC".into(),
        quiet_start: quiet.then_some(23 * 60),
        quiet_end: quiet.then_some(7 * 60),
        ..Settings::default()
    }
}

/// The three test games with quiet hours 23:00–07:00 UTC unless `quiet` is false.
fn plan_state(quiet: bool) -> AppState {
    AppState {
        games: vec![genshin(), crumble(), nikke()],
        settings: quiet_settings(quiet),
        ..empty_state()
    }
}

fn nikke_event(id: &str, name: &str, kind: EventType, start: f64, end: f64) -> GameEvent {
    GameEvent {
        id: id.into(),
        game_id: "nikke".into(),
        name: name.into(),
        kind,
        start,
        end,
        ..event()
    }
}

fn steps(plan: &TodayPlan) -> Vec<&TodayStep> {
    plan.groups.iter().flat_map(|group| &group.steps).collect()
}

fn keys(plan: &TodayPlan) -> Vec<&str> {
    steps(plan).into_iter().map(|step| step.key.as_str()).collect()
}

#[test]
fn orders_steps_into_the_hour_the_evening_and_each_reset() {
    let resin = bar("resin", "genshin", 200.0 - 51.0, 200.0); // full at 20:48
    let night = bar("night", "crumble", 200.0 - 82.0, 200.0); // full at 00:56, inside quiet hours
    let s = AppState {
        resources: vec![resin.0, night.0],
        snapshots: vec![resin.1, night.1],
        tasks: vec![
            task_with("commissions", "genshin", "Daily Commissions", Cadence::Daily),
            task_with("blessing", "crumble", "Sweet Blessing", Cadence::Daily),
        ],
        ..plan_state(true)
    };
    let plan = today_steps(&s, now());
    let kinds: Vec<_> = plan.groups.iter().map(|group| group.kind).collect();
    assert_eq!(kinds, [GroupKind::Hour, GroupKind::Evening, GroupKind::Reset]);
    assert_eq!(
        plan.groups[0]
            .steps
            .iter()
            .map(|step| step.key.as_str())
            .collect::<Vec<_>>(),
        ["task:blessing"]
    );
    // A cap inside quiet hours is due when they begin, so it sorts as 23:00.
    let evening: Vec<_> = plan.groups[1]
        .steps
        .iter()
        .map(|step| (step.key.as_str(), step.act_by))
        .collect();
    assert_eq!(
        evening,
        [
            ("energy:resin", now() + 408.0 * MIN),
            ("energy:night", utc("2026-11-18T23:00:00Z"))
        ]
    );
    assert_eq!(plan.groups[1].at, utc("2026-11-18T23:00:00Z"));
    assert_eq!(
        (plan.groups[2].at, plan.groups[2].game_ids.clone()),
        (utc("2026-11-19T03:00:00Z"), vec!["genshin".into()])
    );
    assert_eq!(
        plan.quiet,
        Some(QuietWindow {
            start: utc("2026-11-18T23:00:00Z"),
            end: utc("2026-11-19T07:00:00Z")
        })
    );
    assert_eq!((plan.open, plan.total), (4, 4));
}

#[test]
fn puts_energy_into_a_later_group_without_quiet_hours() {
    let resin = bar("resin", "genshin", 149.0, 200.0);
    let plan = today_steps(
        &AppState {
            resources: vec![resin.0],
            snapshots: vec![resin.1],
            ..plan_state(false)
        },
        now(),
    );
    assert_eq!(plan.quiet, None);
    assert_eq!(
        plan.groups.iter().map(|group| group.kind).collect::<Vec<_>>(),
        [GroupKind::Later]
    );
}

#[test]
fn places_a_group_where_its_first_step_falls_due() {
    // The evening opens with an event at 19:59, just before NIKKE's 20:00 reset.
    let s = AppState {
        games: vec![Game {
            daily_reset_hour: 20,
            ..nikke()
        }],
        tasks: vec![task_with("missions", "nikke", "Dailies", Cadence::Daily)],
        events: vec![nikke_event(
            "volt",
            "Banner",
            EventType::Event,
            now() - MIN,
            utc("2026-11-18T19:59:00Z"),
        )],
        ..plan_state(true)
    };
    let plan = today_steps(&s, now());
    let groups: Vec<_> = plan.groups.iter().map(|group| (group.kind, group.at)).collect();
    assert_eq!(
        groups,
        [
            (GroupKind::Evening, utc("2026-11-18T23:00:00Z")),
            (GroupKind::Reset, utc("2026-11-18T20:00:00Z"))
        ]
    );
}

#[test]
fn puts_a_full_bar_first_due_now() {
    let full = bar("resin", "genshin", 200.0, 200.0);
    let plan = today_steps(
        &AppState {
            resources: vec![full.0],
            snapshots: vec![full.1],
            ..plan_state(true)
        },
        now(),
    );
    assert_eq!(plan.groups[0].kind, GroupKind::Hour);
    let first = &plan.groups[0].steps[0];
    assert!(first.energy().is_some_and(|energy| energy.full));
    assert_eq!((first.at, first.act_by), (now(), now()));
}

#[test]
fn collapses_finished_steps_and_counts_them_toward_the_total() {
    let commissions = task_with("commissions", "genshin", "Dailies", Cadence::Daily);
    let period_key = task_period_key(&ResetRules::from(&genshin()), &commissions, now());
    let done = Completion {
        id: completion_id("commissions", &period_key),
        task_id: "commissions".into(),
        period_key,
        done: true,
        count_done: None,
        deleted: false,
    };
    let s = AppState {
        tasks: vec![commissions, task_with("other", "genshin", "Other", Cadence::Daily)],
        completions: vec![done],
        ..plan_state(true)
    };
    let plan = today_steps(&s, now());
    assert_eq!(
        plan.done.iter().map(|step| step.key.as_str()).collect::<Vec<_>>(),
        ["task:commissions"]
    );
    assert_eq!((plan.open, plan.total), (1, 2));
}

#[test]
fn merges_events_of_one_game_ending_together_into_one_step() {
    let ends = utc("2026-11-18T19:59:00Z");
    let mut events: Vec<GameEvent> = (0..9)
        .map(|index| GameEvent {
            pinned: index == 4,
            ..nikke_event(
                &format!("nikke-{index}"),
                &if index == 4 {
                    "VOLT TRIP".to_owned()
                } else {
                    format!("Event {index}")
                },
                EventType::Event,
                now() - DAY,
                ends + index as f64 * MIN,
            )
        })
        .collect();
    events.push(nikke_event("banner", "Banner", EventType::Banner, now() - MIN, ends));
    events.push(nikke_event(
        "next-week",
        "Long run",
        EventType::Event,
        now() - MIN,
        now() + 3.0 * DAY,
    ));
    events.push(GameEvent {
        done: true,
        ..nikke_event("finished", "Banner", EventType::Event, now() - MIN, ends)
    });
    let plan = today_steps(
        &AppState {
            events,
            ..plan_state(true)
        },
        now(),
    );
    // The first to end leads; the banner and the finished one are not part of it.
    let all = steps(&plan);
    assert_eq!(all.len(), 1);
    assert_eq!(
        (all[0].key.as_str(), all[0].event().map(|step| step.more)),
        ("event:nikke-0", Some(8))
    );
    assert_eq!(
        plan.done.iter().map(|step| step.key.as_str()).collect::<Vec<_>>(),
        ["event:finished"]
    );
    assert_eq!(
        plan.week
            .iter()
            .map(|item| (item.kind, item.name.as_str()))
            .collect::<Vec<_>>(),
        [(WeekKind::Event, "Long run")]
    );
}

#[test]
fn leads_a_merged_event_step_with_the_pinned_one_on_a_tie() {
    let end = now() + 5.0 * HOUR;
    let events = ["Alpha", "VOLT TRIP", "Zeta"]
        .iter()
        .enumerate()
        .map(|(index, name)| GameEvent {
            pinned: index == 1,
            ..nikke_event(&format!("e{index}"), name, EventType::Event, now() - MIN, end)
        })
        .collect();
    let plan = today_steps(
        &AppState {
            events,
            ..plan_state(true)
        },
        now(),
    );
    let step = &plan.groups[0].steps[0];
    assert_eq!(
        (step.key.as_str(), step.event().map(|event| event.more)),
        ("event:e1", Some(2))
    );
}

#[test]
fn keeps_weeklies_due_within_the_day_and_lists_the_rest_of_the_week() {
    // Monday 03:00 is the next weekly reset: four days away.
    let s = AppState {
        games: vec![
            genshin(),
            Game {
                daily_reset_hour: 3,
                weekly_reset_day: 4,
                ..crumble()
            },
        ],
        tasks: vec![
            task_with("boss", "genshin", "Weekly bosses", Cadence::Weekly),
            task_with("domain", "genshin", "Domain", Cadence::Weekly),
            task_with("guild", "crumble", "Guild", Cadence::Weekly),
        ],
        ..plan_state(true)
    };
    let plan = today_steps(&s, now());
    assert_eq!(keys(&plan), ["task:guild"]);
    let week: Vec<_> = plan
        .week
        .iter()
        .map(|item| (item.kind, item.game_id.as_str(), item.left))
        .collect();
    assert_eq!(week, [(WeekKind::Weekly, "genshin", 2)]);
}

#[test]
fn lists_a_cap_more_than_a_day_away_for_the_week() {
    let slow = bar("slow", "genshin", 0.0, 400.0); // 53h to fill
    let plan = today_steps(
        &AppState {
            resources: vec![slow.0],
            snapshots: vec![slow.1],
            ..plan_state(true)
        },
        now(),
    );
    assert!(plan.groups.is_empty());
    let week: Vec<_> = plan.week.iter().map(|item| (item.kind, item.name.as_str())).collect();
    assert_eq!(week, [(WeekKind::Cap, "slow energy")]);
}

#[test]
fn leaves_out_paused_games_and_tasks_hidden_from_the_card() {
    let hidden = vec![GameLayoutItem {
        id: "task:hidden".into(),
        hidden: true,
    }];
    let s = AppState {
        games: vec![
            Game {
                card_layout: Some(hidden),
                ..genshin()
            },
            Game {
                paused: true,
                ..crumble()
            },
        ],
        tasks: vec![
            task_with("hidden", "genshin", "Dailies", Cadence::Daily),
            task_with("shown", "genshin", "Dailies", Cadence::Daily),
            task_with("paused", "crumble", "Dailies", Cadence::Daily),
        ],
        ..plan_state(true)
    };
    assert_eq!(keys(&today_steps(&s, now())), ["task:shown"]);
}

#[test]
fn marks_the_strip_once_per_game_and_moment_sharing_near_deadlines() {
    let zzz = bar("battery", "crumble", 200.0 - 82.0, 200.0); // 00:56
    let wuwa = bar("plates", "nikke", 200.0 - 79.0, 200.0); // 00:32
    let s = AppState {
        resources: vec![zzz.0, wuwa.0],
        snapshots: vec![zzz.1, wuwa.1],
        tasks: vec![
            task_with("a", "genshin", "Dailies", Cadence::Daily),
            task_with("b", "genshin", "B", Cadence::Daily),
        ],
        ..plan_state(true)
    };
    let plan = today_steps(&s, now());
    assert_eq!(
        plan.marks,
        [
            TodayMark {
                at: now() + 632.0 * MIN,
                game_ids: vec!["nikke".into(), "crumble".into()],
                kinds: vec![MarkKind::Cap]
            },
            TodayMark {
                at: utc("2026-11-19T03:00:00Z"),
                game_ids: vec!["genshin".into()],
                kinds: vec![MarkKind::Reset]
            },
        ]
    );
}

#[test]
fn lists_every_other_bar_of_an_active_game_never_as_a_step() {
    let resin = bar("resin", "genshin", 149.0, 200.0); // caps within the day: a step
    let slow = bar("slow", "crumble", 10.0, 200.0); // caps after a day
    let unread = Resource {
        id: "unread".into(),
        game_id: "nikke".into(),
        name: "unread energy".into(),
        ..resource()
    };
    let paused = Game {
        paused: true,
        ..game_with("paused", "Paused", "UTC", 4, 3.0)
    };
    let paused_bar = Resource {
        id: "pausedbar".into(),
        game_id: "paused".into(),
        cap: 100.0,
        ..resource()
    };
    let s = AppState {
        games: vec![genshin(), crumble(), nikke(), paused],
        resources: vec![resin.0, slow.0, unread, paused_bar],
        snapshots: vec![resin.1, slow.1],
        ..plan_state(true)
    };
    let plan = today_steps(&s, now());
    let others: Vec<_> = plan
        .other_bars
        .iter()
        .map(|step| {
            let energy = step.energy().expect("an energy step");
            (step.key.as_str(), energy.unmeasured, energy.value)
        })
        .collect();
    assert_eq!(others, [("energy:slow", false, 10.0), ("energy:unread", true, 0.0)]);
    assert_eq!(plan.other_bars[0].at, now() + 190.0 * 8.0 * MIN);
    assert!(plan.other_bars[1].at > now() + 24.0 * 60.0 * MIN);
    assert_eq!((plan.open, plan.total, plan.marks.len()), (1, 1, 1));
}

#[test]
fn leaves_a_bar_hidden_on_the_card_out_of_the_other_bars() {
    let slow = bar("slow", "crumble", 10.0, 200.0);
    let hidden = vec![GameLayoutItem {
        id: "resource:slow".into(),
        hidden: true,
    }];
    let s = AppState {
        games: vec![Game {
            card_layout: Some(hidden),
            ..crumble()
        }],
        resources: vec![slow.0],
        snapshots: vec![slow.1],
        ..plan_state(true)
    };
    assert!(today_steps(&s, now()).other_bars.is_empty());
}

#[test]
fn carries_the_bank_on_the_energy_step() {
    let resin = Resource {
        id: "resin".into(),
        game_id: "genshin".into(),
        name: "Original Resin".into(),
        ..resource()
    };
    let condensed = Resource {
        id: "condensed".into(),
        game_id: "genshin".into(),
        name: "Condensed Resin".into(),
        cap: 5.0,
        regen_minutes: 0.0,
        kind: Some(memoria_core::types::ResourceKind::Counter),
        sort: 1.0,
        ..resource()
    };
    let s = AppState {
        games: vec![genshin()],
        resources: vec![resin, condensed],
        snapshots: vec![
            Snapshot {
                id: "s1".into(),
                resource_id: "resin".into(),
                ..snapshot(190.0, now())
            },
            Snapshot {
                id: "s2".into(),
                resource_id: "condensed".into(),
                ..snapshot(5.0, now())
            },
        ],
        ..empty_state()
    };
    let plan = today_steps(&s, now());
    let energy = steps(&plan)[0].energy().expect("an energy step");
    let bank = energy.bank.as_ref().expect("a bank");
    assert_eq!(
        (energy.resource_id.as_str(), bank.value, bank.full),
        ("resin", Some(5.0), true)
    );
}

#[test]
fn orders_steps_deterministically_whatever_the_input_order() {
    let resin = bar("resin", "genshin", 149.0, 200.0);
    let night = bar("night", "crumble", 118.0, 200.0);
    let tasks = vec![
        task_with("b", "genshin", "b", Cadence::Daily),
        task_with("a", "genshin", "a", Cadence::Daily),
        task_with("c", "crumble", "c", Cadence::Daily),
        task_with("d", "nikke", "d", Cadence::Daily),
    ];
    let forward = AppState {
        resources: vec![resin.0.clone(), night.0.clone()],
        snapshots: vec![resin.1.clone(), night.1.clone()],
        tasks: tasks.clone(),
        ..plan_state(true)
    };
    let mut backward = forward.clone();
    backward.games.reverse();
    backward.resources.reverse();
    backward.snapshots.reverse();
    backward.tasks.reverse();
    assert_eq!(today_steps(&forward, now()), today_steps(&backward, now()));
}

mod play_day {
    use super::*;

    const TZ: &str = "Europe/Warsaw";

    // 04:00 on Tuesday 24 November in Warsaw (UTC+1).
    fn tuesday_4am() -> f64 {
        utc("2026-11-24T03:00:00Z")
    }
    fn monday_noon() -> f64 {
        utc("2026-11-23T11:00:00Z")
    }
    fn tuesday_midnight() -> f64 {
        utc("2026-11-23T23:00:00Z")
    }

    fn day_of(end: f64, now: f64) -> String {
        last_play_day(end, now, TZ, MORNING_MINUTES)
            .expect("a valid day")
            .iso_date()
    }

    #[test]
    fn counts_an_end_in_the_small_hours_as_the_night_before() {
        assert!(ends_overnight(tuesday_4am(), TZ, MORNING_MINUTES));
        assert_eq!(play_end(tuesday_4am(), TZ, MORNING_MINUTES), tuesday_midnight());
        assert_eq!(day_of(tuesday_4am(), monday_noon()), "2026-11-23");
    }

    #[test]
    fn leaves_a_daytime_end_and_one_at_midnight_on_their_own_day() {
        let afternoon = utc("2026-11-24T15:59:00Z");
        assert!(!ends_overnight(afternoon, TZ, MORNING_MINUTES));
        assert_eq!(play_end(afternoon, TZ, MORNING_MINUTES), afternoon);
        assert!(!ends_overnight(tuesday_midnight(), TZ, MORNING_MINUTES));
        assert_eq!(day_of(tuesday_midnight(), monday_noon()), "2026-11-23");
    }

    #[test]
    fn starts_the_day_when_quiet_hours_end_or_at_nine_without_them() {
        let base = Settings {
            local_tz: TZ.into(),
            ..Settings::default()
        };
        assert_eq!(morning_of(&base), MORNING_MINUTES);
        let night = Settings {
            quiet_start: Some(23 * 60),
            quiet_end: Some(3 * 60),
            ..base.clone()
        };
        assert_eq!(morning_of(&night), 180);
        // A quiet stretch ending in the afternoon is no morning.
        let day = Settings {
            quiet_start: Some(9 * 60),
            quiet_end: Some(17 * 60),
            ..base
        };
        assert_eq!(morning_of(&day), MORNING_MINUTES);
        assert!(!ends_overnight(tuesday_4am(), TZ, 180));
    }

    #[test]
    fn shows_the_real_end_to_a_player_still_up_past_midnight() {
        let late = utc("2026-11-24T00:30:00Z");
        assert_eq!(
            shown_end(tuesday_4am(), monday_noon(), TZ, MORNING_MINUTES),
            tuesday_midnight()
        );
        assert_eq!(shown_end(tuesday_4am(), late, TZ, MORNING_MINUTES), tuesday_4am());
        assert_eq!(day_of(tuesday_4am(), late), "2026-11-24");
    }

    #[test]
    fn never_names_a_day_before_today_or_an_unknown_zone() {
        assert_eq!(day_of(monday_noon() - 3.0 * DAY, monday_noon()), "2026-11-23");
        assert!(!ends_overnight(tuesday_4am(), "Mars/Base", MORNING_MINUTES));
        assert!(last_play_day(tuesday_4am(), monday_noon(), "Mars/Base", MORNING_MINUTES).is_none());
    }

    #[test]
    fn asks_for_an_overnight_event_on_today_by_midnight() {
        let s = AppState {
            games: vec![game_with("nikke", "NIKKE", "UTC", 20, 0.0)],
            events: vec![nikke_event(
                "volt",
                "Banner",
                EventType::Event,
                monday_noon() - 1.0,
                tuesday_4am(),
            )],
            settings: Settings {
                local_tz: TZ.into(),
                ..Settings::default()
            },
            ..empty_state()
        };
        let plan = today_steps(&s, monday_noon());
        let step = steps(&plan)
            .into_iter()
            .find(|step| step.event().is_some())
            .expect("an event step");
        assert_eq!((step.at, step.act_by), (tuesday_4am(), tuesday_midnight()));
    }
}

mod quiet_hours {
    use super::*;

    fn warsaw(start: i64, end: i64) -> Settings {
        Settings {
            quiet_start: Some(start),
            quiet_end: Some(end),
            local_tz: "Europe/Warsaw".into(),
            ..Settings::default()
        }
    }

    #[test]
    fn finds_the_window_across_midnight_and_none_outside_it() {
        let night = warsaw(23 * 60, 7 * 60);
        // 02:00 Warsaw on 19 November: inside the window that opened at 23:00 the day before.
        let window = quiet_window_at(&night, utc("2026-11-19T01:00:00Z"));
        assert_eq!(
            window,
            Some(QuietWindow {
                start: utc("2026-11-18T22:00:00Z"),
                end: utc("2026-11-19T06:00:00Z")
            })
        );
        assert_eq!(quiet_window_at(&night, utc("2026-11-19T12:00:00Z")), None);
        assert_eq!(
            quiet_window_at(&warsaw(60, 60), utc("2026-11-19T00:30:00Z")),
            None,
            "equal ends mean none"
        );
    }

    #[test]
    fn opens_the_next_window_after_now() {
        let night = warsaw(23 * 60, 7 * 60);
        let next = next_quiet_window(&night, utc("2026-11-19T01:00:00Z")).expect("a window");
        assert_eq!(next.start, utc("2026-11-19T22:00:00Z"));
        assert_eq!(next_quiet_window(&Settings::default(), 0.0), None);
    }

    #[test]
    fn keeps_a_window_eight_real_hours_long_over_a_dst_change() {
        // Warsaw falls back at 03:00 on 25 October 2026: the night is still 8 hours.
        let night = warsaw(23 * 60, 7 * 60);
        let window = quiet_window_at(&night, utc("2026-10-25T03:00:00Z")).expect("a window");
        assert_eq!(window.start, utc("2026-10-24T21:00:00Z"));
        assert_eq!(window.end - window.start, 8.0 * HOUR);
    }

    #[test]
    fn moves_a_deadline_in_quiet_hours_to_their_start_until_they_begin() {
        let night = warsaw(23 * 60, 7 * 60);
        let cap = utc("2026-11-19T01:00:00Z");
        assert_eq!(
            act_by(&night, cap, utc("2026-11-18T12:00:00Z")),
            utc("2026-11-18T22:00:00Z")
        );
        assert_eq!(
            act_by(&night, cap, utc("2026-11-18T23:00:00Z")),
            cap,
            "already inside: the real deadline"
        );
        assert_eq!(act_by(&Settings::default(), cap, 0.0), cap);
    }

    #[test]
    fn credits_an_overnight_no_alarm_window_to_the_day_it_starts() {
        let friday_night = AlarmFreeWindow {
            id: "w".into(),
            label: "Sleep".into(),
            start: 23 * 60,
            end: 7 * 60,
            days: vec![5],
        };
        let settings = Settings {
            alarm_free_windows: Some(vec![friday_night]),
            ..Settings::default()
        };
        // 2026-11-20 is a Friday.
        assert!(alarm_free_window_at(&settings, utc("2026-11-20T23:30:00Z")).is_some());
        assert!(alarm_free_window_at(&settings, utc("2026-11-21T06:59:00Z")).is_some());
        assert!(alarm_free_window_at(&settings, utc("2026-11-21T07:00:00Z")).is_none());
        assert!(
            alarm_free_window_at(&settings, utc("2026-11-19T23:30:00Z")).is_none(),
            "Thursday is not covered"
        );
    }
}

mod badges {
    use super::*;

    #[test]
    fn tones_a_full_bar_danger_and_others_by_time_left() {
        let full = bar("resin", "genshin", 200.0, 200.0);
        let filling = bar("night", "crumble", 200.0 - 82.0, 200.0);
        let s = AppState {
            resources: vec![full.0, filling.0],
            snapshots: vec![full.1, filling.1],
            tasks: vec![task_with("blessing", "crumble", "Sweet Blessing", Cadence::Daily)],
            ..plan_state(true)
        };
        let plan = today_steps(&s, now());
        let settings = &s.settings;
        let tones: Vec<_> = plan
            .groups
            .iter()
            .flat_map(|group| {
                group
                    .steps
                    .iter()
                    .map(|step| (step.key.as_str(), step_tone(step, group, settings, now())))
            })
            .collect();
        assert_eq!(
            tones,
            [
                ("energy:resin", StepTone::Danger),
                ("task:blessing", StepTone::Rose),
                ("energy:night", StepTone::Warn)
            ]
        );
        let group_tones: Vec<_> = plan.groups.iter().map(group_tone).collect();
        assert_eq!(group_tones, [StepTone::Rose, StepTone::Warn]);
    }

    #[test]
    fn names_cadences_and_lists_names() {
        assert_eq!(
            (cadence_noun(Cadence::Daily, 1), cadence_noun(Cadence::Daily, 2)),
            ("daily", "dailies")
        );
        assert_eq!(cadence_noun(Cadence::Custom, 3), "cycles");
        assert_eq!(list_names(&[]), "");
        assert_eq!(list_names(&["Genshin"]), "Genshin");
        assert_eq!(list_names(&["Genshin", "ZZZ", "HSR"]), "Genshin, ZZZ and HSR");
    }
}
