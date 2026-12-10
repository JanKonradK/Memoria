//! Window chrome, zoom, and compact quick-card surface IPC commands.

use serde_json::{json, Value};
use tauri::{AppHandle, WebviewWindow};

use crate::commands::{CommandResult, trusted, trusted_state};
use crate::locks::Locked;
use crate::{App, store, surface, window};

fn require_main_window(app: &AppHandle) -> CommandResult<WebviewWindow> {
    window::main_window(app).ok_or_else(|| "The window is not open.".into())
}

/// Ctrl and +, - or 0 in the window. `step` is 1 or -1, or 0 to reset to 100%.
#[tauri::command]
pub fn set_zoom(app: AppHandle, webview: tauri::Webview, step: i32) -> CommandResult<f64> {
    let state = trusted_state(&app, &webview)?;
    let next = {
        let mut zoom = state.zoom.locked();
        let next = if step == 0 {
            1.0
        } else {
            window::zoom_step(*zoom, step.signum())
        };
        webview.set_zoom(next).map_err(|error| error.to_string())?;
        *zoom = next;
        next
    };
    let _ = store::write_json(&state.zoom_file(), &json!({ "zoom": next }));
    // The title bar undoes the zoom, to stay the size of Windows' own.
    window::emit_window_state(&app, None);
    Ok(next)
}

// The page's own title bar. The window is frameless (create_window), so these
// are its only minimize, maximize and close buttons.

#[tauri::command]
pub fn window_minimize(app: AppHandle, webview: tauri::Webview) -> CommandResult<()> {
    trusted_state(&app, &webview)?;
    require_main_window(&app)?.minimize().map_err(|error| error.to_string())
}

#[tauri::command]
pub fn window_toggle_maximize(app: AppHandle, webview: tauri::Webview) -> CommandResult<Value> {
    trusted_state(&app, &webview)?;
    let win = require_main_window(&app)?;
    let toggled = if win.is_maximized().unwrap_or(false) {
        win.unmaximize()
    } else {
        win.maximize()
    };
    toggled.map_err(|error| error.to_string())?;
    window::current_window_state(&app).ok_or_else(|| "The window is not open.".into())
}

/// The same close as the window's own: into the tray, or the page's save first.
#[tauri::command]
pub fn window_close(app: AppHandle, webview: tauri::Webview) -> CommandResult<()> {
    trusted_state(&app, &webview)?;
    window::close_window(&app);
    Ok(())
}

#[tauri::command]
pub fn window_state(app: AppHandle, webview: tauri::Webview) -> CommandResult<Value> {
    trusted_state(&app, &webview)?;
    window::current_window_state(&app).ok_or_else(|| "The window is not open.".into())
}

/// The quick card for one game (or the page's pick), asked for by the player.
#[tauri::command]
pub fn window_enter_compact(app: AppHandle, webview: tauri::Webview, game_id: Option<String>) -> CommandResult<Value> {
    trusted_state(&app, &webview)?;
    surface::enter(&app, game_id, surface::Opener::Player);
    Ok(surface::page_state(&app))
}

/// Takes the card down. `openGameId` opens the full app on that game; `toTray`
/// picks the tray or the full window; neither dismisses it to where it came from.
#[tauri::command]
pub fn window_exit_compact(
    app: AppHandle,
    webview: tauri::Webview,
    open_game_id: Option<String>,
    to_tray: Option<bool>,
) -> CommandResult<Value> {
    trusted_state(&app, &webview)?;
    let open = surface::clean_game_id(open_game_id);
    match surface::exit_target(open.is_some(), to_tray) {
        Some(to) => surface::leave(&app, to, open),
        None => surface::dismiss(&app),
    };
    Ok(surface::page_state(&app))
}

#[tauri::command]
pub fn window_set_compact_pin(app: AppHandle, webview: tauri::Webview, pinned: bool) -> CommandResult<Value> {
    let state = trusted_state(&app, &webview)?;
    if !surface::set_pinned(&app, pinned) {
        return Err("The quick card is not open.".into());
    }
    window::emit(&app, "memoria:presence-changed", state.presence_state());
    Ok(surface::page_state(&app))
}

#[tauri::command]
pub fn window_surface(app: AppHandle, webview: tauri::Webview) -> CommandResult<Value> {
    trusted_state(&app, &webview)?;
    Ok(surface::page_state(&app))
}

/// The page has drawn the face `memoria:surface-changed` numbered `generation`.
#[tauri::command]
pub fn surface_painted(webview: tauri::Webview, state: tauri::State<'_, App>, generation: u64) -> CommandResult<()> {
    trusted(&webview, &state)?;
    surface::painted(generation);
    Ok(())
}
