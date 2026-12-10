//! App-level IPC commands: game launching, updates, presence, notifications, and lifecycle.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use rfd::MessageLevel as MessageDialogKind;
use serde_json::{json, Value};
use tauri::AppHandle;

use crate::commands::{CommandResult, trusted, trusted_state};
use crate::locks::Locked;
use crate::{App, connectors, launch, platform, presence, store, surface, tray, update, window};

#[tauri::command]
pub fn launch_list(webview: tauri::Webview, state: tauri::State<'_, App>) -> CommandResult<Value> {
    trusted(&webview, &state)?;
    Ok(state.launch.list())
}

#[tauri::command]
pub async fn launch_choose(app: AppHandle, webview: tauri::Webview, game_id: String) -> CommandResult<Value> {
    let state = trusted_state(&app, &webview)?;
    let parent = window::main_window(&app);
    // The only source of a launch path: a file the player picks in a native dialog.
    let picked = tokio::task::spawn_blocking(move || {
        platform::parented_dialog(parent.as_ref(), "Choose the game or its launcher")
            .add_filter("Programs and shortcuts", &launch::LAUNCH_EXTENSIONS)
            .pick_file()
    })
    .await
    .map_err(|e| e.to_string())?;
    state.launch.choose(&game_id, picked)
}

#[tauri::command]
pub fn launch_clear(webview: tauri::Webview, state: tauri::State<'_, App>, game_id: String) -> CommandResult<Value> {
    trusted(&webview, &state)?;
    state.launch.clear(&game_id)
}

#[tauri::command]
pub fn launch_start(webview: tauri::Webview, state: tauri::State<'_, App>, game_id: String) -> CommandResult<Value> {
    trusted(&webview, &state)?;
    let started = state.launch.start(&game_id)?;
    // Two accounts on one program: the one started here is the one running.
    if let Some(watcher) = state.watcher.locked().as_ref() {
        watcher.note_launch(&game_id, Instant::now());
    }
    Ok(started)
}

#[tauri::command]
pub async fn update_check(app: AppHandle, webview: tauri::Webview) -> CommandResult<Value> {
    let state = trusted_state(&app, &webview)?;
    let installed = update::release_record(&state.root).and_then(|r| r["version"].as_str().map(str::to_string));
    let release = update::fetch_latest_release(installed.as_deref(), &state.update_paths).await?;
    *state.latest_release.locked() = release.clone();
    let checked_at = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    let _ = store::write_json(&state.update_paths.last_check, &json!({ "checkedAt": checked_at }));
    Ok(json!({
        "installed": installed,
        "release": release,
        "staged": update::staged_version(&state.root, &state.update_paths),
    }))
}

#[tauri::command]
pub async fn update_download(app: AppHandle, webview: tauri::Webview) -> CommandResult<Value> {
    let state = trusted_state(&app, &webview)?;
    let release = state
        .latest_release
        .locked()
        .clone()
        .ok_or("Check for updates first.")?;
    // One download at a time. A second request waits and then finds it staged.
    let _one = state.downloading.lock().await;
    let last = Mutex::new(Instant::now() - Duration::from_secs(1));
    let handle = app.clone();
    update::stage_release(&state.root, &state.update_paths, &release, move |received, total| {
        let mut last = last.locked();
        if last.elapsed() >= Duration::from_millis(200) {
            *last = Instant::now();
            window::emit(
                &handle,
                "memoria:update-progress",
                json!({ "received": received, "total": total }),
            );
        }
    })
    .await
}

#[tauri::command]
pub fn update_install(app: AppHandle, webview: tauri::Webview) -> CommandResult<bool> {
    let state = trusted_state(&app, &webview)?;
    if update::staged_version(&state.root, &state.update_paths).is_none() {
        return Err("Download the update first.".into());
    }
    update::validate_pending(&state.root, &state.update_paths)?;
    state.close.locked().install_on_quit = true;
    window::request_close(&app);
    Ok(true)
}

#[tauri::command]
pub fn presence_get(webview: tauri::Webview, state: tauri::State<'_, App>) -> CommandResult<Value> {
    trusted(&webview, &state)?;
    Ok(state.presence_state())
}

#[tauri::command]
pub fn presence_set(app: AppHandle, webview: tauri::Webview, changes: Value) -> CommandResult<Value> {
    let state = trusted_state(&app, &webview)?;
    state.prefs.set(&changes);
    // The Run entry changes only when the player changes it, here or in the tray.
    if state.packaged
        && let Some(enabled) = changes.get("openAtLogin").and_then(Value::as_bool)
    {
        presence::login::set(enabled);
    }
    tray::apply_preferences(&app);
    Ok(state.presence_state())
}

/// Turns the quick card's global shortcut on or off, or changes it. Blank by
/// default, so it never takes a key another app uses; one another app holds
/// is saved but reported in `compactShortcut.error`.
#[tauri::command]
pub async fn presence_set_compact_shortcut(
    app: AppHandle,
    webview: tauri::Webview,
    enabled: bool,
    accelerator: Option<String>,
) -> CommandResult<Value> {
    let state = trusted_state(&app, &webview)?;
    let wanted = match accelerator.as_deref() {
        None => state.prefs.get().compact_shortcut,
        Some(spec) if spec.trim().is_empty() => String::new(),
        Some(spec) => connectors::capture::parse_accelerator(spec)?.display,
    };
    let (capture_on, capture_keys) = state.connectors.shortcut_setting();
    if enabled && capture_on && wanted == capture_keys {
        return Err(format!("{capture_keys} already takes a screenshot. Choose a different shortcut."));
    }
    state.prefs.set_compact_shortcut(enabled, Some(wanted.as_str()))?;
    let handle = app.clone();
    tokio::task::spawn_blocking(move || surface::apply_shortcut(&handle))
        .await
        .map_err(|_| "The quick card shortcut could not be changed.".to_string())?;
    tray::apply_preferences(&app);
    Ok(state.presence_state())
}

#[tauri::command]
pub fn games_watch(webview: tauri::Webview, state: tauri::State<'_, App>, games: Value) -> CommandResult<bool> {
    trusted(&webview, &state)?;
    if let Some(watcher) = state.watcher.locked().as_ref() {
        watcher.set_watch(&games);
    }
    Ok(true)
}

#[tauri::command]
pub fn game_notify(app: AppHandle, webview: tauri::Webview, notice: Value) -> CommandResult<bool> {
    let state = trusted_state(&app, &webview)?;
    let game_id = notice["gameId"].as_str().unwrap_or("").to_string();
    // Only a game the watcher just reported starting or stopping can show a notice, once.
    let reported = state.started_games.locked().remove(&game_id);
    if !reported.is_some_and(|at| at.elapsed() < Duration::from_secs(60)) {
        return Ok(false);
    }
    let text = |key: &str, max: usize| notice[key].as_str().unwrap_or("").chars().take(max).collect::<String>();
    let title = Some(text("title", 100))
        .filter(|t| !t.is_empty())
        .unwrap_or_else(|| "Memoria".into());
    let handle = app.clone();
    platform::show_notice(
        &app,
        &title,
        &text("body", 250),
        "standard",
        "classic",
        Some(Box::new(move |_| {
            window::focus_window(&handle);
            window::emit(&handle, "memoria:open-game", json!(game_id));
        })),
    );
    Ok(true)
}

#[tauri::command]
pub fn notifications_status(app: AppHandle, webview: tauri::Webview) -> CommandResult<Value> {
    trusted_state(&app, &webview)?;
    Ok(json!({ "windows": platform::toast_setting(&app) }))
}

/// A sample in the chosen style, so the player hears what they picked.
#[tauri::command]
pub fn notifications_test(app: AppHandle, webview: tauri::Webview, style: String, tone: String) -> CommandResult<Value> {
    trusted_state(&app, &webview)?;
    let handle = app.clone();
    platform::show_notice(
        &app,
        "Memoria test reminder",
        "This is how reminders in this style arrive on this PC.",
        &style,
        &tone,
        Some(Box::new(move |action| {
            if action.is_none() {
                let target = handle.clone();
                let _ = handle.run_on_main_thread(move || window::focus_window(&target));
            }
        })),
    );
    Ok(json!({ "windows": platform::toast_setting(&app) }))
}

#[tauri::command]
pub fn notifications_settings(webview: tauri::Webview, state: tauri::State<'_, App>) -> CommandResult<()> {
    trusted(&webview, &state)?;
    platform::open_or_err(
        "ms-settings:notifications",
        "Windows could not open its notification settings.",
    )
}

#[tauri::command]
pub fn renderer_ready(webview: tauri::Webview, state: tauri::State<'_, App>) -> CommandResult<()> {
    trusted(&webview, &state)?;
    state.close.locked().ready = true;
    // A page that came up late draws its own title bar again, so Windows' frame goes.
    // Never nested with the close lock: arm_frame_fallback takes frame, then close.
    let mut frame = state.frame.locked();
    if std::mem::take(&mut frame.restored) {
        let win = webview.window();
        let _ = win.set_decorations(false);
        // Dropping the frame can drop the undecorated window's shadow and rounded corners with it.
        let _ = win.set_shadow(true);
    }
    Ok(())
}

#[tauri::command]
pub fn close_result(
    app: AppHandle,
    webview: tauri::Webview,
    request_id: String,
    allow: bool,
    error: Option<String>,
) -> CommandResult<()> {
    let state = trusted_state(&app, &webview)?;
    {
        let mut close = state.close.locked();
        if close.pending.as_deref() != Some(request_id.as_str()) {
            return Ok(());
        }
        close.pending = None;
        if allow {
            // The page has checked its drafts and awaited both storage layers.
            close.quitting = true;
        } else {
            // A refused close also cancels the install it was asked for.
            close.install_on_quit = false;
        }
    }
    if allow {
        window::save_bounds(&app);
        app.exit(0);
    } else if let Some(error) = error.filter(|e| !e.is_empty()) {
        platform::message(&app, MessageDialogKind::Warning, "Keep Memoria open", &error);
    }
    Ok(())
}

#[tauri::command]
pub fn open_external(webview: tauri::Webview, state: tauri::State<'_, App>, url: String) -> CommandResult<()> {
    trusted(&webview, &state)?;
    let url = platform::external_url(&url).ok_or("This link cannot be opened.")?;
    platform::open_or_err(&url, "Windows could not open this link.")
}
