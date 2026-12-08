//! `applyConnectorObservation` (`connectors/apply.ts`): one account reading
//! written into a game — a snapshot per energy bar, ticks and counts on the
//! preset tasks it recognises, and progress on matching endgame cycles.
//!
//! Readings are monotonic: they tick, raise and start, never un-tick or lower
//! what the player recorded.

use memoria_core::checklist::completion_id;
use memoria_core::energy::reading_taken_at;
use memoria_core::js::{js_round, js_trim};
use memoria_core::periods::{ResetRules, task_period_key};
use memoria_core::tracking::{effective_count_target, effective_task_mode, resource_kind};
use memoria_core::types::{EventType, Game, Resource, ResourceKind, Snapshot, Task, TaskMode};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Map, Value, json};

use crate::actions::record_snapshot;
use crate::js::{self, clamp, has_id, number, truthy};
use crate::marks::{EventProgress, event_progress, event_progress_patch};
use crate::model::{EventRow, parse_rows};

/// One energy bar as the account reports it.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EnergyObservation {
    /// The game's main regenerating bar: matched to the first regen resource.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub primary: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resource_name: Option<String>,
    pub value: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cap: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reserve: Option<f64>,
    /// Seconds until the bar is full, as the game reports it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recovery_seconds: Option<f64>,
}

/// A present field, null or not: tells `timerEndsAt: null` (idle) from an absent one.
fn present<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<Option<f64>>, D::Error> {
    Option::<f64>::deserialize(deserializer).map(Some)
}

/// One preset task as the account reports it.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskObservation {
    pub preset_task_key: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub done: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub count_done: Option<f64>,
    /// None: not read; `Some(None)`: idle; `Some(Some(at))`: running until `at`.
    #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
    pub timer_ends_at: Option<Option<f64>>,
}

/// How far an endgame cycle is, as read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ObservedProgress {
    Partial,
    Done,
}

impl From<ObservedProgress> for EventProgress {
    fn from(progress: ObservedProgress) -> Self {
        match progress {
            ObservedProgress::Partial => EventProgress::Partial,
            ObservedProgress::Done => EventProgress::Done,
        }
    }
}

/// Progress on a timeline endgame cycle, read from the account.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EventObservation {
    /// Cycle event prefix or name to match on the timeline, e.g. `Spiral Abyss`.
    pub event_name: String,
    pub progress: ObservedProgress,
    /// Short human summary, e.g. `Spiral Abyss 36/36★`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

/// `ConnectorObservation`: what one account read returned.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectorObservation {
    pub preset_key: String,
    pub observed_at: f64,
    /// The account service (`hoyolab`, `skport`); stored as the provenance provider.
    pub provider: String,
    #[serde(default)]
    pub energies: Vec<EnergyObservation>,
    #[serde(default)]
    pub tasks: Vec<TaskObservation>,
    /// Endgame cycles with progress; None when the payload carried none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub events: Option<Vec<EventObservation>>,
    #[serde(default)]
    pub summary: Vec<String>,
}

/// `applyConnectorObservation`: writes the reading into the game in place and
/// returns how many records changed (0 leaves the document untouched).
pub fn apply_connector_observation(
    state: &mut Value,
    game_id: &str,
    obs: &ConnectorObservation,
    imported_at: f64,
    batch_id: &str,
    make_id: &mut dyn FnMut() -> String,
) -> usize {
    let live_game = js::rows(state, "games")
        .iter()
        .any(|game| has_id(game, game_id) && !truthy(game.get("deleted")));
    if !live_game {
        return 0;
    }
    let provenance = json!({
        "kind": "account",
        "provider": obs.provider,
        "observedAt": number(obs.observed_at),
        "importedAt": number(imported_at),
        "batchId": batch_id,
    });
    let mut applied = 0;

    for energy in obs.energies.iter().filter(|energy| energy.value.is_finite()) {
        let mut live: Vec<Resource> = parse_rows::<Resource>(state, "resources")
            .into_iter()
            .filter(|res| res.game_id == game_id && !res.deleted)
            .collect();
        live.sort_by(|a, b| a.sort.total_cmp(&b.sort));
        let Some(res) = match_resource(&live, energy) else {
            continue;
        };
        apply_energy(state, res, energy, obs.observed_at, &provenance, imported_at, make_id);
        applied += 1;
    }

    for task_obs in &obs.tasks {
        let task = parse_rows::<Task>(state, "tasks").into_iter().find(|row| {
            row.game_id == game_id && !row.deleted && row.preset_task_key.as_deref() == Some(&task_obs.preset_task_key)
        });
        if let Some(task) = task
            && apply_task(state, &task, task_obs, obs.observed_at, &provenance, imported_at)
        {
            applied += 1;
        }
    }

    for event_obs in obs.events.iter().flatten() {
        let events: Vec<EventRow> = parse_rows(state, "events");
        let Some(event) = match_cycle_event(&events, game_id, event_obs, obs.observed_at) else {
            continue;
        };
        // Monotonic: never un-tick an event or turn done back into partly done.
        let current = event_progress(event.done, event.parts_done);
        if current == EventProgress::Done
            || (current == EventProgress::Partial && event_obs.progress == ObservedProgress::Partial)
        {
            continue;
        }
        let (parts, parts_done, done) = event_progress_patch(event.parts, event.parts_done, event_obs.progress.into());
        update_rows(state, "events", &event.id, |row| {
            match parts {
                Some(parts) => row.insert("parts".into(), number(parts)),
                None => row.shift_remove("parts"),
            };
            row.insert("partsDone".into(), number(parts_done));
            row.insert("done".into(), json!(done));
            row.insert("updatedAt".into(), number(imported_at));
        });
        applied += 1;
    }
    applied
}

/// Applies `patch` to every row of a collection with this id.
fn update_rows(state: &mut Value, collection: &str, id: &str, mut patch: impl FnMut(&mut Map<String, Value>)) {
    for row in js::rows_mut(state, collection)
        .into_iter()
        .flatten()
        .filter(|row| has_id(row, id))
    {
        if let Some(row) = row.as_object_mut() {
            patch(row);
        }
    }
}

fn same_name(a: &str, b: Option<&str>) -> bool {
    b.is_some_and(|b| js_trim(a).to_lowercase() == js_trim(b).to_lowercase())
}

/// `matchResource`: the primary bar is the first regen resource, else match by name.
fn match_resource<'a>(resources: &'a [Resource], energy: &EnergyObservation) -> Option<&'a Resource> {
    let primary = energy
        .primary
        .filter(|primary| *primary)
        .and_then(|_| resources.iter().find(|res| resource_kind(res) == ResourceKind::Regen));
    primary.or_else(|| {
        resources
            .iter()
            .find(|res| same_name(&res.name, energy.resource_name.as_deref()))
    })
}

/// `readingTakenAt`: backdates the reading by the time the point in progress
/// has already ticked, so the projection keeps the game's own regen phase.
fn observed_taken_at(res: &Resource, cap: f64, value: f64, energy: &EnergyObservation, observed_at: f64) -> f64 {
    let Some(recovery) = energy.recovery_seconds else {
        return observed_at;
    };
    if resource_kind(res) != ResourceKind::Regen
        || res.regen_minutes.is_nan()
        || res.regen_minutes <= 0.0
        || value >= cap
    {
        return observed_at;
    }
    let regen_secs = res.regen_minutes * 60.0;
    let total_full_secs = (cap - value) * regen_secs;
    let elapsed = clamp(total_full_secs - recovery, 0.0, regen_secs - 1.0);
    observed_at - js_round(elapsed * 1000.0)
}

fn apply_energy(
    state: &mut Value,
    res: &Resource,
    energy: &EnergyObservation,
    observed_at: f64,
    provenance: &Value,
    imported_at: f64,
    make_id: &mut dyn FnMut() -> String,
) {
    let cap = energy.cap.filter(|cap| *cap > 0.0).map_or(res.cap, js_round);
    let mut current = res.clone();
    if cap != res.cap {
        current.cap = cap;
        update_rows(state, "resources", &res.id, |row| {
            row.insert("cap".into(), number(cap));
            row.insert("updatedAt".into(), number(imported_at));
        });
    }
    let value = clamp(js_round(energy.value), 0.0, cap);
    let target = observed_taken_at(&current, cap, value, energy, observed_at);
    let snapshots: Vec<Snapshot> = parse_rows(state, "snapshots");
    let taken_at = reading_taken_at(&snapshots, &res.id, target, None);
    let reserve = energy
        .reserve
        .filter(|_| current.reserve_cap > 0.0)
        .map(|reserve| clamp(js_round(reserve), 0.0, current.reserve_cap));

    let mut snapshot = Map::new();
    snapshot.insert("id".into(), json!(make_id()));
    snapshot.insert("resourceId".into(), json!(res.id));
    snapshot.insert("value".into(), number(value));
    snapshot.insert("takenAt".into(), number(taken_at));
    if let Some(reserve) = reserve {
        snapshot.insert("reserve".into(), number(reserve));
    }
    snapshot.insert("provenance".into(), provenance.clone());
    snapshot.insert("updatedAt".into(), number(imported_at));
    record_snapshot(state, &res.id, Value::Object(snapshot));
}

/// `writeCompletion`: replaces the first row with the id, or appends.
fn write_completion(state: &mut Value, row: Map<String, Value>) {
    let id = row.get("id").and_then(Value::as_str).unwrap_or_default().to_owned();
    let Some(rows) = js::rows_mut(state, "completions") else {
        return;
    };
    match rows.iter_mut().find(|item| has_id(item, &id)) {
        Some(item) => *item = Value::Object(row),
        None => rows.push(Value::Object(row)),
    }
}

/// `applyTask`: true when the observation changed something.
fn apply_task(
    state: &mut Value,
    task: &Task,
    task_obs: &TaskObservation,
    observed_at: f64,
    provenance: &Value,
    imported_at: f64,
) -> bool {
    let games: Vec<Game> = parse_rows(state, "games");
    let Some(game) = games.iter().find(|game| game.id == task.game_id) else {
        return false;
    };
    let period_key = task_period_key(&ResetRules::from(game), task, observed_at);
    let id = completion_id(&task.id, &period_key);
    let existing = js::rows(state, "completions")
        .iter()
        .find(|row| has_id(row, &id) && !truthy(row.get("deleted")))
        .and_then(Value::as_object)
        .cloned();
    let existing_done = existing.as_ref().is_some_and(|row| truthy(row.get("done")));
    let existing_count = existing
        .as_ref()
        .and_then(|row| row.get("countDone"))
        .filter(|count| !count.is_null())
        .cloned();
    let mark_done = |count: Option<Value>, done: bool| {
        let mut row = Map::new();
        row.insert("id".into(), json!(id));
        row.insert("taskId".into(), json!(task.id));
        row.insert("periodKey".into(), json!(period_key));
        row.insert("done".into(), json!(done));
        if let Some(count) = count {
            row.insert("countDone".into(), count);
        }
        row.insert("provenance".into(), provenance.clone());
        row.insert("updatedAt".into(), number(imported_at));
        row
    };
    let mode = effective_task_mode(task);

    if let (TaskMode::Count, Some(count_done)) = (mode, task_obs.count_done.filter(|n| n.is_finite())) {
        let target = effective_count_target(task);
        let before = existing_count.as_ref().map_or(0.0, |count| js::to_number(Some(count)));
        let count = clamp(js::max(before, js_round(count_done)), 0.0, target);
        let done = count >= target;
        let unchanged = match &existing {
            Some(row) => {
                row.get("countDone").and_then(Value::as_f64) == Some(count) && row.get("done") == Some(&json!(done))
            }
            None => count == 0.0,
        };
        if unchanged {
            return false;
        }
        write_completion(state, mark_done(Some(number(count)), done));
        return true;
    }

    if let (TaskMode::Timer, Some(ends_at)) = (mode, task_obs.timer_ends_at) {
        let mut changed = false;
        if task.timer_ends_at != ends_at {
            update_rows(state, "tasks", &task.id, |row| {
                row.insert("timerEndsAt".into(), ends_at.map_or(Value::Null, number));
                row.insert("updatedAt".into(), number(imported_at));
            });
            changed = true;
        }
        // A finished dispatch only ever ticks the row; it never clears a tick the player made.
        if task_obs.done.unwrap_or(true) && !existing_done {
            write_completion(state, mark_done(existing_count, true));
            changed = true;
        }
        return changed;
    }

    // Check tasks: a reading can tick a row, never un-tick one.
    if task_obs.done != Some(true) || existing_done {
        return false;
    }
    write_completion(state, mark_done(existing_count, true));
    true
}

/// `matchCycleEvent`: the live cycle of this game whose window covers the
/// reading and whose name starts with the observed one.
fn match_cycle_event<'a>(
    events: &'a [EventRow],
    game_id: &str,
    event_obs: &EventObservation,
    at: f64,
) -> Option<&'a EventRow> {
    let prefix = js_trim(&event_obs.event_name).to_lowercase();
    if prefix.is_empty() {
        return None;
    }
    events.iter().find(|event| {
        event.game_id == game_id
            && !event.deleted
            && event.kind == EventType::Cycle
            && event.start <= at
            && event.end > at
            && js_trim(&event.name).to_lowercase().starts_with(&prefix)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::{event, game, resource, row, snapshot, state as make_state, task, utc, with};
    use memoria_core::energy::project_energy;

    fn at() -> f64 {
        utc("2026-11-21T12:00:00")
    }

    fn obs(over: Value) -> ConnectorObservation {
        let base = json!({
            "presetKey": "genshin", "observedAt": at(), "provider": "hoyolab",
            "energies": [], "tasks": [], "summary": [],
        });
        serde_json::from_value(with(base, over)).unwrap()
    }

    fn base() -> Value {
        make_state(json!({
            "games": [game(json!({ "id": "g1", "presetKey": "genshin" }))],
            "resources": [
                resource(json!({ "id": "resin", "name": "Original Resin", "cap": 200, "regenMinutes": 8, "kind": "regen" })),
                resource(json!({ "id": "realm", "name": "Realm Currency", "cap": 2400, "regenMinutes": 2, "kind": "regen", "sort": 2 })),
            ],
            "tasks": [
                task(json!({ "id": "comm", "presetTaskKey": "genshin-commissions", "mode": "check" })),
                task(json!({ "id": "boss", "presetTaskKey": "genshin-weekly-bosses", "cadence": "weekly", "mode": "count", "countTarget": 3 })),
                task(json!({ "id": "exp", "presetTaskKey": "genshin-expeditions", "mode": "timer", "timerEndsAt": null })),
            ],
        }))
    }

    fn apply(state: &mut Value, game_id: &str, obs: &ConnectorObservation, imported_at: f64, batch: &str) -> usize {
        let mut n = 0;
        apply_connector_observation(state, game_id, obs, imported_at, batch, &mut || {
            n += 1;
            format!("id{n}")
        })
    }

    fn completion<'a>(state: &'a Value, task_id: &str) -> &'a Value {
        let task: Task = serde_json::from_value(row(state, "tasks", task_id).clone()).unwrap();
        let game: Game = serde_json::from_value(state["games"][0].clone()).unwrap();
        let id = completion_id(task_id, &task_period_key(&ResetRules::from(&game), &task, at()));
        row(state, "completions", &id)
    }

    fn last_snapshot(state: &Value) -> &Value {
        state["snapshots"].as_array().unwrap().last().unwrap()
    }

    #[test]
    fn does_nothing_for_a_missing_or_deleted_game() {
        let mut state = base();
        assert_eq!(apply(&mut state, "nope", &obs(json!({})), at(), "b1"), 0);
        assert_eq!(state, base());
        let mut deleted = base();
        deleted["games"][0]["deleted"] = json!(true);
        let energy = obs(json!({ "energies": [{ "primary": true, "value": 1 }] }));
        assert_eq!(apply(&mut deleted, "g1", &energy, at(), "b1"), 0);
    }

    #[test]
    fn writes_a_backdated_snapshot_on_the_game_regen_phase() {
        // 120/200 with 38,280 s to full: 80 points × 480 s = 38,400 s, so 120 s into the current point.
        let mut state = base();
        let reading =
            obs(json!({ "energies": [{ "primary": true, "value": 120, "cap": 200, "recoverySeconds": 38_280 }] }));
        assert_eq!(apply(&mut state, "g1", &reading, at() + 5.0, "batch"), 1);
        let snap = last_snapshot(&state);
        assert_eq!(snap["resourceId"], "resin");
        assert_eq!(snap["value"], 120);
        assert_eq!(snap["takenAt"], json!(at() as u64 - 120_000));
        assert_eq!(
            snap["provenance"],
            json!({ "kind": "account", "provider": "hoyolab", "observedAt": at() as u64, "importedAt": at() as u64 + 5, "batchId": "batch" })
        );
        let res: Resource = serde_json::from_value(row(&state, "resources", "resin").clone()).unwrap();
        let snap: Snapshot = serde_json::from_value(snap.clone()).unwrap();
        assert_eq!(
            project_energy(&res, Some(&snap), at(), None).full_at,
            Some(at() + 38_280_000.0)
        );
    }

    #[test]
    fn adopts_a_changed_cap_clamps_and_matches_by_name() {
        let mut state = base();
        let reading = obs(json!({ "energies": [{ "resourceName": "realm currency", "value": 3000, "cap": 2800 }] }));
        apply(&mut state, "g1", &reading, at(), "b");
        let realm = row(&state, "resources", "realm");
        assert_eq!(
            (&realm["cap"], &realm["updatedAt"]),
            (&json!(2800), &json!(at() as u64))
        );
        let snap = last_snapshot(&state);
        assert_eq!(
            (&snap["resourceId"], &snap["value"], &snap["takenAt"]),
            (&json!("realm"), &json!(2800), &json!(at() as u64))
        );
    }

    #[test]
    fn never_lands_on_or_before_a_real_reading() {
        let mut state = base();
        state["snapshots"] = json!([snapshot(
            json!({ "id": "manual", "resourceId": "resin", "value": 50, "takenAt": at() })
        )]);
        let reading =
            obs(json!({ "energies": [{ "primary": true, "value": 120, "cap": 200, "recoverySeconds": 38_280 }] }));
        apply(&mut state, "g1", &reading, at(), "b");
        assert_eq!(last_snapshot(&state)["takenAt"], json!(at() as u64 + 1));
    }

    #[test]
    fn ticks_checks_raises_counts_and_sets_dispatch_timers() {
        let mut state = base();
        let reading = obs(json!({ "tasks": [
            { "presetTaskKey": "genshin-commissions", "done": true },
            { "presetTaskKey": "genshin-weekly-bosses", "countDone": 2 },
            { "presetTaskKey": "genshin-expeditions", "timerEndsAt": at() + 3_600_000.0, "done": true },
            { "presetTaskKey": "genshin-unknown", "done": true },
        ] }));
        assert_eq!(apply(&mut state, "g1", &reading, at(), "b"), 3);
        let comm = completion(&state, "comm");
        assert_eq!(
            (&comm["done"], &comm["provenance"]["kind"]),
            (&json!(true), &json!("account"))
        );
        let boss = completion(&state, "boss");
        assert_eq!((&boss["countDone"], &boss["done"]), (&json!(2), &json!(false)));
        assert_eq!(completion(&state, "exp")["done"], true);
        assert_eq!(
            row(&state, "tasks", "exp")["timerEndsAt"],
            json!(at() as u64 + 3_600_000)
        );
    }

    #[test]
    fn never_unticks_or_lowers_what_the_player_recorded() {
        let mut state = base();
        let game: Game = serde_json::from_value(state["games"][0].clone()).unwrap();
        let rules = ResetRules::from(&game);
        let period = |id: &str| {
            let task: Task = serde_json::from_value(row(&state, "tasks", id).clone()).unwrap();
            task_period_key(&rules, &task, at())
        };
        let (comm, boss) = (period("comm"), period("boss"));
        state["completions"] = json!([
            { "id": completion_id("comm", &comm), "taskId": "comm", "periodKey": comm, "done": true, "updatedAt": 1 },
            { "id": completion_id("boss", &boss), "taskId": "boss", "periodKey": boss, "done": true, "countDone": 3, "updatedAt": 1 },
        ]);
        let before = state.clone();
        let reading = obs(json!({ "tasks": [
            { "presetTaskKey": "genshin-commissions", "done": false },
            { "presetTaskKey": "genshin-weekly-bosses", "countDone": 1 },
        ] }));
        assert_eq!(apply(&mut state, "g1", &reading, at(), "b"), 0);
        assert_eq!(state, before);
    }

    #[test]
    fn does_not_write_an_empty_count_row() {
        let mut state = base();
        let reading = obs(json!({ "tasks": [{ "presetTaskKey": "genshin-weekly-bosses", "countDone": 0 }] }));
        assert_eq!(apply(&mut state, "g1", &reading, at(), "b"), 0);
        assert_eq!(state["completions"], json!([]));
    }

    #[test]
    fn tells_an_idle_timer_from_an_unread_one() {
        let idle: TaskObservation =
            serde_json::from_value(json!({ "presetTaskKey": "x", "timerEndsAt": null })).unwrap();
        assert_eq!(idle.timer_ends_at, Some(None));
        let unread: TaskObservation = serde_json::from_value(json!({ "presetTaskKey": "x" })).unwrap();
        assert_eq!(unread.timer_ends_at, None);
    }

    fn cycles(events: Value) -> Value {
        make_state(json!({ "games": [game(json!({ "id": "g1", "presetKey": "genshin" }))], "events": events }))
    }

    fn abyss(over: Value) -> Value {
        let window = json!({ "start": at() - 86_400_000.0, "end": at() + 86_400_000.0 });
        event(with(
            with(
                json!({ "id": "abyss", "type": "cycle", "name": "Spiral Abyss" }),
                window,
            ),
            over,
        ))
    }

    fn stygian(over: Value) -> Value {
        abyss(with(
            json!({ "id": "sty", "name": "Stygian Onslaught: Savage Tremors", "parts": 3 }),
            over,
        ))
    }

    fn run_cycles(state: &mut Value, events: Value) -> usize {
        let reading = obs(json!({ "events": events }));
        apply_connector_observation(state, "g1", &reading, at() + 1.0, "b", &mut || "id".into())
    }

    #[test]
    fn ticks_a_matching_active_cycle_by_name_or_prefix() {
        let mut state = cycles(json!([abyss(json!({})), stygian(json!({}))]));
        let read = json!([
            { "eventName": "spiral abyss", "progress": "done" },
            { "eventName": "Stygian Onslaught", "progress": "partial" },
        ]);
        assert_eq!(run_cycles(&mut state, read), 2);
        let abyss = row(&state, "events", "abyss");
        assert_eq!(
            (&abyss["done"], &abyss["updatedAt"]),
            (&json!(true), &json!(at() as u64 + 1))
        );
        let sty = row(&state, "events", "sty");
        assert_eq!(
            (&sty["parts"], &sty["partsDone"], &sty["done"]),
            (&json!(3), &json!(1), &json!(false))
        );
    }

    #[test]
    fn upgrades_a_partial_cycle_to_done() {
        let mut state = cycles(json!([abyss(json!({ "partsDone": 1 }))]));
        assert_eq!(
            run_cycles(&mut state, json!([{ "eventName": "Spiral Abyss", "progress": "done" }])),
            1
        );
        assert_eq!(state["events"][0]["done"], true);
    }

    #[test]
    fn never_downgrades_or_repeats_a_cycle() {
        let mut state = cycles(json!([
            abyss(json!({ "done": true, "partsDone": 2 })),
            stygian(json!({ "partsDone": 1 }))
        ]));
        let before = state.clone();
        let read = json!([
            { "eventName": "Spiral Abyss", "progress": "partial" },
            { "eventName": "Stygian Onslaught", "progress": "partial" },
        ]);
        assert_eq!(run_cycles(&mut state, read), 0);
        assert_eq!(state, before);
    }

    #[test]
    fn ignores_ended_future_deleted_non_cycle_and_other_game_events() {
        let mut state = cycles(json!([
            abyss(json!({ "id": "old", "start": at() - 200_000_000.0, "end": at() - 1.0 })),
            abyss(json!({ "id": "next", "start": at() + 1.0, "end": at() + 200_000_000.0 })),
            abyss(json!({ "id": "gone", "deleted": true })),
            abyss(json!({ "id": "banner", "type": "banner" })),
            abyss(json!({ "id": "other", "gameId": "g2" })),
        ]));
        assert_eq!(
            run_cycles(&mut state, json!([{ "eventName": "Spiral Abyss", "progress": "done" }])),
            0
        );
    }

    #[test]
    fn ticks_the_matching_checkin_task() {
        let mut state = make_state(json!({
            "games": [game(json!({ "id": "g1", "presetKey": "genshin" }))],
            "tasks": [task(json!({ "id": "checkin", "presetTaskKey": "genshin-hoyolab", "mode": "check" }))],
        }));
        let reading = obs(json!({ "tasks": [{ "presetTaskKey": "genshin-hoyolab", "done": true }] }));
        assert_eq!(apply(&mut state, "g1", &reading, at(), "b-checkin"), 1);
        assert_eq!(state["completions"][0]["taskId"], "checkin");
        assert_eq!(state["completions"][0]["done"], true);
    }

    fn endfield() -> Value {
        make_state(json!({
            "games": [game(json!({ "id": "g1", "presetKey": "endfield", "tz": "Etc/GMT+5" }))],
            "resources": [resource(json!({ "id": "sanity", "name": "Sanity", "cap": 300, "regenMinutes": 7.2, "kind": "regen" }))],
            "tasks": [task(json!({ "id": "daily", "presetTaskKey": "endfield-daily-activity", "mode": "check" }))],
        }))
    }

    #[test]
    fn writes_a_skport_reading_adopting_the_cap() {
        // 200/360 with 69,020 s to full: 160 points × 432 s = 69,120 s, so 100 s into the current point.
        let mut state = endfield();
        let reading = obs(json!({
            "presetKey": "endfield", "provider": "skport",
            "energies": [{ "primary": true, "value": 200, "cap": 360, "recoverySeconds": 69_020 }],
            "tasks": [{ "presetTaskKey": "endfield-daily-activity", "done": true }],
        }));
        assert_eq!(apply(&mut state, "g1", &reading, at() + 5.0, "batch"), 2);
        assert_eq!(row(&state, "resources", "sanity")["cap"], 360);
        let snap = last_snapshot(&state);
        assert_eq!(
            (&snap["value"], &snap["takenAt"]),
            (&json!(200), &json!(at() as u64 - 100_000))
        );
        assert_eq!(snap["provenance"]["provider"], "skport");
        let res: Resource = serde_json::from_value(row(&state, "resources", "sanity").clone()).unwrap();
        let snap: Snapshot = serde_json::from_value(snap.clone()).unwrap();
        assert_eq!(
            project_energy(&res, Some(&snap), at(), None).full_at,
            Some(at() + 69_020_000.0)
        );
        let done = completion(&state, "daily");
        assert_eq!(
            (&done["done"], &done["provenance"]["provider"]),
            (&json!(true), &json!("skport"))
        );
    }

    #[test]
    fn leaves_an_open_daily_alone() {
        let mut state = endfield();
        let reading = obs(json!({ "presetKey": "endfield", "provider": "skport" }));
        assert_eq!(apply(&mut state, "g1", &reading, at(), "b2"), 0);
        assert_eq!(state, endfield());
    }
}
