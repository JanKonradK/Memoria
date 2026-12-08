//! The Quests catalogs, `quests/<preset>.json` (`CatalogQuestSchema` in
//! `shared/src/quests.ts`, loaded like `app/src/data/quest-catalogs.ts`).

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::check::{Check, ensure, is_https_url, is_quest_id, length, lenient, max_length, text, texts};
use crate::{BundledFile, CatalogError, bundled, find, parse_json};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum QuestKind {
    Main,
    Story,
    World,
    Side,
    Event,
}

/// One part a player ticks off. Nullable fields read absent as None and write null.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct QuestPart {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub characters: Vec<String>,
    #[serde(default)]
    pub note: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CatalogQuest {
    pub id: String,
    pub kind: QuestKind,
    #[serde(default)]
    pub series: Option<String>,
    pub title: String,
    #[serde(default)]
    pub region: Option<String>,
    #[serde(default)]
    pub version: Option<String>,
    #[serde(default)]
    pub summary: Option<String>,
    #[serde(default)]
    pub start: Option<String>,
    #[serde(default)]
    pub characters: Vec<String>,
    #[serde(default)]
    pub requires: Vec<String>,
    pub parts: Vec<QuestPart>,
    #[serde(default)]
    pub url: Option<String>,
}

impl QuestPart {
    fn validate(&mut self) -> Check {
        length(&self.id, 1, 60, "part id")?;
        text(&mut self.title, 300, "part title")?;
        texts(&mut self.characters, 20, 100, "part characters")?;
        max_length(self.note.as_deref(), 400, "part note")
    }
}

impl CatalogQuest {
    /// `CatalogQuestSchema`; text fields come out trimmed, as zod returns them.
    pub fn validate(&mut self) -> Check {
        ensure(is_quest_id(&self.id), "id")?;
        max_length(self.series.as_deref(), 200, "series")?;
        text(&mut self.title, 300, "title")?;
        max_length(self.region.as_deref(), 120, "region")?;
        max_length(self.version.as_deref(), 20, "version")?;
        max_length(self.summary.as_deref(), 400, "summary")?;
        max_length(self.start.as_deref(), 400, "start")?;
        texts(&mut self.characters, 30, 100, "characters")?;
        ensure(
            self.requires.len() <= 20 && self.requires.iter().all(|id| is_quest_id(id)),
            "requires",
        )?;
        ensure((1..=200).contains(&self.parts.len()), "parts")?;
        self.parts.iter_mut().try_for_each(QuestPart::validate)?;
        ensure(self.url.as_deref().is_none_or(is_https_url), "url")
    }
}

/// One preset's catalog, as `loadQuestCatalog` gives it.
#[derive(Debug, Clone, PartialEq)]
pub struct QuestCatalog {
    pub key: String,
    pub reviewed: Option<String>,
    pub quests: Vec<CatalogQuest>,
    /// Entries that failed validation or repeated an id, left out.
    pub skipped: usize,
}

/// Reads a catalog file entry by entry, so one bad entry costs only itself.
pub fn parse_quest_catalog(key: &str, file: &str, json: &str) -> Result<QuestCatalog, CatalogError> {
    let raw: Value = parse_json(file, json)?;
    let (quests, skipped) = lenient(raw.get("quests"), CatalogQuest::validate, |quest: &CatalogQuest| {
        Some(quest.id.clone())
    });
    let reviewed = raw.get("reviewed").and_then(Value::as_str).map(str::to_owned);
    Ok(QuestCatalog {
        key: key.to_owned(),
        reviewed,
        quests,
        skipped,
    })
}

/// The bundled catalog of a preset; an empty one for a preset without a file.
pub fn quest_catalog(key: &str) -> Result<QuestCatalog, CatalogError> {
    match find(bundled::QUEST_FILES, key) {
        Some(file) => parse_quest_catalog(key, file.path, file.json),
        None => Ok(QuestCatalog {
            key: key.to_owned(),
            reviewed: None,
            quests: Vec::new(),
            skipped: 0,
        }),
    }
}

/// Every bundled quest catalog file, by key.
pub fn quest_files() -> &'static [BundledFile] {
    bundled::QUEST_FILES
}
