//! Window and webview configuration for the two surfaces: the frameless main
//! window and the borderless, topmost snip overlay. Both share one WebView2
//! profile and one argument list, as WebView2 requires.

use dioxus::desktop::tao::dpi::{PhysicalPosition, PhysicalSize};
use dioxus::desktop::tao::window::{Icon, ResizeDirection};
use dioxus::desktop::{Config, LogicalSize, WindowBuilder, WindowCloseBehaviour};

use crate::assets::{self, Surface};
use crate::env::RuntimeEnv;
use crate::shell::ScreenRect;

/// The Tauri window's minimum (main.rs `create_window`) and a first size that
/// fits two columns of steps.
pub const MIN_SIZE: (f64, f64) = (360.0, 480.0);
pub const START_SIZE: (f64, f64) = (1180.0, 860.0);
/// Painted before the page: the dark ground, so a cold start never flashes white.
pub const GROUND: (u8, u8, u8, u8) = (18, 19, 23, 255);
pub const SNIP_TITLE: &str = "Capture game screenshot · Memoria";

/// The taskbar and Alt+Tab icon: Memoria's own.
pub fn window_icon() -> Option<Icon> {
    dioxus::desktop::icon_from_memory::<Icon>(assets::ICON).ok()
}

pub fn main_window(env: &RuntimeEnv) -> WindowBuilder {
    let builder = WindowBuilder::new()
        .with_title(env.title())
        // The page draws the title bar (ui/chrome.rs); Windows keeps the
        // shadow, rounded corners, Snap and the resize edges.
        .with_decorations(false)
        // dioxus' own Config::new pins debug windows on top; this one never is.
        .with_always_on_top(false)
        .with_min_inner_size(LogicalSize::new(MIN_SIZE.0, MIN_SIZE.1))
        .with_inner_size(LogicalSize::new(START_SIZE.0, START_SIZE.1))
        .with_window_icon(window_icon());
    #[cfg(windows)]
    let builder = {
        use dioxus::desktop::tao::platform::windows::WindowBuilderExtWindows;
        builder.with_undecorated_shadow(true)
    };
    builder
}

fn shared(env: &RuntimeEnv, surface: Surface) -> Config {
    Config::new()
        .with_menu(None)
        .with_data_directory(env.default_webview_dir())
        .with_windows_browser_args(env.browser_args())
        .with_custom_head(assets::head(surface))
        // DevTools stay off in a release build unless a check run asked for CDP.
        .with_disable_context_menu(!cfg!(debug_assertions) && env.cdp_port.is_none())
}

pub fn main_config(env: &RuntimeEnv, close_to_tray: bool) -> Config {
    let config = shared(env, Surface::Main)
        .with_window(main_window(env))
        .with_background_color(GROUND)
        .with_close_behaviour(close_behaviour(close_to_tray))
        // Left-click on the tray brings the window back, as in the Tauri app.
        .with_tray_icon_show_window_on_click(true);
    match window_icon() {
        Some(icon) => config.with_icon(icon),
        None => config,
    }
}

pub fn close_behaviour(close_to_tray: bool) -> WindowCloseBehaviour {
    if close_to_tray {
        WindowCloseBehaviour::WindowHides
    } else {
        WindowCloseBehaviour::WindowCloses
    }
}

/// Covers `place` (a monitor, in physical pixels), or a centred default.
pub fn snip_window(place: Option<ScreenRect>) -> WindowBuilder {
    let builder = WindowBuilder::new()
        .with_title(SNIP_TITLE)
        .with_decorations(false)
        .with_always_on_top(true)
        .with_resizable(false)
        .with_transparent(true)
        .with_focused(true);
    let builder = match place {
        Some(rect) => builder
            .with_position(PhysicalPosition::new(rect.x, rect.y))
            .with_inner_size(PhysicalSize::new(rect.width, rect.height)),
        None => builder.with_inner_size(LogicalSize::new(960.0, 600.0)),
    };
    #[cfg(windows)]
    let builder = {
        use dioxus::desktop::tao::platform::windows::WindowBuilderExtWindows;
        builder.with_skip_taskbar(true).with_undecorated_shadow(false)
    };
    builder
}

pub fn snip_config(env: &RuntimeEnv, place: Option<ScreenRect>) -> Config {
    shared(env, Surface::Snip)
        .with_window(snip_window(place))
        // See-through: the overlay dims the screen instead of hiding it.
        .with_background_color((0, 0, 0, 0))
        .with_close_behaviour(WindowCloseBehaviour::WindowCloses)
}

/// The eight resize handles a frameless window draws for itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edge {
    N,
    S,
    E,
    W,
    Ne,
    Nw,
    Se,
    Sw,
}

impl Edge {
    pub const ALL: [Edge; 8] = [
        Self::N,
        Self::S,
        Self::E,
        Self::W,
        Self::Ne,
        Self::Nw,
        Self::Se,
        Self::Sw,
    ];

    pub fn direction(self) -> ResizeDirection {
        match self {
            Self::N => ResizeDirection::North,
            Self::S => ResizeDirection::South,
            Self::E => ResizeDirection::East,
            Self::W => ResizeDirection::West,
            Self::Ne => ResizeDirection::NorthEast,
            Self::Nw => ResizeDirection::NorthWest,
            Self::Se => ResizeDirection::SouthEast,
            Self::Sw => ResizeDirection::SouthWest,
        }
    }

    pub fn class(self) -> &'static str {
        match self {
            Self::N => "n",
            Self::S => "s",
            Self::E => "e",
            Self::W => "w",
            Self::Ne => "ne",
            Self::Nw => "nw",
            Self::Se => "se",
            Self::Sw => "sw",
        }
    }
}

/// Two presses on the title bar this close together are a double-click,
/// where Windows did not take it itself (no `app-region` support).
pub const DOUBLE_PRESS_MS: u64 = 500;

pub fn is_double_press(previous_ms: Option<u64>, now_ms: u64) -> bool {
    previous_ms.is_some_and(|before| now_ms.saturating_sub(before) <= DOUBLE_PRESS_MS)
}

#[cfg(test)]
mod tests {
    use super::*;
    use dioxus::desktop::tao::dpi::{PixelUnit, Position, Size};

    fn env() -> RuntimeEnv {
        RuntimeEnv::from_lookup(|key| match key {
            "MEMORIA_INSTANCE" => Some("unit".into()),
            "MEMORIA_CDP_PORT" => Some("9444".into()),
            _ => None,
        })
    }

    #[test]
    fn the_main_window_is_frameless_and_never_topmost() {
        let attrs = main_window(&env()).window;
        assert!(!attrs.decorations);
        assert!(!attrs.always_on_top);
        assert!(attrs.resizable);
        assert_eq!(attrs.title, "Memoria (unit)");
        assert_eq!(
            attrs.inner_size,
            Some(Size::Logical(LogicalSize::new(START_SIZE.0, START_SIZE.1)))
        );
        let min = attrs.inner_size_constraints;
        assert_eq!(
            (min.min_width, min.min_height),
            (
                Some(PixelUnit::Logical(MIN_SIZE.0.into())),
                Some(PixelUnit::Logical(MIN_SIZE.1.into()))
            )
        );
        assert!(attrs.window_icon.is_some(), "the bundled .ico decodes");
    }

    #[test]
    fn the_snip_overlay_is_borderless_topmost_and_covers_its_monitor() {
        let place = ScreenRect {
            x: -1920,
            y: 0,
            width: 1920,
            height: 1080,
        };
        let attrs = snip_window(Some(place)).window;
        assert!(!attrs.decorations && attrs.always_on_top && attrs.transparent && attrs.focused);
        assert!(!attrs.resizable);
        assert_eq!(attrs.title, SNIP_TITLE);
        assert_eq!(
            attrs.position,
            Some(Position::Physical(PhysicalPosition::new(-1920, 0)))
        );
        assert_eq!(attrs.inner_size, Some(Size::Physical(PhysicalSize::new(1920, 1080))));
        assert!(snip_window(None).window.position.is_none());
    }

    #[test]
    fn closing_follows_the_tray_setting() {
        assert_eq!(close_behaviour(true), WindowCloseBehaviour::WindowHides);
        assert_eq!(close_behaviour(false), WindowCloseBehaviour::WindowCloses);
        // Both configs build without a running event loop.
        let _ = main_config(&env(), true);
        let _ = snip_config(&env(), None);
    }

    #[test]
    fn edges_map_to_resize_directions() {
        let mut classes: Vec<_> = Edge::ALL.iter().map(|edge| edge.class()).collect();
        classes.sort_unstable();
        classes.dedup();
        assert_eq!(classes.len(), 8);
        assert_eq!(Edge::Nw.direction(), ResizeDirection::NorthWest);
        assert_eq!(Edge::S.direction(), ResizeDirection::South);
    }

    #[test]
    fn double_presses_are_told_apart() {
        assert!(!is_double_press(None, 1_000));
        assert!(is_double_press(Some(1_000), 1_400));
        assert!(is_double_press(Some(1_000), 1_500));
        assert!(!is_double_press(Some(1_000), 1_501));
    }
}
