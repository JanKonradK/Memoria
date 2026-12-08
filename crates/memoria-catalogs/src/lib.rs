//! Memoria's bundled catalogs: the JSON under `app/src/data`, embedded at
//! build time (no second copy) and read the way the app reads it.
//!
//! | module | files | read like |
//! |---|---|---|
//! | [`quests`] | `quests/<preset>.json` | `loadQuestCatalog`: entry by entry, a bad or repeated entry skipped and counted |
//! | [`achievements`] | `achievements/<game>.json`, `tier-a.json` | `loadAchievementCatalog`; `TierAOverlaySchema` (strict) |
//! | [`feed`] | `feed/current.json`, `feed/history.json`, `feed/archive/<game>.json` | `PublicFeedEventSchema` per event; `VersionHistorySchema` whole |
//! | [`links`] | `links/<game>.json` | `LinkIndexSchema` |
//!
//! Validation mirrors the zod schemas in `shared/src`: lengths count UTF-16
//! code units, text fields are trimmed, and unknown keys are ignored except
//! where the schema is strict.

mod check;

pub mod achievements;
pub mod feed;
pub mod links;
pub mod quests;

/// One embedded data file.
#[derive(Debug, Clone, Copy)]
pub struct BundledFile {
    /// The file name without `.json`: the preset or game key.
    pub key: &'static str,
    /// The path under `app/src/data`.
    pub path: &'static str,
    pub json: &'static str,
}

mod bundled {
    use super::BundledFile;
    include!(concat!(env!("OUT_DIR"), "/bundled.rs"));
}

/// A data file that cannot be read at all. A bad entry in a lenient catalog is
/// skipped and counted instead.
#[derive(Debug, thiserror::Error)]
pub enum CatalogError {
    #[error("{file} is not valid JSON: {source}")]
    Json {
        file: String,
        #[source]
        source: serde_json::Error,
    },
    #[error("{file}: {message}")]
    Invalid { file: String, message: String },
}

fn parse_json<T: serde::de::DeserializeOwned>(file: &str, json: &str) -> Result<T, CatalogError> {
    serde_json::from_str(json).map_err(|source| CatalogError::Json {
        file: file.to_owned(),
        source,
    })
}

fn invalid(file: &str, message: impl Into<String>) -> CatalogError {
    CatalogError::Invalid {
        file: file.to_owned(),
        message: message.into(),
    }
}

fn find(files: &'static [BundledFile], key: &str) -> Option<&'static BundledFile> {
    files.iter().find(|file| file.key == key)
}
