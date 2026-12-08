//! Pairing: the one-time code, the QR connection code (shared/src/pairing.ts)
//! and the pinned PC key.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{CryptoError, fingerprint};

/// Where the PC listens unless the address says otherwise.
pub const DEFAULT_LAN_PORT: u16 = 17820;

/// A fresh single-use pairing code: eight digits, zero-padded.
pub fn new_pairing_code() -> String {
    format!("{:08}", rand::random_range(0..100_000_000u32))
}

/// Compares secrets without stopping at the first difference.
pub fn secret_equals(actual: &str, expected: &str) -> bool {
    actual.len() == expected.len()
        && actual
            .bytes()
            .zip(expected.bytes())
            .fold(0u8, |acc, (a, b)| acc | (a ^ b))
            == 0
}

/// Whether a typed code is the issued one. Spaces the player typed are ignored.
pub fn pairing_code_matches(typed: &str, issued: &str) -> bool {
    let candidate: String = typed.chars().filter(|c| !c.is_whitespace()).collect();
    candidate.len() == 8 && candidate.bytes().all(|b| b.is_ascii_digit()) && secret_equals(&candidate, issued)
}

/// Whether a PC's public key is the one a connection code pinned.
pub fn fingerprint_matches(public_key: &str, pinned: &str) -> bool {
    fingerprint(public_key).is_ok_and(|actual| secret_equals(&actual, pinned))
}

/// What a QR code carries: connection details, never a saved credential.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PairingCode {
    /// Always `memoria-pair`.
    pub kind: String,
    /// Always 2.
    pub version: u8,
    /// `http://a.b.c.d:port`, private LAN or tailnet addresses only.
    pub addresses: Vec<String>,
    pub code: String,
    pub fingerprint: String,
}

/// Home-network ranges, plus 100.64.0.0/10 for a private network app such as Tailscale.
fn syncable_address(first: u16, second: u16) -> bool {
    first == 10
        || (first == 192 && second == 168)
        || (first == 172 && (16..=31).contains(&second))
        || (first == 100 && (64..=127).contains(&second))
}

/// `normalizeLanHost`: `[http://]a.b.c.d[:port][/]` → `http://a.b.c.d:port`.
pub fn normalize_lan_host(value: &str) -> Result<String, CryptoError> {
    let value = js_trim(value);
    let rest = value.strip_prefix("http://").unwrap_or(value);
    let rest = rest.strip_suffix('/').unwrap_or(rest);
    let (address, port) = match rest.split_once(':') {
        Some((address, port)) => (address, Some(port)),
        None => (rest, None),
    };
    let parts: Vec<&str> = address.split('.').collect();
    let digits =
        |text: &str, max_len: usize| (1..=max_len).contains(&text.len()) && text.bytes().all(|b| b.is_ascii_digit());
    if parts.len() != 4 || !parts.iter().all(|part| digits(part, 3)) || port.is_some_and(|port| !digits(port, 5)) {
        return Err(CryptoError::InvalidAddress);
    }
    let octets: Vec<u16> = parts.iter().map(|part| part.parse().unwrap_or(u16::MAX)).collect();
    let port: u32 = port.map_or(u32::from(DEFAULT_LAN_PORT), |port| port.parse().unwrap_or(0));
    let leading_zero = parts.iter().any(|part| part.len() > 1 && part.starts_with('0'));
    if !octets.iter().all(|&octet| octet <= 255)
        || !syncable_address(octets[0], octets[1])
        || !(1..=65_535).contains(&port)
        || leading_zero
    {
        return Err(CryptoError::InvalidAddress);
    }
    Ok(format!(
        "http://{}.{}.{}.{}:{port}",
        octets[0], octets[1], octets[2], octets[3]
    ))
}

/// `String.prototype.trim`, which also removes U+FEFF and keeps U+0085.
fn js_trim(value: &str) -> &str {
    value.trim_matches(|c: char| (c.is_whitespace() && c != '\u{85}') || c == '\u{FEFF}')
}

fn is_lower_hex_64(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// `parsePairingCode`: the scanned text, checked and with its addresses normalized and deduplicated.
pub fn parse_pairing_code(text: &str) -> Result<PairingCode, CryptoError> {
    let invalid = CryptoError::InvalidPairingCode;
    if text.encode_utf16().count() > 2048 {
        return Err(invalid);
    }
    let value: Value = serde_json::from_str(text).map_err(|_| invalid)?;
    let field = |key: &str| value.get(key);
    let code = field("code")
        .and_then(Value::as_str)
        .filter(|code| code.len() == 8 && code.bytes().all(|b| b.is_ascii_digit()));
    let fingerprint = field("fingerprint")
        .and_then(Value::as_str)
        .filter(|f| is_lower_hex_64(f));
    let hosts = field("addresses")
        .and_then(Value::as_array)
        .filter(|hosts| (1..=8).contains(&hosts.len()));
    let (Some(code), Some(fingerprint), Some(hosts)) = (code, fingerprint, hosts) else {
        return Err(invalid);
    };
    if field("kind").and_then(Value::as_str) != Some("memoria-pair")
        || field("version").and_then(Value::as_f64) != Some(2.0)
    {
        return Err(invalid);
    }
    let mut addresses: Vec<String> = Vec::new();
    for host in hosts {
        let address = normalize_lan_host(host.as_str().ok_or(invalid)?).map_err(|_| invalid)?;
        if !addresses.contains(&address) {
            addresses.push(address);
        }
    }
    Ok(PairingCode {
        kind: "memoria-pair".into(),
        version: 2,
        addresses,
        code: code.into(),
        fingerprint: fingerprint.into(),
    })
}

/// `encodePairingCode`: the QR text, byte-identical to the TypeScript encoder.
pub fn encode_pairing_code(addresses: &[String], code: &str, fingerprint: &str) -> Result<String, CryptoError> {
    let draft = serde_json::json!({
        "kind": "memoria-pair",
        "version": 2,
        "addresses": addresses.iter().take(8).collect::<Vec<_>>(),
        "code": code,
        "fingerprint": fingerprint,
    });
    let checked = parse_pairing_code(&draft.to_string())?;
    serde_json::to_string(&checked).map_err(|_| CryptoError::InvalidPairingCode)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{public_key, random_hex};

    fn base() -> Value {
        serde_json::json!({
            "kind": "memoria-pair",
            "version": 2,
            "addresses": ["http://192.168.1.20:17820"],
            "code": "12345678",
            "fingerprint": "a".repeat(64),
        })
    }

    #[test]
    fn round_trips_private_addresses_without_credentials() {
        let addresses = ["192.168.1.20", "http://10.0.0.2:17820", "192.168.1.20"].map(String::from);
        let text = encode_pairing_code(&addresses, "01234567", &"a".repeat(64)).unwrap();
        // The exact bytes JSON.stringify writes in shared/src/pairing.ts.
        assert_eq!(
            text,
            format!(
                r#"{{"kind":"memoria-pair","version":2,"addresses":["http://192.168.1.20:17820","http://10.0.0.2:17820"],"code":"01234567","fingerprint":"{}"}}"#,
                "a".repeat(64)
            )
        );
        let parsed = parse_pairing_code(&text).unwrap();
        assert_eq!(parsed.addresses, ["http://192.168.1.20:17820", "http://10.0.0.2:17820"]);
        assert_eq!((parsed.code.as_str(), parsed.version), ("01234567", 2));
        assert!(!text.contains("token"));
    }

    #[test]
    fn rejects_unrelated_codes_newer_formats_and_public_destinations() {
        let with = |key: &str, value: Value| {
            let mut code = base();
            code[key] = value;
            code.to_string()
        };
        let mut texts = vec![
            "https://example.com".to_string(),
            "null".into(),
            "x".repeat(2049),
            with("version", 1.into()),
            with("code", "1234567é".into()),
            with("addresses", serde_json::json!([])),
            with("addresses", serde_json::json!(vec!["192.168.1.2"; 9])),
            with("fingerprint", "A".repeat(64).into()),
            with("kind", "other".into()),
        ];
        for address in [
            "https://example.com",
            "http://127.0.0.1",
            "http://user:password@192.168.1.2",
            "http://192.168.1.2/pair",
            "http://192.168.1.2?code=1",
            "http://192.168.1.256",
            "http://192.168.01.2",
            "http://192.168.1.2:0",
            "http://192.168.1.2:65536",
            "8.8.8.8",
        ] {
            texts.push(with("addresses", serde_json::json!([address])));
        }
        for text in texts {
            assert_eq!(
                parse_pairing_code(&text),
                Err(CryptoError::InvalidPairingCode),
                "{text}"
            );
        }
        assert!(parse_pairing_code(&base().to_string()).is_ok());
    }

    #[test]
    fn normalizes_every_private_range() {
        for (input, expected) in [
            (" 10.0.0.2 ", "http://10.0.0.2:17820"),
            ("http://172.16.0.1:8080/", "http://172.16.0.1:8080"),
            ("100.100.1.1", "http://100.100.1.1:17820"),
            ("192.168.0.1:00080", "http://192.168.0.1:80"),
        ] {
            assert_eq!(normalize_lan_host(input).unwrap(), expected);
        }
        for input in ["172.32.0.1", "100.128.0.1", "192.169.0.1", "10.0.0", "10.0.0.0.1"] {
            assert_eq!(normalize_lan_host(input), Err(CryptoError::InvalidAddress), "{input}");
        }
    }

    #[test]
    fn checks_pairing_codes_and_pinned_keys() {
        for _ in 0..50 {
            let code = new_pairing_code();
            assert!(code.len() == 8 && code.bytes().all(|b| b.is_ascii_digit()));
        }
        assert!(pairing_code_matches(" 1234 5678 ", "12345678"));
        assert!(!pairing_code_matches("12345679", "12345678"));
        assert!(!pairing_code_matches("１２３４５６７８", "12345678"));
        assert!(!pairing_code_matches("", ""));
        let pc = public_key(&random_hex::<32>()).unwrap();
        let pinned = fingerprint(&pc).unwrap();
        assert!(fingerprint_matches(&pc, &pinned));
        assert!(!fingerprint_matches(&public_key(&random_hex::<32>()).unwrap(), &pinned));
        assert!(!fingerprint_matches("not hex", &pinned));
    }
}
