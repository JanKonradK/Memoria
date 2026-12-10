//! Tauri IPC commands called by the page through `memoriaDesktop`, plus origin guards.

pub mod app;
pub mod connectors;
pub mod window;

use tauri::{AppHandle, Manager};

use crate::locks::Locked;
use crate::{App, MAIN, connectors as conn};

pub type CommandResult<T> = Result<T, String>;

/// Only the app's own page in the main window may call these.
pub(crate) fn trusted(webview: &tauri::Webview, state: &App) -> CommandResult<()> {
    let same = webview.label() == MAIN
        && webview
            .url()
            .map(|u| u.origin().ascii_serialization() == state.origin)
            .unwrap_or(false);
    let quitting = state.close.locked().quitting;
    if same && !quitting {
        Ok(())
    } else {
        Err("This action is only available in Memoria.".into())
    }
}

/// Verifies `trusted` and returns the managed `App` state.
pub(crate) fn trusted_state<'a>(
    app: &'a AppHandle,
    webview: &tauri::Webview,
) -> CommandResult<tauri::State<'a, App>> {
    let state = app.state::<App>();
    trusted(webview, &state)?;
    Ok(state)
}

/// Only the snip page Memoria serves, in the snip window, may call the snip commands.
pub(crate) fn snip_trusted(app: &AppHandle, webview: &tauri::Webview) -> CommandResult<()> {
    let state = app.state::<App>();
    let ours = webview.label() == conn::capture::SNIP_LABEL
        && webview
            .url()
            .map(|u| u.origin().ascii_serialization() == state.origin && u.path() == conn::capture::SNIP_PATH)
            .unwrap_or(false);
    if ours && !state.close.locked().quitting {
        Ok(())
    } else {
        Err("This action is only available in Memoria.".into())
    }
}

pub fn invoke_handler() -> impl Fn(tauri::ipc::Invoke<tauri::Wry>) -> bool + Send + Sync + 'static {
    tauri::generate_handler![
        window::set_zoom,
        window::window_minimize,
        window::window_toggle_maximize,
        window::window_close,
        window::window_state,
        window::window_enter_compact,
        window::window_exit_compact,
        window::window_set_compact_pin,
        window::window_surface,
        window::surface_painted,
        app::launch_list,
        app::launch_choose,
        app::launch_clear,
        app::launch_start,
        app::update_check,
        app::update_download,
        app::update_install,
        app::presence_get,
        app::presence_set,
        app::presence_set_compact_shortcut,
        app::games_watch,
        app::game_notify,
        app::renderer_ready,
        app::close_result,
        app::open_external,
        app::notifications_status,
        app::notifications_test,
        app::notifications_settings,
        connectors::connector_status,
        connectors::connector_hoyolab_login,
        connectors::connector_hoyolab_disconnect,
        connectors::connector_hoyolab_link,
        connectors::connector_hoyolab_refresh,
        connectors::connector_hoyolab_redeem,
        connectors::connector_hoyolab_checkin,
        connectors::connector_hoyolab_prefs,
        connectors::connector_gacha_scan,
        connectors::connector_screenshot_pick,
        connectors::connector_screenshot_watch_choose,
        connectors::connector_screenshot_watch_clear,
        connectors::connector_screenshot_captures_open,
        connectors::connector_screenshot_captures_clear,
        connectors::connector_skport_login,
        connectors::connector_skport_disconnect,
        connectors::connector_skport_link,
        connectors::connector_skport_refresh,
        connectors::connector_skport_prefs,
        connectors::connector_hoyolab_import_browser,
        connectors::connector_skport_import_browser,
        connectors::connector_browser_start,
        connectors::connector_browser_cancel,
        connectors::connector_browser_open_helper,
        connectors::connector_screenshot_capture,
        connectors::connector_screenshot_set_shortcut,
        connectors::screenshot_snip_data,
        connectors::screenshot_snip_shown,
        connectors::screenshot_snip_commit,
        connectors::screenshot_snip_cancel,
    ]
}
