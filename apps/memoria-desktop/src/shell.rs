//! The shell's state behind the tray, the shortcut, the title bar and the
//! snip overlay. Pure, so every command is tested without a window; ui/app.rs
//! applies the effects to the real windows.

use crate::hotkey::HotkeyStatus;

/// What the tray menu and the shell controls can ask for. Ids are the tray's
/// menu ids, so a click maps straight back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    ToggleWindow,
    CloseToTray,
    Quiet,
    OpenSnip,
    Quit,
}

impl Command {
    pub const ALL: [Command; 5] = [
        Self::ToggleWindow,
        Self::CloseToTray,
        Self::Quiet,
        Self::OpenSnip,
        Self::Quit,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Self::ToggleWindow => "toggle-window",
            Self::CloseToTray => "close-to-tray",
            Self::Quiet => "quiet",
            Self::OpenSnip => "open-snip",
            Self::Quit => "quit",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|command| command.id() == id)
    }

    /// The tray's words, Memoria's where it has them (main.rs `create_tray`).
    pub fn label(self) -> &'static str {
        match self {
            Self::ToggleWindow => "Show / hide Memoria",
            Self::CloseToTray => "Keep running when closed",
            Self::Quiet => "Quiet mode",
            Self::OpenSnip => "Capture game screenshot",
            Self::Quit => "Quit Memoria",
        }
    }
}

/// What applying a command asks of the windows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effect {
    None,
    ToggleWindow,
    /// The tray's checks follow the state.
    SyncChecks,
    OpenSnip,
    Quit,
}

/// A rectangle in physical screen pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScreenRect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

/// The smallest drag that counts as a region, in CSS pixels: a click is not one.
pub const MIN_REGION_CSS: f64 = 8.0;

/// The CSS rectangle a drag from `a` to `b` covers, corners in any order.
pub fn drag_rect(a: (f64, f64), b: (f64, f64)) -> (f64, f64, f64, f64) {
    (a.0.min(b.0), a.1.min(b.1), (a.0 - b.0).abs(), (a.1 - b.1).abs())
}

/// A drag in the overlay's CSS pixels as physical screen pixels: scaled by the
/// monitor's DPI and offset by where the overlay's monitor sits.
pub fn drag_to_screen(a: (f64, f64), b: (f64, f64), scale: f64, origin: (i32, i32)) -> Option<ScreenRect> {
    let (left, top, width, height) = drag_rect(a, b);
    if width < MIN_REGION_CSS || height < MIN_REGION_CSS {
        return None;
    }
    let scale = if scale.is_finite() && scale > 0.0 { scale } else { 1.0 };
    Some(ScreenRect {
        x: origin.0 + (left * scale).round() as i32,
        y: origin.1 + (top * scale).round() as i32,
        width: (width * scale).round() as u32,
        height: (height * scale).round() as u32,
    })
}

/// What the overlay window sends back to the main one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SnipEvent {
    Opened,
    Region(ScreenRect),
    Cancelled,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SnipStatus {
    Closed,
    Open,
    Captured(ScreenRect),
    Cancelled,
}

impl SnipStatus {
    pub fn data(&self) -> &'static str {
        match self {
            Self::Closed => "closed",
            Self::Open => "open",
            Self::Captured(_) => "captured",
            Self::Cancelled => "cancelled",
        }
    }

    pub fn label(&self) -> String {
        match self {
            Self::Closed => "Closed".into(),
            Self::Open => "Open".into(),
            Self::Captured(r) => format!("{}×{} at {}, {}", r.width, r.height, r.x, r.y),
            Self::Cancelled => "Cancelled".into(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShellState {
    pub close_to_tray: bool,
    pub quiet: bool,
    pub hotkey: HotkeyStatus,
    pub hotkey_presses: u32,
    pub snip: SnipStatus,
    pub captures: u32,
}

impl Default for ShellState {
    fn default() -> Self {
        Self {
            // Memoria's default: closing keeps it in the tray.
            close_to_tray: true,
            quiet: false,
            hotkey: HotkeyStatus::Pending,
            hotkey_presses: 0,
            snip: SnipStatus::Closed,
            captures: 0,
        }
    }
}

impl ShellState {
    pub fn apply(&mut self, command: Command) -> Effect {
        match command {
            Command::ToggleWindow => Effect::ToggleWindow,
            Command::CloseToTray => {
                self.close_to_tray = !self.close_to_tray;
                Effect::SyncChecks
            }
            Command::Quiet => {
                self.quiet = !self.quiet;
                Effect::SyncChecks
            }
            Command::OpenSnip => Effect::OpenSnip,
            Command::Quit => Effect::Quit,
        }
    }

    /// The shortcut went down. Quiet mode swallows it.
    pub fn hotkey_pressed(&mut self) -> Effect {
        self.hotkey_presses += 1;
        if self.quiet { Effect::None } else { Effect::OpenSnip }
    }

    pub fn snip(&mut self, event: SnipEvent) {
        self.snip = match event {
            SnipEvent::Opened => SnipStatus::Open,
            SnipEvent::Region(rect) => {
                self.captures += 1;
                SnipStatus::Captured(rect)
            }
            SnipEvent::Cancelled => SnipStatus::Cancelled,
        };
    }

    /// The overlay went away without saying why (closed from outside).
    pub fn snip_closed(&mut self) {
        if self.snip == SnipStatus::Open {
            self.snip = SnipStatus::Closed;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menu_ids_round_trip_and_unknown_ids_are_ignored() {
        for command in Command::ALL {
            assert_eq!(Command::from_id(command.id()), Some(command));
            assert!(!command.label().is_empty());
        }
        assert_eq!(Command::from_id("about"), None);
        let mut ids: Vec<_> = Command::ALL.iter().map(|c| c.id()).collect();
        ids.dedup();
        assert_eq!(ids.len(), Command::ALL.len());
    }

    #[test]
    fn checks_toggle_and_ask_the_tray_to_follow() {
        let mut shell = ShellState::default();
        assert!(shell.close_to_tray);
        assert_eq!(shell.apply(Command::CloseToTray), Effect::SyncChecks);
        assert!(!shell.close_to_tray);
        assert_eq!(shell.apply(Command::Quiet), Effect::SyncChecks);
        assert!(shell.quiet);
        assert_eq!(shell.apply(Command::ToggleWindow), Effect::ToggleWindow);
        assert_eq!(shell.apply(Command::OpenSnip), Effect::OpenSnip);
        assert_eq!(shell.apply(Command::Quit), Effect::Quit);
    }

    #[test]
    fn quiet_mode_swallows_the_shortcut_but_counts_it() {
        let mut shell = ShellState::default();
        assert_eq!(shell.hotkey_pressed(), Effect::OpenSnip);
        shell.apply(Command::Quiet);
        assert_eq!(shell.hotkey_pressed(), Effect::None);
        assert_eq!(shell.hotkey_presses, 2);
    }

    #[test]
    fn drags_become_screen_rects_at_any_dpi_and_monitor() {
        assert_eq!(drag_rect((50.0, 80.0), (10.0, 20.0)), (10.0, 20.0, 40.0, 60.0));
        let rect = drag_to_screen((110.0, 60.0), (10.0, 20.0), 1.5, (-1920, 0)).unwrap();
        assert_eq!(
            rect,
            ScreenRect {
                x: -1905,
                y: 30,
                width: 150,
                height: 60
            }
        );
        assert_eq!(
            drag_to_screen((0.0, 0.0), (4.0, 300.0), 1.0, (0, 0)),
            None,
            "a sliver is a click"
        );
        let odd = drag_to_screen((0.0, 0.0), (10.0, 10.0), f64::NAN, (5, 5)).unwrap();
        assert_eq!(
            odd,
            ScreenRect {
                x: 5,
                y: 5,
                width: 10,
                height: 10
            }
        );
    }

    #[test]
    fn the_overlay_reports_back() {
        let mut shell = ShellState::default();
        shell.snip(SnipEvent::Opened);
        assert_eq!(shell.snip.data(), "open");
        let rect = ScreenRect {
            x: -1920,
            y: 40,
            width: 300,
            height: 120,
        };
        shell.snip(SnipEvent::Region(rect));
        assert_eq!(shell.snip, SnipStatus::Captured(rect));
        assert_eq!(shell.snip.label(), "300×120 at -1920, 40");
        assert_eq!(shell.captures, 1);
        // A late close after a capture keeps the capture.
        shell.snip_closed();
        assert_eq!(shell.snip.data(), "captured");
        shell.snip(SnipEvent::Opened);
        shell.snip_closed();
        assert_eq!(shell.snip, SnipStatus::Closed);
        shell.snip(SnipEvent::Cancelled);
        assert_eq!(shell.snip.label(), "Cancelled");
    }
}
