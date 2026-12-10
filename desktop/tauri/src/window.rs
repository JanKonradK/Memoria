//! Main window geometry, lifecycle, creation, zoom, and page event delivery.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use rfd::MessageLevel as MessageDialogKind;
use serde_json::{json, Value};
use tauri::webview::{NewWindowResponse, PageLoadEvent};
use tauri::{AppHandle, Manager, PhysicalPosition, PhysicalSize, WebviewUrl, WebviewWindow, WindowEvent};

use crate::locks::Locked;
use crate::{App, MAIN, platform, store, surface};

/// The page draws the window's title bar. Until it says it is ready, Windows'
/// own frame is the way back to moving and closing a window that never loaded.
#[derive(Default)]
pub struct FrameFallback {
    /// A check is waiting to run.
    pub armed: bool,
    /// Windows' frame was put back because the page was not ready in time.
    pub restored: bool,
}

/// How long a shown window waits for its page before getting Windows' frame back.
const FRAME_FALLBACK: Duration = Duration::from_secs(10);

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bounds {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

/// How many pixels two rectangles share.
pub fn overlap(a: &Bounds, b: &Bounds) -> i64 {
    let w = (a.x + a.width as i32).min(b.x + b.width as i32) - a.x.max(b.x);
    let h = (a.y + a.height as i32).min(b.y + b.height as i32) - a.y.max(b.y);
    (w.max(0) as i64) * (h.max(0) as i64)
}

/// The display `b` overlaps most, if it overlaps any.
pub fn best_area(b: &Bounds, areas: &[Bounds]) -> Option<Bounds> {
    areas
        .iter()
        .copied()
        .filter(|area| overlap(b, area) > 0)
        .max_by_key(|area| overlap(b, area))
}

/// Places a saved window on the display it overlaps most, or centres a new one.
pub fn window_bounds(saved: Option<Bounds>, areas: &[Bounds]) -> Bounds {
    let fallback = Bounds {
        x: 0,
        y: 0,
        width: 1280,
        height: 900,
    };
    let valid = saved.filter(|b| (360..=10000).contains(&b.width) && (320..=10000).contains(&b.height));
    let area_overlap = |area: &Bounds| -> i64 { valid.map_or(0, |b| overlap(&b, area)) };
    let area = areas
        .iter()
        .copied()
        .max_by_key(area_overlap)
        .filter(|_| !areas.is_empty())
        .unwrap_or(fallback);
    let area = if valid.is_some() && area_overlap(&area) > 0 {
        area
    } else {
        areas.first().copied().unwrap_or(fallback)
    };
    let restore = valid.filter(|_| area_overlap(&area) > 0);
    let width = area.width.min(restore.map_or(1280, |b| b.width).max(360));
    let height = area.height.min(restore.map_or(900, |b| b.height).max(480));
    let (x, y) = match restore {
        Some(b) => (
            b.x.clamp(area.x, area.x + area.width as i32 - width as i32),
            b.y.clamp(area.y, area.y + area.height as i32 - height as i32),
        ),
        None => (
            area.x + (area.width - width) as i32 / 2,
            area.y + (area.height - height) as i32 / 2,
        ),
    };
    Bounds { x, y, width, height }
}

pub fn monitor_areas(app: &AppHandle) -> Vec<Bounds> {
    app.available_monitors()
        .unwrap_or_default()
        .iter()
        .map(|m| {
            let area = m.work_area();
            Bounds {
                x: area.position.x,
                y: area.position.y,
                width: area.size.width,
                height: area.size.height,
            }
        })
        .filter(|b| b.width > 0 && b.height > 0)
        .collect()
}

pub fn main_window(app: &AppHandle) -> Option<WebviewWindow> {
    app.get_webview_window(MAIN)
}

/// Delivers an event to the page's `memoriaDesktop` listeners.
pub fn emit(app: &AppHandle, channel: &str, payload: Value) {
    if let Some(window) = main_window(app) {
        let script = format!(
            "window.__memoriaDesktopEmit && window.__memoriaDesktopEmit({}, {})",
            json!(channel),
            payload
        );
        let _ = window.eval(script);
    }
}

/// A window hidden in the tray stops painting and lets WebView2 give memory
/// back; the page keeps running so sync and game notices still work.
pub fn set_background(window: &WebviewWindow, background: bool) {
    #[cfg(windows)]
    let _ = window.with_webview(move |webview| unsafe {
        use webview2_com::Microsoft::Web::WebView2::Win32::{
            ICoreWebView2_19, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL,
        };
        use windows_core::Interface;
        let controller = webview.controller();
        let _ = controller.SetIsVisible(!background);
        if let Ok(core) = controller
            .CoreWebView2()
            .and_then(|core| core.cast::<ICoreWebView2_19>())
        {
            let _ = core.SetMemoryUsageTargetLevel(if background {
                COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW
            } else {
                COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL
            });
        }
    });
    #[cfg(not(windows))]
    let _ = (window, background);
}

/// Brings the full app forward: the tray, a second start, a notice, a snip's
/// reading, an update and quitting all land here. The quick card steps aside
/// first, putting the full window back as it was.
pub fn focus_window(app: &AppHandle) {
    if surface::leave(app, surface::Leave::Full, None) {
        return;
    }
    if let Some(window) = main_window(app) {
        set_background(&window, false);
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
        app.state::<App>().surface.locked().shown();
        arm_frame_fallback(app);
    }
}

/// Called whenever the window comes on screen. If the page has not drawn its
/// title bar within FRAME_FALLBACK, Windows' frame comes back so the window can
/// still be moved, resized and closed.
pub fn arm_frame_fallback(app: &AppHandle) {
    let state = app.state::<App>();
    if state.close.locked().ready {
        return;
    }
    if std::mem::replace(&mut state.frame.locked().armed, true) {
        return;
    }
    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(FRAME_FALLBACK).await;
        let state = handle.state::<App>();
        // Held across the check and the restore: a renderer_ready landing in
        // between waits here, then sees `restored` and takes the frame away
        // again, so Windows' title bar never sticks over a ready page.
        let mut frame = state.frame.locked();
        frame.armed = false;
        if state.close.locked().ready {
            return;
        }
        if let Some(window) = main_window(&handle)
            && window.set_decorations(true).is_ok()
        {
            frame.restored = true;
        }
    });
}

/// What the page's title bar shows: maximized or not, focused or not, and the
/// zoom it undoes to stay the size of Windows' own.
pub fn current_window_state(app: &AppHandle) -> Option<Value> {
    let window = main_window(app)?;
    Some(json!({
        "maximized": window.is_maximized().unwrap_or(false),
        "focused": window.is_focused().unwrap_or(false),
        "zoom": *app.state::<App>().zoom.locked(),
    }))
}

/// Tells the title bar about a change, and only a change: resizing fires often.
pub fn emit_window_state(app: &AppHandle, focused: Option<bool>) {
    let Some(mut next) = current_window_state(app) else { return };
    if let Some(focused) = focused {
        // The event's own word: is_focused can still read the moment before.
        next["focused"] = json!(focused);
    }
    let before = app.state::<App>().window_state.locked().replace(next.clone());
    if before.as_ref() != Some(&next) {
        emit(app, "memoria:window-state", next);
    }
}

/// Closing the window, from the page's title bar or from Windows (Alt+F4, the
/// taskbar): into the tray, or a save and quit. One path, so both behave alike.
pub fn close_window(app: &AppHandle) {
    // The quick card closes to where it came from; it never quits Memoria.
    if surface::dismiss(app) {
        return;
    }
    let state = app.state::<App>();
    let pending = state.close.locked().pending.is_some();
    if state.prefs.get().close_to_tray && !pending {
        save_bounds(app);
        hide_to_tray(app);
    } else {
        request_close(app);
    }
}

pub fn save_bounds(app: &AppHandle) {
    let state = app.state::<App>();
    // Under the quick card the full window is never maximized; the card knows whether it was.
    let card_maximized = state.surface.locked().card().map(|card| card.was_maximized);
    let maximized = card_maximized
        .unwrap_or_else(|| main_window(app).and_then(|w| w.is_maximized().ok()).unwrap_or(false));
    surface::save_card_position(app);
    let saved = *state.bounds.locked();
    if let Some(b) = saved {
        let _ = store::write_json(
            &state.bounds_file(),
            &json!({ "x": b.x, "y": b.y, "width": b.width, "height": b.height, "maximized": maximized, "physical": true }),
        );
    }
}

/// Notes where the window is. The full window's place is never overwritten
/// by the quick card's, nor by the moves of a change between the two.
pub fn record_bounds(window: &WebviewWindow) {
    let state = window.state::<App>();
    let (full, card) = {
        let machine = state.surface.locked();
        (machine.records_full_bounds(), machine.records_card_bounds())
    };
    if !(full || card) || window.is_maximized().unwrap_or(false) || window.is_minimized().unwrap_or(false) {
        return;
    }
    if let (Ok(position), Ok(size)) = (window.outer_position(), window.inner_size())
        && size.width > 0
        && size.height > 0
    {
        let bounds = Some(Bounds {
            x: position.x,
            y: position.y,
            width: size.width,
            height: size.height,
        });
        if full {
            *state.bounds.locked() = bounds;
        } else {
            *state.compact_bounds.locked() = bounds;
        }
    }
}

/// Asks the page to save, then quits once it confirms.
pub fn request_close(app: &AppHandle) {
    let state = app.state::<App>();
    let id = {
        let mut close = state.close.locked();
        if close.pending.is_some() || close.quitting {
            return;
        }
        if !close.ready {
            close.quitting = true;
            drop(close);
            save_bounds(app);
            app.exit(0);
            return;
        }
        let id = store::new_token();
        close.pending = Some(id.clone());
        id
    };
    focus_window(app);
    emit(app, "memoria:close-request", json!(id));
    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_secs(30)).await;
        let state = handle.state::<App>();
        let timed_out = {
            let mut close = state.close.locked();
            if close.pending.as_deref() == Some(id.as_str()) {
                close.pending = None;
                close.install_on_quit = false;
                true
            } else {
                false
            }
        };
        if timed_out {
            platform::message(
                &handle,
                MessageDialogKind::Warning,
                "Memoria is still saving",
                "Memoria could not confirm that your changes were saved. Keep the app open, then try closing it again.",
            );
        }
    });
}

/// Closing the window hides it while Memoria keeps watching for games and syncing.
pub fn hide_to_tray(app: &AppHandle) {
    if let Some(window) = main_window(app) {
        surface::hide_window(&window);
        set_background(&window, true);
    }
    let state = app.state::<App>();
    state.surface.locked().hidden();
    let first = {
        let mut close = state.close.locked();
        !std::mem::replace(&mut close.tray_hint_shown, true)
    };
    if first {
        platform::show_notice(
            app,
            "Memoria is still running",
            "It stays in the tray. Right-click its icon to quit.",
            "gentle",
            "classic",
            None,
        );
    }
}

/// `background`: started at sign-in, so the window stays in the tray until asked for.
pub fn create_window(app: &AppHandle, token: &str, background: bool) -> tauri::Result<()> {
    let state = app.state::<App>();
    let origin = state.origin.clone();
    let script = include_str!("bridge.js")
        .replace("__ORIGIN__", &json!(origin).to_string())
        .replace("__TOKEN__", &json!(token).to_string());
    let url: tauri::Url = format!("{origin}/").parse().expect("loopback URL");
    let nav_origin = origin.clone();
    let shown = Arc::new(Mutex::new(background));
    // The page draws the title bar (WindowChrome.tsx). Windows keeps the rest:
    // rounded corners, the shadow, Snap, and the resize edges.
    let builder = tauri::WebviewWindowBuilder::new(app, MAIN, WebviewUrl::External(url))
        .title("Memoria")
        .min_inner_size(360.0, 480.0)
        .visible(false)
        .decorations(false)
        .shadow(true)
        .background_color(tauri::window::Color(18, 19, 23, 255))
        .data_directory(state.data.join("webview"))
        .initialization_script(&script)
        .on_navigation(move |url| {
            if url.origin().ascii_serialization() == nav_origin {
                return true;
            }
            if let Some(external) = platform::external_url(url.as_str()) {
                platform::shell_open(&external);
            }
            false
        })
        .on_new_window(|url, _| {
            if let Some(external) = platform::external_url(url.as_str()) {
                platform::shell_open(&external);
            }
            NewWindowResponse::Deny
        })
        .on_page_load(move |window, payload| match payload.event() {
            // A reload or navigation starts a page that has not registered its close handler yet.
            PageLoadEvent::Started => window.state::<App>().close.locked().ready = false,
            PageLoadEvent::Finished => {
                let mut shown = shown.locked();
                if !*shown {
                    *shown = true;
                    let _ = window.show();
                    let _ = window.set_focus();
                    window.state::<App>().surface.locked().shown();
                    arm_frame_fallback(window.app_handle());
                }
            }
        });
    let window = builder.additional_browser_args(&webview_browser_args()).build()?;
    if background {
        // Painting nothing and holding little memory, as if it had been closed to the tray.
        set_background(&window, true);
    }

    let saved = store::read_json(&state.bounds_file());
    let saved_bounds = saved.as_ref().filter(|v| v["physical"] == true).and_then(|v| {
        Some(Bounds {
            x: v["x"].as_i64()? as i32,
            y: v["y"].as_i64()? as i32,
            width: v["width"].as_u64()? as u32,
            height: v["height"].as_u64()? as u32,
        })
    });
    let bounds = window_bounds(saved_bounds, &monitor_areas(app));
    let _ = window.set_size(PhysicalSize::new(bounds.width, bounds.height));
    let _ = window.set_position(PhysicalPosition::new(bounds.x, bounds.y));
    *state.bounds.locked() = Some(bounds);
    if saved.as_ref().is_some_and(|v| v["maximized"] == true) {
        let _ = window.maximize();
    }
    let zoom = store::read_json(&state.zoom_file())
        .and_then(|v| v["zoom"].as_f64())
        .map_or(1.0, |zoom| zoom_step(zoom, 0));
    *state.zoom.locked() = zoom;
    if zoom != 1.0 {
        let _ = window.set_zoom(zoom);
    }

    let handle = app.clone();
    let tracked = window.clone();
    window.on_window_event(move |event| match event {
        WindowEvent::CloseRequested { api, .. } => {
            if handle.state::<App>().close.locked().quitting {
                return;
            }
            api.prevent_close();
            close_window(&handle);
        }
        WindowEvent::Moved(_) => record_bounds(&tracked),
        WindowEvent::Resized(_) => {
            record_bounds(&tracked);
            emit_window_state(&handle, None);
        }
        WindowEvent::Focused(focused) => {
            if *focused {
                surface::focused(&handle, &tracked);
            }
            emit_window_state(&handle, Some(*focused));
        }
        _ => {}
    });
    Ok(())
}

/// Browser arguments for webviews on the main window's profile, which must all
/// agree. Passing arguments replaces wry's defaults, so they are repeated.
/// Scrollbars are Windows 11's thin overlay ones. A check run (MEMORIA_INSTANCE)
/// drives the window over the DevTools port; some machines ignore
/// WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS, so the port is passed here too.
pub fn webview_browser_args() -> String {
    let mut args = String::from(
        "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection --enable-features=FluentOverlayScrollbar",
    );
    let port = std::env::var_os("MEMORIA_INSTANCE")
        .and(std::env::var("MEMORIA_DEBUG_PORT").ok())
        .and_then(|port| port.parse::<u16>().ok());
    if let Some(port) = port {
        args.push_str(&format!(" --remote-debugging-port={port}"));
    }
    args
}

/// The zoom levels Ctrl and + or - step through, as in a browser.
const ZOOM_LEVELS: [f64; 11] = [0.5, 0.67, 0.75, 0.8, 0.9, 1.0, 1.1, 1.25, 1.5, 1.75, 2.0];

/// The level `step` places away from `current`. Zero snaps to the nearest level;
/// a step past either end stays at that end.
pub fn zoom_step(current: f64, step: i32) -> f64 {
    let nearest = ZOOM_LEVELS
        .iter()
        .enumerate()
        .min_by(|a, b| (a.1 - current).abs().total_cmp(&(b.1 - current).abs()))
        .map_or(5, |(index, _)| index);
    let index = (nearest as i32 + step).clamp(0, ZOOM_LEVELS.len() as i32 - 1);
    ZOOM_LEVELS[index as usize]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zoom_steps_through_browser_levels() {
        assert_eq!(zoom_step(1.0, 1), 1.1);
        assert_eq!(zoom_step(1.0, -1), 0.9);
        assert_eq!(zoom_step(0.5, -1), 0.5);
        assert_eq!(zoom_step(2.0, 1), 2.0);
        // A hand-edited or old value snaps to the nearest level first.
        assert_eq!(zoom_step(1.3, 0), 1.25);
        assert_eq!(zoom_step(9.0, 0), 2.0);
    }

    #[test]
    fn windows_stay_on_screen() {
        let screen = Bounds {
            x: 0,
            y: 0,
            width: 1920,
            height: 1040,
        };
        let fresh = window_bounds(None, &[screen]);
        assert_eq!(
            fresh,
            Bounds {
                x: 320,
                y: 70,
                width: 1280,
                height: 900
            }
        );
        let saved = Bounds {
            x: 100,
            y: 50,
            width: 1000,
            height: 700,
        };
        assert_eq!(window_bounds(Some(saved), &[screen]), saved);
        // A window left on a monitor that is gone comes back to one that exists.
        let lost = Bounds {
            x: 4000,
            y: 50,
            width: 1000,
            height: 700,
        };
        assert_eq!(
            window_bounds(Some(lost), &[screen]),
            Bounds {
                x: 320,
                y: 70,
                width: 1280,
                height: 900
            }
        );
        let huge = Bounds {
            x: -50,
            y: 0,
            width: 3000,
            height: 2000,
        };
        let fitted = window_bounds(Some(huge), &[screen]);
        assert_eq!((fitted.width, fitted.height, fitted.x, fitted.y), (1920, 1040, 0, 0));
    }

    #[test]
    fn a_window_belongs_to_the_display_it_overlaps_most() {
        let left = Bounds { x: 0, y: 0, width: 1920, height: 1040 };
        let right = Bounds { x: 1920, y: 0, width: 2560, height: 1400 };
        let straddling = Bounds { x: 1800, y: 100, width: 380, height: 520 };
        assert_eq!(overlap(&straddling, &left), 120 * 520);
        assert_eq!(best_area(&straddling, &[left, right]), Some(right));
        let gone = Bounds { x: 9000, y: 0, width: 380, height: 520 };
        assert_eq!(best_area(&gone, &[left, right]), None);
        assert_eq!(overlap(&gone, &left), 0);
    }
}
