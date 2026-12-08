//! Calendar: the same events three ways — Soonest (rows by what ends first),
//! Timeline (bars across the next two weeks) and Month (a grid of days).

use dioxus::prelude::*;

use crate::format::{CivilDate, DAY, Millis, Tone, countdown, day_start, local_day, weekday_initials};
use crate::model::{EventKind, EventPhase, EventView, GameView, Intent, Snapshot};
use crate::primitives::{Badge, GameAvatar, PageBar, Pill, SegmentedControl, TickFace, aria_bool, choice_options};
use crate::shell::use_memoria;
use crate::state::{CalendarMode, Choice, UiAction, UiState};

/// The Timeline's window: a day back, two weeks ahead.
pub const TIMELINE_BACK: Millis = DAY;
pub const TIMELINE_AHEAD: Millis = 14 * DAY;

/// The events the Calendar shows: not ended, not hidden, within the shared scope.
pub fn visible_events(data: &Snapshot, ui: &UiState) -> Vec<EventView> {
    let mut events: Vec<EventView> = data
        .events
        .iter()
        .filter(|event| event.end > data.now)
        .filter(|event| !ui.calendar.hidden_games.contains(&event.game_id))
        .filter(|event| ui.scope.as_ref().is_none_or(|scope| *scope == event.game_id))
        .filter(|event| data.game(&event.game_id).is_some())
        .cloned()
        .collect();
    events.sort_by_key(|event| (event.end, event.start));
    events
}

#[component]
pub fn CalendarView() -> Element {
    let memoria = use_memoria();
    let ui = memoria.ui.read().clone();
    let data = memoria.data.read().clone();
    let events = visible_events(&data, &ui);
    let live = events.iter().filter(|event| event.start <= data.now).count();
    rsx! {
        section { class: "page calendar-page", "data-mode": ui.calendar.mode.id(), aria_labelledby: "calendar-title",
            PageBar { title: "Calendar", meta: (live > 0).then(|| format!("{live} live")),
                SegmentedControl {
                    label: "Calendar view",
                    value: ui.calendar.mode.id(),
                    options: choice_options::<CalendarMode>(),
                    on_change: move |id: String| {
                        if let Some(mode) = CalendarMode::from_id(&id) {
                            memoria.ui(UiAction::SetCalendarMode(mode));
                        }
                    },
                }
            }
            GameFilter {}
            match ui.calendar.mode {
                CalendarMode::Soonest => rsx! { SoonestList { events: events.clone() } },
                CalendarMode::Timeline => rsx! { TimelineBoard { events: events.clone() } },
                CalendarMode::Month => rsx! { MonthBoard { events: events.clone() } },
            }
        }
    }
}

/// One pill per game; a pressed pill is shown. All brings every game back.
#[component]
fn GameFilter() -> Element {
    let memoria = use_memoria();
    let hidden = memoria.ui.read().calendar.hidden_games.clone();
    let games: Vec<GameView> = memoria.data.read().games.clone();
    rsx! {
        div { class: "cal-filters", role: "group", aria_label: "Games shown",
            Pill {
                selected: hidden.is_empty(),
                onclick: move |_| memoria.ui(UiAction::ShowAllCalendarGames),
                "All"
            }
            for game in games {
                Pill {
                    key: "{game.id}",
                    class: "cal-filter",
                    selected: !hidden.contains(&game.id),
                    tint: game.color.clone(),
                    onclick: {
                        let id = game.id.clone();
                        move |_| memoria.ui(UiAction::ToggleCalendarGame(id.clone()))
                    },
                    GameAvatar { game: game.clone(), size: 18 }
                    span { "{game.short_name()}" }
                }
            }
        }
    }
}

#[component]
fn SoonestList(events: Vec<EventView>) -> Element {
    let memoria = use_memoria();
    let now = memoria.data.read().now;
    let ending: Vec<EventView> = events
        .iter()
        .filter(|event| event.phase(now) == EventPhase::EndingSoon)
        .cloned()
        .collect();
    let active: Vec<EventView> = events
        .iter()
        .filter(|event| event.phase(now) == EventPhase::Active)
        .cloned()
        .collect();
    let mut upcoming: Vec<EventView> = events
        .iter()
        .filter(|event| event.phase(now) == EventPhase::Upcoming)
        .cloned()
        .collect();
    upcoming.sort_by_key(|event| event.start);
    if events.is_empty() {
        return rsx! {
            p { class: "cal-empty aside", "Nothing live or coming up." }
        };
    }
    rsx! {
        div { class: "cal-soonest",
            EventSection { key: "ending", id: "ending", title: "Ending soon", events: ending }
            EventSection { key: "active", id: "active", title: "Live", events: active }
            EventSection { key: "upcoming", id: "upcoming", title: "Upcoming", events: upcoming }
        }
    }
}

#[component]
fn EventSection(#[props(into)] id: String, #[props(into)] title: String, events: Vec<EventView>) -> Element {
    if events.is_empty() {
        return rsx! {};
    }
    let heading = format!("cal-{id}");
    rsx! {
        section { class: "cal-section", "data-section": id, aria_labelledby: heading.clone(),
            div { class: "cal-rule",
                h2 { id: heading, "{title}" }
                span { class: "numeral", "{events.len()}" }
            }
            ul { class: "cal-list",
                for event in events {
                    EventRow { key: "{event.id}", event }
                }
            }
        }
    }
}

/// One event: its game, its name, its kind's badge, a countdown pill and a tick.
#[component]
pub fn EventRow(event: EventView) -> Element {
    let memoria = use_memoria();
    let data = memoria.data.read();
    let now = data.now;
    let Some(game) = data.game(&event.game_id).cloned() else {
        return rsx! {};
    };
    drop(data);
    let phase = event.phase(now);
    let (left, edge) = match phase {
        EventPhase::Upcoming => (event.start - now, "starts"),
        _ => (event.end - now, "ends"),
    };
    let tone = match phase {
        EventPhase::Upcoming => Tone::Calm,
        _ if event.done => Tone::Idle,
        _ => Tone::of(Some(left)),
    };
    let id = event.id.clone();
    let label = if event.done {
        format!("{} done", event.name)
    } else {
        format!("Mark {} done", event.name)
    };
    rsx! {
        li {
            class: "cal-row",
            "data-phase": phase_id(phase),
            "data-kind": event.kind.as_str(),
            "data-done": event.done.then_some("true"),
            style: "--row-ink: {game.color}",
            GameAvatar { game: game.clone(), size: 32 }
            div { class: "cal-row-text",
                span { class: "cal-row-name", "{event.name}" }
                span { class: "cal-row-game",
                    "{game.name}"
                    if let Some(reward) = event.reward.clone() {
                        span { class: "cal-row-reward", " · {reward}" }
                    }
                }
            }
            if event.kind != EventKind::Event {
                Badge { kind: event.kind.as_str(), "{event.kind.label()}" }
            }
            span { class: "pill cal-countdown", "data-tone": tone.as_str(),
                b { class: "numeral", "{countdown(left)}" }
                span { class: "cal-countdown-edge", " {edge}" }
            }
            if phase != EventPhase::Upcoming {
                button {
                    r#type: "button",
                    class: "cal-tick",
                    aria_label: label,
                    aria_pressed: aria_bool(event.done),
                    onclick: move |_| memoria.dispatch(Intent::ToggleEvent { event_id: id.clone() }),
                    TickFace { checked: event.done, color: game.color.clone() }
                }
            }
        }
    }
}

fn phase_id(phase: EventPhase) -> &'static str {
    match phase {
        EventPhase::Upcoming => "upcoming",
        EventPhase::EndingSoon => "ending-soon",
        EventPhase::Active => "active",
        EventPhase::Ended => "ended",
    }
}

/// A fraction of the timeline's window, as a CSS percentage.
fn window_pct(at: Millis, from: Millis, span: Millis) -> f64 {
    ((at - from) as f64 / span as f64 * 100.0).clamp(0.0, 100.0)
}

#[component]
fn TimelineBoard(events: Vec<EventView>) -> Element {
    let memoria = use_memoria();
    let data = memoria.data.read().clone();
    let now = data.now;
    let offset = data.utc_offset_minutes;
    let from = day_start(local_day(now - TIMELINE_BACK, offset), offset);
    let span = TIMELINE_AHEAD + TIMELINE_BACK;
    let to = from + span;
    let now_fraction = window_pct(now, from, span) / 100.0;
    let days: Vec<(i64, f64)> = (0..(span / DAY))
        .step_by(2)
        .map(|n| {
            let day = local_day(from, offset) + n;
            (day, window_pct(day_start(day, offset), from, span))
        })
        .collect();
    let lanes: Vec<EventView> = events.into_iter().filter(|event| event.start < to).collect();
    rsx! {
        div { class: "cal-timeline", style: "--now: {now_fraction:.4}",
            div { class: "cal-ruler", aria_hidden: "true",
                for (day , pct) in days {
                    span { key: "{day}", class: "cal-tick-label numeral", style: "left: {pct:.2}%",
                        "{CivilDate::from_days(day).day}"
                    }
                }
            }
            ul { class: "cal-lanes",
                for event in lanes {
                    li {
                        key: "{event.id}",
                        class: "cal-lane",
                        "data-kind": event.kind.as_str(),
                        style: {
                            let ink = data.game(&event.game_id).map(|game| game.color.clone()).unwrap_or_default();
                            format!(
                                "--lane-ink: {ink}; --from: {:.2}%; --to: {:.2}%",
                                window_pct(event.start, from, span),
                                window_pct(event.end, from, span),
                            )
                        },
                        span { class: "cal-lane-name", "{event.name}" }
                        span { class: "cal-lane-track",
                            span { class: "cal-lane-bar",
                                span { class: "sr-only", "{countdown(event.end - now)} left" }
                            }
                        }
                    }
                }
            }
            span { class: "cal-now", aria_hidden: "true" }
        }
    }
}

#[component]
fn MonthBoard(events: Vec<EventView>) -> Element {
    let memoria = use_memoria();
    let data = memoria.data.read().clone();
    let offset = data.utc_offset_minutes;
    let today = CivilDate::of(data.now, offset);
    let first = CivilDate { day: 1, ..today };
    let lead = first.weekday();
    let first_day = first.to_days();
    let cells: Vec<(i64, CivilDate, Vec<EventView>)> = (0..i64::from(first.days_in_month()))
        .map(|n| {
            let day = first_day + n;
            let start = day_start(day, offset);
            let end = start + DAY;
            let on: Vec<EventView> = events
                .iter()
                .filter(|event| event.start < end && event.end > start)
                .cloned()
                .collect();
            (day, CivilDate::from_days(day), on)
        })
        .collect();
    let today_days = today.to_days();
    rsx! {
        div { class: "cal-month", aria_label: "{first.month_name()} {first.year}", role: "group",
            div { class: "cal-weekdays", aria_hidden: "true",
                for name in weekday_initials() {
                    span { key: "{name}", "{name}" }
                }
            }
            ol { class: "cal-days", style: "--lead: {lead}",
                for (day , date , on) in cells {
                    li {
                        key: "{day}",
                        class: "cal-day",
                        "data-today": (day == today_days).then_some("true"),
                        "data-past": (day < today_days).then_some("true"),
                        aria_label: format!("{}: {} events", date.label(), on.len()),
                        span { class: "cal-day-number numeral", "{date.day}" }
                        span { class: "cal-day-dots", aria_hidden: "true",
                            for event in on.iter().take(3) {
                                i {
                                    key: "{event.id}",
                                    style: {
                                        let ink = data.game(&event.game_id).map(|game| game.color.clone()).unwrap_or_default();
                                        format!("--dot: {ink}")
                                    },
                                }
                            }
                            if on.len() > 3 {
                                b { class: "numeral", "+{on.len() - 3}" }
                            }
                        }
                    }
                }
            }
        }
    }
}
