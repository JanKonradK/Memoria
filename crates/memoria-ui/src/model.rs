//! The view model: a read-only snapshot of what the screens show.
//!
//! A shell builds a [`Snapshot`] from its backend (`memoria-core` derives the
//! plan, `memoria-host` / `memoria-sync` report devices and connectors) and
//! hands it to [`crate::MemoriaApp`]. The UI never derives a deadline itself;
//! it only applies the optimistic edits in [`Snapshot::apply`] so a press
//! answers at once while the backend confirms.

use serde::{Deserialize, Serialize};

use crate::format::Millis;

/// Everything the five tabs show, at one moment.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Snapshot {
    /// The moment this snapshot describes; every countdown is measured from it.
    pub now: Millis,
    /// The player's home offset from UTC, for clocks and day boundaries.
    pub utc_offset_minutes: i32,
    pub games: Vec<GameView>,
    /// Today's plan, already ordered and grouped by the backend.
    pub plan: Vec<StepGroup>,
    pub tasks: Vec<TaskView>,
    pub events: Vec<EventView>,
    pub backlog: Vec<BacklogItem>,
    pub codes: Vec<CodeView>,
    pub sync: SyncView,
    pub reminders: ReminderView,
    pub backup: BackupView,
    pub connectors: Vec<ConnectorView>,
}

/// A tracked game (one account of it).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct GameView {
    pub id: String,
    pub name: String,
    /// `HSR`: the name where a row is narrow.
    pub short: String,
    /// Identity colours, `#rrggbb`: the avatar's two halves and every game tint.
    pub color: String,
    pub accent: String,
    pub server: Option<String>,
    /// Tells two accounts of one game apart.
    pub account: Option<String>,
    pub paused: bool,
    pub energy: Vec<EnergyView>,
    /// The next daily reset.
    pub next_reset: Option<Millis>,
}

impl GameView {
    /// The game's main bar, the one its rows read.
    pub fn primary_energy(&self) -> Option<&EnergyView> {
        self.energy.first()
    }

    /// `HS`: up to two initials for the avatar.
    pub fn initials(&self) -> String {
        let source = if self.short.is_empty() { &self.name } else { &self.short };
        source
            .chars()
            .filter(|c| c.is_alphanumeric())
            .take(2)
            .collect::<String>()
            .to_uppercase()
    }

    /// The short name where it differs, else the name.
    pub fn short_name(&self) -> &str {
        if self.short.is_empty() { &self.name } else { &self.short }
    }
}

/// A regenerating bar: Trailblaze Power, Original Resin, Sanity.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct EnergyView {
    /// The resource id intents name.
    pub id: String,
    pub name: String,
    /// `None` until a first reading.
    pub value: Option<u32>,
    pub cap: u32,
    /// When it caps at the current rate.
    pub full_at: Option<Millis>,
    /// What banks the overflow: Reserve, Condensed Resin.
    pub banks: Vec<BankView>,
}

impl EnergyView {
    pub fn fraction(&self) -> f64 {
        match self.value {
            Some(value) if self.cap > 0 => (f64::from(value) / f64::from(self.cap)).min(1.0),
            _ => 0.0,
        }
    }

    pub fn is_full(&self) -> bool {
        self.value.is_some_and(|value| value >= self.cap)
    }
}

/// A bar's second row, under its pill.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct BankView {
    pub label: String,
    pub value: Option<u32>,
    pub cap: u32,
}

impl BankView {
    pub fn fraction(&self) -> f64 {
        match self.value {
            Some(value) if self.cap > 0 => (f64::from(value) / f64::from(self.cap)).min(1.0),
            _ => 0.0,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Cadence {
    #[default]
    Daily,
    Weekly,
    Monthly,
    Custom,
}

impl Cadence {
    pub fn label(self) -> &'static str {
        match self {
            Cadence::Daily => "Daily",
            Cadence::Weekly => "Weekly",
            Cadence::Monthly => "Monthly",
            Cadence::Custom => "Routine",
        }
    }
}

/// A checklist item: a daily, a weekly, a routine.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct TaskView {
    pub id: String,
    pub game_id: String,
    pub name: String,
    pub cadence: Cadence,
    pub done: bool,
    pub resets_at: Option<Millis>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum EventKind {
    #[default]
    Event,
    Banner,
    Cycle,
    Patch,
    Maintenance,
}

impl EventKind {
    pub fn as_str(self) -> &'static str {
        match self {
            EventKind::Event => "event",
            EventKind::Banner => "banner",
            EventKind::Cycle => "cycle",
            EventKind::Patch => "patch",
            EventKind::Maintenance => "maintenance",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            EventKind::Event => "Event",
            EventKind::Banner => "Banner",
            EventKind::Cycle => "Cycle",
            EventKind::Patch => "Patch",
            EventKind::Maintenance => "Maintenance",
        }
    }
}

/// A timed thing in a game: an event, a banner, a cycle.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct EventView {
    pub id: String,
    pub game_id: String,
    pub name: String,
    pub kind: EventKind,
    pub start: Millis,
    /// The end as shown: an overnight end already counts as the day before.
    pub end: Millis,
    pub done: bool,
    /// What is left to claim, when known: `1,600 Stellar Jade`.
    pub reward: Option<String>,
}

/// Where an event stands at a moment.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum EventPhase {
    Upcoming,
    /// Live, and ends within [`ENDING_SOON`].
    EndingSoon,
    Active,
    Ended,
}

/// Live events ending within this read as ending soon.
pub const ENDING_SOON: Millis = 3 * crate::format::DAY;

impl EventView {
    pub fn phase(&self, now: Millis) -> EventPhase {
        if now >= self.end {
            EventPhase::Ended
        } else if now < self.start {
            EventPhase::Upcoming
        } else if self.end - now <= ENDING_SOON {
            EventPhase::EndingSoon
        } else {
            EventPhase::Active
        }
    }
}

/// How much of the plan a step belongs to, for Today's pace.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum StepPriority {
    /// Lost if skipped: capping bars, ending events. Shown at every pace.
    Essential,
    #[default]
    Normal,
    /// Nice to have. Full pace only.
    Extra,
}

/// What a step is about; the live figures are looked up by id so an edit shows everywhere.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum StepKind {
    /// Done once the reading is at or below `clear_at`: low enough not to cap before the backend's horizon.
    Energy {
        resource_id: String,
        clear_at: u32,
    },
    Task {
        task_id: String,
    },
    Event {
        event_id: String,
    },
}

impl StepKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            StepKind::Energy { .. } => "energy",
            StepKind::Task { .. } => "task",
            StepKind::Event { .. } => "event",
        }
    }
}

/// One row of Today's Steps.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StepView {
    pub key: String,
    pub game_id: String,
    pub kind: StepKind,
    /// `Trailblaze Power`, `Daily training`.
    pub what: String,
    /// `caps`, `resets`, `ends`: the word beside its time.
    pub why: String,
    /// The deadline the countdown runs to.
    pub at: Millis,
    pub priority: StepPriority,
    /// A rough cost, for Today's time budget.
    pub minutes: u16,
}

/// A run of steps under one heading: `Within the hour`, `Reset 04:00`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StepGroup {
    pub key: String,
    pub title: String,
    pub sub: Option<String>,
    /// Hour/evening/later headings are read by screen readers but not drawn.
    pub quiet: bool,
    pub steps: Vec<StepView>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum BacklogKind {
    #[default]
    Story,
    Quest,
    Achievement,
    Event,
}

impl BacklogKind {
    pub fn as_str(self) -> &'static str {
        match self {
            BacklogKind::Story => "story",
            BacklogKind::Quest => "quest",
            BacklogKind::Achievement => "achievement",
            BacklogKind::Event => "event",
        }
    }
}

/// A Backlog row: a story chapter, a quest, an achievement. Rows with a parent nest under it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct BacklogItem {
    pub id: String,
    pub game_id: String,
    pub kind: BacklogKind,
    pub title: String,
    pub parent: Option<String>,
    pub done: bool,
    /// `(done, total)` for an item made of parts.
    pub progress: Option<(u32, u32)>,
    pub ends: Option<Millis>,
}

/// A redemption code.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct CodeView {
    pub code: String,
    pub game_id: String,
    pub reward: String,
    pub claimed: bool,
    pub expires: Option<Millis>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum LanStatus {
    #[default]
    Off,
    Searching,
    Connected,
}

impl LanStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            LanStatus::Off => "off",
            LanStatus::Searching => "searching",
            LanStatus::Connected => "connected",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct DeviceView {
    pub id: String,
    pub name: String,
    /// `Windows`, `Android`, `iOS`.
    pub platform: String,
    pub online: bool,
    pub last_seen: Option<Millis>,
}

/// This device and the ones it syncs with.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SyncView {
    pub device_name: String,
    pub lan: LanStatus,
    /// Shown while pairing is open.
    pub pairing_code: Option<String>,
    /// An SVG the host renders for the pairing code; drawn as is.
    pub pairing_qr_svg: Option<String>,
    pub devices: Vec<DeviceView>,
    pub relay_enabled: bool,
    pub last_synced: Option<Millis>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct QuietHours {
    /// Minutes since local midnight.
    pub start: u32,
    pub end: u32,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ReminderView {
    pub enabled: bool,
    /// How long before a deadline a reminder fires.
    pub lead_minutes: u16,
    pub quiet_enabled: bool,
    pub quiet: QuietHours,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct BackupView {
    pub last_export: Option<Millis>,
    pub auto: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ConnectorId {
    #[default]
    Hoyolab,
    Skport,
    OcrSnip,
    BrowserConnect,
}

impl ConnectorId {
    pub const ALL: [ConnectorId; 4] = [
        ConnectorId::Hoyolab,
        ConnectorId::Skport,
        ConnectorId::OcrSnip,
        ConnectorId::BrowserConnect,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            ConnectorId::Hoyolab => "hoyolab",
            ConnectorId::Skport => "skport",
            ConnectorId::OcrSnip => "ocr-snip",
            ConnectorId::BrowserConnect => "browser-connect",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            ConnectorId::Hoyolab => "HoYoLAB",
            ConnectorId::Skport => "SKPORT",
            ConnectorId::OcrSnip => "OCR Snip",
            ConnectorId::BrowserConnect => "Browser Connect",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ConnectorStatus {
    Connected,
    SignedOut,
    #[default]
    Off,
    /// Not offered on this platform (OCR Snip on a phone, say).
    Unavailable,
}

impl ConnectorStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            ConnectorStatus::Connected => "connected",
            ConnectorStatus::SignedOut => "signed-out",
            ConnectorStatus::Off => "off",
            ConnectorStatus::Unavailable => "unavailable",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            ConnectorStatus::Connected => "Connected",
            ConnectorStatus::SignedOut => "Signed out",
            ConnectorStatus::Off => "Off",
            ConnectorStatus::Unavailable => "Not on this device",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ConnectorView {
    pub id: ConnectorId,
    pub status: ConnectorStatus,
    /// The signed-in account, or what it reads.
    pub detail: Option<String>,
    pub last_read: Option<Millis>,
}

/// A change the player asked for. The UI applies it optimistically, then hands
/// it to [`crate::MemoriaActions::dispatch`] for the backend to make real.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Intent {
    /// A typed reading.
    SetEnergy {
        resource_id: String,
        value: u32,
    },
    /// `+20`, or a negative delta for what was spent.
    AdjustEnergy {
        resource_id: String,
        delta: i32,
    },
    /// The bar is full.
    FillEnergy {
        resource_id: String,
    },
    ToggleTask {
        task_id: String,
    },
    ToggleEvent {
        event_id: String,
    },
    ToggleBacklogItem {
        item_id: String,
    },
    ClaimCode {
        code: String,
    },
    SetReminders {
        enabled: bool,
    },
    SetReminderLead {
        minutes: u16,
    },
    SetQuietHours {
        enabled: bool,
        quiet: QuietHours,
    },
    StartPairing,
    ForgetDevice {
        device_id: String,
    },
    SetRelay {
        enabled: bool,
    },
    ExportBackup,
    ImportBackup,
    SetConnector {
        id: ConnectorId,
        connect: bool,
    },
}

impl Snapshot {
    pub fn game(&self, id: &str) -> Option<&GameView> {
        self.games.iter().find(|game| game.id == id)
    }

    /// The bar a resource id names, with its game.
    pub fn energy(&self, resource_id: &str) -> Option<(&GameView, &EnergyView)> {
        self.games.iter().find_map(|game| {
            game.energy
                .iter()
                .find(|bar| bar.id == resource_id)
                .map(|bar| (game, bar))
        })
    }

    fn energy_mut(&mut self, resource_id: &str) -> Option<&mut EnergyView> {
        self.games
            .iter_mut()
            .flat_map(|game| game.energy.iter_mut())
            .find(|bar| bar.id == resource_id)
    }

    pub fn task(&self, id: &str) -> Option<&TaskView> {
        self.tasks.iter().find(|task| task.id == id)
    }

    pub fn event(&self, id: &str) -> Option<&EventView> {
        self.events.iter().find(|event| event.id == id)
    }

    /// Whether a step is finished, from the live figures its kind names.
    pub fn step_done(&self, step: &StepView) -> bool {
        match &step.kind {
            StepKind::Energy { resource_id, clear_at } => self
                .energy(resource_id)
                .is_some_and(|(_, bar)| bar.value.is_some_and(|value| value <= *clear_at)),
            StepKind::Task { task_id } => self.task(task_id).is_some_and(|task| task.done),
            StepKind::Event { event_id } => self.event(event_id).is_some_and(|event| event.done),
        }
    }

    /// Every step in plan order.
    pub fn steps(&self) -> impl Iterator<Item = &StepView> {
        self.plan.iter().flat_map(|group| group.steps.iter())
    }

    /// `(done, total)` across the whole plan.
    pub fn plan_progress(&self) -> (usize, usize) {
        let total = self.steps().count();
        let done = self.steps().filter(|step| self.step_done(step)).count();
        (done, total)
    }

    /// The optimistic half of an intent: what the screens can show before the
    /// backend answers. Returns whether anything changed; intents only the
    /// host can carry out (pairing, backups, connectors) change nothing here.
    pub fn apply(&mut self, intent: &Intent) -> bool {
        match intent {
            Intent::SetEnergy { resource_id, value } => self.energy_mut(resource_id).is_some_and(|bar| {
                bar.value = Some((*value).min(bar.cap));
                true
            }),
            Intent::AdjustEnergy { resource_id, delta } => self.energy_mut(resource_id).is_some_and(|bar| {
                let current = i64::from(bar.value.unwrap_or(0));
                bar.value = Some((current + i64::from(*delta)).clamp(0, i64::from(bar.cap)) as u32);
                true
            }),
            Intent::FillEnergy { resource_id } => self.energy_mut(resource_id).is_some_and(|bar| {
                bar.value = Some(bar.cap);
                true
            }),
            Intent::ToggleTask { task_id } => {
                self.tasks
                    .iter_mut()
                    .find(|task| &task.id == task_id)
                    .is_some_and(|task| {
                        task.done = !task.done;
                        true
                    })
            }
            Intent::ToggleEvent { event_id } => {
                self.events
                    .iter_mut()
                    .find(|event| &event.id == event_id)
                    .is_some_and(|event| {
                        event.done = !event.done;
                        true
                    })
            }
            Intent::ToggleBacklogItem { item_id } => {
                let Some(item) = self.backlog.iter_mut().find(|item| &item.id == item_id) else {
                    return false;
                };
                item.done = !item.done;
                if let Some((done, total)) = item.progress.as_mut() {
                    *done = if item.done { *total } else { 0 };
                }
                true
            }
            Intent::ClaimCode { code } => self
                .codes
                .iter_mut()
                .find(|item| &item.code == code)
                .is_some_and(|item| {
                    item.claimed = true;
                    true
                }),
            Intent::SetReminders { enabled } => {
                self.reminders.enabled = *enabled;
                true
            }
            Intent::SetReminderLead { minutes } => {
                self.reminders.lead_minutes = *minutes;
                true
            }
            Intent::SetQuietHours { enabled, quiet } => {
                self.reminders.quiet_enabled = *enabled;
                self.reminders.quiet = *quiet;
                true
            }
            Intent::SetRelay { enabled } => {
                self.sync.relay_enabled = *enabled;
                true
            }
            Intent::ForgetDevice { device_id } => {
                let before = self.sync.devices.len();
                self.sync.devices.retain(|device| &device.id != device_id);
                self.sync.devices.len() != before
            }
            Intent::StartPairing | Intent::ExportBackup | Intent::ImportBackup | Intent::SetConnector { .. } => false,
        }
    }
}
