//! The services a Memoria desktop shell runs beside its window, free of any
//! app shell: the data folder, secrets, single-instance coordination,
//! reminders, signed updates, launch targets, the firewall check and the
//! loopback server. Extracted from `desktop/tauri` (0.9.x) with its files,
//! formats and command lines unchanged.
//!
//! Where 0.9.x reached into Tauri, a narrow seam stands instead, so both
//! `desktop/tauri` and `apps/memoria-desktop` wire in:
//!
//! | Seam                            | 0.9.x                                  |
//! |---------------------------------|----------------------------------------|
//! | [`events::HostEvents`]          | `emit(app, "memoria:*", payload)`      |
//! | [`reminders::Notifier`]         | `deliver_reminder` (WinRT toasts)      |
//! | [`reminders::ReminderPlanner`]  | `Core::notification_plan`              |
//! | [`dpapi::SecretBackend`]        | `dpapi::protect` / `unprotect`         |
//! | [`server::BrowserConnect`]      | `app.state::<App>().connectors`        |
//! | [`server::WindowBridge`]        | the window's `/api/*` routes and `dist`|
//! | `memoria_sync::SyncStore`       | `core::Core` read and merge            |
//!
//! Async services are futures the shell spawns on its own tokio runtime
//! (`tauri::async_runtime::spawn` or `tokio::spawn`).

pub mod dpapi;
pub mod events;
pub mod firewall;
pub mod launch;
pub mod locks;
pub mod reminders;
pub mod server;
pub mod store;
pub mod update;

pub use memoria_sync::{BoxFuture, StatusError, SyncStore};
