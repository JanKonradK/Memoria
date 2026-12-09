mod common;

use common::{Harness, count, on, render};
use memoria_ui::model::ConnectorId;
use memoria_ui::state::{
    BacklogFilter, BacklogProgress, CalendarMode, Choice, GameTab, LookId, PaletteId, SettingsSection,
};
use memoria_ui::{Intent, Tab, UiAction, UiState};

fn calendar(mode: CalendarMode) -> UiState {
    let mut ui = on(Tab::Calendar);
    ui.calendar.mode = mode;
    ui
}

fn game(id: &str, tab: GameTab) -> UiState {
    let mut ui = on(Tab::Games);
    ui.games.selected = Some(id.into());
    ui.games.tab = tab;
    ui
}

fn settings(section: SettingsSection) -> UiState {
    let mut ui = on(Tab::Settings);
    ui.settings_section = section;
    ui
}

// ── Calendar ──────────────────────────────────────────────────────────────

#[test]
fn calendar_has_a_mode_switch_and_game_filter_pills() {
    let html = render(calendar(CalendarMode::Soonest));
    assert!(html.contains(r#"<h1 id="calendar-title" tabindex="-1">Calendar</h1>"#));
    assert!(html.contains(r#"role="radiogroup" aria-label="Calendar view""#));
    assert!(html.contains(r#"data-value="soonest" aria-checked="true""#));
    assert!(html.contains(r#"data-value="timeline" aria-checked="false""#));
    assert!(html.contains(r#"<div class="cal-filters" role="group" aria-label="Games shown">"#));
    assert_eq!(count(&html, r#"class="pill cal-filter""#), 4);
    assert!(html.contains(r#"aria-pressed="true">All</button>"#));
}

#[test]
fn soonest_groups_ending_live_and_upcoming_rows() {
    let html = render(calendar(CalendarMode::Soonest));
    let at = |section: &str| html.find(&format!(r#"data-section="{section}""#)).unwrap();
    assert!(at("ending") < at("active") && at("active") < at("upcoming"));
    assert!(html.contains(r#"<h2 id="cal-ending">Ending soon</h2>"#));
    assert!(html.contains(r#"data-phase="ending-soon" data-kind="banner""#));
    assert!(html.contains(r#"<span class="badge" data-kind="banner">Banner</span>"#));
    assert!(html.contains(r#"<span class="pill cal-countdown" data-tone="calm"><b class="numeral">2d 4h</b><span class="cal-countdown-edge"> ends</span></span>"#));
    assert!(html.contains(r#"<b class="numeral">9h</b><span class="cal-countdown-edge"> ends</span>"#));
    assert!(html.contains(r#"<span class="cal-countdown-edge"> starts</span>"#));
    assert!(html.contains(" · 800 Stellar Jade"));
    assert!(html.contains(r#"class="cal-tick" aria-label="Mark Planar Fissure done" aria-pressed="false""#));
}

#[test]
fn hiding_a_game_drops_its_events_and_unpresses_its_pill() {
    let mut ui = calendar(CalendarMode::Soonest);
    ui.apply(UiAction::ToggleCalendarGame("hsr".into()));
    let html = render(ui);
    assert!(!html.contains("Firefly rerun"));
    assert!(html.contains("Lantern Rite"));
    assert!(html.contains(r#"class="pill cal-filter" style="--pill-tint: #8c7cf0" aria-pressed="false""#));
    assert!(html.contains(r#"aria-pressed="false">All</button>"#));
}

#[test]
fn timeline_draws_bars_in_the_window() {
    let html = render(calendar(CalendarMode::Timeline));
    assert!(html.contains(r#"class="cal-timeline" style="--now: 0.0"#));
    assert!(html.contains(r#"class="cal-lanes""#));
    assert!(html.contains(r#"<span class="cal-lane-name">Lantern Rite</span>"#));
    assert!(html.contains("--from: "));
    assert!(html.contains(r#"<span class="cal-now" aria-hidden="true"></span>"#));
}

#[test]
fn month_is_a_grid_of_days_with_today_marked() {
    let html = render(calendar(CalendarMode::Month));
    assert!(html.contains(r#"<div class="cal-month" aria-label="Dec 2026" role="group">"#));
    assert_eq!(count(&html, r#"class="cal-day""#), 31);
    assert!(html.contains(r#"class="cal-day" data-today="true" aria-label="Tue 8 Dec: "#));
    assert!(html.contains(r#"<ol class="cal-days" style="--lead: 1">"#));
}

#[test]
fn ticking_an_event_marks_it_done() {
    let mut harness = Harness::new(calendar(CalendarMode::Soonest));
    harness.act(|memoria| {
        memoria.dispatch(Intent::ToggleEvent {
            event_id: "hsr-event".into(),
        })
    });
    let html = harness.html();
    assert!(html.contains(r#"aria-label="Planar Fissure done" aria-pressed="true""#));
    assert!(html.contains(r#"data-phase="ending-soon" data-kind="event" data-done="true""#));
}

// ── Games ─────────────────────────────────────────────────────────────────

#[test]
fn games_roster_lists_every_game() {
    let html = render(on(Tab::Games));
    assert!(html.contains(r#"<ul class="games-roster" aria-label="Roster">"#));
    assert_eq!(count(&html, r#"class="roster-row""#), 4);
    assert!(!html.contains("game-detail"));
}

#[test]
fn game_detail_has_tabs_and_a_tabpanel() {
    let html = render(game("hsr", GameTab::Track));
    assert!(html.contains(r#"data-detail-open="true""#));
    assert!(html.contains(r#"class="roster-row" data-game="hsr" aria-current="true""#));
    assert!(html.contains(r#"<h2 id="game-hsr-title">Honkai: Star Rail</h2>"#));
    assert!(html.contains(r#"class="game-detail-back" aria-label="Back to games""#));
    assert!(html.contains(r#"role="radiogroup" aria-label="Honkai: Star Rail sections""#));
    for tab in GameTab::ALL {
        assert!(html.contains(&format!(r#"data-value="{}""#, tab.id())));
    }
    assert!(html.contains(r#"data-value="track" aria-checked="true""#));
    assert!(html.contains(r#"role="region" aria-label="Track""#));
}

#[test]
fn track_tab_shows_energy_reserve_and_checklists() {
    let html = render(game("hsr", GameTab::Track));
    assert!(html.contains(r#"<span class="track-energy-name">Trailblaze Power</span>"#));
    assert!(html.contains(r#"<span class="track-bank-label">Reserve</span>"#));
    assert!(html.contains(r#"<section class="checklist" aria-label="Daily">"#));
    assert!(html.contains(r#"<section class="checklist" aria-label="Weekly">"#));
    assert!(html.contains(r#"<span class="numeral">1/2</span>"#));
    assert!(html.contains(r#"class="check-row" aria-pressed="false""#));
    assert!(html.contains(r#"class="check-row" data-done="true" aria-pressed="true""#));
}

#[test]
fn quests_and_achievements_tabs_list_backlog_rows() {
    let quests = render(game("hsr", GameTab::Quests));
    assert!(quests.contains("Penacony: Act III"));
    assert!(quests.contains("Companion: Firefly"));
    assert!(!quests.contains("Fissure Walker"));
    let achievements = render(game("hsr", GameTab::Achievements));
    assert!(achievements.contains("Fissure Walker"));
    assert!(achievements.contains(r#"aria-label="Fissure Walker progress""#));
    assert!(!achievements.contains("Companion: Firefly"));
}

#[test]
fn codes_and_events_tab_lists_codes_and_live_events() {
    let html = render(game("hsr", GameTab::CodesEvents));
    assert!(html.contains(r#"<code class="code-text">STARRAILGIFT</code>"#));
    assert!(html.contains(r#"aria-label="STARRAILGIFT claimed" aria-pressed="false""#));
    assert!(html.contains("Firefly rerun"));
    assert!(!html.contains("Lantern Rite"));

    let mut harness = Harness::new(game("hsr", GameTab::CodesEvents));
    harness.act(|memoria| {
        memoria.dispatch(Intent::ClaimCode {
            code: "STARRAILGIFT".into(),
        })
    });
    assert!(harness.html().contains(r#"data-claimed="true""#));
}

#[test]
fn opening_a_game_from_today_lands_on_its_detail() {
    let mut harness = Harness::new(UiState::default());
    harness.act(|memoria| memoria.ui(UiAction::OpenGame("gi".into())));
    let html = harness.html();
    assert!(html.contains(r#"data-tab="games""#));
    assert!(html.contains(r#"<h2 id="game-gi-title">Genshin Impact</h2>"#));
}

// ── Backlog ───────────────────────────────────────────────────────────────

#[test]
fn backlog_has_search_kind_filter_and_progress_popover() {
    let html = render(on(Tab::Backlog));
    assert!(html.contains(r#"<div class="backlog-tools" role="search">"#));
    assert!(html.contains(r#"type="search" placeholder="Search" aria-label="Search backlog""#));
    assert!(html.contains(r#"role="radiogroup" aria-label="Kind""#));
    assert!(html.contains(
        r#"class="popover-trigger" aria-haspopup="dialog" aria-expanded="false" aria-controls="popover-progress""#
    ));
    assert!(html.contains(r#"<h1 id="backlog-title" tabindex="-1">Backlog</h1>"#));
}

#[test]
fn backlog_groups_by_game_as_trees() {
    let html = render(on(Tab::Backlog));
    assert_eq!(count(&html, r#"class="backlog-group""#), 3);
    assert!(html.contains(r#"<ul class="backlog-tree" role="tree" aria-label="Honkai: Star Rail">"#));
    assert!(html.contains(r#"class="backlog-node" role="treeitem" aria-level="1" aria-expanded="false""#));
    assert!(html.contains(r#"class="backlog-disclosure" aria-label="Show parts""#));
    assert!(html.contains(r#"class="backlog-check" aria-label="Mark Companion: Firefly done" aria-pressed="false""#));
    assert!(html.contains(r#"<span class="backlog-progress-figure numeral">1/2</span>"#));
}

#[test]
fn expanding_a_parent_shows_its_open_parts() {
    let mut ui = on(Tab::Backlog);
    ui.apply(UiAction::ToggleBacklogExpanded("hsr-story-3".into()));
    let html = render(ui);
    assert!(html.contains(r#"aria-level="1" aria-expanded="true""#));
    assert!(html.contains(r#"role="treeitem" aria-level="2""#));
    assert!(html.contains("Sweet Dreams"));
    // Done parts are filtered out under Open.
    assert!(!html.contains("The Dream&#39;s End"));
}

#[test]
fn backlog_filters_and_search_narrow_rows() {
    let mut ui = on(Tab::Backlog);
    ui.backlog.filter = BacklogFilter::Achievements;
    let html = render(ui);
    assert!(html.contains("Fissure Walker"));
    assert!(!html.contains("Penacony"));

    let mut ui = on(Tab::Backlog);
    ui.backlog.query = "lantern".into();
    let html = render(ui);
    assert!(html.contains("World Quest: Lantern Rite"));
    assert_eq!(count(&html, r#"class="backlog-group""#), 1);

    let mut ui = on(Tab::Backlog);
    ui.backlog.query = "zzzz-nothing".into();
    assert!(render(ui).contains("No matches."));

    let mut ui = on(Tab::Backlog);
    ui.backlog.progress = BacklogProgress::Done;
    ui.backlog.progress_open = true;
    let html = render(ui);
    assert!(html.contains(r#"role="dialog" aria-label="Progress""#));
    assert!(html.contains(r#"class="popover-option" aria-pressed="true">Done</button>"#));
    assert!(html.contains("The Dream&#39;s End"));
}

#[test]
fn backlog_toggle_completes_a_row() {
    let mut harness = Harness::new(on(Tab::Backlog));
    harness.act(|memoria| {
        memoria.ui(UiAction::SetBacklogProgress(BacklogProgress::Any));
        memoria.dispatch(Intent::ToggleBacklogItem {
            item_id: "hsr-quest-1".into(),
        });
    });
    let html = harness.html();
    assert!(html.contains(r#"aria-label="Companion: Firefly done" aria-pressed="true""#));
}

// ── Settings ──────────────────────────────────────────────────────────────

#[test]
fn settings_menu_marks_the_open_section() {
    let html = render(settings(SettingsSection::Appearance));
    assert!(html.contains(r#"<nav class="settings-menu" aria-label="Settings sections">"#));
    assert_eq!(count(&html, r#"class="settings-menu-item""#), 5);
    assert!(html.contains(r#"data-section="appearance" aria-current="page""#));
    assert!(html.contains(r#"<h2 id="settings-appearance" class="settings-pane-title">Appearance</h2>"#));
}

#[test]
fn appearance_offers_all_eight_looks_theme_and_palettes() {
    let mut ui = settings(SettingsSection::Appearance);
    ui.look = LookId::Paper;
    ui.palette = PaletteId::Gruvbox;
    let html = render(ui);
    assert!(html.contains(r#"<div class="look-grid" role="group" aria-label="Look">"#));
    assert_eq!(count(&html, r#"class="look-card""#), 8);
    for look in LookId::ALL {
        assert!(
            html.contains(&format!(r#"class="look-card" data-look="{}""#, look.id())),
            "{}",
            look.id()
        );
    }
    // Each card's opening tag: its look, the roster's first two games as its coin, its state.
    let card = |look: &str| {
        let at = html.find(&format!(r#"class="look-card" data-look="{look}""#)).unwrap();
        html[at..at + html[at..].find('>').unwrap()].to_string()
    };
    let paper = card("paper");
    assert!(
        paper.contains(r#"style="--logo-a: #"#) && paper.contains("; --logo-b: #"),
        "{paper}"
    );
    assert!(paper.contains(r#"aria-pressed="true""#), "{paper}");
    assert!(card("classic").contains(r#"aria-pressed="false""#));
    assert!(html.contains(r#"role="radiogroup" aria-label="Theme""#));
    assert!(html.contains(r#"<div class="palette-grid" role="group" aria-label="Palette">"#));
    assert_eq!(count(&html, r#"class="palette-swatch""#), PaletteId::ALL.len());
    assert!(html.contains(r#"data-palette="gruvbox" aria-pressed="true""#));
    assert!(html.contains(r#"role="radiogroup" aria-label="Detail""#));
    assert!(html.contains(r#"role="radiogroup" aria-label="Navigation""#));
}

#[test]
fn sync_shows_lan_pairing_devices_and_relay() {
    let html = render(settings(SettingsSection::Sync));
    assert!(html.contains(r#"data-lan="connected""#));
    assert!(html.contains(r#"<span class="badge" data-kind="lan-connected">On LAN · 1 online</span>"#));
    assert!(html.contains(r#"class="pairing-qr" data-qr-hook="482 193" aria-hidden="true""#));
    assert!(html.contains(r#"<output class="pairing-code numeral" aria-label="Pairing code">482 193</output>"#));
    assert_eq!(count(&html, r#"class="device-row""#), 2);
    assert!(html.contains(r#"aria-label="Forget Galaxy Tab""#));
    assert!(html.contains(
        r#"role="switch" aria-checked="false"><span class="switch-text"><span class="switch-label">Relay</span>"#
    ));
}

#[test]
fn sync_relay_and_forget_go_through_dispatch() {
    let mut harness = Harness::new(settings(SettingsSection::Sync));
    harness.act(|memoria| {
        memoria.dispatch(Intent::SetRelay { enabled: true });
        memoria.dispatch(Intent::ForgetDevice {
            device_id: "phone".into(),
        });
    });
    let html = harness.html();
    assert!(html.contains(r#"aria-checked="true"><span class="switch-text"><span class="switch-label">Relay</span>"#));
    assert_eq!(count(&html, r#"class="device-row""#), 1);
}

#[test]
fn reminders_show_lead_time_and_quiet_hours() {
    let html = render(settings(SettingsSection::Reminders));
    assert!(
        html.contains(r#"aria-checked="true"><span class="switch-text"><span class="switch-label">Reminders</span>"#)
    );
    assert!(html.contains(r#"role="radiogroup" aria-label="Reminder lead time""#));
    assert!(html.contains(r#"data-value="15" aria-checked="true""#));
    assert!(html.contains(r#"type="time" value="23:00""#));
    assert!(html.contains(r#"type="time" value="08:00""#));
}

#[test]
fn backup_offers_export_and_import() {
    let html = render(settings(SettingsSection::Backup));
    assert!(html.contains("3d ago"));
    assert!(html.contains(r#"data-kind="primary" data-size="md">Export</button>"#));
    assert!(html.contains(">Import</button>"));
}

#[test]
fn connectors_list_each_with_status() {
    let html = render(settings(SettingsSection::Connectors));
    for id in ConnectorId::ALL {
        assert!(html.contains(&format!(r#"data-connector="{}""#, id.as_str())));
        assert!(html.contains(&format!(r#"<span class="connector-name">{}</span>"#, id.label())));
    }
    assert!(html.contains(r#"data-connector="hoyolab" data-status="connected""#));
    assert!(html.contains(r#"aria-label="Disconnect HoYoLAB""#));
    assert!(html.contains(r#"aria-label="Connect SKPORT""#));
    assert!(html.contains(r#"<span class="badge" data-kind="connector-signed-out">Signed out</span>"#));
}
