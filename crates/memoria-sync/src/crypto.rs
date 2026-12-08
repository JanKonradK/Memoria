//! The `memoria-lan-v2` wire format, identical to shared/src/lan-crypto.ts:
//! X25519 between long-lived device keys, HKDF-SHA256 into one key per
//! direction, XChaCha20-Poly1305 with the path, challenge and request nonce
//! bound as associated data.
//!
//! The names and errors match `memoria-crypto`, so this module is replaced by
//! that crate at workspace integration without touching its callers.

use std::fmt;

use chacha20poly1305::aead::{Aead, Payload};
use chacha20poly1305::{KeyInit, XChaCha20Poly1305, XNonce};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use x25519_dalek::{PublicKey, StaticSecret};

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
}

impl fmt::Display for CryptoError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::InvalidKey => "Invalid device key.",
            Self::InvalidPacket => "Invalid encrypted sync packet.",
            Self::AuthenticationFailed => "Sync authentication failed. No data was changed.",
            Self::InvalidData => "Invalid encrypted sync data.",
        })
    }
}

impl std::error::Error for CryptoError {}

/// `N` random bytes as lowercase hex: device secrets (32), challenges (32), nonces (24).
pub fn random_hex<const N: usize>() -> String {
    let mut bytes = [0; N];
    rand::fill(&mut bytes);
    hex::encode(bytes)
}

fn bytes32(hex: &str) -> Result<[u8; 32], CryptoError> {
    hex::decode(hex)
        .map_err(|_| CryptoError::InvalidKey)?
        .try_into()
        .map_err(|_| CryptoError::InvalidKey)
}

/// The X25519 public key of a hex device secret.
pub fn public_key(secret: &str) -> Result<String, CryptoError> {
    Ok(hex::encode(
        PublicKey::from(&StaticSecret::from(bytes32(secret)?)).as_bytes(),
    ))
}

/// SHA-256 of a public key: what a QR code pins and Settings shows.
pub fn fingerprint(public_key: &str) -> Result<String, CryptoError> {
    Ok(hex::encode(Sha256::digest(bytes32(public_key)?)))
}

/// The internet relay's mailbox for a PC; shared/src/lan-crypto.ts derives the same.
pub fn relay_room(fingerprint: &str) -> String {
    hex::encode(Sha256::digest(format!("memoria-relay-v1\n{fingerprint}").as_bytes()))[..32].to_string()
}

/// One key per direction, so a reply can never be replayed as a request.
#[derive(Clone, PartialEq, Eq)]
pub struct LanKeys {
    /// Phone → PC.
    pub request: [u8; 32],
    /// PC → phone.
    pub response: [u8; 32],
}

impl fmt::Debug for LanKeys {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("LanKeys(..)")
    }
}

/// Both sides derive the same keys: each passes its own secret and the other's
/// public key, plus both identities in a fixed order (PC, then phone).
pub fn lan_keys(secret: &str, peer: &str, pc: &str, phone: &str) -> Result<LanKeys, CryptoError> {
    let shared = StaticSecret::from(bytes32(secret)?).diffie_hellman(&PublicKey::from(bytes32(peer)?));
    if !shared.was_contributory() {
        return Err(CryptoError::InvalidKey);
    }
    let salt = Sha256::digest(format!("memoria-lan-v2\n{pc}\n{phone}").as_bytes());
    let hkdf = hkdf::Hkdf::<Sha256>::new(Some(&salt), shared.as_bytes());
    let mut keys = LanKeys {
        request: [0; 32],
        response: [0; 32],
    };
    hkdf.expand(b"request", &mut keys.request)
        .map_err(|_| CryptoError::InvalidKey)?;
    hkdf.expand(b"response", &mut keys.response)
        .map_err(|_| CryptoError::InvalidKey)?;
    Ok(keys)
}

/// A sealed message as it travels: every field lowercase hex.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Packet {
    pub public_key: String,
    pub challenge: String,
    pub nonce: String,
    pub ciphertext: String,
}

fn aad(path: &str, challenge: &str, reply_to: &str) -> String {
    format!("memoria-lan-v2\n{path}\n{challenge}\n{reply_to}")
}

/// Encrypts `data` for `path`. A reply passes the request's nonce as `reply_to`.
pub fn seal(
    key: &[u8; 32],
    path: &str,
    public_key: &str,
    challenge: &str,
    data: &Value,
    reply_to: &str,
) -> Result<Packet, CryptoError> {
    let mut nonce = [0u8; 24];
    rand::fill(&mut nonce);
    let data = serde_json::to_vec(data).map_err(|_| CryptoError::InvalidData)?;
    let ciphertext = XChaCha20Poly1305::new(key.into())
        .encrypt(
            &XNonce::from(nonce),
            Payload {
                msg: &data,
                aad: aad(path, challenge, reply_to).as_bytes(),
            },
        )
        .map_err(|_| CryptoError::InvalidData)?;
    Ok(Packet {
        public_key: public_key.into(),
        challenge: challenge.into(),
        nonce: hex::encode(nonce),
        ciphertext: hex::encode(ciphertext),
    })
}

/// Decrypts and authenticates a packet for `path`; any change to it, or the
/// wrong key, path, challenge or `reply_to`, fails.
pub fn open(key: &[u8; 32], path: &str, packet: &Packet, reply_to: &str) -> Result<Value, CryptoError> {
    let nonce: [u8; 24] = hex::decode(&packet.nonce)
        .map_err(|_| CryptoError::InvalidPacket)?
        .try_into()
        .map_err(|_| CryptoError::InvalidPacket)?;
    let ciphertext = hex::decode(&packet.ciphertext).map_err(|_| CryptoError::InvalidPacket)?;
    let data = XChaCha20Poly1305::new(key.into())
        .decrypt(
            &XNonce::from(nonce),
            Payload {
                msg: &ciphertext,
                aad: aad(path, &packet.challenge, reply_to).as_bytes(),
            },
        )
        .map_err(|_| CryptoError::AuthenticationFailed)?;
    serde_json::from_slice(&data).map_err(|_| CryptoError::InvalidData)
}

/// Equal-time comparison for secrets: pairing codes and bearer tokens.
pub fn secret_equals(actual: &str, expected: &str) -> bool {
    actual.len() == expected.len()
        && actual
            .bytes()
            .zip(expected.bytes())
            .fold(0u8, |acc, (a, b)| acc | (a ^ b))
            == 0
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn relay_room_matches_javascript() {
        assert_eq!(relay_room(&"ab".repeat(32)), "65bfbe3c8b8a1641acbb9afa43263c2c");
    }

    #[test]
    fn reads_javascript_handshake_fixture() {
        let fixture: Value = serde_json::from_str(include_str!("../../../shared/test/fixtures/lan-v2.json")).unwrap();
        let pc = fixture["pc"].as_str().unwrap();
        let phone = fixture["phone"].as_str().unwrap();
        let keys = lan_keys(fixture["pcSecret"].as_str().unwrap(), phone, pc, phone).unwrap();
        let request: Packet = serde_json::from_value(fixture["request"].clone()).unwrap();
        let response: Packet = serde_json::from_value(fixture["response"].clone()).unwrap();
        assert_eq!(open(&keys.request, "/pair", &request, "").unwrap()["code"], "12345678");
        assert_eq!(
            open(&keys.response, "/pair", &response, &request.nonce).unwrap()["deviceId"],
            "fixture"
        );
    }

    #[test]
    fn handshake_authenticates_both_directions_and_binds_replies() {
        let (pc_secret, phone_secret) = (random_hex::<32>(), random_hex::<32>());
        let (pc, phone) = (public_key(&pc_secret).unwrap(), public_key(&phone_secret).unwrap());
        let a = lan_keys(&pc_secret, &phone, &pc, &phone).unwrap();
        let b = lan_keys(&phone_secret, &pc, &pc, &phone).unwrap();
        assert_eq!(a, b);
        assert_ne!(a.request, a.response);
        assert_eq!(
            lan_keys(&phone_secret, &"00".repeat(32), &pc, &phone).unwrap_err(),
            CryptoError::InvalidKey
        );
        let mut request = seal(
            &b.request,
            "/pair",
            &phone,
            &random_hex::<32>(),
            &json!({"code":"12345678"}),
            "",
        )
        .unwrap();
        assert_eq!(open(&a.request, "/pair", &request, "").unwrap()["code"], "12345678");
        assert!(open(&a.request, "/sync", &request, "").is_err());
        assert!(open(&a.response, "/pair", &request, "").is_err());
        let reply = seal(
            &a.response,
            "/pair",
            &pc,
            &request.challenge,
            &json!({"deviceId":"paired"}),
            &request.nonce,
        )
        .unwrap();
        assert_eq!(
            open(&b.response, "/pair", &reply, &request.nonce).unwrap()["deviceId"],
            "paired"
        );
        assert!(open(&b.response, "/pair", &reply, "wrong request").is_err());
        let byte = u8::from_str_radix(&request.ciphertext[..2], 16).unwrap() ^ 1;
        request.ciphertext.replace_range(..2, &format!("{byte:02x}"));
        assert_eq!(
            open(&a.request, "/pair", &request, "").unwrap_err(),
            CryptoError::AuthenticationFailed
        );
        request.nonce = "zz".into();
        assert_eq!(
            open(&a.request, "/pair", &request, "").unwrap_err(),
            CryptoError::InvalidPacket
        );
    }

    #[test]
    fn keys_fingerprints_and_secrets_have_their_shapes() {
        let secret = random_hex::<32>();
        assert_eq!(secret.len(), 64);
        assert_eq!(random_hex::<24>().len(), 48);
        let public = public_key(&secret).unwrap();
        assert_eq!(fingerprint(&public).unwrap().len(), 64);
        assert_eq!(public_key("nothex").unwrap_err().to_string(), "Invalid device key.");
        assert!(fingerprint(&"ab".repeat(31)).is_err());
        assert!(secret_equals("12345678", "12345678"));
        assert!(!secret_equals("12345678", "12345679"));
        assert!(!secret_equals("1234567", "12345678"));
    }
}
