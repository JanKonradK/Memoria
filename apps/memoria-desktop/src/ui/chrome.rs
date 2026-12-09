//! The frameless top edge (WindowChrome.tsx) and the window's resize edges: a
//! drag band with three thin caption pills, no title strip.
//! `app-region: drag` hands the band to Windows; the mouse-down fallback moves
//! the window where a WebView2 runtime lacks non-client region support.

use dioxus::desktop::window;
use dioxus::html::input_data::MouseButton;
use dioxus::prelude::*;

use crate::window::{Edge, is_double_press};

/// The caption glyphs (CaptionGlyph.tsx).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Glyph {
    Minimize,
    Maximize,
    Restore,
    Close,
}

/// Thin strokes on a 12px grid, so a 1.4px line lands crisp.
#[component]
pub fn CaptionGlyph(kind: Glyph) -> Element {
    rsx! {
        svg {
            width: "12",
            height: "12",
            view_box: "0 0 12 12",
            fill: "none",
            stroke: "currentColor",
            stroke_width: "1.4",
            stroke_linecap: "round",
            stroke_linejoin: "round",
            "aria-hidden": "true",
            "focusable": "false",
            match kind {
                Glyph::Minimize => rsx! {
                    path { d: "M2.5 6h7" }
                },
                Glyph::Maximize => rsx! {
                    rect { x: "2.5", y: "2.5", width: "7", height: "7", rx: "1.75" }
                },
                Glyph::Restore => rsx! {
                    rect { x: "2.25", y: "4", width: "5.75", height: "5.75", rx: "1.5" }
                    path { d: "M4.25 2.25h3.75a1.75 1.75 0 0 1 1.75 1.75v3.75" }
                },
                Glyph::Close => rsx! {
                    path { d: "m3 3 6 6m0-6-6 6" }
                },
            }
        }
    }
}

#[component]
pub fn WindowChrome(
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
            div { class: "window-chrome-buttons",
                button {
                    r#type: "button",
                    tabindex: "-1",
                    aria_label: "Minimize",
                    "data-chrome": "minimize",
                    onmousedown: keep,
                    onclick: move |_| on_minimize.call(()),
                    CaptionGlyph { kind: Glyph::Minimize }
                }
                button {
                    r#type: "button",
                    tabindex: "-1",
                    aria_label: if maximized { "Restore" } else { "Maximize" },
                    "data-chrome": "maximize",
                    onmousedown: keep,
                    onclick: move |_| on_toggle_maximize.call(()),
                    CaptionGlyph { kind: if maximized { Glyph::Restore } else { Glyph::Maximize } }
                }
                button {
                    r#type: "button",
                    tabindex: "-1",
                    aria_label: "Close",
                    "data-close": "",
                    "data-chrome": "close",
                    onmousedown: keep,
                    onclick: move |_| on_close.call(()),
                    CaptionGlyph { kind: Glyph::Close }
                }
            }
        }
    }
}

/// Handles on every edge and corner; tao resizes from each.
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

#[cfg(test)]
mod tests {
    use super::*;

    fn glyph(kind: Glyph) -> String {
        dioxus_ssr::render_element(rsx! {
            CaptionGlyph { kind }
        })
    }

    #[test]
    fn caption_glyphs_are_thin_twelve_pixel_strokes() {
        for kind in [Glyph::Minimize, Glyph::Maximize, Glyph::Restore, Glyph::Close] {
            let svg = glyph(kind);
            assert!(svg.contains("viewBox=\"0 0 12 12\""), "{svg}");
            assert!(svg.contains("stroke-width=\"1.4\""), "{svg}");
            assert!(svg.contains("stroke-linecap=\"round\""), "{svg}");
        }
        assert!(glyph(Glyph::Restore).contains("<rect"));
    }
}
