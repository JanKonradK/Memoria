//! Connector and screen-snip IPC commands. Cookies and history links stay in Rust.

use serde_json::{json, Value};
use tauri::{AppHandle, Manager};

use crate::commands::{CommandResult, snip_trusted, trusted, trusted_state};
use crate::{App, connectors, platform, window};

/// Emits the latest connector status to the page and returns it.
fn emit_connector_status(app: &AppHandle) -> Value {
    let status = app.state::<App>().connectors.status();
    window::emit(app, "memoria:connector-status", status.clone());
    status
}

/// The status after a browser connection, with its error (if any) for the page.
fn browser_connected(app: &AppHandle, outcome: Result<usize, String>) -> CommandResult<Value> {
    let status = app.state::<App>().connectors.status();
    if let Err(error) = &outcome {
        let mut event = status;
        event["error"] = json!(error);
        window::emit(app, "memoria:connector-status", event);
        return Err(error.clone());
    }
    window::emit(app, "memoria:connector-status", status.clone());
    Ok(status)
}

#[tauri::command]
pub fn connector_status(webview: tauri::Webview, state: tauri::State<'_, App>) -> CommandResult<Value> {
    trusted(&webview, &state)?;
    Ok(state.connectors.status())
}

/// Opens HoYoLAB's own sign-in in a separate window. The result arrives as
/// `memoria:connector-status`. Async: building a window from a synchronous
/// command deadlocks on Windows.
#[tauri::command]
pub async fn connector_hoyolab_login(
    app: AppHandle,
    webview: tauri::Webview,
    fresh: Option<bool>,
) -> CommandResult<Value> {
    let state = trusted_state(&app, &webview)?;
    connectors::login::open(&app, fresh.unwrap_or(false))?;
    Ok(state.connectors.status())
}

/// Connects HoYoLAB with cookies pasted from the player's own browser. They are
/// checked live with HoYoLAB before anything is saved.
#[tauri::command]
pub async fn connector_hoyolab_import_browser(
    app: AppHandle,
    webview: tauri::Webview,
    raw: String,
) -> CommandResult<Value> {
    let state = trusted_state(&app, &webview)?;
    let cookies = connectors::browser::parse_hoyolab_input(&raw);
    drop(raw);
    let outcome = match cookies {
        Ok(cookies) => connectors::browser::connect_hoyolab(&state.connectors, cookies).await,
        Err(error) => Err(error),
    };
    browser_connected(&app, outcome)
}

/// Connects SKPORT with a token pasted from the player's own browser.
#[tauri::command]
pub async fn connector_skport_import_browser(
    app: AppHandle,
    webview: tauri::Webview,
    raw: String,
) -> CommandResult<Value> {
    let state = trusted_state(&app, &webview)?;
    let tokens = connectors::browser::parse_skport_input(&raw);
    drop(raw);
    let outcome = match tokens {
        Ok((account, cred)) => connectors::browser::connect_skport(&state.connectors, account, cred).await,
        Err(error) => Err(error),
    };
    browser_connected(&app, outcome)
}

/// Starts a one-time pairing with the Browser Connect helper and opens the
/// service in the default browser. Only this answer carries the code.
#[tauri::command]
pub fn connector_browser_start(app: AppHandle, webview: tauri::Webview, provider: String) -> CommandResult<Value> {
    let state = trusted_state(&app, &webview)?;
    let provider = connectors::browser::BrowserProvider::parse(&provider).ok_or("Choose HoYoLAB or SKPORT.")?;
    let started = state.connectors.start_handoff(provider);
    platform::shell_open(provider.home());
    let _ = emit_connector_status(&app);
    Ok(started)
}

#[tauri::command]
pub fn connector_browser_cancel(webview: tauri::Webview, state: tauri::State<'_, App>) -> CommandResult<Value> {
    trusted(&webview, &state)?;
    state.connectors.cancel_handoff();
    Ok(state.connectors.status())
}

/// Shows the Browser Connect helper's folder, to load it as an unpacked extension.
#[tauri::command]
pub fn connector_browser_open_helper(webview: tauri::Webview, state: tauri::State<'_, App>) -> CommandResult<()> {
    trusted(&webview, &state)?;
    let dir = state.root.join("desktop").join("browser-helper");
    if !dir.join("manifest.json").is_file() {
        return Err("The Browser Connect helper is missing from this install. Download Memoria again.".into());
    }
    platform::open_or_err(&dir.to_string_lossy(), "Windows could not open the helper's folder.")
}

#[tauri::command]
pub async fn connector_hoyolab_disconnect(app: AppHandle, webview: tauri::Webview) -> CommandResult<Value> {
    let state = trusted_state(&app, &webview)?;
    connectors::login::close(&app);
    state.connectors.disconnect()?;
    Ok(emit_connector_status(&app))
}

#[tauri::command]
pub fn connector_hoyolab_link(
    webview: tauri::Webview,
    state: tauri::State<'_, App>,
    game_id: String,
    preset_key: String,
    uid: Option<String>,
    region: Option<String>,
) -> CommandResult<Value> {
    trusted(&webview, &state)?;
    state
        .connectors
        .link(&game_id, &preset_key, uid.as_deref(), region.as_deref())?;
    Ok(state.connectors.status())
}

#[tauri::command]
pub async fn connector_hoyolab_refresh(
    app: AppHandle,
    webview: tauri::Webview,
    game_id: String,
    auto: Option<bool>,
) -> CommandResult<Value> {
    let state = trusted_state(&app, &webview)?;
    Ok(connectors::hoyolab::refresh(&state.connectors, &game_id, auto.unwrap_or(false)).await)
}

/// Redeems a gift code on the linked game's account. The answer is a fixed sentence.
#[tauri::command]
pub async fn connector_hoyolab_redeem(
    app: AppHandle,
    webview: tauri::Webview,
    game_id: String,
    code: String,
) -> CommandResult<Value> {
    let state = trusted_state(&app, &webview)?;
    Ok(connectors::hoyolab::redeem_code(&state.connectors, &game_id, &code).await)
}

/// Claims today's HoYoLAB daily check-in for the linked game.
#[tauri::command]
pub async fn connector_hoyolab_checkin(
    app: AppHandle,
    webview: tauri::Webview,
    game_id: String,
) -> CommandResult<Value> {
    let state = trusted_state(&app, &webview)?;
    Ok(connectors::hoyolab::claim_checkin(&state.connectors, &game_id).await)
}

#[tauri::command]
pub fn connector_hoyolab_prefs(
    webview: tauri::Webview,
    state: tauri::State<'_, App>,
    changes: Value,
) -> CommandResult<Value> {
    trusted(&webview, &state)?;
    state.connectors.set_prefs(&changes)?;
    Ok(state.connectors.status())
}

/// Reads wish, warp, signal or convene history. `pickFolder` lets the player
/// point at the install folder when the game's log does not name it; a
/// cancelled pick returns null.
#[tauri::command]
pub async fn connector_gacha_scan(
    app: AppHandle,
    webview: tauri::Webview,
    game: String,
    pick_folder: Option<bool>,
) -> CommandResult<Value> {
    trusted_state(&app, &webview)?;
    if !connectors::gacha::GAMES.contains(&game.as_str()) {
        return Err("This game has no history scan.".into());
    }
    let parent = window::main_window(&app);
    let scanned = game.clone();
    let address = tokio::task::spawn_blocking(move || {
        let picked = if pick_folder.unwrap_or(false) {
            match platform::parented_dialog(parent.as_ref(), "Choose the folder the game is installed in").pick_folder() {
                Some(folder) => Some(folder),
                None => return Ok(None),
            }
        } else {
            None
        };
        connectors::gacha::locate(&scanned, picked.as_deref()).map(Some)
    })
    .await
    .map_err(|_| "The history scan stopped unexpectedly.".to_string())??;
    let Some(address) = address else { return Ok(Value::Null) };
    connectors::gacha::fetch(&game, &address).await
}

#[tauri::command]
pub async fn connector_screenshot_pick(app: AppHandle, webview: tauri::Webview) -> CommandResult<Option<Value>> {
    trusted_state(&app, &webview)?;
    let parent = window::main_window(&app);
    tokio::task::spawn_blocking(move || connectors::ocr::pick_and_read(parent))
        .await
        .map_err(|_| "The screenshot could not be read.".to_string())?
}

#[tauri::command]
pub async fn connector_screenshot_watch_choose(app: AppHandle, webview: tauri::Webview) -> CommandResult<Value> {
    let state = trusted_state(&app, &webview)?;
    let parent = window::main_window(&app);
    let picked = tokio::task::spawn_blocking(move || {
        platform::parented_dialog(parent.as_ref(), "Choose the folder your screenshots are saved in").pick_folder()
    })
    .await
    .map_err(|_| "The folder could not be chosen.".to_string())?;
    if let Some(dir) = picked {
        let watcher = connectors::ocr::watch_folder(&app, &dir).ok_or("Memoria could not watch that folder.")?;
        state.connectors.set_watcher(Some(&dir), Some(watcher))?;
    }
    Ok(emit_connector_status(&app))
}

#[tauri::command]
pub fn connector_screenshot_watch_clear(app: AppHandle, webview: tauri::Webview) -> CommandResult<Value> {
    let state = trusted_state(&app, &webview)?;
    state.connectors.set_watcher(None, None)?;
    Ok(emit_connector_status(&app))
}

/// Opens the folder screen captures are kept in, making it first if needed.
#[tauri::command]
pub fn connector_screenshot_captures_open(webview: tauri::Webview, state: tauri::State<'_, App>) -> CommandResult<()> {
    trusted(&webview, &state)?;
    let dir = state.connectors.captures_dir();
    std::fs::create_dir_all(dir).map_err(|_| "Memoria could not make the captures folder.".to_string())?;
    platform::open_or_err(&dir.to_string_lossy(), "Windows could not open the captures folder.")
}

/// Deletes the kept screen captures and returns the new status.
#[tauri::command]
pub fn connector_screenshot_captures_clear(app: AppHandle, webview: tauri::Webview) -> CommandResult<Value> {
    let state = trusted_state(&app, &webview)?;
    state.connectors.clear_captures()?;
    Ok(emit_connector_status(&app))
}

/// Opens SKPORT's own sign-in in a separate window. The result arrives as
/// `memoria:connector-status`. Async: building a window from a synchronous
/// command deadlocks on Windows.
#[tauri::command]
pub async fn connector_skport_login(
    app: AppHandle,
    webview: tauri::Webview,
    fresh: Option<bool>,
) -> CommandResult<Value> {
    let state = trusted_state(&app, &webview)?;
    connectors::skport::open(&app, fresh.unwrap_or(false))?;
    Ok(state.connectors.status())
}

#[tauri::command]
pub async fn connector_skport_disconnect(app: AppHandle, webview: tauri::Webview) -> CommandResult<Value> {
    let state = trusted_state(&app, &webview)?;
    connectors::skport::close(&app);
    state.connectors.skport_disconnect()?;
    Ok(emit_connector_status(&app))
}

#[tauri::command]
pub fn connector_skport_link(
    webview: tauri::Webview,
    state: tauri::State<'_, App>,
    game_id: String,
    uid: Option<String>,
    region: Option<String>,
) -> CommandResult<Value> {
    trusted(&webview, &state)?;
    state
        .connectors
        .skport_link(&game_id, uid.as_deref(), region.as_deref())?;
    Ok(state.connectors.status())
}

#[tauri::command]
pub async fn connector_skport_refresh(
    app: AppHandle,
    webview: tauri::Webview,
    game_id: String,
    auto: Option<bool>,
) -> CommandResult<Value> {
    let state = trusted_state(&app, &webview)?;
    Ok(connectors::skport::refresh(&state.connectors, &game_id, auto.unwrap_or(false)).await)
}

#[tauri::command]
pub fn connector_skport_prefs(
    webview: tauri::Webview,
    state: tauri::State<'_, App>,
    changes: Value,
) -> CommandResult<Value> {
    trusted(&webview, &state)?;
    state.connectors.set_skport_prefs(&changes)?;
    Ok(state.connectors.status())
}

/// Captures the screen. "window" reads the game in front and returns the
/// reading (also sent as `memoria:screenshot-ocr`); "snip" opens the frozen
/// screen to drag on and returns null, the reading arriving as the event.
#[tauri::command]
pub async fn connector_screenshot_capture(
    app: AppHandle,
    webview: tauri::Webview,
    mode: String,
) -> CommandResult<Value> {
    trusted_state(&app, &webview)?;
    let mode = connectors::capture::Mode::parse(&mode).ok_or("Choose window or snip.")?;
    Ok(connectors::capture::start(&app, mode).await?.unwrap_or(Value::Null))
}

/// Turns the global capture shortcut on or off, or changes it. A shortcut
/// another app holds is saved but reported in `screenshotShortcut.error`.
#[tauri::command]
pub async fn connector_screenshot_set_shortcut(
    app: AppHandle,
    webview: tauri::Webview,
    enabled: bool,
    accelerator: Option<String>,
) -> CommandResult<Value> {
    let state = trusted_state(&app, &webview)?;
    let spec = accelerator.unwrap_or_else(|| state.connectors.shortcut_setting().1);
    let parsed = connectors::capture::parse_accelerator(&spec)?;
    state.connectors.save_shortcut(enabled, &parsed.display)?;
    let handle = app.clone();
    tokio::task::spawn_blocking(move || connectors::capture::apply_shortcut(&handle))
        .await
        .map_err(|_| "The capture shortcut could not be changed.".to_string())?;
    Ok(emit_connector_status(&app))
}

/// The frozen screen as raw BMP bytes: binary IPC, no PNG or base64 pass.
#[tauri::command]
pub async fn screenshot_snip_data(app: AppHandle, webview: tauri::Webview) -> CommandResult<tauri::ipc::Response> {
    snip_trusted(&app, &webview)?;
    let handle = app.clone();
    let bytes = tokio::task::spawn_blocking(move || connectors::capture::snip_data(&handle))
        .await
        .map_err(|_| "The screen capture stopped unexpectedly.".to_string())??;
    Ok(tauri::ipc::Response::new(bytes))
}

/// The snip page has the frozen screen on screen: show its window.
#[tauri::command]
pub fn screenshot_snip_shown(app: AppHandle, webview: tauri::Webview) -> CommandResult<()> {
    snip_trusted(&app, &webview)?;
    connectors::capture::snip_shown(&app);
    Ok(())
}

/// Reads the snip: `regions` (up to eight `{ x, y, width, height }` in CSS
/// pixels, read in order) or, as before, the one rectangle in `x`, `y`,
/// `width` and `height`. Several regions arrive as one reading whose lines
/// hold an empty line between regions.
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn screenshot_snip_commit(
    app: AppHandle,
    webview: tauri::Webview,
    x: Option<f64>,
    y: Option<f64>,
    width: Option<f64>,
    height: Option<f64>,
    regions: Option<Vec<connectors::capture::SnipRegion>>,
    view_width: f64,
    view_height: f64,
) -> CommandResult<()> {
    snip_trusted(&app, &webview)?;
    let regions = match (regions, x, y, width, height) {
        (Some(regions), ..) if !regions.is_empty() => regions,
        (_, Some(x), Some(y), Some(width), Some(height)) => vec![connectors::capture::SnipRegion { x, y, width, height }],
        _ => return Err("Drag around a larger area.".into()),
    };
    connectors::capture::snip_commit(&app, &regions, (view_width, view_height))
}

#[tauri::command]
pub async fn screenshot_snip_cancel(app: AppHandle, webview: tauri::Webview) -> CommandResult<()> {
    snip_trusted(&app, &webview)?;
    connectors::capture::snip_cancel(&app);
    Ok(())
}
