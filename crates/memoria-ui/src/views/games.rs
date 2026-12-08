//! Games: the roster, and the open game's page with its four tabs —
//! Track, Quests, Achievements, and Codes & Events.

use dioxus::prelude::*;

use crate::format::{clock, compact_count, countdown};
use crate::model::{BacklogItem, BacklogKind, Cadence, GameView, Intent, TaskView};
use crate::primitives::{
    Badge, GameAvatar, PageBar, Pill, ProgressBar, SegmentedControl, TickFace, aria_bool, choice_options,
};
use crate::shell::use_memoria;
use crate::state::{Choice, GameTab, UiAction};
use crate::views::calendar::EventRow;

#[component]
pub fn GamesView() -> Element {
    let memoria = use_memoria();
    let ui = memoria.ui.read().clone();
    let data = memoria.data.read().clone();
    let selected = ui.games.selected.as_deref().and_then(|id| data.game(id)).cloned();
    let detail_open = selected.is_some();
    rsx! {
        section {
            class: "page games-page",
            "data-detail-open": detail_open.then_some("true"),
            aria_labelledby: "games-title",
            PageBar { title: "Games", meta: (!data.games.is_empty()).then(|| data.games.len().to_string()) }
            div { class: "games-layout",
                ul { class: "games-roster", aria_label: "Roster",
                    for game in data.games.iter().cloned() {
                        RosterRow {
                            key: "{game.id}",
                            current: selected.as_ref().is_some_and(|open| open.id == game.id),
                            game,
                        }
                    }
                }
                if let Some(game) = selected {
                    GameDetail { game, tab: ui.games.tab }
                }
            }
        }
    }
}

#[component]
fn RosterRow(game: GameView, current: bool) -> Element {
    let memoria = use_memoria();
    let now = memoria.data.read().now;
    let id = game.id.clone();
    let bar = game.primary_energy().cloned();
    rsx! {
        li {
            button {
                r#type: "button",
                class: "roster-row",
                "data-game": game.id.clone(),
                "data-paused": game.paused.then_some("true"),
                aria_current: current.then_some("true"),
                style: "--card-ink: {game.color}",
                onclick: move |_| memoria.ui(UiAction::OpenGame(id.clone())),
                GameAvatar { game: game.clone(), size: 40 }
                span { class: "roster-text",
                    span { class: "roster-name", "{game.name}" }
                    span { class: "roster-meta",
                        if let Some(bar) = bar.clone() {
                            span { class: "numeral",
                                {bar.value.map_or_else(|| "—".to_string(), |value| value.to_string())}
                                "/{bar.cap}"
                            }
                        }
                        if let Some(reset) = game.next_reset {
                            span { class: "numeral", " · reset {countdown(reset - now)}" }
                        }
                    }
                }
                if let Some(bar) = bar {
                    ProgressBar { value: bar.fraction(), label: "{bar.name}", color: game.color.clone(), class: "roster-meter" }
                }
            }
        }
    }
}

/// A game's page: its header, its tabs, and the open tab's panel.
#[component]
pub fn GameDetail(game: GameView, tab: GameTab) -> Element {
    let memoria = use_memoria();
    let heading = format!("game-{}-title", game.id);
    let panel = format!("game-{}-panel", game.id);
    rsx! {
        section {
            class: "game-detail",
            "data-game": game.id.clone(),
            "data-tab": tab.id(),
            aria_labelledby: heading.clone(),
            style: "--game-ink: {game.color}; --game-accent: {game.accent}",
            header { class: "game-detail-head",
                button {
                    r#type: "button",
                    class: "game-detail-back",
                    aria_label: "Back to games",
                    onclick: move |_| memoria.ui(UiAction::CloseGame),
                    crate::primitives::Chevron { open: false }
                }
                GameAvatar { game: game.clone(), size: 52 }
                div { class: "game-detail-title",
                    h2 { id: heading, "{game.name}" }
                    span { class: "game-detail-meta",
                        if let Some(server) = game.server.clone() {
                            Badge { kind: "server", "{server}" }
                        }
                        if let Some(account) = game.account.clone() {
                            span { class: "game-detail-account", "{account}" }
                        }
                        if game.paused {
                            Badge { kind: "paused", "Paused" }
                        }
                    }
                }
            }
            SegmentedControl {
                label: "{game.name} sections",
                value: tab.id(),
                options: choice_options::<GameTab>(),
                class: "game-tabs",
                on_change: move |id: String| {
                    if let Some(tab) = GameTab::from_id(&id) {
                        memoria.ui(UiAction::SetGameTab(tab));
                    }
                },
            }
            div { id: panel, class: "game-tabpanel", role: "tabpanel", aria_label: tab.label(),
                match tab {
                    GameTab::Track => rsx! { TrackTab { game: game.clone() } },
                    GameTab::Quests => rsx! { ItemsTab { game: game.clone(), kinds: vec![BacklogKind::Story, BacklogKind::Quest] } },
                    GameTab::Achievements => rsx! { ItemsTab { game: game.clone(), kinds: vec![BacklogKind::Achievement] } },
                    GameTab::CodesEvents => rsx! { CodesEventsTab { game: game.clone() } },
                }
            }
        }
    }
}

/// Track: each bar with its reserve, then the daily and weekly checklists.
#[component]
fn TrackTab(game: GameView) -> Element {
    let memoria = use_memoria();
    let data = memoria.data.read().clone();
    let now = data.now;
    let tasks: Vec<TaskView> = data
        .tasks
        .iter()
        .filter(|task| task.game_id == game.id)
        .cloned()
        .collect();
    let daily: Vec<TaskView> = tasks
        .iter()
        .filter(|task| task.cadence == Cadence::Daily)
        .cloned()
        .collect();
    let weekly: Vec<TaskView> = tasks
        .iter()
        .filter(|task| task.cadence != Cadence::Daily)
        .cloned()
        .collect();
    rsx! {
        div { class: "track",
            for bar in game.energy.iter().cloned() {
                div { key: "{bar.id}", class: "track-energy", "data-full": bar.is_full().then_some("true"),
                    div { class: "track-energy-head",
                        span { class: "track-energy-name", "{bar.name}" }
                        span { class: "track-energy-value numeral",
                            b { {bar.value.map_or_else(|| "—".to_string(), |value| value.to_string())} }
                            "/{bar.cap}"
                        }
                        if let Some(full_at) = bar.full_at {
                            span { class: "track-energy-when numeral",
                                if full_at <= now {
                                    "full"
                                } else {
                                    "full {countdown(full_at - now)} · {clock(full_at, data.utc_offset_minutes)}"
                                }
                            }
                        }
                    }
                    ProgressBar { value: bar.fraction(), label: "{bar.name}", color: game.color.clone() }
                    for bank in bar.banks.iter().cloned() {
                        div { key: "{bank.label}", class: "track-bank",
                            span { class: "track-bank-label", "{bank.label}" }
                            ProgressBar { value: bank.fraction(), label: "{bank.label}", color: game.accent.clone() }
                            span { class: "numeral",
                                {bank.value.map_or_else(|| "—".to_string(), compact_count)}
                                "/{compact_count(bank.cap)}"
                            }
                        }
                    }
                }
            }
            Checklist { title: "Daily", tasks: daily, color: game.color.clone() }
            Checklist { title: "Weekly", tasks: weekly, color: game.color.clone() }
        }
    }
}

#[component]
fn Checklist(#[props(into)] title: String, tasks: Vec<TaskView>, #[props(into)] color: String) -> Element {
    let memoria = use_memoria();
    let now = memoria.data.read().now;
    if tasks.is_empty() {
        return rsx! {};
    }
    let done = tasks.iter().filter(|task| task.done).count();
    rsx! {
        section { class: "checklist", aria_label: "{title}",
            div { class: "checklist-rule",
                h3 { "{title}" }
                span { class: "numeral", "{done}/{tasks.len()}" }
            }
            ul {
                for task in tasks {
                    li { key: "{task.id}",
                        button {
                            r#type: "button",
                            class: "check-row",
                            "data-done": task.done.then_some("true"),
                            aria_pressed: aria_bool(task.done),
                            onclick: {
                                let id = task.id.clone();
                                move |_| memoria.dispatch(Intent::ToggleTask { task_id: id.clone() })
                            },
                            TickFace { checked: task.done, color: color.clone() }
                            span { class: "check-name", "{task.name}" }
                            if let Some(reset) = task.resets_at {
                                span { class: "check-when numeral", "{countdown(reset - now)}" }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// Quests or Achievements: the game's Backlog rows of those kinds.
#[component]
fn ItemsTab(game: GameView, kinds: Vec<BacklogKind>) -> Element {
    let memoria = use_memoria();
    let items: Vec<BacklogItem> = memoria
        .data
        .read()
        .backlog
        .iter()
        .filter(|item| item.game_id == game.id && kinds.contains(&item.kind))
        .cloned()
        .collect();
    if items.is_empty() {
        return rsx! {
            p { class: "aside game-empty", "Nothing tracked yet." }
        };
    }
    rsx! {
        ul { class: "item-list",
            for item in items {
                li {
                    key: "{item.id}",
                    class: "item-row",
                    "data-kind": item.kind.as_str(),
                    "data-child": item.parent.is_some().then_some("true"),
                    button {
                        r#type: "button",
                        class: "check-row",
                        "data-done": item.done.then_some("true"),
                        aria_pressed: aria_bool(item.done),
                        onclick: {
                            let id = item.id.clone();
                            move |_| memoria.dispatch(Intent::ToggleBacklogItem { item_id: id.clone() })
                        },
                        TickFace { checked: item.done, color: game.color.clone() }
                        span { class: "check-name", "{item.title}" }
                        if let Some((done, total)) = item.progress {
                            span { class: "check-when numeral", "{done}/{total}" }
                        }
                    }
                    if let Some((done, total)) = item.progress {
                        ProgressBar {
                            value: if total == 0 { 0.0 } else { f64::from(done) / f64::from(total) },
                            label: "{item.title} progress",
                            color: game.color.clone(),
                        }
                    }
                }
            }
        }
    }
}

/// Codes to redeem, then the game's live and coming events.
#[component]
fn CodesEventsTab(game: GameView) -> Element {
    let memoria = use_memoria();
    let data = memoria.data.read().clone();
    let now = data.now;
    let codes: Vec<_> = data
        .codes
        .iter()
        .filter(|code| code.game_id == game.id)
        .cloned()
        .collect();
    let mut events: Vec<_> = data
        .events
        .iter()
        .filter(|event| event.game_id == game.id && event.end > now)
        .cloned()
        .collect();
    events.sort_by_key(|event| event.end);
    rsx! {
        div { class: "codes-events",
            section { class: "codes", aria_label: "Codes",
                h3 { "Codes" }
                if codes.is_empty() {
                    p { class: "aside", "No codes." }
                }
                ul {
                    for code in codes {
                        li { key: "{code.code}", class: "code-row", "data-claimed": code.claimed.then_some("true"),
                            code { class: "code-text", "{code.code}" }
                            span { class: "code-reward", "{code.reward}" }
                            if let Some(expires) = code.expires {
                                span { class: "code-when numeral", "{countdown(expires - now)}" }
                            }
                            Pill {
                                selected: code.claimed,
                                label: "{code.code} claimed",
                                disabled: code.claimed,
                                onclick: {
                                    let text = code.code.clone();
                                    move |_| memoria.dispatch(Intent::ClaimCode { code: text.clone() })
                                },
                                if code.claimed { "Claimed" } else { "Claim" }
                            }
                        }
                    }
                }
            }
            section { class: "game-events", aria_label: "Events",
                h3 { "Events" }
                if events.is_empty() {
                    p { class: "aside", "Nothing live." }
                }
                ul { class: "cal-list",
                    for event in events {
                        EventRow { key: "{event.id}", event }
                    }
                }
            }
        }
    }
}
