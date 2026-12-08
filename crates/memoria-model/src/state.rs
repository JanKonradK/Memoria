//! The synced document, schema 14 (shared/src/types.ts, shared/src/validation.ts).
//!
//! Field order is the zod schema's shape order, which is the order
//! `JSON.stringify` writes a parsed document in. Keys the schema does not know
//! are dropped on read, as zod strips them. Optional keys stay absent rather
//! than becoming `null`, and an explicit `null` is refused unless the schema
//! allows it:
//!
//! | zod                      | Rust                  |
//! |--------------------------|-----------------------|
//! | `x`                      | `T`                   |
//! | `x.optional()`           | `Option<T>`           |
//! | `x.nullable()`           | `Option<T>`, required |
//! | `x.nullable().optional()`| `Option<Option<T>>`   |
//!
//! Integers (`z.number().int()`) are `i64`; other numbers are `f64`.

use indexmap::IndexMap;
use serde::{Deserialize, Deserializer, Serialize};

use crate::hlc::Hlc;
use crate::map::JsMap;

pub const CURRENT_SCHEMA_VERSION: i64 = 14;

/// `.optional()`: absent is `None`, `null` is refused.
fn present<'de, D: Deserializer<'de>, T: Deserialize<'de>>(d: D) -> Result<Option<T>, D::Error> {
    T::deserialize(d).map(Some)
}
/// `.nullable()` without `.optional()`: the key must be there.
fn nullable<'de, D: Deserializer<'de>, T: Deserialize<'de>>(d: D) -> Result<Option<T>, D::Error> {
    Option::<T>::deserialize(d)
}
/// `.nullable().optional()`: absent is `None`, `null` is `Some(None)`.
fn present_nullable<'de, D: Deserializer<'de>, T: Deserialize<'de>>(d: D) -> Result<Option<Option<T>>, D::Error> {
    Option::<T>::deserialize(d).map(Some)
}
fn schema_version() -> i64 {
    CURRENT_SCHEMA_VERSION
}
fn yes() -> f64 {
    1.0
}

/// The `...syncable` spread: every synced row starts with these four keys.
macro_rules! synced {
    ($(#[$meta:meta])* pub struct $name:ident { $($body:tt)* }) => {
        $(#[$meta])*
        #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
        #[serde(rename_all = "camelCase")]
        pub struct $name {
            /// For display; `hlc` orders changes.
            pub updated_at: i64,
            #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
            pub hlc: Option<Hlc>,
            #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
            pub device_id: Option<String>,
            /// Soft delete, kept as a tombstone so deletions sync.
            #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
            pub deleted: Option<bool>,
            $($body)*
        }
    };
}

macro_rules! string_enum {
    ($(#[$meta:meta])* $name:ident { $($variant:ident = $text:literal),+ $(,)? }) => {
        $(#[$meta])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
        pub enum $name {
            $(#[serde(rename = $text)] $variant),+
        }
        impl $name {
            pub const ALL: &[$name] = &[$($name::$variant),+];
            pub fn as_str(self) -> &'static str {
                match self { $($name::$variant => $text),+ }
            }
        }
    };
}

string_enum!(Platform { Pc = "pc", Mobile = "mobile", Both = "both" });
string_enum!(Cadence { Daily = "daily", Weekly = "weekly", Monthly = "monthly", Custom = "custom" });
string_enum!(
    /// Regenerating bar, weekly refill counter, or manual-only counter.
    ResourceKind { Regen = "regen", Weekly = "weekly", Counter = "counter" }
);
string_enum!(TaskMode { Check = "check", Timer = "timer", Count = "count" });
string_enum!(ProvenanceKind { Manual = "manual", Account = "account", Screenshot = "screenshot", Estimate = "estimate" });
string_enum!(EventType {
    Banner = "banner",
    Event = "event",
    Cycle = "cycle",
    Maintenance = "maintenance",
    Livestream = "livestream",
    Custom = "custom",
});
string_enum!(EventCategory { Teyvat = "teyvat", Miliastra = "miliastra" });
string_enum!(BannerKind { Character = "character", Weapon = "weapon", Support = "support", Memory = "memory", Other = "other" });
string_enum!(AlertType {
    EnergyCap = "energy_cap",
    DailyUndone = "daily_undone",
    WeeklyUndone = "weekly_undone",
    MonthlyUndone = "monthly_undone",
    EventEnd = "event_end",
});
string_enum!(NotificationKind {
    Daily = "daily",
    Weekly = "weekly",
    Monthly = "monthly",
    Event = "event",
    Energy = "energy",
    Reminder = "reminder",
    Digest = "digest",
});
string_enum!(
    /// Silent: listed only. Gentle: soft sound. Standard: pops up. Alarm: rings until dismissed.
    NotificationStyle { Silent = "silent", Gentle = "gentle", Standard = "standard", Alarm = "alarm" }
);
string_enum!(AlarmTone { Classic = "classic", Pulse = "pulse", Chime = "chime", Ring = "ring" });
string_enum!(QuestState { Done = "done", Partial = "partial", Skipped = "skipped" });
string_enum!(QuestKind { Main = "main", Story = "story", World = "world", Side = "side", Event = "event" });
string_enum!(NodeKind { Group = "group", Task = "task" });
string_enum!(NoteColor {
    Game = "game",
    Red = "red",
    Amber = "amber",
    Green = "green",
    Blue = "blue",
    Violet = "violet",
    Pink = "pink",
});
string_enum!(PityOutcome { Won = "won", Lost = "lost", Guaranteed = "guaranteed", Standard = "standard" });

/// Where a reading came from. `provider` is an adapter name, never a secret.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ObservationProvenance {
    pub kind: ProvenanceKind,
    #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
    pub observed_at: i64,
    pub imported_at: i64,
    #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
    pub batch_id: Option<String>,
}

/// Latest reviewed public calendar.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteFeedVersion {
    /// ISO date-time with seconds and `Z` or `±HH:MM`.
    pub generated_at: String,
    pub seed_updated: String,
    pub revision: String,
    pub received_at: i64,
}

/// A card slot: `resource:<id>`, `task:<id>`, `events` or `quick-spend`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GameLayoutItem {
    pub id: String,
    #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
    pub hidden: Option<bool>,
}

/// A redemption code saved for one game.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GameCode {
    pub id: String,
    /// Trimmed on read (`z.string().trim()`).
    pub code: String,
    #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
    pub rewards: Option<String>,
    #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<i64>,
    /// Always https.
    #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
    pub redeem_url: Option<String>,
    #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
    pub redeemed: Option<bool>,
    pub added_at: i64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SavingsGoal {
    pub id: String,
    pub label: String,
    pub target_pulls: i64,
    pub deadline: i64,
    #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
    pub event_id: Option<String>,
}

/// Savings planner balance and goals (shared/src/savings.ts).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GameSavings {
    pub currency: i64,
    pub tickets: i64,
    pub taken_at: i64,
    /// Share of free income collected, 0–1. Defaults to 1.
    #[serde(default = "yes")]
    pub participation: f64,
    #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
    pub pull_cost: Option<i64>,
    #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
    pub per_day: Option<f64>,
    #[serde(default)]
    pub goals: Vec<SavingsGoal>,
    #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
    pub monthly_pass: Option<bool>,
    #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
    pub monthly_pass_ends: Option<i64>,
    #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
    pub battle_pass: Option<bool>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PityFiveStar {
    pub id: String,
    pub at: i64,
    pub pity: i64,
    pub outcome: PityOutcome,
    #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PityTrack {
    pub count: i64,
    #[serde(default)]
    pub guaranteed: bool,
    #[serde(default)]
    pub log: Vec<PityFiveStar>,
}

/// Pity tracker (shared/src/pity.ts): pulls since the last 5★ per banner type.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GamePity {
    pub tracks: JsMap<PityTrack>,
}

synced!(
    /// One account of one game.
    pub struct Game {
        pub id: String,
        pub name: String,
        #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
        pub preset_key: Option<String>,
        #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
        pub account_label: Option<String>,
        pub short: String,
        pub color: String,
        #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
        pub color2: Option<String>,
        #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
        pub color3: Option<String>,
        pub icon: String,
        /// Always an embedded raster data URL, never a web address.
        #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
        pub image: Option<String>,
        pub platform: Platform,
        #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
        pub server: Option<String>,
        /// IANA zone of the game server.
        pub tz: String,
        pub daily_reset_hour: i64,
        /// ISO weekday, 1 = Monday.
        pub weekly_reset_day: i64,
        pub monthly_reset_day: i64,
        pub paused: bool,
        pub sort: f64,
        #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
        pub notes: Option<String>,
        #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
        pub process_names: Option<Vec<String>>,
        #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
        pub title_font: Option<String>,
        #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
        pub card_layout: Option<Vec<GameLayoutItem>>,
        #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
        pub savings: Option<GameSavings>,
        #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
        pub pity: Option<GamePity>,
        #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
        pub codes: Option<Vec<GameCode>>,
    }
);

synced!(
    /// An energy bar or counter. `regen_minutes` 0 does not regenerate.
    pub struct Resource {
        pub id: String,
        pub game_id: String,
        pub name: String,
        pub cap: f64,
        pub regen_minutes: f64,
        /// Overflow reserve (HSR Reserve Trailblaze Power); 0 = none.
        pub reserve_cap: f64,
        /// Default: 2 × `regen_minutes`.
        #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
        pub reserve_regen_minutes: Option<f64>,
        pub sort: f64,
        #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
        pub kind: Option<ResourceKind>,
        #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
        pub reserve_label: Option<String>,
    }
);

/// "This resource had `value` points at `taken_at`". Unlike other rows its
/// `updatedAt` is optional.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<i64>,
    #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
    pub hlc: Option<Hlc>,
    #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
    pub device_id: Option<String>,
    #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
    pub deleted: Option<bool>,
    pub id: String,
    pub resource_id: String,
    pub value: f64,
    pub taken_at: i64,
    #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
    pub reserve: Option<f64>,
    #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
    pub provenance: Option<ObservationProvenance>,
}

synced!(
    pub struct Task {
        pub id: String,
        pub game_id: String,
        pub name: String,
        pub cadence: Cadence,
        /// For `custom`: period length in days.
        pub interval_days: f64,
        /// For `custom`: epoch ms anchoring period boundaries.
        pub anchor_at: i64,
        pub sort: f64,
        #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
        pub mode: Option<TaskMode>,
        #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
        pub timer_duration_minutes: Option<f64>,
        #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
        pub timer_step_minutes: Option<f64>,
        /// `Some(None)` is an idle timer written as `null`.
        #[serde(
            default,
            deserialize_with = "present_nullable",
            skip_serializing_if = "Option::is_none"
        )]
        pub timer_ends_at: Option<Option<i64>>,
        #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
        pub count_target: Option<f64>,
        #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
        pub timeline_linked: Option<bool>,
        #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
        pub timeline_match: Option<String>,
        #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
        pub preset_task_key: Option<String>,
        #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
        pub core: Option<bool>,
    }
);

synced!(
    /// A task's state in one period; `id` is `${taskId}|${periodKey}`.
    pub struct Completion {
        pub id: String,
        pub task_id: String,
        pub period_key: String,
        pub done: bool,
        #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
        pub count_done: Option<f64>,
        #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
        pub provenance: Option<ObservationProvenance>,
    }
);

synced!(
    pub struct GameEvent {
        pub id: String,
        pub game_id: String,
        pub name: String,
        #[serde(rename = "type")]
        pub kind: EventType,
        #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
        pub category: Option<EventCategory>,
        #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
        pub banner_kind: Option<BannerKind>,
        /// Retired manual timeline position, kept so older backups load.
        #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
        pub sort: Option<f64>,
        pub start: i64,
        pub end: i64,
        pub daily_touch: bool,
        #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
        pub reward: Option<i64>,
        pub notify: bool,
        #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
        pub done: Option<bool>,
        #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
        pub pinned: Option<bool>,
        #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
        pub parts: Option<i64>,
        #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
        pub parts_done: Option<i64>,
        pub notes: String,
        #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
        pub source_key: Option<String>,
        /// Fingerprint of what the bundled feed last wrote; absent on rows it does not own.
        #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
        pub seed_hash: Option<String>,
    }
);

synced!(
    /// One-tap spend button, e.g. "Domain" −20.
    pub struct QuickChip {
        pub id: String,
        pub game_id: String,
        pub label: String,
        pub delta: f64,
        pub sort: f64,
    }
);

synced!(
    pub struct AlertRule {
        pub id: String,
        /// `None` is the global default.
        #[serde(deserialize_with = "nullable")]
        pub game_id: Option<String>,
        #[serde(rename = "type")]
        pub kind: AlertType,
        pub threshold_minutes: f64,
        pub enabled: bool,
    }
);

synced!(
    pub struct Reminder {
        pub id: String,
        #[serde(deserialize_with = "nullable")]
        pub game_id: Option<String>,
        pub message: String,
        pub at: i64,
        #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
        pub repeat_days: Option<i64>,
        #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
        pub style: Option<NotificationStyle>,
    }
);

synced!(
    /// Progress on a quest (`${gameId}|${questId}`) or one part (`…|${partId}`).
    pub struct QuestMark {
        pub id: String,
        pub game_id: String,
        pub quest_id: String,
        #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
        pub part_id: Option<String>,
        pub state: QuestState,
    }
);

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct QuestPart {
    pub id: String,
    pub title: String,
}

synced!(
    /// A quest line the player added.
    pub struct CustomQuest {
        pub id: String,
        pub game_id: String,
        pub title: String,
        pub kind: QuestKind,
        #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
        pub series: Option<String>,
        #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
        pub characters: Option<Vec<String>>,
        #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
        pub parts: Option<Vec<QuestPart>>,
        #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
        pub notes: Option<String>,
        #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
        pub parent_ref: Option<String>,
        #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
        pub node_kind: Option<NodeKind>,
        #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
        pub parent_title: Option<String>,
    }
);

synced!(
    pub struct Note {
        pub id: String,
        #[serde(deserialize_with = "nullable")]
        pub game_id: Option<String>,
        pub title: String,
        pub body: String,
        #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
        pub color: Option<NoteColor>,
        #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
        pub pinned: Option<bool>,
        /// Higher first.
        pub sort: f64,
        #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
        pub attach_ref: Option<String>,
    }
);

/// `[state, wall, counter, device]`: state 0 cleared, 1 done, 2 skipped, 3 partial.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AchievementEntry(pub u8, pub i64, pub i64, pub String);

impl AchievementEntry {
    pub fn clock(&self) -> Hlc {
        Hlc::new(self.1, self.2, self.3.clone())
    }
}

synced!(
    /// Every achievement mark of one account, merged key by key.
    pub struct AchievementLedger {
        /// `ach:${gameId}`.
        pub id: String,
        pub game_id: String,
        pub e: JsMap<AchievementEntry>,
    }
);

/// A weekly stretch when alarms arrive silently.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AlarmFreeWindow {
    pub id: String,
    pub label: String,
    /// Minutes from midnight; an end before the start runs past midnight.
    pub start: i64,
    pub end: i64,
    /// ISO weekdays the window starts on.
    pub days: Vec<i64>,
}

synced!(
    /// Device-wide settings, merged one field at a time.
    pub struct Settings {
        #[serde(deserialize_with = "nullable")]
        pub quiet_start: Option<i64>,
        #[serde(deserialize_with = "nullable")]
        pub quiet_end: Option<i64>,
        #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
        pub quiet_hours_chosen: Option<bool>,
        pub local_tz: String,
        pub sleep_hours: f64,
        #[serde(
            default,
            deserialize_with = "present_nullable",
            skip_serializing_if = "Option::is_none"
        )]
        pub digest_at: Option<Option<i64>>,
        #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
        pub notification_styles: Option<IndexMap<NotificationKind, NotificationStyle>>,
        #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
        pub alarm_tone: Option<AlarmTone>,
        #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
        pub alarm_free_windows: Option<Vec<AlarmFreeWindow>>,
        #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
        pub seed_imported_version: Option<String>,
        #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
        pub remote_feed_version: Option<RemoteFeedVersion>,
        #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
        pub catch_up_seen: Option<JsMap<Vec<String>>>,
        #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
        pub field_hlc: Option<JsMap<Hlc>>,
        #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
        pub field_updated_at: Option<JsMap<i64>>,
    }
);

/// The whole synced document.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppState {
    #[serde(default = "schema_version")]
    pub schema_version: i64,
    pub games: Vec<Game>,
    pub resources: Vec<Resource>,
    pub snapshots: Vec<Snapshot>,
    pub tasks: Vec<Task>,
    pub completions: Vec<Completion>,
    pub events: Vec<GameEvent>,
    pub chips: Vec<QuickChip>,
    pub alert_rules: Vec<AlertRule>,
    pub reminders: Vec<Reminder>,
    #[serde(default)]
    pub quest_marks: Vec<QuestMark>,
    #[serde(default)]
    pub custom_quests: Vec<CustomQuest>,
    #[serde(default)]
    pub notes: Vec<Note>,
    #[serde(default)]
    pub achievement_ledgers: Vec<AchievementLedger>,
    pub settings: Settings,
}

impl Settings {
    /// `DEFAULT_SETTINGS` with a home zone.
    pub fn new(local_tz: impl Into<String>) -> Self {
        const UNKNOWN_DEVICE: &str = "Unknown device";
        Self {
            updated_at: 0,
            hlc: Some(Hlc::new(0, 0, UNKNOWN_DEVICE)),
            device_id: Some(UNKNOWN_DEVICE.into()),
            deleted: None,
            quiet_start: None,
            quiet_end: None,
            quiet_hours_chosen: None,
            local_tz: local_tz.into(),
            sleep_hours: 8.0,
            digest_at: None,
            notification_styles: None,
            alarm_tone: None,
            alarm_free_windows: None,
            seed_imported_version: None,
            remote_feed_version: None,
            catch_up_seen: None,
            field_hlc: None,
            field_updated_at: Some(JsMap::new()),
        }
    }
}

impl AppState {
    /// `emptyState()` with an explicit home zone (JS detects the device's).
    pub fn empty(local_tz: impl Into<String>) -> Self {
        Self {
            schema_version: CURRENT_SCHEMA_VERSION,
            games: Vec::new(),
            resources: Vec::new(),
            snapshots: Vec::new(),
            tasks: Vec::new(),
            completions: Vec::new(),
            events: Vec::new(),
            chips: Vec::new(),
            alert_rules: Vec::new(),
            reminders: Vec::new(),
            quest_marks: Vec::new(),
            custom_quests: Vec::new(),
            notes: Vec::new(),
            achievement_ledgers: Vec::new(),
            settings: Settings::new(local_tz),
        }
    }
}
