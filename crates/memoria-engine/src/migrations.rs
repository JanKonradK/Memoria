//! Schema steps v1 → v14 and the content normalizers (`migrations.ts`).
//!
//! Every step works on the raw stored document and changes only the rows it
//! upgrades, so fields this crate does not know survive. Steps are
//! deterministic — no clock, no random id — so every device turns the same
//! document into the same records. Versions 1 → 3 were upgraded implicitly by
//! normalization, and 8 → 9 changes nothing.

use memoria_core::hlc::{Hlc, RECORD_COLLECTIONS, UNKNOWN_DEVICE, compare_hlc, legacy_hlc};
use memoria_core::js::js_trim;
use memoria_core::tracking::resource_kind;
use memoria_core::types::{Resource, ResourceKind};
use serde_json::{Map, Value, json};
use std::cmp::Ordering;
use std::collections::HashMap;

use crate::js::{self, Row, is_nullish, num, number, text, truthy};
use crate::marks::{event_ref, mark_target, quest_mark_id};
use crate::presets::preset_for_game;

/// The schema version this crate writes (`CURRENT_SCHEMA_VERSION`).
pub const CURRENT_SCHEMA_VERSION: u32 = 14;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum MigrationError {
    #[error("This data needs a newer version of Memoria. Update the app before opening it.")]
    NewerSchema,
}

/// One step or normalizer: upgrades the document in place and says whether it changed anything.
pub type StateMigration = fn(&mut Value) -> bool;

/// `MIGRATIONS`: keyed by source version; each step advances its input by one version.
pub const MIGRATIONS: [(u32, StateMigration); 9] = [
    (3, migrate_genshin_palette),
    (4, strip_resource_icons),
    (5, strip_game_card_display_toggles),
    (6, migrate_crystalfly_trap_timer),
    (7, migrate_routine_defaults),
    (9, migrate_change_clocks),
    (10, migrate_nte_reserves),
    (12, migrate_nte_corrections),
    (13, migrate_event_marks),
];

/// `CONTENT_NORMALIZERS`: preset-content fixes that run on every normalization,
/// at the current version. Each is idempotent, deterministic and conservative.
pub const CONTENT_NORMALIZERS: [StateMigration; 1] = [shorten_preset_copy];

/// `migrateState`. Refuses a newer document before anything can discard its
/// fields; returns whether the document changed.
pub fn migrate_state(state: &mut Value) -> Result<bool, MigrationError> {
    let Some(record) = state.as_object() else {
        return Ok(false);
    };
    let stored = record.get("schemaVersion").and_then(Value::as_f64);
    if stored.is_some_and(|version| version > f64::from(CURRENT_SCHEMA_VERSION)) {
        return Err(MigrationError::NewerSchema);
    }
    let mut version = match stored {
        Some(version) if version.trunc() == version && version >= 1.0 => version as u32,
        _ => 1,
    };
    let mut changed = false;
    while version < CURRENT_SCHEMA_VERSION {
        if let Some((_, step)) = MIGRATIONS.iter().find(|(from, _)| *from == version) {
            step(state);
        }
        version += 1;
        let Some(record) = state.as_object_mut() else {
            return Ok(true);
        };
        record.insert("schemaVersion".into(), json!(version));
        changed = true;
    }
    Ok(normalize_content(state) || changed)
}

/// `normalizeContent` with the built-in normalizers.
pub fn normalize_content(state: &mut Value) -> bool {
    normalize_content_with(state, &CONTENT_NORMALIZERS)
}

/// `normalizeContent`: applies each normalizer in order; false when none applied.
pub fn normalize_content_with(state: &mut Value, normalizers: &[StateMigration]) -> bool {
    let mut changed = false;
    for normalize in normalizers {
        if !state.is_object() {
            break;
        }
        changed |= normalize(state);
    }
    changed
}

/// `seedMissingRegenSnapshots`: an energy clock at zero for each regenerating
/// resource with no reading, and weekly stock at its full cap. Returns how many
/// readings it added.
pub fn seed_missing_regen_snapshots(state: &mut Value, taken_at: f64, make_id: &mut dyn FnMut() -> String) -> usize {
    let mut read: Vec<String> = js::rows(state, "snapshots")
        .iter()
        .filter_map(|row| row.get("resourceId").and_then(Value::as_str).map(str::to_owned))
        .collect();
    let mut seeded = Vec::new();
    for resource in crate::model::parse_rows::<Resource>(state, "resources") {
        let kind = resource_kind(&resource);
        if resource.deleted || kind == ResourceKind::Counter || read.contains(&resource.id) {
            continue;
        }
        let value = if kind == ResourceKind::Weekly {
            resource.cap
        } else {
            0.0
        };
        seeded.push(json!({
            "id": make_id(),
            "resourceId": resource.id,
            "value": number(value),
            "takenAt": number(taken_at),
            "provenance": { "kind": "estimate", "observedAt": number(taken_at), "importedAt": number(taken_at) },
        }));
        read.push(resource.id);
    }
    let count = seeded.len();
    if count > 0
        && let Some(rows) = js::rows_mut(state, "snapshots")
    {
        rows.extend(seeded);
    }
    count
}

// ── Shared helpers ──────────────────────────────────────────────────────────

/// The preset a raw game row came from, tolerating any shape a legacy document holds.
fn preset_key_of(game: &Row) -> Option<&'static str> {
    preset_for_game(
        text(game, "name").unwrap_or(""),
        text(game, "short").unwrap_or(""),
        text(game, "presetKey"),
    )
    .map(|preset| preset.key.as_str())
}

/// `a === b` for two property reads, where `None` is `undefined`.
fn same_value(a: Option<&Value>, b: Option<&Value>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(Value::Number(a)), Some(Value::Number(b))) => a.as_f64() == b.as_f64(),
        (Some(Value::Object(_) | Value::Array(_)), _) | (_, Some(Value::Object(_) | Value::Array(_))) => false,
        (Some(a), Some(b)) => a == b,
        _ => false,
    }
}

/// `Number(value ?? 0)`.
fn number_or_zero(value: Option<&Value>) -> f64 {
    match value {
        None | Some(Value::Null) => 0.0,
        some => js::to_number(some),
    }
}

/// `bumpRow`: the clock bump a changed row gets, derived from the row itself so
/// every device lands on the same one.
fn bump_row(row: &mut Row) {
    let updated_at = num(row, "updatedAt").filter(|at| at.is_finite()).unwrap_or(0.0);
    row.insert("updatedAt".into(), number(updated_at + 1.0));
    if let Some(clock) = row.get_mut("hlc").and_then(Value::as_object_mut)
        && num(clock, "wall").is_some()
        && let Some(counter) = num(clock, "counter")
    {
        clock.insert("counter".into(), number(counter + 1.0));
    }
}

fn games_of(state: &Value) -> impl Iterator<Item = &Row> {
    js::rows(state, "games").iter().filter_map(Value::as_object)
}

/// Ids of the live games made from one preset.
fn live_preset_games(state: &Value, preset: &str) -> Vec<Option<Value>> {
    games_of(state)
        .filter(|game| !truthy(game.get("deleted")) && preset_key_of(game) == Some(preset))
        .map(|game| game.get("id").cloned())
        .collect()
}

fn owned_by(games: &[Option<Value>], row: &Row) -> bool {
    games.iter().any(|id| same_value(id.as_ref(), row.get("gameId")))
}

/// The record rows of a collection, mutably; none when it is not an array.
fn records_mut<'a>(state: &'a mut Value, collection: &str) -> impl Iterator<Item = &'a mut Row> {
    state
        .get_mut(collection)
        .and_then(Value::as_array_mut)
        .into_iter()
        .flatten()
        .filter_map(Value::as_object_mut)
}

// ── Steps ───────────────────────────────────────────────────────────────────

/// 3 → 4: both earlier Genshin palettes move to one pair, and a missing title font is set.
fn migrate_genshin_palette(state: &mut Value) -> bool {
    let mut changed = false;
    for game in records_mut(state, "games") {
        if preset_key_of(game) != Some("genshin") {
            continue;
        }
        let old_palette =
            text(game, "color").is_some_and(|color| matches!(color.to_lowercase().as_str(), "#8d6f26" | "#fefef3"));
        let missing_title_font = text(game, "titleFont").is_none_or(|font| js_trim(font).is_empty());
        if old_palette {
            game.insert("color".into(), json!("#f8efdb"));
            game.insert("color2".into(), json!("#d8c9b4"));
        }
        if missing_title_font {
            game.insert("titleFont".into(), json!("'Cinzel', serif"));
        }
        changed |= old_palette || missing_title_font;
    }
    changed
}

/// Removes retired fields from every row of one collection.
fn strip_keys(state: &mut Value, collection: &str, keys: &[&str]) -> bool {
    let mut changed = false;
    for row in records_mut(state, collection) {
        for key in keys {
            changed |= row.shift_remove(*key).is_some();
        }
    }
    changed
}

/// 4 → 5.
fn strip_resource_icons(state: &mut Value) -> bool {
    strip_keys(state, "resources", &["icon"])
}

/// 5 → 6.
fn strip_game_card_display_toggles(state: &mut Value) -> bool {
    strip_keys(state, "games", &["hideProgressRing", "hideEventStrip"])
}

/// 6 → 7: the untouched Genshin Crystalfly Trap becomes a seven-day timer.
fn migrate_crystalfly_trap_timer(state: &mut Value) -> bool {
    if !state.get("tasks").is_some_and(Value::is_array) {
        return false;
    }
    let genshin: Vec<String> = games_of(state)
        .filter(|game| preset_key_of(game) == Some("genshin"))
        .filter_map(|game| text(game, "id").map(str::to_owned))
        .collect();
    let mut changed = false;
    for task in records_mut(state, "tasks") {
        let untouched = text(task, "name") == Some("Crystalfly Trap (Crystal Cores)")
            && text(task, "gameId").is_some_and(|id| genshin.iter().any(|g| g == id))
            && !task.contains_key("mode");
        if untouched {
            task.insert("mode".into(), json!("timer"));
            task.insert("timerDurationMinutes".into(), json!(10_080));
            task.insert("timerStepMinutes".into(), json!(720));
            task.insert("timerEndsAt".into(), Value::Null);
            changed = true;
        }
    }
    changed
}

/// 7 → 8: the revised routines, applied once to existing accounts too. Every
/// stamp derives from the document, so devices with different clocks agree.
fn migrate_routine_defaults(state: &mut Value) -> bool {
    if !state.get("games").is_some_and(Value::is_array) || !state.get("tasks").is_some_and(Value::is_array) {
        return false;
    }
    let changed_at = ["games", "tasks", "completions"]
        .iter()
        .flat_map(|key| js::rows(state, key))
        .fold(0.0, |at, row| {
            let next = row.get("updatedAt").and_then(Value::as_f64).filter(|x| x.is_finite());
            js::max(at, next.map_or(0.0, |x| x + 1.0))
        });
    let games: Vec<Row> = games_of(state)
        .filter(|game| !truthy(game.get("deleted")))
        .cloned()
        .collect();
    let presets: Vec<(Option<&Value>, Option<&str>)> =
        games.iter().map(|game| (game.get("id"), preset_key_of(game))).collect();
    // `Map.get`: the last game with this id decides.
    let preset_of = |id: Option<&Value>| {
        presets
            .iter()
            .rev()
            .find(|(game_id, _)| same_value(*game_id, id))
            .and_then(|(_, key)| *key)
    };
    let uses: Vec<(Option<Value>, Option<Value>)> = js::rows(state, "completions")
        .iter()
        .filter_map(Value::as_object)
        .filter(|row| truthy(row.get("done")))
        .map(|row| (row.get("taskId").cloned(), row.get("updatedAt").cloned()))
        .collect();

    for task in records_mut(state, "tasks") {
        if truthy(task.get("deleted")) {
            continue;
        }
        upgrade_routine(task, preset_of(task.get("gameId")), changed_at, &uses);
    }

    let root = state.as_object_mut().expect("checked above");
    let mut chips = root.get("chips").and_then(Value::as_array).cloned().unwrap_or_default();
    let tasks = root
        .get_mut("tasks")
        .and_then(Value::as_array_mut)
        .expect("checked above");
    // A tombstone counts as present: never restore a task the player removed.
    let has_routine = |tasks: &[Value], game_id: Option<&Value>, key: &str, name: &str| {
        tasks.iter().filter_map(Value::as_object).any(|task| {
            same_value(task.get("gameId"), game_id)
                && (text(task, "presetTaskKey") == Some(key) || text(task, "name") == Some(name))
        })
    };
    // `{ id: `preset-<kind>:${String(game.id)}:<key>`, gameId: game.id, ...fields }`.
    let preset_row = |kind: &str, game_id: Option<&Value>, key: &str, fields: Value| {
        let mut row = Map::new();
        let id = game_id.map_or_else(|| "undefined".to_owned(), js::to_string);
        row.insert("id".into(), json!(format!("preset-{kind}:{id}:{key}")));
        if let Some(game_id) = game_id {
            row.insert("gameId".into(), game_id.clone());
        }
        if let Value::Object(fields) = fields {
            row.extend(fields);
        }
        Value::Object(row)
    };

    for game in &games {
        let id = game.get("id");
        if preset_of(id) != Some("wuwa") || has_routine(tasks, id, "wuwa-tacet-fields", "Tacet Fields ×4") {
            continue;
        }
        tasks.push(preset_row(
            "task",
            id,
            "wuwa-tacet-fields",
            json!({
                "presetTaskKey": "wuwa-tacet-fields", "name": "Tacet Fields ×4", "cadence": "daily",
                "mode": "count", "countTarget": 4, "intervalDays": 1, "anchorAt": number(changed_at), "core": false,
                "sort": 1, "updatedAt": number(changed_at),
            }),
        ));
    }
    for game in &games {
        let id = game.get("id");
        if preset_of(id) != Some("uma") {
            continue;
        }
        if !has_routine(tasks, id, "uma-independent-training", "Independent Training") {
            tasks.push(preset_row(
                "task",
                id,
                "uma-independent-training",
                json!({
                    "presetTaskKey": "uma-independent-training", "name": "Independent Training",
                    "cadence": "custom", "mode": "timer", "timerDurationMinutes": 50, "timerEndsAt": null,
                    "intervalDays": 1, "anchorAt": number(changed_at), "timelineLinked": false, "core": false,
                    "sort": 0, "updatedAt": number(changed_at),
                }),
            ));
        }
        let has_chip = chips
            .iter()
            .filter_map(Value::as_object)
            .any(|chip| same_value(chip.get("gameId"), id) && text(chip, "label") == Some("Independent Training"));
        if !has_chip {
            chips.push(preset_row(
                "chip",
                id,
                "uma-independent-training",
                json!({
                    "label": "Independent Training", "delta": -30, "sort": 0,
                    "updatedAt": number(changed_at),
                }),
            ));
        }
    }
    root.insert("chips".into(), Value::Array(chips));
    true
}

/// One task's share of `migrateRoutineDefaults`.
fn upgrade_routine(task: &mut Row, game: Option<&str>, changed_at: f64, uses: &[(Option<Value>, Option<Value>)]) {
    let keyed = truthy(task.get("presetTaskKey"));
    let matches = |task: &Row, key: &str, name: &str| {
        text(task, "presetTaskKey") == Some(key) || (!keyed && text(task, "name") == Some(name))
    };
    let updated_at = number(js::max(changed_at, number_or_zero(task.get("updatedAt")) + 1.0));
    if game == Some("nte")
        && matches(task, "nte-mews-flash", "Mews Flash lottery")
        && text(task, "name") == Some("Mews Flash lottery")
    {
        task.insert("deleted".into(), json!(true));
        task.insert("updatedAt".into(), updated_at);
        return;
    }
    if game != Some("genshin") {
        return;
    }
    let count_target = num(task, "countTarget");
    if (matches(task, "genshin-commissions", "Daily Commissions ×4") && count_target == Some(4.0))
        || (matches(task, "genshin-random-events", "Random Events ×10") && count_target == Some(10.0))
    {
        if text(task, "mode") == Some("count") {
            task.insert("mode".into(), json!("check"));
            task.insert("updatedAt".into(), updated_at);
            task.shift_remove("countTarget");
        }
        return;
    }
    let minutes = if matches(task, "genshin-parametric", "Parametric Transformer") {
        9_960.0
    } else if matches(task, "genshin-crystalfly", "Crystalfly Trap (Crystal Cores)") {
        10_080.0
    } else {
        return;
    };
    if (task.contains_key("mode") && text(task, "mode") != Some("check")) || !is_nullish(task, "timerDurationMinutes") {
        return;
    }
    let last_use = uses
        .iter()
        .filter(|(task_id, _)| same_value(task_id.as_ref(), task.get("id")))
        .fold(0.0, |latest, (_, at)| js::max(latest, number_or_zero(at.as_ref())));
    let ends_at = if !is_nullish(task, "timerEndsAt") {
        task["timerEndsAt"].clone()
    } else if last_use != 0.0 && !last_use.is_nan() {
        number(last_use + minutes * 60_000.0)
    } else {
        Value::Null
    };
    task.insert("mode".into(), json!("timer"));
    task.insert("timerDurationMinutes".into(), number(minutes));
    task.insert("timerStepMinutes".into(), json!(720));
    task.insert("timelineLinked".into(), json!(false));
    task.insert("timerEndsAt".into(), ends_at);
    task.insert("updatedAt".into(), updated_at);
}

/// 9 → 10: every row gets a change clock made from its own time and the
/// unknown device, so every copy of a v9 document upgrades identically.
fn migrate_change_clocks(state: &mut Value) -> bool {
    let Some(root) = state.as_object_mut() else {
        return false;
    };
    for collection in RECORD_COLLECTIONS {
        for row in root
            .get_mut(collection)
            .and_then(Value::as_array_mut)
            .into_iter()
            .flatten()
        {
            stamp(row);
        }
    }
    if let Some(settings) = root.get_mut("settings").and_then(Value::as_object_mut) {
        stamp_row(settings);
        if is_nullish(settings, "fieldHlc") {
            let fields = settings.get("fieldUpdatedAt").and_then(Value::as_object);
            let fallback = num(settings, "updatedAt").unwrap_or(0.0);
            let field_hlc: Map<String, Value> = ["quietStart", "quietEnd", "localTz", "sleepHours"]
                .into_iter()
                .map(|field| {
                    let at = fields.and_then(|fields| num(fields, field)).unwrap_or(fallback);
                    (field.to_owned(), legacy_hlc(at).to_value())
                })
                .collect();
            settings.insert("fieldHlc".into(), Value::Object(field_hlc));
        }
    }
    true
}

fn stamp(row: &mut Value) {
    if let Some(row) = row.as_object_mut() {
        stamp_row(row);
    }
}

fn stamp_row(row: &mut Row) {
    let at = num(row, "updatedAt").or_else(|| num(row, "takenAt")).unwrap_or(0.0);
    if is_nullish(row, "hlc") {
        let at = if at.is_finite() { at } else { 0.0 };
        row.insert("hlc".into(), legacy_hlc(at).to_value());
    }
    if is_nullish(row, "deviceId") {
        row.insert("deviceId".into(), json!(UNKNOWN_DEVICE));
    }
}

/// 10 → 11: NTE 1.5 overflow storage. Character Pixels and City Stamina gain
/// their reserves (unless the player set one), and the shipped "Empty City
/// Stamina before Monday" routine retires.
fn migrate_nte_reserves(state: &mut Value) -> bool {
    let nte = live_preset_games(state, "nte");
    if nte.is_empty() {
        return false;
    }
    for row in records_mut(state, "resources") {
        if truthy(row.get("deleted")) || !owned_by(&nte, row) {
            continue;
        }
        let (cap, label) = match text(row, "name") {
            Some("Character Pixels") => (2400, "Photo Paper Supply"),
            Some("City Stamina") => (1000, "City Stamina Reserve"),
            _ => continue,
        };
        if num(row, "reserveCap").is_some_and(|cap| cap > 0.0) {
            continue;
        }
        row.insert("reserveCap".into(), json!(cap));
        row.insert("reserveLabel".into(), json!(label));
        bump_row(row);
    }
    for row in records_mut(state, "tasks") {
        // Only the routine as shipped; a renamed one is the player's own.
        let shipped = text(row, "name") == Some("Empty City Stamina before Monday")
            && row
                .get("presetTaskKey")
                .is_none_or(|key| key.as_str() == Some("nte-city-stamina"));
        if truthy(row.get("deleted")) || !owned_by(&nte, row) || !shipped {
            continue;
        }
        row.insert("deleted".into(), json!(true));
        bump_row(row);
    }
    true
}

/// 12 → 13: NTE's Europe server keeps fixed UTC+1, and City Stamina has no
/// reserve after all. A reserve the player set up themselves is left alone.
fn migrate_nte_corrections(state: &mut Value) -> bool {
    let nte = live_preset_games(state, "nte");
    if nte.is_empty() {
        return false;
    }
    for game in records_mut(state, "games") {
        let is_nte = !truthy(game.get("deleted")) && preset_key_of(game) == Some("nte");
        if is_nte && text(game, "tz") == Some("Europe/Warsaw") {
            game.insert("tz".into(), json!("Etc/GMT-1"));
            bump_row(game);
        }
    }
    for row in records_mut(state, "resources") {
        let added = text(row, "name") == Some("City Stamina")
            && num(row, "reserveCap") == Some(1000.0)
            && text(row, "reserveLabel") == Some("City Stamina Reserve");
        if truthy(row.get("deleted")) || !owned_by(&nte, row) || !added {
            continue;
        }
        row.insert("reserveCap".into(), json!(0));
        bump_row(row);
        row.shift_remove("reserveLabel");
        row.shift_remove("reserveRegenMinutes");
    }
    true
}

/// A row's stored clock when valid, else one made from its `updatedAt`.
fn clock_of(row: &Value) -> Hlc {
    row.get("hlc")
        .and_then(Hlc::from_value)
        .unwrap_or_else(|| legacy_hlc(row.get("updatedAt").and_then(Value::as_f64).unwrap_or(0.0)))
}

/// 13 → 14: event progress moves to an `ev:` quest mark carrying the event
/// row's own clock, so every device emits identical marks. An existing mark at
/// least as new is the player's later word and is kept.
fn migrate_event_marks(state: &mut Value) -> bool {
    let Some(root) = state.as_object_mut() else {
        return false;
    };
    let mut marks = root
        .get("questMarks")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut index: HashMap<String, usize> = HashMap::new();
    for (at, mark) in marks.iter().enumerate() {
        if let Some(id) = mark.get("id").and_then(Value::as_str) {
            index.insert(id.to_owned(), at);
        }
    }
    let events = root
        .get("events")
        .and_then(Value::as_array)
        .map_or(&[][..], Vec::as_slice);
    for event in events.iter().filter_map(Value::as_object) {
        let (Some(id), Some(game_id)) = (text(event, "id"), text(event, "gameId")) else {
            continue;
        };
        let done = event.get("done") == Some(&Value::Bool(true));
        let parts_done = num(event, "partsDone").unwrap_or(0.0);
        if truthy(event.get("deleted")) || (!done && (parts_done.is_nan() || parts_done <= 0.0)) {
            continue;
        }
        let source_key = text(event, "sourceKey").filter(|key| !key.is_empty());
        let Some(target) = mark_target(&event_ref(id, source_key)) else {
            continue;
        };
        let row = Value::Object(event.clone());
        let clock = clock_of(&row);
        let mut ids = vec![quest_mark_id(game_id, &format!("ev:id:{id}"), None)];
        if let Some(key) = source_key {
            ids.push(quest_mark_id(game_id, &format!("ev:{key}"), None));
        }
        let newer = ids.iter().any(|id| {
            index
                .get(id)
                .map(|at| &marks[*at])
                .is_some_and(|mark| mark.is_object() && compare_hlc(&clock_of(mark), &clock) != Ordering::Less)
        });
        if newer {
            continue;
        }
        let mark_id = quest_mark_id(game_id, &target.quest_id, None);
        let mark = json!({
            "id": mark_id,
            "gameId": game_id,
            "questId": target.quest_id,
            "state": if done { "done" } else { "partial" },
            "updatedAt": num(event, "updatedAt").map_or_else(|| json!(clock.wall), number),
            "hlc": clock.to_value(),
            "deviceId": clock.device,
        });
        match index.get(&mark_id) {
            Some(at) => marks[*at] = mark,
            None => {
                index.insert(mark_id, marks.len());
                marks.push(mark);
            }
        }
    }
    root.insert("questMarks".into(), Value::Array(marks));
    if !root.get("achievementLedgers").is_some_and(Value::is_array) {
        root.insert("achievementLedgers".into(), json!([]));
    }
    true
}

// ── Content normalizers ─────────────────────────────────────────────────────

/// Verbose preset-shipped resource names and their short forms.
const SHORT_PRESET_RESOURCES: [(&str, &str, &str); 2] = [
    ("nikke", "Outpost Defense (hours stored)", "Outpost Defense"),
    ("crumble", "Auto Hunt (hours banked)", "Auto Hunt"),
];

/// `(preset, presetTaskKey, oldName, nextName)`.
const SHORT_PRESET_TASKS: &[(&str, &str, &str, &str)] = &[
    (
        "genshin",
        "genshin-expeditions",
        "Expeditions (collect + resend)",
        "Expeditions",
    ),
    (
        "genshin",
        "genshin-crystalfly",
        "Crystalfly Trap (Crystal Cores)",
        "Crystalfly Trap",
    ),
    ("hsr", "hsr-assignments", "Assignments (collect)", "Assignments"),
    (
        "hsr",
        "hsr-universe",
        "Weekly points: Divergent Universe / Currency Wars",
        "Currency Wars / DU points",
    ),
    (
        "hsr",
        "hsr-embers-exchange",
        "Embers Exchange: Passes for Undying Embers",
        "Embers Exchange",
    ),
    ("zzz", "zzz-coffee", "Coffee (+80 Battery)", "Coffee"),
    ("zzz", "zzz-ridu", "Ridu Weekly (800 points)", "Ridu Weekly (800)"),
    (
        "zzz",
        "zzz-hollow-zero",
        "Hollow Zero bounties (8,000 Shadow Crystal Data)",
        "Hollow Zero bounties",
    ),
    (
        "zzz",
        "zzz-residual-signal",
        "Signal Shop: 5 Encrypted Master Tapes for Fading Signal",
        "Signal Shop: Master Tapes",
    ),
    (
        "wuwa",
        "wuwa-roguelike",
        "Thousand Gateways / Phantasma Dreamland (160 Astrite)",
        "Thousand Gateways / Dreamland",
    ),
    (
        "wuwa",
        "wuwa-souvenir-store",
        "Item Exchange: Tides for Oscillated Coral (×7 each)",
        "Coral Exchange ×7",
    ),
    (
        "nte",
        "nte-daily-quests",
        "Daily quests / 100 Participation",
        "Daily quests (100)",
    ),
    (
        "nte",
        "nte-special-commissions",
        "Special Delivery Commission (Old Mailbox)",
        "Special Delivery",
    ),
    (
        "nte",
        "nte-city-stamina-spend",
        "City Stamina before the Monday refill",
        "City Stamina weekly",
    ),
    (
        "nte",
        "nte-tycoon-fund",
        "Tycoon Incentive Fund (1M Fons)",
        "Tycoon Incentive Fund",
    ),
    (
        "lads",
        "lads-supply-claims",
        "Supply claims (noon + night)",
        "Supply claims",
    ),
    (
        "lads",
        "lads-friend-stamina",
        "Friend Stamina (send + claim)",
        "Friend Stamina",
    ),
    (
        "lads",
        "lads-galaxy-explorer",
        "Galaxy Explorer (collect + resend)",
        "Galaxy Explorer",
    ),
    (
        "lads",
        "lads-weekly-agenda",
        "Weekly Agenda (all tiers)",
        "Weekly Agenda",
    ),
    (
        "uma",
        "uma-daily-missions",
        "Daily Missions (30 Carats)",
        "Daily Missions",
    ),
    (
        "nikke",
        "nikke-daily-missions",
        "Daily Missions (100 points)",
        "Daily Missions (100)",
    ),
    (
        "nikke",
        "nikke-social-points",
        "Social Points (send + claim)",
        "Social Points",
    ),
    (
        "nikke",
        "nikke-weekly-missions",
        "Weekly Missions (100 points)",
        "Weekly Missions (100)",
    ),
    (
        "endfield",
        "endfield-dijiang",
        "Dijiang cabins (collect + restock)",
        "Dijiang cabins",
    ),
    (
        "endfield",
        "endfield-outpost-trade",
        "Outpost trade before Stock Bills cap",
        "Stock Bills outpost trade",
    ),
    (
        "endfield",
        "endfield-weekly-routine",
        "Weekly Routine (10 points)",
        "Weekly Routine (10)",
    ),
    (
        "endfield",
        "endfield-etchspace",
        "Etchspace Salvage focus commissions ×3",
        "Etchspace Salvage ×3",
    ),
    (
        "endfield",
        "endfield-stock-redistribution",
        "Stock Redistribution weekly goods",
        "Stock Redistribution",
    ),
    (
        "crumble",
        "crumble-guild-conquest",
        "Guild Conquest hits before Monday 12:00",
        "Guild Conquest hits",
    ),
];

/// `shortenPresetCopy`: shortens verbose preset-shipped names, never touching
/// a player's own edit or a tombstone.
fn shorten_preset_copy(state: &mut Value) -> bool {
    let presets: Vec<(Option<Value>, &str)> = games_of(state)
        .filter(|game| !truthy(game.get("deleted")))
        .filter_map(|game| Some((game.get("id").cloned(), preset_key_of(game)?)))
        .collect();
    if presets.is_empty() {
        return false;
    }
    // `Map.set`: the last game with an id decides.
    let preset_of = |row: &Row| {
        presets
            .iter()
            .rev()
            .find(|(id, _)| same_value(id.as_ref(), row.get("gameId")))
            .map(|(_, key)| *key)
    };
    let mut changed = false;
    for row in records_mut(state, "resources") {
        let (Some(name), Some(preset)) = (text(row, "name"), preset_of(row)) else {
            continue;
        };
        let rule = SHORT_PRESET_RESOURCES
            .iter()
            .find(|(owner, old, _)| *owner == preset && *old == name);
        if let (false, Some((_, _, next))) = (truthy(row.get("deleted")), rule) {
            row.insert("name".into(), json!(next));
            bump_row(row);
            changed = true;
        }
    }
    for row in records_mut(state, "tasks") {
        let (Some(name), Some(preset)) = (text(row, "name"), preset_of(row)) else {
            continue;
        };
        let rule = SHORT_PRESET_TASKS.iter().find(|(owner, key, old, _)| {
            *owner == preset
                && *old == name
                && row
                    .get("presetTaskKey")
                    .is_none_or(|stored| stored.as_str() == Some(key))
        });
        if let (false, Some((_, _, _, next))) = (truthy(row.get("deleted")), rule) {
            row.insert("name".into(), json!(next));
            bump_row(row);
            changed = true;
        }
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::{event, game, resource, row, snapshot, state as make_state, task, with};

    fn migrated(mut state: Value) -> Value {
        migrate_state(&mut state).unwrap();
        state
    }

    #[test]
    fn refuses_a_newer_schema_untouched() {
        let mut future = with(
            make_state(json!({})),
            json!({ "schemaVersion": 15, "futureField": "keep me" }),
        );
        let before = future.clone();
        let error = migrate_state(&mut future).unwrap_err();
        assert!(error.to_string().contains("newer version"));
        assert_eq!(future, before);
    }

    #[test]
    fn aligns_legacy_genshin_accounts_without_overwriting_custom_fields() {
        let old = json!({ "color": "#8d6f26", "color2": "#352a54" });
        let state = make_state(json!({
            "schemaVersion": 3,
            "games": [
                game(with(old.clone(), json!({ "id": "eu", "presetKey": "genshin" }))),
                game(json!({ "id": "na", "name": "Renamed NA account", "short": "gi", "color": "#8D6F26", "color2": "#352a54" })),
                game(with(old.clone(), json!({ "id": "asia", "name": "Genshin Impact", "short": "Asia" }))),
                game(json!({ "id": "legacy-cream", "presetKey": "genshin", "color": "#fefef3", "color2": "#352a54" })),
                game(json!({ "id": "custom-palette", "presetKey": "genshin", "color": "#123456", "color2": "#654321" })),
                game(with(old.clone(), json!({ "id": "custom-font", "presetKey": "genshin", "titleFont": "'Orbitron', sans-serif" }))),
                game(with(old, json!({ "id": "unrelated" }))),
            ],
        }));
        let mut migrated = migrated(state);
        let look = |state: &Value, id: &str| {
            let game = row(state, "games", id);
            (
                game["color"].clone(),
                game["color2"].clone(),
                game.get("titleFont").cloned(),
            )
        };
        let cinzel = Some(json!("'Cinzel', serif"));
        for id in ["eu", "na", "asia", "legacy-cream"] {
            assert_eq!(
                look(&migrated, id),
                (json!("#f8efdb"), json!("#d8c9b4"), cinzel.clone()),
                "{id}"
            );
        }
        assert_eq!(
            look(&migrated, "custom-palette"),
            (json!("#123456"), json!("#654321"), cinzel)
        );
        assert_eq!(
            look(&migrated, "custom-font"),
            (
                json!("#f8efdb"),
                json!("#d8c9b4"),
                Some(json!("'Orbitron', sans-serif"))
            )
        );
        assert_eq!(look(&migrated, "unrelated"), (json!("#8d6f26"), json!("#352a54"), None));
        assert_eq!(migrated["schemaVersion"], 14);
        let again = migrated.clone();
        assert_eq!(migrate_state(&mut migrated), Ok(false));
        assert_eq!(migrated, again);
    }

    #[test]
    fn strips_legacy_resource_icons_and_card_toggles() {
        let icons = migrated(with(
            make_state(json!({})),
            json!({ "schemaVersion": 4, "resources": [resource(json!({ "icon": "comet" }))] }),
        ));
        assert_eq!(icons["schemaVersion"], 14);
        assert!(icons["resources"][0].get("icon").is_none());

        let toggles = migrated(with(
            make_state(json!({})),
            json!({ "schemaVersion": 5, "games": [game(json!({ "hideProgressRing": true, "hideEventStrip": true }))] }),
        ));
        assert!(toggles["games"][0].get("hideProgressRing").is_none());
        assert!(toggles["games"][0].get("hideEventStrip").is_none());
    }

    #[test]
    fn upgrades_only_the_untouched_crystalfly_trap() {
        let name = "Crystalfly Trap (Crystal Cores)";
        let migrated = migrated(make_state(json!({
            "schemaVersion": 6,
            "games": [
                game(json!({ "id": "genshin", "presetKey": "genshin", "name": "Renamed account" })),
                game(json!({ "id": "other", "name": "Other game", "short": "OG" })),
            ],
            "tasks": [
                task(json!({ "id": "untouched", "gameId": "genshin", "name": name })),
                task(json!({ "id": "custom-check", "gameId": "genshin", "name": name, "mode": "check" })),
                task(json!({ "id": "custom-count", "gameId": "genshin", "name": name, "mode": "count", "countTarget": 2 })),
                task(json!({ "id": "other-game", "gameId": "other", "name": name })),
            ],
        })));
        let untouched = row(&migrated, "tasks", "untouched");
        assert_eq!(untouched["mode"], "timer");
        assert_eq!(untouched["timerDurationMinutes"], 10_080);
        assert_eq!(untouched["timerStepMinutes"], 720);
        assert_eq!(untouched["timerEndsAt"], Value::Null);
        // Previously-normalized defaults carry an explicit check mode too.
        assert_eq!(row(&migrated, "tasks", "custom-check")["mode"], "timer");
        assert_eq!(row(&migrated, "tasks", "custom-count")["mode"], "count");
        assert!(row(&migrated, "tasks", "other-game").get("mode").is_none());
    }

    #[test]
    fn updates_routine_defaults_keeps_custom_and_deleted_and_is_idempotent() {
        let games: Vec<Value> = ["genshin", "nte", "wuwa", "uma"]
            .iter()
            .map(|key| game(json!({ "id": key, "presetKey": key })))
            .collect();
        let state = make_state(json!({
            "schemaVersion": 7,
            "games": games,
            "tasks": [
                task(json!({ "id": "commissions", "gameId": "genshin", "presetTaskKey": "genshin-commissions", "mode": "count", "countTarget": 4 })),
                task(json!({ "id": "random", "gameId": "genshin", "presetTaskKey": "genshin-random-events", "mode": "count", "countTarget": 10 })),
                task(json!({ "id": "parametric", "gameId": "genshin", "presetTaskKey": "genshin-parametric", "cadence": "custom", "mode": "check" })),
                task(json!({ "id": "crystal", "gameId": "genshin", "presetTaskKey": "genshin-crystalfly", "cadence": "custom", "mode": "check" })),
                task(json!({ "id": "custom", "gameId": "genshin", "presetTaskKey": "genshin-parametric", "mode": "timer", "timerDurationMinutes": 90 })),
                task(json!({ "id": "mews", "gameId": "nte", "presetTaskKey": "nte-mews-flash", "name": "Mews Flash lottery" })),
                task(json!({ "id": "deleted", "gameId": "uma", "presetTaskKey": "uma-independent-training", "deleted": true })),
            ],
            "completions": [{ "id": "used", "taskId": "parametric", "periodKey": "old", "done": true, "updatedAt": 1000 }],
        }));
        let mut migrated = migrated(state);
        assert_eq!(row(&migrated, "tasks", "commissions")["mode"], "check");
        assert!(row(&migrated, "tasks", "random").get("countTarget").is_none());
        let parametric = row(&migrated, "tasks", "parametric");
        assert_eq!(parametric["mode"], "timer");
        assert_eq!(parametric["timerDurationMinutes"], 9960);
        assert_eq!(parametric["timerEndsAt"], 1000 + 9960 * 60_000);
        let crystal = row(&migrated, "tasks", "crystal");
        assert_eq!(
            (crystal["timerDurationMinutes"].clone(), crystal["timerEndsAt"].clone()),
            (json!(10080), Value::Null)
        );
        assert_eq!(row(&migrated, "tasks", "custom")["timerDurationMinutes"], 90);
        assert_eq!(row(&migrated, "tasks", "mews")["deleted"], true);
        let tasks = migrated["tasks"].as_array().unwrap();
        let keyed = |key: &str| {
            tasks
                .iter()
                .filter(|task| task["presetTaskKey"] == key)
                .collect::<Vec<_>>()
        };
        assert_eq!(keyed("uma-independent-training").len(), 1);
        let tacet = keyed("wuwa-tacet-fields")[0];
        assert_eq!(
            (&tacet["cadence"], &tacet["mode"], &tacet["countTarget"]),
            (&json!("daily"), &json!("count"), &json!(4))
        );
        assert_eq!(tacet["id"], "preset-task:wuwa:wuwa-tacet-fields");
        let chip = &migrated["chips"][0];
        assert_eq!(
            (&chip["gameId"], &chip["label"], &chip["delta"]),
            (&json!("uma"), &json!("Independent Training"), &json!(-30))
        );
        assert_eq!(chip["id"], "preset-chip:uma:uma-independent-training");
        let again = migrated.clone();
        migrate_state(&mut migrated).unwrap();
        assert_eq!(migrated, again);
    }

    #[test]
    fn stamps_every_row_with_a_deterministic_clock() {
        let mut state = make_state(json!({
            "schemaVersion": 9,
            "games": [game(json!({ "updatedAt": 42 }))],
            "snapshots": [snapshot(json!({ "takenAt": 7 }))],
        }));
        let settings = state["settings"].as_object_mut().unwrap();
        settings.shift_remove("hlc");
        settings.insert("fieldUpdatedAt".into(), json!({ "localTz": 12 }));
        settings.insert("updatedAt".into(), json!(3));
        let migrated = migrated(state);
        assert_eq!(
            migrated["games"][0]["hlc"],
            json!({ "wall": 42, "counter": 0, "device": "Unknown device" })
        );
        assert_eq!(migrated["snapshots"][0]["hlc"]["wall"], 7);
        assert_eq!(migrated["snapshots"][0]["deviceId"], "Unknown device");
        let field_hlc = &migrated["settings"]["fieldHlc"];
        assert_eq!(field_hlc["localTz"]["wall"], 12);
        assert_eq!(field_hlc["quietStart"]["wall"], 3);
        assert_eq!(migrated["settings"]["hlc"]["wall"], 3);
    }

    #[test]
    fn seeds_missing_energy_clocks_and_full_weekly_stock_once() {
        let real = snapshot(json!({ "id": "real", "resourceId": "has-reading", "value": 42, "takenAt": 5_000 }));
        let mut state = make_state(json!({
            "resources": [
                resource(json!({ "id": "missing-reading", "kind": "regen" })),
                resource(json!({ "id": "has-reading", "kind": "regen" })),
                resource(json!({ "id": "counter", "kind": "counter", "regenMinutes": 0 })),
                resource(json!({ "id": "weekly", "kind": "weekly", "regenMinutes": 0 })),
                resource(json!({ "id": "deleted", "kind": "regen", "deleted": true })),
            ],
            "snapshots": [real.clone()],
        }));
        let mut calls = 0;
        let mut ids = || {
            calls += 1;
            format!("seed-{calls}")
        };
        assert_eq!(seed_missing_regen_snapshots(&mut state, 10_000.0, &mut ids), 2);
        let once = state.clone();
        assert_eq!(seed_missing_regen_snapshots(&mut state, 70_000.0, &mut ids), 0);
        assert_eq!(state, once);
        assert_eq!(calls, 2);
        let estimate = json!({ "kind": "estimate", "observedAt": 10_000, "importedAt": 10_000 });
        assert_eq!(
            state["snapshots"],
            json!([
                real,
                { "id": "seed-1", "resourceId": "missing-reading", "value": 0, "takenAt": 10_000, "provenance": estimate },
                { "id": "seed-2", "resourceId": "weekly", "value": 200, "takenAt": 10_000, "provenance": estimate },
            ])
        );
    }

    #[test]
    fn a_zero_seeded_resource_projects_upward() {
        let mut state = make_state(json!({ "resources": [resource(json!({ "kind": "regen", "regenMinutes": 8 }))] }));
        seed_missing_regen_snapshots(&mut state, 1_000.0, &mut || "seed".into());
        let resource: Resource = serde_json::from_value(state["resources"][0].clone()).unwrap();
        let snap = serde_json::from_value(state["snapshots"][0].clone()).unwrap();
        let projection = memoria_core::energy::project_energy(&resource, Some(&snap), 1_000.0 + 16.0 * 60_000.0, None);
        assert_eq!((projection.value, projection.has_snapshot), (2.0, true));
    }

    fn nte_reserves() -> Value {
        make_state(json!({
            "schemaVersion": 10,
            "games": [
                game(json!({ "id": "nte", "name": "Neverness to Everness", "presetKey": "nte" })),
                game(json!({ "id": "hsr", "presetKey": "hsr" })),
            ],
            "resources": [
                resource(json!({ "id": "px", "gameId": "nte", "name": "Character Pixels", "cap": 240, "regenMinutes": 6, "reserveCap": 0 })),
                resource(json!({ "id": "cs", "gameId": "nte", "name": "City Stamina", "cap": 100, "kind": "weekly", "reserveCap": 0 })),
                resource(json!({ "id": "own", "gameId": "nte", "name": "City Stamina", "cap": 100, "reserveCap": 50, "reserveLabel": "Mine" })),
                resource(json!({ "id": "other", "gameId": "hsr", "name": "Character Pixels", "reserveCap": 0 })),
            ],
            "tasks": [
                task(json!({ "id": "empty", "gameId": "nte", "name": "Empty City Stamina before Monday", "presetTaskKey": "nte-city-stamina" })),
                task(json!({ "id": "renamed", "gameId": "nte", "name": "Spend stamina", "presetTaskKey": "nte-city-stamina" })),
            ],
        }))
    }

    #[test]
    fn adds_nte_reserves_and_retires_the_monday_routine() {
        let migrated = migrated(nte_reserves());
        let px = row(&migrated, "resources", "px");
        assert_eq!(
            (&px["reserveCap"], &px["reserveLabel"]),
            (&json!(2400), &json!("Photo Paper Supply"))
        );
        // The 12 -> 13 step takes the City Stamina reserve off again.
        assert_eq!(row(&migrated, "resources", "cs")["reserveCap"], 0);
        let own = row(&migrated, "resources", "own");
        assert_eq!((&own["reserveCap"], &own["reserveLabel"]), (&json!(50), &json!("Mine")));
        assert_eq!(row(&migrated, "resources", "other")["reserveCap"], 0);
        assert_eq!(row(&migrated, "tasks", "empty")["deleted"], true);
        assert!(!truthy(row(&migrated, "tasks", "renamed").get("deleted")));
    }

    #[test]
    fn upgrades_every_device_to_the_same_newer_clock() {
        let mut before = nte_reserves();
        before["resources"][0]["hlc"] = json!({ "wall": 1_000, "counter": 2, "device": "pc" });
        let first = migrated(before.clone());
        assert_eq!(first, migrated(before));
        let px = row(&first, "resources", "px");
        assert_eq!((&px["hlc"]["counter"], &px["hlc"]["wall"]), (&json!(3), &json!(1_000)));
    }

    fn nte_corrections() -> Value {
        make_state(json!({
            "schemaVersion": 12,
            "games": [
                game(json!({ "id": "nte", "name": "Neverness to Everness", "presetKey": "nte", "tz": "Europe/Warsaw", "updatedAt": 5 })),
                game(json!({ "id": "na", "name": "Neverness to Everness", "presetKey": "nte", "tz": "Etc/GMT+5" })),
            ],
            "resources": [
                resource(json!({ "id": "cs", "gameId": "nte", "name": "City Stamina", "cap": 700, "kind": "weekly", "reserveCap": 1000, "reserveLabel": "City Stamina Reserve" })),
                resource(json!({ "id": "own", "gameId": "nte", "name": "City Stamina", "cap": 700, "reserveCap": 50, "reserveLabel": "Mine" })),
                resource(json!({ "id": "px", "gameId": "nte", "name": "Character Pixels", "reserveCap": 2400, "reserveLabel": "Photo Paper Supply" })),
            ],
        }))
    }

    #[test]
    fn moves_nte_europe_to_fixed_utc_plus_one_and_drops_the_stamina_reserve() {
        let migrated = migrated(nte_corrections());
        let nte = row(&migrated, "games", "nte");
        assert_eq!((&nte["tz"], &nte["updatedAt"]), (&json!("Etc/GMT-1"), &json!(6)));
        assert_eq!(row(&migrated, "games", "na")["tz"], "Etc/GMT+5");
        let cs = row(&migrated, "resources", "cs");
        assert_eq!(cs["reserveCap"], 0);
        assert!(cs.get("reserveLabel").is_none());
        assert_eq!(row(&migrated, "resources", "own")["reserveLabel"], "Mine");
        assert_eq!(row(&migrated, "resources", "px")["reserveCap"], 2400);
        assert_eq!(migrated, super::tests::migrated(nte_corrections()));
    }

    fn v13() -> Value {
        let clock =
            |wall: u64, counter: u64, device: &str| json!({ "wall": wall, "counter": counter, "device": device });
        let mut state = make_state(json!({
            "schemaVersion": 13,
            "events": [
                event(json!({ "id": "e1", "sourceKey": "genshin:21970", "done": true, "updatedAt": 70, "hlc": clock(70, 3, "phone") })),
                event(json!({ "id": "e2", "partsDone": 2, "parts": 3, "updatedAt": 80, "hlc": clock(80, 0, "phone") })),
                event(json!({ "id": "e3", "sourceKey": "genshin:1", "done": true, "updatedAt": 90, "hlc": clock(90, 0, "phone") })),
                event(json!({ "id": "e4", "sourceKey": "genshin:2", "done": true, "updatedAt": 95, "hlc": clock(95, 0, "phone") })),
                event(json!({ "id": "e5", "done": true, "deleted": true, "updatedAt": 99, "hlc": clock(99, 0, "phone") })),
                event(json!({ "id": "e6", "partsDone": 0, "updatedAt": 99, "hlc": clock(99, 0, "phone") })),
            ],
            "questMarks": [
                { "id": "g1|ev:genshin:1", "gameId": "g1", "questId": "ev:genshin:1", "state": "partial", "deleted": true, "updatedAt": 91, "hlc": clock(91, 0, "pc") },
                { "id": "g1|ev:genshin:2", "gameId": "g1", "questId": "ev:genshin:2", "state": "partial", "updatedAt": 10, "hlc": clock(10, 0, "pc") },
            ],
        }));
        state.as_object_mut().unwrap().shift_remove("achievementLedgers");
        state
    }

    #[test]
    fn turns_event_progress_into_marks_with_the_event_clock() {
        let migrated = migrated(v13());
        assert_eq!(migrated["schemaVersion"], 14);
        assert_eq!(migrated["achievementLedgers"], json!([]));
        let marks: Vec<_> = migrated["questMarks"]
            .as_array()
            .unwrap()
            .iter()
            .map(|mark| {
                (
                    mark["id"].as_str().unwrap(),
                    mark["state"].as_str().unwrap(),
                    truthy(mark.get("deleted")),
                    mark["hlc"]["wall"].as_u64().unwrap(),
                    mark["hlc"]["counter"].as_u64().unwrap(),
                    mark["hlc"]["device"].as_str().unwrap(),
                )
            })
            .collect();
        assert_eq!(
            marks,
            [
                ("g1|ev:genshin:1", "partial", true, 91, 0, "pc"),
                ("g1|ev:genshin:2", "done", false, 95, 0, "phone"),
                ("g1|ev:genshin:21970", "done", false, 70, 3, "phone"),
                ("g1|ev:id:e2", "partial", false, 80, 0, "phone"),
            ]
        );
        let tree = crate::model::TreeState::from_document(&migrated);
        let status = |id: &str| {
            let event = tree.events.iter().find(|event| event.id == id).unwrap();
            crate::marks::event_status(&tree.quest_marks, event)
        };
        use crate::marks::EventProgress;
        assert_eq!(status("e1"), EventProgress::Done);
        assert_eq!(status("e2"), EventProgress::Partial);
        assert_eq!(status("e3"), EventProgress::None);
    }

    #[test]
    fn event_marks_are_deterministic_and_idempotent() {
        let first = serde_json::to_string(&migrated(v13())).unwrap();
        assert_eq!(serde_json::to_string(&migrated(v13())).unwrap(), first);
        let again = migrated(serde_json::from_str(&first).unwrap());
        assert_eq!(serde_json::to_string(&again).unwrap(), first);
    }

    #[test]
    fn content_normalizers_leave_current_documents_as_they_are() {
        let current = make_state(json!({}));
        let mut state = current.clone();
        assert_eq!(migrate_state(&mut state), Ok(false));
        assert!(!normalize_content(&mut state));
        assert_eq!(state, current);
        let mut null = Value::Null;
        assert!(!normalize_content(&mut null));
        assert_eq!(null, Value::Null);
    }

    #[test]
    fn content_normalizers_are_idempotent_and_deterministic() {
        fn rename(state: &mut Value) -> bool {
            let mut changed = false;
            for game in records_mut(state, "games") {
                if text(game, "name") == Some("Old") {
                    game.insert("name".into(), json!("New"));
                    let at = num(game, "updatedAt").unwrap_or(0.0);
                    game.insert("updatedAt".into(), number(at + 1.0));
                    changed = true;
                }
            }
            changed
        }
        let raw = make_state(json!({ "games": [game(json!({ "name": "Old", "updatedAt": 5 }))] }));
        let mut once = raw.clone();
        assert!(normalize_content_with(&mut once, &[rename]));
        let mut twice = once.clone();
        assert!(!normalize_content_with(&mut twice, &[rename]));
        assert_eq!(twice, once);
        for normalize in CONTENT_NORMALIZERS {
            let mut first = make_state(json!({}));
            normalize(&mut first);
            let mut second = first.clone();
            normalize(&mut second);
            assert_eq!(second, first);
        }
    }

    #[test]
    fn shortens_only_untouched_preset_copy() {
        let mut state = make_state(json!({
            "games": [
                game(json!({ "id": "zzz", "presetKey": "zzz" })),
                game(json!({ "id": "nikke", "presetKey": "nikke" })),
            ],
            "resources": [
                resource(json!({ "id": "outpost", "gameId": "nikke", "name": "Outpost Defense (hours stored)", "hlc": { "wall": 9, "counter": 1, "device": "pc" } })),
                resource(json!({ "id": "gone", "gameId": "nikke", "name": "Outpost Defense (hours stored)", "deleted": true })),
            ],
            "tasks": [
                task(json!({ "id": "coffee", "gameId": "zzz", "name": "Coffee (+80 Battery)", "presetTaskKey": "zzz-coffee" })),
                task(json!({ "id": "mine", "gameId": "zzz", "name": "Coffee (+80 Battery)", "presetTaskKey": "my-coffee" })),
                task(json!({ "id": "legacy", "gameId": "zzz", "name": "Ridu Weekly (800 points)" })),
            ],
        }));
        assert!(normalize_content(&mut state));
        let outpost = row(&state, "resources", "outpost");
        assert_eq!(
            (&outpost["name"], &outpost["updatedAt"], &outpost["hlc"]["counter"]),
            (&json!("Outpost Defense"), &json!(2), &json!(2))
        );
        assert_eq!(
            row(&state, "resources", "gone")["name"],
            "Outpost Defense (hours stored)"
        );
        assert_eq!(row(&state, "tasks", "coffee")["name"], "Coffee");
        assert_eq!(row(&state, "tasks", "mine")["name"], "Coffee (+80 Battery)");
        assert_eq!(row(&state, "tasks", "legacy")["name"], "Ridu Weekly (800)");
        let once = state.clone();
        assert!(!normalize_content(&mut state));
        assert_eq!(state, once);
    }

    #[test]
    fn matches_the_typescript_output_byte_for_byte() {
        let mut state: Value = serde_json::from_str(include_str!("../tests/data/migrate-v3.json")).unwrap();
        assert_eq!(migrate_state(&mut state), Ok(true));
        let golden = include_str!("../tests/data/migrate-v3.golden.json").trim_end();
        assert_eq!(serde_json::to_string(&state).unwrap(), golden);
    }
}
