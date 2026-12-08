//! Device sync between Memoria's PC and its phones, free of any app shell.
//!
//! Extracted from `desktop/tauri` (0.9.x) with the wire format unchanged:
//! routes, headers, JSON fields, status codes, timeouts and the pairing flow.
//! Both the Tauri app and the Dioxus app wire into it through two seams:
//!
//! | Seam                 | 0.9.x (desktop/tauri)               | Implemented by                    |
//! |----------------------|-------------------------------------|-----------------------------------|
//! | [`SyncStore`]        | `core::Core` (QuickJS merge)        | the data service (memoria-core)   |
//! | [`lan::DeviceVault`] | `devices.json` + `dpapi`            | `memoria_host::store::DevicesFile`|
//!
//! [`crypto`] mirrors `memoria-crypto`'s API, so the two swap at workspace integration.

pub mod crypto;
pub mod http;
pub mod lan;
pub mod publisher;
pub mod relay;

use std::future::Future;
use std::pin::Pin;
use std::sync::{Mutex, MutexGuard, PoisonError};

pub use http::StatusError;
pub use lan::{DeviceVault, LAN_PORT, Lan, MAX_STATE_BYTES};

/// A boxed future, so the seams stay object-safe.
pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// The saved document, as the PC's data service keeps it. Every read and merge
/// queues through that service, which also serializes writes to the state file.
pub trait SyncStore: Send + Sync + 'static {
    /// The saved document, normalized, as JSON.
    fn read(&self) -> BoxFuture<'_, Result<String, StatusError>>;
    /// Merges `body` (`{ "state": ... }`) into the saved document and returns
    /// the result. `authorized` is asked again right before the write, so a
    /// device revoked mid-merge changes nothing.
    fn merge(
        &self,
        body: String,
        authorized: Box<dyn Fn() -> bool + Send>,
    ) -> BoxFuture<'_, Result<String, StatusError>>;
}

/// Poison-tolerant locking.
///
/// A panic on one thread while it held a lock "poisons" a std Mutex, and a
/// plain `.lock().unwrap()` then panics every later caller too, so one bug
/// would take the whole app down with it. Every value guarded here stays
/// consistent between statements, so the data is still safe to use.
pub trait Locked<T> {
    /// The guard, recovered from a poisoned lock instead of panicking.
    fn locked(&self) -> MutexGuard<'_, T>;
}

impl<T> Locked<T> for Mutex<T> {
    fn locked(&self) -> MutexGuard<'_, T> {
        self.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_poisoned_lock_still_hands_out_its_value() {
        let shared = std::sync::Arc::new(Mutex::new(1));
        let poisoner = shared.clone();
        let _ = std::thread::spawn(move || {
            let _guard = poisoner.lock().unwrap();
            panic!("poison");
        })
        .join();
        assert!(shared.is_poisoned());
        *shared.locked() += 1;
        assert_eq!(*shared.locked(), 2);
    }
}
