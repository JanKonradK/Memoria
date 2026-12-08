//! Merge: `shared/test/merge.test.ts`, the ledger cases of `schema14.test.ts`, and
//! commutativity / associativity / idempotence over random documents.
//!
//! The merge works on normalized documents; normalization itself (defaults,
//! clamping, dropping future-dated rows) is out of scope here.

use memoria_core::merge::{
    COLLECTION_LIMITS, COMPLETION_RETENTION_MS, MAX_ACHIEVEMENT_ENTRIES, SETTINGS_FIELDS, TOMBSTONE_RETENTION_MS,
    TOMBSTONE_SLIM_MS, assert_state_capacity, compact_state, compact_state_with, merge_state, prune_completions,
    slim_tombstones, thin_snapshots,
};
use memoria_core::types::Snapshot;
use serde_json::{Map, Value, json};

const DAY: f64 = 86_400_000.0;
/// A fixed "now" in place of `Date.now()`.
const AT: f64 = 1_800_000_000_000.0;
const SKEW: u64 = 4_102_444_800_000;

fn snapshot_limit() -> usize {
    COLLECTION_LIMITS
        .iter()
        .find(|(name, _)| *name == "snapshots")
        .expect("a snapshot limit")
        .1
}

/// `{ ...base, ...over }` for JSON objects.
fn with(base: Value, over: Value) -> Value {
    let (Value::Object(mut base), Value::Object(over)) = (base, over) else {
        panic!("objects only")
    };
    base.extend(over);
    Value::Object(base)
}

fn state(over: Value) -> Value {
    with(
        json!({ "schemaVersion": 14, "settings": { "localTz": "UTC", "updatedAt": 0 } }),
        over,
    )
}

fn game(over: Value) -> Value {
    with(
        json!({
            "id": "g1", "name": "Testland", "short": "TL", "color": "#38bdf8", "icon": "⚔️", "platform": "both",
            "tz": "Etc/GMT-1", "dailyResetHour": 4, "weeklyResetDay": 1, "monthlyResetDay": 1,
            "paused": false, "sort": 0, "updatedAt": 1
        }),
        over,
    )
}

fn games(count: usize, prefix: &str) -> Value {
    Value::Array(
        (0..count)
            .map(|i| game(json!({ "id": format!("{prefix}{i}") })))
            .collect(),
    )
}

fn completion(id: &str, updated_at: f64) -> Value {
    json!({ "id": id, "taskId": "task", "periodKey": id, "done": true, "updatedAt": updated_at })
}

fn merged(a: &Value, b: &Value) -> Value {
    merge_state(a, b).expect("the merge fits")
}

fn ids(state: &Value, collection: &str) -> Vec<String> {
    state[collection]
        .as_array()
        .into_iter()
        .flatten()
        .map(|row| row["id"].as_str().unwrap_or_default().to_owned())
        .collect()
}

fn compacted(mut state: Value, tombstones_before: f64) -> (Value, bool) {
    let changed = compact_state(&mut state, tombstones_before);
    (state, changed)
}

mod merge_state {
    use super::*;

    #[test]
    fn rejects_an_oversized_document_without_touching_it() {
        let local = state(json!({ "games": games(101, "g") }));
        let error = assert_state_capacity(&local).expect_err("over the limit");
        assert!(error.to_string().contains("100 item limit"));
        assert!(merge_state(&local, &state(json!({}))).is_err());
        assert_eq!(local["games"].as_array().map(Vec::len), Some(101));
    }

    #[test]
    fn keeps_the_newer_row_per_id_either_way() {
        let a = state(json!({ "games": [game(json!({ "name": "Old", "updatedAt": 1 }))] }));
        let b = state(json!({ "games": [game(json!({ "name": "New", "updatedAt": 2 }))] }));
        assert_eq!(merged(&a, &b)["games"][0]["name"], "New");
        assert_eq!(merged(&b, &a)["games"][0]["name"], "New");
    }

    #[test]
    fn propagates_newer_tombstones_over_older_edits() {
        let edited = state(json!({ "games": [game(json!({ "name": "Edited", "updatedAt": 5 }))] }));
        let deleted = state(json!({ "games": [game(json!({ "deleted": true, "updatedAt": 9 }))] }));
        assert_eq!(merged(&edited, &deleted)["games"][0]["deleted"], true);
    }

    #[test]
    fn rejects_a_union_above_capacity_in_either_order() {
        let pc = state(json!({ "games": games(100, "z") }));
        let phone = state(json!({ "games": [game(json!({ "id": "a-new" }))] }));
        let expected = "Sync paused: combined games exceed the 100 item limit. Your data was kept. Export a backup from each device.";
        assert_eq!(merge_state(&pc, &phone).expect_err("over").to_string(), expected);
        assert_eq!(merge_state(&phone, &pc).expect_err("over").to_string(), expected);
    }

    #[test]
    fn merges_at_capacity_without_counting_shared_ids_twice() {
        let pc = state(json!({ "games": games(100, "g") }));
        let phone = state(json!({ "games": [
            game(json!({ "id": "g0", "name": "Updated", "updatedAt": 2 })),
            game(json!({ "id": "g1", "deleted": true, "updatedAt": 2 })),
        ] }));
        let out = merged(&pc, &phone);
        let rows = out["games"].as_array().expect("games");
        assert_eq!(rows.len(), 100);
        assert_eq!(
            rows.iter().find(|row| row["id"] == "g0").map(|row| &row["name"]),
            Some(&json!("Updated"))
        );
        assert_eq!(
            rows.iter().find(|row| row["id"] == "g1").map(|row| &row["deleted"]),
            Some(&json!(true))
        );
    }

    #[test]
    fn sorts_rows_by_id_in_code_unit_order() {
        // localeCompare would put "t1|b" after "t10"; code units put "|" (0x7C) after "0".
        let rows: Vec<Value> = ["t1|b", "t10", "T2", "é", "😀", "\u{FFFF}"]
            .iter()
            .map(|id| completion(id, 1.0))
            .collect();
        let out = merged(&state(json!({ "completions": rows })), &state(json!({})));
        assert_eq!(ids(&out, "completions"), ["T2", "t10", "t1|b", "é", "😀", "\u{FFFF}"]);
    }

    #[test]
    fn unions_snapshots_and_keeps_the_newest_200_per_resource() {
        let snaps = |prefix: &str, from: u64| -> Value {
            (0..150)
                .map(|i| json!({ "id": format!("{prefix}{i}"), "resourceId": "r1", "value": 0, "takenAt": from + i }))
                .collect()
        };
        let out = merged(
            &state(json!({ "snapshots": snaps("a", 0) })),
            &state(json!({ "snapshots": snaps("b", 1000) })),
        );
        let kept = ids(&out, "snapshots");
        assert_eq!(kept.len(), 200);
        assert_eq!(kept.iter().filter(|id| id.starts_with('b')).count(), 150);
    }

    #[test]
    fn uses_the_newer_legacy_settings_clock_without_field_clocks() {
        let a = state(json!({ "settings": { "localTz": "Europe/Warsaw", "updatedAt": 10 } }));
        let b = state(json!({ "settings": { "localTz": "UTC", "updatedAt": 3 } }));
        assert_eq!(merged(&a, &b)["settings"]["localTz"], "Europe/Warsaw");
        assert_eq!(merged(&b, &a)["settings"]["localTz"], "Europe/Warsaw");
    }

    #[test]
    fn merges_unrelated_settings_fields_without_losing_either_edit() {
        let a = state(json!({ "settings": {
            "localTz": "Europe/Warsaw", "sleepHours": 8, "fieldUpdatedAt": { "localTz": 20, "sleepHours": 1 }, "updatedAt": 20
        } }));
        let b = state(json!({ "settings": {
            "localTz": "UTC", "sleepHours": 10, "fieldUpdatedAt": { "localTz": 1, "sleepHours": 30 }, "updatedAt": 30
        } }));
        for out in [merged(&a, &b), merged(&b, &a)] {
            assert_eq!(
                (&out["settings"]["localTz"], &out["settings"]["sleepHours"]),
                (&json!("Europe/Warsaw"), &json!(10))
            );
            assert_eq!(out["settings"]["updatedAt"], 30);
            assert_eq!(out["settings"]["fieldUpdatedAt"]["sleepHours"], 30);
            assert_eq!(
                out["settings"]["fieldHlc"].as_object().map(Map::len),
                Some(SETTINGS_FIELDS.len())
            );
        }
    }

    #[test]
    fn keeps_the_newest_feed_version_and_every_read_digest() {
        let version = |seed: &str, revision: &str| json!({ "seedUpdated": seed, "generatedAt": "2026-11-01T00:00:00Z", "receivedAt": 1, "revision": revision });
        let a = state(json!({ "settings": {
            "localTz": "UTC", "updatedAt": 1, "remoteFeedVersion": version("2026-11-02", "a"),
            "catchUpSeen": { "genshin": ["v2", "v1", "v1"] }
        } }));
        let b = state(json!({ "settings": {
            "localTz": "UTC", "updatedAt": 2, "remoteFeedVersion": version("2026-11-01", "b"),
            "catchUpSeen": { "genshin": ["v3"], "hsr": ["x"] }
        } }));
        for out in [merged(&a, &b), merged(&b, &a)] {
            assert_eq!(out["settings"]["remoteFeedVersion"]["revision"], "a");
            assert_eq!(
                out["settings"]["catchUpSeen"],
                json!({ "genshin": ["v1", "v2", "v3"], "hsr": ["x"] })
            );
        }
    }

    #[test]
    fn is_idempotent() {
        let a = state(json!({ "games": [game(json!({}))] }));
        let once = merged(&a, &a);
        assert_eq!(once["games"].as_array().map(Vec::len), Some(1));
        assert_eq!(merged(&once, &once), once);
    }

    #[test]
    fn resolves_equal_timestamp_conflicts_deterministically() {
        let left = state(json!({ "games": [game(json!({ "name": "Alpha", "updatedAt": 10 }))] }));
        let right = state(json!({ "games": [game(json!({ "name": "Omega", "updatedAt": 10 }))] }));
        assert_eq!(merged(&left, &right), merged(&right, &left));
        assert_eq!(merged(&left, &right)["games"][0]["name"], "Omega");
    }

    #[test]
    fn orders_emoji_devices_by_utf16_code_units() {
        // Same wall and counter: the device decides. U+FFFF sorts after the
        // emoji's surrogate pair in UTF-16, though before it by code point.
        let row = |device: &str, name: &str| {
            game(json!({ "name": name, "hlc": { "wall": 5, "counter": 0, "device": device } }))
        };
        let emoji = state(json!({ "games": [row("📱 phone", "Emoji")] }));
        let high = state(json!({ "games": [row("\u{FFFF} tablet", "High")] }));
        assert_eq!(merged(&emoji, &high)["games"][0]["name"], "High");
        assert_eq!(merged(&high, &emoji)["games"][0]["name"], "High");
    }
}

mod compaction {
    use super::*;

    const CUTOFF: f64 = 1_000_000.0;

    #[test]
    fn drops_tombstones_older_than_the_cutoff() {
        let s = state(json!({ "games": [
            game(json!({ "id": "live", "updatedAt": CUTOFF })),
            game(json!({ "id": "old-tombstone", "deleted": true, "updatedAt": CUTOFF - 1.0 })),
            game(json!({ "id": "fresh-tombstone", "deleted": true, "updatedAt": CUTOFF })),
        ] }));
        let (out, changed) = compacted(s, CUTOFF);
        assert!(changed);
        assert_eq!(ids(&out, "games"), ["live", "fresh-tombstone"]);
    }

    #[test]
    fn keeps_completions_at_the_boundary_and_prunes_older_ones() {
        let mut s = state(json!({ "completions": [completion("old", CUTOFF - 1.0), completion("boundary", CUTOFF)] }));
        assert!(prune_completions(&mut s, CUTOFF));
        assert_eq!(ids(&s, "completions"), ["boundary"]);
        assert!(!prune_completions(&mut s, CUTOFF));
    }

    #[test]
    fn prunes_after_merge_because_a_stale_device_resurrects_rows() {
        let stale = state(json!({ "completions": [completion("stale", CUTOFF - 1.0)] }));
        let mut pruned = stale.clone();
        prune_completions(&mut pruned, CUTOFF);
        let mut out = merged(&pruned, &stale);
        assert_eq!(ids(&out, "completions"), ["stale"]);
        compact_state_with(&mut out, 0.0, CUTOFF, TOMBSTONE_RETENTION_MS - TOMBSTONE_SLIM_MS);
        assert!(ids(&out, "completions").is_empty());
    }

    #[test]
    fn still_prunes_completions_at_120_days() {
        let s = state(json!({ "completions": [
            completion("old", AT - COMPLETION_RETENTION_MS - 1000.0),
            completion("recent", AT - COMPLETION_RETENTION_MS + 1000.0),
        ] }));
        assert_eq!(
            ids(&compacted(s, AT - TOMBSTONE_RETENTION_MS).0, "completions"),
            ["recent"]
        );
    }

    #[test]
    fn reports_no_change_when_there_is_nothing_to_drop_slim_or_prune() {
        let s = state(
            json!({ "games": [game(json!({})), game(json!({ "id": "gone", "deleted": true, "updatedAt": AT }))] }),
        );
        let (out, changed) = compacted(s.clone(), AT - TOMBSTONE_RETENTION_MS);
        assert!(!changed);
        assert_eq!(out, s);
    }
}

mod tombstone_slimming {
    use super::*;

    const SLIMMED: [&str; 8] = [
        "games",
        "resources",
        "tasks",
        "completions",
        "events",
        "reminders",
        "customQuests",
        "notes",
    ];

    /// One row per slimmed collection, carrying every heavy optional field.
    fn heavy_rows(updated_at: f64, deleted: bool) -> Value {
        let meta = json!({
            "deleted": deleted, "updatedAt": updated_at,
            "hlc": { "wall": updated_at, "counter": 0, "device": "phone" }, "deviceId": "phone"
        });
        let row = |fields: Value| with(fields, meta.clone());
        state(json!({
            "games": [row(game(json!({
                "id": "g-dead", "presetKey": "genshin", "image": "data:image/png;base64,iVBORw0KGgo=",
                "notes": "old game notes", "cardLayout": [{ "id": "events" }],
                "codes": [{ "id": "code-1", "code": "GIFT2026", "addedAt": 1 }],
                "processNames": ["GenshinImpact.exe"], "titleFont": "Serif", "accountLabel": "Main EU", "server": "eu"
            })))],
            "resources": [row(json!({
                "id": "r-dead", "gameId": "g-dead", "name": "Resin", "cap": 200, "regenMinutes": 8, "reserveCap": 0,
                "sort": 0, "kind": "regen", "reserveLabel": "Spare"
            }))],
            "tasks": [
                row(json!({
                    "id": "t-check", "gameId": "g-dead", "name": "Dailies", "cadence": "daily", "intervalDays": 1,
                    "anchorAt": 0, "sort": 0, "mode": "check", "timelineMatch": "Boss", "timerStepMinutes": 5,
                    "timerDurationMinutes": 30, "timerEndsAt": null
                })),
                row(json!({
                    "id": "t-timer", "gameId": "g-dead", "name": "Dailies", "cadence": "daily", "intervalDays": 1,
                    "anchorAt": 0, "sort": 0, "mode": "timer", "timelineMatch": "Expedition",
                    "timerDurationMinutes": 45, "timerEndsAt": null
                })),
            ],
            "completions": [row(json!({
                "id": "c-dead", "taskId": "t-check", "periodKey": "p", "done": true,
                "provenance": { "kind": "manual", "observedAt": 1, "importedAt": 1 }
            }))],
            "events": [row(json!({
                "id": "e-dead", "gameId": "g-dead", "name": "Banner", "type": "banner", "start": 0, "end": 0,
                "dailyTouch": false, "notify": true, "notes": "x".repeat(5_000), "reward": 60,
                "sourceKey": "genshin:banner-1", "seedHash": "abc123"
            }))],
            "reminders": [row(json!({ "id": "m-dead", "gameId": null, "message": "Spend resin before bed", "at": 1 }))],
            "customQuests": [row(json!({
                "id": "q-dead", "gameId": "g-dead", "title": "Archon Quest", "kind": "main", "series": "Prologue",
                "characters": ["Paimon"], "parts": [{ "id": "p1", "title": "Part 1" }], "notes": "quest notes"
            }))],
            "notes": [row(json!({ "id": "n-dead", "gameId": null, "title": "Pity plan", "body": "y".repeat(5_000), "sort": 0 }))],
        }))
    }

    fn slim_of(full: &Value) -> Value {
        compacted(full.clone(), AT - TOMBSTONE_RETENTION_MS).0
    }

    #[test]
    fn keeps_every_required_field_and_the_clock_and_sheds_the_payload_after_90_days() {
        let full = heavy_rows(AT - 100.0 * DAY, true);
        let slim = slim_of(&full);
        let has = |collection: &str, index: usize, key: &str| slim[collection][index].get(key).is_some();
        for key in [
            "image",
            "notes",
            "cardLayout",
            "codes",
            "processNames",
            "titleFont",
            "accountLabel",
            "server",
        ] {
            assert!(!has("games", 0, key), "games keeps {key}");
        }
        assert!(has("games", 0, "presetKey"));
        assert!(!has("resources", 0, "reserveLabel"));
        assert!(!has("completions", 0, "provenance"));
        assert!(!has("events", 0, "reward"));
        let event = &slim["events"][0];
        assert_eq!(
            (&event["notes"], &event["sourceKey"], &event["seedHash"]),
            (&json!(""), &json!("genshin:banner-1"), &json!("abc123"))
        );
        assert_eq!(slim["reminders"][0]["message"], "");
        assert_eq!(
            (&slim["notes"][0]["title"], &slim["notes"][0]["body"]),
            (&json!(""), &json!(""))
        );
        for key in ["series", "characters", "parts", "notes"] {
            assert!(!has("customQuests", 0, key), "customQuests keeps {key}");
        }
        for key in [
            "timelineMatch",
            "timerStepMinutes",
            "timerDurationMinutes",
            "timerEndsAt",
        ] {
            assert!(!has("tasks", 0, key), "check task keeps {key}");
        }
        // A timer task infers these back on load, so they stay.
        assert!(!has("tasks", 1, "timelineMatch"));
        assert_eq!(
            (
                &slim["tasks"][1]["timerDurationMinutes"],
                &slim["tasks"][1]["timerEndsAt"]
            ),
            (&json!(45), &Value::Null)
        );

        // Whatever is kept is kept unchanged, identity and clock included.
        for collection in SLIMMED {
            for (original, slimmed) in full[collection]
                .as_array()
                .into_iter()
                .flatten()
                .zip(slim[collection].as_array().into_iter().flatten())
            {
                for (key, value) in slimmed.as_object().into_iter().flatten() {
                    if value != "" {
                        assert_eq!(Some(value), original.get(key), "{collection}.{key}");
                    }
                }
                for key in ["id", "deleted", "updatedAt", "hlc"] {
                    assert_eq!(slimmed.get(key), original.get(key), "{collection}.{key}");
                }
            }
        }
        assert!(slim.to_string().len() < full.to_string().len() / 4);
    }

    #[test]
    fn writes_a_slimmed_tombstone_once() {
        let slim = slim_of(&heavy_rows(AT - 100.0 * DAY, true));
        let (again, changed) = compacted(slim.clone(), AT - TOMBSTONE_RETENTION_MS);
        assert!(!changed);
        assert_eq!(again, slim);
        assert!(!slim_tombstones(&mut slim.clone(), AT));
    }

    #[test]
    fn leaves_live_rows_and_young_tombstones_as_they_are() {
        assert!(!compacted(heavy_rows(AT - 89.0 * DAY, true), AT - TOMBSTONE_RETENTION_MS).1);
        assert!(!slim_tombstones(&mut heavy_rows(AT - 300.0 * DAY, false), AT));
    }

    #[test]
    fn keeps_beating_every_older_live_copy() {
        let slim = slim_of(&heavy_rows(AT - 100.0 * DAY, true));
        let backup = heavy_rows(AT - 101.0 * DAY, false);
        let out = merged(&slim, &backup);
        assert_eq!(out, merged(&backup, &slim));
        for collection in SLIMMED {
            assert!(
                out[collection]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .all(|row| row["deleted"] == true),
                "{collection}"
            );
        }
        assert_eq!(out["notes"][0]["body"], "");
    }

    #[test]
    fn prefers_the_slimmed_copy_of_one_deletion_on_either_side() {
        let full = heavy_rows(AT - 100.0 * DAY, true);
        let slim = slim_of(&full);
        let both_slim = merged(&slim, &slim);
        assert_eq!(merged(&full, &slim), both_slim);
        assert_eq!(merged(&slim, &full), both_slim);
        assert_eq!(merged(&full, &slim)["events"][0]["notes"], "");
    }

    #[test]
    fn drops_a_tombstone_only_once_it_is_older_than_365_days() {
        assert_eq!((TOMBSTONE_RETENTION_MS, TOMBSTONE_SLIM_MS), (365.0 * DAY, 90.0 * DAY));
        let kept = slim_of(&heavy_rows(AT - 364.0 * DAY, true));
        assert_eq!(ids(&kept, "games"), ["g-dead"]);
        assert_eq!(kept["notes"][0]["body"], "");
        let dropped = slim_of(&heavy_rows(AT - 366.0 * DAY, true));
        for collection in SLIMMED {
            assert!(ids(&dropped, collection).is_empty(), "{collection}");
        }
    }
}

mod thinning {
    use super::*;
    use memoria_core::energy::latest_snapshots;
    use std::collections::HashMap;

    /// `resources` resources with `per` hourly readings each, oldest first.
    fn readings(resources: usize, per: usize, estimate: impl Fn(usize) -> Option<bool>) -> Vec<Value> {
        (0..resources * per)
            .map(|i| {
                let (resource, index) = (i / per, i % per);
                let mut row = json!({
                    "id": format!("r{resource}-s{index}"), "resourceId": format!("r{resource}"),
                    "value": index, "takenAt": 1_000_000 + index * 3_600_000
                });
                if let Some(is_estimate) = estimate(index) {
                    let kind = if is_estimate { "estimate" } else { "manual" };
                    row["provenance"] = json!({ "kind": kind, "observedAt": 1, "importedAt": 1 });
                }
                row
            })
            .collect()
    }

    fn plain(resources: usize, per: usize) -> Vec<Value> {
        readings(resources, per, |_| None)
    }

    fn latest_ids(rows: &[Value]) -> HashMap<String, String> {
        let typed: Vec<Snapshot> = serde_json::from_value(Value::Array(rows.to_vec())).expect("snapshots");
        latest_snapshots(&typed)
            .into_iter()
            .map(|(resource, snap)| (resource.to_owned(), snap.id.clone()))
            .collect()
    }

    fn snapshot_rows(state: &Value) -> Vec<Value> {
        state["snapshots"].as_array().cloned().unwrap_or_default()
    }

    #[test]
    fn returns_none_when_the_log_fits() {
        assert!(thin_snapshots(&plain(2, 3), snapshot_limit()).is_none());
    }

    #[test]
    fn thins_120_resources_evenly_keeping_every_newest_reading() {
        let thinned = thin_snapshots(&plain(120, 200), snapshot_limit()).expect("over the limit");
        assert_eq!(thinned.len(), snapshot_limit());
        let mut counts: HashMap<&str, usize> = HashMap::new();
        for row in &thinned {
            *counts
                .entry(row["resourceId"].as_str().unwrap_or_default())
                .or_default() += 1;
        }
        assert_eq!(counts.len(), 120);
        let (min, max) = (counts.values().min(), counts.values().max());
        assert!(max.zip(min).is_some_and(|(max, min)| max - min <= 1));
        let kept: std::collections::HashSet<&str> = thinned.iter().filter_map(|row| row["id"].as_str()).collect();
        assert!((0..120).all(|r| kept.contains(format!("r{r}-s199").as_str())));
        assert!(!kept.contains("r0-s0"), "oldest go first");
    }

    #[test]
    fn keeps_the_latest_real_reading_when_estimates_crowd_it_out() {
        let mut log = readings(1, 200, |index| Some(index != 0));
        log.extend(plain(120, 200).into_iter().skip(200));
        let thinned = thin_snapshots(&log, snapshot_limit()).expect("over the limit");
        assert_eq!(thinned.len(), snapshot_limit());
        assert!(thinned.iter().any(|row| row["id"] == "r0-s0"));
        assert!(thinned.iter().any(|row| row["id"] == "r0-s199"));
        assert_eq!(latest_ids(&thinned), latest_ids(&log));
    }

    #[test]
    fn lets_one_overloaded_device_merge_instead_of_pausing_sync() {
        let device = state(json!({ "snapshots": plain(120, 200) }));
        let error = assert_state_capacity(&device).expect_err("over the limit");
        assert!(error.to_string().contains("combined snapshots exceed"));
        let out = merged(&device, &state(json!({})));
        assert_eq!(snapshot_rows(&out).len(), snapshot_limit());
        assert_eq!(latest_ids(&snapshot_rows(&out)), latest_ids(&snapshot_rows(&device)));
    }

    #[test]
    fn thins_a_union_the_same_way_in_either_order() {
        let log = plain(120, 200);
        let half = |parity: usize| {
            state(
                json!({ "snapshots": log.iter().enumerate().filter(|(i, _)| i % 2 == parity).map(|(_, row)| row.clone()).collect::<Vec<_>>() }),
            )
        };
        let (phone, pc) = (half(0), half(1));
        let out = merged(&phone, &pc);
        assert_eq!(snapshot_rows(&out).len(), snapshot_limit());
        assert_eq!(out, merged(&pc, &phone));
        assert_eq!(merged(&out, &out), out);
        assert_eq!(merged(&out, &phone), out);
        assert_eq!(merged(&pc, &out), out);
    }

    #[test]
    fn still_refuses_other_collections_over_capacity() {
        let s = state(json!({ "games": games(101, "g"), "snapshots": plain(120, 200) }));
        let error = merge_state(&s, &state(json!({}))).expect_err("games over the limit");
        assert!(error.to_string().contains("combined games exceed the 100 item limit"));
    }
}

/// `{ id, gameId, e, updatedAt, hlc, deviceId }` (schema14.test.ts).
fn ledger(game_id: &str, entries: Value, wall: u64, device: &str) -> Value {
    json!({
        "id": format!("ach:{game_id}"), "gameId": game_id, "e": entries, "updatedAt": wall,
        "hlc": { "wall": wall, "counter": 0, "device": device }, "deviceId": device
    })
}

fn with_ledgers(ledgers: Vec<Value>) -> Value {
    state(json!({ "achievementLedgers": ledgers }))
}

mod ledgers {
    use super::*;

    #[test]
    fn merges_key_by_key_newest_clock_first_and_a_tie_to_the_clear() {
        // The same three documents as desktop/tauri/src/core.rs (QuickJS parity).
        let a = with_ledgers(vec![ledger(
            "g1",
            json!({ "a1": [1, 100, 0, "A"], "a2": [0, 300, 0, "A"], "x": [1, 500, 0, "A"] }),
            500,
            "A",
        )]);
        let b = with_ledgers(vec![ledger(
            "g1",
            json!({ "a1": [0, 200, 0, "B"], "a2": [1, 250, 0, "B"], "b1": [2, 100, 0, "B"], "x": [3, 500, 0, "A"] }),
            600,
            "B",
        )]);
        let c = with_ledgers(vec![
            ledger(
                "g1",
                json!({ "a1": [3, SKEW, 0, "C"], "c1": [1, 50, 7, "C"] }),
                400,
                "C",
            ),
            ledger("g2", json!({ "z": [1, 10, 0, "C"] }), 10, "C"),
        ]);
        let out = merged(&merged(&a, &b), &c);
        assert_eq!(ids(&out, "achievementLedgers"), ["ach:g1", "ach:g2"]);
        assert_eq!(
            out["achievementLedgers"][0]["e"],
            json!({
                "a1": [3, SKEW, 0, "C"], "a2": [0, 300, 0, "A"], "b1": [2, 100, 0, "B"], "c1": [1, 50, 7, "C"], "x": [1, 500, 0, "A"]
            })
        );
        assert_eq!(out["achievementLedgers"][0]["hlc"]["device"], "B");
    }

    #[test]
    fn fails_a_merge_past_the_entry_cap_instead_of_truncating() {
        let half = |from: usize| -> Value {
            let entries: Map<String, Value> = (0..MAX_ACHIEVEMENT_ENTRIES / 2 + 1)
                .map(|i| (format!("k{}", from + i), json!([1, 1, 0, "p"])))
                .collect();
            Value::Object(entries)
        };
        let left = with_ledgers(vec![ledger("g1", half(0), 1, "p")]);
        let right = with_ledgers(vec![ledger("g1", half(MAX_ACHIEVEMENT_ENTRIES), 1, "p")]);
        assert_eq!(
            merge_state(&left, &right).expect_err("over the cap").collection,
            "achievementLedgers"
        );
    }
}

/// Random documents: the merge must be commutative, associative and idempotent,
/// and absorb a side it has already merged.
mod properties {
    use super::*;
    use memoria_core::merge::slim_tombstones;

    const DEVICES: [&str; 5] = ["A", "B", "📱 phone", "\u{FFFF} tablet", "é"];
    const WALLS: [u64; 5] = [1, 2, 3, 1_000, SKEW];

    /// The LCG of schema14.test.ts.
    struct Lcg(u64);

    impl Lcg {
        fn below(&mut self, n: usize) -> usize {
            self.0 = (self.0 * 1_103_515_245 + 12_345) % (1 << 31);
            (self.0 % n as u64) as usize
        }

        fn chance(&mut self, one_in: usize) -> bool {
            self.below(one_in) == 0
        }

        fn clock(&mut self) -> (u64, u64, &'static str) {
            (
                WALLS[self.below(WALLS.len())],
                self.below(2) as u64,
                DEVICES[self.below(DEVICES.len())],
            )
        }
    }

    fn hlc((wall, counter, device): (u64, u64, &str)) -> Value {
        json!({ "wall": wall, "counter": counter, "device": device })
    }

    /// One write of `id` at `clock`. Its content follows from the clock, as one
    /// device writes one row per tick; a tombstone may arrive already slimmed.
    fn write(collection: &str, id: &str, clock: (u64, u64, &str), legacy: bool, slim: bool) -> Value {
        let (wall, counter, device) = clock;
        let tag = format!("{id}@{wall}.{counter}.{device}");
        let deleted = (wall + counter + device.len() as u64).is_multiple_of(3);
        let mut row = json!({ "id": id, "deleted": deleted, "updatedAt": wall, "deviceId": device });
        if !legacy {
            row["hlc"] = hlc(clock);
        }
        match collection {
            "games" => {
                row["name"] = json!(tag);
                row["notes"] = json!(format!("notes for {tag}"));
            }
            "notes" => {
                row["title"] = json!(tag);
                row["body"] = json!(tag.repeat(3));
                row["sort"] = json!(counter);
            }
            "completions" => {
                row["taskId"] = json!("t1");
                row["periodKey"] = json!(id);
                row["done"] = json!(wall % 2 == 0);
                row["countDone"] = json!(counter);
            }
            _ => {
                let resource = format!("r{}", id.len() % 2);
                row["resourceId"] = json!(resource);
                row["value"] = json!(counter);
                row["takenAt"] = json!(wall + counter);
            }
        }
        if slim && deleted {
            let mut holder = json!({ collection: [row] });
            slim_tombstones(&mut holder, f64::INFINITY);
            return holder[collection][0].take();
        }
        row
    }

    fn rows(rng: &mut Lcg, collection: &str, prefix: &str) -> Value {
        let mut out = Vec::new();
        for _ in 0..rng.below(5) {
            let id = format!("{prefix}{}", ["", "😀", "|x", "0"][rng.below(4)]);
            let id = format!("{id}{}", rng.below(3));
            // Legacy rows read their clock from updatedAt alone; keep one device
            // per legacy clock so one clock still means one write.
            let legacy = rng.chance(6);
            let mut clock = rng.clock();
            if legacy {
                clock = (clock.0, 0, "A");
            }
            out.push(write(collection, &id, clock, legacy, rng.chance(3)));
        }
        Value::Array(out)
    }

    fn settings(rng: &mut Lcg) -> Value {
        let record = rng.clock();
        let mut settings = json!({ "updatedAt": record.0, "hlc": hlc(record), "deviceId": record.2 });
        let (mut clocks, mut times) = (Map::new(), Map::new());
        for field in SETTINGS_FIELDS {
            let clock = rng.clock();
            clocks.insert(field.into(), hlc(clock));
            times.insert(field.into(), json!(clock.0));
            // The value follows from the field's clock; some fields stay unset.
            let pick = (clock.0 + clock.1 + clock.2.len() as u64) as usize;
            match field {
                "localTz" => settings[field] = json!(["UTC", "Europe/Warsaw", "Asia/Tokyo"][pick % 3]),
                "sleepHours" => settings[field] = json!(6 + pick % 4),
                "quietStart" => {
                    settings[field] = if pick.is_multiple_of(2) {
                        Value::Null
                    } else {
                        json!(pick % 1440)
                    }
                }
                _ => {}
            }
        }
        settings["fieldHlc"] = Value::Object(clocks);
        settings["fieldUpdatedAt"] = Value::Object(times);
        if rng.chance(2) {
            let keys: Vec<String> = (0..rng.below(4)).map(|_| format!("v{}", rng.below(6))).collect();
            let game = ["genshin", "hsr"][rng.below(2)];
            settings["catchUpSeen"] = json!({ game: keys });
        }
        settings
    }

    fn random_ledgers(rng: &mut Lcg) -> Vec<Value> {
        let mut ledgers = Vec::new();
        for game_id in ["g1", "g2"] {
            if rng.chance(4) {
                continue;
            }
            let mut entries = Map::new();
            for _ in 0..rng.below(6) {
                let key = format!("k{}", rng.below(5));
                let (state, wall, counter) = (rng.below(4), WALLS[rng.below(WALLS.len())], rng.below(2));
                let device = ["A", "B", "C"][rng.below(3)];
                let entry = json!([state, wall, counter, device]);
                entries.insert(key, entry);
            }
            let device = ["A", "B", "C"][rng.below(3)];
            let mut row = ledger(game_id, Value::Object(entries), WALLS[rng.below(3)], device);
            if rng.chance(5) {
                row["deleted"] = json!(true);
            }
            ledgers.push(row);
        }
        ledgers
    }

    fn random_state(rng: &mut Lcg) -> Value {
        state(json!({
            "games": rows(rng, "games", "g"),
            "notes": rows(rng, "notes", "n"),
            "completions": rows(rng, "completions", "c"),
            "snapshots": rows(rng, "snapshots", "s"),
            "achievementLedgers": random_ledgers(rng),
            "settings": settings(rng),
        }))
    }

    #[test]
    fn is_commutative_associative_and_idempotent_over_random_documents() {
        let mut rng = Lcg(0x5eed);
        for round in 0..400 {
            let (x, y, z) = (random_state(&mut rng), random_state(&mut rng), random_state(&mut rng));
            let xy = merged(&x, &y);
            assert_eq!(merged(&y, &x), xy, "commutative, round {round}");
            assert_eq!(
                merged(&xy, &z),
                merged(&x, &merged(&y, &z)),
                "associative, round {round}"
            );
            assert_eq!(merged(&xy, &xy), xy, "idempotent, round {round}");
            assert_eq!(merged(&xy, &x), xy, "absorbs a merged side, round {round}");
            assert_eq!(merged(&y, &xy), xy, "absorbs a merged side, round {round}");
        }
    }

    #[test]
    fn merges_ledgers_like_the_js_random_test() {
        let mut rng = Lcg(0x5eed);
        for round in 0..300 {
            let [x, y, z] = [0, 1, 2].map(|_| with_ledgers(random_ledgers(&mut rng)));
            let xy = merged(&x, &y);
            // Compared as values: key order is the serializer's job (memoria-model
            // writes the JS bytes), and serde_json's map here keeps insertion order.
            assert_eq!(merged(&y, &x), xy, "round {round}");
            assert_eq!(merged(&xy, &z), merged(&x, &merged(&y, &z)), "round {round}");
            assert_eq!(merged(&xy, &xy), xy, "round {round}");
            assert_eq!(merged(&xy, &x), xy, "round {round}");
            assert_eq!(
                merged(&x, &x)["achievementLedgers"],
                x["achievementLedgers"],
                "round {round}"
            );
        }
    }
}
