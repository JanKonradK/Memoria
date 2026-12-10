//! System tray icon, menu actions, and preference synchronization.

use std::time::Duration;

use rfd::MessageLevel as MessageDialogKind;
use serde_json::{json, Value};
use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager};

use crate::locks::Locked;
use crate::{App, connectors, platform, presence, surface, window};

pub struct TrayItems {
    pub open_at_login: Option<CheckMenuItem<tauri::Wry>>,
    pub notices: CheckMenuItem<tauri::Wry>,
    pub close_to_tray: CheckMenuItem<tauri::Wry>,
    pub reminders: CheckMenuItem<tauri::Wry>,
}

pub fn apply_preferences(app: &AppHandle) {
    let state = app.state::<App>();
    let prefs = state.prefs.get();
    state.reminders_enabled.send_if_modified(|enabled| {
        let changed = *enabled != prefs.reminders_on_pc;
        *enabled = prefs.reminders_on_pc;
        changed
    });
    // The Run entry is written only when the player changes it (presence_set, the tray).
    let starts_with_windows = prefs.open_at_login && !state.startup_blocked();
    if let Some(watcher) = state.watcher.locked().as_ref() {
        if cfg!(windows) && prefs.game_start_notices {
            watcher.start();
        } else {
            watcher.stop();
        }
    }
    if let Some(items) = state.tray.locked().as_ref() {
        if let Some(item) = &items.open_at_login {
            let _ = item.set_checked(starts_with_windows);
        }
        let _ = items.notices.set_checked(prefs.game_start_notices);
        let _ = items.close_to_tray.set_checked(prefs.close_to_tray);
        let _ = items.reminders.set_checked(prefs.reminders_on_pc);
    }
    window::emit(app, "memoria:presence-changed", state.presence_state());
}

pub fn create_tray(app: &AppHandle) -> tauri::Result<()> {
    let state = app.state::<App>();
    let prefs = state.prefs.get();
    let item = |id: &str, text: &str| MenuItem::with_id(app, id, text, true, None::<&str>);
    let check = |id: &str, text: &str, checked: bool| CheckMenuItem::with_id(app, id, text, true, checked, None::<&str>);

    let open = item("open", "Open Memoria")?;
    let card = item("card", "Quick card")?;
    let capture = item("capture", "Capture game screenshot")?;
    let login = state
        .packaged
        .then(|| check("login", "Start with Windows", prefs.open_at_login && !state.startup_blocked()))
        .transpose()?;
    let notices = check("notices", "Follow the game you start", prefs.game_start_notices)?;
    let reminders = check("reminders", "Reminders on this PC", prefs.reminders_on_pc)?;
    let keep = check("tray", "Keep running when closed", prefs.close_to_tray)?;
    let phone = item("phone", "Allow phone sync through Windows")?;
    let updates = item("updates", "Check for updates")?;
    let about = item("about", "About Memoria")?;
    let quit = item("quit", "Quit Memoria")?;

    let menu = Menu::new(app)?;
    menu.append(&open)?;
    menu.append(&card)?;
    menu.append(&capture)?;
    menu.append(&PredefinedMenuItem::separator(app)?)?;
    if let Some(login) = &login {
        menu.append(login)?;
    }
    menu.append(&notices)?;
    menu.append(&reminders)?;
    menu.append(&keep)?;
    menu.append(&PredefinedMenuItem::separator(app)?)?;
    menu.append(&phone)?;
    menu.append(&updates)?;
    menu.append(&about)?;
    menu.append(&PredefinedMenuItem::separator(app)?)?;
    menu.append(&quit)?;

    let mut tray = TrayIconBuilder::with_id("main")
        .tooltip("Memoria")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| {
            let state = app.state::<App>();
            let toggle_pref = |key: &str, current: bool| {
                state.prefs.set(&json!({ key: !current }));
                apply_preferences(app);
            };
            match event.id().as_ref() {
                "open" => window::focus_window(app),
                "card" => surface::open_for_active_game(app),
                // A short wait, so the closing menu is not in the picture.
                "capture" => connectors::capture::trigger(
                    app,
                    connectors::capture::Mode::Snip,
                    Duration::from_millis(250),
                ),
                "login" => {
                    // Switched off by Windows reads as off, so a click here turns it back on.
                    let flag = !(state.prefs.get().open_at_login && !state.startup_blocked());
                    state.prefs.set(&json!({ "openAtLogin": flag }));
                    if state.packaged {
                        presence::login::set(flag);
                    }
                    apply_preferences(app);
                }
                "notices" => toggle_pref("gameStartNotices", state.prefs.get().game_start_notices),
                "reminders" => toggle_pref("remindersOnPc", state.prefs.get().reminders_on_pc),
                "tray" => toggle_pref("closeToTray", state.prefs.get().close_to_tray),
                "phone" => platform::allow_phone_sync(app),
                "updates" => {
                    window::focus_window(app);
                    window::emit(app, "memoria:show-updates", Value::Null);
                }
                "about" => platform::message(
                    app,
                    MessageDialogKind::Info,
                    "Memoria",
                    "Memoria for Windows\nYour games, saved on this PC.\nPhone sync is available while Memoria is running.",
                ),
                "quit" => window::request_close(app),
                _ => {}
            }
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                window::focus_window(tray.app_handle());
            }
        });
    if let Some(icon) = app.default_window_icon() {
        tray = tray.icon(icon.clone());
    }
    tray.build(app)?;
    *state.tray.locked() = Some(TrayItems {
        open_at_login: login,
        notices,
        reminders,
        close_to_tray: keep,
    });
    Ok(())
}
