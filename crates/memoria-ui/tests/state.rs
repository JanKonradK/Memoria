mod common;

use std::cell::RefCell;
use std::rc::Rc;

use common::Harness;
use memoria_ui::model::{QuietHours, StepKind};
use memoria_ui::state::{
    BacklogFilter, CalendarMode, Choice, DEFAULT_WIDGETS, Detail, GameTab, MAX_TOASTS, NavLayout, TimeBudget,
    ToastTone, TodayPace, TodayViewMode, TodayWidget,
};
use memoria_ui::views::backlog::backlog_groups;
use memoria_ui::views::calendar::visible_events;
use memoria_ui::views::today::{options_summary, visible_plan};
use memoria_ui::{
    ActionsHandle, DEMO_NOW, DemoDataset, Dispatch, Intent, LookId, MemoriaActions, PaletteId, Snapshot, Tab, Theme,
    ThemeMode, UiAction, UiState,
};

fn full() -> Snapshot {
    DemoDataset::Full.snapshot(DEMO_NOW)
}

fn energy(data: &Snapshot, id: &str) -> Option<u32> {
    data.energy(id).and_then(|(_, bar)| bar.value)
}

// ── UiState reducer ───────────────────────────────────────────────────────

#[test]
fn look_theme_and_palette_switches_are_persisted_preferences() {
    let mut ui = UiState::default();
    assert!(ui.apply(UiAction::SetLook(LookId::Arcade)));
    assert!(ui.apply(UiAction::SetTheme(ThemeMode::Light)));
    assert!(ui.apply(UiAction::SetPalette(PaletteId::RosePineMoon)));
    assert!(ui.apply(UiAction::SetDetail(Detail::Minimal)));
    assert!(ui.apply(UiAction::SetNav(NavLayout::Dock)));
    assert_eq!(ui.look, LookId::Arcade);
    assert_eq!(ui.theme.resolve(Theme::Dark), Theme::Light);
    assert_eq!(ui.palette, PaletteId::RosePineMoon);
    // Setting the same value again changes nothing to persist.
    assert!(!ui.apply(UiAction::SetLook(LookId::Arcade)));
}

#[test]
fn session_only_changes_are_not_persisted() {
    let mut ui = UiState::default();
    assert!(!ui.apply(UiAction::OpenTodayOptions));
    assert!(ui.today.open);
    assert!(!ui.apply(UiAction::ToggleWidgetsOpen));
    assert!(!ui.apply(UiAction::BeginEnergyEdit("hsr-tp".into())));
    assert_eq!(ui.editing_energy.as_deref(), Some("hsr-tp"));
    assert!(!ui.apply(UiAction::PushToast(ToastTone::Info, "Hi".into())));
    assert!(!ui.apply(UiAction::ToggleBacklogProgressOpen));
    let saved = ui.persisted();
    assert!(!saved.today.open && !saved.today.widgets_open && !saved.backlog.progress_open);
    assert!(saved.editing_energy.is_none() && saved.toasts.is_empty());
}

#[test]
fn tab_change_closes_the_sheet_and_any_edit() {
    let mut ui = UiState::default();
    ui.apply(UiAction::OpenTodayOptions);
    ui.apply(UiAction::BeginEnergyEdit("gi-resin".into()));
    ui.apply(UiAction::SetTab(Tab::Calendar));
    assert_eq!(ui.tab, Tab::Calendar);
    assert!(!ui.today.open);
    assert!(ui.editing_energy.is_none());
}

#[test]
fn open_game_switches_to_its_detail() {
    let mut ui = UiState::default();
    ui.apply(UiAction::OpenGame("zzz".into()));
    ui.apply(UiAction::SetGameTab(GameTab::Achievements));
    assert_eq!(ui.tab, Tab::Games);
    assert_eq!(ui.games.selected.as_deref(), Some("zzz"));
    assert_eq!(ui.games.tab, GameTab::Achievements);
    ui.apply(UiAction::CloseGame);
    assert!(ui.games.selected.is_none());
}

#[test]
fn today_options_reducers() {
    let mut ui = UiState::default();
    ui.apply(UiAction::SetTodayView(TodayViewMode::Games));
    ui.apply(UiAction::SetBudget(TimeBudget::Thirty));
    ui.apply(UiAction::SetFocusGame(Some("hsr".into())));
    assert_eq!(ui.today.view, TodayViewMode::Games);
    assert_eq!(ui.today.budget.minutes(), Some(30));
    assert_eq!(ui.today.pace, TodayPace::Focus);
    // Leaving Focus forgets the focused game.
    ui.apply(UiAction::SetPace(TodayPace::Balanced));
    assert!(ui.today.focus_game.is_none());
    ui.apply(UiAction::SetAway(Some(DEMO_NOW + 1)));
    assert!(ui.today.is_away(DEMO_NOW));
    assert!(ui.today.narrows(DEMO_NOW));
}

#[test]
fn widget_toggle_adds_and_removes() {
    let mut ui = UiState::default();
    assert_eq!(ui.today.widgets, DEFAULT_WIDGETS.to_vec());
    ui.apply(UiAction::ToggleWidget(TodayWidget::Codes));
    assert!(!ui.widget_shown(TodayWidget::Codes));
    ui.apply(UiAction::ToggleWidget(TodayWidget::Story));
    assert!(ui.widget_shown(TodayWidget::Story));
}

#[test]
fn scope_and_filters_reducers() {
    let mut ui = UiState::default();
    assert!(ui.apply(UiAction::SetScope(Some("gi".into()))));
    ui.apply(UiAction::SetCalendarMode(CalendarMode::Month));
    ui.apply(UiAction::ToggleCalendarGame("hsr".into()));
    ui.apply(UiAction::ToggleCalendarGame("zzz".into()));
    ui.apply(UiAction::ToggleCalendarGame("zzz".into()));
    assert_eq!(ui.calendar.hidden_games.len(), 1);
    ui.apply(UiAction::ShowAllCalendarGames);
    assert!(ui.calendar.hidden_games.is_empty());
    ui.apply(UiAction::SetBacklogFilter(BacklogFilter::Quests));
    ui.apply(UiAction::SetBacklogQuery("act".into()));
    ui.apply(UiAction::ToggleBacklogExpanded("a".into()));
    assert!(ui.backlog.expanded.contains("a"));
    ui.apply(UiAction::ToggleBacklogExpanded("a".into()));
    assert!(ui.backlog.expanded.is_empty());
}

#[test]
fn toasts_keep_the_newest_few() {
    let mut ui = UiState::default();
    for n in 0..5 {
        ui.apply(UiAction::PushToast(ToastTone::Info, format!("t{n}")));
    }
    assert_eq!(ui.toasts.len(), MAX_TOASTS);
    assert_eq!(ui.toasts[0].text, "t2");
    let id = ui.toasts[0].id;
    ui.apply(UiAction::DismissToast(id));
    assert_eq!(ui.toasts.len(), MAX_TOASTS - 1);
}

#[test]
fn ui_state_round_trips_through_json_without_session_fields() {
    let mut ui = UiState::default();
    ui.apply(UiAction::SetLook(LookId::Hud));
    ui.apply(UiAction::SetPalette(PaletteId::TokyoNightStorm));
    ui.apply(UiAction::OpenTodayOptions);
    ui.apply(UiAction::PushToast(ToastTone::Info, "x".into()));
    let json = serde_json::to_string(&ui).unwrap();
    assert!(json.contains(r#""look":"hud""#));
    assert!(json.contains(r#""palette":"tokyo-night-storm""#));
    let back: UiState = serde_json::from_str(&json).unwrap();
    assert_eq!(back, ui.persisted());
    // Old or partial stored state fills in defaults.
    let partial: UiState = serde_json::from_str(r#"{"look":"paper"}"#).unwrap();
    assert_eq!(partial.look, LookId::Paper);
    assert_eq!(partial.tab, Tab::Today);
}

#[test]
fn choices_round_trip_by_id() {
    for look in LookId::ALL.iter().copied() {
        assert_eq!(LookId::from_id(look.id()), Some(look));
    }
    for palette in PaletteId::ALL.iter().copied() {
        assert_eq!(PaletteId::from_id(palette.id()), Some(palette));
        assert_eq!(palette.variant(Theme::Dark).ground.len(), 6);
    }
    assert_eq!(
        Tab::ALL.iter().map(|tab| tab.label()).collect::<Vec<_>>(),
        ["Calendar", "Games", "Today", "Backlog", "Settings"]
    );
    assert_eq!(LookId::from_id("nope"), None);
}

// ── Snapshot optimistic edits ─────────────────────────────────────────────

#[test]
fn energy_edit_spend_and_full() {
    let mut data = full();
    assert!(data.apply(&Intent::SetEnergy {
        resource_id: "hsr-tp".into(),
        value: 120
    }));
    assert_eq!(energy(&data, "hsr-tp"), Some(120));
    assert!(data.apply(&Intent::SetEnergy {
        resource_id: "hsr-tp".into(),
        value: 999
    }));
    assert_eq!(energy(&data, "hsr-tp"), Some(240), "clamped to cap");
    assert!(data.apply(&Intent::AdjustEnergy {
        resource_id: "hsr-tp".into(),
        delta: -200
    }));
    assert_eq!(energy(&data, "hsr-tp"), Some(40), "spent");
    assert!(data.apply(&Intent::AdjustEnergy {
        resource_id: "hsr-tp".into(),
        delta: -100
    }));
    assert_eq!(energy(&data, "hsr-tp"), Some(0), "never below zero");
    assert!(data.apply(&Intent::FillEnergy {
        resource_id: "hsr-tp".into()
    }));
    assert_eq!(energy(&data, "hsr-tp"), Some(240));
    // An unread bar takes a first reading from +20.
    assert!(data.apply(&Intent::AdjustEnergy {
        resource_id: "zzz-battery".into(),
        delta: 20
    }));
    assert_eq!(energy(&data, "zzz-battery"), Some(20));
    assert!(!data.apply(&Intent::FillEnergy {
        resource_id: "missing".into()
    }));
}

#[test]
fn task_tick_and_step_done() {
    let mut data = full();
    let step = data.steps().find(|step| step.key == "hsr-daily").cloned().unwrap();
    assert!(!data.step_done(&step));
    assert!(data.apply(&Intent::ToggleTask {
        task_id: "hsr-daily".into()
    }));
    assert!(data.step_done(&step));
    assert_eq!(data.plan_progress(), (3, 12));
    assert!(data.apply(&Intent::ToggleTask {
        task_id: "hsr-daily".into()
    }));
    assert!(!data.step_done(&step));
}

#[test]
fn energy_step_is_done_below_its_clear_line() {
    let mut data = full();
    let step = data
        .steps()
        .find(|step| matches!(step.kind, StepKind::Energy { .. }) && step.key == "gi-resin")
        .cloned();
    let step = step.unwrap();
    assert!(!data.step_done(&step));
    data.apply(&Intent::SetEnergy {
        resource_id: "gi-resin".into(),
        value: 40,
    });
    assert!(data.step_done(&step));
}

#[test]
fn backlog_toggle_completes_progress() {
    let mut data = full();
    assert!(data.apply(&Intent::ToggleBacklogItem {
        item_id: "hsr-ach-1".into()
    }));
    let item = data.backlog.iter().find(|item| item.id == "hsr-ach-1").unwrap();
    assert!(item.done);
    assert_eq!(item.progress, Some((5, 5)));
    assert!(data.apply(&Intent::ToggleBacklogItem {
        item_id: "hsr-ach-1".into()
    }));
    assert!(!data.backlog.iter().find(|item| item.id == "hsr-ach-1").unwrap().done);
}

#[test]
fn settings_intents_edit_the_snapshot_and_host_only_ones_do_not() {
    let mut data = full();
    assert!(data.apply(&Intent::SetReminders { enabled: false }));
    assert!(data.apply(&Intent::SetReminderLead { minutes: 60 }));
    assert!(data.apply(&Intent::SetQuietHours {
        enabled: false,
        quiet: QuietHours { start: 60, end: 120 }
    }));
    assert!(data.apply(&Intent::SetRelay { enabled: true }));
    assert!(data.apply(&Intent::ForgetDevice {
        device_id: "tab".into()
    }));
    assert!(!data.apply(&Intent::ForgetDevice {
        device_id: "tab".into()
    }));
    assert!(!data.reminders.enabled && data.reminders.lead_minutes == 60 && data.sync.relay_enabled);
    let before = data.clone();
    assert!(!data.apply(&Intent::StartPairing));
    assert!(!data.apply(&Intent::ExportBackup));
    assert_eq!(data, before);
}

#[test]
fn snapshot_round_trips_through_json() {
    let data = full();
    let json = serde_json::to_string(&data).unwrap();
    let back: Snapshot = serde_json::from_str(&json).unwrap();
    assert_eq!(back, data);
}

// ── View-level narrowing ──────────────────────────────────────────────────

#[test]
fn visible_plan_follows_scope_pace_budget_and_away() {
    let data = full();
    let mut ui = UiState::default();
    let all = visible_plan(&data, &ui);
    assert_eq!(all.open_count(), 10);
    assert_eq!(all.done.len(), 2);

    ui.scope = Some("gi".into());
    assert_eq!(visible_plan(&data, &ui).open_count(), 2);
    ui.scope = None;

    ui.today.pace = TodayPace::Balanced;
    assert_eq!(visible_plan(&data, &ui).open_count(), 9);
    ui.today.pace = TodayPace::Minimum;
    assert_eq!(visible_plan(&data, &ui).open_count(), 4);
    ui.apply(UiAction::SetFocusGame(Some("zzz".into())));
    assert_eq!(visible_plan(&data, &ui).open_count(), 3);
    ui.apply(UiAction::SetPace(TodayPace::Full));

    ui.today.budget = TimeBudget::Fifteen;
    let budgeted = visible_plan(&data, &ui);
    let minutes: u32 = budgeted
        .groups
        .iter()
        .flat_map(|group| &group.steps)
        .map(|step| u32::from(step.minutes))
        .sum();
    assert!(minutes <= 15 && budgeted.open_count() > 0);
    assert_eq!(options_summary(&data, &ui).as_deref(), Some("15m"));
}

#[test]
fn calendar_and_backlog_honour_the_shared_scope() {
    let data = full();
    let mut ui = UiState {
        scope: Some("hsr".into()),
        ..UiState::default()
    };
    assert!(visible_events(&data, &ui).iter().all(|event| event.game_id == "hsr"));
    let groups = backlog_groups(&data, &ui);
    assert_eq!(groups.len(), 1);
    assert_eq!(groups[0].game.id, "hsr");
    ui.scope = None;
    assert_eq!(backlog_groups(&data, &ui).len(), 3);
}

// ── The bridge ────────────────────────────────────────────────────────────

#[derive(Default)]
struct Recorder {
    intents: RefCell<Vec<Intent>>,
    saved: RefCell<Vec<UiState>>,
    answer: RefCell<Option<Dispatch>>,
}

struct Backend(Rc<Recorder>);

impl MemoriaActions for Backend {
    fn dispatch(&self, intent: &Intent) -> Dispatch {
        self.0.intents.borrow_mut().push(intent.clone());
        self.0.answer.borrow_mut().take().unwrap_or(Dispatch::Applied)
    }

    fn ui_changed(&self, state: &UiState) {
        self.0.saved.borrow_mut().push(state.clone());
    }
}

fn harness_with(recorder: &Rc<Recorder>) -> Harness {
    Harness::with(
        UiState::default(),
        DemoDataset::Full,
        ActionsHandle::new(Backend(recorder.clone())),
        Theme::Dark,
    )
}

#[test]
fn intents_reach_the_backend_after_the_optimistic_edit() {
    let recorder = Rc::new(Recorder::default());
    let mut harness = harness_with(&recorder);
    harness.act(|memoria| {
        memoria.dispatch(Intent::FillEnergy {
            resource_id: "gi-resin".into(),
        })
    });
    assert_eq!(
        recorder.intents.borrow().as_slice(),
        [Intent::FillEnergy {
            resource_id: "gi-resin".into()
        }]
    );
    assert_eq!(energy(&harness.data(), "gi-resin"), Some(200));
}

#[test]
fn a_rejected_intent_is_undone_with_an_error_toast() {
    let recorder = Rc::new(Recorder::default());
    *recorder.answer.borrow_mut() = Some(Dispatch::Rejected("Couldn't save".into()));
    let mut harness = harness_with(&recorder);
    harness.act(|memoria| {
        memoria.dispatch(Intent::SetEnergy {
            resource_id: "gi-resin".into(),
            value: 5,
        })
    });
    assert_eq!(energy(&harness.data(), "gi-resin"), Some(148));
    let html = harness.html();
    assert!(html.contains(r#"data-tone="error" role="alert"><span class="toast-text">Couldn&#39;t save</span>"#));
}

#[test]
fn a_replacing_backend_wins_over_the_optimistic_edit() {
    let recorder = Rc::new(Recorder::default());
    let mut authoritative = full();
    authoritative.apply(&Intent::SetEnergy {
        resource_id: "gi-resin".into(),
        value: 77,
    });
    *recorder.answer.borrow_mut() = Some(Dispatch::Replace(Box::new(authoritative)));
    let mut harness = harness_with(&recorder);
    harness.act(|memoria| {
        memoria.dispatch(Intent::FillEnergy {
            resource_id: "gi-resin".into(),
        })
    });
    assert_eq!(energy(&harness.data(), "gi-resin"), Some(77));
    assert!(harness.html().contains(r#"aria-label="Original Resin: 77 of 200""#));
}

#[test]
fn persisted_ui_changes_reach_the_backend_once_each() {
    let recorder = Rc::new(Recorder::default());
    let mut harness = harness_with(&recorder);
    harness.act(|memoria| {
        memoria.ui(UiAction::SetLook(LookId::Glass));
        memoria.ui(UiAction::OpenTodayOptions);
        memoria.ui(UiAction::SetPalette(PaletteId::Gruvbox));
    });
    let saved = recorder.saved.borrow();
    assert_eq!(saved.len(), 2, "opening the sheet is session-only");
    assert_eq!(saved[1].look, LookId::Glass);
    assert_eq!(saved[1].palette, PaletteId::Gruvbox);
    assert!(!saved[1].today.open);
    let html = harness.html();
    assert!(html.contains(r#"data-look="glass""#) && html.contains(r#"data-palette="gruvbox""#));
}
