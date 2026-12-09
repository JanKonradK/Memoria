//! Shared controls and visual elements. Small, accessible, renderer-agnostic:
//! each is plain RSX over the class names in `assets/primitives.css`.

use dioxus::prelude::*;

use crate::format::{Millis, Tone, clock, countdown, percent};
use crate::model::GameView;
use crate::state::Choice;
use crate::styles::on_color;

/// `"true"` / `"false"`: ARIA states are strings, not HTML booleans.
pub fn aria_bool(value: bool) -> &'static str {
    if value { "true" } else { "false" }
}

/// `Today options` → `today-options`: a stable id from a label.
pub fn slug(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    out.trim_end_matches('-').to_string()
}

/// `base` plus a caller's extra classes, without a trailing space when there are none.
pub fn join_class(base: &str, extra: &str) -> String {
    let extra = extra.trim();
    if extra.is_empty() {
        base.to_string()
    } else {
        format!("{base} {extra}")
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ButtonKind {
    #[default]
    Ghost,
    Primary,
    Quiet,
    Danger,
}

impl ButtonKind {
    fn as_str(self) -> &'static str {
        match self {
            ButtonKind::Ghost => "ghost",
            ButtonKind::Primary => "primary",
            ButtonKind::Quiet => "quiet",
            ButtonKind::Danger => "danger",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Size {
    Sm,
    #[default]
    Md,
}

impl Size {
    fn as_str(self) -> &'static str {
        match self {
            Size::Sm => "sm",
            Size::Md => "md",
        }
    }
}

/// A button. `label` names it for assistive tech when its face is a glyph or a figure.
#[component]
pub fn Button(
    #[props(default)] kind: ButtonKind,
    #[props(default)] size: Size,
    #[props(into, default)] class: String,
    #[props(into)] label: Option<String>,
    pressed: Option<bool>,
    #[props(default)] disabled: bool,
    onclick: Option<EventHandler<MouseEvent>>,
    children: Element,
) -> Element {
    rsx! {
        button {
            r#type: "button",
            class: join_class("btn", &class),
            "data-kind": kind.as_str(),
            "data-size": size.as_str(),
            aria_label: label,
            aria_pressed: pressed.map(aria_bool),
            disabled,
            onclick: move |event| {
                if let Some(handler) = onclick {
                    handler.call(event);
                }
            },
            {children}
        }
    }
}

/// A rounded chip: a filter, a scope, a quick value. `selected` makes it a toggle.
#[component]
pub fn Pill(
    #[props(into, default)] class: String,
    #[props(into)] label: Option<String>,
    selected: Option<bool>,
    /// A game colour to tint it with.
    #[props(into)]
    tint: Option<String>,
    #[props(into)] haspopup: Option<String>,
    expanded: Option<bool>,
    #[props(default)] disabled: bool,
    onclick: Option<EventHandler<MouseEvent>>,
    children: Element,
) -> Element {
    let style = tint.map(|tint| format!("--pill-tint: {tint}"));
    rsx! {
        button {
            r#type: "button",
            class: join_class("pill", &class),
            style,
            aria_label: label,
            aria_pressed: selected.map(aria_bool),
            aria_haspopup: haspopup,
            aria_expanded: expanded.map(aria_bool),
            disabled,
            onclick: move |event| {
                if let Some(handler) = onclick {
                    handler.call(event);
                }
            },
            {children}
        }
    }
}

/// A small label: an event's kind, a connector's status.
#[component]
pub fn Badge(#[props(into)] kind: String, #[props(into, default)] class: String, children: Element) -> Element {
    rsx! {
        span { class: join_class("badge", &class), "data-kind": kind, {children} }
    }
}

/// A modal panel: a bottom sheet on a phone, a centred card on a wide window.
/// Escape, the close button and a press on the backdrop all close it, after a
/// short exit (`--dur-1`, none under reduced motion). Focus moves in on open,
/// Tab and Shift+Tab stay inside, and on close focus returns to whatever
/// opened it (nested sheets each remember their own opener).
#[component]
pub fn Sheet(
    open: bool,
    #[props(into)] title: String,
    on_close: EventHandler<()>,
    #[props(into, default)] class: String,
    #[props(default)] hide_title: bool,
    footer: Option<Element>,
    children: Element,
) -> Element {
    if !open {
        return rsx! {};
    }
    rsx! {
        SheetPanel { title, on_close, class, hide_title, footer, {children} }
    }
}

/// Waits out the exit, so `data-state="closed"` plays before the sheet goes:
/// `--dur-1`, or nothing under reduced motion. Done in the page, so it needs
/// no async runtime of the shell's own; without a page it resolves at once.
pub(crate) const EXIT_WAIT: &str = "const reduce = matchMedia('(prefers-reduced-motion: reduce)').matches; \
    const root = document.querySelector('.memoria-root') || document.documentElement; \
    const ms = reduce ? 0 : parseFloat(getComputedStyle(root).getPropertyValue('--dur-1')) || 120; \
    await new Promise((done) => setTimeout(done, ms)); return true;";

/// Remembers the opener on `window.__memoriaFocusStack`, moves focus into the
/// sheet and keeps Tab inside the topmost one.
fn sheet_arm_script(id: &str) -> String {
    format!(
        "const id = {id:?}; const sheet = document.getElementById(id); if (!sheet) return; \
         const stack = (window.__memoriaFocusStack ||= []); stack.push(document.activeElement); \
         const traps = (window.__memoriaSheetTraps ||= {{}}); \
         if (traps[id]) document.removeEventListener('keydown', traps[id], true); \
         const focusable = 'a[href],button:not([disabled]),input:not([disabled]),select:not([disabled]),textarea:not([disabled]),[tabindex]:not([tabindex=\"-1\"])'; \
         const trap = (event) => {{ \
           if (event.key !== 'Tab' || !sheet.isConnected) return; \
           const open = document.querySelectorAll('.sheet[role=dialog]'); \
           if (open[open.length - 1] !== sheet) return; \
           const items = [...sheet.querySelectorAll(focusable)].filter((el) => el.getClientRects().length > 0); \
           if (!items.length) {{ event.preventDefault(); sheet.focus(); return; }} \
           const first = items[0], last = items[items.length - 1], at = document.activeElement; \
           if (event.shiftKey && (at === first || at === sheet || !sheet.contains(at))) {{ event.preventDefault(); last.focus(); }} \
           else if (!event.shiftKey && (at === last || !sheet.contains(at))) {{ event.preventDefault(); first.focus(); }} \
         }}; \
         traps[id] = trap; document.addEventListener('keydown', trap, true); \
         sheet.focus({{ preventScroll: true }});"
    )
}

/// Drops the trap and hands focus back to the opener, or to the page's heading.
fn sheet_release_script(id: &str) -> String {
    format!(
        "const id = {id:?}; const traps = window.__memoriaSheetTraps || {{}}; \
         if (traps[id]) {{ document.removeEventListener('keydown', traps[id], true); delete traps[id]; }} \
         const opener = (window.__memoriaFocusStack || []).pop(); \
         requestAnimationFrame(() => {{ \
           const target = opener && opener.isConnected && opener !== document.body ? opener : document.querySelector('main h1'); \
           if (target && target.focus) target.focus({{ preventScroll: true }}); \
         }});"
    )
}

#[component]
fn SheetPanel(
    title: String,
    on_close: EventHandler<()>,
    class: String,
    hide_title: bool,
    footer: Option<Element>,
    children: Element,
) -> Element {
    let id = format!("sheet-{}", slug(&title));
    let title_id = format!("{id}-title");
    let mut closing = use_signal(|| false);
    let release = sheet_release_script(&id);
    use_drop(move || {
        document::eval(&release);
    });
    let mut close = move || {
        if *closing.peek() {
            return;
        }
        closing.set(true);
        spawn(async move {
            let _ = document::eval(EXIT_WAIT).join::<bool>().await;
            closing.set(false);
            on_close.call(());
        });
    };
    let arm = sheet_arm_script(&id);
    rsx! {
        div {
            class: join_class("sheet-layer", &class),
            "data-state": if closing() { "closed" } else { "open" },
            div {
                class: "sheet-scrim",
                "data-sheet-backdrop": "",
                aria_hidden: "true",
                onclick: move |_| close(),
            }
            div {
                id,
                class: "sheet",
                role: "dialog",
                aria_modal: "true",
                aria_labelledby: title_id.clone(),
                tabindex: "-1",
                onmounted: move |_| {
                    document::eval(&arm);
                },
                onkeydown: move |event: KeyboardEvent| {
                    if event.key() == Key::Escape {
                        event.stop_propagation();
                        close();
                    }
                },
                span { class: "sheet-grip", aria_hidden: "true" }
                header { class: "sheet-head",
                    h2 { id: title_id, class: if hide_title { "sr-only" } else { "sheet-title" }, "{title}" }
                    button {
                        r#type: "button",
                        class: "sheet-close",
                        aria_label: "Close",
                        onclick: move |_| close(),
                        CloseGlyph {}
                    }
                }
                div { class: "sheet-body", {children} }
                if let Some(footer) = footer {
                    footer { class: "sheet-foot", {footer} }
                }
            }
        }
    }
}

/// Closes the popover on a press anywhere outside its root (capture phase, so
/// nothing under it can swallow the press, and never prevented, so the press
/// still lands), moves focus to its first option, and sends focus back to the
/// trigger after an option is picked. Settles once disarmed.
fn popover_arm_script(panel_id: &str) -> String {
    format!(
        "const id = {panel_id:?}; const panel = document.getElementById(id); if (!panel) return; \
         const root = panel.closest('.popover'); const trigger = root && root.querySelector('.popover-trigger'); \
         const arms = (window.__memoriaPopovers ||= {{}}); \
         if (arms[id]) arms[id](); \
         await new Promise((settle) => {{ \
           const outside = (event) => {{ if (root && !root.contains(event.target)) {{ dioxus.send('outside'); disarm(); }} }}; \
           const picked = (event) => {{ if (event.target.closest('.popover-option')) setTimeout(() => trigger && trigger.focus({{ preventScroll: true }}), 0); }}; \
           const disarm = () => {{ document.removeEventListener('pointerdown', outside, true); panel.removeEventListener('click', picked); if (arms[id] === disarm) delete arms[id]; settle(); }}; \
           arms[id] = disarm; \
           document.addEventListener('pointerdown', outside, true); panel.addEventListener('click', picked); \
           const first = panel.querySelector('.popover-option[aria-pressed=\"true\"]') || panel.querySelector('.popover-option'); \
           if (first) first.focus({{ preventScroll: true }}); \
         }});"
    )
}

fn popover_disarm_script(panel_id: &str) -> String {
    format!("const disarm = (window.__memoriaPopovers || {{}})[{panel_id:?}]; if (disarm) disarm();")
}

/// A trigger with a small floating panel under it. Escape, a press outside or
/// picking an option closes it; Escape and a pick hand focus back to the
/// trigger, a press outside leaves it where the press put it.
#[component]
pub fn Popover(
    open: bool,
    #[props(into)] label: String,
    on_toggle: EventHandler<bool>,
    trigger: Element,
    #[props(into, default)] class: String,
    children: Element,
) -> Element {
    let panel_id = format!("popover-{}", slug(&label));
    let controls = panel_id.clone();
    let mut trigger_ref = use_signal(|| None::<std::rc::Rc<MountedData>>);
    rsx! {
        div {
            class: join_class("popover", &class),
            "data-open": open.then_some("true"),
            onkeydown: move |event: KeyboardEvent| {
                if open && event.key() == Key::Escape {
                    event.stop_propagation();
                    on_toggle.call(false);
                    if let Some(trigger) = trigger_ref.peek().clone() {
                        spawn(async move {
                            let _ = trigger.set_focus(true).await;
                        });
                    }
                }
            },
            button {
                r#type: "button",
                class: "popover-trigger",
                aria_haspopup: "dialog",
                aria_expanded: aria_bool(open),
                aria_controls: controls,
                onmounted: move |event| trigger_ref.set(Some(event.data())),
                onclick: move |_| on_toggle.call(!open),
                {trigger}
            }
            if open {
                PopoverPanel { id: panel_id, label, on_toggle, {children} }
            }
        }
    }
}

#[component]
fn PopoverPanel(id: String, label: String, on_toggle: EventHandler<bool>, children: Element) -> Element {
    let disarm = popover_disarm_script(&id);
    use_drop(move || {
        document::eval(&disarm);
    });
    let arm = popover_arm_script(&id);
    rsx! {
        div {
            id,
            class: "popover-panel",
            role: "dialog",
            aria_label: label,
            onmounted: move |_| {
                let mut watch = document::eval(&arm);
                spawn(async move {
                    if let Ok(reason) = watch.recv::<String>().await
                        && reason == "outside"
                    {
                        on_toggle.call(false);
                    }
                });
            },
            {children}
        }
    }
}

/// An on/off control with its visible name.
#[component]
pub fn Switch(
    checked: bool,
    #[props(into)] label: String,
    on_change: EventHandler<bool>,
    #[props(into)] hint: Option<String>,
    #[props(default)] disabled: bool,
) -> Element {
    rsx! {
        button {
            r#type: "button",
            class: "switch",
            role: "switch",
            aria_checked: aria_bool(checked),
            disabled,
            onclick: move |_| on_change.call(!checked),
            span { class: "switch-text",
                span { class: "switch-label", "{label}" }
                if let Some(hint) = hint {
                    span { class: "switch-hint", "{hint}" }
                }
            }
            span { class: "switch-track", aria_hidden: "true",
                span { class: "switch-thumb" }
            }
        }
    }
}

/// One option of a [`SegmentedControl`].
#[derive(Clone, Debug, PartialEq)]
pub struct SegOption {
    pub value: String,
    pub label: String,
}

impl SegOption {
    pub fn new(value: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            value: value.into(),
            label: label.into(),
        }
    }
}

/// Every option of a [`Choice`], for a segmented control.
pub fn choice_options<T: Choice>() -> Vec<SegOption> {
    T::ALL
        .iter()
        .map(|choice| SegOption::new(choice.id(), choice.label()))
        .collect()
}

/// Where the arrow keys, Home and End move the choice from `at` among `len`
/// options, wrapping round at either end. `None` for any other key.
pub fn segmented_step(key: &Key, at: usize, len: usize) -> Option<usize> {
    if len == 0 {
        return None;
    }
    let at = at.min(len - 1);
    match key {
        Key::ArrowLeft | Key::ArrowUp => Some((at + len - 1) % len),
        Key::ArrowRight | Key::ArrowDown => Some((at + 1) % len),
        Key::Home => Some(0),
        Key::End => Some(len - 1),
        _ => None,
    }
}

/// The sliding plate's box, relative to the control.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Thumb {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    /// Off for the first placement, so the plate never slides in from nowhere.
    slide: bool,
}

/// A row of mutually exclusive options: a radio group. The chosen one carries
/// `aria-checked` and is the one Tab stops on; the arrow keys, Home and End
/// move the choice (wrapping round) and focus with it. A plate slides behind
/// the chosen option once the control has been measured.
#[component]
pub fn SegmentedControl(
    #[props(into)] label: String,
    #[props(into)] value: String,
    options: Vec<SegOption>,
    on_change: EventHandler<String>,
    /// Stretch the options across the row.
    #[props(default)]
    fill: bool,
    #[props(into, default)] class: String,
) -> Element {
    let mut refs = use_signal(Vec::<Option<std::rc::Rc<MountedData>>>::new);
    let mut root = use_signal(|| None::<std::rc::Rc<MountedData>>);
    let mut thumb = use_signal(|| None::<Thumb>);
    let selected = options.iter().position(|option| option.value == value);
    let count = options.len();

    // Measures the chosen option against the control and moves the plate there.
    let mut measure = move |index: Option<usize>| {
        let Some(index) = index else {
            thumb.set(None);
            return;
        };
        let (Some(root_ref), Some(Some(option_ref))) = (root.peek().clone(), refs.peek().get(index).cloned()) else {
            return;
        };
        spawn(async move {
            let (Ok(outer), Ok(inner)) = (root_ref.get_client_rect().await, option_ref.get_client_rect().await) else {
                return;
            };
            let slide = thumb.peek().is_some();
            thumb.set(Some(Thumb {
                x: inner.origin.x - outer.origin.x,
                y: inner.origin.y - outer.origin.y,
                w: inner.size.width,
                h: inner.size.height,
                slide,
            }));
        });
    };
    use_effect(use_reactive!(|selected| measure(selected)));

    let values: Vec<String> = options.iter().map(|option| option.value.clone()).collect();
    let plate = (*thumb.read()).map(|t| {
        format!(
            "width: {:.2}px; height: {:.2}px; transform: translate({:.2}px, {:.2}px)",
            t.w, t.h, t.x, t.y
        )
    });
    let thumb_state = (*thumb.read()).map(|t| if t.slide { "slide" } else { "still" });
    rsx! {
        div {
            class: join_class("segmented", &class),
            role: "radiogroup",
            aria_label: label,
            "data-layout": if fill { "fill" } else { "fit" },
            "data-thumb": thumb_state,
            onmounted: move |event| {
                root.set(Some(event.data()));
                measure(selected);
            },
            onresize: move |_| measure(selected),
            onkeydown: move |event: KeyboardEvent| {
                let mods = event.modifiers();
                if mods.ctrl() || mods.meta() || mods.alt() || mods.shift() {
                    return;
                }
                let Some(next) = segmented_step(&event.key(), selected.unwrap_or(0), count) else {
                    return;
                };
                event.prevent_default();
                if let Some(value) = values.get(next) {
                    on_change.call(value.clone());
                }
                if let Some(Some(target)) = refs.peek().get(next).cloned() {
                    spawn(async move {
                        let _ = target.set_focus(true).await;
                    });
                }
            },
            if let Some(plate) = plate {
                span { class: "ui-pill-thumb", aria_hidden: "true", style: plate }
            }
            for (index, option) in options.into_iter().enumerate() {
                button {
                    key: "{option.value}",
                    r#type: "button",
                    class: "segmented-option",
                    role: "radio",
                    "data-value": option.value.clone(),
                    aria_checked: aria_bool(Some(index) == selected),
                    tabindex: if Some(index) == selected || (selected.is_none() && index == 0) { "0" } else { "-1" },
                    onmounted: move |event| {
                        let mut list = refs.write();
                        if list.len() <= index {
                            list.resize(index + 1, None);
                        }
                        list[index] = Some(event.data());
                        drop(list);
                        if Some(index) == selected {
                            measure(selected);
                        }
                    },
                    onclick: {
                        let picked = option.value.clone();
                        move |_| on_change.call(picked.clone())
                    },
                    "{option.label}"
                }
            }
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ProgressVariant {
    #[default]
    Bar,
    Ring,
}

/// A filled tube or a ring. `value` is a fraction; children sit inside a ring.
#[component]
pub fn ProgressBar(
    value: f64,
    #[props(into)] label: String,
    #[props(default)] variant: ProgressVariant,
    /// Ring diameter in pixels.
    #[props(default = 40)]
    size: u32,
    #[props(into)] color: Option<String>,
    #[props(into, default)] class: String,
    children: Element,
) -> Element {
    let pct = percent(value);
    let ink = color.map(|color| format!("--meter-ink: {color};")).unwrap_or_default();
    match variant {
        ProgressVariant::Bar => rsx! {
            span {
                class: join_class("progress", &class),
                role: "progressbar",
                aria_label: label,
                aria_valuemin: "0",
                aria_valuemax: "100",
                aria_valuenow: "{pct}",
                style: "{ink}--level: {value.clamp(0.0, 1.0)}",
                span { class: "progress-fill" }
            }
        },
        ProgressVariant::Ring => {
            let stroke = 4.0_f64;
            let radius = f64::from(size) / 2.0 - stroke / 2.0;
            let circumference = 2.0 * std::f64::consts::PI * radius;
            let offset = circumference * (1.0 - value.clamp(0.0, 1.0));
            let half = f64::from(size) / 2.0;
            rsx! {
                span {
                    class: join_class("progress-ring", &class),
                    role: "progressbar",
                    aria_label: label,
                    aria_valuemin: "0",
                    aria_valuemax: "100",
                    aria_valuenow: "{pct}",
                    style: "{ink}width: {size}px; height: {size}px",
                    svg {
                        width: "{size}",
                        height: "{size}",
                        view_box: "0 0 {size} {size}",
                        "aria-hidden": "true",
                        circle {
                            class: "progress-ring-track",
                            cx: "{half}",
                            cy: "{half}",
                            r: "{radius:.2}",
                            fill: "none",
                            stroke_width: "{stroke}",
                        }
                        circle {
                            class: "progress-ring-fill",
                            cx: "{half}",
                            cy: "{half}",
                            r: "{radius:.2}",
                            fill: "none",
                            stroke_width: "{stroke}",
                            stroke_linecap: "round",
                            stroke_dasharray: "{circumference:.2}",
                            stroke_dashoffset: "{offset:.2}",
                            transform: "rotate(-90 {half} {half})",
                        }
                    }
                    span { class: "progress-ring-face", {children} }
                }
            }
        }
    }
}

/// A split capsule: the countdown on one side, the clock it runs to on the other.
#[component]
pub fn CountdownCapsule(
    /// The deadline; `None` shows a dash.
    at: Option<Millis>,
    now: Millis,
    utc_offset_minutes: i32,
    #[props(default)] done: bool,
    #[props(into, default)] class: String,
) -> Element {
    let left = at.map(|at| at - now);
    let tone = if done { Tone::Idle } else { Tone::of(left) };
    let past = !done && left.is_some_and(|left| left <= 0);
    let face = match (done, left) {
        (true, _) => "Done".to_string(),
        (false, Some(left)) => countdown(left),
        (false, None) => "—".to_string(),
    };
    rsx! {
        span {
            class: join_class("capsule", &class),
            "data-tone": tone.as_str(),
            "data-past": past.then_some("true"),
            b { class: "capsule-left numeral", "{face}" }
            if let Some(at) = at {
                span { class: "capsule-clock numeral",
                    if past {
                        span { class: "sr-only", "since " }
                    }
                    "{clock(at, utc_offset_minutes)}"
                }
            }
        }
    }
}

/// A game's coin: its initials over its two identity colours, in whichever
/// ink reads on the first.
#[component]
pub fn GameAvatar(
    game: GameView,
    #[props(default = 36)] size: u32,
    /// Hidden from assistive tech where the name is already beside it.
    #[props(default = true)]
    decorative: bool,
) -> Element {
    let font = (size * 2) / 5;
    let ink = on_color(game.color.trim_start_matches('#'));
    rsx! {
        span {
            class: "game-avatar",
            "data-game": game.id.clone(),
            "data-paused": game.paused.then_some("true"),
            role: if decorative { None } else { Some("img") },
            aria_hidden: decorative.then_some("true"),
            aria_label: if decorative { None } else { Some(game.name.clone()) },
            style: "--logo-a: {game.color}; --logo-b: {game.accent}; --logo-on-a: {ink}; --avatar-size: {size}px; --avatar-font: {font}px",
            span { class: "game-avatar-initials", "{game.initials()}" }
        }
    }
}

/// A tick face: an empty ring, or a filled one with a check.
#[component]
pub fn TickFace(checked: bool, #[props(into)] color: Option<String>) -> Element {
    let style = color.map(|color| format!("--tick-ink: {color}"));
    rsx! {
        span {
            class: "tick-face",
            "data-checked": checked.then_some("true"),
            style,
            aria_hidden: "true",
            if checked {
                svg { view_box: "0 0 20 20", fill: "none", stroke: "currentColor", stroke_width: "2.2",
                    path { d: "m5 10.5 3.5 3.5L15 7", stroke_linecap: "round", stroke_linejoin: "round" }
                }
            }
        }
    }
}

/// The ✕ in a close button.
#[component]
pub fn CloseGlyph() -> Element {
    rsx! {
        svg {
            class: "icon",
            view_box: "0 0 20 20",
            width: "18",
            height: "18",
            fill: "none",
            stroke: "currentColor",
            stroke_width: "1.8",
            "aria-hidden": "true",
            path { d: "M5 5l10 10M15 5 5 15", stroke_linecap: "round" }
        }
    }
}

/// A chevron that turns when its section opens.
#[component]
pub fn Chevron(open: bool) -> Element {
    rsx! {
        svg {
            class: "icon chevron",
            "data-open": open.then_some("true"),
            view_box: "0 0 20 20",
            width: "16",
            height: "16",
            fill: "none",
            stroke: "currentColor",
            stroke_width: "1.8",
            "aria-hidden": "true",
            path { d: "m7 5 5 5-5 5", stroke_linecap: "round", stroke_linejoin: "round" }
        }
    }
}

/// A page's own top bar: its name (`<slug>-title`, for the page's label), a quiet figure, then its controls.
#[component]
pub fn PageBar(
    #[props(into)] title: String,
    #[props(into)] meta: Option<String>,
    #[props(into, default)] class: String,
    children: Element,
) -> Element {
    let id = format!("{}-title", slug(&title));
    rsx! {
        header { class: join_class("page-bar", &class),
            div { class: "page-title",
                h1 { id, tabindex: "-1", "{title}" }
                if let Some(meta) = meta {
                    span { class: "page-title-meta numeral", "{meta}" }
                }
            }
            div { class: "page-bar-end", {children} }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slugs_are_stable() {
        assert_eq!(slug("Today options"), "today-options");
        assert_eq!(slug("  Codes & Events "), "codes-events");
    }
}
