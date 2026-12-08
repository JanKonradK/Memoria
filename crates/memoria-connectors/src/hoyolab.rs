//! HoYoLAB's Battle Chronicle notes, daily check-in and code redemption, with the player's own sign-in.
//!
//! Requests carry the cookies in a header marked sensitive. Errors are turned into fixed sentences
//! here, so no URL or response body is ever echoed back. Cooldowns and the captcha backoff are the
//! host's to keep: [`read_notes`] says when a captcha asks for one ([`BACKOFF`]).

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::account::{Cookies, GameLink, ReadResult, Role, valid_region, valid_uid};
use crate::ds::hoyolab_ds_os;
use crate::http::{Request, Response, Transport, join, join_all, now_ms};

/// The account's game roles, read with the cookie token first and the ltoken second.
const ROLES_URLS: [&str; 2] = [
    "https://api-account-os.hoyolab.com/account/binding/api/getUserGameRolesByCookie",
    "https://api-account-os.hoyolab.com/account/binding/api/getUserGameRolesByLtoken",
];
/// The Battle Chronicle cards on the account's HoYoLAB profile, which also name its roles. Read only
/// when the bindings list none.
const RECORD_CARD_URL: &str = "https://bbs-api-os.hoyolab.com/game_record/card/wapi/getGameRecordCard";
pub const USER_AGENT: &str =
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

/// HoYoLAB asked for a captcha: leave it alone for two hours.
pub const BACKOFF: Duration = Duration::from_secs(2 * 60 * 60);
/// The least time between two reads of one game's notes, when the player asks.
pub const MANUAL_GAP: Duration = Duration::from_secs(10);
/// The least time between two automatic reads of one game's notes.
pub const AUTO_GAP: Duration = Duration::from_secs(15 * 60);

const SLOW: Duration = Duration::from_secs(15);
const QUICK: Duration = Duration::from_secs(10);

const UNREACHABLE: &str = "HoYoLAB could not be reached. Check your connection and try again.";
const REFUSED: &str = "HoYoLAB did not accept the sign-in. Sign in again.";

/// The game a HoYoLAB `game_biz` belongs to, by Memoria preset key.
pub fn preset_for_biz(biz: &str) -> Option<&'static str> {
    match biz {
        "hk4e_global" => Some("genshin"),
        "hkrpg_global" => Some("hsr"),
        "nap_global" => Some("zzz"),
        _ => None,
    }
}

/// The game a Battle Chronicle card's `game_id` belongs to, by Memoria preset key.
fn preset_for_card_game(game_id: i64) -> Option<&'static str> {
    match game_id {
        2 => Some("genshin"),
        6 => Some("hsr"),
        8 => Some("zzz"),
        _ => None,
    }
}

const SG_GENSHIN: &str = "https://sg-public-api.hoyolab.com/event/game_record/genshin/api";
const BBS_GENSHIN: &str = "https://bbs-api-os.hoyolab.com/game_record/genshin/api";
const SG_HSR: &str = "https://sg-public-api.hoyolab.com/event/game_record/hkrpg/api";
const BBS_HSR: &str = "https://bbs-api-os.hoyolab.com/game_record/hkrpg/api";
const NAP_ZZZ: &str = "https://sg-act-nap-api.hoyolab.com/event/game_record_zzz/api/zzz";

/// A game's Real-Time Notes, as the URLs to try in order: HoYoLAB's newer `sg-public-api` gateway
/// first, the older `bbs-api-os` one second. Empty for a game without notes.
pub fn note_urls(preset_key: &str, region: &str, uid: &str) -> Vec<String> {
    let role = format!("server={region}&role_id={uid}");
    match preset_key {
        "genshin" => vec![
            format!("{SG_GENSHIN}/dailyNote?{role}"),
            format!("{BBS_GENSHIN}/dailyNote?{role}"),
        ],
        "hsr" => vec![format!("{SG_HSR}/note?{role}"), format!("{BBS_HSR}/note?{role}")],
        "zzz" => vec![format!("{NAP_ZZZ}/note?{role}")],
        _ => Vec::new(),
    }
}

/// What one notes answer means for the URLs still to try.
#[derive(Debug, PartialEq)]
enum NoteAnswer {
    /// The notes themselves.
    Notes,
    /// HoYoLAB asked for a captcha: stop and leave it alone for two hours.
    Captcha,
    /// The sign-in was refused or the account keeps its notes private: every gateway gives the same
    /// answer, so stop here.
    Final,
    /// A gateway mismatch (-10001), any other code or an empty answer: the other gateway may still answer.
    Retry,
}

fn note_answer(retcode: i64, data: &Value) -> NoteAnswer {
    match retcode {
        0 if data.is_object() => NoteAnswer::Notes,
        1034 => NoteAnswer::Captcha,
        -100 | 10001 | 10102 => NoteAnswer::Final,
        _ => NoteAnswer::Retry,
    }
}

fn note_error(retcode: i64) -> String {
    match retcode {
        -100 | 10001 => REFUSED.into(),
        10102 => "This account keeps its Real-Time Notes private on HoYoLAB.".into(),
        0 => "HoYoLAB sent no notes for this account.".into(),
        _ => format!("HoYoLAB could not read this account's notes (code {retcode})."),
    }
}

/// The failure worth reporting once every URL has failed: a HoYoLAB code beats a connection or HTTP
/// error, and any other code beats the gateway's -10001, which only says the request reached the
/// wrong host. Ties keep the first.
#[derive(Debug, PartialEq)]
struct Failure {
    retcode: Option<i64>,
    error: String,
}

impl Failure {
    fn rank(retcode: Option<i64>) -> u8 {
        match retcode {
            None => 0,
            Some(-10001) => 1,
            Some(_) => 2,
        }
    }

    fn keep(slot: &mut Option<Failure>, retcode: Option<i64>, error: String) {
        // A 0 without data is no refusal: it is kept without a code.
        let retcode = retcode.filter(|code| *code != 0);
        if slot
            .as_ref()
            .is_none_or(|kept| Self::rank(retcode) > Self::rank(kept.retcode))
        {
            *slot = Some(Failure { retcode, error });
        }
    }
}

/// The endgame records read alongside a game's notes, as `(key under "_endgame", URLs to try in
/// order)`. Empty for a game without any.
pub fn endgame_urls(preset_key: &str, region: &str, uid: &str) -> Vec<(&'static str, Vec<String>)> {
    let role = format!("server={region}&role_id={uid}");
    let genshin = |path: &str, query: &str| {
        vec![
            format!("{SG_GENSHIN}/{path}?{role}&{query}"),
            format!("{BBS_GENSHIN}/{path}?{role}&{query}"),
        ]
    };
    let hsr = |path: &str| {
        vec![
            format!("{SG_HSR}/{path}?{role}&schedule_type=1&need_all=true"),
            format!("{BBS_HSR}/{path}?{role}&schedule_type=1&need_all=true"),
        ]
    };
    match preset_key {
        "genshin" => vec![
            ("spiralAbyss", genshin("spiralAbyss", "schedule_type=1")),
            ("roleCombat", genshin("role_combat", "need_detail=false")),
            ("hardChallenge", genshin("hard_challenge", "need_detail=false")),
        ],
        "hsr" => vec![
            ("moc", hsr("challenge")),
            ("pf", hsr("challenge_story")),
            ("as", hsr("challenge_boss")),
        ],
        "zzz" => vec![
            ("shiyu", vec![format!("{NAP_ZZZ}/hadal_info_v2?{role}&schedule_type=1")]),
            (
                "deadlyAssault",
                vec![format!(
                    "{NAP_ZZZ}/hadal_mem_detail_v2?{role}&schedule_type=1&uid={uid}"
                )],
            ),
        ],
        _ => Vec::new(),
    }
}

/// One host of a game's daily check-in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CheckinHost {
    pub info: String,
    pub sign: String,
    /// The `x-rpc-signgame` header the host wants, if any.
    pub sign_game: Option<&'static str>,
}

/// HoYoLAB's daily check-in for a game: its act id and the hosts to try in order. Star Rail's own
/// `luna/hkrpg/os` (which wants `x-rpc-signgame: hkrpg`) comes first, and the shared `luna/os` stays
/// as its fallback.
pub fn checkin_urls(preset_key: &str) -> Option<(&'static str, Vec<CheckinHost>)> {
    let (act_id, bases): (_, &[(&str, Option<&'static str>)]) = match preset_key {
        "genshin" => (
            "e202102251931481",
            &[("https://sg-hk4e-api.hoyolab.com/event/sol", None)],
        ),
        "hsr" => (
            "e202303301540311",
            &[
                ("https://sg-public-api.hoyolab.com/event/luna/hkrpg/os", Some("hkrpg")),
                ("https://sg-public-api.hoyolab.com/event/luna/os", None),
            ],
        ),
        "zzz" => (
            "e202406031448091",
            &[("https://sg-act-nap-api.hoyolab.com/event/luna/zzz/os", Some("zzz"))],
        ),
        _ => return None,
    };
    let hosts = bases
        .iter()
        .map(|(base, sign_game)| CheckinHost {
            info: format!("{base}/info?lang=en-us&act_id={act_id}"),
            sign: format!("{base}/sign?lang=en-us"),
            sign_game: *sign_game,
        })
        .collect();
    Some((act_id, hosts))
}

/// HoYoverse's web code redemption for a game: `(URL without the query, game_biz, site)`.
pub fn redeem_target(preset_key: &str) -> Option<(&'static str, &'static str, &'static str)> {
    match preset_key {
        "genshin" => Some((
            "https://sg-hk4e-api.hoyoverse.com/common/apicdkey/api/webExchangeCdkey",
            "hk4e_global",
            "https://genshin.hoyoverse.com",
        )),
        "hsr" => Some((
            "https://public-operation-hkrpg.hoyoverse.com/common/apicdkey/api/webExchangeCdkey",
            "hkrpg_global",
            "https://hsr.hoyoverse.com",
        )),
        "zzz" => Some((
            "https://public-operation-nap.hoyoverse.com/common/apicdkey/api/webExchangeCdkey",
            "nap_global",
            "https://zenless.hoyoverse.com",
        )),
        _ => None,
    }
}

/// A redemption code as typed: trimmed, 1–80 letters, digits, `_` or `-`.
pub fn clean_code(code: &str) -> Option<&str> {
    let code = code.trim();
    (!code.is_empty()
        && code.len() <= 80
        && code
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-'))
    .then_some(code)
}

/// HoYoLAB's web-client headers, a fresh DS signature and the cookies (sensitive).
pub fn signed(request: Request, cookies: &Cookies) -> Request {
    request
        .header("user-agent", USER_AGENT)
        .header("ds", hoyolab_ds_os())
        .header("x-rpc-app_version", "1.5.0")
        .header("x-rpc-client_type", "5")
        .header("x-rpc-language", "en-us")
        .header("x-rpc-lang", "en-us")
        .header("origin", "https://act.hoyolab.com")
        .header("referer", "https://act.hoyolab.com/")
        .header("accept", "application/json, text/plain, */*")
        .secret("cookie", cookies.header())
}

/// HoYoLAB's signed headers, plus the check-in host's `x-rpc-signgame`.
fn checkin_signed(request: Request, cookies: &Cookies, host: &CheckinHost) -> Request {
    let request = signed(request, cookies);
    match host.sign_game {
        Some(game) => request.header("x-rpc-signgame", game),
        None => request,
    }
}

/// `(retcode, data)` from a HoYoverse answer.
fn read_answer(response: &Response, who: &str) -> Result<(i64, Value), String> {
    if !response.is_success() {
        return Err(format!(
            "{who} answered with an error ({}). Try again later.",
            response.status
        ));
    }
    let body = response
        .json()
        .ok_or_else(|| format!("{who} sent an answer Memoria could not read."))?;
    Ok((body["retcode"].as_i64().unwrap_or(-1), body["data"].clone()))
}

/// `(retcode, data)` from a HoYoLAB request.
async fn exchange<T: Transport>(transport: &T, request: Request) -> Result<(i64, Value), String> {
    let response = transport.send(request).await.map_err(|_| UNREACHABLE.to_string())?;
    read_answer(&response, "HoYoLAB")
}

// ---------------------------------------------------------------------------
// Roles.
// ---------------------------------------------------------------------------

fn roles_error(retcode: i64) -> String {
    match retcode {
        -100 | 10001 => REFUSED.into(),
        _ => format!("HoYoLAB could not list your game accounts (code {retcode})."),
    }
}

/// The signed-in account's Genshin, Star Rail and Zenless roles, sanitised.
///
/// The cookie-token binding is asked first and the ltoken one second, since a sign-in may carry only
/// one of the two tokens. When neither lists a tracked role, the profile's Battle Chronicle cards are
/// read for them. Fails only when no source answered; an account without roles is an empty list.
pub async fn fetch_roles<T: Transport>(transport: &T, cookies: &Cookies) -> Result<Vec<Role>, String> {
    let mut failure: Option<Failure> = None;
    let mut answered = false;
    let mut urls: Vec<String> = ROLES_URLS.iter().map(|url| url.to_string()).collect();
    // HoYoLAB account ids are digits; anything else never reaches a URL.
    if valid_uid(&cookies.ltuid) {
        urls.push(format!("{RECORD_CARD_URL}?uid={}", cookies.ltuid));
    }
    for url in &urls {
        let card = url.starts_with(RECORD_CARD_URL);
        match exchange(transport, signed(Request::get(url, SLOW), cookies)).await {
            Ok((0, data)) => {
                answered = true;
                let roles = if card {
                    sanitize_card_roles(&data)
                } else {
                    sanitize_roles(&data)
                };
                if !roles.is_empty() {
                    return Ok(roles);
                }
            }
            Ok((retcode, _)) => Failure::keep(&mut failure, Some(retcode), roles_error(retcode)),
            Err(error) => Failure::keep(&mut failure, None, error),
        }
    }
    match failure {
        Some(failure) if !answered => Err(failure.error),
        _ => Ok(Vec::new()),
    }
}

/// One sanitised role, or None when its id or server is malformed.
fn role_from(preset: &str, uid: &str, region: &str, role: &Value) -> Option<Role> {
    let text = |v: &Value| v.as_str().map(|s| s.chars().take(40).collect::<String>());
    (valid_uid(uid) && valid_region(region)).then(|| Role {
        preset_key: preset.into(),
        uid: uid.into(),
        region: region.into(),
        nickname: text(&role["nickname"]),
        level: role["level"].as_u64(),
        region_name: text(&role["region_name"]),
    })
}

/// At most 50 roles, each game's id once.
fn dedupe_roles(roles: impl Iterator<Item = Role>) -> Vec<Role> {
    let mut kept: Vec<Role> = Vec::new();
    for role in roles {
        if kept.len() >= 50 {
            break;
        }
        if !kept
            .iter()
            .any(|other| other.preset_key == role.preset_key && other.uid == role.uid)
        {
            kept.push(role);
        }
    }
    kept
}

/// The tracked roles in a binding answer (`list[].game_biz`, `game_uid`).
pub fn sanitize_roles(data: &Value) -> Vec<Role> {
    let Some(list) = data["list"].as_array() else {
        return Vec::new();
    };
    dedupe_roles(list.iter().take(100).filter_map(|role| {
        let preset = preset_for_biz(role["game_biz"].as_str()?)?;
        role_from(preset, role["game_uid"].as_str()?, role["region"].as_str()?, role)
    }))
}

/// The tracked roles in a Battle Chronicle cards answer (`list[].game_id`, `game_role_id`), whose id
/// may come as a string or a number.
pub fn sanitize_card_roles(data: &Value) -> Vec<Role> {
    let Some(list) = data["list"].as_array() else {
        return Vec::new();
    };
    dedupe_roles(list.iter().take(100).filter_map(|card| {
        let preset = preset_for_card_game(card["game_id"].as_i64()?)?;
        let uid = match &card["game_role_id"] {
            Value::String(uid) => uid.clone(),
            Value::Number(uid) => uid.as_u64()?.to_string(),
            _ => return None,
        };
        role_from(preset, &uid, card["region"].as_str()?, card)
    }))
}

// ---------------------------------------------------------------------------
// Notes, endgame records and today's check-in.
// ---------------------------------------------------------------------------

/// One optional record: None on any failure, which never fails the notes. A captcha request (1034)
/// sets `captcha`, and every later call stands down.
async fn fetch_optional<T: Transport>(
    transport: &T,
    url: &str,
    cookies: &Cookies,
    captcha: &AtomicBool,
) -> Option<Value> {
    if captcha.load(Ordering::Relaxed) {
        return None;
    }
    match exchange(transport, signed(Request::get(url, QUICK), cookies)).await {
        Ok((0, data)) if !data.is_null() => Some(data),
        Ok((1034, _)) => {
            captcha.store(true, Ordering::Relaxed);
            None
        }
        _ => None,
    }
}

/// The first of a source's URLs that answers, unless HoYoLAB asked for a captcha.
async fn fetch_first<T: Transport>(
    transport: &T,
    (key, urls): &(&'static str, Vec<String>),
    cookies: &Cookies,
    captcha: &AtomicBool,
) -> Option<(&'static str, Value)> {
    for url in urls {
        if let Some(data) = fetch_optional(transport, url, cookies, captcha).await {
            return Some((key, data));
        }
    }
    None
}

/// The game's endgame records, read side by side. Best effort: whatever fails is simply missing.
pub async fn fetch_endgame<T: Transport>(transport: &T, link: &GameLink, cookies: &Cookies) -> Map<String, Value> {
    let sources = endgame_urls(&link.preset_key, &link.region, &link.uid);
    let captcha = AtomicBool::new(false);
    let found = join_all(
        sources
            .iter()
            .map(|source| fetch_first(transport, source, cookies, &captcha)),
    )
    .await;
    found
        .into_iter()
        .flatten()
        .map(|(key, data)| (key.to_string(), data))
        .collect()
}

/// Today's check-in state from the first host that answers, best effort: None on any failure.
pub async fn fetch_checkin<T: Transport>(transport: &T, link: &GameLink, cookies: &Cookies) -> Option<Value> {
    let (_, hosts) = checkin_urls(&link.preset_key)?;
    for host in &hosts {
        let request = checkin_signed(Request::get(&host.info, QUICK), cookies, host);
        let Ok(response) = transport.send(request).await else {
            continue;
        };
        if !response.is_success() {
            continue;
        }
        let Some(body) = response.json() else { continue };
        if body["retcode"].as_i64() == Some(0) && body["data"].is_object() {
            return Some(body["data"].clone());
        }
    }
    None
}

/// The page's message when a game has no HoYoLAB link.
pub const NOT_LINKED: &str = "Link this game to a HoYoLAB account first.";
/// The page's message when there is no HoYoLAB sign-in.
pub const SIGN_IN_FIRST: &str = "Sign in to HoYoLAB first.";

/// A read held back while the captcha backoff lasts.
pub fn backing_off(preset: Option<&str>, until_ms: u64) -> ReadResult {
    ReadResult::new(
        false,
        Some(1034),
        Some(until_ms),
        preset,
        Value::Null,
        Some("HoYoLAB asked for a verification. Memoria is waiting before it asks again.".into()),
    )
}

/// Reads one linked game's live notes, its endgame records and today's check-in. The host enforces
/// [`MANUAL_GAP`] / [`AUTO_GAP`] and any running backoff before calling; a captcha answer comes back
/// with `backoff_until_ms` set [`BACKOFF`] ahead.
pub async fn read_notes<T: Transport>(transport: &T, link: &GameLink, cookies: &Cookies) -> ReadResult {
    let preset = Some(link.preset_key.as_str());
    let urls = note_urls(&link.preset_key, &link.region, &link.uid);
    if urls.is_empty() {
        return ReadResult::failed(preset, "This game has no live notes on HoYoLAB.");
    }
    let mut failure: Option<Failure> = None;
    for url in &urls {
        let (retcode, mut data) = match exchange(transport, signed(Request::get(url, SLOW), cookies)).await {
            Ok(answer) => answer,
            Err(error) => {
                Failure::keep(&mut failure, None, error);
                continue;
            }
        };
        match note_answer(retcode, &data) {
            NoteAnswer::Notes => {
                let (endgame, checkin) = join(
                    fetch_endgame(transport, link, cookies),
                    fetch_checkin(transport, link, cookies),
                )
                .await;
                if let Some(note) = data.as_object_mut() {
                    if !endgame.is_empty() {
                        note.insert("_endgame".into(), Value::Object(endgame));
                    }
                    if let Some(checkin) = checkin {
                        note.insert("_checkin".into(), checkin);
                    }
                }
                return ReadResult::new(true, Some(0), None, preset, data, None);
            }
            NoteAnswer::Captcha => {
                let until = now_ms().saturating_add(u64::try_from(BACKOFF.as_millis()).unwrap_or(u64::MAX));
                return ReadResult::new(
                    false,
                    Some(1034),
                    Some(until),
                    preset,
                    Value::Null,
                    Some(
                        "HoYoLAB asked for a verification. Open Battle Chronicle on HoYoLAB once, then try again."
                            .into(),
                    ),
                );
            }
            NoteAnswer::Final => {
                return ReadResult::new(
                    false,
                    Some(retcode),
                    None,
                    preset,
                    Value::Null,
                    Some(note_error(retcode)),
                );
            }
            NoteAnswer::Retry => Failure::keep(&mut failure, Some(retcode), note_error(retcode)),
        }
    }
    match failure {
        Some(Failure {
            retcode: Some(retcode),
            error,
        }) => ReadResult::new(false, Some(retcode), None, preset, Value::Null, Some(error)),
        Some(Failure { error, .. }) => ReadResult::failed(preset, &error),
        None => ReadResult::failed(preset, UNREACHABLE),
    }
}

// ---------------------------------------------------------------------------
// Check-in and redemption.
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ActionStatus {
    Claimed,
    Redeemed,
    Already,
    Captcha,
    Auth,
    Expired,
    Invalid,
    Cooldown,
    Failed,
}

/// The answer to a check-in claim or a code redemption, as the page reads it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActionAnswer {
    pub ok: bool,
    pub status: ActionStatus,
    pub retcode: Option<i64>,
    pub message: String,
}

impl ActionAnswer {
    fn new(ok: bool, status: ActionStatus, retcode: Option<i64>, message: &str) -> Self {
        Self {
            ok,
            status,
            retcode,
            message: message.into(),
        }
    }

    fn failed(message: &str) -> Self {
        Self::new(false, ActionStatus::Failed, None, message)
    }

    pub fn not_linked() -> Self {
        Self::failed(NOT_LINKED)
    }

    pub fn signed_out() -> Self {
        Self::new(false, ActionStatus::Auth, None, SIGN_IN_FIRST)
    }
}

/// Whether a check-in answer settles the claim, so no other host is asked: claimed (or a captcha),
/// already claimed, or a refused sign-in.
fn checkin_settled(retcode: i64) -> bool {
    matches!(retcode, 0 | -5003 | -100 | 10001)
}

pub fn checkin_answer(retcode: i64, data: &Value) -> ActionAnswer {
    match retcode {
        0 => {
            let gt = &data["gt_result"];
            let risky = data["is_risk"] == true
                || gt["is_risk"] == true
                || gt["risk_code"].as_i64().is_some_and(|code| code != 0);
            if risky {
                ActionAnswer::new(
                    false,
                    ActionStatus::Captcha,
                    Some(5001),
                    "HoYoLAB asked for verification. Open the check-in page to claim.",
                )
            } else {
                ActionAnswer::new(true, ActionStatus::Claimed, Some(0), "Claimed HoYoLAB daily check-in.")
            }
        }
        -5003 => ActionAnswer::new(
            true,
            ActionStatus::Already,
            Some(-5003),
            "Already checked in on HoYoLAB today.",
        ),
        -100 | 10001 => ActionAnswer::new(
            false,
            ActionStatus::Auth,
            Some(retcode),
            "HoYoLAB sign-in expired. Sign in again in Settings \u{2192} Accounts.",
        ),
        _ => ActionAnswer::new(
            false,
            ActionStatus::Failed,
            Some(retcode),
            &format!("HoYoLAB check-in failed (code {retcode})."),
        ),
    }
}

/// Claims today's HoYoLAB check-in for a linked game.
pub async fn claim_checkin<T: Transport>(transport: &T, link: &GameLink, cookies: &Cookies) -> ActionAnswer {
    let Some((act_id, hosts)) = checkin_urls(&link.preset_key) else {
        return ActionAnswer::failed("This game has no HoYoLAB check-in.");
    };
    let payload = json!({ "act_id": act_id }).to_string();
    // The next host is asked only when this one could not settle the claim. HoYoLAB keeps one claim a
    // day, so asking twice never claims twice.
    let mut failure: Option<Failure> = None;
    for host in &hosts {
        let request = checkin_signed(Request::post(&host.sign, payload.clone(), SLOW), cookies, host);
        match exchange(transport, request).await {
            Ok((retcode, data)) if checkin_settled(retcode) => return checkin_answer(retcode, &data),
            Ok((retcode, _)) => Failure::keep(&mut failure, Some(retcode), String::new()),
            Err(error) => Failure::keep(&mut failure, None, error),
        }
    }
    match failure {
        Some(Failure {
            retcode: Some(retcode), ..
        }) => checkin_answer(retcode, &Value::Null),
        Some(Failure { error, .. }) => ActionAnswer::failed(&error),
        None => ActionAnswer::failed("HoYoLAB check-in failed."),
    }
}

pub fn redeem_answer(retcode: i64) -> ActionAnswer {
    use ActionStatus::{Already, Auth, Cooldown, Expired, Failed, Invalid, Redeemed};
    let (ok, status, message) = match retcode {
        0 => (true, Redeemed, "Code redeemed! Check in-game mail."),
        -2017 | -2018 => (true, Already, "Already redeemed on this account."),
        -2001 => (false, Expired, "This code has expired."),
        -2003 => (false, Invalid, "Invalid redemption code."),
        -2016 => (
            false,
            Cooldown,
            "Cooldown active \u{2014} wait 5 seconds and try again.",
        ),
        -1071 | -100 | 10001 => (
            false,
            Auth,
            "Sign in to HoYoLAB again in Settings \u{2192} Accounts for 1-click claiming, or open the redeem page.",
        ),
        -2006 => (false, Expired, "Max redemptions reached for this code."),
        -2004 => (false, Failed, "Account level is too low to claim this code."),
        -1073 => (false, Failed, "No character found on that server."),
        _ => {
            return ActionAnswer::new(
                false,
                Failed,
                Some(retcode),
                &format!("Redemption failed (code {retcode})."),
            );
        }
    };
    ActionAnswer::new(ok, status, Some(retcode), message)
}

/// The redemption request for a code on a linked role, or None for a game without web redemption.
pub fn redeem_request(link: &GameLink, cookies: &Cookies, code: &str) -> Option<Request> {
    let (base, biz, site) = redeem_target(&link.preset_key)?;
    let url = format!(
        "{base}?uid={}&region={}&lang=en&cdkey={code}&game_biz={biz}&sLangKey=en-us",
        link.uid, link.region
    );
    Some(
        Request::get(url, SLOW)
            .header("user-agent", USER_AGENT)
            .secret("cookie", cookies.header())
            .header("origin", site)
            .header("referer", format!("{site}/"))
            .header("accept", "application/json, text/plain, */*"),
    )
}

/// Redeems a code on the linked game's account through HoYoverse's web redemption.
pub async fn redeem_code<T: Transport>(transport: &T, link: &GameLink, cookies: &Cookies, code: &str) -> ActionAnswer {
    let Some(code) = clean_code(code) else {
        return ActionAnswer::new(false, ActionStatus::Invalid, None, "Invalid redemption code.");
    };
    let Some(request) = redeem_request(link, cookies, code) else {
        return ActionAnswer::failed("This game has no HoYoverse code redemption.");
    };
    let answer = match transport.send(request).await {
        Ok(response) => read_answer(&response, "HoYoverse"),
        Err(_) => Err("HoYoverse could not be reached. Check your connection and try again.".into()),
    };
    match answer {
        Ok((retcode, _)) => redeem_answer(retcode),
        Err(error) => ActionAnswer::failed(&error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::testing::{Script, block_on};

    fn cookies() -> Cookies {
        Cookies::new("1", "tok", "mid").unwrap()
    }

    fn link(preset: &str, uid: &str, region: &str) -> GameLink {
        GameLink {
            preset_key: preset.into(),
            uid: uid.into(),
            region: region.into(),
        }
    }

    #[test]
    fn keeps_only_tracked_games_roles() {
        let data = json!({ "list": [
            { "game_biz": "hk4e_global", "game_uid": "700000001", "region": "os_euro", "nickname": "Traveler", "level": 60, "region_name": "Europe" },
            { "game_biz": "bh3_global", "game_uid": "1", "region": "x" },
            { "game_biz": "nap_global", "game_uid": "1500000001", "region": "prod_gf_eu" },
            { "game_biz": "hkrpg_global", "game_uid": "bad uid", "region": "prod_official_eur" },
        ]});
        let roles = sanitize_roles(&data);
        assert_eq!(roles.len(), 2);
        assert_eq!(roles[0].preset_key, "genshin");
        assert_eq!(roles[1].region, "prod_gf_eu");
    }

    #[test]
    fn duplicate_roles_are_kept_once() {
        let data = json!({ "list": [
            { "game_biz": "hkrpg_global", "game_uid": "700000001", "region": "prod_official_eur" },
            { "game_biz": "hkrpg_global", "game_uid": "700000001", "region": "prod_official_eur" },
            { "game_biz": "hk4e_global", "game_uid": "700000001", "region": "os_euro" },
        ]});
        let roles = sanitize_roles(&data);
        assert_eq!(
            roles.iter().map(|r| r.preset_key.as_str()).collect::<Vec<_>>(),
            ["hsr", "genshin"]
        );
        assert!(sanitize_roles(&Value::Null).is_empty());
        let many: Vec<Value> = (0..80)
            .map(|n| json!({ "game_biz": "hk4e_global", "game_uid": format!("7000000{n:02}"), "region": "os_euro" }))
            .collect();
        assert_eq!(sanitize_roles(&json!({ "list": many })).len(), 50);
    }

    #[test]
    fn record_cards_name_missing_roles() {
        let data = json!({ "list": [
            { "game_id": 6, "game_role_id": "800000001", "region": "prod_official_asia", "nickname": "Trailblazer", "level": 70, "region_name": "Asia" },
            { "game_id": 2, "game_role_id": 700000001u64, "region": "os_euro" },
            { "game_id": 1, "game_role_id": "10000001", "region": "overseas01" },
            { "game_id": 8, "game_role_id": "bad id", "region": "prod_gf_eu" },
            { "game_id": 6, "game_role_id": "800000001", "region": "prod_official_asia" },
        ]});
        let roles = sanitize_card_roles(&data);
        assert_eq!(roles.len(), 2);
        assert_eq!(
            serde_json::to_value(&roles[0]).unwrap(),
            json!({
                "presetKey": "hsr",
                "uid": "800000001",
                "region": "prod_official_asia",
                "nickname": "Trailblazer",
                "level": 70,
                "regionName": "Asia",
            })
        );
        assert_eq!(
            (roles[1].uid.as_str(), roles[1].preset_key.as_str()),
            ("700000001", "genshin")
        );
        assert_eq!(roles[1].nickname, None);
        assert_eq!(preset_for_card_game(8), Some("zzz"));
        assert_eq!(preset_for_card_game(1), None);
    }

    #[test]
    fn note_urls_try_the_sg_gateway_first() {
        let role = "server=prod_official_eur&role_id=700000001";
        assert_eq!(
            note_urls("hsr", "prod_official_eur", "700000001"),
            [
                format!("https://sg-public-api.hoyolab.com/event/game_record/hkrpg/api/note?{role}"),
                format!("https://bbs-api-os.hoyolab.com/game_record/hkrpg/api/note?{role}"),
            ]
        );
        let role = "server=os_euro&role_id=700000001";
        assert_eq!(
            note_urls("genshin", "os_euro", "700000001"),
            [
                format!("https://sg-public-api.hoyolab.com/event/game_record/genshin/api/dailyNote?{role}"),
                format!("https://bbs-api-os.hoyolab.com/game_record/genshin/api/dailyNote?{role}"),
            ]
        );
        assert_eq!(
            note_urls("zzz", "prod_gf_eu", "1500000001"),
            [
                "https://sg-act-nap-api.hoyolab.com/event/game_record_zzz/api/zzz/note?server=prod_gf_eu&role_id=1500000001"
            ]
        );
        assert!(note_urls("wuwa", "x", "1").is_empty());
    }

    #[test]
    fn note_answers_decide_whether_to_fall_back() {
        assert_eq!(note_answer(0, &json!({ "current_stamina": 120 })), NoteAnswer::Notes);
        // An empty answer is worth asking the other gateway about.
        assert_eq!(note_answer(0, &Value::Null), NoteAnswer::Retry);
        assert_eq!(note_answer(1034, &Value::Null), NoteAnswer::Captcha);
        for code in [-100, 10001, 10102] {
            assert_eq!(note_answer(code, &Value::Null), NoteAnswer::Final, "{code}");
        }
        for code in [-10001, -1, 10101, -10002] {
            assert_eq!(note_answer(code, &Value::Null), NoteAnswer::Retry, "{code}");
        }
        assert!(note_error(10102).contains("private"));
        assert!(note_error(-100).contains("Sign in again"));
        assert!(note_error(-10001).contains("-10001"));
    }

    #[test]
    fn the_most_telling_failure_is_kept() {
        let mut slot = None;
        Failure::keep(&mut slot, None, "offline".into());
        Failure::keep(&mut slot, Some(-10001), "gateway".into());
        assert_eq!(slot.as_ref().unwrap().retcode, Some(-10001));
        Failure::keep(&mut slot, None, "offline again".into());
        assert_eq!(slot.as_ref().unwrap().error, "gateway");
        Failure::keep(&mut slot, Some(-1), "other".into());
        assert_eq!(slot.as_ref().unwrap().retcode, Some(-1));
        // Ties keep the first: the primary gateway's answer.
        Failure::keep(&mut slot, Some(10101), "later".into());
        assert_eq!(slot.as_ref().unwrap().error, "other");

        let mut empty = None;
        Failure::keep(&mut empty, Some(0), "no notes".into());
        assert_eq!(
            empty,
            Some(Failure {
                retcode: None,
                error: "no notes".into()
            })
        );
        Failure::keep(&mut empty, Some(-10001), "gateway".into());
        assert_eq!(empty.unwrap().retcode, Some(-10001));
    }

    #[test]
    fn endgame_urls_follow_the_game() {
        let genshin = endgame_urls("genshin", "os_euro", "700000001");
        let keys: Vec<&str> = genshin.iter().map(|(key, _)| *key).collect();
        assert_eq!(keys, ["spiralAbyss", "roleCombat", "hardChallenge"]);
        let role = "server=os_euro&role_id=700000001";
        let sg = "https://sg-public-api.hoyolab.com/event/game_record/genshin/api";
        let bbs = "https://bbs-api-os.hoyolab.com/game_record/genshin/api";
        assert_eq!(
            genshin[0].1,
            [
                format!("{sg}/spiralAbyss?{role}&schedule_type=1"),
                format!("{bbs}/spiralAbyss?{role}&schedule_type=1")
            ]
        );
        assert_eq!(
            genshin[1].1,
            [
                format!("{sg}/role_combat?{role}&need_detail=false"),
                format!("{bbs}/role_combat?{role}&need_detail=false")
            ]
        );
        assert_eq!(
            genshin[2].1,
            [
                format!("{sg}/hard_challenge?{role}&need_detail=false"),
                format!("{bbs}/hard_challenge?{role}&need_detail=false"),
            ]
        );

        let sg = "https://sg-public-api.hoyolab.com/event/game_record/hkrpg/api";
        let bbs = "https://bbs-api-os.hoyolab.com/game_record/hkrpg/api";
        let tail = "?server=prod_official_eur&role_id=700000001&schedule_type=1&need_all=true";
        assert_eq!(
            endgame_urls("hsr", "prod_official_eur", "700000001"),
            [
                (
                    "moc",
                    vec![format!("{sg}/challenge{tail}"), format!("{bbs}/challenge{tail}")]
                ),
                (
                    "pf",
                    vec![
                        format!("{sg}/challenge_story{tail}"),
                        format!("{bbs}/challenge_story{tail}")
                    ]
                ),
                (
                    "as",
                    vec![
                        format!("{sg}/challenge_boss{tail}"),
                        format!("{bbs}/challenge_boss{tail}")
                    ]
                ),
            ]
        );

        let nap = "https://sg-act-nap-api.hoyolab.com/event/game_record_zzz/api/zzz";
        let role = "server=prod_gf_eu&role_id=1500000001";
        assert_eq!(
            endgame_urls("zzz", "prod_gf_eu", "1500000001"),
            [
                ("shiyu", vec![format!("{nap}/hadal_info_v2?{role}&schedule_type=1")]),
                (
                    "deadlyAssault",
                    vec![format!(
                        "{nap}/hadal_mem_detail_v2?{role}&schedule_type=1&uid=1500000001"
                    )]
                ),
            ]
        );
        assert!(endgame_urls("wuwa", "x", "1").is_empty());
    }

    #[test]
    fn headers_match_the_web_client() {
        let request = signed(Request::get("https://x", SLOW), &cookies());
        for name in [
            "ds",
            "x-rpc-app_version",
            "x-rpc-client_type",
            "x-rpc-language",
            "x-rpc-lang",
            "origin",
            "referer",
            "accept",
            "cookie",
        ] {
            assert!(request.header_value(name).is_some(), "{name}");
        }
        assert_eq!(request.header_value("x-rpc-language"), Some("en-us"));
        assert_eq!(request.header_value("x-rpc-lang"), Some("en-us"));
        assert_eq!(request.header_value("x-rpc-app_version"), Some("1.5.0"));
        assert_eq!(request.header_value("x-rpc-client_type"), Some("5"));
        assert_eq!(
            request.header_value("cookie"),
            Some("ltuid_v2=1; ltoken_v2=tok; ltmid_v2=mid")
        );
    }

    #[test]
    fn cookie_header_is_sensitive() {
        let request = signed(Request::get("https://x", SLOW), &cookies());
        assert!(request.is_sensitive("cookie"));
        let shown = format!("{request:?}");
        assert!(shown.contains("Sensitive") && !shown.contains("tok;"), "{shown}");
    }

    #[test]
    fn checkin_and_redeem_follow_the_game() {
        let (act, hosts) = checkin_urls("zzz").unwrap();
        assert_eq!(act, "e202406031448091");
        assert_eq!(
            hosts,
            [CheckinHost {
                info: "https://sg-act-nap-api.hoyolab.com/event/luna/zzz/os/info?lang=en-us&act_id=e202406031448091"
                    .into(),
                sign: "https://sg-act-nap-api.hoyolab.com/event/luna/zzz/os/sign?lang=en-us".into(),
                sign_game: Some("zzz"),
            }]
        );
        let (act, hosts) = checkin_urls("genshin").unwrap();
        assert_eq!(act, "e202102251931481");
        assert_eq!(hosts.len(), 1);
        assert_eq!(hosts[0].sign_game, None);

        // Star Rail: its own luna/hkrpg/os host first, the shared luna/os second.
        let (act, hosts) = checkin_urls("hsr").unwrap();
        assert_eq!(act, "e202303301540311");
        assert_eq!(
            hosts,
            [
                CheckinHost {
                    info:
                        "https://sg-public-api.hoyolab.com/event/luna/hkrpg/os/info?lang=en-us&act_id=e202303301540311"
                            .into(),
                    sign: "https://sg-public-api.hoyolab.com/event/luna/hkrpg/os/sign?lang=en-us".into(),
                    sign_game: Some("hkrpg"),
                },
                CheckinHost {
                    info: "https://sg-public-api.hoyolab.com/event/luna/os/info?lang=en-us&act_id=e202303301540311"
                        .into(),
                    sign: "https://sg-public-api.hoyolab.com/event/luna/os/sign?lang=en-us".into(),
                    sign_game: None,
                },
            ]
        );
        let get = || Request::get("https://x", SLOW);
        assert_eq!(
            checkin_signed(get(), &cookies(), &hosts[0]).header_value("x-rpc-signgame"),
            Some("hkrpg")
        );
        assert_eq!(
            checkin_signed(get(), &cookies(), &hosts[1]).header_value("x-rpc-signgame"),
            None
        );
        assert!(checkin_urls("wuwa").is_none());
        // Only a claim, an earlier claim or a refused sign-in stops the fallback.
        for code in [0, -5003, -100, 10001] {
            assert!(checkin_settled(code), "{code}");
        }
        for code in [-10001, -1, -500012] {
            assert!(!checkin_settled(code), "{code}");
        }
        assert_eq!(redeem_target("hsr").unwrap().1, "hkrpg_global");
        assert!(redeem_target("wuwa").is_none());
    }

    #[test]
    fn codes_are_checked_before_sending() {
        assert_eq!(clean_code("  GENSHINGIFT "), Some("GENSHINGIFT"));
        assert_eq!(clean_code("ab_c-1"), Some("ab_c-1"));
        assert!(clean_code("").is_none());
        assert!(clean_code("a&b=c").is_none());
        assert!(clean_code("a b").is_none());
        assert!(clean_code(&"A".repeat(81)).is_none());
    }

    #[test]
    fn answers_map_retcodes() {
        assert_eq!(redeem_answer(0).status, ActionStatus::Redeemed);
        assert!(redeem_answer(-2017).ok);
        assert_eq!(redeem_answer(-2001).status, ActionStatus::Expired);
        assert_eq!(redeem_answer(-1071).status, ActionStatus::Auth);
        assert_eq!(redeem_answer(-9).status, ActionStatus::Failed);
        assert_eq!(
            checkin_answer(0, &json!({ "is_risk": false })).status,
            ActionStatus::Claimed
        );
        assert_eq!(
            checkin_answer(0, &json!({ "gt_result": { "risk_code": 375 } })).status,
            ActionStatus::Captcha
        );
        assert_eq!(checkin_answer(-5003, &Value::Null).status, ActionStatus::Already);
        assert_eq!(checkin_answer(-100, &Value::Null).status, ActionStatus::Auth);
        assert_eq!(
            serde_json::to_value(redeem_answer(-2003)).unwrap(),
            json!({ "ok": false, "status": "invalid", "retcode": -2003, "message": "Invalid redemption code." })
        );
    }

    #[test]
    fn notes_fall_back_to_the_bbs_gateway_and_gather_endgame_and_checkin() {
        let script = Script::default()
            .on(
                "sg-public-api.hoyolab.com/event/game_record/hkrpg/api/note",
                200,
                json!({ "retcode": -10001 }),
            )
            .on(
                "bbs-api-os.hoyolab.com/game_record/hkrpg/api/note",
                200,
                json!({ "retcode": 0, "data": { "current_stamina": 120 } }),
            )
            .on("challenge_story", 200, json!({ "retcode": 1034 }))
            .on(
                "/challenge?",
                200,
                json!({ "retcode": 0, "data": { "max_floor": "12" } }),
            )
            .on("challenge_boss", 500, json!({}))
            .on("luna/hkrpg/os/info", 200, json!({ "retcode": -1 }))
            .on(
                "luna/os/info",
                200,
                json!({ "retcode": 0, "data": { "is_sign": true } }),
            );
        let found = block_on(read_notes(
            &script,
            &link("hsr", "700000001", "prod_official_eur"),
            &cookies(),
        ));
        assert!(found.ok, "{found:?}");
        assert_eq!(found.raw["current_stamina"], 120);
        assert_eq!(found.raw["_endgame"]["moc"]["max_floor"], "12");
        assert!(found.raw["_endgame"].get("pf").is_none());
        assert_eq!(found.raw["_checkin"]["is_sign"], true);
        assert!(
            script
                .sent
                .lock()
                .unwrap()
                .iter()
                .all(|request| request.is_sensitive("cookie"))
        );
    }

    #[test]
    fn notes_stop_on_a_captcha_or_a_refusal() {
        let link = link("genshin", "700000001", "os_euro");
        let captcha = Script::default().on("dailyNote", 200, json!({ "retcode": 1034 }));
        let found = block_on(read_notes(&captcha, &link, &cookies()));
        assert_eq!((found.ok, found.retcode), (false, Some(1034)));
        assert!(found.backoff_until_ms.unwrap() > now_ms() + 7_000_000);
        assert_eq!(captcha.urls().len(), 1);

        let private = Script::default().on("dailyNote", 200, json!({ "retcode": 10102 }));
        let found = block_on(read_notes(&private, &link, &cookies()));
        assert_eq!(found.retcode, Some(10102));
        assert!(found.error.unwrap().contains("private"));

        let offline = Script::default().offline("dailyNote");
        let found = block_on(read_notes(&offline, &link, &cookies()));
        assert_eq!((found.retcode, found.error.as_deref()), (None, Some(UNREACHABLE)));
        assert_eq!(offline.urls().len(), 2);

        let gateway = Script::default().offline("sg-public").on("bbs-api-os", 502, json!({}));
        let found = block_on(read_notes(&gateway, &link, &cookies()));
        assert_eq!(found.error.as_deref(), Some(UNREACHABLE));
        let held = backing_off(Some("genshin"), 5);
        assert_eq!((held.retcode, held.backoff_until_ms), (Some(1034), Some(5)));
    }

    #[test]
    fn roles_fall_back_to_record_cards() {
        let script = Script::default()
            .on("getUserGameRolesByCookie", 200, json!({ "retcode": -100 }))
            .on(
                "getUserGameRolesByLtoken",
                200,
                json!({ "retcode": 0, "data": { "list": [] } }),
            )
            .on(
                "getGameRecordCard?uid=1",
                200,
                json!({ "retcode": 0, "data": { "list": [
                { "game_id": 8, "game_role_id": "1500000001", "region": "prod_gf_eu" }
            ] } }),
            );
        let roles = block_on(fetch_roles(&script, &cookies())).unwrap();
        assert_eq!(roles.iter().map(|r| r.preset_key.as_str()).collect::<Vec<_>>(), ["zzz"]);
        assert_eq!(script.urls().len(), 3);

        let refused = Script::default().on("hoyolab.com", 200, json!({ "retcode": 10001 }));
        assert_eq!(block_on(fetch_roles(&refused, &cookies())).unwrap_err(), REFUSED);
        let empty = Script::default().on("hoyolab.com", 200, json!({ "retcode": 0, "data": {} }));
        assert!(block_on(fetch_roles(&empty, &cookies())).unwrap().is_empty());
    }

    #[test]
    fn checkin_claims_fall_back_until_settled() {
        let script = Script::default()
            .on("luna/hkrpg/os/sign", 200, json!({ "retcode": -10001 }))
            .on("luna/os/sign", 200, json!({ "retcode": -5003 }));
        let answer = block_on(claim_checkin(&script, &link("hsr", "1", "x"), &cookies()));
        assert_eq!(answer.status, ActionStatus::Already);
        let sent = script.sent.lock().unwrap();
        assert_eq!(sent[0].body.as_deref(), Some(r#"{"act_id":"e202303301540311"}"#));
        assert_eq!(sent[0].header_value("x-rpc-signgame"), Some("hkrpg"));
        assert_eq!(sent[0].header_value("content-type"), Some("application/json"));
        drop(sent);

        let unsettled = Script::default().on("sol/sign", 200, json!({ "retcode": -1 }));
        let answer = block_on(claim_checkin(&unsettled, &link("genshin", "1", "x"), &cookies()));
        assert_eq!((answer.status, answer.retcode), (ActionStatus::Failed, Some(-1)));
        assert_eq!(
            block_on(claim_checkin(&unsettled, &link("wuwa", "1", "x"), &cookies())).status,
            ActionStatus::Failed
        );
    }

    #[test]
    fn codes_are_redeemed_on_the_linked_role() {
        let script = Script::default().on("webExchangeCdkey", 200, json!({ "retcode": -2017 }));
        let link = link("zzz", "1500000001", "prod_gf_eu");
        let answer = block_on(redeem_code(&script, &link, &cookies(), " ZZZGIFT "));
        assert_eq!(answer.status, ActionStatus::Already);
        let sent = script.sent.lock().unwrap();
        assert_eq!(
            sent[0].url,
            "https://public-operation-nap.hoyoverse.com/common/apicdkey/api/webExchangeCdkey?uid=1500000001&region=prod_gf_eu&lang=en&cdkey=ZZZGIFT&game_biz=nap_global&sLangKey=en-us"
        );
        assert_eq!(sent[0].header_value("origin"), Some("https://zenless.hoyoverse.com"));
        drop(sent);
        assert_eq!(
            block_on(redeem_code(&script, &link, &cookies(), "a b")).status,
            ActionStatus::Invalid
        );
        let offline = Script::default();
        assert!(
            block_on(redeem_code(&offline, &link, &cookies(), "X"))
                .message
                .contains("HoYoverse could not be reached")
        );
    }
}
