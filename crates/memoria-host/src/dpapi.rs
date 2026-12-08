//! Secrets on disk readable only by this account on this device.
//!
//! Windows seals them with DPAPI, exactly as 0.9.x does, so files it wrote
//! still open. Other platforms plug a [`SecretBackend`] in (macOS Keychain,
//! iOS Keychain, Android Keystore); until one is wired, [`Unavailable`] fails
//! loudly. A secret is only ever kept unsealed through the explicit
//! [`Plaintext`] opt-in, never as a silent fallback.

use std::fmt;
use std::sync::Arc;

/// Why a secret could not be sealed or opened.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SecretError {
    /// No secret store is wired in on this platform.
    Unsupported,
    /// The store refused, or the sealed value belongs to another account or device.
    Failed,
}

impl fmt::Display for SecretError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Unsupported => "This device has no secure storage for Memoria's keys yet.",
            Self::Failed => "The saved key could not be protected or opened on this account.",
        })
    }
}

impl std::error::Error for SecretError {}

/// Seals small secrets (device keys, sign-in tokens) to this account.
pub trait SecretBackend: Send + Sync + 'static {
    fn protect(&self, secret: &[u8]) -> Result<Vec<u8>, SecretError>;
    fn unprotect(&self, blob: &[u8]) -> Result<Vec<u8>, SecretError>;
    /// Whether callers may keep a secret unsealed when `protect` fails. Only [`Plaintext`] says yes.
    fn allows_plaintext(&self) -> bool {
        false
    }
}

/// Windows DPAPI under the current user, with no UI.
#[cfg(windows)]
pub struct Dpapi;

#[cfg(windows)]
impl SecretBackend for Dpapi {
    fn protect(&self, secret: &[u8]) -> Result<Vec<u8>, SecretError> {
        windows::run(secret, true).ok_or(SecretError::Failed)
    }

    fn unprotect(&self, blob: &[u8]) -> Result<Vec<u8>, SecretError> {
        windows::run(blob, false).ok_or(SecretError::Failed)
    }
}

#[cfg(windows)]
mod windows {
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{
        CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
    };

    pub fn run(input: &[u8], protect: bool) -> Option<Vec<u8>> {
        let source = CRYPT_INTEGER_BLOB {
            cbData: u32::try_from(input.len()).ok()?,
            pbData: input.as_ptr() as *mut u8,
        };
        let mut output = CRYPT_INTEGER_BLOB {
            cbData: 0,
            pbData: std::ptr::null_mut(),
        };
        // SAFETY: both blobs are valid for the call; the output buffer is
        // allocated by Windows and released with LocalFree below.
        let ok = unsafe {
            if protect {
                CryptProtectData(
                    &source,
                    std::ptr::null(),
                    std::ptr::null(),
                    std::ptr::null(),
                    std::ptr::null(),
                    CRYPTPROTECT_UI_FORBIDDEN,
                    &mut output,
                )
            } else {
                CryptUnprotectData(
                    &source,
                    std::ptr::null_mut(),
                    std::ptr::null(),
                    std::ptr::null(),
                    std::ptr::null(),
                    CRYPTPROTECT_UI_FORBIDDEN,
                    &mut output,
                )
            }
        };
        if ok == 0 || output.pbData.is_null() {
            return None;
        }
        // SAFETY: Windows returned `cbData` bytes at `pbData`, freed once copied.
        let bytes = unsafe { std::slice::from_raw_parts(output.pbData, output.cbData as usize) }.to_vec();
        unsafe { LocalFree(output.pbData as _) };
        Some(bytes)
    }
}

/// No secret store on this platform yet: every call fails with [`SecretError::Unsupported`].
pub struct Unavailable;

impl SecretBackend for Unavailable {
    fn protect(&self, _: &[u8]) -> Result<Vec<u8>, SecretError> {
        Err(SecretError::Unsupported)
    }

    fn unprotect(&self, _: &[u8]) -> Result<Vec<u8>, SecretError> {
        Err(SecretError::Unsupported)
    }
}

/// The explicit opt-in to keep secrets unsealed, for development builds and
/// platforms whose files are already private to the app. Seals nothing.
pub struct Plaintext;

impl SecretBackend for Plaintext {
    fn protect(&self, _: &[u8]) -> Result<Vec<u8>, SecretError> {
        Err(SecretError::Unsupported)
    }

    fn unprotect(&self, _: &[u8]) -> Result<Vec<u8>, SecretError> {
        Err(SecretError::Unsupported)
    }

    fn allows_plaintext(&self) -> bool {
        true
    }
}

/// DPAPI on Windows; [`Unavailable`] elsewhere until a platform store is wired.
pub fn platform_default() -> Arc<dyn SecretBackend> {
    #[cfg(windows)]
    {
        Arc::new(Dpapi)
    }
    #[cfg(not(windows))]
    {
        Arc::new(Unavailable)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn round_trips_and_does_not_store_the_secret_in_the_clear() {
        let secret = b"0123456789abcdef0123456789abcdef";
        let blob = Dpapi.protect(secret).unwrap();
        assert!(!blob.windows(secret.len()).any(|window| window == secret));
        assert_eq!(Dpapi.unprotect(&blob).unwrap(), secret);
        assert_eq!(Dpapi.unprotect(b"not a blob"), Err(SecretError::Failed));
        assert!(!Dpapi.allows_plaintext());
        assert!(!platform_default().allows_plaintext());
    }

    #[test]
    fn without_a_store_nothing_is_sealed_or_kept_in_the_clear() {
        assert_eq!(Unavailable.protect(b"key"), Err(SecretError::Unsupported));
        assert_eq!(Unavailable.unprotect(b"key"), Err(SecretError::Unsupported));
        assert!(!Unavailable.allows_plaintext());
        assert!(Plaintext.allows_plaintext());
        assert!(Plaintext.protect(b"key").is_err());
        assert!(SecretError::Unsupported.to_string().contains("secure storage"));
    }
}
