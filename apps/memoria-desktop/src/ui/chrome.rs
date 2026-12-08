//! The title bar (WindowChrome.tsx) and the frameless window's resize edges.
//! `app-region: drag` hands the bar to Windows; the mouse-down fallback moves
//! the window where a WebView2 runtime lacks non-client region support.

use dioxus::desktop::window;
use dioxus::html::input_data::MouseButton;
use dioxus::prelude::*;

use crate::window::{Edge, is_double_press};

/// Segoe Fluent Icons, as DESKTOP_CHROME_GLYPHS in app/src/desktop-host.ts.
const MINIMIZE: &str = "\u{E921}";
const MAXIMIZE: &str = "\u{E922}";
const RESTORE: &str = "\u{E923}";
const CLOSE: &str = "\u{E8BB}";

#[component]
pub fn WindowChrome(
    title: String,
    maximized: bool,
    focused: bool,
    on_minimize: EventHandler,
    on_toggle_maximize: EventHandler,
    on_close: EventHandler,
) -> Element {
    let mut last_press = use_signal(|| None::<u64>);
    let keep = |event: MouseEvent| event.stop_propagation();
    rsx! {
        div {
            class: "window-chrome",
            "data-window-chrome": "",
            "data-active": focused.then_some("true"),
            onmousedown: move |event| {
                if event.trigger_button() != Some(MouseButton::Primary) {
                    return;
                }
                let now = crate::ui::now_ms().max(0) as u64;
                if is_double_press(last_press(), now) {
                    last_press.set(None);
                    on_toggle_maximize.call(());
                } else {
                    last_press.set(Some(now));
                    window().drag();
                }
            },
            span { class: "window-chrome-title", "aria-hidden": "true", "{title}" }
            div { class: "window-chrome-buttons",
                button {
                    r#type: "button",
                    tabindex: "-1",
                    aria_label: "Minimize",
                    "data-chrome": "minimize",
                    onmousedown: keep,
                    onclick: move |_| on_minimize.call(()),
                    span { "aria-hidden": "true", {MINIMIZE} }
                }
                button {
                    r#type: "button",
                    tabindex: "-1",
                    aria_label: if maximized { "Restore" } else { "Maximize" },
                    "data-chrome": "maximize",
                    onmousedown: keep,
                    onclick: move |_| on_toggle_maximize.call(()),
                    span { "aria-hidden": "true", {if maximized { RESTORE } else { MAXIMIZE }} }
                }
                button {
                    r#type: "button",
                    tabindex: "-1",
                    aria_label: "Close",
                    "data-close": "",
                    "data-chrome": "close",
                    onmousedown: keep,
                    onclick: move |_| on_close.call(()),
                    span { "aria-hidden": "true", {CLOSE} }
                }
            }
        }
    }
}

/// Thin handles on every edge and corner; tao resizes from each.
#[component]
pub fn ResizeEdges() -> Element {
    rsx! {
        for edge in Edge::ALL {
            div {
                key: "{edge.class()}",
                class: "resize-edge {edge.class()}",
                "aria-hidden": "true",
                onmousedown: move |event| {
                    if event.trigger_button() == Some(MouseButton::Primary) {
                        let _ = window().drag_resize_window(edge.direction());
                    }
                },
            }
        }
    }
}
