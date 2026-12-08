//! The host services a Memoria shell provides, as plain Rust traits with no
//! windowing or webview types, so Windows, macOS, iOS and Android shells can
//! each implement them and the app core stays the same.
//!
//! | Trait              | Windows (desktop/tauri today)        | Elsewhere                          |
//! |--------------------|--------------------------------------|------------------------------------|
//! | [`HostEvents`]     | `memoria:*` window events            | UI signals                         |
//! | [`Notifier`]       | WinRT toasts (reminders.rs)          | UserNotifications / NotificationManager |
//! | [`SecretStore`]    | DPAPI (dpapi.rs)                     | Keychain / Keystore                |
//! | [`ProcessWatcher`] | ToolHelp snapshot (presence.rs)      | NSWorkspace; unsupported on mobile |
//! | [`ScreenCapture`]  | GDI BitBlt (connectors/capture.rs)   | ScreenCaptureKit / MediaProjection |
//! | [`OcrEngine`]      | Windows.Media.Ocr (connectors/ocr.rs)| Vision / ML Kit                    |
//! | [`Autostart`]      | Run key (presence.rs)                | SMAppService; unsupported on mobile|
//! | [`FilePicker`]     | rfd dialogs                          | NSOpenPanel / document pickers     |
//! | [`AppUpdater`]     | signed GitHub releases (update.rs)   | the platform's store               |
//!
//! Every call may block (a dialog, a capture, an OCR pass): call off the UI
//! thread. [`mock`] holds in-memory implementations for tests and previews.

pub mod mock;

use std::collections::BTreeSet;
use std::fmt;
use std::path::PathBuf;

pub use memoria_model::{AlarmTone, NotificationStyle};

/// Why a host call did nothing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HostError {
    /// This platform has no such service (process watching on iOS).
    Unsupported,
    /// The user or the system refused (notifications off, capture permission denied).
    Denied,
    /// The service failed; the message is for the player.
    Failed(String),
}

impl fmt::Display for HostError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unsupported => f.write_str("This device does not support that."),
            Self::Denied => f.write_str("Permission was not given."),
            Self::Failed(message) => f.write_str(message),
        }
    }
}

impl std::error::Error for HostError {}

pub type HostResult<T> = Result<T, HostError>;

/// What the host tells the UI happened outside it.
#[derive(Clone, Debug, PartialEq)]
pub enum HostEvent {
    /// The saved document changed underneath the UI (a sync arrival, a tray action).
    StateChanged { changed_collections: Vec<String> },
    /// Wi-Fi sync, relay or cloud folder status.
    SyncStatus {
        channel: String,
        ok: bool,
        message: Option<String>,
    },
    /// A followed game started.
    GameStarted { game_id: String },
    /// A followed game closed after running this long.
    GameStopped { game_id: String, ran_ms: u64 },
    /// A screen capture was read.
    CaptureRead(OcrResult),
    /// The player chose a game from a notification or the tray.
    OpenGame { game_id: String },
    /// An update download moved on.
    UpdateProgress { received: u64, total: Option<u64> },
    /// An update is staged and installs on the next restart.
    UpdateReady { version: String },
}

/// Delivers [`HostEvent`]s to the UI. Must not block.
pub trait HostEvents: Send + Sync {
    fn emit(&self, event: HostEvent);
}

/// One notification of the device plan (shared/src/notification-plan.ts).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notice {
    pub id: u32,
    pub title: String,
    pub body: String,
    /// When it fires, epoch ms.
    pub at: i64,
    /// The deadline it warns about; still worth showing late until then.
    pub until: Option<i64>,
    pub style: NotificationStyle,
    /// The ring of an alarm-style notice.
    pub tone: Option<AlarmTone>,
    /// The game a tap opens.
    pub game_id: Option<String>,
}

/// Whether notifications reach the player.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotificationPermission {
    Granted,
    /// Not asked yet (iOS, Android 13+).
    Prompt,
    /// Off for this app.
    DeniedForApp,
    /// Off for every app, or by policy.
    DeniedBySystem,
    Unknown,
}

/// Toasts now, and the scheduled device plan.
pub trait Notifier: Send + Sync {
    fn permission(&self) -> NotificationPermission;
    /// Asks the player where the platform requires it; otherwise reports the current state.
    fn request_permission(&self) -> HostResult<NotificationPermission>;
    /// Shows one notice now.
    fn show(&self, notice: &Notice) -> HostResult<()>;
    /// Replaces every scheduled notice with `plan`.
    fn schedule(&self, plan: &[Notice]) -> HostResult<()>;
}

/// Small secrets (device keys, relay tokens) readable only by this user on this device.
pub trait SecretStore: Send + Sync {
    fn get(&self, key: &str) -> HostResult<Option<Vec<u8>>>;
    fn set(&self, key: &str, value: &[u8]) -> HostResult<()>;
    fn delete(&self, key: &str) -> HostResult<()>;
}

/// One look at what runs: program names as [`program_name`] writes them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProcessSnapshot {
    pub programs: BTreeSet<String>,
    /// The program whose window is in front.
    pub foreground: Option<String>,
}

/// Running-program names, for noticing when a followed game starts and stops.
/// Nothing else about other programs leaves the implementation.
pub trait ProcessWatcher: Send + Sync {
    fn snapshot(&self) -> HostResult<ProcessSnapshot>;
}

/// `Game.exe` and `game` name the same program (presence.rs `program_name`).
pub fn program_name(value: &str) -> String {
    let value = value.trim();
    let value = match value.len().checked_sub(4).filter(|&cut| cut > 0) {
        Some(cut) if value.get(cut..).is_some_and(|s| s.eq_ignore_ascii_case(".exe")) => &value[..cut],
        _ => value,
    };
    value.to_lowercase()
}

/// A rectangle in screen or image pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

/// Pixels in memory: BGRA8, top row first, `width * 4` bytes per row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frame {
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
}

impl Frame {
    /// A frame whose buffer matches its size, or `None`.
    pub fn new(width: u32, height: u32, bgra: Vec<u8>) -> Option<Self> {
        (bgra.len() as u64 == u64::from(width) * u64::from(height) * 4).then_some(Self { width, height, bgra })
    }
}

/// What to capture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CaptureTarget {
    /// The client area of the window in front.
    ForegroundWindow,
    /// The whole monitor the window in front is on, frozen for a snip.
    ForegroundMonitor,
}

/// A captured frame and, when known, the game that was in front.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Capture {
    pub frame: Frame,
    /// Where the window in front sits inside `frame`.
    pub window: Option<Rect>,
    /// Its program name (no path).
    pub process_name: Option<String>,
}

/// Screen pixels, kept in memory; nothing leaves the device.
pub trait ScreenCapture: Send + Sync {
    fn capture(&self, target: CaptureTarget) -> HostResult<Capture>;
}

/// One recognised word or line and where it sits, in the pixels of the frame read.
#[derive(Clone, Debug, PartialEq)]
pub struct TextBox {
    pub text: String,
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

/// What one OCR pass read, lines top to bottom.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct OcrResult {
    pub lines: Vec<TextBox>,
    pub words: Vec<TextBox>,
}

/// On-device text recognition.
pub trait OcrEngine: Send + Sync {
    /// The longest side the engine reads; larger frames are scaled down first.
    fn max_dimension(&self) -> u32;
    fn recognize(&self, frame: &Frame) -> HostResult<OcrResult>;
}

/// Opening Memoria when the player signs in.
pub trait Autostart: Send + Sync {
    fn is_enabled(&self) -> HostResult<bool>;
    fn set_enabled(&self, enabled: bool) -> HostResult<()>;
}

/// A file type a picker offers, e.g. `("Memoria backup", ["json"])`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileFilter {
    pub name: String,
    pub extensions: Vec<String>,
}

/// A picked file's contents: mobile pickers hand over data, not a path.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PickedFile {
    pub name: String,
    pub bytes: Vec<u8>,
}

/// Native open and save dialogs. `Ok(None)` / `Ok(false)` is a cancel.
pub trait FilePicker: Send + Sync {
    fn open_file(&self, title: &str, filters: &[FileFilter]) -> HostResult<Option<PickedFile>>;
    fn save_file(&self, suggested_name: &str, bytes: &[u8], filters: &[FileFilter]) -> HostResult<bool>;
    /// A folder to watch for screenshots; desktop only.
    fn pick_folder(&self, _title: &str) -> HostResult<Option<PathBuf>> {
        Err(HostError::Unsupported)
    }
}

/// A newer published release.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    pub version: String,
    pub notes: String,
    pub page_url: String,
}

/// Where this install stands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UpdateState {
    UpToDate,
    Available(Release),
    /// Downloaded and verified; installs on the next restart.
    Staged {
        version: String,
    },
    /// Updates come from the platform's store.
    Managed,
}

/// Self-updates where the platform allows them. Downloads are verified against
/// the publisher-signed manifest before anything is staged.
pub trait AppUpdater: Send + Sync {
    fn current_version(&self) -> String;
    fn check(&self) -> HostResult<UpdateState>;
    /// Downloads and verifies `release`, reporting [`HostEvent::UpdateProgress`].
    fn stage(&self, release: &Release, events: &dyn HostEvents) -> HostResult<()>;
    /// Hands over to the staged installer once the app has saved and closed.
    fn install_staged(&self) -> HostResult<()>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn program_names_drop_exe_in_any_case() {
        assert_eq!(program_name(" GenshinImpact.EXE "), "genshinimpact");
        assert_eq!(program_name("StarRail"), "starrail");
        assert_eq!(program_name(".exe"), ".exe");
        assert_eq!(program_name("ゲーム.exe"), "ゲーム");
    }

    #[test]
    fn frames_must_match_their_size() {
        assert!(Frame::new(2, 1, vec![0; 8]).is_some());
        assert!(Frame::new(2, 1, vec![0; 7]).is_none());
    }
}
