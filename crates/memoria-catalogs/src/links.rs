//! The always-loaded link indexes, `links/<game>.json` (`LinkIndexSchema` and
//! `buildLinkIndex` in `shared/src/link-index.ts`, loaded like
//! `app/src/data/link-indexes.ts`).
//!
//! Maps are [`BTreeMap`]s: code point order, which is the JS build's UTF-16
//! order for every key without characters above U+FFFF.

use std::collections::{BTreeMap, HashMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::achievements::{ACHIEVEMENT_GAMES, CatalogAchievement, Grant};
use crate::check::{Check, ensure, is_family, is_quest_id, is_quest_ref, is_version, length};
use crate::feed::PublicFeedEvent;
use crate::quests::CatalogQuest;
use crate::{BundledFile, CatalogError, bundled, find, invalid, parse_json};

/// [linked achievements, of them Tier A missables (`grant: 'action'`)].
pub type LinkCounts = [u32; 2];

/// One game's link index.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LinkIndex {
    pub v: u8,
    /// The feed revision it was built from.
    pub r: String,
    /// Quest id → counts.
    pub q: BTreeMap<String, LinkCounts>,
    /// Event family → counts.
    pub f: BTreeMap<String, LinkCounts>,
    /// Feed sourceKey → the quest, or `quest|part`, it rewards.
    pub e: BTreeMap<String, String>,
    /// The first version whose missables were reviewed by hand.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tier_a_from: Option<String>,
}

impl LinkIndex {
    /// `LinkIndexSchema`.
    pub fn validate(&self) -> Check {
        ensure(self.v == 1, "v")?;
        length(&self.r, 1, 80, "r")?;
        ensure(self.q.keys().all(|quest| is_quest_id(quest)), "q")?;
        ensure(self.f.keys().all(|family| is_family(family)), "f")?;
        for (source_key, quest) in &self.e {
            length(source_key, 1, 300, "e")?;
            ensure(is_quest_ref(quest), "e")?;
        }
        ensure(self.tier_a_from.as_deref().is_none_or(is_version), "tierAFrom")
    }
}

/// Reads and validates one link index file, whole.
pub fn parse_link_index(file: &str, json: &str) -> Result<LinkIndex, CatalogError> {
    let index: LinkIndex = parse_json(file, json)?;
    index.validate().map_err(|message| invalid(file, message))?;
    Ok(index)
}

/// The bundled link index of a game; None for a game without one.
pub fn link_index(key: &str) -> Result<Option<LinkIndex>, CatalogError> {
    find(bundled::LINK_FILES, key)
        .filter(|_| ACHIEVEMENT_GAMES.contains(&key))
        .map(|file| parse_link_index(file.path, file.json))
        .transpose()
}

/// Every bundled link index file, by game.
pub fn link_files() -> &'static [BundledFile] {
    bundled::LINK_FILES
}

/// A built index and the links it left out: feed sourceKeys, and `ach:<id>`
/// for achievements, whose quest or part the catalog lacks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuiltLinkIndex {
    pub index: LinkIndex,
    pub missing: Vec<String>,
}

/// `isTrustedLink`: game data or a hand review.
fn is_trusted(achievement: &CatalogAchievement) -> bool {
    achievement.conf.is_some()
}

fn bump(counts: &mut BTreeMap<String, LinkCounts>, key: &str, tier_a: bool) {
    let entry = counts.entry(key.to_owned()).or_default();
    entry[0] += 1;
    if tier_a {
        entry[1] += 1;
    }
}

/// `buildLinkIndex`: links `game`'s feed events to catalog quests and counts
/// each quest's and family's trusted achievements. Links to a quest or part
/// the catalog lacks are reported in `missing`, never guessed.
pub fn build_link_index(
    game: &str,
    revision: &str,
    events: &[PublicFeedEvent],
    quests: &[CatalogQuest],
    achievements: &[CatalogAchievement],
    tier_a_from: Option<&str>,
) -> BuiltLinkIndex {
    // `new Map(...)`: a repeated quest id keeps its last parts.
    let catalog: HashMap<&str, HashSet<&str>> = quests
        .iter()
        .map(|quest| {
            (
                quest.id.as_str(),
                quest.parts.iter().map(|part| part.id.as_str()).collect(),
            )
        })
        .collect();
    let known = |quest: &str, part: Option<&str>| {
        catalog
            .get(quest)
            .is_some_and(|parts| part.is_none_or(|part| parts.contains(part)))
    };
    let mut missing = Vec::new();
    // A repeated sourceKey keeps its last link, as `Object.fromEntries` does.
    let mut links = BTreeMap::new();
    for event in events {
        let Some(quest) = event.quest.as_ref().filter(|_| event.game == game) else {
            continue;
        };
        if !known(&quest.id, quest.part.as_deref()) {
            missing.push(event.source_key.clone());
            continue;
        }
        let target = match &quest.part {
            Some(part) => format!("{}|{part}", quest.id),
            None => quest.id.clone(),
        };
        links.insert(event.source_key.clone(), target);
    }
    let (mut by_quest, mut by_family) = (BTreeMap::new(), BTreeMap::new());
    for achievement in achievements.iter().filter(|achievement| is_trusted(achievement)) {
        let tier_a = achievement.grant == Some(Grant::Action);
        if let Some(quest) = &achievement.quest {
            if known(quest, achievement.part.as_deref()) {
                bump(&mut by_quest, quest, tier_a);
            } else {
                missing.push(format!("ach:{}", achievement.id));
            }
        }
        if let Some(family) = &achievement.family {
            bump(&mut by_family, family, tier_a);
        }
    }
    let index = LinkIndex {
        v: 1,
        r: revision.to_owned(),
        q: by_quest,
        f: by_family,
        e: links,
        tier_a_from: tier_a_from.filter(|version| !version.is_empty()).map(str::to_owned),
    };
    BuiltLinkIndex { index, missing }
}
