//! Today Steps in RSX, with the app's markup and class names
//! (TodaySteps.tsx, StepRow.tsx) so its stylesheet applies unchanged.

use dioxus::document;
use dioxus::prelude::*;
use jiff::tz::TimeZone;

use crate::energy::{compact_count, countdown, hhmm};
use crate::look::Look;
use crate::today::{Bank, BankKind, Game, Group, GroupKind, Step, StepKind, Today, list_names};
use crate::ui::now_ms;

/// The quick values under a reading.
const QUICK_ADD: i64 = 20;

#[component]
pub fn TodaySteps(today: Signal<Today>, now: ReadSignal<i64>, look: ReadSignal<Look>) -> Element {
    let zone = use_hook(TimeZone::system);
    let mut done_open = use_signal(|| false);
    let now = now();
    let light = look().theme() == "light";
    let (plan, games) = {
        let state = today.read();
        (state.plan(now), state.games.clone())
    };
    let mut number = 1;
    let groups: Vec<(Group, usize, String, String)> = plan
        .groups
        .into_iter()
        .map(|group| {
            let (title, sub) = group.title(&games, &zone, now);
            let start = number;
            number += group.steps.len();
            (group, start, title, sub)
        })
        .collect();
    let row = |step: &Step, kind: GroupKind| {
        let game = games[step.game].clone();
        rsx! {
            StepRow {
                key: "{step.key}",
                step: step.clone(),
                group: kind,
                game,
                now,
                light,
                clock: hhmm(step.at, &zone),
                today,
            }
        }
    };
    let done_preview = {
        let mut names: Vec<String> = plan
            .done
            .iter()
            .take(2)
            .map(|s| format!("{} {}", games[s.game].short, s.what()))
            .collect();
        if plan.done.len() > 2 {
            names.push(format!("{} more", plan.done.len() - 2));
        }
        list_names(&names)
    };

    rsx! {
        div { class: "today-steps-body",
            div { class: "today-steps",
                for (group, start, title, sub) in groups {
                    section {
                        key: "{group.key}",
                        class: "today-steps-group",
                        "data-quiet": group.quiet().then_some("true"),
                        aria_labelledby: "today-group-{group.key}",
                        if group.quiet() {
                            h2 { id: "today-group-{group.key}", class: "sr-only", "{title}" }
                        } else {
                            div { class: "today-steps-rule",
                                h2 { id: "today-group-{group.key}", "data-tone": "calm", "{title}" }
                                if !sub.is_empty() { span { "{sub}" } }
                            }
                        }
                        ol { start: "{start}", class: "today-steps-list",
                            for step in group.steps.iter() { {row(step, group.kind)} }
                        }
                    }
                }
                if !plan.other.is_empty() {
                    section { class: "today-steps-group today-steps-other", aria_labelledby: "today-group-other-bars",
                        div { class: "today-steps-rule",
                            h2 { id: "today-group-other-bars", "data-tone": "calm", "Other bars" }
                        }
                        ul { class: "today-steps-list",
                            for step in plan.other.iter() { {row(step, GroupKind::Later)} }
                        }
                    }
                }
                if !plan.done.is_empty() {
                    section { class: "today-steps-done", aria_label: "Done today",
                        button {
                            r#type: "button",
                            class: "today-steps-done-toggle",
                            aria_expanded: if done_open() { "true" } else { "false" },
                            aria_controls: "today-done-list",
                            onclick: move |_| done_open.toggle(),
                            svg { view_box: "0 0 20 20", width: "16", height: "16", fill: "none", stroke: "currentColor", "aria-hidden": "true",
                                path { d: "m7 5 5 5-5 5", stroke_linecap: "round", stroke_linejoin: "round" }
                            }
                            span { "Done today · " span { class: "numeral", "{plan.done.len()}" } }
                            if !done_open() { span { style: "color: var(--color-muted)", " · {done_preview}" } }
                        }
                        if done_open() {
                            ul { id: "today-done-list", class: "today-steps-list",
                                for step in plan.done.iter() { {row(step, GroupKind::Reset)} }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn StepRow(
    step: Step,
    group: GroupKind,
    game: Game,
    now: i64,
    light: bool,
    clock: String,
    today: Signal<Today>,
) -> Element {
    let ink = if light { game.ink_light } else { game.ink };
    let tone = step.tone(now);
    let left = step.at - now;
    let when_id = format!("today-step-when-{}", step.key.replace(':', "-"));
    let what = step.what();
    let subtitle = step.subtitle(group);
    let kind = match step.kind {
        StepKind::Energy { .. } => "energy",
        StepKind::Task { .. } => "task",
    };
    rsx! {
        li {
            class: "today-step",
            "data-step": "{step.key}",
            "data-kind": kind,
            "data-done": step.done.then_some("true"),
            "data-tone": (!step.done).then_some(tone.data()),
            style: "--step-ink: {ink}",
            div { class: "today-step-head",
                span { class: "today-step-brand", "aria-hidden": "true",
                    GameLogo { game: game.clone(), ink }
                    span { class: "today-step-brand-copy",
                        span { class: "today-step-brand-name", "{game.name}" }
                    }
                }
                span {
                    id: "{when_id}",
                    class: "today-step-when numeral",
                    "data-tone": tone.data(),
                    "data-past": (!step.done && left <= 0).then_some("true"),
                    span { class: "today-step-when-pill",
                        b { class: "today-step-when-left", if step.done { "Done" } else { "{countdown(left)}" } }
                        span { class: "today-step-when-clock", "{clock}" }
                    }
                }
            }
            div { class: "today-step-tile",
                button { r#type: "button", class: "today-step-open", aria_describedby: "{when_id}",
                    span { class: "today-step-text",
                        span { class: "today-step-what", "{what}" }
                        " "
                        span { class: "today-step-why",
                            span { class: "sr-only", "{game.name} · " }
                            b { style: "color: {ink}", "{subtitle}" }
                        }
                    }
                }
                match &step.kind {
                    StepKind::Energy { resource, name, value, cap, bank, .. } => rsx! {
                        EnergyControl {
                            resource: *resource,
                            name: *name,
                            value: *value,
                            cap: *cap,
                            bank: bank.clone(),
                            ink,
                            bank_ink: game.support,
                            today,
                        }
                    },
                    StepKind::Task { task, .. } => {
                        let task = *task;
                        rsx! {
                            span { class: "today-step-ctl",
                                button {
                                    r#type: "button",
                                    class: "today-step-tick",
                                    aria_label: "Mark {what} done",
                                    aria_pressed: if step.done { "true" } else { "false" },
                                    "data-task": task,
                                    onclick: move |_| {
                                        today.write().toggle_task(task);
                                    },
                                    Tick { checked: step.done, ink }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn GameLogo(game: Game, ink: &'static str) -> Element {
    rsx! {
        span {
            class: "game-logo",
            style: "--logo-a: {ink}; --logo-b: {game.support}; --logo-size: 36px",
            span { class: "game-logo-face", "{game.monogram}" }
        }
    }
}

/// Tick in primitives.tsx: a ring, filled with a check once done.
#[component]
fn Tick(checked: bool, ink: &'static str) -> Element {
    rsx! {
        span { class: "tick today-tick-face", "aria-hidden": "true",
            svg { width: "20", height: "20", view_box: "0 0 20 20",
                if checked {
                    g { class: "check-pop",
                        circle { cx: "10", cy: "10", r: "9", fill: ink }
                        path {
                            d: "M6 10.5L8.8 13.2 14 7",
                            fill: "none",
                            stroke: "var(--color-surface-0)",
                            stroke_width: "2.4",
                            stroke_linecap: "round",
                            stroke_linejoin: "round",
                        }
                    }
                }
                circle {
                    cx: "10",
                    cy: "10",
                    r: "9",
                    fill: "none",
                    stroke: if checked { ink } else { "var(--tick-idle)" },
                    stroke_width: "var(--tick-ring-width)",
                }
            }
        }
    }
}

/// ENERGY_STEP_KEYS in EnergyRow.tsx: A/S/D/F step a typed reading.
fn step_key(key: &Key) -> Option<i64> {
    match key {
        Key::Character(c) => match c.to_ascii_lowercase().as_str() {
            "a" => Some(-10),
            "s" => Some(-1),
            "d" => Some(1),
            "f" => Some(10),
            _ => None,
        },
        _ => None,
    }
}

/// Digits only, as the app's field keeps them.
fn digits(text: &str) -> String {
    text.chars().filter(char::is_ascii_digit).take(6).collect()
}

/// The reading, as the card enters it: type it, step it, or a quick value.
/// Enter commits even an unchanged value, a blur commits only an edit, and
/// Escape throws the draft away.
#[component]
fn EnergyControl(
    resource: &'static str,
    name: &'static str,
    value: u32,
    cap: u32,
    bank: Option<Bank>,
    ink: &'static str,
    bank_ink: &'static str,
    today: Signal<Today>,
) -> Element {
    let mut draft = use_signal(|| None::<String>);
    let shown = draft().unwrap_or_else(|| value.to_string());
    let mut commit = move |text: Option<String>| {
        if let Some(parsed) = text.and_then(|t| t.parse::<u32>().ok()) {
            today.write().set_energy(resource, parsed, now_ms());
        }
        draft.set(None);
    };
    let mut step_by = move |delta: i64| {
        today.write().step_energy(resource, delta, now_ms());
        draft.set(None);
    };
    rsx! {
        span { class: "today-step-ctl",
            span { class: "today-step-energy",
                span { class: "energy-value-stepper",
                    button {
                        r#type: "button",
                        class: "energy-step",
                        aria_label: "Decrease {name}",
                        onmousedown: move |event| event.prevent_default(),
                        onclick: move |_| step_by(-1),
                        "−"
                    }
                    span { class: "energy-value-box",
                        input {
                            class: "energy-value-input",
                            value: "{shown}",
                            inputmode: "numeric",
                            aria_label: "{name} current value",
                            "data-resource": resource,
                            style: "color: {ink}",
                            onfocus: move |_| {
                                draft.set(Some(value.to_string()));
                                document::eval("document.activeElement?.select?.()");
                            },
                            oninput: move |event| draft.set(Some(digits(&event.value()))),
                            onkeydown: move |event| {
                                if let Some(delta) = step_key(&event.key()).filter(|_| !event.modifiers().ctrl()) {
                                    event.prevent_default();
                                    step_by(delta);
                                    return;
                                }
                                match event.key() {
                                    Key::Enter => {
                                        commit(Some(draft().unwrap_or_else(|| value.to_string())));
                                        document::eval("document.activeElement?.select?.()");
                                    }
                                    Key::Escape => {
                                        draft.set(None);
                                        document::eval("document.activeElement?.blur?.()");
                                    }
                                    _ => {}
                                }
                            },
                            onblur: move |_| {
                                let edited = draft().filter(|text| !text.is_empty() && *text != value.to_string());
                                commit(edited);
                            },
                        }
                        span { class: "energy-value-cap", "/{cap}" }
                    }
                    button {
                        r#type: "button",
                        class: "energy-step",
                        aria_label: "Increase {name}",
                        onmousedown: move |event| event.prevent_default(),
                        onclick: move |_| step_by(1),
                        "+"
                    }
                }
                if let Some(bank) = bank { BankMeter { bank, color: bank_ink, owner: name } }
            }
        }
        div { class: "today-step-tray", "data-desktop": "", role: "group", aria_label: "{name} quick changes",
            button {
                r#type: "button",
                class: "today-step-chip numeral",
                "data-quick": "add",
                aria_label: "Add {QUICK_ADD} {name}",
                onmousedown: move |event| event.prevent_default(),
                onclick: move |_| step_by(QUICK_ADD),
                "+{QUICK_ADD}"
            }
            button {
                r#type: "button",
                class: "today-step-chip",
                "data-quick-set": "",
                "data-quick": "full",
                aria_label: "{name} full",
                onmousedown: move |event| event.prevent_default(),
                onclick: move |_| {
                    today.write().fill(resource, now_ms());
                    draft.set(None);
                },
                "Full"
            }
        }
    }
}

/// The bar's second row: what banks its overflow (BankMeter in StepRow.tsx).
#[component]
fn BankMeter(bank: Bank, color: &'static str, owner: &'static str) -> Element {
    let fill = match bank.value {
        Some(value) if bank.cap > 0 => (f64::from(value) / f64::from(bank.cap)).min(1.0),
        _ => 0.0,
    };
    let figure = bank.value.map_or_else(|| "—".to_string(), compact_count);
    let read = bank
        .value
        .map_or_else(|| "not read yet".to_string(), |v| format!("{v} of {}", bank.cap));
    let kind = match bank.kind {
        BankKind::Reserve => "reserve",
        BankKind::Counter => "counter",
    };
    rsx! {
        span {
            class: "today-step-bank",
            title: "{bank.label} for {owner}",
            "data-full": bank.full.then_some("true"),
            "data-bank": kind,
            span { class: "today-step-bank-tube meter", "aria-hidden": "true", style: "--meter-ink: {color}",
                i { style: "transform: scaleX({fill}); background: {color}" }
            }
            span { class: "today-step-bank-figure numeral", "aria-hidden": "true",
                b { "{figure}" }
                "/{compact_count(bank.cap)}"
            }
            span { class: "sr-only", "{bank.label}: {read}" }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_readings_keep_digits_and_step_keys_follow_the_app() {
        assert_eq!(digits("2a4 0"), "240");
        assert_eq!(digits("12345678"), "123456");
        assert_eq!(step_key(&Key::Character("A".into())), Some(-10));
        assert_eq!(step_key(&Key::Character("f".into())), Some(10));
        assert_eq!(step_key(&Key::Character("x".into())), None);
        assert_eq!(step_key(&Key::Enter), None);
    }

    #[test]
    fn the_list_renders_the_sample_to_html() {
        fn harness() -> Element {
            let today = use_signal(|| Today::sample(1_765_000_000_000));
            let now = use_signal(|| 1_765_000_000_000_i64);
            let look = use_signal(Look::default);
            rsx! { TodaySteps { today, now, look } }
        }
        let mut dom = VirtualDom::new(harness);
        dom.rebuild_in_place();
        let html = dioxus_ssr::render(&dom);
        assert!(html.contains("today-steps-list"));
        assert_eq!(
            html.matches("class=\"today-step\"").count(),
            10,
            "ten open rows; the done fold stays shut"
        );
        assert!(html.contains("Trailblaze Power"));
        assert!(html.contains("data-tone=\"danger\""));
        assert!(html.contains("Done today"));
    }
}
