//! The main window's root. Owns the shell state and applies its effects to
//! the real windows: the tray, the global shortcut, the snip overlay, the
//! title bar and the look.

use std::rc::Rc;
use std::time::Duration;

use dioxus::desktop::tao::event::{Event, WindowEvent};
use dioxus::desktop::{
    DesktopContext, HotKeyState, ShortcutHandle, ShortcutRegistryError, WeakDesktopContext, WindowCloseBehaviour,
    use_muda_event_handler, use_tray_menu_event_handler, use_window, use_wry_event_handler, window,
};
use dioxus::document;
use dioxus::prelude::*;
use futures_channel::mpsc::{UnboundedSender, unbounded};
use futures_util::StreamExt;

use crate::assets;
use crate::energy::hhmmss;
use crate::env::RuntimeEnv;
use crate::hotkey;
use crate::look::Look;
use crate::shell::{Command, Effect, ScreenRect, ShellState, SnipEvent};
use crate::today::Today;
use crate::tray::Tray;
use crate::ui::chrome::{ResizeEdges, WindowChrome};
use crate::ui::now_ms;
use crate::ui::shell_strip::ShellStrip;
use crate::ui::snip::{SnipOverlay, SnipProps};
use crate::ui::today_steps::TodaySteps;
use crate::window::{close_behaviour, snip_config};

fn describe(error: &ShortcutRegistryError) -> String {
    match error {
        ShortcutRegistryError::InvalidShortcut(spec) => format!("not a shortcut: {spec}"),
        ShortcutRegistryError::Other(error) => error.to_string(),
        other => format!("{other:?}"),
    }
}

/// The monitor the main window is on, in physical pixels.
fn monitor_of(desktop: &DesktopContext) -> Option<ScreenRect> {
    let monitor = desktop.current_monitor().or_else(|| desktop.primary_monitor())?;
    let (position, size) = (monitor.position(), monitor.size());
    Some(ScreenRect {
        x: position.x,
        y: position.y,
        width: size.width,
        height: size.height,
    })
}

fn show(desktop: &DesktopContext) {
    desktop.set_visible(true);
    desktop.set_minimized(false);
    desktop.set_focus();
}

#[component]
pub fn App() -> Element {
    assets::use_memoria_assets();
    let env = use_context::<RuntimeEnv>();
    let desktop = use_window();
    let mut shell = use_signal(ShellState::default);
    let mut look = use_signal(Look::default);
    let today = use_signal(|| Today::sample(now_ms()));
    let mut now = use_signal(now_ms);
    let mut maximized = use_signal(|| desktop.is_maximized());
    let mut focused = use_signal(|| true);
    let mut snip_window = use_signal(|| None::<WeakDesktopContext>);
    let mut shortcut = use_signal(|| None::<ShortcutHandle>);
    let zone = use_hook(jiff::tz::TimeZone::system);

    // The live tick every countdown reads.
    use_future(move || async move {
        loop {
            tokio::time::sleep(Duration::from_secs(1)).await;
            now.set(now_ms());
        }
    });

    // The overlay's reports, drained into this window's state.
    let snip_events: UnboundedSender<SnipEvent> = use_hook(|| {
        let (sender, mut receiver) = unbounded::<SnipEvent>();
        spawn(async move {
            while let Some(event) = receiver.next().await {
                shell.write().snip(event);
            }
        });
        sender
    });

    let tray: Rc<Option<Tray>> = use_hook(|| {
        Rc::new(
            Tray::build(&shell.peek())
                .map_err(|error| eprintln!("tray unavailable: {error}"))
                .ok(),
        )
    });

    let perform = use_callback({
        let desktop = desktop.clone();
        let env = env.clone();
        move |effect: Effect| match effect {
            Effect::None => {}
            Effect::ToggleWindow => {
                if desktop.is_visible() && !desktop.is_minimized() {
                    desktop.set_visible(false);
                } else {
                    show(&desktop);
                }
            }
            Effect::SyncChecks => {
                let state = shell.peek();
                if let Some(tray) = tray.as_ref() {
                    tray.sync(&state);
                }
                desktop.set_close_behavior(close_behaviour(state.close_to_tray));
            }
            Effect::OpenSnip => {
                if let Some(open) = snip_window.peek().as_ref().and_then(|weak| weak.upgrade()) {
                    open.set_focus();
                    return;
                }
                let place = monitor_of(&desktop);
                let props = SnipProps {
                    events: snip_events.clone(),
                    origin: place.map_or((0, 0), |rect| (rect.x, rect.y)),
                };
                let pending =
                    desktop.new_window(VirtualDom::new_with_props(SnipOverlay, props), snip_config(&env, place));
                spawn(async move {
                    let opened = pending.await;
                    // `with_focused` alone loses to Windows' foreground lock when the
                    // shortcut fires over another app; Escape must reach the overlay.
                    opened.set_focus();
                    snip_window.set(Some(Rc::downgrade(&opened)));
                });
            }
            Effect::Quit => {
                if let Some(open) = snip_window.peek().as_ref().and_then(|weak| weak.upgrade()) {
                    open.close();
                }
                desktop.set_close_behavior(WindowCloseBehaviour::WindowCloses);
                desktop.close();
            }
        }
    });
    let dispatch = use_callback(move |command: Command| {
        let effect = shell.write().apply(command);
        perform.call(effect);
    });
    let on_hotkey = use_callback(move |_: ()| {
        let effect = shell.write().hotkey_pressed();
        perform.call(effect);
    });

    // The shortcut: the first candidate Windows gives us. A taken one is a status, not a failure.
    let wanted = env.shortcut.clone();
    use_effect(move || {
        let candidates = hotkey::candidates(wanted.as_deref());
        let (handle, status) = hotkey::register_first(candidates, |accelerator| {
            window()
                .create_shortcut(accelerator.hotkey, move |state| {
                    if state == HotKeyState::Pressed {
                        on_hotkey.call(());
                    }
                })
                .map_err(|error| describe(&error))
        });
        shortcut.set(handle);
        shell.write().hotkey = status;
    });
    use_drop(move || {
        if let Some(handle) = shortcut.peek().as_ref() {
            handle.remove();
        }
    });

    // Tray clicks. dioxus-desktop routes menu events to whichever receiver was set
    // last, so both are heard; each event still arrives once.
    use_tray_menu_event_handler(move |event| {
        if let Some(command) = Command::from_id(event.id().as_ref()) {
            dispatch.call(command);
        }
    });
    use_muda_event_handler(move |event| {
        if let Some(command) = Command::from_id(event.id().as_ref()) {
            dispatch.call(command);
        }
    });

    // The title bar follows the window; the overlay closing on its own is noticed.
    let main_id = desktop.id();
    let tracked = desktop.clone();
    use_wry_event_handler(move |event, _| {
        let Event::WindowEvent { window_id, event, .. } = event else {
            return;
        };
        if *window_id != main_id {
            if matches!(event, WindowEvent::Destroyed) {
                shell.write().snip_closed();
            }
            return;
        }
        match event {
            WindowEvent::Resized(_) => maximized.set(tracked.is_maximized()),
            WindowEvent::Focused(on) => focused.set(*on),
            _ => {}
        }
    });

    // The look lives on <html>, where the app's selectors read it. The page title
    // names the CDP target (document::Title sets only the native window's).
    let page_title = env.title();
    use_effect(move || {
        document::eval(&format!("{}document.title={:?};", look().script(), page_title));
    });

    let minimize = {
        let desktop = desktop.clone();
        move |_| desktop.set_minimized(true)
    };
    let toggle_maximize = {
        let desktop = desktop.clone();
        move |_| {
            desktop.toggle_maximized();
            maximized.set(desktop.is_maximized());
        }
    };
    let close = {
        let desktop = desktop.clone();
        move |_| {
            if shell.peek().close_to_tray {
                desktop.set_visible(false);
            } else {
                perform.call(Effect::Quit);
            }
        }
    };
    let state = shell.read();
    let title = env.title();

    rsx! {
        div {
            class: "memoria-root",
            // Not `data-look`: any element carrying it roots a look scope.
            "data-look-preset": look().id(),
            "data-close-to-tray": "{state.close_to_tray}",
            "data-quiet": "{state.quiet}",
            "data-hotkey": state.hotkey.data(),
            "data-snip": state.snip.data(),
            "data-captures": "{state.captures}",
            "data-maximized": "{maximized()}",
            WindowChrome {
                title: title.clone(),
                maximized: maximized(),
                focused: focused(),
                on_minimize: minimize.clone(),
                on_toggle_maximize: toggle_maximize.clone(),
                on_close: close.clone(),
            }
            if !maximized() { ResizeEdges {} }
            main { class: "app-body",
                header { class: "page-head",
                    h1 { "Today" }
                    div { class: "page-head-end",
                        span { class: "page-clock numeral", "data-tick": "{now()}", "{hhmmss(now(), &zone)}" }
                        div { class: "view-switch", role: "group", aria_label: "Look",
                            for option in Look::ALL {
                                button {
                                    key: "{option.id()}",
                                    r#type: "button",
                                    "data-look-option": option.id(),
                                    aria_pressed: if look() == option { "true" } else { "false" },
                                    onclick: move |_| look.set(option),
                                    "{option.name()}"
                                }
                            }
                        }
                    }
                }
                ShellStrip {
                    shell,
                    on_command: dispatch,
                    on_test_hotkey: on_hotkey,
                    on_minimize: minimize,
                    on_toggle_maximize: toggle_maximize,
                    on_close: close,
                }
                TodaySteps { today, now, look }
            }
        }
    }
}
