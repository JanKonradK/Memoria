//! Hybrid logical clocks (`shared/src/hlc.ts`).
//!
//! Every synced row carries an `Hlc`; merges keep the row with the greater one.
//! Clocks order by wall time, then counter, then device name in UTF-16
//! code-unit order — JS `<`, not Rust's `str` order, so a device named with an
//! emoji sorts the same on every peer.

use std::cmp::Ordering;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::js::{MAX_SAFE_INTEGER, code_unit_cmp, is_safe_integer, js_max, js_min, js_round, utf16_len};

/// The document schema every peer must speak before syncing (`CURRENT_SCHEMA_VERSION`).
pub const SYNC_PROTOCOL_VERSION: u32 = 14;
/// The device name of clocks synthesized from a legacy `updatedAt`.
pub const UNKNOWN_DEVICE: &str = "Unknown device";
/// The largest wall or counter value a clock may hold (`HlcSchema`).
pub const MAX_CLOCK: u64 = 9_007_199_254_740_990;
const MAX_DEVICE_LEN: usize = 160;

/// One clock reading: `{ wall, counter, device }`, as stored in the document.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Hlc {
    pub wall: u64,
    pub counter: u64,
    pub device: String,
}

impl Hlc {
    /// Parse a stored clock, accepting exactly what `HlcSchema` accepts.
    pub fn from_value(value: &Value) -> Option<Hlc> {
        let record = value.as_object()?;
        let wall = clock_part(record.get("wall")?)?;
        let counter = clock_part(record.get("counter")?)?;
        let device = record.get("device")?.as_str()?;
        let length = utf16_len(device);
        (1..=MAX_DEVICE_LEN).contains(&length).then(|| Hlc {
            wall,
            counter,
            device: device.to_owned(),
        })
    }

    /// The stored form, `{ "wall": …, "counter": …, "device": … }`.
    pub fn to_value(&self) -> Value {
        serde_json::json!({ "wall": self.wall, "counter": self.counter, "device": self.device })
    }

    /// An achievement entry's clock: entries are `[state, wall, counter, device]`.
    pub fn from_entry(entry: &Value) -> Option<Hlc> {
        let items = entry.as_array().filter(|items| items.len() == 4)?;
        Some(Hlc {
            wall: clock_part(&items[1])?,
            counter: clock_part(&items[2])?,
            device: items[3].as_str()?.to_owned(),
        })
    }
}

impl Ord for Hlc {
    fn cmp(&self, other: &Self) -> Ordering {
        compare_hlc(self, other)
    }
}

impl PartialOrd for Hlc {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// A wall or counter: a whole number in `0..=MAX_CLOCK`. `14.0` counts, as in JS.
fn clock_part(value: &Value) -> Option<u64> {
    if let Some(whole) = value.as_u64() {
        return (whole <= MAX_CLOCK).then_some(whole);
    }
    let x = value.as_f64()?;
    (x.trunc() == x && (0.0..=MAX_CLOCK as f64).contains(&x)).then_some(x as u64)
}

/// `compareHlc`: wall, then counter, then device by UTF-16 code units.
pub fn compare_hlc(a: &Hlc, b: &Hlc) -> Ordering {
    a.wall
        .cmp(&b.wall)
        .then(a.counter.cmp(&b.counter))
        .then_with(|| code_unit_cmp(&a.device, &b.device))
}

/// `legacyHlc`: the clock a row without one is ordered by.
pub fn legacy_hlc(at: f64) -> Hlc {
    let wall = if at.is_finite() {
        js_max(0.0, js_min(MAX_SAFE_INTEGER - 1.0, js_round(at)))
    } else {
        0.0
    };
    Hlc {
        wall: wall as u64,
        counter: 0,
        device: UNKNOWN_DEVICE.to_owned(),
    }
}

/// `recordHlc`: a row's own clock, else one made from `updatedAt` (or a snapshot's `takenAt`).
///
/// A row whose `hlc` does not parse is treated as having none. JS would compare
/// the malformed value as-is; normalized documents never carry one.
pub fn record_hlc(row: &Value) -> Hlc {
    if let Some(clock) = row.get("hlc").and_then(Hlc::from_value) {
        return clock;
    }
    let at = row
        .get("updatedAt")
        .or_else(|| row.get("takenAt"))
        .and_then(Value::as_f64);
    legacy_hlc(at.unwrap_or(f64::NAN))
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum HlcError {
    #[error("The change clock is full. Export a backup.")]
    ClockFull,
}

/// `tickHlc`: receive every observed clock first, then tick past them.
///
/// There is no wall-clock bound: a device whose clock runs slow still writes,
/// ordered after everything it has seen.
pub fn tick_hlc(device: &str, at: f64, observed: &[Hlc]) -> Result<Hlc, HlcError> {
    let mut wall = js_max(0.0, js_round(at));
    for clock in observed {
        wall = js_max(wall, clock.wall as f64);
    }
    let mut counter = -1.0_f64;
    for clock in observed.iter().filter(|clock| clock.wall as f64 == wall) {
        counter = counter.max(clock.counter as f64);
    }
    counter += 1.0;
    if !is_safe_integer(wall) || !is_safe_integer(counter) || counter >= MAX_SAFE_INTEGER - 1.0 {
        return Err(HlcError::ClockFull);
    }
    Ok(Hlc {
        wall: wall as u64,
        counter: counter as u64,
        device: device.to_owned(),
    })
}

/// Merge a peer's clock into ours and tick: the clock of the next local write.
pub fn receive_hlc(local: &Hlc, remote: &Hlc, device: &str, at: f64) -> Result<Hlc, HlcError> {
    tick_hlc(device, at, &[local.clone(), remote.clone()])
}

/// The newest clock among a ledger's entries (`newestEntryClock`).
pub fn newest_entry_clock(entries: &serde_json::Map<String, Value>) -> Option<Hlc> {
    entries.values().filter_map(Hlc::from_entry).max_by(compare_hlc)
}

/// The collections whose rows carry a clock (`RECORD_COLLECTIONS`).
pub const RECORD_COLLECTIONS: [&str; 13] = [
    "games",
    "resources",
    "snapshots",
    "tasks",
    "completions",
    "events",
    "chips",
    "alertRules",
    "reminders",
    "questMarks",
    "customQuests",
    "notes",
    "achievementLedgers",
];

/// Every clock in a document (`stateClocks`): the next local tick must pass all of them.
pub fn state_clocks(state: &Value) -> Vec<Hlc> {
    let mut clocks = Vec::new();
    let settings = state.get("settings").cloned().unwrap_or(Value::Null);
    clocks.push(record_hlc(&settings));
    if let Some(fields) = settings.get("fieldHlc").and_then(Value::as_object) {
        clocks.extend(fields.values().filter_map(Hlc::from_value));
    }
    for collection in RECORD_COLLECTIONS {
        // Older documents and partial states may lack a newer collection.
        if let Some(rows) = state.get(collection).and_then(Value::as_array) {
            clocks.extend(rows.iter().map(record_hlc));
        }
    }
    for ledger in state
        .get("achievementLedgers")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        if let Some(newest) = ledger.get("e").and_then(Value::as_object).and_then(newest_entry_clock) {
            clocks.push(newest);
        }
    }
    clocks
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("Update Memoria on all devices before syncing or importing this backup. No data was changed.")]
pub struct SyncProtocolError;

/// `assertSyncProtocol`: check the raw document before normalization can migrate it.
pub fn assert_sync_protocol(raw: &Value) -> Result<(), SyncProtocolError> {
    let version = raw
        .as_object()
        .and_then(|record| record.get("schemaVersion"))
        .and_then(Value::as_f64);
    if version == Some(f64::from(SYNC_PROTOCOL_VERSION)) {
        Ok(())
    } else {
        Err(SyncProtocolError)
    }
}
