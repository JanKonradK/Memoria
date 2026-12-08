//! Wish, warp, signal and convene history, read the way the game's own history page reads it.
//!
//! The game writes the address of its history page, with a short-lived `authkey`, into its web cache
//! when the player opens that page. The host reads those files (see [`log_candidates`]) and hands
//! their bytes to [`extract_last_gacha_url`]; [`fetch`] then asks the official history API for each
//! banner and returns only the pulls. The address itself is never returned or printed.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use url::Url;

use crate::http::{Request, Transport};

pub const GAMES: [&str; 4] = ["genshin", "hsr", "zzz", "wuwa"];

pub const PAGE_SIZE: usize = 20;
pub const MAX_PAGES: u32 = 50;
/// The wait between two pages, so the history service is not hammered.
pub const PAGE_DELAY: Duration = Duration::from_millis(350);
/// How much of a log's end the host reads.
pub const MAX_LOG_BYTES: u64 = 32 * 1024 * 1024;
/// How much of a web cache's end the host reads.
pub const MAX_CACHE_BYTES: u64 = 256 * 1024 * 1024;
const TIMEOUT: Duration = Duration::from_secs(15);
const WUWA_HOST: &str = "aki-gm-resources-oversea.aki-game.net";
const WUWA_API: &str = "https://gmserver-api.aki-game2.net/gacha/record/query";

fn history_name(game: &str) -> &'static str {
    match game {
        "genshin" => "wish history",
        "hsr" => "warp history",
        "zzz" => "signal search history",
        _ => "convene history",
    }
}

/// The page's message when no history address was found.
pub fn open_first(game: &str) -> String {
    format!("Open your {} in the game first, then scan again.", history_name(game))
}

fn expired(game: &str) -> String {
    format!(
        "The game's history link has expired. Open your {} in the game again, then scan again.",
        history_name(game)
    )
}

fn unreachable_error() -> String {
    "The game's history service could not be reached. Check your connection and try again.".into()
}

// ---------------------------------------------------------------------------
// Finding the history address.
// ---------------------------------------------------------------------------

/// The game folder's `<Name>_Data` markers, per game.
pub fn data_markers(game: &str) -> &'static [&'static str] {
    match game {
        "genshin" => &["GenshinImpact_Data", "YuanShen_Data"],
        "hsr" => &["StarRail_Data"],
        "zzz" => &["ZenlessZoneZero_Data"],
        _ => &[],
    }
}

/// The game's `*_Data` folder, from the last line of its Unity log that names one.
pub fn extract_game_data_dir(log: &str, game: &str) -> Option<PathBuf> {
    let markers = data_markers(game);
    for line in log.lines().rev() {
        for marker in markers {
            let Some(at) = line.find(marker) else { continue };
            let bytes = line.as_bytes();
            // The last drive letter ("C:/" or "C:\") before the marker starts the path.
            let start = (0..at.saturating_sub(2)).rev().find(|&i| {
                bytes[i].is_ascii_alphabetic()
                    && bytes[i + 1] == b':'
                    && (bytes[i + 2] == b'/' || bytes[i + 2] == b'\\')
                    && (i == 0 || !bytes[i - 1].is_ascii_alphanumeric())
            });
            if let Some(start) = start {
                return Some(PathBuf::from(&line[start..at + marker.len()]));
            }
        }
    }
    None
}

/// `2.31.0.0` gives `[2, 31, 0, 0]`. Anything that is not dotted numbers gives None.
pub fn parse_semver_version(name: &str) -> Option<Vec<u32>> {
    let parts: Option<Vec<u32>> = name.split('.').map(|part| part.parse().ok()).collect();
    parts.filter(|parts| parts.len() >= 2)
}

/// The Unity logs that name a HoYoverse game's folder, under `%USERPROFILE%\AppData\LocalLow`, the
/// previous run's log after each. The host keeps the ones that exist.
pub fn log_candidates(game: &str, local_low: &Path) -> Vec<PathBuf> {
    let pairs: &[(&str, &str)] = match game {
        "genshin" => &[
            ("miHoYo/Genshin Impact", "output_log.txt"),
            ("miHoYo/原神", "output_log.txt"),
        ],
        "hsr" => &[
            ("Cognosphere/Star Rail", "Player.log"),
            ("miHoYo/崩坏：星穹铁道", "Player.log"),
        ],
        "zzz" => &[
            ("miHoYo/ZenlessZoneZero", "Player.log"),
            ("miHoYo/绝区零", "Player.log"),
        ],
        _ => &[],
    };
    pairs
        .iter()
        .flat_map(|(dir, file)| {
            let dir = local_low.join(dir);
            let prev = match file.strip_suffix(".log") {
                Some(stem) => format!("{stem}-prev.log"),
                None => format!("{file}.last"),
            };
            [dir.join(file), dir.join(prev)]
        })
        .collect()
}

/// A web cache version folder's `data_2` file, where the history address lands.
pub fn cache_data_file(version_dir: &Path) -> PathBuf {
    version_dir.join("Cache").join("Cache_Data").join("data_2")
}

/// The logs under a Wuthering Waves install that carry its convene address.
pub fn wuwa_log_candidates(root: &Path) -> Vec<PathBuf> {
    vec![
        root.join("Client/Saved/Logs/Client.log"),
        root.join("Wuthering Waves Game/Client/Saved/Logs/Client.log"),
        root.join("Client/Binaries/Win64/ThirdParty/KrPcSdk_Global/KRSDKRes/KRSDKWebView/debug.log"),
    ]
}

/// Where Wuthering Waves installs by default, on drives C to H. The host keeps the ones that exist.
pub fn wuwa_default_roots() -> Vec<PathBuf> {
    let relative = [
        r"Wuthering Waves\Wuthering Waves Game",
        r"Program Files\Wuthering Waves\Wuthering Waves Game",
        r"Program Files\Epic Games\WutheringWavesj3oFh\Wuthering Waves Game",
        r"Program Files\Epic Games\WutheringWavesj3oFh",
        r"Epic Games\WutheringWavesj3oFh\Wuthering Waves Game",
        r"Games\Wuthering Waves\Wuthering Waves Game",
    ];
    ('C'..='H')
        .flat_map(|drive| {
            relative
                .iter()
                .map(move |rel| PathBuf::from(format!(r"{drive}:\{rel}")))
        })
        .collect()
}

fn is_url_byte(b: u8) -> bool {
    b.is_ascii_graphic() && !matches!(b, b'"' | b'\'' | b'<' | b'>' | b'\\' | b'^' | b'`' | b'{' | b'}' | b'|')
}

fn url_pairs(query: &str) -> Vec<(String, String)> {
    Url::parse(&format!("https://q.invalid/?{query}"))
        .map(|url| {
            url.query_pairs()
                .map(|(k, v)| (k.into_owned(), v.into_owned()))
                .collect()
        })
        .unwrap_or_default()
}

fn query_value(query: &str, key: &str) -> Option<String> {
    url_pairs(query).into_iter().find(|(k, _)| k == key).map(|(_, v)| v)
}

fn hoyo_host(host: &str) -> bool {
    ["hoyoverse.com", "mihoyo.com"]
        .iter()
        .any(|allowed| host == *allowed || host.ends_with(&format!(".{allowed}")))
}

/// The cleaned address of a history page, or None when it is not one for this game.
fn accept_url(candidate: &str, game: &str) -> Option<String> {
    let url = Url::parse(candidate).ok()?;
    if url.scheme() != "https" || !url.username().is_empty() || url.password().is_some() || url.port().is_some() {
        return None;
    }
    let host = url.host_str()?.to_ascii_lowercase();
    if game == "wuwa" {
        if host != WUWA_HOST {
            return None;
        }
        let params = url.fragment()?.split_once('?')?.1;
        let has = |key: &str| query_value(params, key).is_some_and(|v| !v.is_empty());
        return (has("player_id") && has("record_id") && has("svr_id") && has("resources_id"))
            .then(|| format!("https://{host}{}#{}", url.path(), url.fragment().unwrap_or("")));
    }
    if !hoyo_host(&host) {
        return None;
    }
    let query = url.query()?;
    query_value(query, "authkey").filter(|v| !v.is_empty())?;
    let marker = match game {
        "genshin" => "hk4e",
        "hsr" => "hkrpg",
        "zzz" => "nap",
        _ => return None,
    };
    let biz_matches = query_value(query, "game_biz").is_some_and(|biz| biz.starts_with(marker));
    if !biz_matches && !host.contains(marker) && !url.path().contains(marker) {
        return None;
    }
    let is_gacha = query_value(query, "auth_appid").as_deref() == Some("webview_gacha")
        || url.path().to_ascii_lowercase().contains("gacha");
    if !is_gacha {
        return None;
    }
    // Only the query matters; the request goes to the fixed history API.
    Some(format!("https://{host}{}?{query}", url.path()))
}

/// The LAST history address for `game` in a web cache or log. Plain HTTP and hosts other than the
/// game's own are ignored.
pub fn extract_last_gacha_url(bytes: &[u8], game: &str) -> Option<String> {
    const NEEDLE: &[u8] = b"https://";
    let mut found = None;
    let mut index = 0;
    while index + NEEDLE.len() <= bytes.len() {
        let Some(offset) = bytes[index..].windows(NEEDLE.len()).position(|w| w == NEEDLE) else {
            break;
        };
        let start = index + offset;
        let end = bytes[start..]
            .iter()
            .position(|b| !is_url_byte(*b))
            .map_or(bytes.len(), |len| start + len);
        if end - start <= 8192
            && let Ok(candidate) = std::str::from_utf8(&bytes[start..end])
            && let Some(url) = accept_url(candidate, game)
        {
            found = Some(url);
        }
        index = start + NEEDLE.len();
    }
    found
}

// ---------------------------------------------------------------------------
// Pulls and pity tracks.
// ---------------------------------------------------------------------------

/// One pull, as the history API listed it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RawGachaPull {
    pub id: String,
    /// The game server's wall clock ("2026-11-21 12:34:56").
    pub time: String,
    pub name: String,
    /// Star rank, 3–5. ZZZ's S/A/B (4/3/2 in its API) are normalised to 5/4/3.
    pub rank: Option<u8>,
    pub gacha_type: String,
    pub item_type: Option<String>,
}

/// Every pull the history API listed for one account.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GachaHistory {
    pub preset_key: String,
    pub uid: Option<String>,
    pub pulls: Vec<RawGachaPull>,
}

/// The pity track each banner code spends, per game.
pub const BANNER_TRACKS: [(&str, &[(&str, &str)]); 4] = [
    (
        "genshin",
        &[
            ("301", "character"),
            ("400", "character"),
            ("302", "weapon"),
            ("200", "standard"),
        ],
    ),
    ("hsr", &[("11", "character"), ("12", "weapon"), ("1", "standard")]),
    (
        "zzz",
        &[
            ("2001", "character"),
            ("2", "character"),
            ("3001", "weapon"),
            ("3", "weapon"),
            ("5001", "bangboo"),
            ("5", "bangboo"),
            ("1001", "standard"),
            ("1", "standard"),
        ],
    ),
    (
        "wuwa",
        &[
            ("1", "character"),
            ("2", "weapon"),
            ("3", "standard"),
            ("4", "standard"),
        ],
    ),
];

/// The permanent 5★s each game's limited banners can lose a 50/50 to.
const STANDARD_FIVE_STARS: [(&str, &[&str]); 4] = [
    (
        "genshin",
        &[
            "diluc",
            "jean",
            "mona",
            "qiqi",
            "keqing",
            "tighnari",
            "dehya",
            "yumemizuki mizuki",
        ],
    ),
    (
        "hsr",
        &["himeko", "welt", "bronya", "gepard", "clara", "yanqing", "bailu"],
    ),
    ("zzz", &["grace", "koleda", "lycaon", "nekomata", "rina", "soldier 11"]),
    ("wuwa", &["calcharo", "encore", "jianxin", "lingyang", "verina"]),
];

/// The pity track a banner code spends, or None for a code Memoria does not know: guessing which
/// pity a new banner type spends would quietly corrupt the count the player relies on.
pub fn gacha_track_for(preset_key: &str, gacha_type: &str) -> Option<&'static str> {
    let code = gacha_type.trim();
    BANNER_TRACKS
        .iter()
        .find(|(key, _)| *key == preset_key)
        .and_then(|(_, tracks)| tracks.iter().find(|(banner, _)| *banner == code))
        .map(|(_, track)| *track)
}

pub fn is_standard_five_star(preset_key: &str, name: &str) -> bool {
    let name = name.trim().to_lowercase();
    STANDARD_FIVE_STARS
        .iter()
        .any(|(key, names)| *key == preset_key && names.contains(&name.as_str()))
}

/// The banner codes a scan reads, per HoYoverse game.
pub fn banners(game: &str) -> &'static [&'static str] {
    match game {
        "genshin" => &["301", "302", "200", "500"],
        "hsr" => &["11", "12", "1", "2"],
        "zzz" => &["2001", "3001", "5001", "1001"],
        _ => &[],
    }
}

fn hoyo_endpoint(game: &str, china: bool) -> &'static str {
    match (game, china) {
        ("genshin", false) => "https://public-operation-hk4e-sg.hoyoverse.com/gacha_info/api/getGachaLog",
        ("genshin", true) => "https://public-operation-hk4e.mihoyo.com/gacha_info/api/getGachaLog",
        ("hsr", false) => "https://public-operation-hkrpg-sg.hoyoverse.com/common/gacha_record/api/getGachaLog",
        ("hsr", true) => "https://public-operation-hkrpg.mihoyo.com/common/gacha_record/api/getGachaLog",
        ("zzz", false) => "https://public-operation-nap-sg.hoyoverse.com/common/gacha_record/api/getGachaLog",
        _ => "https://public-operation-nap.mihoyo.com/common/gacha_record/api/getGachaLog",
    }
}

/// One banner page's request address: the fixed history API, with the found address's query minus
/// its paging and banner keys.
pub fn page_url(game: &str, source: &Url, banner: &str, page: u32, end_id: &str) -> Option<Url> {
    const DROPPED: [&str; 12] = [
        "gacha_type",
        "real_gacha_type",
        "page",
        "size",
        "end_id",
        "begin_id",
        "gacha_id",
        "default_gacha_type",
        "init_type",
        "decide_item_id_list",
        "version_switch",
        "lang",
    ];
    let china = source.host_str().is_some_and(|h| h.ends_with("mihoyo.com"));
    let mut url = Url::parse(hoyo_endpoint(game, china)).ok()?;
    {
        let mut query = url.query_pairs_mut();
        for (key, value) in source.query_pairs() {
            if !DROPPED.contains(&&*key) {
                query.append_pair(&key, &value);
            }
        }
        query
            .append_pair("lang", "en")
            .append_pair("size", &PAGE_SIZE.to_string())
            .append_pair("page", &page.to_string())
            .append_pair("end_id", end_id)
            .append_pair("gacha_type", banner);
        if game == "zzz" {
            query.append_pair("real_gacha_type", banner);
        }
    }
    Some(url)
}

/// One pull from a HoYoverse history item, or None when it lacks an id, a time or a name.
pub fn pull(game: &str, item: &Value, fallback_type: &str) -> Option<RawGachaPull> {
    let text = |key: &str| item[key].as_str().map(|s| s.chars().take(80).collect::<String>());
    let raw_rank = text("rank_type")
        .and_then(|r| r.parse::<u8>().ok())
        .or_else(|| item["rank_type"].as_u64().and_then(|r| u8::try_from(r).ok()));
    let rank = if game == "zzz" {
        raw_rank.map(|r| r.saturating_add(1))
    } else {
        raw_rank
    };
    Some(RawGachaPull {
        id: text("id")?,
        time: text("time")?,
        name: text("name")?,
        rank,
        gacha_type: text("gacha_type")
            .or_else(|| text("real_gacha_type"))
            .unwrap_or_else(|| fallback_type.to_string()),
        item_type: text("item_type"),
    })
}

/// One page of a HoYoverse banner: its items, or the page's message for a refusal.
fn hoyo_page<'a>(game: &str, body: &'a Value) -> Result<&'a [Value], String> {
    match body["retcode"].as_i64() {
        Some(0) => Ok(body["data"]["list"].as_array().map_or(&[][..], Vec::as_slice)),
        Some(-101) => Err(expired(game)),
        Some(-100 | -110) => Err(open_first(game)),
        Some(code) => Err(format!("The game's history service refused the scan (code {code}).")),
        None => Err(unreachable_error()),
    }
}

/// Convene records from one pool's answer. They carry no id: pulls in one ten-pull share a time, so
/// the id counts them within that time, which stays stable as more arrive.
pub fn wuwa_pulls(pool: u32, body: &Value) -> Result<Vec<RawGachaPull>, String> {
    if body["code"].as_i64() != Some(0) {
        return Err(expired("wuwa"));
    }
    let mut pulls = Vec::new();
    let mut previous_time = String::new();
    let mut same_time = 0u32;
    for item in body["data"]
        .as_array()
        .into_iter()
        .flatten()
        .take(MAX_PAGES as usize * PAGE_SIZE)
    {
        let time = item["time"].as_str().unwrap_or("").chars().take(40).collect::<String>();
        same_time = if time == previous_time { same_time + 1 } else { 0 };
        previous_time.clone_from(&time);
        let Some(name) = item["name"].as_str() else { continue };
        pulls.push(RawGachaPull {
            id: format!("wuwa-{pool}-{}-{same_time}", time.replace([' ', ':', '-'], "")),
            time,
            name: name.chars().take(80).collect(),
            rank: item["qualityLevel"].as_u64().and_then(|r| u8::try_from(r).ok()),
            gacha_type: pool.to_string(),
            item_type: item["resourceType"].as_str().map(str::to_string),
        });
    }
    Ok(pulls)
}

/// Hears how a scan is going, page by page. `()` ignores it.
pub trait GachaSink {
    /// One page (or WuWa pool) was read: its banner code, its number and the pulls found so far.
    fn page(&mut self, _banner: &str, _page: u32, _pulls: usize) {}
}

impl GachaSink for () {}

async fn read_json<T: Transport>(transport: &T, request: Request) -> Result<Value, String> {
    let response = transport.send(request).await.map_err(|_| unreachable_error())?;
    response.json().ok_or_else(unreachable_error)
}

async fn fetch_hoyo<T: Transport>(
    transport: &T,
    game: &str,
    address: &str,
    sink: &mut impl GachaSink,
) -> Result<GachaHistory, String> {
    let source = Url::parse(address).map_err(|_| open_first(game))?;
    let mut pulls = Vec::new();
    let mut seen = HashSet::new();
    let mut uid: Option<String> = None;
    let mut first = true;
    for banner in banners(game) {
        let mut end_id = "0".to_string();
        for page in 1..=MAX_PAGES {
            if !first {
                transport.pause(PAGE_DELAY).await;
            }
            first = false;
            let url = page_url(game, &source, banner, page, &end_id).ok_or_else(|| open_first(game))?;
            let body = read_json(transport, Request::get(url.as_str(), TIMEOUT)).await?;
            let list = hoyo_page(game, &body)?;
            for item in list {
                if uid.is_none() {
                    uid = item["uid"].as_str().map(str::to_string);
                }
                if let Some(pull) = pull(game, item, banner)
                    && seen.insert(pull.id.clone())
                {
                    pulls.push(pull);
                }
            }
            sink.page(banner, page, pulls.len());
            match list.last().and_then(|item| item["id"].as_str()) {
                Some(last) if list.len() >= PAGE_SIZE => end_id = last.to_string(),
                _ => break,
            }
        }
    }
    Ok(GachaHistory {
        preset_key: game.into(),
        uid,
        pulls,
    })
}

async fn fetch_wuwa<T: Transport>(
    transport: &T,
    address: &str,
    sink: &mut impl GachaSink,
) -> Result<GachaHistory, String> {
    let game = "wuwa";
    let fragment = address.split_once('#').map_or("", |(_, f)| f);
    let params = fragment.split_once('?').map_or("", |(_, q)| q);
    let get = |key: &str| query_value(params, key).ok_or_else(|| open_first(game));
    let (player, record, server, resources) = (
        get("player_id")?,
        get("record_id")?,
        get("svr_id")?,
        get("resources_id")?,
    );
    let mut pulls = Vec::new();
    for pool in 1..=4u32 {
        if pool > 1 {
            transport.pause(PAGE_DELAY).await;
        }
        let body = json!({
            "playerId": player,
            "cardPoolId": resources,
            "cardPoolType": pool,
            "serverId": server,
            "languageCode": "en",
            "recordId": record,
        });
        let answer = read_json(transport, Request::post(WUWA_API, body.to_string(), TIMEOUT)).await?;
        pulls.extend(wuwa_pulls(pool, &answer)?);
        sink.page(&pool.to_string(), 1, pulls.len());
    }
    Ok(GachaHistory {
        preset_key: game.into(),
        uid: Some(player),
        pulls,
    })
}

/// Pulls for every banner, from the address [`extract_last_gacha_url`] found. Never returns the address.
pub async fn fetch<T: Transport>(
    transport: &T,
    game: &str,
    address: &str,
    sink: &mut impl GachaSink,
) -> Result<GachaHistory, String> {
    if !GAMES.contains(&game) {
        return Err("This game has no history scan.".into());
    }
    if game == "wuwa" {
        fetch_wuwa(transport, address, sink).await
    } else {
        fetch_hoyo(transport, game, address, sink).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::testing::{Script, block_on};

    #[test]
    fn finds_the_game_folder_in_its_log() {
        let log = "Some line\n[Subsystems] Discovering subsystems at path D:/Games/Genshin Impact game/GenshinImpact_Data/UnitySubsystems\nother";
        assert_eq!(
            extract_game_data_dir(log, "genshin").unwrap(),
            PathBuf::from("D:/Games/Genshin Impact game/GenshinImpact_Data")
        );
        let star =
            "Loading C:\\Old\\StarRail_Data\\x\nLoading E:\\HoYoPlay\\games\\Star Rail Games\\StarRail_Data\\Plugins";
        assert_eq!(
            extract_game_data_dir(star, "hsr").unwrap(),
            PathBuf::from("E:\\HoYoPlay\\games\\Star Rail Games\\StarRail_Data")
        );
        assert!(extract_game_data_dir(star, "zzz").is_none());
        assert!(extract_game_data_dir("no paths here", "genshin").is_none());
    }

    #[test]
    fn picks_the_last_trusted_history_url() {
        let first = "https://public-operation-hk4e-sg.hoyoverse.com/gacha_info/api/getGachaLog?authkey=OLD&game_biz=hk4e_global";
        let last = "https://gs.hoyoverse.com/genshin/event/e20190909gacha-v3/index.html?win_mode=fullscreen&authkey=NEW%2B&game_biz=hk4e_global#/log";
        let http = "http://public-operation-hk4e-sg.hoyoverse.com/gacha_info/api/getGachaLog?authkey=PLAIN&game_biz=hk4e_global";
        let evil = "https://hoyoverse.com.evil.example/getGachaLog?authkey=EVIL&game_biz=hk4e_global";
        let lookalike = "https://evilhoyoverse.com/getGachaLog?authkey=EVIL2&game_biz=hk4e_global";
        let star = "https://public-operation-hkrpg-sg.hoyoverse.com/common/gacha_record/api/getGachaLog?authkey=STAR&game_biz=hkrpg_global";
        let cache = format!("1/0/{first}\0\0garbage{last}\u{1}{star}\0{http}\0{evil}\n{lookalike}");
        let found = extract_last_gacha_url(cache.as_bytes(), "genshin").unwrap();
        assert!(found.contains("authkey=NEW%2B"), "{found}");
        assert!(!found.contains('#'));
        assert!(
            extract_last_gacha_url(cache.as_bytes(), "hsr")
                .unwrap()
                .contains("authkey=STAR")
        );
        assert!(extract_last_gacha_url(http.as_bytes(), "genshin").is_none());
        assert!(extract_last_gacha_url(evil.as_bytes(), "genshin").is_none());
        assert!(extract_last_gacha_url(lookalike.as_bytes(), "genshin").is_none());
        assert!(extract_last_gacha_url(b"https://gs.hoyoverse.com/x?game_biz=hk4e_global", "genshin").is_none());

        let wuwa = "[2024] url https://aki-gm-resources-oversea.aki-game.net/aki/gacha/index.html#/record?svr_id=abc&player_id=500000001&lang=en&gacha_id=1&gacha_type=1&svr_area=global&record_id=rec&resources_id=res\"";
        let found = extract_last_gacha_url(wuwa.as_bytes(), "wuwa").unwrap();
        assert!(found.ends_with("resources_id=res"));
        let moved = wuwa.replace("oversea.aki-game.net", "oversea.aki-game.net.evil.example");
        assert!(extract_last_gacha_url(moved.as_bytes(), "wuwa").is_none());

        let with_event_after = format!(
            "{last}\0https://act.hoyoverse.com/ys/event/blue-post/index.html?auth_appid=bluepost&game_biz=hk4e_global&authkey=NOTICE"
        );
        let picked = extract_last_gacha_url(with_event_after.as_bytes(), "genshin").unwrap();
        assert!(picked.contains("authkey=NEW%2B"), "{picked}");
    }

    #[test]
    fn sorts_cache_versions_as_numbers() {
        assert_eq!(parse_semver_version("2.31.0.0"), Some(vec![2, 31, 0, 0]));
        assert_eq!(parse_semver_version("Cache"), None);
        assert_eq!(parse_semver_version("2"), None);
        assert_eq!(parse_semver_version("2.x.0"), None);
        assert!(parse_semver_version("2.31.0.0") > parse_semver_version("2.4.0.0"));
    }

    #[test]
    fn names_the_files_the_host_reads() {
        let low = Path::new("L");
        let logs = log_candidates("hsr", low);
        assert_eq!(logs[0], low.join("Cognosphere/Star Rail").join("Player.log"));
        assert_eq!(logs[1], low.join("Cognosphere/Star Rail").join("Player-prev.log"));
        assert_eq!(
            log_candidates("genshin", low)[1],
            low.join("miHoYo/Genshin Impact").join("output_log.txt.last")
        );
        assert!(log_candidates("wuwa", low).is_empty());
        assert_eq!(
            cache_data_file(Path::new("v")),
            Path::new("v").join("Cache").join("Cache_Data").join("data_2")
        );
        assert_eq!(wuwa_log_candidates(Path::new("r")).len(), 3);
        assert_eq!(wuwa_default_roots().len(), 36);
    }

    #[test]
    fn page_requests_go_to_the_fixed_api_with_the_found_query() {
        let source =
            Url::parse("https://gs.hoyoverse.com/x?authkey=K%2B&game_biz=hk4e_global&gacha_type=999&page=9").unwrap();
        let url = page_url("genshin", &source, "301", 2, "123").unwrap();
        assert_eq!(url.host_str(), Some("public-operation-hk4e-sg.hoyoverse.com"));
        let pairs: Vec<(String, String)> = url.query_pairs().map(|(k, v)| (k.into(), v.into())).collect();
        assert!(pairs.contains(&("authkey".into(), "K+".into())));
        assert!(pairs.contains(&("gacha_type".into(), "301".into())));
        assert!(pairs.contains(&("page".into(), "2".into())));
        assert!(!pairs.contains(&("gacha_type".into(), "999".into())));

        let ld_source = Url::parse(
            "https://public-operation-hkrpg-sg.hoyoverse.com/common/hkrpg_gacha_record/api/getLdGachaLog?authkey=K%2B&game_biz=hkrpg_global&auth_appid=webview_gacha&begin_id=0&gacha_id=99&default_gacha_type=11",
        )
        .unwrap();
        let hsr_url = page_url("hsr", &ld_source, "11", 1, "0").unwrap();
        let hsr_pairs: Vec<(String, String)> = hsr_url.query_pairs().map(|(k, v)| (k.into(), v.into())).collect();
        assert!(hsr_pairs.contains(&("authkey".into(), "K+".into())));
        assert!(
            !hsr_pairs
                .iter()
                .any(|(k, _)| k == "begin_id" || k == "gacha_id" || k == "default_gacha_type")
        );

        let china = Url::parse("https://webstatic.mihoyo.com/x?authkey=K").unwrap();
        let zzz = page_url("zzz", &china, "2001", 1, "0").unwrap();
        assert_eq!(zzz.host_str(), Some("public-operation-nap.mihoyo.com"));
        assert!(zzz.query_pairs().any(|(k, v)| k == "real_gacha_type" && v == "2001"));
    }

    #[test]
    fn normalises_zzz_ranks_and_falls_back_to_real_gacha_type() {
        let item = json!({
            "id": "z1",
            "time": "2026-11-21 12:00:00",
            "name": "Miyabi",
            "rank_type": "4",
            "real_gacha_type": "2001",
            "item_type": "Agents"
        });
        let parsed = pull("zzz", &item, "2").unwrap();
        assert_eq!(parsed.rank, Some(5));
        assert_eq!(parsed.gacha_type, "2001");
        assert_eq!(pull("genshin", &item, "301").unwrap().rank, Some(4));
        assert_eq!(
            pull("genshin", &json!({ "id": "1", "time": "t", "name": "n" }), "301")
                .unwrap()
                .gacha_type,
            "301"
        );
        assert!(pull("genshin", &json!({ "id": "1", "time": "t" }), "301").is_none());
        assert_eq!(
            serde_json::to_value(&parsed).unwrap(),
            json!({ "id": "z1", "time": "2026-11-21 12:00:00", "name": "Miyabi", "rank": 5, "gachaType": "2001", "itemType": "Agents" })
        );
    }

    #[test]
    fn banner_codes_map_strictly_to_tracks() {
        assert_eq!(gacha_track_for("genshin", " 400 "), Some("character"));
        assert_eq!(gacha_track_for("zzz", "5"), Some("bangboo"));
        assert_eq!(gacha_track_for("wuwa", "4"), Some("standard"));
        assert_eq!(gacha_track_for("genshin", "500"), None);
        assert_eq!(gacha_track_for("nte", "1"), None);
        assert!(is_standard_five_star("hsr", " Bailu "));
        assert!(!is_standard_five_star("genshin", "Bailu"));
    }

    struct Count(Vec<(String, u32, usize)>);

    impl GachaSink for Count {
        fn page(&mut self, banner: &str, page: u32, pulls: usize) {
            self.0.push((banner.into(), page, pulls));
        }
    }

    fn item(id: u32, banner: &str) -> Value {
        json!({ "uid": "700000001", "id": id.to_string(), "time": "2026-11-21 12:00:00", "name": "Qiqi", "rank_type": "5", "gacha_type": banner })
    }

    #[test]
    fn hoyo_scans_page_through_every_banner() {
        let full: Vec<Value> = (0..20).map(|n| item(100 - n, "301")).collect();
        let script = Script::default()
            .on("gacha_type=301", 200, json!({ "retcode": 0, "data": { "list": [] } }))
            .on(
                "gacha_type=302",
                200,
                json!({ "retcode": 0, "data": { "list": [item(5, "302")] } }),
            )
            .on("gacha_type=", 200, json!({ "retcode": 0, "data": { "list": [] } }));
        // The first banner's first page is full, so its second page is asked for after the last id.
        let paged = Script::default()
            .on(
                "page=1&end_id=0&gacha_type=301",
                200,
                json!({ "retcode": 0, "data": { "list": full } }),
            )
            .on(
                "page=2&end_id=81&gacha_type=301",
                200,
                json!({ "retcode": 0, "data": { "list": [item(80, "301"), item(81, "301")] } }),
            );
        let address = "https://gs.hoyoverse.com/x?authkey=K&game_biz=hk4e_global";
        let found = block_on(fetch(&script, "genshin", address, &mut ())).unwrap();
        assert_eq!(found.pulls.len(), 1);
        assert_eq!(
            (found.uid.as_deref(), found.preset_key.as_str()),
            (Some("700000001"), "genshin")
        );
        assert_eq!(script.urls().len(), 4);

        let mut sink = Count(Vec::new());
        let result = block_on(fetch(&paged, "genshin", address, &mut sink));
        // Page 2 repeats id 81 and adds 80; then 302 is unscripted and the scan stops there.
        assert_eq!(result.unwrap_err(), unreachable_error());
        assert_eq!(sink.0, [("301".to_string(), 1, 20), ("301".to_string(), 2, 21)]);
    }

    #[test]
    fn hoyo_refusals_become_the_pages_messages() {
        let address = "https://gs.hoyoverse.com/x?authkey=K&game_biz=hk4e_global";
        let answer = |retcode: i64| {
            let script = Script::default().on("getGachaLog", 200, json!({ "retcode": retcode }));
            block_on(fetch(&script, "genshin", address, &mut ())).unwrap_err()
        };
        assert!(answer(-101).contains("expired"));
        assert_eq!(answer(-100), open_first("genshin"));
        assert!(answer(-7).contains("code -7"));
        assert_eq!(
            block_on(fetch(&Script::default(), "genshin", "not a url", &mut ())).unwrap_err(),
            open_first("genshin")
        );
        assert!(block_on(fetch(&Script::default(), "nte", address, &mut ())).is_err());
    }

    #[test]
    fn wuwa_counts_ten_pulls_within_their_time() {
        let pool = json!({ "code": 0, "data": [
            { "time": "2026-11-21 12:00:00", "name": "Verina", "qualityLevel": 5, "resourceType": "Resonator" },
            { "time": "2026-11-21 12:00:00", "name": "Sword", "qualityLevel": 3 },
            { "time": "2026-11-21 12:05:00", "qualityLevel": 3 },
            { "time": "2026-11-21 12:05:00", "name": "Bow", "qualityLevel": 3 },
        ] });
        let pulls = wuwa_pulls(1, &pool).unwrap();
        let ids: Vec<&str> = pulls.iter().map(|p| p.id.as_str()).collect();
        assert_eq!(
            ids,
            [
                "wuwa-1-20261121120000-0",
                "wuwa-1-20261121120000-1",
                "wuwa-1-20261121120500-1"
            ]
        );
        assert_eq!(pulls[0].item_type.as_deref(), Some("Resonator"));
        assert!(wuwa_pulls(1, &json!({ "code": -1 })).unwrap_err().contains("expired"));

        let script = Script::default().on("gacha/record/query", 200, pool);
        let address = "https://aki-gm-resources-oversea.aki-game.net/aki/gacha/index.html#/record?svr_id=abc&player_id=500000001&record_id=rec&resources_id=res";
        let found = block_on(fetch(&script, "wuwa", address, &mut ())).unwrap();
        assert_eq!((found.uid.as_deref(), found.pulls.len()), (Some("500000001"), 12));
        let sent = script.sent.lock().unwrap();
        assert_eq!(sent.len(), 4);
        let body: Value = serde_json::from_str(sent[3].body.as_deref().unwrap()).unwrap();
        assert_eq!(body["cardPoolType"], 4);
        assert_eq!(
            (body["playerId"].as_str(), body["recordId"].as_str()),
            (Some("500000001"), Some("rec"))
        );
    }
}
