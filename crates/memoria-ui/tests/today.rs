mod common;

use common::{Harness, count, render, render_dataset};
use memoria_ui::state::{TimeBudget, TodayPace, TodayViewMode, TodayWidget};
use memoria_ui::{DemoDataset, Intent, UiAction, UiState};

fn steps_ui() -> UiState {
    UiState::default()
}

fn games_ui() -> UiState {
    let mut ui = UiState::default();
    ui.today.view = TodayViewMode::Games;
    ui
}

#[test]
fn header_is_one_row_with_progress_and_the_options_pill() {
    let html = render(steps_ui());
    assert!(html.contains(r#"<header class="page-bar today-bar">"#));
    assert!(html.contains(r#"<h1 id="today-title" tabindex="-1">Today</h1>"#));
    assert!(html.contains(r#"<span class="page-title-meta numeral">2/12 done</span>"#));
    assert!(html.contains(
        r#"class="pill today-options-pill" aria-label="Today options" aria-haspopup="dialog" aria-expanded="false""#
    ));
    assert!(html.contains(r#"aria-labelledby="today-title""#));
}

#[test]
fn options_sheet_is_absent_when_closed() {
    let html = render(steps_ui());
    assert!(!html.contains(r#"role="dialog""#));
    assert!(!html.contains("sheet-layer"));
}

#[test]
fn options_sheet_open_is_an_accessible_dialog_with_every_option() {
    let mut ui = steps_ui();
    ui.today.open = true;
    let html = render(ui);
    assert!(html.contains(r#"aria-expanded="true""#));
    assert!(html.contains(
        r#"class="sheet" role="dialog" aria-modal="true" aria-labelledby="sheet-today-options-title" tabindex="-1""#
    ));
    assert!(html.contains(r#"<h2 id="sheet-today-options-title" class="sheet-title">Today options</h2>"#));
    assert!(html.contains(r#"class="sheet-scrim" data-sheet-backdrop="""#));
    assert!(html.contains(r#"class="sheet-close" aria-label="Close""#));
    for label in ["Today view", "Pace", "Time budget", "Away"] {
        assert!(
            html.contains(&format!(r#"role="radiogroup" aria-label="{label}""#)),
            "missing {label}"
        );
    }
    assert!(html.contains(r#"role="group" aria-label="Game scope""#));
    assert!(html.contains(r#"aria-pressed="true">All games</button>"#));
    assert!(html.contains(r#"data-value="steps" aria-checked="true""#));
    assert!(html.contains(r#"data-value="games" aria-checked="false""#));
    // Widgets fold closed by default.
    assert!(html.contains(r#"class="options-fold" aria-expanded="false" aria-controls="today-widgets""#));
    assert!(!html.contains(r#"role="switch""#));
}

#[test]
fn widgets_fold_open_lists_a_switch_per_widget() {
    let mut ui = steps_ui();
    ui.today.open = true;
    ui.today.widgets_open = true;
    let html = render(ui);
    assert_eq!(count(&html, r#"role="switch""#), 7);
    assert_eq!(count(&html, r#"role="switch" aria-checked="true""#), 6);
    assert!(
        html.contains(r#"aria-checked="false"><span class="switch-text"><span class="switch-label">Next in story"#)
    );
}

#[test]
fn focus_pace_offers_the_games() {
    let mut ui = steps_ui();
    ui.today.open = true;
    ui.apply(UiAction::SetFocusGame(Some("gi".into())));
    let html = render(ui);
    assert!(html.contains(r#"role="group" aria-label="Focus on""#));
    assert!(html.contains(r#"data-value="focus" aria-checked="true""#));
    assert!(html.contains(r#"aria-label="Today options: Focus: Genshin""#));
}

#[test]
fn steps_render_single_surface_cards_in_groups() {
    let html = render(steps_ui());
    assert!(html.contains(r#"<div class="today-steps">"#));
    assert_eq!(count(&html, r#"class="today-steps-group""#), 3);
    assert!(html.contains(r#"<h2 id="today-group-hour" class="sr-only">Within the hour</h2>"#));
    assert!(html.contains(r#"<div class="today-steps-rule"><h2 id="today-group-reset">Reset 04:00</h2>"#));
    assert_eq!(count(&html, r#"<li class="today-step""#), 10);
    assert!(html.contains(r#"data-step="hsr-tp" data-kind="energy" data-tone="warn" style="--step-ink: #8c7cf0"#));
}

#[test]
fn step_countdown_is_a_split_capsule() {
    let html = render(steps_ui());
    assert!(html.contains(
        r#"<span class="capsule today-step-when-pill" data-tone="warn"><b class="capsule-left numeral">50m</b><span class="capsule-clock numeral">11:50</span></span>"#
    ));
    // Past deadlines say so to screen readers.
    assert!(html.contains(r#"data-tone="danger" data-past="true"><b class="capsule-left numeral">Now</b><span class="capsule-clock numeral"><span class="sr-only">since </span>10:40"#));
}

#[test]
fn energy_reading_is_borderless_with_stacked_banks_and_quick_chips() {
    let html = render(steps_ui());
    assert!(html.contains(r#"<button type="button" class="energy-reading" aria-label="Trailblaze Power: 231 of 240"><b class="energy-value numeral">231</b><span class="energy-cap numeral">/240</span></button>"#));
    assert!(html.contains(r#"<span class="today-step-banks"><span class="today-step-bank">"#));
    assert!(html.contains(r#"<span class="today-step-bank-label" aria-hidden="true">Reserve</span>"#));
    assert!(html.contains(r#"<span class="today-step-bank-label" aria-hidden="true">Condensed</span>"#));
    assert!(html.contains("Reserve: 1240 of 2400"));
    assert!(html.contains(r#"<b>1.2k</b>/2.4k"#));
    assert!(html.contains(r#"role="group" aria-label="Trailblaze Power quick changes""#));
    assert!(html.contains(r#"aria-label="Increase Trailblaze Power by 20">+20</button>"#));
    assert!(html.contains(r#"aria-label="Trailblaze Power full">Full</button>"#));
    // A bar never read asks for a reading instead of counting down.
    assert!(html.contains(r#"<span class="capsule today-step-when-ask"><b>Enter reading</b></span>"#));
    assert!(html.contains("Battery Charge: no reading yet"));
}

#[test]
fn inline_edit_swaps_the_reading_for_a_number_field() {
    let mut ui = steps_ui();
    ui.editing_energy = Some("hsr-tp".into());
    let html = render(ui);
    assert!(html.contains(r#"class="energy-input numeral" type="number" inputmode="numeric" min="0" max="240" value="231" aria-label="Trailblaze Power current value""#));
    assert!(!html.contains(r#"aria-label="Trailblaze Power: 231 of 240""#));
}

#[test]
fn done_ticks_are_toggle_buttons() {
    let html = render(steps_ui());
    assert!(html.contains(r#"class="today-step-tick" aria-label="Mark Daily training done" aria-pressed="false""#));
    assert!(html.contains(r#"class="today-step-tick" aria-label="Mark Planar Fissure done" aria-pressed="false""#));
}

#[test]
fn done_steps_fold_under_the_list() {
    let html = render(steps_ui());
    assert!(html.contains(r#"<section class="today-steps-done" aria-label="Done today">"#));
    assert!(html.contains(r#"class="today-steps-done-toggle" aria-expanded="false" aria-controls="today-done-list""#));
    assert!(!html.contains(r#"data-step="hsr-assign""#));
}

#[test]
fn ticking_a_task_moves_it_to_done_and_updates_the_header() {
    let mut harness = Harness::new(steps_ui());
    harness.act(|memoria| {
        memoria.dispatch(Intent::ToggleTask {
            task_id: "hsr-daily".into(),
        })
    });
    let html = harness.html();
    assert!(html.contains("3/12 done"));
    assert!(!html.contains(r#"data-step="hsr-daily""#));
    assert!(html.contains(r#"aria-label="9 open""#));
}

#[test]
fn energy_quick_actions_update_the_reading() {
    let mut harness = Harness::new(steps_ui());
    harness.act(|memoria| {
        memoria.dispatch(Intent::AdjustEnergy {
            resource_id: "gi-resin".into(),
            delta: 20,
        })
    });
    assert!(harness.html().contains(r#"aria-label="Original Resin: 168 of 200""#));
    harness.act(|memoria| {
        memoria.dispatch(Intent::FillEnergy {
            resource_id: "gi-resin".into(),
        })
    });
    let html = harness.html();
    assert!(html.contains(r#"aria-label="Original Resin: 200 of 200""#));
    assert!(html.contains(r#"<span class="today-step-energy" data-full="true"><button type="button" class="energy-reading" aria-label="Original Resin"#));
    harness.act(|memoria| {
        memoria.dispatch(Intent::SetEnergy {
            resource_id: "gi-resin".into(),
            value: 12,
        })
    });
    // Spent below its clear line: the step is done.
    assert!(!harness.html().contains(r#"data-step="gi-resin""#));
}

#[test]
fn scope_pace_and_budget_narrow_the_steps() {
    let mut ui = steps_ui();
    ui.scope = Some("hsr".into());
    let html = render(ui);
    assert_eq!(count(&html, r#"<li class="today-step""#), 3);
    assert!(!html.contains(r#"data-step="gi-resin""#));

    let mut ui = steps_ui();
    ui.today.pace = TodayPace::Minimum;
    let html = render(ui);
    assert_eq!(count(&html, r#"<li class="today-step""#), 4);
    assert!(html.contains(r#"aria-label="Today options: Minimum""#));

    let mut ui = steps_ui();
    ui.today.budget = TimeBudget::Fifteen;
    let html = render(ui);
    assert!(html.contains(r#"aria-label="Today options: 15m""#));
    assert!(count(&html, r#"<li class="today-step""#) < 10);
}

#[test]
fn away_shows_a_banner_and_only_what_is_lost() {
    let mut ui = steps_ui();
    ui.today.away_until = Some(memoria_ui::DEMO_NOW + 3 * memoria_ui::format::DAY);
    let html = render(ui);
    assert!(html.contains(r#"<div class="today-away" role="status"><span>Away until Fri 11 Dec</span>"#));
    assert_eq!(count(&html, r#"<li class="today-step""#), 4);
}

#[test]
fn pinboard_shows_the_chosen_widgets() {
    let html = render(steps_ui());
    assert!(html.contains(r#"<div class="today-pinboard" role="group" aria-label="Widgets">"#));
    for widget in ["pulse", "energy", "checkpoints", "active", "codes", "upcoming"] {
        assert!(html.contains(&format!(r#"data-widget="{widget}""#)), "missing {widget}");
    }
    assert!(!html.contains(r#"data-widget="story""#));

    let mut ui = steps_ui();
    ui.apply(UiAction::ToggleWidget(TodayWidget::Story));
    ui.apply(UiAction::ToggleWidget(TodayWidget::Pulse));
    let html = render(ui);
    assert!(html.contains(r#"data-widget="story""#));
    assert!(html.contains("Penacony: Act III"));
    assert!(!html.contains(r#"data-widget="pulse""#));
}

#[test]
fn games_view_is_a_grid_of_game_cards() {
    let html = render(games_ui());
    assert!(html.contains(r#"data-view="games""#));
    assert!(html.contains(r#"<ul class="today-priority-list today-games" aria-label="Games">"#));
    assert_eq!(count(&html, r#"class="today-priority-row""#), 4);
    assert!(html.contains(r#"<span class="sr-only">Open </span><span class="today-row-title">Genshin Impact</span>"#));
    assert!(html.contains(r#"aria-label="1 of 2 dailies done""#));
    assert!(html.contains(r#"class="progress today-meter" role="progressbar" aria-label="Trailblaze Power" aria-valuemin="0" aria-valuemax="100" aria-valuenow="96""#));
    assert!(!html.contains(r#"class="today-steps""#));
    // Soonest first: Endfield's full bar leads.
    let first = html.find(r#"data-roster-game="ef""#).unwrap();
    let genshin = html.find(r#"data-roster-game="gi""#).unwrap();
    assert!(first < genshin);
}

#[test]
fn starter_dataset_renders_a_small_plan() {
    let html = render_dataset(steps_ui(), DemoDataset::Starter);
    assert!(html.contains("1/3 done"));
    assert_eq!(count(&html, r#"<li class="today-step""#), 2);
}
