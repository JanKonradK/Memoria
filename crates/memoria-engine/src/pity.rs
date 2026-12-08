//! The pity tracker (`pity.ts`): pulls since the last 5★ per banner type,
//! whether the next 5★ is guaranteed featured, and a log of past 5★s.
//!
//! Hard pity, base rates and featured odds are each game's published rules;
//! the soft-pity start and ramp are community-measured, so anything built on
//! them ("typical") is an estimate.

use indexmap::IndexMap;
use memoria_core::js::{js_round, js_trim, utf16_len};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::js::slice_utf16;

/// The calendar banner a track spends.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BannerKind {
    Character,
    Weapon,
    Support,
}

impl BannerKind {
    pub fn as_str(self) -> &'static str {
        match self {
            BannerKind::Character => "character",
            BannerKind::Weapon => "weapon",
            BannerKind::Support => "support",
        }
    }
}

/// One banner type's rules.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PityRule {
    /// Stable id, stored as the track key. Lowercase letters only.
    pub id: &'static str,
    pub label: &'static str,
    /// The pull that always gives a 5★.
    pub hard: u32,
    /// First pull with a raised 5★ rate.
    pub soft: u32,
    /// 5★ rate per pull before soft pity.
    pub base: f64,
    /// Rate added on each pull from soft pity on.
    pub step: f64,
    /// Chance a 5★ is the featured one when not guaranteed; None on a standard
    /// banner, 1 when always featured.
    pub featured: Option<f64>,
    pub banner_kind: Option<BannerKind>,
}

const fn character(label: &'static str, featured: f64) -> PityRule {
    PityRule {
        id: "character",
        label,
        hard: 90,
        soft: 74,
        base: 0.006,
        step: 0.06,
        featured: Some(featured),
        banner_kind: Some(BannerKind::Character),
    }
}

const fn standard(hard: u32, soft: u32, base: f64, step: f64) -> PityRule {
    PityRule {
        id: "standard",
        label: "Standard",
        hard,
        soft,
        base,
        step,
        featured: None,
        banner_kind: None,
    }
}

const fn featured(
    id: &'static str,
    label: &'static str,
    (hard, soft): (u32, u32),
    (base, step): (f64, f64),
    odds: f64,
    kind: BannerKind,
) -> PityRule {
    PityRule {
        id,
        label,
        hard,
        soft,
        base,
        step,
        featured: Some(odds),
        banner_kind: Some(kind),
    }
}

/// `PITY_RULES`, per game preset key. A game without rules has no tracker.
pub const PITY_RULES: [(&str, &[PityRule]); 4] = [
    (
        "genshin",
        &[
            // Capturing Radiance: 55% consolidated for a non-guaranteed 5★.
            character("Character event", 0.55),
            // The weapon chosen on the Epitomized Path: 37.5% on an open 5★.
            featured(
                "weapon",
                "Weapon event (chosen weapon)",
                (80, 63),
                (0.007, 0.07),
                0.375,
                BannerKind::Weapon,
            ),
            standard(90, 74, 0.006, 0.06),
        ],
    ),
    (
        "hsr",
        &[
            character("Character warp", 0.5),
            featured(
                "weapon",
                "Light cone warp",
                (80, 66),
                (0.008, 0.07),
                0.75,
                BannerKind::Weapon,
            ),
            standard(90, 74, 0.006, 0.06),
        ],
    ),
    (
        "zzz",
        &[
            character("Exclusive channel", 0.5),
            featured(
                "weapon",
                "W-Engine channel",
                (80, 65),
                (0.01, 0.06),
                0.75,
                BannerKind::Weapon,
            ),
            featured(
                "bangboo",
                "Bangboo channel",
                (80, 65),
                (0.01, 0.06),
                1.0,
                BannerKind::Support,
            ),
            standard(90, 74, 0.006, 0.06),
        ],
    ),
    (
        "wuwa",
        &[
            // WuWa's ramp is uneven; a flat +5pp gives about the same 54-pull average.
            featured(
                "character",
                "Featured resonator",
                (80, 66),
                (0.008, 0.05),
                0.5,
                BannerKind::Character,
            ),
            featured(
                "weapon",
                "Featured weapon",
                (80, 66),
                (0.008, 0.05),
                1.0,
                BannerKind::Weapon,
            ),
            standard(80, 66, 0.008, 0.05),
        ],
    ),
];

/// `pityRulesFor`.
pub fn pity_rules_for(preset_key: Option<&str>) -> &'static [PityRule] {
    PITY_RULES
        .iter()
        .find(|(key, _)| Some(*key) == preset_key)
        .map_or(&[], |(_, rules)| rules)
}

pub const MAX_PITY_LOG: usize = 200;
pub const MAX_PITY: u32 = 200;
const MAX_TRACKS: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PityOutcome {
    Won,
    Lost,
    Guaranteed,
    Standard,
}

/// A logged 5★.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PityFiveStar {
    pub id: String,
    /// When it was recorded, epoch ms.
    pub at: u64,
    /// The pull it came on, counted from the 5★ before it.
    pub pity: u32,
    pub outcome: PityOutcome,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

/// One banner type's state.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct PityTrack {
    /// Pulls made since the last 5★.
    pub count: u32,
    /// The next 5★ is the featured one.
    #[serde(default)]
    pub guaranteed: bool,
    /// Past 5★s, oldest first.
    #[serde(default)]
    pub log: Vec<PityFiveStar>,
}

/// A game's trackers, keyed by rule id in stored order.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct GamePity {
    pub tracks: IndexMap<String, PityTrack>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("invalid pity: {0}")]
pub struct PityError(String);

fn ensure(ok: bool, what: &str) -> Result<(), PityError> {
    if ok { Ok(()) } else { Err(PityError(what.to_owned())) }
}

/// `^[a-z]{1,16}$`: a track key can never reach an object prototype.
fn is_track_key(key: &str) -> bool {
    (1..=16).contains(&key.len()) && key.bytes().all(|b| b.is_ascii_lowercase())
}

impl GamePity {
    /// `GamePitySchema.parse`: a `__proto__` key is dropped, any other bad key,
    /// count or entry fails the whole tracker.
    pub fn parse(raw: &Value) -> Result<GamePity, PityError> {
        let tracks = raw
            .get("tracks")
            .and_then(Value::as_object)
            .ok_or_else(|| PityError("tracks".into()))?;
        let mut parsed = IndexMap::new();
        for (key, value) in tracks.iter().filter(|(key, _)| key.as_str() != "__proto__") {
            ensure(is_track_key(key), "track key")?;
            let track = PityTrack::deserialize(value).map_err(|error| PityError(error.to_string()))?;
            parsed.insert(key.clone(), track);
        }
        let pity = GamePity { tracks: parsed };
        pity.validate()?;
        Ok(pity)
    }

    /// The schema's bounds: track keys, at most eight tracks, counts and log entries.
    pub fn validate(&self) -> Result<(), PityError> {
        ensure(self.tracks.keys().all(|key| is_track_key(key)), "track key")?;
        ensure(self.tracks.len() <= MAX_TRACKS, "Too many pity tracks.")?;
        self.tracks.values().try_for_each(PityTrack::validate)
    }
}

impl PityTrack {
    fn validate(&self) -> Result<(), PityError> {
        ensure(self.count <= MAX_PITY, "count")?;
        ensure(self.log.len() <= MAX_PITY_LOG, "log")?;
        for entry in &self.log {
            ensure((1..=64).contains(&utf16_len(&entry.id)), "log.id")?;
            ensure(entry.at > 0, "log.at")?;
            ensure((1..=MAX_PITY).contains(&entry.pity), "log.pity")?;
            ensure(
                entry.name.as_deref().is_none_or(|name| utf16_len(name) <= 80),
                "log.name",
            )?;
        }
        Ok(())
    }
}

/// `trackOf`.
pub fn track_of(pity: Option<&GamePity>, id: &str) -> PityTrack {
    pity.and_then(|pity| pity.tracks.get(id)).cloned().unwrap_or_default()
}

/// `addPulls`: never below zero or past the stored limit.
pub fn add_pulls(track: &PityTrack, pulls: f64) -> PityTrack {
    let count = (f64::from(track.count) + pulls.floor()).clamp(0.0, f64::from(MAX_PITY));
    PityTrack {
        count: count as u32,
        ..track.clone()
    }
}

/// A 5★ to record.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct FiveStarEntry<'a> {
    pub id: &'a str,
    pub at: u64,
    /// The pull it came on.
    pub pity: u32,
    /// Some(false) when a 50/50 was lost.
    pub won: Option<bool>,
    pub name: Option<&'a str>,
}

/// `recordFiveStar`: pulls logged after it stay counted. A lost 50/50 makes the
/// next one guaranteed; any featured 5★ clears it.
pub fn record_five_star(track: &PityTrack, rule: &PityRule, entry: FiveStarEntry) -> PityTrack {
    let pity = entry.pity.clamp(1, rule.hard);
    let outcome = match rule.featured {
        None => PityOutcome::Standard,
        Some(odds) if track.guaranteed || odds >= 1.0 => PityOutcome::Guaranteed,
        Some(_) if entry.won == Some(false) => PityOutcome::Lost,
        Some(_) => PityOutcome::Won,
    };
    let name = entry
        .name
        .map(|name| slice_utf16(js_trim(name), 80))
        .filter(|name| !name.is_empty());
    let mut log = track.log.clone();
    log.push(PityFiveStar {
        id: entry.id.to_owned(),
        at: entry.at,
        pity,
        outcome,
        name: name.map(str::to_owned),
    });
    let excess = log.len().saturating_sub(MAX_PITY_LOG);
    log.drain(..excess);
    PityTrack {
        count: track.count.saturating_sub(pity),
        guaranteed: rule.featured.is_some() && outcome == PityOutcome::Lost,
        log,
    }
}

/// `removeFiveStar`: pity and the guarantee stay; the player can correct them.
pub fn remove_five_star(track: &PityTrack, id: &str) -> PityTrack {
    PityTrack {
        log: track.log.iter().filter(|entry| entry.id != id).cloned().collect(),
        ..track.clone()
    }
}

/// `rateAt`: chance of a 5★ on pull `n` (1-based), given none before it.
pub fn rate_at(rule: &PityRule, n: u32) -> f64 {
    if n >= rule.hard {
        return 1.0;
    }
    if n < rule.soft {
        return rule.base;
    }
    (rule.base + rule.step * f64::from(n - rule.soft + 1)).min(1.0)
}

/// `expectedPullsToFiveStar`: expected pulls to the next 5★ with `count` made.
pub fn expected_pulls_to_five_star(rule: &PityRule, count: u32) -> f64 {
    let mut survive = 1.0;
    let mut expected = 0.0;
    for n in count + 1..=rule.hard {
        let p = rate_at(rule, n);
        expected += survive * p * f64::from(n - count);
        survive *= 1.0 - p;
    }
    expected
}

/// Pulls needed for the next featured 5★.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PullsNeeded {
    /// Pulls that make the featured 5★ certain.
    pub worst: u32,
    /// Expected pulls, from the soft-pity curve. An estimate.
    pub typical: u32,
}

/// `pullsForFeatured` (any 5★ on a standard banner).
pub fn pulls_for_featured(rule: &PityRule, track: &PityTrack) -> PullsNeeded {
    let count = track.count.min(rule.hard - 1);
    let first = rule.hard - count;
    let first_typical = expected_pulls_to_five_star(rule, count);
    match rule.featured {
        Some(odds) if odds < 1.0 && !track.guaranteed => PullsNeeded {
            worst: first + rule.hard,
            typical: js_round(first_typical + (1.0 - odds) * expected_pulls_to_five_star(rule, 0)) as u32,
        },
        _ => PullsNeeded {
            worst: first,
            typical: js_round(first_typical) as u32,
        },
    }
}

/// `chanceOfFeatured`: the chance of the featured 5★ (any 5★ on a standard
/// banner) within `pulls` pulls, from `count` pulls in and the guarantee.
pub fn chance_of_featured(rule: &PityRule, count: u32, guaranteed: bool, pulls: f64) -> f64 {
    let hard = rule.hard as usize;
    let certain = rule.featured.is_none_or(|odds| odds >= 1.0);
    let start = (count as usize).min(hard - 1);
    // waiting[g][c]: still without the featured 5★, `c` pulls into pity, guaranteed if g = 1.
    let mut waiting = [vec![0.0_f64; hard], vec![0.0_f64; hard]];
    waiting[usize::from(guaranteed || certain)][start] = 1.0;
    let mut won = 0.0;
    // Past two full pities the featured 5★ is certain.
    let steps = pulls.max(0.0).floor().min((hard * 2) as f64) as usize;
    for _ in 0..steps {
        let mut next = [vec![0.0_f64; hard], vec![0.0_f64; hard]];
        for g in 0..2 {
            for c in 0..hard {
                let mass = waiting[g][c];
                if mass == 0.0 {
                    continue;
                }
                let five = rate_at(rule, c as u32 + 1);
                if c + 1 < hard {
                    next[g][c + 1] += mass * (1.0 - five);
                }
                let featured = if g == 1 { 1.0 } else { rule.featured.unwrap_or(1.0) };
                won += mass * five * featured;
                // Lost the 50/50: the next 5★ is guaranteed.
                next[1][0] += mass * five * (1.0 - featured);
            }
        }
        waiting = next;
    }
    won.min(1.0)
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PityStats {
    pub five_stars: usize,
    /// Average pull a 5★ came on; None with none logged.
    pub average_pity: Option<f64>,
    pub won: usize,
    pub lost: usize,
}

/// `pityStats`.
pub fn pity_stats(track: &PityTrack) -> PityStats {
    let total: f64 = track.log.iter().map(|entry| f64::from(entry.pity)).sum();
    let count = |outcome| track.log.iter().filter(|entry| entry.outcome == outcome).count();
    PityStats {
        five_stars: track.log.len(),
        average_pity: (!track.log.is_empty()).then(|| total / track.log.len() as f64),
        won: count(PityOutcome::Won),
        lost: count(PityOutcome::Lost),
    }
}

/// `ruleForBanner`: the track a calendar banner spends.
pub fn rule_for_banner<'a>(rules: &'a [PityRule], banner_kind: Option<&str>) -> Option<&'a PityRule> {
    let kind = banner_kind.filter(|kind| !kind.is_empty())?;
    rules
        .iter()
        .find(|rule| rule.banner_kind.is_some_and(|own| own.as_str() == kind))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn rule(game: &str, id: &str) -> &'static PityRule {
        pity_rules_for(Some(game)).iter().find(|rule| rule.id == id).unwrap()
    }

    fn entry(id: &str, at: u64, pity: u32, won: Option<bool>) -> FiveStarEntry<'_> {
        FiveStarEntry {
            id,
            at,
            pity,
            won,
            name: None,
        }
    }

    fn with_count(count: u32, guaranteed: bool) -> PityTrack {
        PityTrack {
            count,
            guaranteed,
            log: Vec::new(),
        }
    }

    #[test]
    fn every_rule_reaches_certainty_at_hard_pity() {
        for (_, rules) in PITY_RULES {
            let ids: std::collections::HashSet<_> = rules.iter().map(|rule| rule.id).collect();
            assert_eq!(ids.len(), rules.len());
            for rule in rules {
                assert!(is_track_key(rule.id));
                assert!(rule.soft < rule.hard);
                assert_eq!(rate_at(rule, rule.hard), 1.0);
                assert_eq!(rate_at(rule, 1), rule.base);
                let expected = expected_pulls_to_five_star(rule, 0);
                assert!(expected > f64::from(rule.soft) * 0.7 && expected < f64::from(rule.hard));
            }
        }
    }

    #[test]
    fn expected_pulls_match_the_measured_genshin_average() {
        let character = rule("genshin", "character");
        let expected = expected_pulls_to_five_star(character, 0);
        assert!(expected > 61.0 && expected < 64.0);
        assert!(expected_pulls_to_five_star(character, 80) < expected_pulls_to_five_star(character, 10));
        assert_eq!(expected_pulls_to_five_star(character, 89), 1.0);
    }

    #[test]
    fn maps_games_and_banners_to_tracks() {
        assert!(pity_rules_for(Some("nikke")).is_empty());
        assert!(pity_rules_for(None).is_empty());
        let rules = pity_rules_for(Some("genshin"));
        assert_eq!(
            rule_for_banner(rules, Some("character")).map(|r| r.id),
            Some("character")
        );
        assert_eq!(rule_for_banner(rules, Some("weapon")).map(|r| r.id), Some("weapon"));
        assert_eq!(rule_for_banner(rules, Some("other")), None);
        assert_eq!(rule_for_banner(rules, None), None);
    }

    #[test]
    fn adds_pulls_within_bounds() {
        assert_eq!(add_pulls(&PityTrack::default(), 10.0).count, 10);
        assert_eq!(add_pulls(&with_count(5, false), -9.0).count, 0);
        assert_eq!(add_pulls(&with_count(195, false), 10.0).count, 200);
    }

    #[test]
    fn a_lost_fifty_fifty_guarantees_the_next() {
        let character = rule("genshin", "character");
        let lost = record_five_star(&with_count(76, false), character, entry("a", 1, 76, Some(false)));
        assert_eq!((lost.count, lost.guaranteed), (0, true));
        assert_eq!((lost.log[0].pity, lost.log[0].outcome), (76, PityOutcome::Lost));
        let next = record_five_star(
            &PityTrack { count: 40, ..lost },
            character,
            entry("b", 2, 40, Some(false)),
        );
        assert!(!next.guaranteed);
        assert_eq!(next.log[1].outcome, PityOutcome::Guaranteed);
    }

    #[test]
    fn keeps_pulls_after_the_five_star_and_clamps_to_hard_pity() {
        let track = record_five_star(
            &with_count(80, false),
            rule("genshin", "character"),
            entry("a", 1, 74, Some(true)),
        );
        assert_eq!((track.count, track.log[0].outcome), (6, PityOutcome::Won));
        let weapon = record_five_star(
            &PityTrack::default(),
            rule("genshin", "weapon"),
            entry("a", 1, 500, Some(true)),
        );
        assert_eq!(weapon.log[0].pity, 80);
    }

    #[test]
    fn standard_and_always_featured_banners_have_no_fifty_fifty() {
        let standard = record_five_star(
            &PityTrack::default(),
            rule("genshin", "standard"),
            entry("a", 1, 70, Some(false)),
        );
        assert!(!standard.guaranteed);
        assert_eq!(standard.log[0].outcome, PityOutcome::Standard);
        let weapon = record_five_star(
            &PityTrack::default(),
            rule("wuwa", "weapon"),
            entry("a", 1, 70, Some(false)),
        );
        assert_eq!(weapon.log[0].outcome, PityOutcome::Guaranteed);
        assert!(!weapon.guaranteed);
    }

    #[test]
    fn keeps_the_newest_log_entries_and_trims_names() {
        let name = format!("  {} ", "x".repeat(90));
        let mut track = PityTrack::default();
        for i in 0..205 {
            let id = format!("e{i}");
            let five = FiveStarEntry {
                id: &id,
                at: i + 1,
                pity: 1,
                won: None,
                name: Some(&name),
            };
            track = record_five_star(&track, rule("genshin", "standard"), five);
        }
        assert_eq!(track.log.len(), 200);
        assert_eq!(track.log[0].id, "e5");
        assert_eq!(track.log[0].name.as_deref().map(str::len), Some(80));
        assert_eq!(remove_five_star(&track, "e5").log.len(), 199);
    }

    #[test]
    fn pulls_for_the_featured_five_star() {
        let character = rule("genshin", "character");
        assert_eq!(pulls_for_featured(character, &with_count(20, false)).worst, 70 + 90);
        assert_eq!(pulls_for_featured(character, &with_count(20, true)).worst, 70);
        assert_eq!(
            pulls_for_featured(rule("genshin", "standard"), &with_count(20, false)).worst,
            70
        );
        let open = pulls_for_featured(character, &PityTrack::default());
        assert!(f64::from(open.typical) > expected_pulls_to_five_star(character, 0));
        assert!(open.typical < open.worst);
        let sure = pulls_for_featured(character, &with_count(0, true));
        assert_eq!(
            f64::from(sure.typical),
            js_round(expected_pulls_to_five_star(character, 0))
        );
        assert_eq!(pulls_for_featured(character, &with_count(150, true)).worst, 1);
    }

    #[test]
    fn averages_logged_pity_and_counts_fifty_fifties() {
        let character = rule("genshin", "character");
        let mut track = record_five_star(&PityTrack::default(), character, entry("a", 1, 80, Some(false)));
        track = record_five_star(&track, character, entry("b", 2, 60, None));
        track = record_five_star(&track, character, entry("c", 3, 70, Some(true)));
        assert_eq!(
            pity_stats(&track),
            PityStats {
                five_stars: 3,
                average_pity: Some(70.0),
                won: 1,
                lost: 1
            }
        );
        assert_eq!(pity_stats(&PityTrack::default()).average_pity, None);
    }

    #[test]
    fn drops_prototype_keys_and_rejects_bad_tracks() {
        let bad: Value =
            serde_json::from_str(r#"{"tracks":{"__proto__":{"count":1,"guaranteed":false,"log":[]}}}"#).unwrap();
        assert!(GamePity::parse(&bad).unwrap().tracks.is_empty());
        assert!(GamePity::parse(&json!({ "tracks": { "character": { "count": 999 } } })).is_err());
        assert!(GamePity::parse(&json!({ "tracks": { "Character": { "count": 1 } } })).is_err());
        assert!(GamePity::parse(&json!({ "tracks": { "character": { "count": -4 } } })).is_err());
        let ok = GamePity::parse(&json!({ "tracks": { "weapon": { "count": 3 }, "character": { "count": 12, "guaranteed": true, "log": [] } } }))
            .unwrap();
        assert_eq!(ok.tracks.keys().collect::<Vec<_>>(), ["weapon", "character"]);
        assert_eq!(track_of(Some(&ok), "character").count, 12);
        assert_eq!(track_of(Some(&ok), "bangboo"), PityTrack::default());
    }

    #[test]
    fn the_chance_of_the_featured_five_star_rises_to_certainty() {
        let character = rule("genshin", "character");
        assert_eq!(chance_of_featured(character, 0, false, 0.0), 0.0);
        assert!((chance_of_featured(character, 0, false, 180.0) - 1.0).abs() < 1e-9);
        let ninety = chance_of_featured(character, 0, false, 90.0);
        assert!((0.55..0.7).contains(&ninety));
        assert!(chance_of_featured(character, 0, false, 60.0) < ninety);
        assert!((chance_of_featured(character, 89, true, 1.0) - 1.0).abs() < 1e-9);
        assert!((chance_of_featured(character, 89, false, 1.0) - 0.55).abs() < 1e-6);
        assert!((chance_of_featured(rule("genshin", "standard"), 0, false, 90.0) - 1.0).abs() < 1e-9);
    }
}
