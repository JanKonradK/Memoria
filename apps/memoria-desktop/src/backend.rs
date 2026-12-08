//! The desktop's backend: Memoria's v14 document, held and changed in Rust.
//!
//! - Loads `state.json` through `memoria-host`'s careful reads, migrates it with
//!   `memoria-engine`, and validates it with `memoria-model` (`safeParseAppState`).
//! - Builds the [`Snapshot`] every screen reads: Today Steps and energy from
//!   `memoria-core`, event rewards and presets from `memoria-engine`, the
//!   Backlog from `memoria-catalogs`' quest catalogs.
//! - Carries out each [`Intent`] as the shared action registry does
//!   (`memoria_engine::actions::apply_action`), then writes the document back
//!   as the exact bytes `JSON.stringify` would, and answers with a fresh snapshot.
//!
//! It keeps its own copy beside its WebView2 profile (see
//! [`crate::env::RuntimeEnv::data_dir`]). The first run seeds that copy from the
//! 0.9.x app's `state.json`, which it only ever reads; a named check instance
//! starts empty.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

use memoria_core::checklist::{build_checklist_index, checklist_for};
use memoria_core::energy::{energy_bank, latest_snapshots, measured_snapshot, project_energy};
use memoria_core::periods::{ResetRules, next_daily_reset};
use memoria_core::today_steps::{
    GroupKind, TODAY_STEPS_HOURS, TodayStep, TodayStepGroup, cadence_noun, list_names, today_steps,
};
use memoria_core::tracking::resource_kind;
use memoria_core::types::{AppState as CoreState, Cadence as CoreCadence, EventType, ResourceKind};
use memoria_engine::actions::{ActionContext, AppAction, Via, apply_action};
use memoria_engine::marks::quest_mark_id;
use memoria_engine::migrations::migrate_state;
use memoria_engine::model::QuestState;
use memoria_engine::notifications::{RewardGame, event_reward};
use memoria_engine::presets::preset_for_game;
use memoria_model::ParseOptions;
use memoria_ui::format::{Millis, clock};
use memoria_ui::model::{
    BacklogItem, BacklogKind, BankView, Cadence, CodeView, ConnectorId, ConnectorStatus, ConnectorView, EnergyView,
    EventKind, EventView, GameView, QuietHours, ReminderView, StepGroup, StepKind, StepPriority, StepView, SyncView,
    TaskView,
};
use memoria_ui::{Dispatch, Intent, MemoriaActions, Snapshot, UiState};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// The document, beside the preferences file.
pub const STATE_FILE: &str = "state.json";
/// Look, palette, filters, reminder choices: this device's own.
pub const PREFS_FILE: &str = "prefs.json";

/// What the desktop keeps per device, outside the synced document.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Prefs {
    pub ui: UiState,
    pub reminders: bool,
    pub reminder_lead_minutes: u16,
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            ui: UiState::default(),
            reminders: true,
            reminder_lead_minutes: 15,
        }
    }
}

/// Where the backend reads and writes. `None` keeps everything in memory (tests).
#[derive(Clone, Debug, Default)]
pub struct Storage {
    pub dir: Option<PathBuf>,
}

impl Storage {
    fn file(&self, name: &str) -> Option<PathBuf> {
        self.dir.as_ref().map(|dir| dir.join(name))
    }
}

/// The live document and what goes with it.
pub struct Backend {
    doc: RefCell<Value>,
    prefs: RefCell<Prefs>,
    storage: Storage,
    /// Feeds unique ids for the rows actions create.
    ids: Cell<u64>,
    /// Pins "now" for tests; the wall clock otherwise.
    clock: Option<Millis>,
}

fn wall_clock() -> Millis {
    crate::ui::now_ms()
}

fn valid_zone(name: &str) -> bool {
    jiff::tz::TimeZone::get(name).is_ok()
}

fn parse_options(now: Millis) -> ParseOptions {
    ParseOptions {
        now_ms: now,
        is_valid_zone: valid_zone,
    }
}

/// This PC's zone, for a fresh document.
fn system_zone() -> String {
    jiff::tz::TimeZone::system()
        .iana_name()
        .filter(|name| valid_zone(name))
        .unwrap_or("UTC")
        .to_owned()
}

/// `emptyState()` in this PC's zone.
pub fn empty_document() -> Value {
    let empty = memoria_model::AppState::empty(system_zone()).to_js_json();
    serde_json::from_str(&empty).expect("an empty state is valid JSON")
}

/// `migrateState` then `safeParseAppState`: the document as the app would hold it.
pub fn normalize(mut doc: Value, now: Millis) -> Result<Value, String> {
    migrate_state(&mut doc).map_err(|error| error.to_string())?;
    let state = memoria_model::AppState::from_value(doc, &parse_options(now)).map_err(|error| error.to_string())?;
    serde_json::from_str(&state.to_js_json()).map_err(|error| error.to_string())
}

/// A document from disk, or None when there is none or it cannot be used.
fn read_document(file: &Path, now: Millis) -> Option<Value> {
    let text = memoria_host::store::read_raw_state(file).ok().flatten()?;
    let raw: Value = serde_json::from_str(&text).ok()?;
    normalize(raw, now)
        .map_err(|error| eprintln!("memoria: {} not used: {error}", file.display()))
        .ok()
}

impl Backend {
    /// A backend over `doc`, kept in memory. `now` pins the clock.
    pub fn in_memory(doc: Value, now: Option<Millis>) -> Self {
        Self {
            doc: RefCell::new(doc),
            prefs: RefCell::new(Prefs::default()),
            storage: Storage::default(),
            ids: Cell::new(0),
            clock: now,
        }
    }

    /// Opens the copy in `dir`, seeding it from `seed` (read only) on a first run.
    pub fn open(dir: PathBuf, seed: Option<&Path>) -> Self {
        let now = wall_clock();
        let state = dir.join(STATE_FILE);
        let doc = read_document(&state, now)
            .or_else(|| seed.and_then(|seed| read_document(seed, now)))
            .unwrap_or_else(empty_document);
        let prefs = memoria_host::store::read_json(&dir.join(PREFS_FILE))
            .and_then(|value| serde_json::from_value(value).ok())
            .unwrap_or_default();
        let backend = Self {
            doc: RefCell::new(doc),
            prefs: RefCell::new(prefs),
            storage: Storage { dir: Some(dir) },
            ids: Cell::new(0),
            clock: None,
        };
        if !state.exists()
            && let Err(error) = backend.persist()
        {
            eprintln!("memoria: could not write {}: {error}", state.display());
        }
        backend
    }

    pub fn now(&self) -> Millis {
        self.clock.unwrap_or_else(wall_clock)
    }

    pub fn document(&self) -> Value {
        self.doc.borrow().clone()
    }

    pub fn prefs(&self) -> Prefs {
        self.prefs.borrow().clone()
    }

    fn next_id(&self, now: Millis) -> String {
        let n = self.ids.get() + 1;
        self.ids.set(n);
        format!("d{:x}{n:04x}", now.max(0))
    }

    /// Validates the document and writes it as `JSON.stringify` would.
    fn persist(&self) -> Result<(), String> {
        let now = self.now();
        let normalized = normalize(self.doc.borrow().clone(), now)?;
        if let Some(file) = self.storage.file(STATE_FILE) {
            let bytes = memoria_model::to_js_json_value(&normalized);
            if let Some(dir) = file.parent() {
                std::fs::create_dir_all(dir).map_err(|error| error.to_string())?;
            }
            memoria_host::store::write_atomic(&file, bytes.as_bytes()).map_err(|error| error.to_string())?;
        }
        *self.doc.borrow_mut() = normalized;
        Ok(())
    }

    fn save_prefs(&self) {
        let Some(file) = self.storage.file(PREFS_FILE) else {
            return;
        };
        let value = serde_json::to_value(&*self.prefs.borrow()).unwrap_or(Value::Null);
        if let Err(error) = memoria_host::store::write_json(&file, &value) {
            eprintln!("memoria: could not write {}: {error}", file.display());
        }
    }

    /// The view of the document at `now`.
    pub fn snapshot(&self, now: Millis) -> Snapshot {
        let doc = self.doc.borrow();
        build_snapshot(&doc, &self.prefs.borrow(), now)
    }

    /// Runs one change on the document; on any failure it stays as it was.
    fn change(&self, edit: impl FnOnce(&mut Value, Millis) -> Result<bool, String>) -> Dispatch {
        let now = self.now();
        let before = self.doc.borrow().clone();
        let changed = {
            let mut doc = self.doc.borrow_mut();
            edit(&mut doc, now)
        };
        match changed {
            Ok(false) => Dispatch::Replace(Box::new(self.snapshot(now))),
            Ok(true) => match self.persist() {
                Ok(()) => Dispatch::Replace(Box::new(self.snapshot(now))),
                Err(error) => {
                    *self.doc.borrow_mut() = before;
                    Dispatch::Rejected(format!("Not saved: {error}"))
                }
            },
            Err(error) => {
                *self.doc.borrow_mut() = before;
                Dispatch::Rejected(error)
            }
        }
    }

    fn act(&self, action: AppAction) -> Dispatch {
        self.change(|doc, now| {
            let mut make_id = || self.next_id(now);
            let mut ctx = ActionContext::new(Via::Ui, now as f64, &mut make_id);
            ctx.device = Some("dioxus".into());
            let outcome = apply_action(doc, &action, &mut ctx).map_err(|error| error.to_string())?;
            Ok(!outcome.changed_collections.is_empty())
        })
    }

    fn core_state(&self) -> CoreState {
        serde_json::from_value(self.doc.borrow().clone()).unwrap_or_default()
    }
}

impl MemoriaActions for Backend {
    fn dispatch(&self, intent: &Intent) -> Dispatch {
        let now = self.now();
        match intent {
            Intent::SetEnergy { resource_id, value } => self.act(AppAction::EnergySet {
                resource_id: resource_id.clone(),
                value: f64::from(*value),
                reserve: None,
            }),
            Intent::AdjustEnergy { resource_id, delta } if *delta < 0 => self.act(AppAction::EnergySpend {
                resource_id: resource_id.clone(),
                amount: f64::from(delta.unsigned_abs()),
                op_id: self.next_id(now),
            }),
            Intent::AdjustEnergy { resource_id, delta } => {
                let current = energy_value(&self.core_state(), resource_id, now).unwrap_or(0.0);
                self.act(AppAction::EnergySet {
                    resource_id: resource_id.clone(),
                    value: current + f64::from(*delta),
                    reserve: None,
                })
            }
            Intent::FillEnergy { resource_id } => {
                let state = self.core_state();
                let Some(res) = state.resources.iter().find(|res| &res.id == resource_id) else {
                    return Dispatch::Rejected("That bar is gone.".into());
                };
                self.act(AppAction::EnergySet {
                    resource_id: resource_id.clone(),
                    value: res.cap,
                    reserve: None,
                })
            }
            Intent::ToggleTask { task_id } => {
                let state = self.core_state();
                let item = state
                    .games
                    .iter()
                    .filter(|game| !game.deleted)
                    .flat_map(|game| checklist_for(game, now as f64, &build_checklist_index(&state)))
                    .find(|item| &item.task_id == task_id);
                let Some(item) = item else {
                    return Dispatch::Rejected("That task is gone.".into());
                };
                self.act(AppAction::DailyComplete {
                    task_id: task_id.clone(),
                    period_key: item.period_key,
                    done: !item.done,
                })
            }
            Intent::ToggleEvent { event_id } => self.change(|doc, now| {
                let row = doc["events"]
                    .as_array_mut()
                    .and_then(|rows| rows.iter_mut().find(|row| row["id"] == json!(event_id)))
                    .ok_or("That event is gone.")?;
                let done = row["done"].as_bool().unwrap_or(false);
                row["done"] = json!(!done);
                row["updatedAt"] = json!(now);
                Ok(true)
            }),
            Intent::ToggleBacklogItem { item_id } => {
                let Some((game_id, quest_id)) = item_id.split_once('|') else {
                    return Dispatch::Rejected("Not a quest.".into());
                };
                let done = quest_state(&self.doc.borrow(), game_id, quest_id) == Some(QuestState::Done);
                self.act(AppAction::TrackMark {
                    game_id: game_id.to_owned(),
                    node_ref: quest_id.to_owned(),
                    state: (!done).then_some(QuestState::Done),
                })
            }
            Intent::ClaimCode { code } => {
                let found = self.doc.borrow()["games"].as_array().and_then(|games| {
                    games.iter().find_map(|game| {
                        let row = game["codes"]
                            .as_array()?
                            .iter()
                            .find(|row| row["code"] == json!(code))?;
                        Some((game["id"].as_str()?.to_owned(), row["id"].as_str()?.to_owned()))
                    })
                });
                let Some((game_id, code_id)) = found else {
                    return Dispatch::Rejected("That code is gone.".into());
                };
                self.act(AppAction::CodeRedeem {
                    game_id,
                    code_id,
                    redeemed: true,
                })
            }
            Intent::SetReminders { enabled } => {
                self.prefs.borrow_mut().reminders = *enabled;
                self.save_prefs();
                Dispatch::Applied
            }
            Intent::SetReminderLead { minutes } => {
                self.prefs.borrow_mut().reminder_lead_minutes = *minutes;
                self.save_prefs();
                Dispatch::Applied
            }
            Intent::SetQuietHours { enabled, quiet } => self.change(|doc, now| {
                let (start, end) = if *enabled {
                    (json!(quiet.start), json!(quiet.end))
                } else {
                    (Value::Null, Value::Null)
                };
                set_setting(doc, "quietStart", start, now);
                set_setting(doc, "quietEnd", end, now);
                Ok(true)
            }),
            Intent::StartPairing | Intent::ForgetDevice { .. } | Intent::SetRelay { .. } => {
                Dispatch::Rejected("Device sync is not in the Dioxus preview yet.".into())
            }
            Intent::ExportBackup | Intent::ImportBackup => {
                Dispatch::Rejected("Backups are not in the Dioxus preview yet.".into())
            }
            Intent::SetConnector { .. } => Dispatch::Rejected("Connectors are not in the Dioxus preview yet.".into()),
        }
    }

    fn ui_changed(&self, state: &UiState) {
        self.prefs.borrow_mut().ui = state.clone();
        self.save_prefs();
    }

    fn open_url(&self, url: &str) {
        if url.starts_with("https://") {
            memoria_host::launch::shell_open(url);
        }
    }
}

/// One setting and its field clock, as the settings merge reads them.
fn set_setting(doc: &mut Value, field: &str, value: Value, now: Millis) {
    let Some(settings) = doc["settings"].as_object_mut() else {
        return;
    };
    settings.insert(field.into(), value);
    settings.insert("updatedAt".into(), json!(now));
    if let Some(clocks) = settings.get_mut("fieldUpdatedAt").and_then(Value::as_object_mut) {
        clocks.insert(field.into(), json!(now));
    }
}

fn quest_state(doc: &Value, game_id: &str, quest_id: &str) -> Option<QuestState> {
    let id = quest_mark_id(game_id, quest_id, None);
    doc["questMarks"]
        .as_array()?
        .iter()
        .find(|row| row["id"] == json!(id) && row["deleted"] != json!(true))
        .and_then(|row| QuestState::from_value(&row["state"]))
}

/// A bar's projected level at `now`.
fn energy_value(state: &CoreState, resource_id: &str, now: Millis) -> Option<f64> {
    let res = state.resources.iter().find(|res| res.id == resource_id)?;
    let rules = state
        .games
        .iter()
        .find(|game| game.id == res.game_id)
        .map(ResetRules::from);
    let snaps = latest_snapshots(&state.snapshots);
    let snap = measured_snapshot(res, snaps.get(res.id.as_str()).copied());
    Some(project_energy(res, snap, now as f64, rules.as_ref()).value)
}

/// The home zone's offset at `now`, in minutes.
fn utc_offset_minutes(zone: &str, now: Millis) -> i32 {
    let Ok(zone) = jiff::tz::TimeZone::get(zone) else {
        return 0;
    };
    let Ok(at) = jiff::Timestamp::from_millisecond(now) else {
        return 0;
    };
    zone.to_offset(at).seconds() / 60
}

fn millis(at: f64) -> Millis {
    if at.is_finite() { at as Millis } else { 0 }
}

fn whole(value: f64) -> u32 {
    if value.is_finite() && value > 0.0 {
        value.min(f64::from(u32::MAX)) as u32
    } else {
        0
    }
}

fn cadence(cadence: CoreCadence) -> Cadence {
    match cadence {
        CoreCadence::Daily => Cadence::Daily,
        CoreCadence::Weekly => Cadence::Weekly,
        CoreCadence::Monthly => Cadence::Monthly,
        CoreCadence::Custom => Cadence::Custom,
    }
}

fn event_kind(kind: EventType) -> EventKind {
    match kind {
        EventType::Banner => EventKind::Banner,
        EventType::Cycle => EventKind::Cycle,
        EventType::Maintenance => EventKind::Maintenance,
        EventType::Event | EventType::Livestream | EventType::Custom => EventKind::Event,
    }
}

fn text(row: &Value, key: &str) -> Option<String> {
    row[key]
        .as_str()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
}

/// The document as the five screens show it at `now`.
pub fn build_snapshot(doc: &Value, prefs: &Prefs, now: Millis) -> Snapshot {
    let state: CoreState = serde_json::from_value(doc.clone()).unwrap_or_default();
    let at = now as f64;
    let offset = utc_offset_minutes(&state.settings.local_tz, now);
    let rows: HashMap<&str, &Value> = doc["games"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|row| Some((row["id"].as_str()?, row)))
        .collect();

    let snaps = latest_snapshots(&state.snapshots);
    let mut games: Vec<_> = state.games.iter().filter(|game| !game.deleted).collect();
    games.sort_by(|a, b| a.sort.total_cmp(&b.sort));

    let mut game_views = Vec::new();
    let mut tasks = Vec::new();
    let index = build_checklist_index(&state);
    for game in &games {
        let rules = ResetRules::from(*game);
        let row = rows.get(game.id.as_str()).copied().unwrap_or(&Value::Null);
        let preset = preset_for_game(&game.name, &game.short, game.preset_key.as_deref());
        let siblings: Vec<_> = state
            .resources
            .iter()
            .filter(|res| res.game_id == game.id && !res.deleted)
            .collect();
        let mut bars: Vec<_> = siblings
            .iter()
            .copied()
            .filter(|res| resource_kind(res) != ResourceKind::Counter)
            .collect();
        bars.sort_by(|a, b| a.sort.total_cmp(&b.sort));
        let energy = bars
            .into_iter()
            .map(|res| {
                let snap = measured_snapshot(res, snaps.get(res.id.as_str()).copied());
                let projection = project_energy(res, snap, at, Some(&rules));
                let bank = energy_bank(res, &projection, &siblings, &snaps, at, Some(&rules));
                EnergyView {
                    id: res.id.clone(),
                    name: res.name.clone(),
                    value: projection.has_snapshot.then(|| whole(projection.value)),
                    cap: whole(res.cap),
                    full_at: projection.full_at.map(millis),
                    banks: bank
                        .into_iter()
                        .map(|bank| BankView {
                            label: bank.label,
                            value: bank.value.map(whole),
                            cap: whole(bank.cap),
                        })
                        .collect(),
                }
            })
            .collect();
        let color = if game.color.is_empty() {
            preset.map_or_else(|| "#5aaeff".to_owned(), |preset| preset.color.clone())
        } else {
            game.color.clone()
        };
        let accent = text(row, "color2")
            .or_else(|| preset.and_then(|preset| preset.color2.clone()))
            .unwrap_or_else(|| color.clone());
        game_views.push(GameView {
            id: game.id.clone(),
            name: game.name.clone(),
            short: game.short.clone(),
            color,
            accent,
            server: text(row, "server"),
            account: text(row, "accountLabel"),
            paused: game.paused,
            energy,
            next_reset: Some(millis(next_daily_reset(&rules, at))),
        });
        tasks.extend(checklist_for(game, at, &index).into_iter().map(|item| TaskView {
            id: item.task_id,
            game_id: item.game_id,
            name: item.name,
            cadence: cadence(item.cadence),
            done: item.done,
            resets_at: Some(millis(item.reset_at)),
        }));
    }

    let live: Vec<_> = games.iter().map(|game| game.id.as_str()).collect();
    let events = state
        .events
        .iter()
        .filter(|event| {
            !event.deleted && live.contains(&event.game_id.as_str()) && event.end + 7.0 * 24.0 * 3_600_000.0 > at
        })
        .map(|event| {
            let game = games
                .iter()
                .find(|game| game.id == event.game_id)
                .map(|game| RewardGame {
                    name: &game.name,
                    short: &game.short,
                    preset_key: game.preset_key.as_deref(),
                });
            EventView {
                id: event.id.clone(),
                game_id: event.game_id.clone(),
                name: event.name.clone(),
                kind: event_kind(event.kind),
                start: millis(event.start),
                end: millis(event.end),
                done: event.done,
                reward: event_reward(event.reward, Some(&event.notes), game).map(|reward| reward.label),
            }
        })
        .collect();

    let shorts: HashMap<&str, &str> = game_views
        .iter()
        .map(|game| (game.id.as_str(), game.short_name()))
        .collect();
    let ctx = StepContext {
        now: at,
        horizon: at + TODAY_STEPS_HOURS * 3_600_000.0,
        regen_minutes: state
            .resources
            .iter()
            .map(|res| (res.id.as_str(), res.regen_minutes))
            .collect(),
    };
    let plan = today_steps(&state, at);
    let mut groups: Vec<StepGroup> = plan
        .groups
        .iter()
        .map(|group| step_group(group, &shorts, offset, &ctx))
        .collect();
    if !plan.done.is_empty() {
        groups.push(StepGroup {
            key: "done".into(),
            title: "Done today".into(),
            sub: None,
            quiet: true,
            steps: plan.done.iter().map(|step| step_view(step, &ctx)).collect(),
        });
    }

    let codes = games
        .iter()
        .filter_map(|game| Some((game, rows.get(game.id.as_str())?)))
        .flat_map(|(game, row)| {
            row["codes"].as_array().into_iter().flatten().filter_map(move |code| {
                let expires = code["expiresAt"].as_f64().map(millis);
                if expires.is_some_and(|end| end <= now) || code["deleted"] == json!(true) {
                    return None;
                }
                Some(CodeView {
                    code: text(code, "code")?,
                    game_id: game.id.clone(),
                    reward: text(code, "rewards").unwrap_or_default(),
                    claimed: code["redeemed"].as_bool().unwrap_or(false),
                    expires,
                })
            })
        })
        .collect();

    let quiet = state.settings.quiet_start.zip(state.settings.quiet_end);
    Snapshot {
        now,
        utc_offset_minutes: offset,
        backlog: backlog(doc, &games),
        games: game_views,
        plan: groups,
        tasks,
        events,
        codes,
        sync: SyncView {
            device_name: std::env::var("COMPUTERNAME").unwrap_or_else(|_| "This PC".into()),
            ..SyncView::default()
        },
        reminders: ReminderView {
            enabled: prefs.reminders,
            lead_minutes: prefs.reminder_lead_minutes,
            quiet_enabled: quiet.is_some(),
            quiet: quiet.map_or(
                QuietHours {
                    start: 23 * 60,
                    end: 7 * 60,
                },
                |(start, end)| QuietHours {
                    start: start.clamp(0, 24 * 60) as u32,
                    end: end.clamp(0, 24 * 60) as u32,
                },
            ),
        },
        backup: Default::default(),
        connectors: ConnectorId::ALL
            .into_iter()
            .map(|id| ConnectorView {
                id,
                status: ConnectorStatus::Off,
                detail: None,
                last_read: None,
            })
            .collect(),
    }
}

/// What a step reads from the document beyond the plan: each bar's rate.
struct StepContext<'a> {
    now: f64,
    horizon: f64,
    regen_minutes: HashMap<&'a str, f64>,
}

impl StepContext<'_> {
    /// Low enough not to cap again before the plan's horizon; one point spent on a bar that does not refill.
    fn clear_at(&self, resource_id: &str, cap: f64) -> u32 {
        match self.regen_minutes.get(resource_id) {
            Some(minutes) if *minutes > 0.0 => {
                let refill = ((self.horizon - self.now) / (minutes * 60_000.0)).ceil();
                whole(cap - refill.max(0.0))
            }
            _ => whole(cap - 1.0),
        }
    }
}

fn step_view(step: &TodayStep, ctx: &StepContext) -> StepView {
    let (kind, what, why, priority, minutes) = match &step.kind {
        memoria_core::today_steps::StepKind::Energy(energy) => (
            StepKind::Energy {
                resource_id: energy.resource_id.clone(),
                clear_at: ctx.clear_at(&energy.resource_id, energy.cap),
            },
            energy.name.clone(),
            if energy.full { "full" } else { "caps" }.to_owned(),
            StepPriority::Essential,
            5,
        ),
        memoria_core::today_steps::StepKind::Task(item) => (
            StepKind::Task {
                task_id: item.task_id.clone(),
            },
            item.name.clone(),
            "resets".to_owned(),
            if item.core {
                StepPriority::Normal
            } else {
                StepPriority::Extra
            },
            3,
        ),
        memoria_core::today_steps::StepKind::Event(event) => (
            StepKind::Event {
                event_id: event.event.id.clone(),
            },
            event.event.name.clone(),
            "ends".to_owned(),
            StepPriority::Essential,
            10,
        ),
    };
    StepView {
        key: step.key.clone(),
        game_id: step.game_id.clone(),
        kind,
        what,
        why,
        at: millis(step.at),
        priority,
        minutes,
    }
}

fn step_group(group: &TodayStepGroup, shorts: &HashMap<&str, &str>, offset: i32, ctx: &StepContext) -> StepGroup {
    let steps = group.steps.iter().map(|step| step_view(step, ctx)).collect();
    let (title, sub, quiet) = match group.kind {
        GroupKind::Hour => ("Within the hour".to_owned(), None, true),
        GroupKind::Evening => ("Before quiet hours".to_owned(), None, true),
        GroupKind::Later => ("Later today".to_owned(), None, true),
        GroupKind::Reset => {
            let names: Vec<&str> = group
                .game_ids
                .iter()
                .map(|id| shorts.get(id.as_str()).copied().unwrap_or(id.as_str()))
                .collect();
            let noun = group
                .steps
                .iter()
                .find_map(TodayStep::task)
                .map_or("tasks", |item| cadence_noun(item.cadence, group.steps.len()));
            (
                format!("Reset {}", clock(millis(group.at), offset)),
                Some(format!("{} {noun}", list_names(&names))),
                false,
            )
        }
    };
    StepGroup {
        key: group.key.clone(),
        title,
        sub,
        quiet,
        steps,
    }
}

/// Each preset game's quest catalog, with the player's marks.
fn backlog(doc: &Value, games: &[&memoria_core::types::Game]) -> Vec<BacklogItem> {
    let mut items = Vec::new();
    for game in games {
        let Some(key) = preset_for_game(&game.name, &game.short, game.preset_key.as_deref()).map(|p| p.key.as_str())
        else {
            continue;
        };
        let Ok(catalog) = memoria_catalogs::quests::quest_catalog(key) else {
            continue;
        };
        for quest in catalog.quests {
            let parts = quest.parts.len() as u32;
            let done_parts = quest
                .parts
                .iter()
                .filter(|part| {
                    let id = quest_mark_id(&game.id, &quest.id, Some(&part.id));
                    doc["questMarks"].as_array().into_iter().flatten().any(|row| {
                        row["id"] == json!(id) && row["deleted"] != json!(true) && row["state"] == json!("done")
                    })
                })
                .count() as u32;
            let done =
                quest_state(doc, &game.id, &quest.id) == Some(QuestState::Done) || (parts > 0 && done_parts == parts);
            let kind = match quest.kind {
                memoria_catalogs::quests::QuestKind::Main | memoria_catalogs::quests::QuestKind::Story => {
                    BacklogKind::Story
                }
                _ => BacklogKind::Quest,
            };
            items.push(BacklogItem {
                id: format!("{}|{}", game.id, quest.id),
                game_id: game.id.clone(),
                kind,
                title: quest.title,
                parent: None,
                done,
                progress: (parts > 1).then_some((if done { parts } else { done_parts }, parts)),
                ends: None,
            });
        }
    }
    items
}

#[cfg(test)]
mod tests {
    use super::*;
    use memoria_ui::state::{Choice, LookId};

    /// Tue 8 Dec 2026 10:00 UTC.
    const NOW: Millis = 1_796_724_000_000;
    const MIN: Millis = 60_000;

    /// One Genshin account: Resin read at 100/200 an hour ago, a daily, a live event and a code.
    fn document() -> Value {
        let mut doc = empty_document();
        doc["settings"]["localTz"] = json!("UTC");
        doc["games"] = json!([{
            "id": "g1", "name": "Genshin Impact", "short": "GI", "presetKey": "genshin",
            "color": "#38bdf8", "icon": "G", "platform": "pc", "tz": "Etc/GMT-1",
            "dailyResetHour": 4, "weeklyResetDay": 1, "monthlyResetDay": 1,
            "paused": false, "sort": 0, "updatedAt": 1, "accountLabel": "Main EU",
            "codes": [{ "id": "c1", "code": "GENSHINGIFT", "rewards": "60 Primogems", "addedAt": 1 }],
        }]);
        doc["resources"] = json!([{
            "id": "r1", "gameId": "g1", "name": "Original Resin", "cap": 200, "regenMinutes": 8,
            "reserveCap": 0, "sort": 0, "kind": "regen", "updatedAt": 1,
        }]);
        doc["snapshots"] =
            json!([{ "id": "s1", "resourceId": "r1", "value": 100, "takenAt": NOW - 60 * MIN, "updatedAt": 1 }]);
        doc["tasks"] = json!([{
            "id": "t1", "gameId": "g1", "name": "Daily commissions", "cadence": "daily",
            "intervalDays": 1, "anchorAt": 0, "sort": 0, "core": true, "updatedAt": 1,
        }]);
        doc["events"] = json!([{
            "id": "e1", "gameId": "g1", "name": "Flagship", "type": "event", "start": NOW - 24 * 60 * MIN,
            "end": NOW + 5 * 60 * MIN, "reward": 1600, "notes": "", "done": false, "dailyTouch": false,
            "notify": true, "pinned": false, "updatedAt": 1,
        }]);
        normalize(doc, NOW).expect("the fixture is a valid v14 document")
    }

    fn backend() -> Backend {
        Backend::in_memory(document(), Some(NOW))
    }

    fn replaced(outcome: Dispatch) -> Snapshot {
        match outcome {
            Dispatch::Replace(snapshot) => *snapshot,
            other => panic!("expected a fresh snapshot, got {other:?}"),
        }
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("memoria-desktop-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn an_empty_document_shows_nothing_to_do() {
        let snapshot = Backend::in_memory(empty_document(), Some(NOW)).snapshot(NOW);
        assert!(snapshot.games.is_empty() && snapshot.plan.is_empty() && snapshot.backlog.is_empty());
        assert_eq!(snapshot.connectors.len(), 4);
        assert_eq!(snapshot.now, NOW);
    }

    #[test]
    fn the_snapshot_projects_energy_and_reads_the_document() {
        let snapshot = backend().snapshot(NOW);
        let game = snapshot.game("g1").expect("the game");
        assert_eq!((game.short.as_str(), game.account.as_deref()), ("GI", Some("Main EU")));
        let resin = game.primary_energy().expect("Resin");
        // 100 an hour ago at 8 minutes a point: 107 now, full in 93 × 8 minutes less the 4 into the next point.
        assert_eq!(resin.value, Some(107));
        assert_eq!(resin.cap, 200);
        assert!(
            resin
                .full_at
                .is_some_and(|at| at > NOW + 12 * 60 * MIN && at < NOW + 13 * 60 * MIN)
        );
        assert!(game.next_reset.is_some_and(|at| at > NOW && at <= NOW + 24 * 60 * MIN));

        let task = snapshot.task("t1").expect("the daily");
        assert!(!task.done && task.resets_at.is_some());
        let event = snapshot.event("e1").expect("the event");
        assert_eq!(
            event.reward.as_deref(),
            Some("1,600 Primogems"),
            "memoria-engine's event reward"
        );
        assert_eq!(snapshot.codes.len(), 1);
        assert!(!snapshot.codes[0].claimed);

        let keys: Vec<_> = snapshot.steps().map(|step| step.key.as_str()).collect();
        for key in ["energy:r1", "task:t1", "event:e1"] {
            assert!(keys.contains(&key), "{key} in {keys:?}");
        }
        let reset = snapshot
            .plan
            .iter()
            .find(|group| group.key.starts_with("reset"))
            .expect("a reset group");
        assert!(reset.title.starts_with("Reset "), "{}", reset.title);
        assert_eq!(reset.sub.as_deref(), Some("GI daily"));
    }

    #[test]
    fn energy_intents_go_through_the_action_registry() {
        let backend = backend();
        let set = replaced(backend.dispatch(&Intent::SetEnergy {
            resource_id: "r1".into(),
            value: 150,
        }));
        assert_eq!(set.energy("r1").unwrap().1.value, Some(150));
        let spent = replaced(backend.dispatch(&Intent::AdjustEnergy {
            resource_id: "r1".into(),
            delta: -40,
        }));
        assert_eq!(spent.energy("r1").unwrap().1.value, Some(110));
        let added = replaced(backend.dispatch(&Intent::AdjustEnergy {
            resource_id: "r1".into(),
            delta: 20,
        }));
        assert_eq!(added.energy("r1").unwrap().1.value, Some(130));
        let full = replaced(backend.dispatch(&Intent::FillEnergy {
            resource_id: "r1".into(),
        }));
        assert_eq!(full.energy("r1").unwrap().1.value, Some(200));
        let readings = backend.document()["snapshots"].as_array().unwrap().len();
        assert_eq!(readings, 5, "one reading per press, kept beside the first");
    }

    #[test]
    fn ticks_codes_events_and_quiet_hours_land_in_the_document() {
        let backend = backend();
        let ticked = replaced(backend.dispatch(&Intent::ToggleTask { task_id: "t1".into() }));
        assert!(ticked.task("t1").unwrap().done);
        let doc = backend.document();
        let completion = &doc["completions"].as_array().unwrap()[0];
        assert_eq!(
            (completion["taskId"].as_str(), completion["done"].as_bool()),
            (Some("t1"), Some(true))
        );
        assert!(
            !replaced(backend.dispatch(&Intent::ToggleTask { task_id: "t1".into() }))
                .task("t1")
                .unwrap()
                .done
        );

        let claimed = replaced(backend.dispatch(&Intent::ClaimCode {
            code: "GENSHINGIFT".into(),
        }));
        assert!(claimed.codes[0].claimed);
        assert!(
            replaced(backend.dispatch(&Intent::ToggleEvent { event_id: "e1".into() }))
                .event("e1")
                .unwrap()
                .done
        );

        let quiet = QuietHours {
            start: 22 * 60,
            end: 6 * 60,
        };
        let calm = replaced(backend.dispatch(&Intent::SetQuietHours { enabled: true, quiet }));
        assert!(calm.reminders.quiet_enabled);
        assert_eq!(calm.reminders.quiet, quiet);
        assert_eq!(backend.document()["settings"]["quietStart"], json!(22 * 60));
    }

    #[test]
    fn what_the_preview_cannot_do_is_refused_and_changes_nothing() {
        let backend = backend();
        let before = backend.document();
        for intent in [
            Intent::StartPairing,
            Intent::ExportBackup,
            Intent::SetConnector {
                id: ConnectorId::Hoyolab,
                connect: true,
            },
        ] {
            assert!(matches!(backend.dispatch(&intent), Dispatch::Rejected(_)), "{intent:?}");
        }
        assert!(matches!(
            backend.dispatch(&Intent::ToggleTask { task_id: "nope".into() }),
            Dispatch::Rejected(_)
        ));
        assert_eq!(backend.document(), before);
    }

    #[test]
    fn the_backlog_comes_from_the_quest_catalog_and_marks_stick() {
        let backend = backend();
        let snapshot = backend.snapshot(NOW);
        assert!(
            snapshot.backlog.len() > 10,
            "Genshin's catalog: {}",
            snapshot.backlog.len()
        );
        assert!(snapshot.backlog.iter().any(|item| item.kind == BacklogKind::Story));
        let first = snapshot.backlog[0].id.clone();
        let marked = replaced(backend.dispatch(&Intent::ToggleBacklogItem { item_id: first.clone() }));
        assert!(marked.backlog.iter().find(|item| item.id == first).unwrap().done);
        let cleared = replaced(backend.dispatch(&Intent::ToggleBacklogItem { item_id: first.clone() }));
        assert!(!cleared.backlog.iter().find(|item| item.id == first).unwrap().done);
    }

    #[test]
    fn the_copy_persists_as_js_bytes_and_preferences_come_back() {
        let dir = scratch("persist");
        let backend = Backend::open(dir.clone(), None);
        let written = std::fs::read_to_string(dir.join(STATE_FILE)).expect("a first run writes its copy");
        assert!(written.starts_with("{\"schemaVersion\":14"));
        backend.dispatch(&Intent::SetReminderLead { minutes: 30 });
        let ui = UiState {
            look: LookId::from_id("glass").expect("the Glass look"),
            ..UiState::default()
        };
        backend.ui_changed(&ui);
        drop(backend);

        let reopened = Backend::open(dir.clone(), None);
        assert_eq!(reopened.prefs().ui.look.id(), "glass");
        assert_eq!(reopened.snapshot(NOW).reminders.lead_minutes, 30);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_first_run_seeds_from_the_old_copy_and_never_writes_it() {
        let dir = scratch("seed");
        std::fs::create_dir_all(&dir).unwrap();
        let seed = dir.join("seed-state.json");
        let original = memoria_model::to_js_json_value(&document());
        std::fs::write(&seed, &original).unwrap();

        let backend = Backend::open(dir.join("copy"), Some(&seed));
        assert!(
            backend.snapshot(NOW).game("g1").is_some(),
            "seeded from the 0.9.x document"
        );
        backend.dispatch(&Intent::SetEnergy {
            resource_id: "r1".into(),
            value: 10,
        });
        assert_eq!(
            std::fs::read_to_string(&seed).unwrap(),
            original,
            "the seed is read only"
        );
        assert!(dir.join("copy").join(STATE_FILE).exists());
        let _ = std::fs::remove_dir_all(dir);
    }
}
