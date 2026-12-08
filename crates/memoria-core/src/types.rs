//! The parts of the v14 document the domain logic reads (`shared/src/types.ts`).
//!
//! These deserialize straight from the stored JSON (camelCase, unknown fields
//! ignored), so a normalized document — or `memoria-model`'s typed one,
//! serialized — feeds them directly. Numbers stay `f64`, the JS numbers they
//! are, so every calculation rounds and compares exactly as `shared/src` does.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Cadence {
    Daily,
    Weekly,
    Monthly,
    Custom,
}

impl Cadence {
    pub fn as_str(self) -> &'static str {
        match self {
            Cadence::Daily => "daily",
            Cadence::Weekly => "weekly",
            Cadence::Monthly => "monthly",
            Cadence::Custom => "custom",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ResourceKind {
    Regen,
    Weekly,
    Counter,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TaskMode {
    Check,
    Timer,
    Count,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EventType {
    Banner,
    Event,
    Cycle,
    Maintenance,
    Livestream,
    Custom,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ProvenanceKind {
    Manual,
    Account,
    Screenshot,
    Estimate,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Provenance {
    pub kind: ProvenanceKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
    pub observed_at: f64,
    pub imported_at: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GameLayoutItem {
    pub id: String,
    #[serde(default)]
    pub hidden: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Game {
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub short: String,
    #[serde(default)]
    pub color: String,
    #[serde(default)]
    pub icon: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preset_key: Option<String>,
    /// IANA zone of the game server.
    pub tz: String,
    pub daily_reset_hour: i64,
    /// ISO weekday, 1 = Monday.
    pub weekly_reset_day: i64,
    /// 1–28; `periods` clamps a value that bypassed validation.
    pub monthly_reset_day: i64,
    #[serde(default)]
    pub paused: bool,
    #[serde(default)]
    pub sort: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub card_layout: Option<Vec<GameLayoutItem>>,
    #[serde(default)]
    pub deleted: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Resource {
    pub id: String,
    pub game_id: String,
    #[serde(default)]
    pub name: String,
    pub cap: f64,
    /// Minutes per point; 0 does not regenerate.
    pub regen_minutes: f64,
    #[serde(default)]
    pub reserve_cap: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reserve_regen_minutes: Option<f64>,
    #[serde(default)]
    pub sort: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<ResourceKind>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reserve_label: Option<String>,
    #[serde(default)]
    pub deleted: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub id: String,
    pub resource_id: String,
    pub value: f64,
    pub taken_at: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reserve: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provenance: Option<Provenance>,
    #[serde(default)]
    pub deleted: bool,
}

impl Snapshot {
    pub fn is_estimate(&self) -> bool {
        self.provenance
            .as_ref()
            .is_some_and(|p| p.kind == ProvenanceKind::Estimate)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Task {
    pub id: String,
    pub game_id: String,
    pub name: String,
    pub cadence: Cadence,
    #[serde(default = "one")]
    pub interval_days: f64,
    #[serde(default)]
    pub anchor_at: f64,
    #[serde(default)]
    pub sort: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<TaskMode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timer_duration_minutes: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timer_step_minutes: Option<f64>,
    /// Absent and `null` (idle) read the same.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timer_ends_at: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub count_target: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeline_linked: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeline_match: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preset_task_key: Option<String>,
    #[serde(default)]
    pub core: bool,
    #[serde(default)]
    pub deleted: bool,
}

fn one() -> f64 {
    1.0
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Completion {
    pub id: String,
    pub task_id: String,
    pub period_key: String,
    #[serde(default)]
    pub done: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub count_done: Option<f64>,
    #[serde(default)]
    pub deleted: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GameEvent {
    pub id: String,
    pub game_id: String,
    pub name: String,
    #[serde(rename = "type")]
    pub kind: EventType,
    pub start: f64,
    pub end: f64,
    #[serde(default)]
    pub daily_touch: bool,
    #[serde(default)]
    pub notify: bool,
    #[serde(default)]
    pub done: bool,
    #[serde(default)]
    pub pinned: bool,
    #[serde(default)]
    pub notes: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reward: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_key: Option<String>,
    #[serde(default)]
    pub deleted: bool,
}

/// A stretch of the week when no alarm rings (minutes from midnight, home time).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AlarmFreeWindow {
    pub id: String,
    #[serde(default)]
    pub label: String,
    pub start: i64,
    pub end: i64,
    /// ISO weekdays the window starts on.
    pub days: Vec<i64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    /// Quiet hours in minutes from midnight, home time; both null = none.
    #[serde(default)]
    pub quiet_start: Option<i64>,
    #[serde(default)]
    pub quiet_end: Option<i64>,
    #[serde(default = "utc")]
    pub local_tz: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alarm_free_windows: Option<Vec<AlarmFreeWindow>>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            quiet_start: None,
            quiet_end: None,
            local_tz: utc(),
            alarm_free_windows: None,
        }
    }
}

fn utc() -> String {
    "UTC".into()
}

/// The collections the domain logic reads. Missing collections read as empty.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AppState {
    pub games: Vec<Game>,
    pub resources: Vec<Resource>,
    pub snapshots: Vec<Snapshot>,
    pub tasks: Vec<Task>,
    pub completions: Vec<Completion>,
    pub events: Vec<GameEvent>,
    pub settings: Settings,
}
