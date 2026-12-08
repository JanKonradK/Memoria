//! LAN pairing and sync encryption, shared by every Memoria shell.
//!
//! The wire format is `memoria-lan-v2`, identical to shared/src/lan-crypto.ts
//! and desktop/tauri/src/lan_crypto.rs: X25519 between long-lived device
//! keys, HKDF-SHA256 into one key per direction, XChaCha20-Poly1305 with the
//! path, challenge and request nonce bound as associated data.

mod lan;
mod pairing;

pub use lan::{LanKeys, Packet, fingerprint, lan_keys, open, public_key, random_hex, relay_room, seal};
pub use pairing::{
    DEFAULT_LAN_PORT, PairingCode, encode_pairing_code, fingerprint_matches, new_pairing_code, normalize_lan_host,
    pairing_code_matches, parse_pairing_code, secret_equals,
};

use std::fmt;

/// Every failure carries the sentence the apps already show for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CryptoError {
    /// A device key that is not 32 bytes of hex, or a low-order peer key.
    InvalidKey,
    /// A packet whose fields are not the expected hex.
    InvalidPacket,
    /// Wrong key, wrong path or challenge, or a tampered packet.
    AuthenticationFailed,
    /// Authenticated plaintext that is not UTF-8 JSON.
    InvalidData,
    /// Text that is not a Memoria connection code.
    InvalidPairingCode,
    /// An address that is not a private LAN or tailnet IPv4 address.
    InvalidAddress,
}

impl fmt::Display for CryptoError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::InvalidKey => "Invalid device key.",
            Self::InvalidPacket => "Invalid encrypted sync packet.",
            Self::AuthenticationFailed => "Sync authentication failed. No data was changed.",
            Self::InvalidData => "Invalid encrypted sync data.",
            Self::InvalidPairingCode => "This is not a Memoria connection code. Scan the code in Memoria on your PC.",
            Self::InvalidAddress => "Use the PC address shown in Memoria on your computer.",
        })
    }
}

impl std::error::Error for CryptoError {}
