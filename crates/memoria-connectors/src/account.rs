//! A HoYoLAB sign-in and the links from Memoria's games to the roles it holds.

use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::http::now_ms;

/// The HoYoLAB session cookies. The account tokens are optional: they let Memoria redeem codes, and
/// old sign-ins without them still read notes. `Debug` shows a masked account id and nothing else.
#[derive(Clone, PartialEq, Eq)]
pub struct Cookies {
    pub ltuid: String,
    pub ltoken: String,
    pub ltmid: String,
    pub cookie_token: Option<String>,
    pub account_id: Option<String>,
    pub account_mid: Option<String>,
}

/// A cookie value: 1–512 visible ASCII characters, never `;` or `,`.
pub fn valid_cookie(v: &str) -> bool {
    !v.is_empty() && v.len() <= 512 && v.bytes().all(|b| b.is_ascii_graphic() && b != b';' && b != b',')
}

impl Cookies {
    /// None unless all three are present and look like cookie values.
    pub fn new(ltuid: &str, ltoken: &str, ltmid: &str) -> Option<Self> {
        (valid_cookie(ltuid) && valid_cookie(ltoken) && valid_cookie(ltmid)).then(|| Self {
            ltuid: ltuid.to_string(),
            ltoken: ltoken.to_string(),
            ltmid: ltmid.to_string(),
            cookie_token: None,
            account_id: None,
            account_mid: None,
        })
    }

    /// Adds the account tokens, keeping only the ones that look like cookie values.
    pub fn with_account_tokens(
        mut self,
        cookie_token: Option<&str>,
        account_id: Option<&str>,
        account_mid: Option<&str>,
    ) -> Self {
        let keep = |v: Option<&str>| v.filter(|v| valid_cookie(v)).map(str::to_string);
        self.cookie_token = keep(cookie_token);
        self.account_id = keep(account_id);
        self.account_mid = keep(account_mid);
        self
    }

    fn optional(&self) -> [(&'static str, &Option<String>); 3] {
        [
            ("cookie_token_v2", &self.cookie_token),
            ("account_id_v2", &self.account_id),
            ("account_mid_v2", &self.account_mid),
        ]
    }

    /// The `Cookie` header HoYoLAB reads.
    pub fn header(&self) -> String {
        let mut header = format!(
            "ltuid_v2={}; ltoken_v2={}; ltmid_v2={}",
            self.ltuid, self.ltoken, self.ltmid
        );
        for (name, value) in self.optional() {
            if let Some(value) = value {
                header.push_str(&format!("; {name}={value}"));
            }
        }
        header
    }

    /// The cookies as their HoYoLAB names, for the host to seal.
    pub fn to_json(&self) -> Value {
        let mut value = json!({ "ltuid_v2": self.ltuid, "ltoken_v2": self.ltoken, "ltmid_v2": self.ltmid });
        for (name, field) in self.optional() {
            if let Some(field) = field {
                value[name] = json!(field);
            }
        }
        value
    }

    pub fn from_json(value: &Value) -> Option<Self> {
        Some(
            Self::new(
                value["ltuid_v2"].as_str()?,
                value["ltoken_v2"].as_str()?,
                value["ltmid_v2"].as_str()?,
            )?
            .with_account_tokens(
                value["cookie_token_v2"].as_str(),
                value["account_id_v2"].as_str(),
                value["account_mid_v2"].as_str(),
            ),
        )
    }
}

impl fmt::Debug for Cookies {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Cookies")
            .field("ltuid", &mask_uid(&self.ltuid))
            .finish_non_exhaustive()
    }
}

/// `12****89`: enough to recognise an account, not enough to name it.
pub fn mask_uid(uid: &str) -> String {
    let chars: Vec<char> = uid.chars().collect();
    if chars.len() <= 4 {
        return "*".repeat(chars.len().max(4));
    }
    let head: String = chars[..2].iter().collect();
    let tail: String = chars[chars.len() - 2..].iter().collect();
    format!("{head}****{tail}")
}

/// The games a HoYoLAB sign-in reads, by Memoria preset key.
pub const PRESET_KEYS: [&str; 3] = ["genshin", "hsr", "zzz"];
/// The games a SKPORT sign-in reads, by Memoria preset key.
pub const SKPORT_PRESET_KEYS: [&str; 1] = ["endfield"];

/// One Memoria game linked to one role of the account.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GameLink {
    pub preset_key: String,
    pub uid: String,
    pub region: String,
}

pub fn valid_game_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 160
}

/// A role id: 1–20 digits. Anything else never reaches a URL.
pub fn valid_uid(uid: &str) -> bool {
    !uid.is_empty() && uid.len() <= 20 && uid.bytes().all(|b| b.is_ascii_digit())
}

/// A server name: 1–40 letters, digits, `_` or `-`.
pub fn valid_region(region: &str) -> bool {
    !region.is_empty()
        && region.len() <= 40
        && region
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// Reads `{ gameId: { presetKey, uid, region } }`, keeping only well-formed links to `presets`.
pub fn parse_links(value: &Value, presets: &[&str]) -> BTreeMap<String, GameLink> {
    let mut game_links = BTreeMap::new();
    let Some(links) = value.as_object() else {
        return game_links;
    };
    for (game_id, link) in links.iter().take(200) {
        let (Some(preset), Some(uid), Some(region)) = (
            link["presetKey"].as_str(),
            link["uid"].as_str(),
            link["region"].as_str(),
        ) else {
            continue;
        };
        if valid_game_id(game_id) && presets.contains(&preset) && valid_uid(uid) && valid_region(region) {
            game_links.insert(
                game_id.clone(),
                GameLink {
                    preset_key: preset.into(),
                    uid: uid.into(),
                    region: region.into(),
                },
            );
        }
    }
    game_links
}

/// One of the account's tracked game roles, sanitised.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Role {
    pub preset_key: String,
    pub uid: String,
    pub region: String,
    pub nickname: Option<String>,
    pub level: Option<u64>,
    pub region_name: Option<String>,
}

/// The outcome of reading a linked game's live numbers, as the page reads it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadResult {
    pub ok: bool,
    pub retcode: Option<i64>,
    /// Set when the service asked for a captcha: the host waits until then before asking again.
    pub backoff_until_ms: Option<u64>,
    pub preset_key: Option<String>,
    pub observed_at: u64,
    /// The service's own answer, for the page's mappers.
    pub raw: Value,
    pub error: Option<String>,
}

impl ReadResult {
    pub fn new(
        ok: bool,
        retcode: Option<i64>,
        backoff_until_ms: Option<u64>,
        preset: Option<&str>,
        raw: Value,
        error: Option<String>,
    ) -> Self {
        Self {
            ok,
            retcode,
            backoff_until_ms,
            preset_key: preset.map(str::to_string),
            observed_at: now_ms(),
            raw,
            error,
        }
    }

    /// A read that got no answer worth keeping, or never reached the service: no link, no sign-in.
    pub fn failed(preset: Option<&str>, message: &str) -> Self {
        Self::new(false, None, None, preset, Value::Null, Some(message.into()))
    }

    /// A read asked for again too soon; `wait` is in seconds.
    pub fn too_soon(preset: Option<&str>, wait: u64) -> Self {
        Self::failed(preset, &format!("Read just now. Try again in {wait} s."))
    }
}

/// The links as `{ gameId: { presetKey, uid, region } }`.
pub fn links_json(links: &BTreeMap<String, GameLink>) -> Value {
    Value::Object(
        links
            .iter()
            .map(|(id, link)| {
                (
                    id.clone(),
                    json!({ "presetKey": link.preset_key, "uid": link.uid, "region": link.region }),
                )
            })
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn masks_and_validates() {
        assert_eq!(mask_uid("123456789"), "12****89");
        assert_eq!(mask_uid("12"), "****");
        assert_eq!(mask_uid("12345"), "12****45");
        assert!(Cookies::new("1", "v2_abc", "mid").is_some());
        assert!(Cookies::new("1", "", "mid").is_none());
        assert!(Cookies::new("1", "a;b", "mid").is_none());
        assert!(Cookies::new("1", "a b", "mid").is_none());
        assert!(Cookies::new("1", &"x".repeat(513), "mid").is_none());
        assert!(valid_uid("700000001") && !valid_uid("7a") && !valid_uid(&"1".repeat(21)));
        assert!(valid_region("prod_gf_eu") && !valid_region("eu/1") && !valid_region(""));
    }

    #[test]
    fn cookies_keep_optional_account_tokens() {
        let base = Cookies::new("1", "tok", "mid").unwrap();
        assert_eq!(base.header(), "ltuid_v2=1; ltoken_v2=tok; ltmid_v2=mid");
        assert_eq!(Cookies::from_json(&base.to_json()).unwrap(), base);

        let full = Cookies::new("1", "tok", "mid")
            .unwrap()
            .with_account_tokens(Some("ctok"), Some("1"), Some("amid"));
        assert_eq!(
            full.header(),
            "ltuid_v2=1; ltoken_v2=tok; ltmid_v2=mid; cookie_token_v2=ctok; account_id_v2=1; account_mid_v2=amid"
        );
        assert_eq!(Cookies::from_json(&full.to_json()).unwrap(), full);

        let filtered =
            Cookies::new("1", "tok", "mid")
                .unwrap()
                .with_account_tokens(Some("bad;val"), Some(""), Some("ok_mid"));
        assert_eq!(
            filtered.header(),
            "ltuid_v2=1; ltoken_v2=tok; ltmid_v2=mid; account_mid_v2=ok_mid"
        );
    }

    #[test]
    fn debug_never_shows_a_token() {
        let cookies = Cookies::new("123456789", "v2_SECRETTOKEN", "MIDSECRET").unwrap();
        let shown = format!("{cookies:?}");
        assert!(!shown.contains("SECRET") && !shown.contains("123456789"), "{shown}");
        assert!(shown.contains("12****89"));
    }

    #[test]
    fn links_keep_only_well_formed_tracked_roles() {
        let value = json!({
            "g1": { "presetKey": "hsr", "uid": "700000001", "region": "prod_official_eur" },
            "g2": { "presetKey": "wuwa", "uid": "1", "region": "x" },
            "g3": { "presetKey": "zzz", "uid": "bad", "region": "prod_gf_eu" },
            "g4": { "presetKey": "genshin", "uid": "1", "region": "os/euro" },
            "": { "presetKey": "genshin", "uid": "1", "region": "os_euro" },
            "g5": "nonsense",
        });
        let links = parse_links(&value, &PRESET_KEYS);
        assert_eq!(links.len(), 1);
        assert_eq!(
            links["g1"],
            GameLink {
                preset_key: "hsr".into(),
                uid: "700000001".into(),
                region: "prod_official_eur".into()
            }
        );
        assert_eq!(parse_links(&links_json(&links), &PRESET_KEYS), links);
        assert!(parse_links(&value, &SKPORT_PRESET_KEYS).is_empty());
        assert!(parse_links(&Value::Null, &PRESET_KEYS).is_empty());
    }

    #[test]
    fn read_results_keep_the_page_shape() {
        let json = serde_json::to_value(ReadResult::too_soon(Some("hsr"), 7)).unwrap();
        assert_eq!(json["error"], "Read just now. Try again in 7 s.");
        assert_eq!(json["presetKey"], "hsr");
        assert!(json["backoffUntilMs"].is_null() && json["retcode"].is_null() && json["raw"].is_null());
        assert!(json["observedAt"].as_u64().unwrap() > 1_600_000_000_000);
    }
}
