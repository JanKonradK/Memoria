//! Exact-byte Ed25519 envelopes, with separate domains and durable replay
//! stamps. Same rules as shared/src/publisher.ts: release manifests (the
//! updater) and the event feed both verify here.
//!
//! The caller keeps the returned stamp (`trust.json` for releases) and passes
//! it back as `previous`, so an older publication is never accepted again.

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use ed25519_dalek::{Signature, VerifyingKey};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

/// The publisher's Ed25519 public key.
pub const KEY: &str = "7dd4999088b64d4f5a446440f4ba6f2581154b11d9d3dc991ccf45e130e9a9c6";
/// Signed release manifests.
pub const RELEASE: &str = "memoria-release-v1";
/// The signed event feed.
pub const FEED: &str = "memoria-event-feed-v1";
/// A device clock can run this far behind the publisher before a new file looks like it is from the future.
const MAX_CLOCK_LAG_MS: u64 = 7 * 86_400_000;
/// No publication predates this sequence (epoch ms).
const FIRST_SEQUENCE: u64 = 1_793_836_800_000;
const MAX_PAYLOAD: usize = 2_000_000;

/// Verifies `envelope` with the publisher's key. Returns the signed data and
/// its stamp `{ sequence, digest }`.
pub fn verify(envelope: &Value, context: &str, previous: Option<&Value>) -> Result<(Value, Value), String> {
    verify_key(envelope, context, previous, KEY)
}

/// [`verify`] with another key, for tests and private builds.
pub fn verify_key(
    envelope: &Value,
    context: &str,
    previous: Option<&Value>,
    key: &str,
) -> Result<(Value, Value), String> {
    let invalid = || "Publisher signature is missing or invalid. No update was installed.".to_string();
    let payload = envelope["payload"]
        .as_str()
        .filter(|p| p.len() <= MAX_PAYLOAD)
        .ok_or_else(invalid)?;
    let bytes = STANDARD.decode(payload).map_err(|_| invalid())?;
    let key: [u8; 32] = hex::decode(key)
        .map_err(|_| invalid())?
        .try_into()
        .map_err(|_| invalid())?;
    let key = VerifyingKey::from_bytes(&key).map_err(|_| invalid())?;
    let signature = hex::decode(envelope["signature"].as_str().ok_or_else(invalid)?).map_err(|_| invalid())?;
    let signature = Signature::from_slice(&signature).map_err(|_| invalid())?;
    key.verify_strict(&bytes, &signature).map_err(|_| invalid())?;
    let signed: Value = serde_json::from_slice(&bytes).map_err(|_| invalid())?;
    let sequence = signed["sequence"].as_u64().ok_or_else(invalid)?;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|_| invalid())?
        .as_millis() as u64;
    if signed["context"] != context || sequence < FIRST_SEQUENCE || sequence > now + MAX_CLOCK_LAG_MS {
        return Err(invalid());
    }
    let digest = hex::encode(Sha256::digest(&bytes));
    if let Some(previous) = previous {
        let last = previous["sequence"].as_u64().ok_or_else(invalid)?;
        if sequence < last || (sequence == last && previous["digest"] != digest) {
            return Err("This signed update is older than the last accepted publication.".into());
        }
    }
    Ok((
        signed["data"].clone(),
        json!({ "sequence": sequence, "digest": digest }),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::{Signer, SigningKey};

    fn signed(context: &str, data: Value, sequence: u64) -> (Value, String) {
        let key = SigningKey::from_bytes(&[42; 32]);
        let bytes = serde_json::to_vec(&json!({ "context": context, "sequence": sequence, "data": data })).unwrap();
        (
            json!({ "payload": STANDARD.encode(&bytes), "signature": hex::encode(key.sign(&bytes).to_bytes()) }),
            hex::encode(key.verifying_key().to_bytes()),
        )
    }

    #[test]
    fn rejects_tampering_wrong_context_unsigned_and_replay() {
        let (mut file, key) = signed(RELEASE, json!({"version":"4.1.0"}), FIRST_SEQUENCE + 1);
        let (data, stamp) = verify_key(&file, RELEASE, None, &key).unwrap();
        assert_eq!(data["version"], "4.1.0");
        assert_eq!(stamp["sequence"], FIRST_SEQUENCE + 1);
        // The same publication again is fine; a different one with the same sequence is not.
        assert!(verify_key(&file, RELEASE, Some(&stamp), &key).is_ok());
        let (twin, _) = signed(RELEASE, json!({"version":"4.1.1"}), FIRST_SEQUENCE + 1);
        assert!(
            verify_key(&twin, RELEASE, Some(&stamp), &key)
                .unwrap_err()
                .contains("older")
        );
        assert!(verify_key(&file, FEED, None, &key).is_err());
        assert!(verify_key(&json!({}), RELEASE, None, &key).is_err());
        let (older, _) = signed(RELEASE, json!({"version":"4.0.1"}), FIRST_SEQUENCE);
        assert!(
            verify_key(&older, RELEASE, Some(&stamp), &key)
                .unwrap_err()
                .contains("older")
        );
        file["payload"] = json!(STANDARD.encode(b"modified"));
        assert!(verify_key(&file, RELEASE, None, &key).is_err());
    }

    #[test]
    fn refuses_other_keys_old_sequences_and_future_files() {
        let (file, _) = signed(FEED, json!({}), FIRST_SEQUENCE + 5);
        // The real publisher key did not sign the test file.
        assert!(verify(&file, FEED, None).is_err());
        let (_, key) = signed(FEED, json!({}), 0);
        let (before, _) = signed(FEED, json!({}), FIRST_SEQUENCE - 1);
        assert!(verify_key(&before, FEED, None, &key).is_err());
        let (future, _) = signed(FEED, json!({}), 99_999_999_999_999);
        assert!(verify_key(&future, FEED, None, &key).is_err());
        let huge = json!({ "payload": "A".repeat(MAX_PAYLOAD + 4), "signature": "00" });
        assert!(verify_key(&huge, FEED, None, &key).is_err());
        assert!(verify_key(&file, FEED, None, "not a key").is_err());
    }
}
