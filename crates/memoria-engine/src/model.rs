//! Typed views of the v14 rows the tree and the mark readers need (`shared/src/types.ts`).
//!
//! They read straight from the stored JSON (camelCase, unknown fields
//! ignored). [`TreeState::from_document`] parses row by row, so one malformed
//! row costs only itself; `memoria-core`'s types cover games, resources,
//! snapshots, tasks and settings.

use memoria_catalogs::quests::QuestKind;
use memoria_core::hlc::{Hlc, legacy_hlc};
use memoria_core::types::EventType;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

/// Where a player stands on a quest, one part of it, or an achievement.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum QuestState {
    Done,
    Partial,
    Skipped,
}

impl QuestState {
    pub fn as_str(self) -> &'static str {
        match self {
            QuestState::Done => "done",
            QuestState::Partial => "partial",
            QuestState::Skipped => "skipped",
        }
    }

    pub fn from_value(value: &Value) -> Option<QuestState> {
        QuestState::deserialize(value).ok()
    }

    /// Done or skipped: the states that finish a node and cover what is under it.
    pub fn finished(state: Option<QuestState>) -> bool {
        matches!(state, Some(QuestState::Done | QuestState::Skipped))
    }
}

/// A stored clock, or none when the row carries no valid one.
fn lenient_hlc<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<Hlc>, D::Error> {
    Ok(Hlc::from_value(&Value::deserialize(deserializer)?))
}

fn is_false(flag: &bool) -> bool {
    !flag
}

/// Progress on one quest, part, event or series. Clearing a mark tombstones it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QuestMark {
    /// `gameId|questId`, or `gameId|questId|partId` for a part.
    pub id: String,
    pub game_id: String,
    pub quest_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub part_id: Option<String>,
    pub state: QuestState,
    #[serde(default)]
    pub updated_at: f64,
    #[serde(default, skip_serializing_if = "is_false")]
    pub deleted: bool,
    #[serde(default, deserialize_with = "lenient_hlc", skip_serializing_if = "Option::is_none")]
    pub hlc: Option<Hlc>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device_id: Option<String>,
}

impl QuestMark {
    /// `recordHlc`: the row's clock, else one made from `updatedAt`.
    pub fn clock(&self) -> Hlc {
        self.hlc.clone().unwrap_or_else(|| legacy_hlc(self.updated_at))
    }
}

/// An event row: the fields event progress, marks and the tree read.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EventRow {
    pub id: String,
    pub game_id: String,
    pub name: String,
    #[serde(rename = "type")]
    pub kind: EventType,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub category: Option<String>,
    pub start: f64,
    pub end: f64,
    #[serde(default)]
    pub done: bool,
    #[serde(default)]
    pub pinned: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parts: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parts_done: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_key: Option<String>,
    #[serde(default)]
    pub deleted: bool,
    #[serde(default)]
    pub updated_at: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CustomNodeKind {
    Group,
    Task,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CustomQuestPart {
    pub id: String,
    pub title: String,
}

/// A quest line the player added.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CustomQuest {
    pub id: String,
    pub game_id: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<QuestKind>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub series: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub characters: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parts: Option<Vec<CustomQuestPart>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
    /// The tree node it hangs under (a node ref).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_ref: Option<String>,
    /// Absent is a task.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node_kind: Option<CustomNodeKind>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_title: Option<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub deleted: bool,
    #[serde(default)]
    pub updated_at: f64,
}

/// One of the player's notes; `game_id` is None for a note of its own.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Note {
    pub id: String,
    #[serde(default)]
    pub game_id: Option<String>,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub body: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pinned: Option<bool>,
    #[serde(default)]
    pub sort: f64,
    /// The tree node it is attached to (a node ref).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attach_ref: Option<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub deleted: bool,
    #[serde(default)]
    pub updated_at: f64,
}

/// The collections the tree reads (`Pick<AppState, 'events' | 'questMarks' | 'customQuests' | 'notes'>`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TreeState {
    pub events: Vec<EventRow>,
    pub quest_marks: Vec<QuestMark>,
    pub custom_quests: Vec<CustomQuest>,
    pub notes: Vec<Note>,
}

impl TreeState {
    /// Reads the four collections of a stored document; rows that do not parse are left out.
    pub fn from_document(state: &Value) -> TreeState {
        TreeState {
            events: parse_rows(state, "events"),
            quest_marks: parse_rows(state, "questMarks"),
            custom_quests: parse_rows(state, "customQuests"),
            notes: parse_rows(state, "notes"),
        }
    }
}

/// A collection's rows as `T`, skipping any row that does not parse.
pub fn parse_rows<T: DeserializeOwned>(state: &Value, collection: &str) -> Vec<T> {
    crate::js::rows(state, collection)
        .iter()
        .filter_map(|row| T::deserialize(row).ok())
        .collect()
}
