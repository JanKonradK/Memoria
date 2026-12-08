//! The bundled event feed and version history (`shared/src/event-feed.ts`,
//! `shared/src/version-history.ts`):
//!
//! - `feed/current.json`: banners and events of the current and next version.
//! - `feed/history.json` plus `feed/archive/<game>.json`: one version history,
//!   read whole as the History page does.

use std::collections::{BTreeMap, HashSet};

use memoria_core::types::EventType;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::check::{
    Check, between, each, ensure, is_day, is_family, is_feed_zone, is_https_url, is_iso_datetime, is_quest_id,
    is_server_time, length, lenient, max_length,
};
use crate::{BundledFile, CatalogError, bundled, invalid, parse_json};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BannerKind {
    Character,
    Weapon,
    Support,
    Memory,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FeedCategory {
    Teyvat,
    Miliastra,
}

/// The catalog quest, or one part of it, an event rewards.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct QuestLink {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub part: Option<String>,
}

/// One feed event. Times are server-time strings; optional fields are absent, never null.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PublicFeedEvent {
    pub game: String,
    pub name: String,
    #[serde(rename = "type")]
    pub kind: EventType,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub category: Option<FeedCategory>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub banner_kind: Option<BannerKind>,
    pub start: String,
    pub end: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub date_only: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timezone: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_timezone: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end_timezone: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub daily_touch: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reward: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notify: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
    pub source_key: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub family: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub flagship: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub passive: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quest: Option<QuestLink>,
}

impl PublicFeedEvent {
    /// `PublicFeedEventSchema`.
    pub fn validate(&mut self) -> Check {
        length(&self.game, 1, 20, "game")?;
        length(&self.name, 1, 500, "name")?;
        ensure(is_server_time(&self.start), "start")?;
        ensure(is_server_time(&self.end), "end")?;
        for (zone, field) in [
            (&self.timezone, "timezone"),
            (&self.start_timezone, "startTimezone"),
            (&self.end_timezone, "endTimezone"),
        ] {
            ensure(
                zone.as_deref()
                    .is_none_or(|zone| length(zone, 1, 100, field).is_ok() && is_feed_zone(zone)),
                field,
            )?;
        }
        ensure(
            self.reward.is_none_or(|reward| (1..=1_000_000).contains(&reward)),
            "reward",
        )?;
        max_length(self.notes.as_deref(), 20_000, "notes")?;
        length(&self.source_key, 1, 300, "sourceKey")?;
        ensure(
            self.parent
                .as_deref()
                .is_none_or(|parent| length(parent, 1, 300, "parent").is_ok()),
            "parent",
        )?;
        ensure(self.family.as_deref().is_none_or(is_family), "family")?;
        ensure(self.flagship != Some(false), "flagship")?;
        ensure(self.passive != Some(false), "passive")?;
        ensure(
            self.quest.as_ref().is_none_or(|quest| {
                is_quest_id(&quest.id)
                    && quest
                        .part
                        .as_deref()
                        .is_none_or(|part| length(part, 1, 60, "part").is_ok())
            }),
            "quest",
        )
    }

    /// `game:sourceKey`, unique within a feed.
    pub fn identity(&self) -> String {
        format!("{}:{}", self.game, self.source_key)
    }
}

/// A reward code (`FeedCodeSchema`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FeedCode {
    pub game: String,
    pub code: String,
    pub rewards: String,
    /// ISO date-time with its offset; absent when unknown.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub redeem_url: Option<String>,
}

impl FeedCode {
    pub fn validate(&mut self) -> Check {
        length(&self.game, 1, 20, "game")?;
        ensure(
            (3..=40).contains(&self.code.len()) && self.code.bytes().all(|b| b.is_ascii_alphanumeric()),
            "code",
        )?;
        max_length(Some(&self.rewards), 300, "rewards")?;
        ensure(self.expires_at.as_deref().is_none_or(is_iso_datetime), "expiresAt")?;
        let redeem_ok =
            |url: &str| length(url, 0, 500, "redeemUrl").is_ok() && url.starts_with("https://") && is_https_url(url);
        ensure(self.redeem_url.as_deref().is_none_or(redeem_ok), "redeemUrl")
    }
}

/// `feed/current.json`, events and codes validated one by one.
#[derive(Debug, Clone, PartialEq)]
pub struct SeedFeed {
    /// The day the bundle was last reviewed (`SEED_UPDATED`).
    pub updated: String,
    /// Source windows withdrawn even from an earlier build on the same day.
    pub withdrawn: Vec<String>,
    pub events: Vec<PublicFeedEvent>,
    /// Old sourceKey → new one for the same event.
    pub renamed: BTreeMap<String, String>,
    pub codes: Vec<FeedCode>,
    /// Events or codes that failed validation, or repeated an event identity.
    pub skipped: usize,
}

pub fn parse_seed_feed(file: &str, json: &str) -> Result<SeedFeed, CatalogError> {
    let raw: Value = parse_json(file, json)?;
    let field = |name: &str| raw.get(name).cloned().unwrap_or(Value::Null);
    let updated = raw
        .get("updated")
        .and_then(Value::as_str)
        .ok_or_else(|| invalid(file, "invalid updated"))?
        .to_owned();
    let withdrawn: Vec<String> =
        serde_json::from_value(field("withdrawn")).map_err(|_| invalid(file, "invalid withdrawn"))?;
    // `current.renamed ?? {}`.
    let renamed: Option<BTreeMap<String, String>> =
        serde_json::from_value(field("renamed")).map_err(|_| invalid(file, "invalid renamed"))?;
    let renamed = renamed.unwrap_or_default();
    let (events, bad_events) = lenient(
        raw.get("events"),
        PublicFeedEvent::validate,
        |event: &PublicFeedEvent| Some(event.identity()),
    );
    // Codes carry no identity of their own; each one counts.
    let (codes, bad_codes) = lenient(raw.get("codes"), FeedCode::validate, |_: &FeedCode| None);
    Ok(SeedFeed {
        updated,
        withdrawn,
        events,
        renamed,
        codes,
        skipped: bad_events + bad_codes,
    })
}

/// The bundled seed feed.
pub fn seed_feed() -> Result<SeedFeed, CatalogError> {
    parse_seed_feed("feed/current.json", bundled::FEED_CURRENT)
}

/// Premium currency and the cost of one pull, per game.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryGame {
    pub currency: String,
    /// Required, though it may be null.
    #[serde(deserialize_with = "Option::deserialize")]
    pub pull_cost: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub methodology: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub archive_since: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum CurrencyBasis {
    Official,
    CommunityEstimate,
}

/// Free premium currency of one version; null where no figure is sourced.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VersionCurrency {
    #[serde(deserialize_with = "Option::deserialize")]
    pub total: Option<u64>,
    #[serde(default)]
    pub events: Option<u64>,
    #[serde(default)]
    pub daily: Option<u64>,
    #[serde(default)]
    pub endgame: Option<u64>,
    /// Maintenance compensation, codes, web events and shop resets.
    #[serde(default)]
    pub other: Option<u64>,
    pub basis: CurrencyBasis,
}

/// One banner phase (half) of a version.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VersionPhase {
    pub phase: u8,
    #[serde(default)]
    pub start: Option<String>,
    #[serde(default)]
    pub end: Option<String>,
    /// Limited 5-star characters on the phase's banners.
    #[serde(default)]
    pub featured: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub currency: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SourceLink {
    pub label: String,
    pub url: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VersionRecord {
    pub game: String,
    pub version: String,
    #[serde(default)]
    pub title: Option<String>,
    /// Release day, and the next version's release day, `YYYY-MM-DD`.
    pub start: String,
    #[serde(default)]
    pub end: Option<String>,
    pub currency: VersionCurrency,
    #[serde(default)]
    pub new_characters: Vec<String>,
    #[serde(default)]
    pub phases: Vec<VersionPhase>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
    #[serde(default)]
    pub sources: Vec<SourceLink>,
}

/// `VersionHistorySchema`: `history.json` with every archive file's events.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VersionHistory {
    pub reviewed: String,
    pub games: BTreeMap<String, HistoryGame>,
    pub versions: Vec<VersionRecord>,
    /// First day the archived events are complete from.
    pub archive_since: String,
    /// Events of versions that have ended, from the archive files.
    #[serde(default)]
    pub archive: Vec<PublicFeedEvent>,
}

const MAX_COUNT: u64 = 10_000_000;

fn count(value: Option<u64>, field: &str) -> Check {
    ensure(value.is_none_or(|value| value <= MAX_COUNT), field)
}

fn names(values: &[String], max_items: usize, field: &str) -> Check {
    ensure(
        values.len() <= max_items && values.iter().all(|name| length(name, 1, 100, field).is_ok()),
        field,
    )
}

impl VersionRecord {
    fn validate(&mut self) -> Check {
        length(&self.game, 1, 20, "game")?;
        length(&self.version, 1, 20, "version")?;
        max_length(self.title.as_deref(), 200, "title")?;
        ensure(is_day(&self.start), "start")?;
        ensure(self.end.as_deref().is_none_or(is_day), "end")?;
        let currency = &self.currency;
        for (value, field) in [
            (currency.total, "currency.total"),
            (currency.events, "currency.events"),
            (currency.daily, "currency.daily"),
            (currency.endgame, "currency.endgame"),
            (currency.other, "currency.other"),
        ] {
            count(value, field)?;
        }
        names(&self.new_characters, 40, "newCharacters")?;
        ensure(self.phases.len() <= 4, "phases")?;
        each(&mut self.phases, "phases", |phase| {
            between(phase.phase, 1, 4, "phase")?;
            ensure(
                phase.start.as_deref().is_none_or(is_day) && phase.end.as_deref().is_none_or(is_day),
                "day",
            )?;
            names(&phase.featured, 12, "featured")?;
            count(phase.currency, "currency")
        })?;
        max_length(self.notes.as_deref(), 1000, "notes")?;
        ensure(self.sources.len() <= 20, "sources")?;
        each(&mut self.sources, "sources", |source| {
            length(&source.label, 1, 200, "label")?;
            ensure(is_https_url(&source.url), "url")
        })
    }
}

impl VersionHistory {
    fn validate(&mut self) -> Check {
        ensure(is_day(&self.reviewed), "reviewed")?;
        for (key, game) in &self.games {
            length(&game.currency, 1, 60, &format!("games.{key}.currency"))?;
            ensure(
                game.pull_cost.is_none_or(|cost| cost > 0),
                &format!("games.{key}.pullCost"),
            )?;
            max_length(game.methodology.as_deref(), 600, &format!("games.{key}.methodology"))?;
            ensure(
                game.archive_since.as_deref().is_none_or(is_day),
                &format!("games.{key}.archiveSince"),
            )?;
        }
        ensure(self.versions.len() <= 5000, "versions")?;
        each(&mut self.versions, "versions", VersionRecord::validate)?;
        ensure(is_day(&self.archive_since), "archiveSince")?;
        ensure(self.archive.len() <= 50_000, "archive")?;
        each(&mut self.archive, "archive", PublicFeedEvent::validate)
    }
}

/// One archive file: every event valid, or the first failure.
pub fn parse_archive(file: &str, json: &str) -> Result<Vec<PublicFeedEvent>, CatalogError> {
    let mut events: Vec<PublicFeedEvent> = parse_json(file, json)?;
    each(&mut events, "events", PublicFeedEvent::validate).map_err(|message| invalid(file, message))?;
    Ok(events)
}

/// `history.json` with its `archive` replaced by the archive files' events in
/// key order (`{ ...history, archive }`; a file that is not an array adds
/// nothing), read whole: one bad record fails the history, as `useHistory`
/// reports it damaged.
pub fn parse_version_history(json: &str, archives: &[BundledFile]) -> Result<VersionHistory, CatalogError> {
    const FILE: &str = "feed/history.json";
    let mut history: VersionHistory = parse_json(FILE, json)?;
    history.archive.clear();
    for file in archives {
        let events: Value = parse_json(file.path, file.json)?;
        let Value::Array(events) = events else { continue };
        for event in events {
            let event = PublicFeedEvent::deserialize(event)
                .map_err(|error| invalid(FILE, format!("archive ({}): {error}", file.path)))?;
            history.archive.push(event);
        }
    }
    history.validate().map_err(|message| invalid(FILE, message))?;
    Ok(history)
}

/// The bundled version history, archive included.
pub fn version_history() -> Result<VersionHistory, CatalogError> {
    parse_version_history(bundled::FEED_HISTORY, bundled::ARCHIVE_FILES)
}

/// Every bundled archive file, by game.
pub fn archive_files() -> &'static [BundledFile] {
    bundled::ARCHIVE_FILES
}

/// Event identities appearing more than once in `events`.
pub fn duplicate_identities(events: &[PublicFeedEvent]) -> Vec<String> {
    let mut seen = HashSet::new();
    events
        .iter()
        .map(PublicFeedEvent::identity)
        .filter(|identity| !seen.insert(identity.clone()))
        .collect()
}
