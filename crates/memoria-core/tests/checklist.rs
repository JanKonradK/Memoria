//! Checklist and urgency: `shared/test/checklist.test.ts` and `urgency.test.ts`.

mod common;

use common::{HOUR, event, game, resource, snapshot, state, task, utc};
use memoria_core::checklist::{ChecklistItem, build_checklist_index, checklist_for, completion_id};
use memoria_core::periods::{ResetRules, task_period_key};
use memoria_core::types::{
    AppState, Cadence, Completion, EventType, Game, GameEvent, Resource, Snapshot, Task, TaskMode,
};
use memoria_core::urgency::{ActionKind, build_urgency_context, game_actions, urgency_order};

fn now() -> f64 {
    utc("2026-07-13T12:00:00Z")
}

fn items(s: &AppState) -> Vec<ChecklistItem> {
    checklist_for(&s.games[0], now(), &build_checklist_index(s))
}

fn with(tasks: Vec<Task>, events: Vec<GameEvent>) -> AppState {
    AppState {
        games: vec![game()],
        tasks,
        events,
        ..state()
    }
}

fn completion(task: &Task, done: bool, count_done: Option<f64>) -> Completion {
    let period_key = task_period_key(&ResetRules::from(&game()), task, now());
    Completion {
        id: completion_id(&task.id, &period_key),
        task_id: task.id.clone(),
        period_key,
        done,
        count_done,
        deleted: false,
    }
}

fn cycle(id: &str, name: &str, start: f64, end: f64) -> GameEvent {
    GameEvent {
        id: id.into(),
        name: name.into(),
        kind: EventType::Cycle,
        start,
        end,
        ..event()
    }
}

#[test]
fn lists_open_tasks_with_their_period_key_and_completion() {
    let daily = Task {
        id: "daily".into(),
        ..task()
    };
    let done = completion(&daily, true, None);
    let period_key = done.period_key.clone();
    let list = items(&AppState {
        completions: vec![done],
        ..with(vec![daily], vec![])
    });
    assert_eq!(list.len(), 1);
    assert_eq!(
        (list[0].name.as_str(), list[0].done, list[0].period_key.as_str()),
        ("Dailies", true, period_key.as_str())
    );
}

#[test]
fn never_turns_events_into_items_and_skips_deleted_tasks() {
    let touch = GameEvent {
        daily_touch: true,
        start: now() - 60_000.0,
        end: now() + HOUR,
        ..event()
    };
    assert!(items(&with(vec![], vec![touch.clone()])).is_empty());
    let gone = Task {
        deleted: true,
        ..task()
    };
    assert!(items(&with(vec![gone], vec![GameEvent { done: true, ..touch }])).is_empty());
}

#[test]
fn tracks_count_progress_against_the_current_target() {
    let bosses = Task {
        id: "wb".into(),
        name: "Weekly Bosses ×3".into(),
        cadence: Cadence::Weekly,
        mode: Some(TaskMode::Count),
        count_target: Some(3.0),
        ..task()
    };
    let partial = items(&AppState {
        completions: vec![completion(&bosses, false, Some(2.0))],
        ..with(vec![bosses.clone()], vec![])
    });
    let item = &partial[0];
    assert_eq!(
        (item.count_done, item.count_target, item.done, item.mode),
        (2.0, 3.0, false, TaskMode::Count)
    );
    let full = items(&AppState {
        completions: vec![completion(&bosses, false, Some(3.0))],
        ..with(vec![bosses.clone()], vec![])
    });
    assert!(full[0].done);

    // Recorded progress beats a stale flag once the target is edited.
    let recorded = vec![completion(&bosses, true, Some(3.0))];
    let raised = Task {
        count_target: Some(5.0),
        ..bosses.clone()
    };
    let item = &items(&AppState {
        completions: recorded.clone(),
        ..with(vec![raised], vec![])
    })[0];
    assert_eq!((item.count_done, item.count_target, item.done), (3.0, 5.0, false));
    let lowered = Task {
        count_target: Some(2.0),
        ..bosses.clone()
    };
    assert!(
        items(&AppState {
            completions: recorded,
            ..with(vec![lowered], vec![])
        })[0]
            .done
    );
    // A legacy checkbox completion still counts after the switch to counter mode.
    assert!(
        items(&AppState {
            completions: vec![completion(&bosses, true, None)],
            ..with(vec![bosses], vec![])
        })[0]
            .done
    );
}

#[test]
fn reads_the_count_target_from_a_name_without_one() {
    let bosses = Task {
        name: "Weekly Bosses ×3".into(),
        mode: Some(TaskMode::Count),
        ..task()
    };
    assert_eq!(items(&with(vec![bosses], vec![]))[0].count_target, 3.0);
}

mod timeline_cycles {
    use super::*;

    fn hazard() -> Task {
        Task {
            id: "cyc".into(),
            name: "ToA Hazard Zone cycle".into(),
            cadence: Cadence::Custom,
            interval_days: 28.0,
            ..task()
        }
    }

    fn only(tasks: Vec<Task>, events: Vec<GameEvent>) -> ChecklistItem {
        let mut list = items(&with(tasks, events));
        assert_eq!(list.len(), 1);
        list.remove(0)
    }

    #[test]
    fn follows_the_active_matching_window() {
        let item = only(
            vec![hazard()],
            vec![cycle("w1", "Hazard Zone 2.6", now() - 1000.0, now() + 5000.0)],
        );
        assert_eq!((item.period_key.as_str(), item.reset_at), ("win:w1", now() + 5000.0));
    }

    #[test]
    fn hides_the_task_between_windows() {
        let past = cycle("w0", "Hazard Zone 2.5", now() - 9000.0, now() - 1000.0);
        let next = cycle("wN", "Hazard Zone 2.6", now() + 5000.0, now() + 9000.0);
        assert!(items(&with(vec![hazard()], vec![past, next])).is_empty());
    }

    #[test]
    fn falls_back_to_the_interval_when_windows_are_past_degenerate_or_unrelated() {
        let past = cycle("w0", "Hazard Zone 2.5", now() - 9000.0, now() - 1000.0);
        let zero = cycle("wz", "Hazard Zone 2.6", now() + 5000.0, now() + 5000.0);
        assert!(!only(vec![hazard()], vec![past, zero]).period_key.starts_with("win:"));
        let banner = GameEvent {
            id: "e9".into(),
            name: "Character Banner".into(),
            start: now() - 1000.0,
            end: now() + 5000.0,
            ..event()
        };
        let cooldown = Task {
            id: "pt".into(),
            name: "Parametric Transformer".into(),
            cadence: Cadence::Custom,
            interval_days: 7.0,
            ..task()
        };
        assert!(!only(vec![cooldown], vec![banner]).period_key.starts_with("win:"));
    }

    #[test]
    fn matches_short_tokens_as_acronyms() {
        let endgame = Task {
            id: "eg".into(),
            name: "Endgame refresh (MoC/PF/AS/AA)".into(),
            cadence: Cadence::Custom,
            ..task()
        };
        let moc = cycle("moc", "Memory of Chaos 3.5", now() - 1000.0, now() + 5000.0);
        assert_eq!(only(vec![endgame], vec![moc]).period_key, "win:moc");
    }

    #[test]
    fn picks_the_soonest_ending_of_two_overlapping_windows() {
        let late = cycle("wLate", "Hazard Zone 2.7", now() - 100.0, now() + 9000.0);
        let soon = cycle("wSoon", "Hazard Zone 2.6", now() - 100.0, now() + 3000.0);
        let item = only(vec![hazard()], vec![late, soon]);
        assert_eq!((item.period_key.as_str(), item.reset_at), ("win:wSoon", now() + 3000.0));
    }

    #[test]
    fn honors_the_keyword_override_and_the_opt_out() {
        let rerun = GameEvent {
            id: "w2".into(),
            name: "Endgame: Special Rerun".into(),
            start: now() - 1000.0,
            end: now() + 5000.0,
            ..event()
        };
        let keyword = Task {
            id: "kw".into(),
            name: "Totally different name".into(),
            cadence: Cadence::Custom,
            timeline_match: Some("rerun".into()),
            ..task()
        };
        assert_eq!(only(vec![keyword], vec![rerun]).period_key, "win:w2");
        let opt_out = Task {
            timeline_linked: Some(false),
            ..hazard()
        };
        let window = cycle("w3", "Hazard Zone 2.6", now() - 1000.0, now() + 5000.0);
        assert!(!only(vec![opt_out], vec![window]).period_key.starts_with("win:"));
    }
}

#[test]
fn exposes_timer_running_ready_and_done_states() {
    let expedition = Task {
        id: "exp".into(),
        name: "Expeditions (collect + resend)".into(),
        mode: Some(TaskMode::Timer),
        timer_duration_minutes: Some(20.0 * 60.0),
        timer_ends_at: Some(now() + HOUR),
        ..task()
    };
    let running = &items(&with(vec![expedition.clone()], vec![]))[0];
    assert_eq!(
        (running.timer_running, running.timer_ready, running.done, running.mode),
        (true, false, false, TaskMode::Timer)
    );
    // A returned dispatch is work owed, not work done.
    let returned = Task {
        timer_ends_at: Some(now() - 1000.0),
        ..expedition
    };
    let ready = &items(&with(vec![returned.clone()], vec![]))[0];
    assert_eq!(
        (ready.timer_running, ready.timer_ready, ready.done),
        (false, true, false)
    );
    let collected = &items(&AppState {
        completions: vec![completion(&returned, true, None)],
        ..with(vec![returned], vec![])
    })[0];
    assert_eq!((collected.timer_ready, collected.done), (true, true));
}

#[test]
fn gives_a_preset_check_in_task_its_page_and_others_none() {
    let checkin = Task {
        id: "checkin".into(),
        preset_task_key: Some("hsr-hoyolab".into()),
        ..task()
    };
    let plain = Task {
        id: "plain".into(),
        preset_task_key: Some("hsr-daily-training".into()),
        ..task()
    };
    let list = items(&with(vec![checkin, plain], vec![]));
    let link = |id: &str| list.iter().find(|item| item.task_id == id).and_then(|item| item.link);
    assert!(link("checkin").is_some_and(|url| url.starts_with("https://act.hoyolab.com/")));
    assert_eq!(link("plain"), None);
}

#[test]
fn sorts_core_tasks_first_then_by_sort_then_by_name() {
    let tasks = vec![
        Task {
            id: "b".into(),
            name: "beta".into(),
            ..task()
        },
        Task {
            id: "a".into(),
            name: "Alpha".into(),
            ..task()
        },
        Task {
            id: "c".into(),
            name: "Core".into(),
            sort: 5.0,
            core: true,
            ..task()
        },
        Task {
            id: "z".into(),
            name: "aardvark".into(),
            sort: -1.0,
            ..task()
        },
    ];
    let order: Vec<_> = items(&with(tasks, vec![]))
        .into_iter()
        .map(|item| item.task_id)
        .collect();
    assert_eq!(order, ["c", "z", "a", "b"]);
}

mod urgency {
    use super::*;

    fn now() -> f64 {
        utc("2026-07-24T12:00:00Z")
    }

    fn kinds(s: &AppState, game: &Game) -> Vec<ActionKind> {
        game_actions(game, now(), &build_urgency_context(s, now(), None))
            .into_iter()
            .map(|action| action.kind)
            .collect()
    }

    #[test]
    fn orders_game_actions_by_deadline_and_pins_full_energy_to_now() {
        let s = AppState {
            games: vec![game()],
            resources: vec![resource()],
            snapshots: vec![snapshot(200.0, now() - 60_000.0)],
            tasks: vec![task()],
            events: vec![GameEvent {
                start: now() - 60_000.0,
                end: now() + 30_000.0,
                ..event()
            }],
            ..state()
        };
        let actions = game_actions(&s.games[0], now(), &build_urgency_context(&s, now(), None));
        assert_eq!((actions[0].kind, actions[0].at), (ActionKind::EnergyFull, now()));
        assert!(actions.windows(2).all(|pair| pair[0].at <= pair[1].at));
        assert_eq!(actions.len(), 3);
    }

    #[test]
    fn returns_no_actions_for_paused_games_and_sorts_them_last() {
        let s = AppState {
            games: vec![
                Game {
                    id: "paused".into(),
                    paused: true,
                    ..game()
                },
                Game {
                    id: "active".into(),
                    sort: 5.0,
                    ..game()
                },
            ],
            ..state()
        };
        let order = urgency_order(&s, now(), &build_urgency_context(&s, now(), None));
        assert_eq!(
            order.iter().map(|entry| entry.game.id.as_str()).collect::<Vec<_>>(),
            ["active", "paused"]
        );
        assert!(order[1].actions.is_empty());
    }

    #[test]
    fn breaks_equal_deadline_ties_by_game_sort() {
        let s = AppState {
            games: vec![
                Game {
                    id: "later-sort".into(),
                    sort: 9.0,
                    ..game()
                },
                Game {
                    id: "earlier-sort".into(),
                    sort: 2.0,
                    ..game()
                },
            ],
            ..state()
        };
        let order = urgency_order(&s, now(), &build_urgency_context(&s, now(), None));
        assert_eq!(
            order.iter().map(|entry| entry.game.id.as_str()).collect::<Vec<_>>(),
            ["earlier-sort", "later-sort"]
        );
    }

    #[test]
    fn keeps_another_accounts_capped_resource_out_of_this_games_actions() {
        let s = AppState {
            games: vec![
                Game {
                    id: "mine".into(),
                    ..game()
                },
                Game {
                    id: "theirs".into(),
                    ..game()
                },
            ],
            resources: vec![
                Resource {
                    id: "mine-resin".into(),
                    game_id: "mine".into(),
                    ..resource()
                },
                Resource {
                    id: "theirs-resin".into(),
                    game_id: "theirs".into(),
                    ..resource()
                },
            ],
            snapshots: vec![
                Snapshot {
                    id: "sm".into(),
                    resource_id: "mine-resin".into(),
                    ..snapshot(10.0, now())
                },
                Snapshot {
                    id: "st".into(),
                    resource_id: "theirs-resin".into(),
                    ..snapshot(200.0, now())
                },
            ],
            ..state()
        };
        assert_eq!(kinds(&s, &s.games[0]), [ActionKind::EnergySoon]);
        assert_eq!(kinds(&s, &s.games[1]), [ActionKind::EnergyFull]);
    }

    #[test]
    fn excludes_silent_and_finished_events_until_reopened() {
        let mut s = AppState {
            games: vec![game()],
            resources: vec![resource()],
            snapshots: vec![snapshot(199.0, now())],
            tasks: vec![Task {
                cadence: Cadence::Weekly,
                ..task()
            }],
            events: vec![
                GameEvent {
                    id: "silent".into(),
                    start: now() - 1.0,
                    end: now() + 1000.0,
                    notify: false,
                    ..event()
                },
                GameEvent {
                    id: "loud".into(),
                    start: now() - 1.0,
                    end: now() + 2000.0,
                    ..event()
                },
            ],
            ..state()
        };
        let actions = game_actions(&s.games[0], now(), &build_urgency_context(&s, now(), None));
        assert!(actions.iter().any(|action| action.label == "Banner ends"));
        assert_eq!(
            actions.iter().filter(|action| action.kind == ActionKind::Event).count(),
            1
        );

        s.resources.clear();
        s.tasks.clear();
        s.events = vec![GameEvent {
            start: now() - 1.0,
            end: now() + 1000.0,
            done: true,
            ..event()
        }];
        assert!(kinds(&s, &s.games[0]).is_empty());
        let ctx = build_urgency_context(&s, now(), None);
        assert_eq!(urgency_order(&s, now(), &ctx)[0].next, None);
        s.events[0].done = false;
        assert_eq!(kinds(&s, &s.games[0]), [ActionKind::Event]);
    }

    #[test]
    fn builds_a_checklist_for_a_requested_game_outside_the_state() {
        let s = AppState {
            tasks: vec![task()],
            ..state()
        };
        let outsider = game();
        let ctx = build_urgency_context(&s, now(), Some(&outsider));
        assert_eq!(
            game_actions(&outsider, now(), &ctx)
                .iter()
                .map(|action| action.kind)
                .collect::<Vec<_>>(),
            [ActionKind::Daily]
        );
    }
}
