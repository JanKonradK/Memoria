//! Locks within the process and across processes.

use std::io;
use std::path::Path;

pub use memoria_sync::Locked;

/// Proof that this is the only running copy with an app id. Hold it for the
/// life of the process; dropping it lets the next copy start.
pub struct InstanceLock {
    #[cfg(windows)]
    _mutex: NamedMutex,
    #[cfg(not(windows))]
    _file: std::fs::File,
}

impl InstanceLock {
    /// The lock, or None when another copy with `identifier` already runs.
    /// Checked before anything binds a port, so a second start only hands off
    /// and exits.
    ///
    /// Windows uses the named mutex `Local\<identifier>.running` that 0.9.x
    /// creates, so either version sees the other. Elsewhere it is an exclusive
    /// lock on `<dir>/<identifier>.lock`, released by the OS if the process dies.
    pub fn acquire(identifier: &str, dir: &Path) -> io::Result<Option<Self>> {
        #[cfg(windows)]
        {
            let _ = dir;
            Ok(NamedMutex::create(&format!(r"Local\{identifier}.running"))?.map(|mutex| Self { _mutex: mutex }))
        }
        #[cfg(not(windows))]
        {
            Ok(lock_file(&dir.join(format!("{identifier}.lock")))?.map(|file| Self { _file: file }))
        }
    }
}

/// An exclusive lock on `file`, or None while another process holds it.
#[cfg_attr(windows, allow(dead_code))]
fn lock_file(file: &Path) -> io::Result<Option<std::fs::File>> {
    if let Some(parent) = file.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let handle = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(file)?;
    match handle.try_lock() {
        Ok(()) => Ok(Some(handle)),
        Err(std::fs::TryLockError::WouldBlock) => Ok(None),
        Err(std::fs::TryLockError::Error(error)) => Err(error),
    }
}

#[cfg(windows)]
struct NamedMutex(windows_sys::Win32::Foundation::HANDLE);

// SAFETY: a mutex handle is a process-wide kernel object reference; closing it
// from any thread is sound, and it is never waited on here.
#[cfg(windows)]
unsafe impl Send for NamedMutex {}
#[cfg(windows)]
unsafe impl Sync for NamedMutex {}

#[cfg(windows)]
impl NamedMutex {
    /// The new mutex, or None when one with this name already exists.
    fn create(name: &str) -> io::Result<Option<Self>> {
        use windows_sys::Win32::Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError};
        use windows_sys::Win32::System::Threading::CreateMutexW;
        let wide: Vec<u16> = name.encode_utf16().chain(Some(0)).collect();
        // SAFETY: `wide` is a NUL-terminated name that outlives the call.
        let handle = unsafe { CreateMutexW(std::ptr::null(), 0, wide.as_ptr()) };
        if handle.is_null() {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: read straight after the call that set it.
        if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
            // SAFETY: the handle came from CreateMutexW above and is not used again.
            unsafe { CloseHandle(handle) };
            return Ok(None);
        }
        Ok(Some(Self(handle)))
    }
}

#[cfg(windows)]
impl Drop for NamedMutex {
    fn drop(&mut self) {
        // SAFETY: the handle is owned by this value and closed exactly once.
        unsafe { windows_sys::Win32::Foundation::CloseHandle(self.0) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_second_copy_waits_until_the_first_lets_go() {
        let dir = crate::store::scratch("instance");
        let id = format!("memoria-test-{}", std::process::id());
        let first = InstanceLock::acquire(&id, &dir).unwrap().expect("first copy runs");
        assert!(InstanceLock::acquire(&id, &dir).unwrap().is_none());
        // Another app id is independent.
        let other = InstanceLock::acquire(&format!("{id}.check"), &dir).unwrap();
        assert!(other.is_some());
        drop(first);
        assert!(InstanceLock::acquire(&id, &dir).unwrap().is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn lock_files_are_exclusive_until_closed() {
        let dir = crate::store::scratch("lock-file");
        let file = dir.join("nested/memoria.lock");
        let held = lock_file(&file).unwrap().expect("free");
        assert!(lock_file(&file).unwrap().is_none());
        drop(held);
        assert!(lock_file(&file).unwrap().is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
