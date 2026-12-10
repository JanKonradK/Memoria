//! Memoria for Windows.
//!
//! One small process: a WebView2 window showing the app, a loopback server
//! that feeds it the PC's data file, Wi-Fi sync for the phone, the tray, game
//! start notices and updates. Replaces the Electron build, which shipped its
//! own copy of Chromium and Node.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod commands;
mod connectors;
mod core;
mod dpapi;
mod firewall;
mod lan;
mod lan_crypto;
mod launch;
mod locks;
mod platform;
mod presence;
mod publisher;
mod relay;
mod reminders;
mod server;
mod store;
mod surface;
mod tray;
mod update;
mod window;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use tauri::{Manager, RunEvent};
use tokio::sync::broadcast;

use crate::locks::Locked;

// Re-exports for sibling modules that call these via `crate::`.
pub use crate::platform::shell_open;
pub(crate) use crate::window::{
    arm_frame_fallback, best_area, Bounds, emit, emit_window_state, focus_window, main_window, monitor_areas, overlap,
    record_bounds, set_background, webview_browser_args, window_bounds,
};

pub(crate) const APP_ID: &str = "app.memoria.tracker";
pub(crate) const MAIN: &str = "main";

#[derive(Default)]
struct CloseState {
    /// The page has registered its close handler, so a close can wait for its save.
    ready: bool,
    pending: Option<String>,
    install_on_quit: bool,
    quitting: bool,
    tray_hint_shown: bool,
}

struct App {
    root: PathBuf,
    data: PathBuf,
    /// An installed copy, not a source checkout or a check run on a scratch
    /// profile. Only this one registers itself with Windows.
    packaged: bool,
    origin: String,
    launch: launch::GameLaunch,
    prefs: presence::PreferenceFile,
    reminders_enabled: tokio::sync::watch::Sender<bool>,
    watcher: Mutex<Option<presence::GameWatcher>>,
    update_paths: update::Paths,
    latest_release: Mutex<Option<Value>>,
    downloading: tokio::sync::Mutex<()>,
    close: Mutex<CloseState>,
    /// Game id to when it was reported starting. Only these may show a notice.
    started_games: Mutex<HashMap<String, Instant>>,
    /// The last size and place of the window while it was neither maximized nor minimized.
    bounds: Mutex<Option<Bounds>>,
    tray: Mutex<Option<tray::TrayItems>>,
    /// The page zoom picked with Ctrl and + or -, kept across launches.
    zoom: Mutex<f64>,
    frame: Mutex<window::FrameFallback>,
    /// The title bar's last word from `memoria:window-state`, so only a change is sent.
    window_state: Mutex<Option<Value>>,
    /// Opt-in live numbers: HoYoLAB, wish history and screenshot text.
    connectors: connectors::ConnectorManager,
    /// Tray, full window or quick card (surface.rs).
    surface: Mutex<surface::SurfaceMachine>,
    /// Where the quick card last settled, kept apart from the full window's `bounds`.
    compact_bounds: Mutex<Option<Bounds>>,
    /// The thread holding the quick card's global shortcut, once started.
    compact_hotkey: Mutex<Option<connectors::capture::Hotkey>>,
    compact_shortcut: Mutex<surface::ShortcutRuntime>,
    /// The card came on screen without focus, which Tauri did not see.
    inactive_reveal: AtomicBool,
}

impl App {
    fn bounds_file(&self) -> PathBuf {
        self.data.join("desktop-window.json")
    }

    fn compact_file(&self) -> PathBuf {
        self.data.join("desktop-compact.json")
    }

    fn zoom_file(&self) -> PathBuf {
        self.data.join("desktop-zoom.json")
    }

    /// Windows (Task Manager's Startup apps) switched off the start at sign-in the player chose.
    fn startup_blocked(&self) -> bool {
        self.packaged && self.prefs.get().open_at_login && presence::login::blocked()
    }

    fn presence_state(&self) -> Value {
        let prefs = self.prefs.get();
        let shortcut = self.compact_shortcut.locked();
        json!({
            "openAtLogin": prefs.open_at_login,
            "closeToTray": prefs.close_to_tray,
            "gameStartNotices": prefs.game_start_notices,
            "remindersOnPc": prefs.reminders_on_pc,
            "canStartWithWindows": self.packaged,
            "startupBlockedByWindows": self.startup_blocked(),
            "gameWatch": cfg!(windows),
            "compactPopOutOnStop": prefs.compact_pop_out_on_stop,
            "compactAlwaysOnTop": prefs.compact_always_on_top,
            "compactShortcut": {
                "enabled": prefs.compact_shortcut_enabled,
                "accelerator": prefs.compact_shortcut,
                "registered": shortcut.registered,
                "error": shortcut.error,
            },
        })
    }
}

// ---------------------------------------------------------------------------
// Startup
// ---------------------------------------------------------------------------

/// The install folder, or the source checkout when running a development build.
fn install_root() -> (PathBuf, bool) {
    if let Some(dir) = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(Path::to_path_buf))
        && dir.join("release.json").is_file()
    {
        return (dir, true);
    }
    if let Some(root) = std::env::var_os("MEMORIA_ROOT") {
        return (PathBuf::from(root), false);
    }
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    (
        manifest
            .parent()
            .and_then(Path::parent)
            .map(Path::to_path_buf)
            .unwrap_or(manifest),
        false,
    )
}

/// True when another copy with this app id already runs. Checked before
/// anything binds a port, so a second start only hands off and exits.
#[cfg(windows)]
fn already_running(identifier: &str) -> bool {
    use windows_sys::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS};
    use windows_sys::Win32::System::Threading::CreateMutexW;
    let name: Vec<u16> = format!(r"Local\{identifier}.running")
        .encode_utf16()
        .chain(Some(0))
        .collect();
    // The handle is kept for the life of the process; Windows frees it on exit.
    let handle = unsafe { CreateMutexW(std::ptr::null(), 0, name.as_ptr()) };
    !handle.is_null() && unsafe { GetLastError() } == ERROR_ALREADY_EXISTS
}

#[cfg(not(windows))]
fn already_running(_identifier: &str) -> bool {
    false
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).is_some_and(|arg| arg == "--apply-signed-update") {
        if let Err(error) = update::apply_helper(&args) {
            platform::fatal(&error);
        }
        return;
    }
    // Windows starts Memoria this way at sign-in (presence::login_command).
    let background = presence::background_launch(&args);
    let mut context = tauri::generate_context!();
    // A check run against a scratch data folder must not hand off to the
    // player's own running copy, which shares the app id.
    if let Ok(instance) = std::env::var("MEMORIA_INSTANCE")
        && !instance.is_empty()
        && instance.len() <= 32
        && instance.bytes().all(|b| b.is_ascii_alphanumeric())
    {
        let id = format!("{}.{instance}", context.config().identifier);
        context.config_mut().identifier = id;
    }
    if already_running(&context.config().identifier) {
        // The single-instance plugin tells the open copy to show itself, then exits.
        let _ = tauri::Builder::default()
            .plugin(tauri_plugin_single_instance::init(|_, _, _| {}))
            .build(context);
        return;
    }

    let (root, installed) = install_root();
    // A check run (MEMORIA_INSTANCE) acts like a checkout: it never writes to
    // the registry that the player's own copy uses.
    let packaged = installed && std::env::var_os("MEMORIA_INSTANCE").is_none();
    let data = store::data_dir();
    if let Err(error) = store::migrate_legacy_data(&data).and_then(|_| std::fs::create_dir_all(&data)) {
        platform::fatal(&format!(
            "The data folder {} could not be prepared: {error}",
            data.display()
        ));
    }
    // A test or a second profile may pin the ports.
    let ports: Vec<u16> = std::env::var("MEMORIA_PORTS")
        .ok()
        .map(|v| v.split(',').filter_map(|p| p.trim().parse().ok()).collect())
        .filter(|v: &Vec<u16>| !v.is_empty())
        .unwrap_or_else(|| server::PORTS.to_vec());
    let lan_port = std::env::var("MEMORIA_LAN_PORT")
        .ok()
        .and_then(|p| p.parse().ok())
        .unwrap_or(lan::LAN_PORT);

    let (changes, _) = broadcast::channel(16);
    let core = core::Core::start(data.join("state.json"), changes.clone());
    let reminder_changes = changes.subscribe();
    let relay_changes = changes.subscribe();
    let _state_watcher = store::watch_state_file(&data, changes.clone());
    let lan = lan::Lan::new(data.clone(), core.clone(), lan_port);
    let token = store::new_token();
    let listener = tauri::async_runtime::block_on(server::bind(&ports)).unwrap_or_else(|error| platform::fatal(&error));
    let port = listener.local_addr().map(|a| a.port()).unwrap_or(ports[0]);
    let server = server::Server::new(
        port,
        root.clone(),
        root.join("app").join("dist"),
        token.clone(),
        core.clone(),
        lan.clone(),
        changes,
        update::Paths::new(&data),
    )
    .unwrap_or_else(|error| platform::fatal(&error));
    let origin = server.origin();
    let server = Arc::new(server);
    server.clone().serve(listener);
    // The user's choice survives restarts. A bind failure does not block local work.
    // Away from home, phones reach the PC through the owner's relay, if one is set.
    tauri::async_runtime::spawn(relay::run(lan.clone(), relay_changes));
    tauri::async_runtime::spawn(async move { lan.restore().await });

    let prefs = presence::PreferenceFile::new(&data);
    let (reminders_enabled, reminder_preferences) = tokio::sync::watch::channel(prefs.get().reminders_on_pc);
    let state = App {
        root: root.clone(),
        data: data.clone(),
        packaged,
        origin,
        launch: launch::GameLaunch::new(&data),
        prefs,
        reminders_enabled,
        watcher: Mutex::new(None),
        update_paths: update::Paths::new(&data),
        latest_release: Mutex::new(None),
        downloading: tokio::sync::Mutex::new(()),
        close: Mutex::new(CloseState::default()),
        started_games: Mutex::new(HashMap::new()),
        bounds: Mutex::new(None),
        tray: Mutex::new(None),
        zoom: Mutex::new(1.0),
        frame: Mutex::new(window::FrameFallback::default()),
        window_state: Mutex::new(None),
        connectors: connectors::ConnectorManager::new_with_captures(&data, platform::captures_dir(&data)),
        surface: Mutex::new(surface::SurfaceMachine::new(background)),
        compact_bounds: Mutex::new(None),
        compact_hotkey: Mutex::new(None),
        compact_shortcut: Mutex::new(surface::ShortcutRuntime::default()),
        inactive_reveal: AtomicBool::new(false),
    };

    let app = tauri::Builder::default()
        // A second start shows the open window, unless it is Windows' own start at sign-in.
        .plugin(tauri_plugin_single_instance::init(|app, args, _cwd| {
            if !presence::background_launch(&args) {
                focus_window(app);
            }
        }))
        .manage(state)
        .invoke_handler(commands::invoke_handler())
        .setup(move |app| {
            let handle = app.handle().clone();
            // The browser helper's endpoint reaches the connectors through the app.
            server.set_app(handle.clone());
            let state = handle.state::<App>();
            if state.packaged {
                platform::register_notice_identity(&state.root);
            }
            let notices = handle.clone();
            let stops = handle.clone();
            *state.watcher.locked() = Some(presence::GameWatcher::new(
                move |game_id| {
                    let state = notices.state::<App>();
                    if !state.close.locked().ready || !state.prefs.get().game_start_notices {
                        return;
                    }
                    state
                        .started_games
                        .locked()
                        .insert(game_id.clone(), Instant::now());
                    emit(&notices, "memoria:game-started", json!(game_id));
                },
                move |game_id, ran| {
                    // Record every real session (even quick daily logins >= 15s) so background
                    // connector refreshes and instant sync fire without forcing manual clicks.
                    let state = stops.state::<App>();
                    if ran < Duration::from_secs(15) || !state.close.locked().ready {
                        return;
                    }
                    state
                        .started_games
                        .locked()
                        .insert(game_id.clone(), Instant::now());
                    emit(&stops, "memoria:game-stopped", json!(game_id));
                    // What is left is the next thing the player wants to know: the
                    // quick card says it, without taking focus, if they asked for it.
                    if state.prefs.get().compact_pop_out_on_stop {
                        let app = stops.clone();
                        let _ = stops.run_on_main_thread(move || surface::pop_out_after(&app, game_id));
                    }
                },
            ));
            window::create_window(&handle, &token, background)?;
            tray::create_tray(&handle)?;
            if state.packaged {
                presence::login::refresh(state.prefs.get().open_at_login);
            }
            tray::apply_preferences(&handle);
            // A screenshot folder chosen earlier is watched again from the start.
            if let Some(dir) = state.connectors.watch_dir() {
                let watcher = connectors::ocr::watch_folder(&handle, &dir);
                let _ = state.connectors.set_watcher(Some(&dir), watcher);
            }
            // The capture shortcut, if the player turned it on before.
            if state.connectors.shortcut_setting().0 {
                connectors::capture::apply_shortcut(&handle);
            }
            // The quick card's shortcut likewise. Blank and off unless the player chose one.
            if state.prefs.get().compact_shortcut_enabled {
                surface::apply_shortcut(&handle);
            }
            let notices = handle.clone();
            reminders::start(core, reminder_changes, reminder_preferences, data.clone(), move |notice| {
                platform::deliver_reminder(&notices, notice)
            });
            Ok(())
        })
        .build(context)
        .unwrap_or_else(|error| platform::fatal(&error.to_string()));

    app.run(|app, event| match event {
        RunEvent::ExitRequested { code: None, api, .. } => {
            // Only an explicit quit ends Memoria; the window never closes on its own.
            if !app.state::<App>().close.locked().quitting {
                api.prevent_exit();
            }
        }
        RunEvent::Exit => {
            let state = app.state::<App>();
            if let Some(watcher) = state.watcher.locked().as_ref() {
                watcher.stop();
            }
            state.connectors.stop_watcher();
            connectors::capture::stop_shortcut(app);
            surface::stop_shortcut(app);
            let install = std::mem::take(&mut state.close.locked().install_on_quit);
            if install
                && let Err(error) = update::run_staged_installer(&state.root, &state.update_paths)
            {
                platform::fatal(&format!("Update refused: {error}"));
            }
        }
        _ => {}
    });
}
