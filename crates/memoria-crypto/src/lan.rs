//! Device keys, per-direction session keys and sealed packets.

use chacha20poly1305::aead::{Aead, Payload};
use chacha20poly1305::{KeyInit, XChaCha20Poly1305, XNonce};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use x25519_dalek::{PublicKey, StaticSecret};

use crate::CryptoError;

/// `N` random bytes as lowercase hex: device secrets (32), challenges (32), nonces (24).
pub fn random_hex<const N: usize>() -> String {
    let mut bytes = [0; N];
    rand::fill(&mut bytes);
    hex::encode(bytes)
}

fn bytes32(hex: &str) -> Result<[u8; 32], CryptoError> {
    hex::decode(hex)
        .ok()
        .and_then(|bytes| bytes.try_into().ok())
        .ok_or(CryptoError::InvalidKey)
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

/// The internet relay's mailbox for a PC, from the fingerprint every paired device holds.
pub fn relay_room(fingerprint: &str) -> String {
    let digest = hex::encode(Sha256::digest(format!("memoria-relay-v1\n{fingerprint}").as_bytes()));
    digest[..32].to_string()
}

/// One key per direction, so a reply can never be replayed as a request.
#[derive(Clone, PartialEq, Eq)]
pub struct LanKeys {
    /// Phone → PC.
    pub request: [u8; 32],
    /// PC → phone.
    pub response: [u8; 32],
}

impl std::fmt::Debug for LanKeys {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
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

impl Packet {
    /// The shapes `openLan` accepts: a 24-byte nonce, a 32-byte challenge and at
    /// least a 16-byte tag, all lowercase hex.
    fn well_formed(&self) -> bool {
        let lower_hex = |text: &str| text.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
        self.nonce.len() == 48
            && self.challenge.len() == 64
            && self.ciphertext.len() >= 32
            && self.ciphertext.len().is_multiple_of(2)
            && [&self.nonce, &self.challenge, &self.ciphertext]
                .into_iter()
                .all(|text| lower_hex(text))
    }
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
    let mut nonce = [0; 24];
    rand::fill(&mut nonce);
    let plaintext = serde_json::to_vec(data).map_err(|_| CryptoError::InvalidData)?;
    let ciphertext = XChaCha20Poly1305::new(key.into())
        .encrypt(
            &XNonce::from(nonce),
            Payload {
                msg: &plaintext,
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
    if !packet.well_formed() {
        return Err(CryptoError::InvalidPacket);
    }
    let nonce: [u8; 24] = hex::decode(&packet.nonce)
        .ok()
        .and_then(|bytes| bytes.try_into().ok())
        .ok_or(CryptoError::InvalidPacket)?;
    let ciphertext = hex::decode(&packet.ciphertext).map_err(|_| CryptoError::InvalidPacket)?;
    let plaintext = XChaCha20Poly1305::new(key.into())
        .decrypt(
            &XNonce::from(nonce),
            Payload {
                msg: &ciphertext,
                aad: aad(path, &packet.challenge, reply_to).as_bytes(),
            },
        )
        .map_err(|_| CryptoError::AuthenticationFailed)?;
    serde_json::from_slice(&plaintext).map_err(|_| CryptoError::InvalidData)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const FIXTURE: &str = include_str!("../../../shared/test/fixtures/lan-v2.json");

    fn fixture() -> Value {
        serde_json::from_str(FIXTURE).unwrap()
    }

    fn pair() -> (String, String, LanKeys, LanKeys) {
        let (pc_secret, phone_secret) = (random_hex::<32>(), random_hex::<32>());
        let (pc, phone) = (public_key(&pc_secret).unwrap(), public_key(&phone_secret).unwrap());
        let on_pc = lan_keys(&pc_secret, &phone, &pc, &phone).unwrap();
        let on_phone = lan_keys(&phone_secret, &pc, &pc, &phone).unwrap();
        (pc, phone, on_pc, on_phone)
    }

    fn flip_first_byte(hex_text: &mut String) {
        let byte = u8::from_str_radix(&hex_text[..2], 16).unwrap() ^ 1;
        hex_text.replace_range(..2, &format!("{byte:02x}"));
    }

    #[test]
    fn relay_room_matches_javascript() {
        assert_eq!(relay_room(&"ab".repeat(32)), "65bfbe3c8b8a1641acbb9afa43263c2c");
    }

    #[test]
    fn keys_and_fingerprints_match_javascript() {
        let fixture = fixture();
        let pc = fixture["pc"].as_str().unwrap();
        assert_eq!(public_key(fixture["pcSecret"].as_str().unwrap()).unwrap(), pc);
        assert_eq!(
            public_key(fixture["phoneSecret"].as_str().unwrap()).unwrap(),
            fixture["phone"]
        );
        // deviceFingerprint(pc) in shared/src/lan-crypto.ts.
        assert_eq!(
            fingerprint(pc).unwrap(),
            "d19bf3f082782c87b783fe7134698aeff6e66d9f86afaf7cf9e9b8bf40bab3ff"
        );
        assert_eq!(fingerprint(pc), fingerprint(pc));
        assert_eq!(fingerprint("abc"), Err(CryptoError::InvalidKey));
        assert_eq!(public_key(&"11".repeat(31)), Err(CryptoError::InvalidKey));
    }

    #[test]
    fn reads_javascript_handshake_fixture() {
        let fixture = fixture();
        let (pc, phone) = (fixture["pc"].as_str().unwrap(), fixture["phone"].as_str().unwrap());
        let keys = lan_keys(fixture["pcSecret"].as_str().unwrap(), phone, pc, phone).unwrap();
        let request: Packet = serde_json::from_value(fixture["request"].clone()).unwrap();
        let response: Packet = serde_json::from_value(fixture["response"].clone()).unwrap();
        assert_eq!(open(&keys.request, "/pair", &request, "").unwrap()["code"], "12345678");
        assert_eq!(
            open(&keys.response, "/pair", &response, &request.nonce).unwrap()["deviceId"],
            "fixture"
        );
        let phone_keys = lan_keys(fixture["phoneSecret"].as_str().unwrap(), pc, pc, phone).unwrap();
        assert_eq!(phone_keys, keys);
    }

    #[test]
    fn round_trips_both_directions_with_distinct_keys() {
        let (pc, phone, on_pc, on_phone) = pair();
        assert_eq!(on_pc, on_phone);
        assert_ne!(on_pc.request, on_pc.response);
        let data = json!({ "state": { "schemaVersion": 14, "name": "Zoë 😀" }, "n": [1, 2.5] });
        let request = seal(&on_phone.request, "/sync", &phone, &random_hex::<32>(), &data, "").unwrap();
        assert!(!request.ciphertext.contains(&hex::encode("Zoë")));
        assert_eq!(open(&on_pc.request, "/sync", &request, "").unwrap(), data);
        let reply = seal(
            &on_pc.response,
            "/sync",
            &pc,
            &request.challenge,
            &json!({ "ok": true }),
            &request.nonce,
        );
        let reply = reply.unwrap();
        assert_eq!(
            open(&on_phone.response, "/sync", &reply, &request.nonce).unwrap(),
            json!({ "ok": true })
        );
    }

    #[test]
    fn refuses_wrong_keys_paths_challenges_and_reflection() {
        let (_, phone, on_pc, on_phone) = pair();
        let request = seal(
            &on_phone.request,
            "/pair",
            &phone,
            &random_hex::<32>(),
            &json!({ "code": "1" }),
            "",
        );
        let request = request.unwrap();
        let failed = Err(CryptoError::AuthenticationFailed);
        assert_eq!(open(&on_pc.request, "/sync", &request, ""), failed);
        assert_eq!(open(&on_pc.response, "/pair", &request, ""), failed);
        assert_eq!(open(&on_pc.request, "/pair", &request, &"00".repeat(24)), failed);
        let (_, _, stranger, _) = pair();
        assert_eq!(open(&stranger.request, "/pair", &request, ""), failed);
        let mut other_challenge = request.clone();
        other_challenge.challenge = random_hex::<32>();
        assert_eq!(open(&on_pc.request, "/pair", &other_challenge, ""), failed);
        assert_eq!(
            lan_keys(&random_hex::<32>(), &"00".repeat(32), &phone, &phone),
            Err(CryptoError::InvalidKey)
        );
    }

    #[test]
    fn detects_tampering_and_malformed_packets() {
        let (_, phone, on_pc, on_phone) = pair();
        let request = seal(&on_phone.request, "/pair", &phone, &random_hex::<32>(), &json!([1]), "").unwrap();
        let mut ciphertext = request.clone();
        flip_first_byte(&mut ciphertext.ciphertext);
        assert_eq!(
            open(&on_pc.request, "/pair", &ciphertext, ""),
            Err(CryptoError::AuthenticationFailed)
        );
        let mut nonce = request.clone();
        flip_first_byte(&mut nonce.nonce);
        assert_eq!(
            open(&on_pc.request, "/pair", &nonce, ""),
            Err(CryptoError::AuthenticationFailed)
        );
        let mut truncated = request.clone();
        truncated.ciphertext.truncate(30);
        assert_eq!(
            open(&on_pc.request, "/pair", &truncated, ""),
            Err(CryptoError::InvalidPacket)
        );
        let mut upper = request.clone();
        upper.nonce = upper.nonce.to_uppercase();
        assert_eq!(
            open(&on_pc.request, "/pair", &upper, ""),
            Err(CryptoError::InvalidPacket)
        );
        let mut short_challenge = request;
        short_challenge.challenge.truncate(62);
        assert_eq!(
            open(&on_pc.request, "/pair", &short_challenge, ""),
            Err(CryptoError::InvalidPacket)
        );
    }
}
