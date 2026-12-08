//! The achievement catalogs, `achievements/<game>.json`, and the hand-reviewed
//! Tier A overlay, `achievements/tier-a.json` (`shared/src/achievement-catalog.ts`,
//! loaded like `app/src/data/achievement-catalogs.ts`).

use std::collections::HashSet;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::check::{
    Check, between, each, ensure, is_achievement_id, is_family, is_quest_id, is_version, length, lenient, text,
};
use crate::{BundledFile, CatalogError, bundled, find, invalid, parse_json};

/// The games with an achievement catalog (`ACHIEVEMENT_GAMES`).
pub const ACHIEVEMENT_GAMES: [&str; 4] = ["genshin", "hsr", "zzz", "wuwa"];

/// The first version whose missables were reviewed by hand, per game (`TIER_A_FROM`).
pub const TIER_A_FROM: [(&str, &str); 4] = [("genshin", "7.3"), ("hsr", "4.8"), ("zzz", "3.4"), ("wuwa", "3.9")];

/// [`TIER_A_FROM`] of one game.
pub fn tier_a_from(game: &str) -> Option<&'static str> {
    TIER_A_FROM
        .iter()
        .find(|(known, _)| *known == game)
        .map(|(_, version)| *version)
}

/// An index into the catalog's `categories`, or the category's name itself.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Category {
    Index(u16),
    Name(String),
}

/// How a linked achievement is earned: with the quest, or by something extra (a missable).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Grant {
    Auto,
    Action,
}

/// Where a link came from: game data or a hand review.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Confidence {
    Data,
    Curated,
}

/// One achievement. Optional fields are absent from the files, never null.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CatalogAchievement {
    pub id: String,
    pub title: String,
    pub cat: Category,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ver: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reward: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hidden: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quest: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub part: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub family: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grant: Option<Grant>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub conf: Option<Confidence>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tip: Option<String>,
}

impl CatalogAchievement {
    /// `CatalogAchievementSchema` with its `superRefine` link rules.
    pub fn validate(&mut self) -> Check {
        ensure(is_achievement_id(&self.id), "id")?;
        text(&mut self.title, 200, "title")?;
        match &mut self.cat {
            Category::Index(index) => between(*index, 0, 999, "cat")?,
            Category::Name(name) => text(name, 120, "cat")?,
        }
        ensure(self.ver.as_deref().is_none_or(is_version), "ver")?;
        ensure(self.reward.is_none_or(|reward| reward <= 10_000), "reward")?;
        ensure(self.hidden != Some(false), "hidden")?;
        ensure(self.quest.as_deref().is_none_or(is_quest_id), "quest")?;
        ensure(
            self.part
                .as_deref()
                .is_none_or(|part| length(part, 1, 60, "part").is_ok()),
            "part",
        )?;
        ensure(self.family.as_deref().is_none_or(is_family), "family")?;
        if let Some(tip) = &mut self.tip {
            text(tip, 200, "tip")?;
        }
        ensure(
            self.part.is_none() || self.quest.is_some(),
            "part: a part needs its quest",
        )?;
        let linked = self.quest.is_some() || self.family.is_some();
        ensure(!linked || self.conf.is_some(), "conf: a link needs its confidence")?;
        ensure(
            linked || (self.grant.is_none() && self.conf.is_none()),
            "grant: grant and conf describe a link",
        )
    }
}

/// One game's catalog, as `loadAchievementCatalog` gives it.
#[derive(Debug, Clone, PartialEq)]
pub struct AchievementCatalog {
    pub key: String,
    /// Category names; a blank or non-text one reads "Other".
    pub categories: Vec<String>,
    /// The valid entries; each `cat` index resolves to `categories`.
    pub achievements: Vec<CatalogAchievement>,
    pub reviewed: Option<String>,
    /// The first version whose missables were reviewed by hand.
    pub tier_a_from: Option<String>,
    /// Entries that failed validation, named an unknown category or repeated an id.
    pub skipped: usize,
}

impl AchievementCatalog {
    fn empty(key: &str) -> Self {
        AchievementCatalog {
            key: key.to_owned(),
            categories: Vec::new(),
            achievements: Vec::new(),
            reviewed: None,
            tier_a_from: None,
            skipped: 0,
        }
    }

    /// The category name of an entry (`achievementCategory`).
    pub fn category_of<'a>(&'a self, achievement: &'a CatalogAchievement) -> &'a str {
        match &achievement.cat {
            Category::Index(index) => self.categories.get(usize::from(*index)).map_or("Other", String::as_str),
            Category::Name(name) => name,
        }
    }
}

/// Reads a catalog file entry by entry, so one bad entry costs only itself.
pub fn parse_achievement_catalog(key: &str, file: &str, json: &str) -> Result<AchievementCatalog, CatalogError> {
    let raw: Value = parse_json(file, json)?;
    let categories: Vec<String> = raw
        .get("categories")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(|name| match name.as_str() {
            Some(name) if !memoria_core::js::js_trim(name).is_empty() => name.to_owned(),
            _ => "Other".to_owned(),
        })
        .collect();
    let known = |ach: &mut CatalogAchievement| {
        ach.validate()?;
        match ach.cat {
            Category::Index(index) => ensure(usize::from(index) < categories.len(), "cat: unknown category index"),
            Category::Name(_) => Ok(()),
        }
    };
    let (achievements, skipped) = lenient(raw.get("achievements"), known, |ach: &CatalogAchievement| {
        Some(ach.id.clone())
    });
    let text_of = |field: &str| raw.get(field).and_then(Value::as_str).map(str::to_owned);
    Ok(AchievementCatalog {
        key: key.to_owned(),
        reviewed: text_of("reviewed"),
        tier_a_from: text_of("tierAFrom").filter(|version| is_version(version)),
        categories,
        achievements,
        skipped,
    })
}

/// The bundled catalog of a game; an empty one for a game without achievements.
pub fn achievement_catalog(key: &str) -> Result<AchievementCatalog, CatalogError> {
    match find(bundled::ACHIEVEMENT_FILES, key).filter(|_| ACHIEVEMENT_GAMES.contains(&key)) {
        Some(file) => parse_achievement_catalog(key, file.path, file.json),
        None => Ok(AchievementCatalog::empty(key)),
    }
}

/// Every bundled achievement catalog file, by key (`tier-a.json` excluded).
pub fn achievement_files() -> &'static [BundledFile] {
    bundled::ACHIEVEMENT_FILES
}

/// One hand-reviewed Tier A missable: the achievement, the quest (or part)
/// whose run can miss it, and a tip in our own words.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TierAEntry {
    pub id: String,
    pub quest: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub part: Option<String>,
    pub tip: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TierAGames {
    pub genshin: Vec<TierAEntry>,
    pub hsr: Vec<TierAEntry>,
    pub zzz: Vec<TierAEntry>,
    pub wuwa: Vec<TierAEntry>,
}

impl TierAGames {
    /// Each game's entries, in [`ACHIEVEMENT_GAMES`] order.
    pub fn by_game(&self) -> [(&'static str, &[TierAEntry]); 4] {
        [
            ("genshin", &self.genshin),
            ("hsr", &self.hsr),
            ("zzz", &self.zzz),
            ("wuwa", &self.wuwa),
        ]
    }

    fn by_game_mut(&mut self) -> [(&'static str, &mut Vec<TierAEntry>); 4] {
        [
            ("genshin", &mut self.genshin),
            ("hsr", &mut self.hsr),
            ("zzz", &mut self.zzz),
            ("wuwa", &mut self.wuwa),
        ]
    }
}

/// `TierAOverlaySchema`: strict, and read whole.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TierAOverlay {
    pub v: u8,
    pub games: TierAGames,
}

impl TierAEntry {
    fn validate(&mut self) -> Check {
        ensure(is_achievement_id(&self.id), "id")?;
        ensure(is_quest_id(&self.quest), "quest")?;
        ensure(
            self.part
                .as_deref()
                .is_none_or(|part| length(part, 1, 60, "part").is_ok()),
            "part",
        )?;
        text(&mut self.tip, 200, "tip")
    }
}

pub fn parse_tier_a(file: &str, json: &str) -> Result<TierAOverlay, CatalogError> {
    let mut overlay: TierAOverlay = parse_json(file, json)?;
    let checked: Check = (|| {
        ensure(overlay.v == 1, "v")?;
        for (game, entries) in overlay.games.by_game_mut() {
            ensure(entries.len() <= 2000, game)?;
            each(entries, game, TierAEntry::validate)?;
            let mut seen = HashSet::new();
            ensure(
                entries.iter().all(|entry| seen.insert(entry.id.as_str())),
                &format!("{game}: duplicate id"),
            )?;
        }
        Ok(())
    })();
    checked.map_err(|message| invalid(file, message))?;
    Ok(overlay)
}

/// The bundled Tier A overlay.
pub fn tier_a() -> Result<TierAOverlay, CatalogError> {
    parse_tier_a("achievements/tier-a.json", bundled::TIER_A)
}
