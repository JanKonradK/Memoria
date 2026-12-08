//! Row-wise last-write-wins merge of two documents, and tombstone compaction (`merge.ts`).
//!
//! This works on the stored JSON (`serde_json::Value`) because the merge must
//! keep every field of a row, known to this crate or not, and its tie-break
//! compares whole rows in their canonical JSON form.
//!
//! Inputs are normalized documents. In JS `mergeState` normalizes both sides
//! and the result itself; row normalization (schema repair, migrations) is
//! `memoria-model`'s, which wraps [`merge_state`] the same way. On normalized
//! rows that wrapping is the identity, so the merge below is the whole rule.
//!
//! Every order is pinned: ids, keys and canonical strings compare by UTF-16
//! code units (JS `<`). JS sorts ids and canonical keys with `localeCompare`,
//! whose ICU order differs for punctuation (`t1|…` vs `t10|…`); the rows merged
//! are the same either way, only the order of the output arrays can differ.

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};

use serde_json::{Map, Value};

use crate::energy::{Reading, latest_readings};
use crate::hlc::{Hlc, compare_hlc, legacy_hlc, record_hlc};
use crate::js::{code_unit_cmp, js_max, json_primitive, num_cmp, utf16_len};
use crate::tracking::{effective_reserve_label, effective_task_mode};
use crate::types::{Task, TaskMode};

const DAY: f64 = 86_400_000.0;
/// How long a deletion is kept: a device back within it cannot resurrect the row.
pub const TOMBSTONE_RETENTION_MS: f64 = 365.0 * DAY;
/// After this a tombstone keeps only the fields every version requires.
pub const TOMBSTONE_SLIM_MS: f64 = 90.0 * DAY;
/// Completion history kept; nothing renders older rows.
pub const COMPLETION_RETENTION_MS: f64 = 120.0 * DAY;
pub const SNAPSHOTS_KEPT_PER_RESOURCE: usize = 200;
pub const MAX_ACHIEVEMENT_ENTRIES: usize = 10_000;

/// `APP_STATE_COLLECTION_LIMITS`.
pub const COLLECTION_LIMITS: [(&str, usize); 13] = [
    ("games", 100),
    ("resources", 1_000),
    ("snapshots", 20_000),
    ("tasks", 2_000),
    ("completions", 50_000),
    ("events", 10_000),
    ("chips", 1_000),
    ("alertRules", 2_000),
    ("reminders", 5_000),
    ("questMarks", 80_000),
    ("customQuests", 2_000),
    ("notes", 2_000),
    ("achievementLedgers", 200),
];

/// Collections merged row by row on their clocks.
const BY_ID: [&str; 11] = [
    "games",
    "resources",
    "tasks",
    "completions",
    "events",
    "chips",
    "alertRules",
    "reminders",
    "questMarks",
    "customQuests",
    "notes",
];

/// Settings merged one field at a time (`SETTINGS_FIELDS`).
pub const SETTINGS_FIELDS: [&str; 9] = [
    "quietStart",
    "quietEnd",
    "quietHoursChosen",
    "localTz",
    "sleepHours",
    "digestAt",
    "notificationStyles",
    "alarmTone",
    "alarmFreeWindows",
];

fn num(row: &Value, key: &str) -> f64 {
    row.get(key).and_then(Value::as_f64).unwrap_or(f64::NAN)
}

fn text<'a>(row: &'a Value, key: &str) -> &'a str {
    row.get(key).and_then(Value::as_str).unwrap_or("")
}

fn is_deleted(row: &Value) -> bool {
    row.get("deleted") == Some(&Value::Bool(true))
}

fn rows<'a>(state: &'a Value, collection: &str) -> &'a [Value] {
    state
        .get(collection)
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[])
}

/// The canonical JSON of a value: object keys sorted, numbers printed as JS prints them.
pub fn canonical(value: &Value) -> String {
    match value {
        Value::Array(items) => format!("[{}]", items.iter().map(canonical).collect::<Vec<_>>().join(",")),
        Value::Object(record) => {
            let mut entries: Vec<_> = record.iter().collect();
            entries.sort_by(|(left, _), (right, _)| code_unit_cmp(left, right));
            let body: Vec<String> = entries
                .into_iter()
                .map(|(key, item)| format!("{}:{}", json_primitive(&Value::String(key.clone())), canonical(item)))
                .collect();
            format!("{{{}}}", body.join(","))
        }
        primitive => json_primitive(primitive),
    }
}

/// Does `item` beat `cur`? The newer clock; on equal clocks the larger
/// canonical form — except that of two tombstones the slimmer one wins, so a
/// peer's full copy never undoes slimming.
fn wins(item: &Value, cur: &Value) -> bool {
    let order = compare_hlc(&record_hlc(item), &record_hlc(cur));
    if order != Ordering::Equal {
        return order == Ordering::Greater;
    }
    let (left, right) = (canonical(item), canonical(cur));
    let (left_len, right_len) = (utf16_len(&left), utf16_len(&right));
    if is_deleted(item) && is_deleted(cur) && left_len != right_len {
        return left_len < right_len;
    }
    code_unit_cmp(&left, &right) == Ordering::Greater
}

/// Last-write-wins per id across both sides, sorted by id.
pub fn merge_by_id(a: &[Value], b: &[Value]) -> Vec<Value> {
    let mut map: HashMap<&str, &Value> = HashMap::new();
    for item in a.iter().chain(b) {
        let id = text(item, "id");
        if map.get(id).is_none_or(|cur| wins(item, cur)) {
            map.insert(id, item);
        }
    }
    let mut merged: Vec<Value> = map.into_values().cloned().collect();
    merged.sort_by(|left, right| code_unit_cmp(text(left, "id"), text(right, "id")));
    merged
}

/// Readings by id on their clocks, then the newest 200 per resource.
pub fn merge_snapshots(a: &[Value], b: &[Value]) -> Vec<Value> {
    let mut map: HashMap<&str, &Value> = HashMap::new();
    for s in a.iter().chain(b) {
        let id = text(s, "id");
        let replace = map.get(id).is_none_or(|current| {
            let order = compare_hlc(&record_hlc(s), &record_hlc(current));
            order == Ordering::Greater
                || (order == Ordering::Equal && code_unit_cmp(&canonical(s), &canonical(current)).is_gt())
        });
        if replace {
            map.insert(id, s);
        }
    }
    let mut by_resource: HashMap<&str, Vec<&Value>> = HashMap::new();
    for s in map.into_values() {
        by_resource.entry(text(s, "resourceId")).or_default().push(s);
    }
    let mut out: Vec<Value> = Vec::new();
    for mut list in by_resource.into_values() {
        list.sort_by(|x, y| {
            num_cmp(num(y, "takenAt"), num(x, "takenAt")).then_with(|| code_unit_cmp(text(y, "id"), text(x, "id")))
        });
        out.extend(list.into_iter().take(SNAPSHOTS_KEPT_PER_RESOURCE).cloned());
    }
    out.sort_by(|left, right| {
        code_unit_cmp(text(left, "resourceId"), text(right, "resourceId"))
            .then(num_cmp(num(right, "takenAt"), num(left, "takenAt")))
            .then_with(|| code_unit_cmp(text(left, "id"), text(right, "id")))
    });
    out
}

fn reading(row: &Value) -> Reading<'_> {
    Reading {
        resource_id: text(row, "resourceId"),
        id: text(row, "id"),
        taken_at: num(row, "takenAt"),
        estimate: row.pointer("/provenance/kind").and_then(Value::as_str) == Some("estimate"),
        deleted: is_deleted(row),
    }
}

/// A reading log over `limit`, thinned instead of refused. Each resource keeps
/// its newest reading and the one its projection starts from; then every
/// resource loses its oldest first, one rank at a time, ties by resource id.
/// The result depends only on the set of rows, so the merge stays commutative.
///
/// Returns None when the log already fits (JS returns the same array).
pub fn thin_snapshots(snapshots: &[Value], limit: usize) -> Option<Vec<Value>> {
    if snapshots.len() <= limit {
        return None;
    }
    let anchors: HashSet<usize> = latest_readings(snapshots.iter().map(reading)).into_values().collect();
    let mut groups: Vec<(&str, Vec<usize>)> = Vec::new();
    let mut slot: HashMap<&str, usize> = HashMap::new();
    for (index, row) in snapshots.iter().enumerate() {
        let resource = text(row, "resourceId");
        let at = *slot.entry(resource).or_insert_with(|| {
            groups.push((resource, Vec::new()));
            groups.len() - 1
        });
        groups[at].1.push(index);
    }
    let mut ranked: Vec<(i64, usize)> = Vec::with_capacity(snapshots.len());
    for (_, mut list) in groups {
        list.sort_by(|&x, &y| {
            num_cmp(num(&snapshots[y], "takenAt"), num(&snapshots[x], "takenAt"))
                .then_with(|| code_unit_cmp(text(&snapshots[y], "id"), text(&snapshots[x], "id")))
        });
        for (position, index) in list.into_iter().enumerate() {
            let rank = if position == 0 || anchors.contains(&index) {
                -1
            } else {
                position as i64
            };
            ranked.push((rank, index));
        }
    }
    ranked.sort_by(|&(x_rank, x), &(y_rank, y)| {
        x_rank
            .cmp(&y_rank)
            .then_with(|| code_unit_cmp(text(&snapshots[x], "resourceId"), text(&snapshots[y], "resourceId")))
            .then_with(|| code_unit_cmp(text(&snapshots[x], "id"), text(&snapshots[y], "id")))
    });
    let kept: HashSet<usize> = ranked.into_iter().take(limit).map(|(_, index)| index).collect();
    Some(
        snapshots
            .iter()
            .enumerate()
            .filter(|(index, _)| kept.contains(index))
            .map(|(_, row)| row.clone())
            .collect(),
    )
}

fn snapshot_limit() -> usize {
    limit_of("snapshots")
}

fn limit_of(collection: &str) -> usize {
    COLLECTION_LIMITS
        .iter()
        .find(|(name, _)| *name == collection)
        .map_or(usize::MAX, |(_, limit)| *limit)
}

/// The document with its reading log thinned to the limit; false when it already fit.
pub fn thin_state_snapshots(state: &mut Value) -> bool {
    let Some(thinned) = thin_snapshots(rows(state, "snapshots"), snapshot_limit()) else {
        return false;
    };
    state["snapshots"] = Value::Array(thinned);
    true
}

fn entry_clock(entry: &Value) -> Hlc {
    Hlc::from_entry(entry).unwrap_or_else(|| legacy_hlc(0.0))
}

/// The order entries merge by: their clock, then the lower state, so a clear (0) wins a tie.
pub fn compare_entries(a: &Value, b: &Value) -> Ordering {
    let state = |entry: &Value| entry.get(0).and_then(Value::as_f64).unwrap_or(f64::NAN);
    compare_hlc(&entry_clock(a), &entry_clock(b)).then_with(|| num_cmp(state(b), state(a)))
}

/// Key-by-key last-write-wins of two ledgers' entries.
pub fn merge_entries(a: &Map<String, Value>, b: &Map<String, Value>) -> Map<String, Value> {
    let mut merged = a.clone();
    for (key, entry) in b {
        if merged
            .get(key)
            .is_none_or(|current| compare_entries(entry, current).is_gt())
        {
            merged.insert(key.clone(), entry.clone());
        }
    }
    // Code-unit key order, as normalizeState writes it, when serde_json keeps
    // insertion order (`preserve_order`); its default BTreeMap sorts on its own.
    let mut entries: Vec<_> = merged.into_iter().collect();
    entries.sort_by(|(x, _), (y, _)| code_unit_cmp(x, y));
    entries.into_iter().collect()
}

/// Ledgers merge entry by entry; the row's own fields go to the newer row clock.
pub fn merge_achievement_ledgers(a: &[Value], b: &[Value]) -> Vec<Value> {
    let mut map: HashMap<String, Value> = HashMap::new();
    for ledger in a.iter().chain(b) {
        let id = text(ledger, "id").to_owned();
        let Some(current) = map.get(&id) else {
            map.insert(id, ledger.clone());
            continue;
        };
        let (mut left_row, mut right_row) = (current.clone(), ledger.clone());
        let left = take_entries(&mut left_row);
        let right = take_entries(&mut right_row);
        let mut row = if wins(&right_row, &left_row) {
            right_row
        } else {
            left_row
        };
        row["e"] = Value::Object(merge_entries(&left, &right));
        map.insert(id, row);
    }
    let mut merged: Vec<Value> = map.into_values().collect();
    merged.sort_by(|left, right| code_unit_cmp(text(left, "id"), text(right, "id")));
    merged
}

/// `shift_remove`, so the rest keep their order (`const { e, ...rest } = row`) when serde_json is insertion-ordered.
fn take_entries(row: &mut Value) -> Map<String, Value> {
    match row.as_object_mut().and_then(|record| record.shift_remove("e")) {
        Some(Value::Object(entries)) => entries,
        _ => Map::new(),
    }
}

/// The settings clock of each field, falling back to the row's `updatedAt`.
pub fn settings_field_clocks(settings: &Value) -> HashMap<&'static str, f64> {
    SETTINGS_FIELDS
        .iter()
        .map(|field| {
            let clock = settings
                .pointer(&format!("/fieldUpdatedAt/{field}"))
                .and_then(Value::as_f64);
            (*field, clock.unwrap_or_else(|| num(settings, "updatedAt")))
        })
        .collect()
}

fn object_mut<'a>(record: &'a mut Map<String, Value>, key: &str) -> &'a mut Map<String, Value> {
    let slot = record.entry(key).or_insert_with(|| Value::Object(Map::new()));
    if !slot.is_object() {
        *slot = Value::Object(Map::new());
    }
    slot.as_object_mut().expect("just made an object")
}

/// Settings merged one field at a time on per-field clocks, so edits of two
/// different settings on two devices both survive.
pub fn merge_settings(a: &Value, b: &Value) -> Value {
    let (a_clocks, b_clocks) = (settings_field_clocks(a), settings_field_clocks(b));
    let order = compare_hlc(&record_hlc(a), &record_hlc(b));
    let a_wins =
        order == Ordering::Greater || (order == Ordering::Equal && code_unit_cmp(&canonical(a), &canonical(b)).is_gt());
    let mut merged = if a_wins { a.clone() } else { b.clone() };
    let Some(record) = merged.as_object_mut() else {
        return merged;
    };
    let empty = Value::Object(Map::new());
    record.insert(
        "fieldUpdatedAt".into(),
        a.get("fieldUpdatedAt")
            .filter(|v| v.is_object())
            .unwrap_or(&empty)
            .clone(),
    );
    record.insert(
        "fieldHlc".into(),
        a.get("fieldHlc").filter(|v| v.is_object()).unwrap_or(&empty).clone(),
    );
    for field in SETTINGS_FIELDS {
        let (a_time, b_time) = (a_clocks[field], b_clocks[field]);
        let field_clock = |side: &Value, time: f64| {
            side.pointer(&format!("/fieldHlc/{field}"))
                .and_then(Hlc::from_value)
                .unwrap_or_else(|| legacy_hlc(time))
        };
        let (ac, bc) = (field_clock(a, a_time), field_clock(b, b_time));
        let field_order = compare_hlc(&bc, &ac);
        // JS compares canonical strings; an absent side compares false either way.
        let tie_right = match (a.get(field), b.get(field)) {
            (Some(left), Some(right)) => code_unit_cmp(&canonical(right), &canonical(left)).is_gt(),
            _ => false,
        };
        let use_right = field_order == Ordering::Greater || (field_order == Ordering::Equal && tie_right);
        object_mut(record, "fieldHlc").insert(field.into(), if use_right { bc } else { ac }.to_value());
        match (if use_right { b } else { a }).get(field) {
            Some(value) => record.insert(field.into(), value.clone()),
            None => record.remove(field),
        };
        object_mut(record, "fieldUpdatedAt").insert(field.into(), js_number(js_max(a_time, b_time)));
    }
    record.insert(
        "updatedAt".into(),
        js_number(js_max(num(a, "updatedAt"), num(b, "updatedAt"))),
    );
    let mut versions: Vec<&Value> = [a, b]
        .into_iter()
        .filter_map(|side| side.get("remoteFeedVersion"))
        .filter(|v| !v.is_null())
        .collect();
    versions.sort_by(|left, right| {
        code_unit_cmp(text(right, "seedUpdated"), text(left, "seedUpdated"))
            .then_with(|| {
                num_cmp(
                    parse_instant(text(right, "generatedAt")),
                    parse_instant(text(left, "generatedAt")),
                )
            })
            .then_with(|| num_cmp(num(right, "receivedAt"), num(left, "receivedAt")))
            .then_with(|| code_unit_cmp(text(right, "revision"), text(left, "revision")))
    });
    if let Some(newest) = versions.first() {
        record.insert("remoteFeedVersion".into(), (*newest).clone());
    }
    match merge_catch_up_seen(a.get("catchUpSeen"), b.get("catchUpSeen")) {
        Some(seen) => record.insert("catchUpSeen".into(), seen),
        None => record.shift_remove("catchUpSeen"),
    };
    merged
}

/// A JS number as JSON: whole numbers stay integers, as `JSON.stringify` writes them.
fn js_number(x: f64) -> Value {
    if x.is_finite() && x.trunc() == x && x.abs() <= crate::js::MAX_SAFE_INTEGER {
        Value::from(x as i64)
    } else {
        serde_json::Number::from_f64(x).map_or(Value::Null, Value::Number)
    }
}

/// `Date.parse` of an ISO date-time with offset; NaN when it does not parse.
fn parse_instant(value: &str) -> f64 {
    value
        .parse::<jiff::Timestamp>()
        .map_or(f64::NAN, |at| at.as_millisecond() as f64)
}

const CATCH_UP_KEYS_PER_GAME: usize = 200;

/// Well-formed catch-up entries only, each game's keys unique, sorted and capped.
fn normalize_catch_up_seen(raw: &Map<String, Value>) -> Option<Value> {
    let mut out = Map::new();
    for (game, keys) in raw {
        let Some(keys) = keys.as_array() else { continue };
        if !(1..=40).contains(&utf16_len(game)) || game == "__proto__" {
            continue;
        }
        let mut valid: Vec<&str> = Vec::new();
        for key in keys
            .iter()
            .filter_map(Value::as_str)
            .filter(|key| (1..=80).contains(&utf16_len(key)))
        {
            if !valid.contains(&key) {
                valid.push(key);
            }
        }
        valid.sort_by(|x, y| code_unit_cmp(x, y));
        let start = valid.len().saturating_sub(CATCH_UP_KEYS_PER_GAME);
        if valid.len() > start {
            out.insert(game.clone(), Value::from(valid[start..].to_vec()));
        }
    }
    (!out.is_empty()).then_some(Value::Object(out))
}

/// Union per game: reading a digest on one device never unreads it on another.
fn merge_catch_up_seen(a: Option<&Value>, b: Option<&Value>) -> Option<Value> {
    let (a, b) = (a.and_then(Value::as_object), b.and_then(Value::as_object));
    if a.is_none() && b.is_none() {
        return None;
    }
    let mut merged: Map<String, Value> = Map::new();
    for side in [a, b].into_iter().flatten() {
        for (game, keys) in side {
            let mut all = merged.get(game).and_then(Value::as_array).cloned().unwrap_or_default();
            all.extend(keys.as_array().cloned().unwrap_or_default());
            merged.insert(game.clone(), Value::Array(all));
        }
    }
    normalize_catch_up_seen(&merged)
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error(
    "Sync paused: combined {collection} exceed the {limit} item limit. Your data was kept. Export a backup from each device."
)]
pub struct StateCapacityError {
    pub collection: &'static str,
    pub limit: usize,
}

/// Fail before a storage or merge boundary could truncate valid rows.
pub fn assert_state_capacity(state: &Value) -> Result<(), StateCapacityError> {
    for (collection, limit) in COLLECTION_LIMITS {
        if rows(state, collection).len() > limit {
            return Err(StateCapacityError { collection, limit });
        }
    }
    for ledger in rows(state, "achievementLedgers") {
        if ledger
            .get("e")
            .and_then(Value::as_object)
            .is_some_and(|e| e.len() > MAX_ACHIEVEMENT_ENTRIES)
        {
            return Err(StateCapacityError {
                collection: "achievementLedgers",
                limit: limit_of("achievementLedgers"),
            });
        }
    }
    Ok(())
}

/// `mergeState`: the row-wise merge of two normalized documents. Commutative,
/// associative and idempotent. Fails, changing nothing, when the union of a
/// collection would pass its limit; an overfull reading log is thinned instead.
pub fn merge_state(a: &Value, b: &Value) -> Result<Value, StateCapacityError> {
    let (mut left, mut right) = (a.clone(), b.clone());
    thin_state_snapshots(&mut left);
    thin_state_snapshots(&mut right);
    assert_state_capacity(&left)?;
    assert_state_capacity(&right)?;
    let schema = js_max(num(&left, "schemaVersion"), num(&right, "schemaVersion"));
    let mut merged = Map::new();
    merged.insert("schemaVersion".into(), js_number(schema));
    for collection in BY_ID {
        merged.insert(
            collection.into(),
            Value::Array(merge_by_id(rows(&left, collection), rows(&right, collection))),
        );
    }
    let snapshots = merge_snapshots(rows(&left, "snapshots"), rows(&right, "snapshots"));
    let snapshots = thin_snapshots(&snapshots, snapshot_limit()).unwrap_or(snapshots);
    merged.insert("snapshots".into(), Value::Array(snapshots));
    let ledgers = merge_achievement_ledgers(rows(&left, "achievementLedgers"), rows(&right, "achievementLedgers"));
    merged.insert("achievementLedgers".into(), Value::Array(ledgers));
    let none = Value::Object(Map::new());
    let settings = merge_settings(
        left.get("settings").unwrap_or(&none),
        right.get("settings").unwrap_or(&none),
    );
    merged.insert("settings".into(), settings);
    let merged = Value::Object(merged);
    assert_state_capacity(&merged)?;
    Ok(merged)
}

/// Drop completion history before `before`. Run only after merging every
/// device: completions have no tombstones. False when nothing was dropped.
pub fn prune_completions(state: &mut Value, before: f64) -> bool {
    retain_rows(state, "completions", |row| num(row, "updatedAt") >= before)
}

fn retain_rows(state: &mut Value, collection: &str, keep: impl Fn(&Value) -> bool) -> bool {
    let Some(list) = state.get_mut(collection).and_then(Value::as_array_mut) else {
        return false;
    };
    let before = list.len();
    list.retain(|row| keep(row));
    list.len() != before
}

/// What an old tombstone sheds: optional fields it drops and required text it
/// empties. Required fields stay, so a slimmed row still parses on every
/// version. An event keeps `sourceKey` and `seedHash`, which stop the feed
/// import from adding a deleted bundled event back.
const TOMBSTONE_PAYLOAD: [(&str, &[&str], &[&str]); 8] = [
    (
        "games",
        &[
            "image",
            "notes",
            "cardLayout",
            "savings",
            "pity",
            "codes",
            "processNames",
            "titleFont",
            "accountLabel",
            "server",
        ],
        &[],
    ),
    ("resources", &["reserveLabel"], &[]),
    (
        "tasks",
        &[
            "timelineMatch",
            "timerEndsAt",
            "timerStepMinutes",
            "timerDurationMinutes",
        ],
        &[],
    ),
    ("completions", &["provenance"], &[]),
    ("events", &["reward"], &["notes"]),
    ("reminders", &[], &["message"]),
    ("customQuests", &["series", "characters", "parts", "notes"], &[]),
    ("notes", &[], &["body", "title"]),
];

/// The dropped fields that row normalization infers back (`inferLegacyResource`,
/// `inferLegacyTask`). Those keep their value, so a slimmed row is a fixed
/// point of loading and compaction.
fn reinferred(collection: &str, row: &Value) -> &'static [&'static str] {
    match collection {
        "resources" if effective_reserve_label(text(row, "name"), num(row, "reserveCap"), None).is_some() => {
            &["reserveLabel"]
        }
        "tasks" if task_mode(row) == Some(TaskMode::Timer) => &["timerDurationMinutes", "timerEndsAt"],
        _ => &[],
    }
}

fn task_mode(row: &Value) -> Option<TaskMode> {
    match row.get("mode") {
        Some(mode) => serde_json::from_value(mode.clone()).ok(),
        None => serde_json::from_value::<Task>(row.clone())
            .ok()
            .map(|task| effective_task_mode(&task)),
    }
}

/// The row without its payload, or None when there is nothing to shed.
fn slim_row(row: &Value, collection: &str, drop: &[&str], empty: &[&str]) -> Option<Value> {
    let record = row.as_object()?;
    let emptied: Vec<&str> = empty
        .iter()
        .copied()
        .filter(|key| record.get(*key).and_then(Value::as_str).is_some_and(|s| !s.is_empty()))
        .collect();
    let kept = reinferred(collection, row);
    let shed: Vec<&str> = drop
        .iter()
        .copied()
        .filter(|key| record.contains_key(*key) && !kept.contains(key))
        .collect();
    if shed.is_empty() && emptied.is_empty() {
        return None;
    }
    let mut slim = record.clone();
    for key in shed {
        slim.remove(key);
    }
    for key in emptied {
        slim.insert(key.into(), Value::String(String::new()));
    }
    Some(Value::Object(slim))
}

/// Tombstones last updated before `slim_before`, cut down to what deletion
/// needs: id, deleted, updatedAt, hlc and deviceId stay, so the tombstone still
/// beats any older live copy. False when nothing changed.
pub fn slim_tombstones(state: &mut Value, slim_before: f64) -> bool {
    let mut changed = false;
    for (collection, drop, empty) in TOMBSTONE_PAYLOAD {
        let Some(list) = state.get_mut(collection).and_then(Value::as_array_mut) else {
            continue;
        };
        for row in list.iter_mut() {
            if !is_deleted(row) || num(row, "updatedAt") >= slim_before {
                continue;
            }
            if let Some(slim) = slim_row(row, collection, drop, empty) {
                *row = slim;
                changed = true;
            }
        }
    }
    changed
}

/// Remove tombstones every device has had ample time to see, slim the ones past
/// [`TOMBSTONE_SLIM_MS`], and prune completions. Pass `now - TOMBSTONE_RETENTION_MS`.
pub fn compact_state(state: &mut Value, tombstones_before: f64) -> bool {
    compact_state_with(
        state,
        tombstones_before,
        tombstones_before + TOMBSTONE_RETENTION_MS - COMPLETION_RETENTION_MS,
        tombstones_before + TOMBSTONE_RETENTION_MS - TOMBSTONE_SLIM_MS,
    )
}

/// [`compact_state`] with explicit completion and slimming cutoffs. False when nothing changed.
pub fn compact_state_with(
    state: &mut Value,
    tombstones_before: f64,
    completions_before: f64,
    slim_before: f64,
) -> bool {
    let mut changed = false;
    for collection in BY_ID {
        changed |= retain_rows(state, collection, |row| {
            !is_deleted(row) || num(row, "updatedAt") >= tombstones_before
        });
    }
    changed |= slim_tombstones(state, slim_before);
    changed |= prune_completions(state, completions_before);
    changed
}
