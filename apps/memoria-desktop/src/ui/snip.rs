//! The snip overlay: the second window's root. Drag a region over the dimmed
//! screen (the pointer is captured, so the drag survives leaving the window);
//! release sends it to the main window, Escape cancels. Signals do not
//! cross VirtualDoms, so it reports over a channel the main window drains.

use dioxus::desktop::use_window;
use dioxus::document;
use dioxus::html::input_data::MouseButton;
use dioxus::prelude::*;
use futures_channel::mpsc::UnboundedSender;

use crate::assets;
use crate::shell::{SnipEvent, drag_rect, drag_to_screen};
use crate::window::SNIP_TITLE;

#[derive(Props, Clone)]
pub struct SnipProps {
    pub events: UnboundedSender<SnipEvent>,
    /// The covered monitor's top-left, in physical screen pixels.
    pub origin: (i32, i32),
}

impl PartialEq for SnipProps {
    fn eq(&self, other: &Self) -> bool {
        self.origin == other.origin && self.events.same_receiver(&other.events)
    }
}

/// Captures `pointer` to the overlay's root, so the drag is never lost to the
/// edge of the window or a fast flick.
pub fn capture_script(pointer: i32) -> String {
    format!("try {{ document.querySelector('.snip-root').setPointerCapture({pointer}); }} catch (_) {{}}")
}

#[allow(non_snake_case)]
pub fn SnipOverlay(props: SnipProps) -> Element {
    assets::use_memoria_assets();
    let desktop = use_window();
    let mut start = use_signal(|| None::<(f64, f64)>);
    let mut end = use_signal(|| None::<(f64, f64)>);
    let events = props.events.clone();
    use_hook(move || {
        // Names the CDP target; the native title is set on the window.
        document::eval(&format!("document.title={SNIP_TITLE:?};"));
        let _ = events.unbounded_send(SnipEvent::Opened);
    });

    let events = props.events.clone();
    let origin = props.origin;
    let finish = use_callback(move |region: Option<(f64, f64, f64, f64)>| {
        let event = region
            .and_then(|(ax, ay, bx, by)| drag_to_screen((ax, ay), (bx, by), desktop.scale_factor(), origin))
            .map_or(SnipEvent::Cancelled, SnipEvent::Region);
        let _ = events.unbounded_send(event);
        desktop.close();
    });
    let drag = start().zip(end());
    let selection = drag.map(|(a, b)| drag_rect(a, b));
    let mut reset = move || {
        start.set(None);
        end.set(None);
    };
    let commit = move || match start().zip(end()) {
        Some((a, b)) => finish.call(Some((a.0, a.1, b.0, b.1))),
        None => finish.call(None),
    };

    rsx! {
        div {
            class: "snip-root",
            tabindex: "0",
            "data-dragging": start().is_some().then_some("true"),
            onmounted: move |element| async move {
                let _ = element.set_focus(true).await;
            },
            onkeydown: move |event| match event.key() {
                Key::Escape => finish.call(None),
                Key::Enter if drag.is_some() => commit(),
                _ => {}
            },
            // Pointer events with capture: the drag keeps following the
            // pointer wherever it goes until it is released, and a lost
            // capture (another window, a cancelled touch) starts over.
            onpointerdown: move |event| {
                if event.trigger_button() != Some(MouseButton::Primary) {
                    return;
                }
                let point = event.client_coordinates();
                start.set(Some((point.x, point.y)));
                end.set(Some((point.x, point.y)));
                document::eval(&capture_script(event.pointer_id()));
            },
            onpointermove: move |event| {
                if start.peek().is_some() {
                    let point = event.client_coordinates();
                    end.set(Some((point.x, point.y)));
                }
            },
            onpointerup: move |event| {
                if start.peek().is_none() {
                    return;
                }
                let point = event.client_coordinates();
                end.set(Some((point.x, point.y)));
                match start().map(|a| drag_to_screen(a, (point.x, point.y), 1.0, (0, 0))) {
                    Some(Some(_)) => commit(),
                    // A click, not a drag: start again.
                    _ => reset(),
                }
            },
            onpointercancel: move |_| reset(),
            onlostpointercapture: move |_| reset(),
            match selection {
                Some((left, top, width, height)) => rsx! {
                    div {
                        class: "snip-box",
                        style: "left:{left}px;top:{top}px;width:{width}px;height:{height}px",
                        span { class: "snip-size numeral", "{width.round()}×{height.round()}" }
                    }
                },
                None => rsx! { div { class: "snip-dim" } },
            }
            div { class: "snip-bar", role: "toolbar", aria_label: "Screen capture",
                span { role: "status", "Drag around a number" }
                button {
                    r#type: "button",
                    "data-snip": "cancel",
                    onpointerdown: move |event| event.stop_propagation(),
                    onclick: move |_| finish.call(None),
                    "Cancel (Esc)"
                }
            }
        }
    }
}
