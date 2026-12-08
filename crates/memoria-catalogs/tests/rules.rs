//! The zod rules and loader behaviour, on hand-made catalogs.

use memoria_catalogs::BundledFile;
use memoria_catalogs::achievements::{parse_achievement_catalog, parse_tier_a};
use memoria_catalogs::feed::{SeedFeed, parse_seed_feed, parse_version_history};
use memoria_catalogs::links::{build_link_index, parse_link_index};
use memoria_catalogs::quests::parse_quest_catalog;
use serde_json::{Value, json};

fn ids<T>(items: &[T], id: impl Fn(&T) -> &str) -> Vec<String> {
    items.iter().map(|item| id(item).to_owned()).collect()
}

mod quests {
    use super::*;

    fn quest(id: &str, extra: Value) -> Value {
        let mut quest = json!({ "id": id, "kind": "main", "title": "Act", "parts": [{ "id": "p1", "title": "Part" }] });
        quest
            .as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        quest
    }

    #[test]
    fn skips_and_counts_bad_or_repeated_entries() {
        let json = json!({ "reviewed": "2026-01-01", "quests": [
            quest("a", json!({ "title": "  Act I  ", "region": null, "series": null })),
            quest("a", json!({})),
            quest("-bad", json!({})),
            quest("b", json!({ "parts": [] })),
            quest("c", json!({ "kind": "boss" })),
            quest("d", json!({ "url": "http://example.com/d" })),
            quest("e", json!({ "title": "   " })),
            quest("e", json!({ "url": "https://example.com/e" })),
        ]});
        let catalog = parse_quest_catalog("test", "test.json", &json.to_string()).unwrap();
        assert_eq!(ids(&catalog.quests, |quest| &quest.id), ["a", "e"]);
        assert_eq!(catalog.skipped, 6);
        assert_eq!(catalog.quests[0].title, "Act I");
        assert_eq!(catalog.reviewed.as_deref(), Some("2026-01-01"));
    }

    #[test]
    fn counts_lengths_in_utf16_code_units() {
        let at_limit = "😀".repeat(30);
        let over = format!("{at_limit}a");
        let json = json!({ "quests": [
            quest("a", json!({ "parts": [{ "id": at_limit, "title": "x" }] })),
            quest("b", json!({ "parts": [{ "id": over, "title": "x" }] })),
        ]});
        let catalog = parse_quest_catalog("test", "test.json", &json.to_string()).unwrap();
        assert_eq!(ids(&catalog.quests, |quest| &quest.id), ["a"]);
        assert_eq!(catalog.reviewed, None);
    }

    #[test]
    fn reads_a_file_without_quests_as_empty_and_rejects_bad_json() {
        let catalog = parse_quest_catalog("test", "test.json", r#"{"quests": 5}"#).unwrap();
        assert!(catalog.quests.is_empty() && catalog.skipped == 0);
        assert!(parse_quest_catalog("test", "test.json", "{").is_err());
    }
}

mod achievements {
    use super::*;

    #[test]
    fn applies_the_link_rules_and_known_categories() {
        let json = json!({ "categories": ["Wonders", "  ", 5], "tierAFrom": "v7", "achievements": [
            { "id": "1", "title": "One", "cat": 0 },
            { "id": "2", "title": "Two", "cat": 3 },
            { "id": "3", "title": "Three", "cat": " Named " },
            { "id": "4", "title": "Four", "cat": 0, "part": "p" },
            { "id": "5", "title": "Five", "cat": 0, "quest": "q" },
            { "id": "6", "title": "Six", "cat": 0, "grant": "auto" },
            { "id": "7", "title": "Seven", "cat": 0, "hidden": false },
            { "id": "a b", "title": "Space", "cat": 0 },
            { "id": "9", "title": "Nine", "cat": 1000 },
            { "id": "8", "title": "Eight", "cat": 1, "quest": "q", "part": "p", "conf": "data", "grant": "action", "ver": null },
            { "id": "1", "title": "Again", "cat": 0 },
        ]});
        let catalog = parse_achievement_catalog("genshin", "test.json", &json.to_string()).unwrap();
        assert_eq!(catalog.categories, ["Wonders", "Other", "Other"]);
        assert_eq!(ids(&catalog.achievements, |ach| &ach.id), ["1", "3", "8"]);
        assert_eq!(catalog.skipped, 8);
        assert_eq!(catalog.tier_a_from, None);
        let names: Vec<&str> = catalog
            .achievements
            .iter()
            .map(|ach| catalog.category_of(ach))
            .collect();
        assert_eq!(names, ["Wonders", "Named", "Other"]);
    }

    fn overlay(genshin: Value) -> String {
        json!({ "v": 1, "games": { "genshin": genshin, "hsr": [], "zzz": [], "wuwa": [] } }).to_string()
    }

    #[test]
    fn reads_the_tier_a_overlay_strictly() {
        let ok = parse_tier_a(
            "t",
            &overlay(json!([{ "id": "1", "quest": "q", "tip": " Talk first. " }])),
        )
        .unwrap();
        assert_eq!(ok.games.genshin[0].tip, "Talk first.");
        let entry = |extra: Value| {
            let mut entry = json!({ "id": "1", "quest": "q", "tip": "t" });
            entry
                .as_object_mut()
                .unwrap()
                .extend(extra.as_object().unwrap().clone());
            entry
        };
        for bad in [
            overlay(json!([entry(json!({ "extra": 1 }))])),
            overlay(json!([entry(json!({})), entry(json!({}))])),
            overlay(json!([entry(json!({ "quest": "Q" }))])),
            overlay(json!([entry(json!({ "tip": " " }))])),
            json!({ "v": 2, "games": { "genshin": [], "hsr": [], "zzz": [], "wuwa": [] } }).to_string(),
            json!({ "v": 1, "games": { "genshin": [], "hsr": [], "zzz": [] } }).to_string(),
            json!({ "v": 1, "games": { "genshin": [], "hsr": [], "zzz": [], "wuwa": [], "nikke": [] } }).to_string(),
        ] {
            assert!(parse_tier_a("t", &bad).is_err(), "{bad}");
        }
    }
}

mod feed {
    use super::*;

    fn event(extra: Value) -> Value {
        let mut event = json!({
            "game": "genshin", "name": "Lantern Rite", "type": "event",
            "start": "2026-03-01 10:00", "end": "2026-03-15 03:59:59", "sourceKey": "lantern",
        });
        event
            .as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        event
    }

    fn feed(events: Vec<Value>, codes: Value) -> SeedFeed {
        let json = json!({ "updated": "2026-01-01", "withdrawn": ["old"], "events": events, "codes": codes });
        parse_seed_feed("current.json", &json.to_string()).unwrap()
    }

    fn accepts(extra: Value) -> bool {
        feed(vec![event(extra)], json!([])).skipped == 0
    }

    #[test]
    fn reads_server_times_as_luxon_does() {
        assert!(accepts(json!({ "start": "2024-02-29 00:00" })));
        assert!(accepts(json!({ "end": "2026-02-28 24:00" })));
        assert!(accepts(json!({ "end": "2026-02-28 24:00:00" })));
        for bad in [
            "2026-02-29 00:00",
            "2026-02-30 10:00",
            "2026-02-28 24:01",
            "2026-02-28 10:00:60",
            "2026-02-28T10:00",
        ] {
            assert!(!accepts(json!({ "start": bad })), "{bad}");
        }
    }

    #[test]
    fn accepts_zones_luxon_can_set() {
        for zone in [
            "UTC",
            "utc+8",
            "UTC-03:30",
            "Asia/Shanghai",
            "Etc/GMT-1",
            "America/New_York",
        ] {
            assert!(
                accepts(json!({ "timezone": zone, "startTimezone": zone, "endTimezone": zone })),
                "{zone}"
            );
        }
        for zone in ["", "Mars/Olympus", "UTC+8:5"] {
            assert!(!accepts(json!({ "timezone": zone })), "{zone}");
        }
    }

    #[test]
    fn checks_the_tree_and_reward_fields() {
        assert!(accepts(
            json!({ "flagship": true, "passive": true, "family": "genshin:lantern-rite" })
        ));
        assert!(accepts(
            json!({ "quest": { "id": "archon-ch1-act1", "part": "1" }, "reward": 1_000_000 })
        ));
        for bad in [
            json!({ "flagship": false }),
            json!({ "passive": false }),
            json!({ "family": "Genshin:x" }),
            json!({ "quest": { "id": "x", "part": "" } }),
            json!({ "reward": 0 }),
            json!({ "reward": 1.5 }),
            json!({ "type": "raid" }),
            json!({ "bannerKind": "pet" }),
            json!({ "sourceKey": "" }),
        ] {
            assert!(!accepts(bad.clone()), "{bad}");
        }
    }

    #[test]
    fn keeps_one_event_per_game_and_source_key() {
        let events = vec![
            event(json!({})),
            event(json!({ "name": "Again" })),
            event(json!({ "game": "hsr" })),
            event(json!({})),
        ];
        let feed = feed(events, json!([]));
        assert_eq!(ids(&feed.events, |event| &event.game), ["genshin", "hsr"]);
        assert_eq!(feed.events[0].name, "Lantern Rite");
        assert_eq!(feed.skipped, 2);
        assert_eq!(feed.withdrawn, ["old"]);
    }

    #[test]
    fn validates_reward_codes_one_by_one() {
        let code = |extra: Value| {
            let mut code = json!({ "game": "genshin", "code": "GENSHINGIFT", "rewards": "60 Primogems" });
            code.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
            code
        };
        let feed = feed(
            vec![],
            json!([
                code(
                    json!({ "expiresAt": "2026-12-31T23:59:59+08:00", "redeemUrl": "https://genshin.hoyoverse.com/gift" })
                ),
                code(json!({ "expiresAt": "2026-12-31T23:59:59.123Z" })),
                code(json!({})),
                code(json!({ "code": "AB" })),
                code(json!({ "code": "BAD-CODE" })),
                code(json!({ "expiresAt": "2026-12-31 23:59:59Z" })),
                code(json!({ "expiresAt": "2026-12-31T23:59:59" })),
                code(json!({ "expiresAt": "2026-02-30T00:00:00Z" })),
                code(json!({ "expiresAt": "2026-12-31T23:59Z" })),
                code(json!({ "expiresAt": "2026-12-31T23:59:59+0800" })),
                code(json!({ "expiresAt": "2026-12-31T23:59:59+24:00" })),
                code(json!({ "redeemUrl": "http://genshin.hoyoverse.com/gift" })),
            ]),
        );
        assert_eq!(feed.codes.len(), 3);
        assert_eq!(feed.skipped, 9);
    }

    #[test]
    fn reads_missing_or_null_renames_as_none() {
        for renamed in [Value::Null, json!({})] {
            let json = json!({ "updated": "2026-01-01", "withdrawn": [], "events": [], "renamed": renamed });
            assert!(
                parse_seed_feed("current.json", &json.to_string())
                    .unwrap()
                    .renamed
                    .is_empty()
            );
        }
        let json = json!({ "updated": "2026-01-01", "withdrawn": [], "renamed": { "a": "b" } });
        assert_eq!(
            parse_seed_feed("current.json", &json.to_string()).unwrap().renamed["a"],
            "b"
        );
        assert!(parse_seed_feed("current.json", r#"{"withdrawn": []}"#).is_err());
    }

    fn history(version: Value) -> String {
        json!({
            "reviewed": "2026-01-01",
            "games": { "genshin": { "currency": "Primogems", "pullCost": 160 }, "nikke": { "currency": "Gems", "pullCost": null } },
            "versions": [version],
            "archiveSince": "2024-01-01",
            "archive": [event(json!({ "sourceKey": "stale" }))],
        })
        .to_string()
    }

    fn version(extra: Value) -> Value {
        let mut version = json!({
            "game": "genshin", "version": "6.3", "start": "2026-01-14", "end": null,
            "currency": { "total": null, "basis": "official" },
        });
        version
            .as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        version
    }

    fn archive(path: &'static str, json: &'static str) -> BundledFile {
        BundledFile {
            key: "genshin",
            path,
            json,
        }
    }

    #[test]
    fn replaces_the_archive_with_the_archive_files() {
        let one = event(json!({ "sourceKey": "one" })).to_string();
        let files = [
            archive("feed/archive/a.json", Box::leak(format!("[{one}]").into_boxed_str())),
            archive("feed/archive/b.json", r#"{"not": "an array"}"#),
        ];
        let read = parse_version_history(&history(version(json!({}))), &files).unwrap();
        assert_eq!(ids(&read.archive, |event| &event.source_key), ["one"]);
        assert_eq!(read.games["nikke"].pull_cost, None);
        assert!(
            parse_version_history(&history(version(json!({}))), &[])
                .unwrap()
                .archive
                .is_empty()
        );
    }

    #[test]
    fn fails_the_whole_history_on_one_bad_record() {
        let parse = |version: Value| parse_version_history(&history(version), &[]);
        assert!(
            parse(version(
                json!({ "phases": [{ "phase": 1, "featured": ["Neuvillette"] }] })
            ))
            .is_ok()
        );
        for bad in [
            json!({ "start": "2026-1-14" }),
            json!({ "currency": { "basis": "official" } }),
            json!({ "currency": { "total": 10_000_001, "basis": "official" } }),
            json!({ "currency": { "total": 1, "basis": "guess" } }),
            json!({ "phases": [{ "phase": 5 }] }),
            json!({ "sources": [{ "label": "Notice", "url": "ftp://example.com" }] }),
        ] {
            assert!(parse(version(bad.clone())).is_err(), "{bad}");
        }
        let without_pull_cost = history(version(json!({}))).replace(r#","pullCost":160"#, "");
        assert!(parse_version_history(&without_pull_cost, &[]).is_err());
        let bad_event = event(json!({ "start": "2026-02-30 10:00" })).to_string();
        let files = [archive(
            "feed/archive/a.json",
            Box::leak(format!("[{bad_event}]").into_boxed_str()),
        )];
        assert!(parse_version_history(&history(version(json!({}))), &files).is_err());
    }
}

mod links {
    use super::*;

    fn index(extra: Value) -> String {
        let mut index = json!({ "v": 1, "r": "rev", "q": { "a": [2, 1] }, "f": {}, "e": { "k": "a|1" } });
        index
            .as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        index.to_string()
    }

    #[test]
    fn validates_the_index_whole() {
        let ok = parse_link_index("links.json", &index(json!({ "tierAFrom": "7.3" }))).unwrap();
        assert_eq!(ok.q["a"], [2, 1]);
        assert_eq!(ok.tier_a_from.as_deref(), Some("7.3"));
        let long_part = format!("a|{}", "x".repeat(61));
        for bad in [
            json!({ "v": 2 }),
            json!({ "r": "" }),
            json!({ "q": { "-a": [1, 0] } }),
            json!({ "q": { "a": [-1, 0] } }),
            json!({ "f": { "genshin": [1, 0] } }),
            json!({ "e": { "k": "a|1|2" } }),
            json!({ "e": { "k": long_part } }),
            json!({ "e": { "": "a" } }),
            json!({ "tierAFrom": "7.3.0.0.1" }),
        ] {
            assert!(parse_link_index("links.json", &index(bad.clone())).is_err(), "{bad}");
        }
    }

    #[test]
    fn builds_links_and_counts_like_the_release_script() {
        let quests = json!({ "quests": [
            { "id": "a", "kind": "main", "title": "A", "parts": [{ "id": "1", "title": "One" }, { "id": "2", "title": "Two" }] },
            { "id": "b", "kind": "main", "title": "B", "parts": [{ "id": "1", "title": "One" }] },
        ]});
        let quests = parse_quest_catalog("genshin", "q.json", &quests.to_string())
            .unwrap()
            .quests;
        let achievements = json!({ "categories": ["C"], "achievements": [
            { "id": "1", "title": "x", "cat": 0, "quest": "a", "conf": "data", "grant": "auto" },
            { "id": "2", "title": "x", "cat": 0, "quest": "a", "part": "2", "conf": "curated", "grant": "action" },
            { "id": "3", "title": "x", "cat": 0, "quest": "a", "part": "9", "conf": "data" },
            { "id": "4", "title": "x", "cat": 0, "quest": "z", "conf": "data" },
            { "id": "5", "title": "x", "cat": 0, "family": "genshin:rite", "conf": "data", "grant": "action" },
            { "id": "6", "title": "x", "cat": 0 },
        ]});
        let achievements = parse_achievement_catalog("genshin", "a.json", &achievements.to_string())
            .unwrap()
            .achievements;
        let event = |key: &str, game: &str, quest: Value| {
            json!({ "game": game, "name": "E", "type": "event", "start": "2026-01-01 10:00",
                    "end": "2026-01-02 10:00", "sourceKey": key, "quest": quest })
        };
        let events = json!({ "updated": "2026-01-01", "withdrawn": [], "events": [
            event("e1", "genshin", json!({ "id": "a" })),
            event("e2", "genshin", json!({ "id": "a", "part": "2" })),
            event("e3", "genshin", json!({ "id": "a", "part": "9" })),
            event("e4", "genshin", json!({ "id": "nope" })),
            event("e5", "hsr", json!({ "id": "nope" })),
            json!({ "game": "genshin", "name": "E", "type": "event", "start": "2026-01-01 10:00",
                   "end": "2026-01-02 10:00", "sourceKey": "e6" }),
        ]});
        let events = parse_seed_feed("current.json", &events.to_string()).unwrap().events;
        let built = build_link_index("genshin", "rev", &events, &quests, &achievements, Some("7.3"));
        assert_eq!(built.missing, ["e3", "e4", "ach:3", "ach:4"]);
        assert_eq!(
            serde_json::to_value(&built.index).unwrap(),
            json!({ "v": 1, "r": "rev", "q": { "a": [2, 1] }, "f": { "genshin:rite": [1, 1] },
                    "e": { "e1": "a", "e2": "a|2" }, "tierAFrom": "7.3" })
        );
        let untagged = build_link_index("genshin", "rev", &events, &quests, &achievements, Some(""));
        assert_eq!(untagged.index.tier_a_from, None);
    }
}
