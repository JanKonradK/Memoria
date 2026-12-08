//! The shared action registry and `applyAction` (`actions.ts`).
//!
//! Every act more than one surface can trigger (the app, the tray, a widget,
//! the palette, a replay of the phone's queue) is one function of the state.
//! Actions say what the result is, never "toggle", so applying one twice, or
//! on two devices, ends in the same state. Handlers only set `updatedAt`; the
//! store stamps the HLC afterwards, as for every other write.

use std::collections::HashSet;

use memoria_core::checklist::completion_id;
use memoria_core::energy::{EnergyWrite, latest_snapshots, reading_taken_at, set_energy, spend_energy};
use memoria_core::hlc::{Hlc, HlcError, UNKNOWN_DEVICE, tick_hlc};
use memoria_core::js::utf16_len;
use memoria_core::periods::ResetRules;
use memoria_core::types::{Game, Resource, Snapshot};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::js::{self, Row, has_id, number, truthy};
use crate::marks::{
    ParsedNodeRef, achievement_code, achievement_code_state, achievement_ledger_id, mark_target, parse_node_ref,
    quest_mark_id,
};
use crate::model::{QuestState, parse_rows};

/// Where an action came from, for sync hints, streak filtering and OCR trust.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Via {
    Ui,
    Action,
    Widget,
    Ocr,
    Connector,
    Import,
    Bulk,
    Infer,
}

/// `VIAS`.
pub const VIAS: [Via; 8] = [
    Via::Ui,
    Via::Action,
    Via::Widget,
    Via::Ocr,
    Via::Connector,
    Via::Import,
    Via::Bulk,
    Via::Infer,
];

/// What an action runs with.
pub struct ActionContext<'a> {
    pub via: Via,
    pub now: f64,
    /// When the source observed it (a screenshot's time); defaults to `now`.
    pub observed_at: Option<f64>,
    /// A short adapter name for imports and connectors, never a secret.
    pub provider: Option<String>,
    /// This device, for the clock of achievement entries.
    pub device: Option<String>,
    /// Id for rows the action creates (snapshots).
    pub make_id: &'a mut dyn FnMut() -> String,
}

impl<'a> ActionContext<'a> {
    pub fn new(via: Via, now: f64, make_id: &'a mut dyn FnMut() -> String) -> Self {
        ActionContext {
            via,
            now,
            observed_at: None,
            provider: None,
            device: None,
            make_id,
        }
    }
}

/// One mark of a `track.markMany`; `state` None clears it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MarkChange {
    #[serde(rename = "ref")]
    pub node_ref: String,
    pub state: Option<QuestState>,
}

/// `AppAction`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind")]
pub enum AppAction {
    #[serde(rename = "track.mark", rename_all = "camelCase")]
    TrackMark {
        game_id: String,
        #[serde(rename = "ref")]
        node_ref: String,
        state: Option<QuestState>,
    },
    #[serde(rename = "track.markMany", rename_all = "camelCase")]
    TrackMarkMany { game_id: String, marks: Vec<MarkChange> },
    #[serde(rename = "energy.set", rename_all = "camelCase")]
    EnergySet {
        resource_id: String,
        value: f64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reserve: Option<f64>,
    },
    /// `op_id` is one id per press, so a replayed spend is not spent twice.
    #[serde(rename = "energy.spend", rename_all = "camelCase")]
    EnergySpend {
        resource_id: String,
        amount: f64,
        op_id: String,
    },
    #[serde(rename = "daily.complete", rename_all = "camelCase")]
    DailyComplete {
        task_id: String,
        period_key: String,
        done: bool,
    },
    #[serde(rename = "code.redeem", rename_all = "camelCase")]
    CodeRedeem {
        game_id: String,
        code_id: String,
        redeemed: bool,
    },
}

/// Marks one action may carry.
pub const MAX_MARKS_PER_ACTION: usize = 5000;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ActionError {
    #[error("invalid action: {0}")]
    Invalid(String),
    #[error(transparent)]
    Clock(#[from] HlcError),
}

fn check(ok: bool, field: &str) -> Result<(), ActionError> {
    if ok {
        Ok(())
    } else {
        Err(ActionError::Invalid(field.to_owned()))
    }
}

fn in_len(value: &str, max: usize) -> bool {
    (1..=max).contains(&utf16_len(value))
}

impl AppAction {
    pub fn kind(&self) -> &'static str {
        match self {
            AppAction::TrackMark { .. } => "track.mark",
            AppAction::TrackMarkMany { .. } => "track.markMany",
            AppAction::EnergySet { .. } => "energy.set",
            AppAction::EnergySpend { .. } => "energy.spend",
            AppAction::DailyComplete { .. } => "daily.complete",
            AppAction::CodeRedeem { .. } => "code.redeem",
        }
    }

    /// `AppActionSchema.parse`: an action arriving from another runtime.
    pub fn from_value(raw: &Value) -> Result<AppAction, ActionError> {
        let action = AppAction::deserialize(raw).map_err(|error| ActionError::Invalid(error.to_string()))?;
        // `state` is nullable but required.
        let has_state = |row: &Value| row.get("state").is_some();
        match &action {
            AppAction::TrackMark { .. } => check(has_state(raw), "state")?,
            AppAction::TrackMarkMany { .. } => {
                let marks = raw
                    .get("marks")
                    .and_then(Value::as_array)
                    .map_or(&[][..], Vec::as_slice);
                check(marks.iter().all(has_state), "marks.state")?;
            }
            _ => {}
        }
        action.validate()?;
        Ok(action)
    }

    /// The schema's bounds on ids, refs, counts and numbers.
    pub fn validate(&self) -> Result<(), ActionError> {
        let entity = |id: &str, field: &str| check(in_len(id, 160), field);
        match self {
            AppAction::TrackMark { game_id, node_ref, .. } => {
                entity(game_id, "gameId")?;
                check(in_len(node_ref, 400), "ref")
            }
            AppAction::TrackMarkMany { game_id, marks } => {
                entity(game_id, "gameId")?;
                check(marks.len() <= MAX_MARKS_PER_ACTION, "marks")?;
                check(marks.iter().all(|mark| in_len(&mark.node_ref, 400)), "marks.ref")
            }
            AppAction::EnergySet {
                resource_id,
                value,
                reserve,
            } => {
                entity(resource_id, "resourceId")?;
                check(value.is_finite(), "value")?;
                check(reserve.is_none_or(f64::is_finite), "reserve")
            }
            AppAction::EnergySpend {
                resource_id,
                amount,
                op_id,
            } => {
                entity(resource_id, "resourceId")?;
                check(amount.is_finite() && *amount > 0.0, "amount")?;
                check(in_len(op_id, 80), "opId")
            }
            AppAction::DailyComplete {
                task_id, period_key, ..
            } => {
                entity(task_id, "taskId")?;
                check(in_len(period_key, 80), "periodKey")
            }
            AppAction::CodeRedeem { game_id, code_id, .. } => {
                entity(game_id, "gameId")?;
                entity(code_id, "codeId")
            }
        }
    }
}

/// Where an action can be triggered from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ActionSurface {
    App,
    Palette,
    Tray,
    Widget,
    Quickcard,
    Toast,
}

/// `bulk` asks before applying past the confirm threshold; `low` never asks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ActionRisk {
    Low,
    Bulk,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ActionSpec {
    pub kind: &'static str,
    pub label: &'static str,
    /// Words the command palette also matches.
    pub aliases: &'static [&'static str],
    pub surfaces: &'static [ActionSurface],
    pub risk: ActionRisk,
}

use ActionSurface::{App, Palette, Quickcard, Toast, Tray, Widget};

/// `ACTION_SPECS`.
pub const ACTION_SPECS: [ActionSpec; 6] = [
    ActionSpec {
        kind: "track.mark",
        label: "Mark",
        aliases: &["done", "tick", "check", "skip", "partial"],
        surfaces: &[App, Palette, Toast],
        risk: ActionRisk::Low,
    },
    ActionSpec {
        kind: "track.markMany",
        label: "Mark several",
        aliases: &["bulk", "catch up", "mark all"],
        surfaces: &[App, Palette, Toast],
        risk: ActionRisk::Bulk,
    },
    ActionSpec {
        kind: "energy.set",
        label: "Set energy",
        aliases: &["resin", "trailblaze power", "battery", "waveplates", "stamina"],
        surfaces: &[App, Palette, Quickcard],
        risk: ActionRisk::Low,
    },
    ActionSpec {
        kind: "energy.spend",
        label: "Spend energy",
        aliases: &["use", "domain", "run"],
        surfaces: &[App, Palette, Tray, Widget, Quickcard],
        risk: ActionRisk::Low,
    },
    ActionSpec {
        kind: "daily.complete",
        label: "Complete daily",
        aliases: &["daily", "commission", "tick"],
        surfaces: &[App, Palette, Tray, Widget, Quickcard],
        risk: ActionRisk::Low,
    },
    ActionSpec {
        kind: "code.redeem",
        label: "Mark code redeemed",
        aliases: &["code", "redeem", "gift"],
        surfaces: &[App, Palette, Toast],
        risk: ActionRisk::Low,
    },
];

/// The spec of an action kind.
pub fn action_spec(kind: &str) -> Option<&'static ActionSpec> {
    ACTION_SPECS.iter().find(|spec| spec.kind == kind)
}

/// Marks past this many ask first (the tree's fan-out rule: `N − 1 > 50`).
pub const BULK_CONFIRM_THRESHOLD: usize = 50;

/// What an applied action changed.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ActionOutcome {
    /// Collections whose array changed; empty when the action was a no-op.
    pub changed_collections: Vec<&'static str>,
    /// The action that puts back what this one changed. None on a no-op.
    pub undo_action: Option<AppAction>,
}

impl ActionOutcome {
    fn changed(collection: &'static str, undo: AppAction) -> ActionOutcome {
        ActionOutcome {
            changed_collections: vec![collection],
            undo_action: Some(undo),
        }
    }
}

/// `applyAction`: applies one action to a stored document in place. The same
/// document, action and context give the same result; a no-op leaves the
/// document untouched.
pub fn apply_action(
    state: &mut Value,
    action: &AppAction,
    ctx: &mut ActionContext,
) -> Result<ActionOutcome, ActionError> {
    Ok(match action {
        AppAction::TrackMark {
            game_id,
            node_ref,
            state: next,
        } => {
            let one = [MarkChange {
                node_ref: node_ref.clone(),
                state: *next,
            }];
            apply_marks(state, game_id, &one, ctx)?
        }
        AppAction::TrackMarkMany { game_id, marks } => apply_marks(state, game_id, marks, ctx)?,
        AppAction::EnergySet {
            resource_id,
            value,
            reserve,
        } => write_energy(state, resource_id, ctx, |res, snap, game, ctx| {
            let observed = (provenance_kind(ctx.via) != "manual").then(|| ctx.observed_at.unwrap_or(ctx.now));
            set_energy(res, snap, game, ctx.now, *value, *reserve, observed)
        }),
        AppAction::EnergySpend {
            resource_id,
            amount,
            op_id,
        } => {
            let snapshot_id = format!("op:{op_id}");
            // Already applied (a replay of the same press): nothing to spend again.
            if js::rows(state, "snapshots").iter().any(|row| has_id(row, &snapshot_id)) {
                return Ok(ActionOutcome::default());
            }
            let mut id = Some(snapshot_id);
            let mut make_id = || id.take().unwrap_or_default();
            let mut spend_ctx = ActionContext {
                via: ctx.via,
                now: ctx.now,
                observed_at: ctx.observed_at,
                provider: ctx.provider.clone(),
                device: ctx.device.clone(),
                make_id: &mut make_id,
            };
            write_energy(state, resource_id, &mut spend_ctx, |res, snap, game, ctx| {
                spend_energy(res, snap, game, ctx.now, *amount)
            })
        }
        AppAction::DailyComplete {
            task_id,
            period_key,
            done,
        } => complete_daily(state, task_id, period_key, *done, ctx),
        AppAction::CodeRedeem {
            game_id,
            code_id,
            redeemed,
        } => redeem_code(state, game_id, code_id, *redeemed, ctx.now),
    })
}

/// `observation(ctx).kind`.
fn provenance_kind(via: Via) -> &'static str {
    match via {
        Via::Ocr => "screenshot",
        Via::Connector => "account",
        _ => "manual",
    }
}

/// `observation(ctx)`: where a reading came from.
fn observation(ctx: &ActionContext) -> Value {
    let mut provenance = Map::new();
    provenance.insert("kind".into(), json!(provenance_kind(ctx.via)));
    if let Some(provider) = ctx.provider.as_deref().filter(|provider| !provider.is_empty()) {
        provenance.insert("provider".into(), json!(provider));
    }
    let observed_at = js::min(ctx.now, ctx.observed_at.unwrap_or(ctx.now));
    provenance.insert("observedAt".into(), number(observed_at));
    provenance.insert("importedAt".into(), number(ctx.now));
    Value::Object(provenance)
}

// ── track.mark / track.markMany ────────────────────────────────────────────

/// A mark row's key in `byId`: its id, or (for a malformed row) its raw id value.
fn mark_key(row: &Value) -> String {
    match row.get("id") {
        Some(Value::String(id)) => id.clone(),
        other => format!("\0{}", other.map_or_else(|| "undefined".to_owned(), Value::to_string)),
    }
}

fn apply_marks(
    state: &mut Value,
    game_id: &str,
    marks: &[MarkChange],
    ctx: &ActionContext,
) -> Result<ActionOutcome, ActionError> {
    let mut by_id: Map<String, Value> = Map::new();
    for row in js::rows(state, "questMarks") {
        by_id.insert(mark_key(row), row.clone());
    }
    let ledger_id = achievement_ledger_id(game_id);
    let existing_ledger = js::rows(state, "achievementLedgers")
        .iter()
        .find(|ledger| has_id(ledger, &ledger_id))
        .and_then(Value::as_object);
    let ledger_deleted = existing_ledger.is_some_and(|ledger| truthy(ledger.get("deleted")));
    let mut entries: Option<Row> = None;
    let mut undo: Vec<MarkChange> = Vec::new();
    let mut touched: HashSet<String> = HashSet::new();

    for change in marks {
        let next = change.state;
        if let Some(ParsedNodeRef::Achievement { id }) = parse_node_ref(&change.node_ref) {
            let current = entries.get_or_insert_with(|| {
                existing_ledger
                    .and_then(|ledger| ledger.get("e"))
                    .and_then(Value::as_object)
                    .cloned()
                    .unwrap_or_default()
            });
            let entry = current.get(&id);
            let live = entry
                .filter(|_| !ledger_deleted)
                .and_then(|entry| entry.get(0))
                .and_then(Value::as_f64)
                .and_then(achievement_code_state);
            if live == next {
                continue;
            }
            if touched.insert(format!("ach|{id}")) {
                undo.push(MarkChange {
                    node_ref: change.node_ref.clone(),
                    state: live,
                });
            }
            let observed: Vec<Hlc> = entry.and_then(Hlc::from_entry).into_iter().collect();
            let clock = tick_hlc(ctx.device.as_deref().unwrap_or(UNKNOWN_DEVICE), ctx.now, &observed)?;
            current.insert(
                id,
                json!([achievement_code(next), clock.wall, clock.counter, clock.device]),
            );
            continue;
        }
        let Some(target) = mark_target(&change.node_ref) else {
            continue;
        };
        let id = quest_mark_id(game_id, &target.quest_id, target.part_id.as_deref());
        let existing = by_id.get(&id);
        let live = existing
            .filter(|row| !truthy(row.get("deleted")))
            .and_then(|row| row.get("state"))
            .and_then(QuestState::from_value);
        if live == next {
            continue;
        }
        // The first write to a row in this action is the one undo restores.
        if touched.insert(id.clone()) {
            undo.push(MarkChange {
                node_ref: change.node_ref.clone(),
                state: live,
            });
        }
        let row = match (next, existing) {
            (None, Some(existing)) => {
                let mut row = existing.as_object().cloned().unwrap_or_default();
                row.insert("deleted".into(), json!(true));
                row.insert("updatedAt".into(), number(ctx.now));
                Value::Object(row)
            }
            (state, _) => {
                let mut row = Map::new();
                row.insert("id".into(), json!(id));
                row.insert("gameId".into(), json!(game_id));
                row.insert("questId".into(), json!(target.quest_id));
                if let Some(part) = &target.part_id {
                    row.insert("partId".into(), json!(part));
                }
                row.insert("state".into(), json!(state.map(QuestState::as_str)));
                row.insert("updatedAt".into(), number(ctx.now));
                Value::Object(row)
            }
        };
        by_id.insert(id, row);
    }
    if touched.is_empty() {
        return Ok(ActionOutcome::default());
    }
    let ledger = entries.map(|entries| {
        let mut ledger = existing_ledger.cloned().unwrap_or_default();
        ledger.insert("id".into(), json!(ledger_id));
        ledger.insert("gameId".into(), json!(game_id));
        ledger.insert("e".into(), Value::Object(entries));
        ledger.insert("updatedAt".into(), number(ctx.now));
        // Marking again revives a deleted ledger, as a mark revives a cleared row.
        ledger.shift_remove("deleted");
        Value::Object(ledger)
    });
    let had_ledger = existing_ledger.is_some();
    let mut changed_collections = Vec::new();
    if touched.iter().any(|key| !key.starts_with("ach|")) {
        if let Some(rows) = js::rows_mut(state, "questMarks") {
            *rows = by_id.into_iter().map(|(_, row)| row).collect();
        }
        changed_collections.push("questMarks");
    }
    if let Some(ledger) = ledger
        && let Some(rows) = js::rows_mut(state, "achievementLedgers")
    {
        if had_ledger {
            for row in rows.iter_mut().filter(|row| has_id(row, &ledger_id)) {
                *row = ledger.clone();
            }
        } else {
            rows.push(ledger);
        }
        changed_collections.push("achievementLedgers");
    }
    let undo_action = match <[MarkChange; 1]>::try_from(undo) {
        Ok([only]) => AppAction::TrackMark {
            game_id: game_id.to_owned(),
            node_ref: only.node_ref,
            state: only.state,
        },
        Err(marks) => AppAction::TrackMarkMany {
            game_id: game_id.to_owned(),
            marks,
        },
    };
    Ok(ActionOutcome {
        changed_collections,
        undo_action: Some(undo_action),
    })
}

// ── energy.set / energy.spend ─────────────────────────────────────────────

/// Readings kept per resource; matches the store and connector imports.
pub const SNAPSHOTS_KEPT: usize = 200;

/// `currentEnergy` + `recordSnapshot`: computes the new reading with `write`
/// and stores it, keeping the newest readings of the bar.
fn write_energy(
    state: &mut Value,
    resource_id: &str,
    ctx: &mut ActionContext,
    write: impl FnOnce(&Resource, Option<&Snapshot>, Option<&ResetRules>, &ActionContext) -> EnergyWrite,
) -> ActionOutcome {
    let resources: Vec<Resource> = parse_rows(state, "resources");
    let Some(res) = resources.iter().find(|res| res.id == resource_id && !res.deleted) else {
        return ActionOutcome::default();
    };
    let games: Vec<Game> = parse_rows(state, "games");
    let rules = games.iter().find(|game| game.id == res.game_id).map(ResetRules::from);
    let snapshots: Vec<Snapshot> = parse_rows(state, "snapshots");
    let snap = latest_snapshots(&snapshots).get(resource_id).copied();
    let reading = write(res, snap, rules.as_ref(), ctx);
    let taken_at = reading_taken_at(&snapshots, &res.id, ctx.now, reading.taken_at);

    let mut snapshot = Map::new();
    snapshot.insert("id".into(), json!((ctx.make_id)()));
    snapshot.insert("resourceId".into(), json!(res.id));
    snapshot.insert("value".into(), number(reading.value));
    if let Some(reserve) = reading.reserve {
        snapshot.insert("reserve".into(), number(reserve));
    }
    snapshot.insert("provenance".into(), observation(ctx));
    snapshot.insert("updatedAt".into(), number(ctx.now));
    snapshot.insert("takenAt".into(), number(taken_at));
    record_snapshot(state, &res.id, Value::Object(snapshot));

    ActionOutcome::changed(
        "snapshots",
        AppAction::EnergySet {
            resource_id: res.id.clone(),
            value: reading.undo_value,
            reserve: reading.undo_reserve,
        },
    )
}

/// `recordSnapshot`: appends a reading, keeping the bar's newest `SNAPSHOTS_KEPT - 1` others.
pub(crate) fn record_snapshot(state: &mut Value, resource_id: &str, snapshot: Value) {
    let Some(rows) = js::rows_mut(state, "snapshots") else {
        return;
    };
    let is_mine = |row: &Value| row.get("resourceId").and_then(Value::as_str) == Some(resource_id);
    let mut mine: Vec<&Value> = rows.iter().filter(|row| is_mine(row)).collect();
    let taken_at = |row: &Value| row.get("takenAt").and_then(Value::as_f64).unwrap_or(f64::NAN);
    // `b.takenAt - a.takenAt`, a stable sort.
    mine.sort_by(|a, b| {
        (taken_at(b) - taken_at(a))
            .partial_cmp(&0.0)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let keep: HashSet<String> = mine
        .iter()
        .take(SNAPSHOTS_KEPT - 1)
        .filter_map(|row| row.get("id").and_then(Value::as_str).map(str::to_owned))
        .collect();
    rows.retain(|row| {
        !is_mine(row)
            || row
                .get("id")
                .and_then(Value::as_str)
                .is_some_and(|id| keep.contains(id))
    });
    rows.push(snapshot);
}

// ── daily.complete / code.redeem ──────────────────────────────────────────

fn complete_daily(
    state: &mut Value,
    task_id: &str,
    period_key: &str,
    done: bool,
    ctx: &ActionContext,
) -> ActionOutcome {
    let live_task = js::rows(state, "tasks")
        .iter()
        .any(|task| has_id(task, task_id) && !truthy(task.get("deleted")));
    if !live_task {
        return ActionOutcome::default();
    }
    let id = completion_id(task_id, period_key);
    let existing = js::rows(state, "completions").iter().find(|row| has_id(row, &id));
    let was_done = existing.is_some_and(|row| !truthy(row.get("deleted")) && truthy(row.get("done")));
    if was_done == done {
        return ActionOutcome::default();
    }
    let mut row = Map::new();
    // Count progress stays; a cleared row comes back to life.
    if let Some(count) = existing
        .and_then(|row| row.get("countDone"))
        .filter(|count| !count.is_null())
    {
        row.insert("countDone".into(), count.clone());
    }
    row.insert("id".into(), json!(id));
    row.insert("taskId".into(), json!(task_id));
    row.insert("periodKey".into(), json!(period_key));
    row.insert("done".into(), json!(done));
    row.insert("updatedAt".into(), number(ctx.now));
    row.insert("provenance".into(), observation(ctx));
    let row = Value::Object(row);
    let existed = existing.is_some();
    if let Some(rows) = js::rows_mut(state, "completions") {
        if existed {
            for item in rows.iter_mut().filter(|item| has_id(item, &id)) {
                *item = row.clone();
            }
        } else {
            rows.push(row);
        }
    }
    ActionOutcome::changed(
        "completions",
        AppAction::DailyComplete {
            task_id: task_id.to_owned(),
            period_key: period_key.to_owned(),
            done: was_done,
        },
    )
}

fn redeem_code(state: &mut Value, game_id: &str, code_id: &str, redeemed: bool, now: f64) -> ActionOutcome {
    let game = js::rows(state, "games")
        .iter()
        .find(|game| has_id(game, game_id) && !truthy(game.get("deleted")));
    let codes = game.and_then(|game| game.get("codes")).and_then(Value::as_array);
    let Some(code) = codes.and_then(|codes| codes.iter().find(|code| has_id(code, code_id))) else {
        return ActionOutcome::default();
    };
    if truthy(code.get("redeemed")) == redeemed {
        return ActionOutcome::default();
    }
    let codes: Vec<Value> = codes
        .into_iter()
        .flatten()
        .map(|item| {
            let mut item = item.clone();
            if has_id(&item, code_id)
                && let Some(row) = item.as_object_mut()
            {
                row.insert("redeemed".into(), json!(redeemed));
            }
            item
        })
        .collect();
    for game in js::rows_mut(state, "games")
        .into_iter()
        .flatten()
        .filter(|game| has_id(game, game_id))
    {
        if let Some(row) = game.as_object_mut() {
            row.insert("codes".into(), Value::Array(codes.clone()));
            row.insert("updatedAt".into(), number(now));
        }
    }
    ActionOutcome::changed(
        "games",
        AppAction::CodeRedeem {
            game_id: game_id.to_owned(),
            code_id: code_id.to_owned(),
            redeemed: !redeemed,
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::{event, game, resource, snapshot, state as make_state, task};
    use crate::marks::{EventProgress, event_ref, event_status};
    use crate::model::TreeState;

    struct Run {
        ids: usize,
    }

    impl Run {
        fn new() -> Run {
            Run { ids: 0 }
        }

        fn apply(&mut self, state: &mut Value, action: &AppAction, via: Via, now: f64) -> ActionOutcome {
            self.apply_with(state, action, via, now, None, Some("phone"))
        }

        fn apply_with(
            &mut self,
            state: &mut Value,
            action: &AppAction,
            via: Via,
            now: f64,
            observed_at: Option<f64>,
            device: Option<&str>,
        ) -> ActionOutcome {
            let ids = &mut self.ids;
            let mut make_id = || {
                *ids += 1;
                format!("id{ids}")
            };
            let mut ctx = ActionContext::new(via, now, &mut make_id);
            ctx.observed_at = observed_at;
            ctx.device = device.map(str::to_owned);
            apply_action(state, action, &mut ctx).unwrap()
        }

        /// Applies the action, then its undo.
        fn round_trip(&mut self, state: &Value, action: &AppAction) -> (Value, ActionOutcome, Value) {
            let mut done = state.clone();
            let outcome = self.apply(&mut done, action, Via::Ui, 1_000_000.0);
            let mut undone = done.clone();
            let undo = outcome.undo_action.clone().expect("an undo");
            self.apply(&mut undone, &undo, Via::Ui, 2_000_000.0);
            (done, outcome, undone)
        }
    }

    fn action(raw: Value) -> AppAction {
        AppAction::from_value(&raw).unwrap()
    }

    fn mark(over: Value) -> Value {
        crate::fixtures::with(
            json!({ "id": "g1|q", "gameId": "g1", "questId": "q", "state": "done", "updatedAt": 10 }),
            over,
        )
    }

    #[test]
    fn writes_an_absolute_mark_and_is_idempotent() {
        let mut run = Run::new();
        let act = action(json!({ "kind": "track.mark", "gameId": "g1", "ref": "archon-ch7-act5|1", "state": "done" }));
        let mut state = make_state(json!({}));
        let once = run.apply(&mut state, &act, Via::Ui, 1_000_000.0);
        assert_eq!(once.changed_collections, ["questMarks"]);
        assert_eq!(
            state["questMarks"],
            json!([{
                "id": "g1|archon-ch7-act5|1", "gameId": "g1", "questId": "archon-ch7-act5", "partId": "1",
                "state": "done", "updatedAt": 1_000_000,
            }])
        );
        let before = state.clone();
        let twice = run.apply(&mut state, &act, Via::Ui, 5.0);
        assert_eq!(state, before);
        assert_eq!(twice, ActionOutcome::default());
    }

    #[test]
    fn clears_to_a_tombstone_and_undo_restores() {
        let mut run = Run::new();
        let start = make_state(json!({ "questMarks": [mark(json!({ "state": "partial" }))] }));
        let clear = action(json!({ "kind": "track.mark", "gameId": "g1", "ref": "q", "state": null }));
        let (done, outcome, undone) = run.round_trip(&start, &clear);
        assert_eq!(
            (&done["questMarks"][0]["deleted"], &done["questMarks"][0]["state"]),
            (&json!(true), &json!("partial"))
        );
        assert_eq!(
            outcome.undo_action,
            Some(action(
                json!({ "kind": "track.mark", "gameId": "g1", "ref": "q", "state": "partial" })
            ))
        );
        assert_eq!(undone["questMarks"][0]["state"], "partial");
        assert!(undone["questMarks"][0].get("deleted").is_none());
    }

    #[test]
    fn clearing_a_tombstone_again_is_a_no_op() {
        let mut run = Run::new();
        let mut state = make_state(json!({ "questMarks": [mark(json!({ "deleted": true }))] }));
        let before = state.clone();
        let clear = action(json!({ "kind": "track.mark", "gameId": "g1", "ref": "q", "state": null }));
        run.apply(&mut state, &clear, Via::Ui, 1.0);
        assert_eq!(state, before);
    }

    #[test]
    fn applies_many_marks_skipping_refs_it_cannot_store() {
        let mut run = Run::new();
        let mut state = make_state(json!({ "questMarks": [mark(json!({ "id": "g1|a", "questId": "a" }))] }));
        let many = action(json!({ "kind": "track.markMany", "gameId": "g1", "marks": [
            { "ref": "a", "state": "done" },
            { "ref": "b", "state": "skipped" },
            { "ref": "u:1", "state": "done" },
            { "ref": "ev:genshin:1", "state": "partial" },
        ] }));
        let outcome = run.apply(&mut state, &many, Via::Ui, 1_000_000.0);
        let rows: Vec<_> = state["questMarks"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| (row["id"].as_str().unwrap(), row["state"].as_str().unwrap()))
            .collect();
        assert_eq!(
            rows,
            [("g1|a", "done"), ("g1|b", "skipped"), ("g1|ev:genshin:1", "partial")]
        );
        let undo = outcome.undo_action.unwrap();
        assert_eq!(
            undo,
            action(json!({ "kind": "track.markMany", "gameId": "g1", "marks": [
                { "ref": "b", "state": null }, { "ref": "ev:genshin:1", "state": null },
            ] }))
        );
        run.apply(&mut state, &undo, Via::Ui, 1_000_001.0);
        let live: Vec<_> = state["questMarks"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|row| !truthy(row.get("deleted")))
            .map(|row| row["id"].as_str().unwrap())
            .collect();
        assert_eq!(live, ["g1|a"]);
    }

    #[test]
    fn undoes_to_the_state_before_a_ref_written_twice() {
        let mut run = Run::new();
        let mut state = make_state(json!({}));
        let many = action(json!({ "kind": "track.markMany", "gameId": "g1", "marks": [
            { "ref": "q", "state": "partial" }, { "ref": "q", "state": "done" },
        ] }));
        let outcome = run.apply(&mut state, &many, Via::Ui, 1.0);
        assert_eq!(state["questMarks"][0]["state"], "done");
        assert_eq!(
            outcome.undo_action,
            Some(action(
                json!({ "kind": "track.mark", "gameId": "g1", "ref": "q", "state": null })
            ))
        );
    }

    #[test]
    fn writes_the_achievement_ledger_with_an_exact_undo() {
        let mut run = Run::new();
        let mut state = make_state(json!({}));
        let tick = action(json!({ "kind": "track.mark", "gameId": "g1", "ref": "ach:81001", "state": "done" }));
        let done = run.apply(&mut state, &tick, Via::Ui, 1_000_000.0);
        assert_eq!(done.changed_collections, ["achievementLedgers"]);
        assert_eq!(state["questMarks"], json!([]));
        assert_eq!(
            state["achievementLedgers"],
            json!([{ "id": "ach:g1", "gameId": "g1", "e": { "81001": [1, 1_000_000, 0, "phone"] }, "updatedAt": 1_000_000 }])
        );
        let undo = done.undo_action.unwrap();
        assert_eq!(
            undo,
            action(json!({ "kind": "track.mark", "gameId": "g1", "ref": "ach:81001", "state": null }))
        );
        let mut again = state.clone();
        assert!(
            run.apply(&mut again, &tick, Via::Ui, 1_000_000.0)
                .changed_collections
                .is_empty()
        );
        let undone = run.apply(&mut state, &undo, Via::Ui, 2_000_000.0);
        assert_eq!(
            state["achievementLedgers"][0]["e"]["81001"],
            json!([0, 2_000_000, 0, "phone"])
        );
        assert_eq!(undone.undo_action, Some(tick));
    }

    #[test]
    fn mixes_quest_and_achievement_marks() {
        let mut run = Run::new();
        let mut state = make_state(json!({ "achievementLedgers": [{
            "id": "ach:g1", "gameId": "g1", "e": { "a": [2, 5, 0, "pc"] }, "updatedAt": 5,
            "hlc": { "wall": 5, "counter": 0, "device": "pc" }, "deviceId": "pc",
        }] }));
        let many = action(json!({ "kind": "track.markMany", "gameId": "g1", "marks": [
            { "ref": "archon-ch7-act5", "state": "done" },
            { "ref": "ach:a", "state": "done" },
            { "ref": "ach:b", "state": "partial" },
        ] }));
        let outcome = run.apply(&mut state, &many, Via::Ui, 3.0);
        assert_eq!(outcome.changed_collections, ["questMarks", "achievementLedgers"]);
        // A clock behind the entry's still writes a newer entry.
        assert_eq!(
            state["achievementLedgers"][0]["e"],
            json!({ "a": [1, 5, 1, "phone"], "b": [3, 3, 0, "phone"] })
        );
        assert_eq!(
            outcome.undo_action,
            Some(action(json!({ "kind": "track.markMany", "gameId": "g1", "marks": [
                { "ref": "archon-ch7-act5", "state": null },
                { "ref": "ach:a", "state": "skipped" },
                { "ref": "ach:b", "state": null },
            ] })))
        );
    }

    fn energy_state(snapshots: Value) -> Value {
        make_state(json!({
            "games": [game(json!({}))],
            "resources": [resource(json!({ "cap": 200, "regenMinutes": 8 }))],
            "snapshots": snapshots,
        }))
    }

    #[test]
    fn sets_a_clamped_value_and_undoes_to_the_projected_one() {
        let mut run = Run::new();
        let start = energy_state(json!([snapshot(json!({ "value": 50, "takenAt": 1_000_000 }))]));
        let set = action(json!({ "kind": "energy.set", "resourceId": "r1", "value": 999 }));
        let (done, outcome, undone) = run.round_trip(&start, &set);
        assert_eq!(outcome.changed_collections, ["snapshots"]);
        let last = done["snapshots"].as_array().unwrap().last().unwrap();
        assert_eq!(
            (&last["value"], &last["provenance"]["kind"]),
            (&json!(200), &json!("manual"))
        );
        assert_eq!(undone["snapshots"].as_array().unwrap().last().unwrap()["value"], 50);
    }

    #[test]
    fn dates_an_ocr_reading_from_when_it_was_seen() {
        let mut run = Run::new();
        let mut state = energy_state(json!([]));
        let set = action(json!({ "kind": "energy.set", "resourceId": "r1", "value": 120 }));
        run.apply_with(&mut state, &set, Via::Ocr, 1_000_000.0, Some(900_000.0), None);
        let reading = &state["snapshots"][0];
        assert_eq!(reading["takenAt"], 900_000);
        assert_eq!(reading["provenance"]["kind"], "screenshot");
        assert_eq!(reading["provenance"]["observedAt"], 900_000);
    }

    #[test]
    fn spends_once_per_press_even_when_replayed() {
        let mut run = Run::new();
        let mut state = energy_state(json!([snapshot(json!({ "value": 160, "takenAt": 1_000_000 }))]));
        let spend = action(json!({ "kind": "energy.spend", "resourceId": "r1", "amount": 40, "opId": "press-1" }));
        let once = run.apply(&mut state, &spend, Via::Ui, 1_000_000.0);
        let last = state["snapshots"].as_array().unwrap().last().unwrap();
        assert_eq!((&last["id"], &last["value"]), (&json!("op:press-1"), &json!(120)));
        let before = state.clone();
        run.apply(&mut state, &spend, Via::Ui, 1_000_500.0);
        assert_eq!(state, before);
        assert_eq!(
            once.undo_action,
            Some(action(
                json!({ "kind": "energy.set", "resourceId": "r1", "value": 160 })
            ))
        );
    }

    #[test]
    fn ignores_an_unknown_or_deleted_resource() {
        let mut run = Run::new();
        let mut state = make_state(json!({ "resources": [resource(json!({ "deleted": true }))] }));
        let before = state.clone();
        run.apply(
            &mut state,
            &action(json!({ "kind": "energy.set", "resourceId": "r1", "value": 5 })),
            Via::Ui,
            1.0,
        );
        let spend = action(json!({ "kind": "energy.spend", "resourceId": "nope", "amount": 5, "opId": "x" }));
        run.apply(&mut state, &spend, Via::Ui, 1.0);
        assert_eq!(state, before);
    }

    #[test]
    fn keeps_the_newest_readings_of_a_bar() {
        let mut run = Run::new();
        let readings: Vec<Value> = (0..SNAPSHOTS_KEPT)
            .map(|at| snapshot(json!({ "id": format!("s{at}"), "value": 1, "takenAt": at })))
            .collect();
        let mut state = energy_state(Value::Array(readings));
        let set = action(json!({ "kind": "energy.set", "resourceId": "r1", "value": 7 }));
        run.apply(&mut state, &set, Via::Ui, 1_000_000.0);
        let rows = state["snapshots"].as_array().unwrap();
        assert_eq!(rows.len(), SNAPSHOTS_KEPT);
        assert_eq!(rows[0]["id"], "s1");
        assert_eq!(rows.last().unwrap()["value"], 7);
    }

    #[test]
    fn completes_a_daily_absolutely_keeping_count_progress() {
        let mut run = Run::new();
        let start = make_state(json!({
            "tasks": [task(json!({}))],
            "completions": [{ "id": "t1|2026-12-06", "taskId": "t1", "periodKey": "2026-12-06", "done": false, "countDone": 2, "updatedAt": 1 }],
        }));
        let complete =
            action(json!({ "kind": "daily.complete", "taskId": "t1", "periodKey": "2026-12-06", "done": true }));
        let (mut done, outcome, undone) = run.round_trip(&start, &complete);
        assert_eq!(
            (&done["completions"][0]["done"], &done["completions"][0]["countDone"]),
            (&json!(true), &json!(2))
        );
        assert_eq!(
            outcome.undo_action,
            Some(action(
                json!({ "kind": "daily.complete", "taskId": "t1", "periodKey": "2026-12-06", "done": false })
            ))
        );
        assert_eq!(undone["completions"][0]["done"], false);
        let before = done.clone();
        run.apply(&mut done, &complete, Via::Ui, 3.0);
        assert_eq!(done, before);
    }

    #[test]
    fn marks_a_code_redeemed_and_back() {
        let mut run = Run::new();
        let start = make_state(json!({
            "games": [game(json!({ "codes": [{ "id": "c1", "code": "HourofRuin", "addedAt": 1 }] }))],
        }));
        let redeem = action(json!({ "kind": "code.redeem", "gameId": "g1", "codeId": "c1", "redeemed": true }));
        let (done, outcome, undone) = run.round_trip(&start, &redeem);
        assert_eq!(done["games"][0]["codes"][0]["redeemed"], true);
        assert_eq!(outcome.changed_collections, ["games"]);
        assert_eq!(undone["games"][0]["codes"][0]["redeemed"], false);
        let mut unknown = start.clone();
        let other = action(json!({ "kind": "code.redeem", "gameId": "g1", "codeId": "zz", "redeemed": true }));
        run.apply(&mut unknown, &other, Via::Ui, 1.0);
        assert_eq!(unknown, start);
    }

    fn status(marks: Value, over: Value) -> EventProgress {
        let state = make_state(json!({ "questMarks": marks, "events": [event(over)] }));
        let tree = TreeState::from_document(&state);
        event_status(&tree.quest_marks, &tree.events[0])
    }

    #[test]
    fn event_status_reads_marks_over_legacy_fields() {
        let source = json!({ "sourceKey": "genshin:21970" });
        let with = |over: Value| crate::fixtures::with(source.clone(), over);
        assert_eq!(status(json!([]), with(json!({ "done": true }))), EventProgress::Done);
        assert_eq!(
            status(json!([]), with(json!({ "partsDone": 1 }))),
            EventProgress::Partial
        );
        assert_eq!(status(json!([]), source.clone()), EventProgress::None);
        let by_source = "g1|ev:genshin:21970";
        let by_id = "g1|ev:id:e1";
        assert_eq!(
            status(
                json!([mark(json!({ "id": by_source, "state": "partial" }))]),
                with(json!({ "done": true }))
            ),
            EventProgress::Partial
        );
        assert_eq!(
            status(
                json!([mark(json!({ "id": by_source, "deleted": true }))]),
                with(json!({ "done": true }))
            ),
            EventProgress::None
        );
        assert_eq!(
            status(
                json!([mark(json!({ "id": by_id, "state": "skipped" }))]),
                source.clone()
            ),
            EventProgress::None
        );
        let newer_source = json!([
            mark(json!({ "id": by_source, "state": "done", "updatedAt": 20 })),
            mark(json!({ "id": by_id, "state": "partial", "updatedAt": 10 })),
        ]);
        assert_eq!(status(newer_source, source.clone()), EventProgress::Done);
        let newer_clock = json!([
            mark(json!({ "id": by_source, "state": "done", "updatedAt": 20 })),
            mark(
                json!({ "id": by_id, "state": "partial", "updatedAt": 10, "hlc": { "wall": 30, "counter": 0, "device": "d" } })
            ),
        ]);
        assert_eq!(status(newer_clock, source.clone()), EventProgress::Partial);
        let others = json!([
            mark(json!({ "id": "g2|ev:genshin:21970" })),
            mark(json!({ "id": "g1|ev:id:e2" }))
        ]);
        assert_eq!(status(others, source), EventProgress::None);
    }

    #[test]
    fn event_status_reads_what_track_writes() {
        let mut run = Run::new();
        let mut state = make_state(json!({ "events": [event(json!({ "sourceKey": "genshin:21970" }))] }));
        let node_ref = event_ref("e1", Some("genshin:21970"));
        let tick = AppAction::TrackMark {
            game_id: "g1".into(),
            node_ref,
            state: Some(QuestState::Done),
        };
        run.apply(&mut state, &tick, Via::Ui, 1.0);
        let tree = TreeState::from_document(&state);
        assert_eq!(event_status(&tree.quest_marks, &tree.events[0]), EventProgress::Done);
    }

    #[test]
    fn describes_and_validates_every_action_kind() {
        let kinds: HashSet<_> = ACTION_SPECS.iter().map(|spec| spec.kind).collect();
        assert_eq!(kinds.len(), 6);
        for kind in [
            "track.mark",
            "track.markMany",
            "energy.set",
            "energy.spend",
            "daily.complete",
            "code.redeem",
        ] {
            assert_eq!(action_spec(kind).unwrap().kind, kind);
        }
        let parse = |raw: Value| AppAction::from_value(&raw).is_ok();
        assert!(parse(
            json!({ "kind": "track.mark", "gameId": "g1", "ref": "q", "state": "done" })
        ));
        assert!(!parse(
            json!({ "kind": "track.mark", "gameId": "g1", "ref": "q", "state": "toggle" })
        ));
        assert!(!parse(json!({ "kind": "track.mark", "gameId": "g1", "ref": "q" })));
        assert!(!parse(
            json!({ "kind": "energy.spend", "resourceId": "r1", "amount": -5, "opId": "x" })
        ));
        assert!(!parse(json!({ "kind": "nuke" })));
        assert!(!parse(
            json!({ "kind": "track.mark", "gameId": "", "ref": "q", "state": null })
        ));
        let round = action(json!({ "kind": "energy.set", "resourceId": "r1", "value": 5 }));
        assert_eq!(
            serde_json::to_value(&round).unwrap(),
            json!({ "kind": "energy.set", "resourceId": "r1", "value": 5.0 })
        );
    }
}
