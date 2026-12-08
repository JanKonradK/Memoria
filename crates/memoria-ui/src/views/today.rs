//! Today: one header row (`Today 3/12 done` and the Today options pill), then
//! either the Steps (one ordered list across games) or the Games overview.

use dioxus::prelude::*;

use crate::format::{Millis, Tone, clock, compact_count, countdown, day_label, day_start, local_day};
use crate::model::{
    BacklogKind, Cadence, EnergyView, GameView, Intent, Snapshot, StepGroup, StepKind, StepPriority, StepView,
};
use crate::primitives::{
    CountdownCapsule, GameAvatar, PageBar, Pill, ProgressBar, ProgressVariant, SegmentedControl, Sheet, Switch,
    TickFace, aria_bool, choice_options,
};
use crate::shell::use_memoria;
use crate::state::{AwayPreset, Choice, TimeBudget, TodayPace, TodayViewMode, TodayWidget, UiAction, UiState};

/// What a quick chip adds to a bar.
pub const QUICK_STEP: i32 = 20;

/// The plan as Today shows it: narrowed by scope, pace, focus, away and the
/// time budget. Done steps are split out for the fold under the list.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct VisiblePlan {
    pub groups: Vec<StepGroup>,
    pub done: Vec<StepView>,
}

impl VisiblePlan {
    pub fn open_count(&self) -> usize {
        self.groups.iter().map(|group| group.steps.len()).sum()
    }
}

/// Narrows the backend's plan by the UI's choices. Ordering stays the backend's.
pub fn visible_plan(data: &Snapshot, ui: &UiState) -> VisiblePlan {
    let options = &ui.today;
    let away = options.is_away(data.now);
    let admits = |step: &StepView| {
        let game = data.game(&step.game_id);
        if game.is_none_or(|game| game.paused) {
            return false;
        }
        if ui.scope.as_ref().is_some_and(|scope| *scope != step.game_id) {
            return false;
        }
        if away && step.priority != StepPriority::Essential {
            return false;
        }
        match options.pace {
            TodayPace::Full => true,
            TodayPace::Balanced => step.priority <= StepPriority::Normal,
            TodayPace::Minimum => step.priority == StepPriority::Essential,
            TodayPace::Focus => options.focus_game.as_ref().is_none_or(|focus| *focus == step.game_id),
        }
    };
    let mut budget = options.budget.minutes();
    let mut done = Vec::new();
    let mut groups = Vec::new();
    for group in &data.plan {
        let mut steps = Vec::new();
        for step in group.steps.iter().filter(|step| admits(step)) {
            if data.step_done(step) {
                done.push(step.clone());
                continue;
            }
            if let Some(left) = budget.as_mut() {
                let cost = u32::from(step.minutes);
                if cost > *left {
                    continue;
                }
                *left -= cost;
            }
            steps.push(step.clone());
        }
        if !steps.is_empty() {
            groups.push(StepGroup { steps, ..group.clone() });
        }
    }
    VisiblePlan { groups, done }
}

/// What the options pill says when something narrows the plan: `Balanced · 15m · Away`.
pub fn options_summary(data: &Snapshot, ui: &UiState) -> Option<String> {
    let options = &ui.today;
    let mut parts = Vec::new();
    match options.pace {
        TodayPace::Full => {}
        TodayPace::Focus => {
            let name = options
                .focus_game
                .as_deref()
                .and_then(|id| data.game(id))
                .map(|game| game.short_name());
            parts.push(name.map_or_else(|| "Focus".to_string(), |name| format!("Focus: {name}")));
        }
        pace => parts.push(pace.label().to_string()),
    }
    if options.budget != TimeBudget::All {
        parts.push(options.budget.label().to_string());
    }
    if options.is_away(data.now) {
        parts.push("Away".into());
    }
    (!parts.is_empty()).then(|| parts.join(" · "))
}

#[component]
pub fn TodayView() -> Element {
    let memoria = use_memoria();
    let ui = memoria.ui.read().clone();
    let data = memoria.data.read().clone();
    let (done, total) = data.plan_progress();
    let summary = options_summary(&data, &ui);
    let view = ui.today.view;
    let pill_label = match &summary {
        Some(summary) => format!("Today options: {summary}"),
        None => "Today options".to_string(),
    };
    rsx! {
        section { class: "page today-page", "data-view": view.id(), aria_labelledby: "today-title",
            PageBar {
                title: "Today",
                meta: (total > 0).then(|| format!("{done}/{total} done")),
                class: "today-bar",
                Pill {
                    class: "today-options-pill",
                    label: pill_label,
                    haspopup: "dialog",
                    expanded: ui.today.open,
                    onclick: move |_| memoria.ui(UiAction::OpenTodayOptions),
                    OptionsGlyph {}
                    span { class: "pill-text", {summary.clone().unwrap_or_else(|| view.label().to_string())} }
                }
            }
            if ui.today.is_away(data.now) {
                AwayBanner { until: ui.today.away_until.unwrap_or_default(), offset: data.utc_offset_minutes }
            }
            if data.games.is_empty() {
                section { class: "today-empty",
                    h2 { "No games yet" }
                }
            } else {
                match view {
                    TodayViewMode::Steps => rsx! {
                        TodayPinboard {}
                        TodaySteps {}
                    },
                    TodayViewMode::Games => rsx! { TodayGames {} },
                }
            }
            TodayOptionsSheet {}
        }
    }
}

#[component]
fn AwayBanner(until: Millis, offset: i32) -> Element {
    let memoria = use_memoria();
    rsx! {
        div { class: "today-away", role: "status",
            span { "Away until {day_label(until, offset)}" }
            button {
                r#type: "button",
                class: "btn",
                "data-kind": "quiet",
                "data-size": "sm",
                onclick: move |_| memoria.ui(UiAction::SetAway(None)),
                "Back"
            }
        }
    }
}

/// The sliders glyph on the options pill.
#[component]
fn OptionsGlyph() -> Element {
    rsx! {
        svg {
            class: "icon",
            view_box: "0 0 20 20",
            width: "16",
            height: "16",
            fill: "none",
            stroke: "currentColor",
            stroke_width: "1.7",
            stroke_linecap: "round",
            "aria-hidden": "true",
            path { d: "M3 6h8m4 0h2M3 14h2m4 0h8M13 4v4M7 12v4" }
        }
    }
}

/// View, game scope, pace, time, away and the folded widgets: Today's every option in one sheet.
#[component]
pub fn TodayOptionsSheet() -> Element {
    let memoria = use_memoria();
    let ui = memoria.ui.read().clone();
    let data = memoria.data.read().clone();
    let options = ui.today.clone();
    let now = data.now;
    let offset = data.utc_offset_minutes;
    let games: Vec<GameView> = data.games.iter().filter(|game| !game.paused).cloned().collect();
    let away = options.is_away(now);
    rsx! {
        Sheet {
            open: options.open,
            title: "Today options",
            class: "today-options",
            on_close: move |_| memoria.ui(UiAction::CloseTodayOptions),
            div { class: "options-group",
                h3 { class: "options-label", "View" }
                SegmentedControl {
                    label: "Today view",
                    value: options.view.id(),
                    options: choice_options::<TodayViewMode>(),
                    fill: true,
                    on_change: move |id: String| {
                        if let Some(view) = TodayViewMode::from_id(&id) {
                            memoria.ui(UiAction::SetTodayView(view));
                        }
                    },
                }
            }
            div { class: "options-group",
                h3 { class: "options-label", "Game" }
                div { class: "options-pills", role: "group", aria_label: "Game scope",
                    Pill {
                        selected: ui.scope.is_none(),
                        onclick: move |_| memoria.ui(UiAction::SetScope(None)),
                        "All games"
                    }
                    for game in games.clone() {
                        Pill {
                            key: "{game.id}",
                            selected: ui.scope.as_deref() == Some(game.id.as_str()),
                            tint: game.color.clone(),
                            onclick: {
                                let id = game.id.clone();
                                move |_| memoria.ui(UiAction::SetScope(Some(id.clone())))
                            },
                            "{game.short_name()}"
                        }
                    }
                }
            }
            div { class: "options-group",
                h3 { class: "options-label", "Pace" }
                SegmentedControl {
                    label: "Pace",
                    value: options.pace.id(),
                    options: choice_options::<TodayPace>(),
                    fill: true,
                    on_change: move |id: String| {
                        if let Some(pace) = TodayPace::from_id(&id) {
                            memoria.ui(UiAction::SetPace(pace));
                        }
                    },
                }
                if options.pace == TodayPace::Focus {
                    div { class: "options-pills", role: "group", aria_label: "Focus on",
                        for game in games.clone() {
                            Pill {
                                key: "{game.id}",
                                selected: options.focus_game.as_deref() == Some(game.id.as_str()),
                                tint: game.color.clone(),
                                onclick: {
                                    let id = game.id.clone();
                                    move |_| memoria.ui(UiAction::SetFocusGame(Some(id.clone())))
                                },
                                "{game.short_name()}"
                            }
                        }
                    }
                }
            }
            div { class: "options-group",
                h3 { class: "options-label", "Time" }
                SegmentedControl {
                    label: "Time budget",
                    value: options.budget.id(),
                    options: choice_options::<TimeBudget>(),
                    fill: true,
                    on_change: move |id: String| {
                        if let Some(budget) = TimeBudget::from_id(&id) {
                            memoria.ui(UiAction::SetBudget(budget));
                        }
                    },
                }
            }
            div { class: "options-group",
                h3 { class: "options-label", "Away" }
                if away {
                    div { class: "options-row",
                        span { "Until {day_label(options.away_until.unwrap_or_default(), offset)}" }
                        button {
                            r#type: "button",
                            class: "btn",
                            "data-kind": "primary",
                            "data-size": "sm",
                            onclick: move |_| memoria.ui(UiAction::SetAway(None)),
                            "Back"
                        }
                    }
                } else {
                    SegmentedControl {
                        label: "Away",
                        value: AwayPreset::Home.id(),
                        options: choice_options::<AwayPreset>(),
                        fill: true,
                        on_change: move |id: String| {
                            let days = AwayPreset::from_id(&id).and_then(AwayPreset::days);
                            let until = days.map(|days| day_start(local_day(now, offset) + days, offset));
                            memoria.ui(UiAction::SetAway(until));
                        },
                    }
                }
            }
            div { class: "options-group options-widgets",
                button {
                    r#type: "button",
                    class: "options-fold",
                    aria_expanded: aria_bool(options.widgets_open),
                    aria_controls: "today-widgets",
                    onclick: move |_| memoria.ui(UiAction::ToggleWidgetsOpen),
                    crate::primitives::Chevron { open: options.widgets_open }
                    span { "Widgets" }
                    span { class: "options-fold-count numeral", "{options.widgets.len()}" }
                }
                if options.widgets_open {
                    div { id: "today-widgets", class: "options-switches",
                        for widget in TodayWidget::ALL.iter().copied() {
                            Switch {
                                key: "{widget.id()}",
                                label: widget.label(),
                                checked: options.widgets.contains(&widget),
                                on_change: move |_| memoria.ui(UiAction::ToggleWidget(widget)),
                            }
                        }
                    }
                }
            }
        }
    }
}

/// Today's pinned widgets, above the Steps: compact cards, each one figure.
#[component]
fn TodayPinboard() -> Element {
    let memoria = use_memoria();
    let ui = memoria.ui.read().clone();
    let data = memoria.data.read().clone();
    let now = data.now;
    let (done, total) = data.plan_progress();
    let shown = |widget| ui.widget_shown(widget);
    let live = data
        .events
        .iter()
        .filter(|event| event.start <= now && now < event.end)
        .count();
    let codes = data.codes.iter().filter(|code| !code.claimed).count();
    let next_reset = data.games.iter().filter_map(|game| game.next_reset).min();
    let in_scope = |game_id: &str| ui.scope.as_deref().is_none_or(|scope| scope == game_id);
    let story = data
        .backlog
        .iter()
        .find(|item| item.kind == BacklogKind::Story && !item.done && in_scope(&item.game_id))
        .cloned();
    let upcoming = data
        .events
        .iter()
        .filter(|event| event.start > now && in_scope(&event.game_id))
        .min_by_key(|event| event.start)
        .cloned();
    let bars: Vec<(GameView, EnergyView)> = data
        .games
        .iter()
        .filter(|game| !game.paused)
        .filter_map(|game| game.primary_energy().map(|bar| (game.clone(), bar.clone())))
        .collect();
    if !TodayWidget::ALL.iter().any(|widget| shown(*widget)) {
        return rsx! {};
    }
    rsx! {
        div { class: "today-pinboard", role: "group", aria_label: "Widgets",
            if shown(TodayWidget::Pulse) && total > 0 {
                div { class: "today-widget", "data-widget": "pulse",
                    ProgressBar {
                        variant: ProgressVariant::Ring,
                        value: done as f64 / total as f64,
                        label: "Today's progress",
                        size: 36,
                        span { class: "numeral", "{done}" }
                    }
                    span { class: "today-widget-label", "of {total}" }
                }
            }
            if shown(TodayWidget::Energy) {
                div { class: "today-widget", "data-widget": "energy",
                    for (game , bar) in bars {
                        span {
                            key: "{bar.id}",
                            class: "today-widget-bar",
                            style: "--meter-ink: {game.color}",
                            span { class: "today-widget-bar-name", "{game.short_name()}" }
                            ProgressBar { value: bar.fraction(), label: "{game.short_name()} {bar.name}" }
                        }
                    }
                }
            }
            if shown(TodayWidget::Checkpoints) {
                if let Some(reset) = next_reset {
                    div { class: "today-widget", "data-widget": "checkpoints",
                        span { class: "today-widget-figure numeral", "{countdown(reset - now)}" }
                        span { class: "today-widget-label", "reset {clock(reset, data.utc_offset_minutes)}" }
                    }
                }
            }
            if shown(TodayWidget::Active) && live > 0 {
                button {
                    r#type: "button",
                    class: "today-widget",
                    "data-widget": "active",
                    onclick: move |_| memoria.ui(UiAction::SetTab(crate::state::Tab::Calendar)),
                    span { class: "today-widget-figure numeral", "{live}" }
                    span { class: "today-widget-label", "live" }
                }
            }
            if shown(TodayWidget::Codes) && codes > 0 {
                div { class: "today-widget", "data-widget": "codes",
                    span { class: "today-widget-figure numeral", "{codes}" }
                    span { class: "today-widget-label", if codes == 1 { "code" } else { "codes" } }
                }
            }
            if let Some(item) = story.filter(|_| shown(TodayWidget::Story)) {
                button {
                    r#type: "button",
                    class: "today-widget",
                    "data-widget": "story",
                    onclick: move |_| memoria.ui(UiAction::SetTab(crate::state::Tab::Backlog)),
                    span { class: "today-widget-text", "{item.title}" }
                    if let Some((done, total)) = item.progress {
                        span { class: "today-widget-label numeral", "{done}/{total}" }
                    }
                }
            }
            if let Some(event) = upcoming.filter(|_| shown(TodayWidget::Upcoming)) {
                button {
                    r#type: "button",
                    class: "today-widget",
                    "data-widget": "upcoming",
                    onclick: move |_| memoria.ui(UiAction::SetTab(crate::state::Tab::Calendar)),
                    span { class: "today-widget-text", "{event.name}" }
                    span { class: "today-widget-label numeral", "{countdown(event.start - now)}" }
                }
            }
        }
    }
}

/// The Steps: every game's next things, soonest first, grouped by when.
#[component]
pub fn TodaySteps() -> Element {
    let memoria = use_memoria();
    let ui = memoria.ui.read().clone();
    let data = memoria.data.read().clone();
    let plan = visible_plan(&data, &ui);
    let mut done_open = use_signal(|| false);
    let mut number = 0usize;
    let starts: Vec<usize> = plan
        .groups
        .iter()
        .map(|group| {
            let start = number + 1;
            number += group.steps.len();
            start
        })
        .collect();
    let done_count = plan.done.len();
    rsx! {
        div { class: "today-steps",
            if plan.groups.is_empty() {
                p { class: "today-clear aside", "Nothing caps, resets or ends in the next day." }
            }
            for (group , start) in plan.groups.iter().cloned().zip(starts) {
                section {
                    key: "{group.key}",
                    class: "today-steps-group",
                    "data-quiet": group.quiet.then_some("true"),
                    aria_labelledby: "today-group-{group.key}",
                    if group.quiet {
                        h2 { id: "today-group-{group.key}", class: "sr-only", "{group.title}" }
                    } else {
                        div { class: "today-steps-rule",
                            h2 { id: "today-group-{group.key}", "{group.title}" }
                            if let Some(sub) = group.sub.clone() {
                                span { "{sub}" }
                            }
                        }
                    }
                    ol { class: "today-steps-list", start: "{start}",
                        for step in group.steps.iter().cloned() {
                            StepRow { key: "{step.key}", step }
                        }
                    }
                }
            }
            if done_count > 0 {
                section { class: "today-steps-done", aria_label: "Done today",
                    button {
                        r#type: "button",
                        class: "today-steps-done-toggle",
                        aria_expanded: aria_bool(done_open()),
                        aria_controls: "today-done-list",
                        onclick: move |_| done_open.toggle(),
                        crate::primitives::Chevron { open: done_open() }
                        span {
                            "Done today · "
                            span { class: "numeral", "{done_count}" }
                        }
                    }
                    if done_open() {
                        ul { id: "today-done-list", class: "today-steps-list",
                            for step in plan.done.iter().cloned() {
                                StepRow { key: "{step.key}", step }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// One step: the game's brand and the split countdown on top, then one tile
/// with what it is and its control: a reading, or a tick.
#[component]
pub fn StepRow(step: StepView) -> Element {
    let memoria = use_memoria();
    let data = memoria.data.read().clone();
    let Some(game) = data.game(&step.game_id).cloned() else {
        return rsx! {};
    };
    let now = data.now;
    let done = data.step_done(&step);
    let tone = if done {
        Tone::Idle
    } else {
        Tone::of(Some(step.at - now))
    };
    let bar = match &step.kind {
        StepKind::Energy { resource_id, .. } => data.energy(resource_id).map(|(_, bar)| bar.clone()),
        _ => None,
    };
    let unmeasured = bar.as_ref().is_some_and(|bar| bar.value.is_none());
    let when_id = format!("when-{}", step.key);
    let game_id = game.id.clone();
    rsx! {
        li {
            class: "today-step",
            "data-step": step.key.clone(),
            "data-kind": step.kind.as_str(),
            "data-done": done.then_some("true"),
            "data-tone": (!done).then_some(tone.as_str()),
            style: "--step-ink: {game.color}; --step-accent: {game.accent}",
            div { class: "today-step-head",
                span { class: "today-step-brand", aria_hidden: "true",
                    GameAvatar { game: game.clone(), size: 28 }
                    span { class: "today-step-brand-copy",
                        span { class: "today-step-brand-name", "{game.name}" }
                        if let Some(account) = game.account.clone() {
                            span { class: "today-step-brand-account", "{account}" }
                        }
                    }
                }
                span { id: when_id.clone(), class: "today-step-when",
                    if unmeasured {
                        span { class: "capsule today-step-when-ask",
                            b { "Enter reading" }
                        }
                    } else {
                        CountdownCapsule {
                            at: step.at,
                            now,
                            utc_offset_minutes: data.utc_offset_minutes,
                            done,
                            class: "today-step-when-pill",
                        }
                    }
                }
            }
            div { class: "today-step-tile",
                button {
                    r#type: "button",
                    class: "today-step-open",
                    aria_describedby: when_id,
                    onclick: move |_| memoria.ui(UiAction::OpenGame(game_id.clone())),
                    span { class: "today-step-text",
                        span { class: "today-step-what", "{step.what}" }
                        " "
                        span { class: "today-step-why",
                            span { class: "sr-only", "{game.name} · " }
                            b { "{step.why}" }
                        }
                    }
                }
                match (&step.kind, bar) {
                    (StepKind::Energy { .. }, Some(bar)) => rsx! {
                        EnergyControl { bar }
                    },
                    (StepKind::Task { task_id }, _) => rsx! {
                        span { class: "today-step-ctl",
                            DoneTick {
                                label: step.what.clone(),
                                done,
                                intent: Intent::ToggleTask { task_id: task_id.clone() },
                                color: game.color.clone(),
                            }
                        }
                    },
                    (StepKind::Event { event_id }, _) => rsx! {
                        span { class: "today-step-ctl",
                            DoneTick {
                                label: step.what.clone(),
                                done,
                                intent: Intent::ToggleEvent { event_id: event_id.clone() },
                                color: game.color.clone(),
                            }
                        }
                    },
                    _ => rsx! {},
                }
            }
        }
    }
}

/// The tick that finishes a task or an event.
#[component]
pub fn DoneTick(#[props(into)] label: String, done: bool, intent: Intent, #[props(into)] color: String) -> Element {
    let memoria = use_memoria();
    let aria = if done {
        format!("{label} done")
    } else {
        format!("Mark {label} done")
    };
    rsx! {
        button {
            r#type: "button",
            class: "today-step-tick",
            aria_label: aria,
            aria_pressed: aria_bool(done),
            onclick: move |_| memoria.dispatch(intent.clone()),
            TickFace { checked: done, color }
        }
    }
}

/// A bar's control cell: its borderless reading (press to type a new one),
/// its banks stacked under it, and the `+20` / `Full` chips.
#[component]
pub fn EnergyControl(bar: EnergyView) -> Element {
    let memoria = use_memoria();
    let editing = memoria.ui.read().editing_energy.as_deref() == Some(bar.id.as_str());
    let mut draft = use_signal(|| None::<String>);
    let id = bar.id.clone();
    let commit = {
        let id = id.clone();
        let cap = bar.cap;
        move |text: Option<String>| {
            if let Some(value) = text.and_then(|text| text.trim().parse::<u32>().ok()) {
                memoria.dispatch(Intent::SetEnergy {
                    resource_id: id.clone(),
                    value: value.min(cap),
                });
            }
            let mut draft = draft;
            draft.set(None);
            memoria.ui(UiAction::EndEnergyEdit);
        }
    };
    let figure = bar.value.map_or_else(|| "—".to_string(), |value| value.to_string());
    let reading = match bar.value {
        Some(value) => format!("{}: {value} of {}", bar.name, bar.cap),
        None => format!("{}: no reading yet", bar.name),
    };
    rsx! {
        span { class: "today-step-ctl today-step-ctl-energy",
            span { class: "today-step-energy", "data-full": bar.is_full().then_some("true"),
                if editing {
                    input {
                        class: "energy-input numeral",
                        r#type: "number",
                        inputmode: "numeric",
                        min: "0",
                        max: "{bar.cap}",
                        value: draft().unwrap_or_else(|| bar.value.map(|value| value.to_string()).unwrap_or_default()),
                        aria_label: "{bar.name} current value",
                        onmounted: move |event| async move {
                            let _ = event.set_focus(true).await;
                        },
                        oninput: move |event| draft.set(Some(event.value())),
                        onkeydown: {
                            let commit = commit.clone();
                            move |event: KeyboardEvent| match event.key() {
                                Key::Enter => commit(draft()),
                                Key::Escape => {
                                    draft.set(None);
                                    memoria.ui(UiAction::EndEnergyEdit);
                                }
                                _ => {}
                            }
                        },
                        onblur: {
                            let commit = commit.clone();
                            move |_| {
                                if draft().is_some() {
                                    commit(draft());
                                } else {
                                    memoria.ui(UiAction::EndEnergyEdit);
                                }
                            }
                        },
                    }
                } else {
                    button {
                        r#type: "button",
                        class: "energy-reading",
                        aria_label: reading,
                        onclick: {
                            let id = id.clone();
                            move |_| memoria.ui(UiAction::BeginEnergyEdit(id.clone()))
                        },
                        b { class: "energy-value numeral", "{figure}" }
                        span { class: "energy-cap numeral", "/{bar.cap}" }
                    }
                }
                if !bar.banks.is_empty() {
                    span { class: "today-step-banks",
                        for bank in bar.banks.iter().cloned() {
                            span {
                                key: "{bank.label}",
                                class: "today-step-bank",
                                "data-full": bank.value.is_some_and(|value| value >= bank.cap).then_some("true"),
                                span { class: "today-step-bank-label", aria_hidden: "true", "{bank.label}" }
                                span {
                                    class: "today-step-bank-tube meter",
                                    aria_hidden: "true",
                                    style: "--level: {bank.fraction()}",
                                    i {}
                                }
                                span { class: "today-step-bank-figure numeral", aria_hidden: "true",
                                    b { {bank.value.map_or_else(|| "—".to_string(), compact_count)} }
                                    "/{compact_count(bank.cap)}"
                                }
                                span { class: "sr-only",
                                    match bank.value {
                                        Some(value) => format!("{}: {value} of {}", bank.label, bank.cap),
                                        None => format!("{}: not read yet", bank.label),
                                    }
                                }
                            }
                        }
                    }
                }
            }
            span { class: "today-step-quick", role: "group", aria_label: "{bar.name} quick changes",
                button {
                    r#type: "button",
                    class: "today-step-chip numeral",
                    aria_label: "Increase {bar.name} by {QUICK_STEP}",
                    onclick: {
                        let id = id.clone();
                        move |_| memoria.dispatch(Intent::AdjustEnergy { resource_id: id.clone(), delta: QUICK_STEP })
                    },
                    "+{QUICK_STEP}"
                }
                button {
                    r#type: "button",
                    class: "today-step-chip",
                    "data-quick-set": "",
                    aria_label: "{bar.name} full",
                    onclick: move |_| memoria.dispatch(Intent::FillEnergy { resource_id: id.clone() }),
                    "Full"
                }
            }
        }
    }
}

/// The Games overview: every game as a card, soonest deadline first, paused ones last.
#[component]
pub fn TodayGames() -> Element {
    let memoria = use_memoria();
    let ui = memoria.ui.read().clone();
    let data = memoria.data.read().clone();
    let now = data.now;
    let mut games: Vec<(GameView, Option<Millis>)> = data
        .games
        .iter()
        .filter(|game| ui.scope.as_ref().is_none_or(|scope| *scope == game.id))
        .map(|game| {
            let next = data
                .steps()
                .filter(|step| step.game_id == game.id && !data.step_done(step))
                .map(|step| step.at)
                .min()
                .or(game.next_reset);
            (game.clone(), next)
        })
        .collect();
    games.sort_by_key(|(game, next)| (game.paused, next.unwrap_or(Millis::MAX)));
    rsx! {
        ul { class: "today-priority-list today-games", aria_label: "Games",
            for (game , next) in games {
                GameCard { key: "{game.id}", game, next, now }
            }
        }
    }
}

#[component]
fn GameCard(game: GameView, next: Option<Millis>, now: Millis) -> Element {
    let memoria = use_memoria();
    let data = memoria.data.read();
    let dailies: Vec<bool> = data
        .tasks
        .iter()
        .filter(|task| task.game_id == game.id && task.cadence == Cadence::Daily)
        .map(|task| task.done)
        .collect();
    drop(data);
    let done = dailies.iter().filter(|done| **done).count();
    let left = next.map(|next| next - now);
    let tone = Tone::of(left);
    let bar = game.primary_energy().cloned();
    let id = game.id.clone();
    rsx! {
        li { class: "today-priority-item",
            button {
                r#type: "button",
                class: "today-priority-row",
                "data-roster-game": game.id.clone(),
                "data-paused": game.paused.then_some("true"),
                style: "--card-ink: {game.color}; --card-accent: {game.accent}",
                onclick: move |_| memoria.ui(UiAction::OpenGame(id.clone())),
                span { class: "today-row-badge",
                    GameAvatar { game: game.clone(), size: 44 }
                }
                span { class: "today-row-name",
                    span { class: "sr-only", "Open " }
                    span { class: "today-row-title", "{game.name}" }
                    if let Some(account) = game.account.clone() {
                        " "
                        span { class: "today-row-account", "{account}" }
                    }
                }
                span { class: "today-row-time numeral", "data-tone": tone.as_str(),
                    match left {
                        None => "—".to_string(),
                        Some(left) => countdown(left),
                    }
                }
                if let Some(bar) = bar {
                    span { class: "today-row-reading",
                        ProgressBar {
                            value: bar.fraction(),
                            label: "{bar.name}",
                            color: game.color.clone(),
                            class: "today-meter",
                        }
                        span { class: "today-row-value numeral",
                            {bar.value.map_or_else(|| "—".to_string(), |value| value.to_string())}
                            span { class: "muted", "/{bar.cap}" }
                        }
                    }
                }
                if !dailies.is_empty() {
                    span { class: "today-row-ring",
                        ProgressBar {
                            variant: ProgressVariant::Ring,
                            value: done as f64 / dailies.len() as f64,
                            label: "{done} of {dailies.len()} dailies done",
                            size: 44,
                            color: game.color.clone(),
                            if done == dailies.len() {
                                TickFace { checked: true }
                            } else {
                                span { class: "numeral", "{done}/{dailies.len()}" }
                            }
                        }
                    }
                }
            }
        }
    }
}
