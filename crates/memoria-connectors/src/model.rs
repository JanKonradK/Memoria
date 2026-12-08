//! The few model fields the connectors read.
//!
//! They carry `memoria-model`'s JSON names, so a host can deserialise its own rows straight into them
//! (unknown fields are ignored) or map them by hand, while this crate still builds on its own.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Cadence {
    #[default]
    Daily,
    Weekly,
    Monthly,
    Custom,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TaskMode {
    Check,
    Timer,
    Count,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EventType {
    Banner,
    #[default]
    Event,
    Cycle,
    Maintenance,
    Livestream,
    Custom,
}

/// How far a timeline event has been played.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EventProgress {
    None,
    Partial,
    Done,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Game {
    pub id: String,
    pub name: String,
    pub short: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub preset_key: Option<String>,
    pub deleted: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Resource {
    pub id: String,
    pub game_id: String,
    pub name: String,
    pub cap: f64,
    pub reserve_cap: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reserve_label: Option<String>,
    pub deleted: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Task {
    pub id: String,
    pub game_id: String,
    pub name: String,
    pub cadence: Cadence,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mode: Option<TaskMode>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub count_target: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub preset_task_key: Option<String>,
    pub deleted: bool,
}

/// A timeline event. `start` and `end` are epoch milliseconds.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct GameEvent {
    pub id: String,
    pub game_id: String,
    pub name: String,
    #[serde(rename = "type")]
    pub kind: EventType,
    pub start: i64,
    pub end: i64,
    pub deleted: bool,
}
