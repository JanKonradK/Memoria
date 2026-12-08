//! Every JSON file under `app/src/data` is embedded and reads cleanly: no
//! entry skipped, no record rejected, and each link index exactly what
//! `scripts/build-link-index.mjs` would write from the other catalogs.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use memoria_catalogs::achievements::{ACHIEVEMENT_GAMES, achievement_catalog, achievement_files, tier_a, tier_a_from};
use memoria_catalogs::feed::{archive_files, duplicate_identities, parse_archive, seed_feed, version_history};
use memoria_catalogs::links::{build_link_index, link_files, link_index};
use memoria_catalogs::quests::{quest_catalog, quest_files};
use serde_json::Value;

fn data_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../app/src/data")
}

/// Every `.json` under `dir`, as a `/`-separated path relative to the data folder.
fn json_on_disk(dir: &Path, prefix: &str, out: &mut BTreeSet<String>) {
    for entry in fs::read_dir(dir).expect("a readable data folder") {
        let path = entry.expect("a readable entry").path();
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .expect("a UTF-8 name")
            .to_owned();
        let relative = if prefix.is_empty() {
            name
        } else {
            format!("{prefix}/{name}")
        };
        if path.is_dir() {
            json_on_disk(&path, &relative, out);
        } else if relative.ends_with(".json") {
            out.insert(relative);
        }
    }
}

fn raw(path: &str) -> Value {
    serde_json::from_str(&fs::read_to_string(data_dir().join(path)).expect("a readable file")).expect("valid JSON")
}

fn is_day(value: &str) -> bool {
    value.len() == 10 && value.as_bytes()[4] == b'-' && value.as_bytes()[7] == b'-'
}

#[test]
fn embeds_every_json_file_under_app_src_data() {
    let mut on_disk = BTreeSet::new();
    json_on_disk(&data_dir(), "", &mut on_disk);
    let singles = ["achievements/tier-a.json", "feed/current.json", "feed/history.json"];
    let embedded: BTreeSet<String> = [quest_files(), achievement_files(), archive_files(), link_files()]
        .into_iter()
        .flatten()
        .map(|file| file.path.to_owned())
        .chain(singles.map(str::to_owned))
        .collect();
    assert_eq!(embedded, on_disk);
    assert_eq!(on_disk.len(), 31);
}

#[test]
fn reads_every_quest_catalog_without_skipping_an_entry() {
    assert_eq!(quest_files().len(), 10);
    for file in quest_files() {
        let catalog = quest_catalog(file.key).unwrap();
        assert_eq!(catalog.skipped, 0, "{}", file.path);
        let entries = raw(file.path)["quests"].as_array().unwrap().len();
        assert_eq!(catalog.quests.len(), entries, "{}", file.path);
        assert!(!catalog.quests.is_empty(), "{}", file.path);
        assert!(catalog.reviewed.as_deref().is_some_and(is_day), "{}", file.path);
    }
}

#[test]
fn gives_an_empty_catalog_for_a_preset_without_one() {
    let catalog = quest_catalog("no-such-preset").unwrap();
    assert!(catalog.quests.is_empty() && catalog.skipped == 0 && catalog.reviewed.is_none());
    assert!(achievement_catalog("nikke").unwrap().achievements.is_empty());
    assert_eq!(link_index("nikke").unwrap(), None);
}

#[test]
fn reads_every_achievement_catalog_without_skipping_an_entry() {
    let keys: Vec<&str> = achievement_files().iter().map(|file| file.key).collect();
    let mut games = ACHIEVEMENT_GAMES.to_vec();
    games.sort_unstable();
    assert_eq!(keys, games);
    for file in achievement_files() {
        let catalog = achievement_catalog(file.key).unwrap();
        assert_eq!(catalog.skipped, 0, "{}", file.path);
        let entries = raw(file.path)["achievements"].as_array().unwrap().len();
        assert_eq!(catalog.achievements.len(), entries, "{}", file.path);
        assert!(!catalog.categories.is_empty() && !catalog.categories.iter().any(|name| name == "Other"));
        assert_eq!(catalog.tier_a_from.as_deref(), tier_a_from(file.key), "{}", file.path);
        assert!(catalog.reviewed.as_deref().is_some_and(is_day), "{}", file.path);
    }
}

#[test]
fn reads_the_tier_a_overlay() {
    let overlay = tier_a().unwrap();
    assert_eq!(overlay.v, 1);
    assert_eq!(overlay.games.by_game().map(|(game, _)| game), ACHIEVEMENT_GAMES);
}

#[test]
fn reads_every_seed_event_and_code() {
    let feed = seed_feed().unwrap();
    let current = raw("feed/current.json");
    assert_eq!(feed.skipped, 0);
    assert_eq!(feed.events.len(), current["events"].as_array().unwrap().len());
    assert_eq!(feed.codes.len(), current["codes"].as_array().map_or(0, Vec::len));
    assert!(duplicate_identities(&feed.events).is_empty());
    assert!(is_day(&feed.updated));
    assert!(!feed.events.is_empty());
}

#[test]
fn reads_the_version_history_with_every_archive_file() {
    let mut archived = 0;
    for file in archive_files() {
        archived += parse_archive(file.path, file.json).unwrap().len();
    }
    assert_eq!(archive_files().len(), 10);
    let history = version_history().unwrap();
    assert_eq!(history.archive.len(), archived);
    assert!(!history.versions.is_empty());
    assert!(
        history
            .versions
            .iter()
            .all(|version| history.games.contains_key(&version.game))
    );
}

#[test]
fn rebuilds_every_link_index_byte_for_byte() {
    let feed = seed_feed().unwrap();
    assert_eq!(link_files().len(), ACHIEVEMENT_GAMES.len());
    for file in link_files() {
        let bundled = link_index(file.key).unwrap().expect("a link index");
        let quests = quest_catalog(file.key).unwrap().quests;
        let achievements = achievement_catalog(file.key).unwrap().achievements;
        let built = build_link_index(
            file.key,
            &bundled.r,
            &feed.events,
            &quests,
            &achievements,
            tier_a_from(file.key),
        );
        assert!(built.missing.is_empty(), "{}: {:?}", file.path, built.missing);
        assert_eq!(built.index, bundled, "{}", file.path);
        assert_eq!(
            format!("{}\n", serde_json::to_string(&built.index).unwrap()),
            file.json,
            "{}",
            file.path
        );
    }
}
