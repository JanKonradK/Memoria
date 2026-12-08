//! SKPORT, Gryphline's player hub, read for Arknights: Endfield with the player's own sign-in.
//!
//! The host's sign-in window leaves an `ACCOUNT_TOKEN` (or `SK_OAUTH_CRED_KEY`) cookie; [`connect`]
//! trades it for a `cred` and a signing token. Requests carry `cred` in a header marked sensitive and
//! a `sign` built from the signing token. When SKPORT says the tokens ended, a signed call renews them
//! once in place, and the host seals the [`Secrets`] again when they changed. Errors are fixed
//! sentences, and a response body is never echoed back.

use std::fmt;
use std::time::Duration;

use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use url::Url;

use crate::account::{GameLink, ReadResult, Role, valid_region, valid_uid};
use crate::ds::md5_hex;
use crate::http::{Request, Response, Transport, now_ms};

/// Where the sign-in window starts.
pub const START_URL: &str = "https://www.skport.com/";
/// How long the sign-in window waits for a sign-in before it stops checking.
pub const GIVE_UP: Duration = Duration::from_secs(30 * 60);
/// Cookie origins the sign-in leaves its tokens on.
pub const COOKIE_URLS: [&str; 3] = [
    "https://www.skport.com",
    "https://game.skport.com",
    "https://as.gryphline.com",
];
/// The cookie holding the Gryphline account token.
pub const ACCOUNT_TOKEN_COOKIE: &str = "ACCOUNT_TOKEN";
/// The cookie holding a `cred`, when no account token is left.
pub const CRED_COOKIE: &str = "SK_OAUTH_CRED_KEY";

const ZONAI: &str = "https://zonai.skport.com";
const GRANT_URL: &str = "https://as.gryphline.com/user/oauth2/v2/grant";
const CRED_PATH: &str = "/web/v1/user/auth/generate_cred_by_code";
const REFRESH_PATH: &str = "/web/v1/auth/refresh";
const BINDING_PATH: &str = "/api/v1/game/player/binding";
const CARD_PATH: &str = "/api/v1/game/endfield/card/detail";
/// SKPORT's web client, as named to Gryphline's account service.
const APP_CODE: &str = "6eb76d4e13aa36e6";
const PLATFORM: &str = "3";
const VERSION_NAME: &str = "1.0.0";
const USER_AGENT: &str =
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";
const TIMEOUT: Duration = Duration::from_secs(15);

/// The least time between two reads of one game's card, when the player asks.
pub const MANUAL_GAP: Duration = Duration::from_secs(10);
/// The least time between two automatic reads of one game's card.
pub const AUTO_GAP: Duration = Duration::from_secs(15 * 60);

const ALLOWED_HOSTS: [&str; 11] = [
    "skport.com",
    "gryphline.com",
    "hypergryph.com",
    "geetest.com",
    "google.com",
    "gstatic.com",
    "recaptcha.net",
    "apple.com",
    "facebook.com",
    "twitter.com",
    "x.com",
];

const SIGNED_OUT: &str = "SKPORT did not accept the sign-in. Sign in again.";
const UNREACHABLE: &str = "SKPORT could not be reached. Check your connection and try again.";
/// The page's message when a game has no SKPORT link.
pub const NOT_LINKED: &str = "Link this game to an Arknights: Endfield account first.";
/// The page's message when there is no SKPORT sign-in.
pub const SIGN_IN_FIRST: &str = "Sign in to SKPORT first.";

/// The SKPORT tokens. `Debug` never shows them.
#[derive(Clone, PartialEq, Eq)]
pub struct Secrets {
    /// The Gryphline account token, kept to mint a new `cred` when the old one ends.
    pub account_token: Option<String>,
    pub cred: String,
    /// The key `sign` headers are made with.
    pub sign_token: String,
}

fn header_safe(value: &str) -> bool {
    !value.is_empty() && value.len() <= 4096 && value.bytes().all(|b| b.is_ascii_graphic() && b != b';' && b != b',')
}

impl Secrets {
    pub fn new(account_token: Option<&str>, cred: &str, sign_token: &str) -> Option<Self> {
        let account_token = account_token.filter(|t| !t.is_empty());
        (header_safe(cred) && header_safe(sign_token) && account_token.is_none_or(header_safe)).then(|| Self {
            account_token: account_token.map(str::to_string),
            cred: cred.to_string(),
            sign_token: sign_token.to_string(),
        })
    }

    /// The tokens, for the host to seal.
    pub fn to_json(&self) -> Value {
        json!({ "accountToken": self.account_token, "cred": self.cred, "signToken": self.sign_token })
    }

    pub fn from_json(value: &Value) -> Option<Self> {
        Self::new(
            value["accountToken"].as_str(),
            value["cred"].as_str()?,
            value["signToken"].as_str()?,
        )
    }
}

impl fmt::Debug for Secrets {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Secrets")
            .field("account_token", &self.account_token.as_ref().map(|_| "…"))
            .finish_non_exhaustive()
    }
}

// ---------------------------------------------------------------------------
// Signing.
// ---------------------------------------------------------------------------

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// HMAC-SHA256 (RFC 2104) as 64 lowercase hex characters.
pub fn hmac_sha256_hex(key: &[u8], msg: &[u8]) -> String {
    const BLOCK: usize = 64;
    let mut block_key = [0u8; BLOCK];
    if key.len() > BLOCK {
        block_key[..32].copy_from_slice(&Sha256::digest(key));
    } else {
        block_key[..key.len()].copy_from_slice(key);
    }
    let pad = |byte: u8| block_key.map(|k| k ^ byte);
    let mut inner = Sha256::new();
    inner.update(pad(0x36));
    inner.update(msg);
    let inner = inner.finalize();
    let mut outer = Sha256::new();
    outer.update(pad(0x5c));
    outer.update(inner);
    hex(&outer.finalize())
}

fn header_json(timestamp: &str) -> String {
    format!(r#"{{"platform":"{PLATFORM}","timestamp":"{timestamp}","dId":"","vName":"{VERSION_NAME}"}}"#)
}

/// SKPORT's V2 `sign`: md5(hex(hmac_sha256(signToken, path + query-or-body + timestamp + headerJson))).
pub fn sign(path: &str, query_or_body: &str, timestamp: &str, sign_token: &str) -> String {
    let to_sign = format!("{path}{query_or_body}{timestamp}{}", header_json(timestamp));
    md5_hex(hmac_sha256_hex(sign_token.as_bytes(), to_sign.as_bytes()).as_bytes())
}

fn unix_seconds() -> String {
    (now_ms() / 1000).to_string()
}

/// The headers every SKPORT request sends, without a signature.
fn base(request: Request, timestamp: &str) -> Request {
    request
        .header("user-agent", USER_AGENT)
        .header("accept", "application/json")
        .header("content-type", "application/json")
        .header("origin", "https://www.skport.com")
        .header("referer", "https://www.skport.com/")
        .header("platform", PLATFORM)
        .header("timestamp", timestamp)
        .header("did", "")
        .header("vname", VERSION_NAME)
}

/// A signed call. `cred` and `sign` are marked sensitive so they never print.
fn signed(
    request: Request,
    secrets: &Secrets,
    path: &str,
    query_or_body: &str,
    timestamp: &str,
    game_role: Option<&str>,
) -> Request {
    let request = base(request, timestamp)
        .secret("cred", secrets.cred.as_str())
        .secret("sign", sign(path, query_or_body, timestamp, &secrets.sign_token));
    match game_role {
        Some(role) => request.header("sk-game-role", role),
        None => request,
    }
}

/// `(code, data)` from a SKPORT answer. HTTP 401 reads as code 401.
fn read(response: &Response) -> Result<(i64, Value), String> {
    if response.status == 401 {
        return Ok((401, Value::Null));
    }
    if !response.is_success() {
        return Err(format!(
            "SKPORT answered with an error ({}). Try again later.",
            response.status
        ));
    }
    let body = response.json().ok_or("SKPORT sent an answer Memoria could not read.")?;
    let code = body["code"].as_i64().or_else(|| body["status"].as_i64()).unwrap_or(-1);
    Ok((code, body["data"].clone()))
}

async fn exchange<T: Transport>(transport: &T, request: Request) -> Result<(i64, Value), String> {
    let response = transport.send(request).await.map_err(|_| UNREACHABLE.to_string())?;
    read(&response)
}

/// Whether SKPORT says the tokens ended.
fn expired(code: i64) -> bool {
    matches!(code, 401 | 10000 | 10002)
}

/// Text from a JSON string or number, for ids SKPORT sends either way.
fn text_or_number(value: &Value) -> Option<String> {
    match value {
        Value::String(s) if !s.is_empty() => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// Tokens.
// ---------------------------------------------------------------------------

/// Gryphline account token -> one-time code -> `cred`, signing token and user id.
async fn exchange_account_token<T: Transport>(
    transport: &T,
    account_token: &str,
) -> Result<(Secrets, Option<String>), String> {
    let grant = json!({ "token": account_token, "appCode": APP_CODE, "type": 0 }).to_string();
    let (_, data) = exchange(
        transport,
        base(Request::post(GRANT_URL, grant, TIMEOUT), &unix_seconds()),
    )
    .await?;
    let code = data["code"]
        .as_str()
        .filter(|c| header_safe(c))
        .ok_or(SIGNED_OUT)?
        .to_string();
    let body = json!({ "code": code, "kind": 1 }).to_string();
    let issued = base(
        Request::post(format!("{ZONAI}{CRED_PATH}"), body, TIMEOUT),
        &unix_seconds(),
    );
    let (status, data) = exchange(transport, issued).await?;
    if status != 0 {
        return Err(SIGNED_OUT.into());
    }
    let secrets = Secrets::new(
        Some(account_token),
        data["cred"].as_str().unwrap_or(""),
        data["token"].as_str().unwrap_or(""),
    )
    .ok_or(SIGNED_OUT)?;
    Ok((secrets, text_or_number(&data["userId"])))
}

/// A fresh signing token for a `cred`.
async fn refresh_sign_token<T: Transport>(transport: &T, cred: &str) -> Result<String, String> {
    let request = base(Request::get(format!("{ZONAI}{REFRESH_PATH}"), TIMEOUT), &unix_seconds()).secret("cred", cred);
    let (code, data) = exchange(transport, request).await?;
    match data["token"].as_str() {
        Some(token) if code == 0 && header_safe(token) => Ok(token.to_string()),
        _ => Err(SIGNED_OUT.into()),
    }
}

/// New tokens after SKPORT says the old ones ended: a refresh first, then a full exchange with the
/// account token when the `cred` itself is gone.
async fn renew<T: Transport>(transport: &T, secrets: &Secrets) -> Result<Secrets, String> {
    if let Ok(token) = refresh_sign_token(transport, &secrets.cred).await {
        return Secrets::new(secrets.account_token.as_deref(), &secrets.cred, &token).ok_or_else(|| SIGNED_OUT.into());
    }
    match &secrets.account_token {
        Some(account) => exchange_account_token(transport, account).await.map(|(fresh, _)| fresh),
        None => Err(SIGNED_OUT.into()),
    }
}

/// Trades the sign-in window's account token (or, failing that, its `cred`) for fresh tokens, with
/// the account's user id when SKPORT names it. The host seals the tokens, then reads the roles.
pub async fn connect<T: Transport>(
    transport: &T,
    account_token: Option<&str>,
    cred: Option<&str>,
) -> Result<(Secrets, Option<String>), String> {
    match (account_token, cred) {
        (Some(account), _) => exchange_account_token(transport, account).await,
        (None, Some(cred)) => {
            let token = refresh_sign_token(transport, cred).await?;
            Ok((Secrets::new(None, cred, &token).ok_or(SIGNED_OUT)?, None))
        }
        (None, None) => Err(SIGNED_OUT.into()),
    }
}

/// A signed GET to zonai.skport.com. An ended signing token is renewed once, in place: the host seals
/// `secrets` again when it changed, even when the call itself then fails.
async fn signed_get<T: Transport>(
    transport: &T,
    secrets: &mut Secrets,
    path: &str,
    query: &str,
    game_role: Option<&str>,
) -> Result<(i64, Value), String> {
    let url = if query.is_empty() {
        format!("{ZONAI}{path}")
    } else {
        format!("{ZONAI}{path}?{query}")
    };
    for attempt in 0..2 {
        let request = signed(
            Request::get(&url, TIMEOUT),
            secrets,
            path,
            query,
            &unix_seconds(),
            game_role,
        );
        let (code, data) = exchange(transport, request).await?;
        if !expired(code) || attempt == 1 {
            return Ok((code, data));
        }
        *secrets = renew(transport, secrets).await?;
    }
    Err(SIGNED_OUT.into())
}

// ---------------------------------------------------------------------------
// Roles and cards.
// ---------------------------------------------------------------------------

/// The account's Arknights: Endfield roles, sanitised.
pub async fn fetch_roles<T: Transport>(transport: &T, secrets: &mut Secrets) -> Result<Vec<Role>, String> {
    let (code, data) = signed_get(transport, secrets, BINDING_PATH, "", None).await?;
    if code != 0 {
        return Err(if expired(code) {
            SIGNED_OUT.into()
        } else {
            format!("SKPORT could not list your game accounts (code {code}).")
        });
    }
    Ok(sanitize_roles(&data))
}

/// One role from a binding entry. `parent` is the binding a nested role came from.
fn role_from(item: &Value, parent: Option<&Value>) -> Option<Role> {
    let text = |v: &Value, max: usize| v.as_str().map(|s| s.chars().take(max).collect::<String>());
    let pick = |keys: &[&str]| keys.iter().find_map(|key| text_or_number(&item[*key]));
    let uid = pick(&["roleId", "uid", "gameUid"])?;
    let region = pick(&["serverId", "server_id", "channelMasterId"]).or_else(|| {
        // "3_{uid}_{server}", as the sk-game-role header writes it.
        let role = item["gameRole"].as_str()?;
        let mut parts = role.splitn(3, '_');
        let (_, role_uid, server) = (parts.next()?, parts.next()?, parts.next()?);
        (role_uid == uid).then(|| server.to_string())
    })?;
    if !valid_uid(&uid) || !valid_region(&region) {
        return None;
    }
    let nickname = ["nickname", "nickName", "roleName"]
        .iter()
        .find_map(|key| text(&item[*key], 40))
        .or_else(|| parent.and_then(|p| text(&p["nickName"], 40)));
    let region_name = ["serverName", "channelName"]
        .iter()
        .find_map(|key| text(&item[*key], 40));
    let level = item["level"]
        .as_u64()
        .or_else(|| item["level"].as_str().and_then(|l| l.parse().ok()));
    Some(Role {
        preset_key: "endfield".into(),
        uid,
        region,
        nickname,
        level,
        region_name,
    })
}

/// Reads `data.list[]`: Endfield's `bindingList[]` entries, each a role or holding
/// `roles[]`/`defaultRole`, or a flat list of roles.
pub fn sanitize_roles(data: &Value) -> Vec<Role> {
    let mut roles: Vec<Role> = Vec::new();
    let mut add = |role: Option<Role>| {
        if let Some(role) = role
            && roles.len() < 50
            && !roles.iter().any(|r| r.uid == role.uid && r.region == role.region)
        {
            roles.push(role);
        }
    };
    for entry in data["list"].as_array().into_iter().flatten().take(50) {
        let app_code = entry["appCode"].as_str();
        if let Some(bindings) = entry["bindingList"].as_array() {
            if app_code != Some("endfield") {
                continue;
            }
            for binding in bindings.iter().take(50) {
                if let Some(nested) = binding["roles"].as_array().filter(|r| !r.is_empty()) {
                    for role in nested.iter().take(50) {
                        add(role_from(role, Some(binding)));
                    }
                } else if binding["defaultRole"].is_object() {
                    add(role_from(&binding["defaultRole"], Some(binding)));
                } else {
                    add(role_from(binding, None));
                }
            }
        } else if app_code.is_none_or(|code| code == "endfield") {
            add(role_from(entry, None));
        }
    }
    roles
}

fn card_query(uid: &str, region: &str) -> String {
    format!("roleId={uid}&serverId={region}")
}

/// Reads one linked game's Endfield card. The host enforces [`MANUAL_GAP`] / [`AUTO_GAP`] before
/// calling, and seals `secrets` again when they changed.
pub async fn read_card<T: Transport>(transport: &T, link: &GameLink, secrets: &mut Secrets) -> ReadResult {
    let preset = Some("endfield");
    let query = card_query(&link.uid, &link.region);
    let role = format!("{PLATFORM}_{}_{}", link.uid, link.region);
    match signed_get(transport, secrets, CARD_PATH, &query, Some(&role)).await {
        Ok((0, data)) => ReadResult::new(true, Some(0), None, preset, data, None),
        Ok((code, _)) if expired(code) => {
            ReadResult::new(false, Some(code), None, preset, Value::Null, Some(SIGNED_OUT.into()))
        }
        Ok((code, _)) => ReadResult::new(
            false,
            Some(code),
            None,
            preset,
            Value::Null,
            Some(format!("SKPORT could not read this account's card (code {code}).")),
        ),
        Err(error) => ReadResult::failed(preset, &error),
    }
}

// ---------------------------------------------------------------------------
// The sign-in window's cookies and pages.
// ---------------------------------------------------------------------------

/// A cookie value as the API wants it: unquoted, percent-decoded, and the `cred` field when SKPORT
/// stored a JSON object.
pub fn clean_cookie(raw: &str) -> Option<String> {
    let unquote = |s: &str| s.trim().trim_matches('"').to_string();
    let mut value = unquote(raw);
    if value.contains('%') {
        value = unquote(&percent_decode(&value)?);
    }
    if value.starts_with('{') {
        let parsed: Value = serde_json::from_str(&value).ok()?;
        value = ["cred", "token", "value"]
            .iter()
            .find_map(|key| parsed[*key].as_str().map(str::to_string))?;
    }
    header_safe(&value).then_some(value)
}

fn percent_decode(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            let hex = std::str::from_utf8(bytes.get(index + 1..index + 3)?).ok()?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            index += 3;
        } else {
            out.push(bytes[index]);
            index += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// HTTPS to SKPORT, Gryphline's account pages, its captcha and the sign-in providers it offers.
/// Nothing else: the sign-in window refuses every other page.
pub fn allowed_skport_url(url: &Url) -> bool {
    if url.scheme() == "about" && url.path() == "blank" {
        return true;
    }
    if url.scheme() != "https" || !url.username().is_empty() || url.password().is_some() {
        return false;
    }
    let Some(host) = url.host_str().map(str::to_ascii_lowercase) else {
        return false;
    };
    ALLOWED_HOSTS
        .iter()
        .any(|allowed| host == *allowed || host.ends_with(&format!(".{allowed}")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::testing::{Script, block_on};

    #[test]
    fn hmac_matches_rfc_4231_vectors() {
        // Test case 1.
        assert_eq!(
            hmac_sha256_hex(&[0x0b; 20], b"Hi There"),
            "b0344c61d8db38535ca8afceaf0bf12b881dc200c9833da726e9376c2e32cff7"
        );
        // Test case 2.
        assert_eq!(
            hmac_sha256_hex(b"Jefe", b"what do ya want for nothing?"),
            "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
        );
        // Test case 6: a key longer than one block is hashed first.
        assert_eq!(
            hmac_sha256_hex(&[0xaa; 131], b"Test Using Larger Than Block-Size Key - Hash Key First"),
            "60e431591ee0b67f0d8a26aacbf5b77f8e0bc6213728c5140546040f0ee37f54"
        );
    }

    #[test]
    fn sign_covers_path_query_time_and_headers() {
        let expected_json = r#"{"platform":"3","timestamp":"1700000000","dId":"","vName":"1.0.0"}"#;
        assert_eq!(header_json("1700000000"), expected_json);
        let to_sign = format!("{CARD_PATH}roleId=1&serverId=2{}{expected_json}", "1700000000");
        let expected = md5_hex(hmac_sha256_hex(b"tok", to_sign.as_bytes()).as_bytes());
        let signed = sign(CARD_PATH, &card_query("1", "2"), "1700000000", "tok");
        assert_eq!(signed, expected);
        assert_eq!(signed.len(), 32);
        assert_ne!(signed, sign(CARD_PATH, &card_query("1", "3"), "1700000000", "tok"));
        assert_ne!(signed, sign(CARD_PATH, &card_query("1", "2"), "1700000001", "tok"));
    }

    #[test]
    fn secret_headers_are_sensitive() {
        let secrets = Secrets::new(Some("acct"), "CREDVALUE", "signkey").unwrap();
        let request = signed(
            Request::get("https://x", TIMEOUT),
            &secrets,
            CARD_PATH,
            "roleId=1&serverId=2",
            "1700000000",
            Some("3_1_2"),
        );
        assert!(request.is_sensitive("cred") && request.is_sensitive("sign"));
        assert_eq!(request.header_value("platform"), Some("3"));
        assert_eq!(request.header_value("vname"), Some("1.0.0"));
        assert_eq!(request.header_value("did"), Some(""));
        assert_eq!(request.header_value("sk-game-role"), Some("3_1_2"));
        assert_eq!(request.header_value("origin"), Some("https://www.skport.com"));
        assert!(!format!("{request:?}").contains("CREDVALUE"));
        assert!(!format!("{secrets:?}").contains("CREDVALUE") && !format!("{secrets:?}").contains("acct"));
        assert!(Secrets::new(None, "a;b", "x").is_none());
        assert!(Secrets::new(None, "cred", "").is_none());
        assert_eq!(Secrets::from_json(&secrets.to_json()).unwrap(), secrets);
    }

    #[test]
    fn roles_read_nested_and_flat_bindings() {
        let nested = json!({ "list": [
            { "appCode": "arknights", "bindingList": [{ "uid": "1", "channelMasterId": "1", "nickName": "Doctor" }] },
            { "appCode": "endfield", "bindingList": [
                { "uid": "9001", "nickName": "Account", "roles": [
                    { "roleId": "4000000001", "serverId": "2", "nickname": "Endmin", "level": 40, "serverName": "Asia" },
                    { "roleId": 4000000002u64, "serverId": 3, "level": "12" },
                ]},
                { "uid": "9002", "defaultRole": { "roleId": "4000000003", "serverId": "2", "nickName": "Alt" } },
                { "uid": "4000000004", "channelMasterId": "5", "nickName": "Flat", "channelName": "Europe" },
                { "roleId": "bad id", "serverId": "2" },
                { "gameRole": "3_4000000005_7", "roleId": "4000000005" },
            ]},
        ]});
        let roles = sanitize_roles(&nested);
        assert_eq!(roles.len(), 5);
        assert_eq!(roles[0].preset_key, "endfield");
        assert_eq!((roles[0].uid.as_str(), roles[0].region.as_str()), ("4000000001", "2"));
        assert_eq!(roles[0].nickname.as_deref(), Some("Endmin"));
        assert_eq!(roles[0].region_name.as_deref(), Some("Asia"));
        assert_eq!((roles[1].uid.as_str(), roles[1].region.as_str()), ("4000000002", "3"));
        assert_eq!(roles[1].level, Some(12));
        assert_eq!(roles[1].nickname.as_deref(), Some("Account"));
        assert_eq!(roles[2].nickname.as_deref(), Some("Alt"));
        assert_eq!(roles[3].region, "5");
        assert_eq!(roles[3].region_name.as_deref(), Some("Europe"));
        assert_eq!(roles[4].region, "7");
        let flat = json!({ "list": [
            { "roleId": "4000000001", "serverId": "2", "nickname": "Endmin" },
            { "roleId": "4000000001", "serverId": "2" },
            { "appCode": "arknights", "uid": "1", "serverId": "1" },
        ]});
        let roles = sanitize_roles(&flat);
        assert_eq!(roles.len(), 1);
        assert_eq!(roles[0].nickname.as_deref(), Some("Endmin"));
        assert!(sanitize_roles(&json!(null)).is_empty());
    }

    #[test]
    fn cookies_are_cleaned() {
        assert_eq!(clean_cookie("\"abc123\"").as_deref(), Some("abc123"));
        assert_eq!(clean_cookie("a%2Bb%3D").as_deref(), Some("a+b="));
        assert_eq!(clean_cookie("%7B%22cred%22%3A%22xyz%22%7D").as_deref(), Some("xyz"));
        assert_eq!(clean_cookie(r#"{"cred":"q"}"#).as_deref(), Some("q"));
        assert!(clean_cookie("").is_none());
        assert!(clean_cookie("a;b").is_none());
        assert!(clean_cookie("%zz").is_none());
    }

    #[test]
    fn sign_in_stays_on_known_hosts() {
        let ok = |u: &str| allowed_skport_url(&u.parse().unwrap());
        assert!(ok("https://www.skport.com/"));
        assert!(ok("https://as.gryphline.com/user/login"));
        assert!(ok("https://user.hypergryph.com/"));
        assert!(ok("https://static.geetest.com/x.js"));
        assert!(ok("https://accounts.google.com/o/oauth2"));
        assert!(ok("about:blank"));
        assert!(!ok("http://www.skport.com/"));
        assert!(!ok("https://skport.com.evil.example/"));
        assert!(!ok("https://evilskport.com/"));
        assert!(!ok("https://user:pw@www.skport.com/"));
        assert!(!ok("https://www.hoyolab.com/"));
        assert!(!ok("file:///C:/Windows"));
    }

    #[test]
    fn expiry_codes() {
        assert!(expired(10000) && expired(10002) && expired(401));
        assert!(!expired(0) && !expired(10001));
    }

    #[test]
    fn an_account_token_is_traded_for_tokens() {
        let script = Script::default()
            .on(
                "oauth2/v2/grant",
                200,
                json!({ "status": 0, "data": { "code": "ONE-TIME" } }),
            )
            .on(
                "generate_cred_by_code",
                200,
                json!({ "code": 0, "data": { "cred": "C", "token": "T", "userId": 42 } }),
            );
        let (secrets, user) = block_on(connect(&script, Some("ACCT"), None)).unwrap();
        assert_eq!(secrets, Secrets::new(Some("ACCT"), "C", "T").unwrap());
        assert_eq!(user.as_deref(), Some("42"));
        let sent = script.sent.lock().unwrap();
        // Key order follows serde_json's map, which the workspace builds insertion-ordered.
        let grant: serde_json::Value = serde_json::from_str(sent[0].body.as_deref().unwrap()).unwrap();
        assert_eq!(
            grant,
            json!({ "appCode": "6eb76d4e13aa36e6", "token": "ACCT", "type": 0 })
        );
        assert_eq!(sent[1].body.as_deref(), Some(r#"{"code":"ONE-TIME","kind":1}"#));
        drop(sent);

        let refused = Script::default().on("oauth2/v2/grant", 200, json!({ "status": 3 }));
        assert_eq!(block_on(connect(&refused, Some("ACCT"), None)).unwrap_err(), SIGNED_OUT);
        let by_cred = Script::default().on("auth/refresh", 200, json!({ "code": 0, "data": { "token": "T2" } }));
        let (secrets, user) = block_on(connect(&by_cred, None, Some("C"))).unwrap();
        assert_eq!((secrets.sign_token.as_str(), user), ("T2", None));
        assert!(by_cred.sent.lock().unwrap()[0].is_sensitive("cred"));
        assert!(block_on(connect(&by_cred, None, None)).is_err());
    }

    #[test]
    fn an_ended_token_is_renewed_once_in_place() {
        let link = GameLink {
            preset_key: "endfield".into(),
            uid: "4000000001".into(),
            region: "2".into(),
        };
        let script = Script::default()
            .on("auth/refresh", 200, json!({ "code": 0, "data": { "token": "FRESH" } }))
            .on("card/detail", 401, json!({}));
        let mut secrets = Secrets::new(None, "C", "OLD").unwrap();
        let found = block_on(read_card(&script, &link, &mut secrets));
        // Renewed once, then still refused: the sign-in is gone, but the fresh token is kept.
        assert_eq!(
            (found.ok, found.retcode, found.error.as_deref()),
            (false, Some(401), Some(SIGNED_OUT))
        );
        assert_eq!(secrets.sign_token, "FRESH");
        assert_eq!(script.urls().len(), 3);
        let first = &script.sent.lock().unwrap()[0];
        assert_eq!(first.url, format!("{ZONAI}{CARD_PATH}?roleId=4000000001&serverId=2"));
        assert_eq!(first.header_value("sk-game-role"), Some("3_4000000001_2"));

        let card = Script::default().on(
            "card/detail",
            200,
            json!({ "code": 0, "data": { "detail": { "base": {} } } }),
        );
        let found = block_on(read_card(&card, &link, &mut secrets));
        assert!(found.ok && found.raw["detail"].is_object());
        assert_eq!(found.preset_key.as_deref(), Some("endfield"));

        let roles = Script::default().on(
            "player/binding",
            200,
            json!({ "code": 0, "data": { "list": [
            { "roleId": "4000000001", "serverId": "2" }
        ] } }),
        );
        assert_eq!(block_on(fetch_roles(&roles, &mut secrets)).unwrap().len(), 1);
        let broken = Script::default().on("player/binding", 200, json!({ "code": 7 }));
        assert!(
            block_on(fetch_roles(&broken, &mut secrets))
                .unwrap_err()
                .contains("code 7")
        );
    }
}
