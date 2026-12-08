//! One press for each Phase 0 capability, with its live status beside it.
//! Every control carries `data-shell` so a CDP check can find and press it.

use dioxus::desktop::window;
use dioxus::html::input_data::MouseButton;
use dioxus::prelude::*;

use crate::env::RuntimeEnv;
use crate::shell::{Command, ShellState};

#[component]
pub fn ShellStrip(
    shell: Signal<ShellState>,
    on_command: Callback<Command>,
    on_test_hotkey: Callback<()>,
    on_minimize: EventHandler,
    on_toggle_maximize: EventHandler,
    on_close: EventHandler,
) -> Element {
    let env = use_context::<RuntimeEnv>();
    let state = shell.read();
    let cdp = env
        .cdp_port
        .map_or_else(|| "off".to_string(), |port| format!(":{port}"));
    let pressed = |on: bool| if on { "true" } else { "false" };
    rsx! {
        section { class: "shell-strip", aria_label: "Shell controls",
            span { class: "shell-strip-label", "Shell" }
            button {
                class: "shell-chip",
                "data-shell": "snip",
                onclick: move |_| on_command.call(Command::OpenSnip),
                "Snip window"
            }
            button {
                class: "shell-chip",
                "data-shell": "close-to-tray",
                aria_pressed: pressed(state.close_to_tray),
                onclick: move |_| on_command.call(Command::CloseToTray),
                "Keep running when closed"
            }
            button {
                class: "shell-chip",
                "data-shell": "quiet",
                aria_pressed: pressed(state.quiet),
                onclick: move |_| on_command.call(Command::Quiet),
                "Quiet"
            }
            button {
                class: "shell-chip",
                "data-shell": "hotkey",
                onclick: move |_| on_test_hotkey.call(()),
                "Test hotkey"
            }
            span { class: "shell-divider" }
            button {
                class: "shell-chip",
                "data-shell": "drag",
                title: "Drag to move the window",
                onmousedown: move |event| {
                    if event.trigger_button() == Some(MouseButton::Primary) {
                        window().drag();
                    }
                },
                "Drag"
            }
            button { class: "shell-chip", "data-shell": "minimize", onclick: move |_| on_minimize.call(()), "Min" }
            button { class: "shell-chip", "data-shell": "maximize", onclick: move |_| on_toggle_maximize.call(()), "Max" }
            button { class: "shell-chip", "data-shell": "hide", onclick: move |_| on_command.call(Command::ToggleWindow), "Hide" }
            button { class: "shell-chip", "data-shell": "close", onclick: move |_| on_close.call(()), "Close" }
            span { class: "shell-divider" }
            span { class: "shell-status", "data-state": state.hotkey.data(), "data-shell-status": "hotkey",
                "Hotkey " b { "{state.hotkey.label()}" }
                if state.hotkey_presses > 0 { " ×{state.hotkey_presses}" }
            }
            span { class: "shell-status", "data-state": state.snip.data(), "data-shell-status": "snip",
                "Snip " b { "{state.snip.label()}" }
            }
            span { class: "shell-status", "data-shell-status": "cdp", "CDP " b { "{cdp}" } }
        }
    }
}
