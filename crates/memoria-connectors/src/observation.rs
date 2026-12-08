//! What a connector read, in Memoria's terms: a game-neutral observation the core applies to a game.
//!
//! The mappers in [`crate::hoyolab_map`] and [`crate::skport_map`] build these from the `raw` answer
//! of a [`crate::account::ReadResult`]; nothing here talks to the network.

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Which account service a reading came from; stored as the snapshot's provenance provider.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ConnectorProvider {
    Hoyolab,
    Skport,
}

/// A game a connector reads, by its Memoria preset key.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ConnectorPreset {
    Genshin,
    Hsr,
    Zzz,
    Endfield,
}

impl ConnectorPreset {
    pub const ALL: [Self; 4] = [Self::Genshin, Self::Hsr, Self::Zzz, Self::Endfield];

    pub const fn key(self) -> &'static str {
        match self {
            Self::Genshin => "genshin",
            Self::Hsr => "hsr",
            Self::Zzz => "zzz",
            Self::Endfield => "endfield",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|preset| preset.key() == key)
    }

    pub const fn provider(self) -> ConnectorProvider {
        match self {
            Self::Endfield => ConnectorProvider::Skport,
            Self::Genshin | Self::Hsr | Self::Zzz => ConnectorProvider::Hoyolab,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EnergyObservation {
    /// The game's main regenerating bar. Matched to the first regen resource.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub primary: bool,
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

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskObservation {
    pub preset_task_key: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub done: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub count_done: Option<f64>,
    /// Epoch ms when a dispatch timer runs out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timer_ends_at: Option<u64>,
}

impl TaskObservation {
    pub fn check(key: &str, done: bool) -> Self {
        Self {
            preset_task_key: key.into(),
            done: Some(done),
            count_done: None,
            timer_ends_at: None,
        }
    }

    pub fn count(key: &str, count_done: f64) -> Self {
        Self {
            preset_task_key: key.into(),
            done: None,
            count_done: Some(count_done),
            timer_ends_at: None,
        }
    }

    pub fn timer(key: &str, ends_at: u64, done: bool) -> Self {
        Self {
            preset_task_key: key.into(),
            done: Some(done),
            count_done: None,
            timer_ends_at: Some(ends_at),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EventProgress {
    Partial,
    Done,
}

/// Progress on a timeline endgame cycle, read from the account's records.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EventObservation {
    /// Cycle event prefix or name to match on the timeline, e.g. `Spiral Abyss`.
    pub event_name: String,
    pub progress: EventProgress,
    /// A short summary for confirmations, e.g. `Spiral Abyss 36/36★`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

impl EventObservation {
    pub fn new(event_name: &str, done: bool, detail: String) -> Self {
        let progress = if done {
            EventProgress::Done
        } else {
            EventProgress::Partial
        };
        Self {
            event_name: event_name.into(),
            progress,
            detail: Some(detail),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectorObservation {
    pub preset_key: ConnectorPreset,
    pub observed_at: u64,
    pub provider: ConnectorProvider,
    pub energies: Vec<EnergyObservation>,
    pub tasks: Vec<TaskObservation>,
    /// Endgame cycles with progress; None when the answer carried none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub events: Option<Vec<EventObservation>>,
    /// Short lines describing what was read, for a confirmation sheet.
    pub summary: Vec<String>,
}

impl ConnectorObservation {
    pub fn new(preset: ConnectorPreset, observed_at: u64) -> Self {
        Self {
            preset_key: preset,
            observed_at,
            provider: preset.provider(),
            energies: Vec::new(),
            tasks: Vec::new(),
            events: None,
            summary: Vec::new(),
        }
    }

    pub(crate) fn push_event(&mut self, event: EventObservation) {
        self.summary
            .push(event.detail.clone().unwrap_or_else(|| event.event_name.clone()));
        self.events.get_or_insert_with(Vec::new).push(event);
    }

    /// The game's main bar; nothing when the answer had no value. A cap of 0 is left out.
    pub(crate) fn primary_energy(
        &mut self,
        name: &str,
        value: Option<f64>,
        cap: Option<f64>,
        recovery_seconds: Option<f64>,
        reserve: Option<f64>,
    ) {
        let Some(value) = value else { return };
        let cap = cap.filter(|cap| *cap > 0.0);
        self.energies.push(EnergyObservation {
            primary: true,
            resource_name: Some(name.into()),
            value,
            cap,
            reserve,
            recovery_seconds,
        });
        self.summary.push(format!("{name} {}", fraction(value, cap)));
    }
}

/// Reads a linked game's `raw` answer with the mapper for its game.
pub fn map_reading(preset: ConnectorPreset, raw: &Value, observed_at: u64) -> ConnectorObservation {
    match preset {
        ConnectorPreset::Genshin => crate::hoyolab_map::map_genshin_daily_note(raw, observed_at),
        ConnectorPreset::Hsr => crate::hoyolab_map::map_hsr_daily_note(raw, observed_at),
        ConnectorPreset::Zzz => crate::hoyolab_map::map_zzz_daily_note(raw, observed_at),
        ConnectorPreset::Endfield => crate::skport_map::map_skport_endfield_card(raw, observed_at),
    }
}

/// What a service's error code means for the player.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum GuidanceKind {
    Ok,
    NotesOff,
    Captcha,
    Auth,
    RateLimit,
    Error,
}

/// An error code in words the player can act on.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Guidance {
    pub kind: GuidanceKind,
    pub message: String,
}

impl Guidance {
    pub(crate) fn new(kind: GuidanceKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
        }
    }
}

/// A finite, non-negative number from a number or a numeric string (`"14280"`); otherwise None.
pub fn connector_number(raw: &Value) -> Option<f64> {
    let n = match raw {
        Value::Number(n) => n.as_f64()?,
        Value::String(s) => {
            let s = s.trim();
            let (whole, fraction) = s.split_once('.').unwrap_or((s, "1"));
            let digits = |part: &str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
            if !digits(whole) || !digits(fraction) {
                return None;
            }
            s.parse().ok()?
        }
        _ => return None,
    };
    (n.is_finite() && n >= 0.0).then_some(n)
}

/// A number as JavaScript prints it in a template string (for the values these services send).
pub(crate) fn js_number(n: f64) -> String {
    format!("{n}")
}

/// `value/cap`, or the value alone.
pub(crate) fn fraction(value: f64, cap: Option<f64>) -> String {
    match cap {
        Some(cap) => format!("{}/{}", js_number(value), js_number(cap)),
        None => js_number(value),
    }
}

/// `max(0, n)` that never yields `-0`.
pub(crate) fn non_negative(n: f64) -> f64 {
    if n > 0.0 { n } else { 0.0 }
}

/// `observed_at` plus `seconds`, in epoch ms.
pub(crate) fn after_seconds(observed_at: u64, seconds: f64) -> u64 {
    observed_at.saturating_add((seconds * 1000.0).round() as u64)
}

/// Each element of an array that is an object; nothing for anything else.
pub(crate) fn records(list: &Value) -> impl Iterator<Item = &Value> {
    list.as_array().into_iter().flatten().filter(|item| item.is_object())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn numbers_come_from_numbers_and_numeric_strings() {
        assert_eq!(connector_number(&json!(14280)), Some(14280.0));
        assert_eq!(connector_number(&json!(" 14280 ")), Some(14280.0));
        assert_eq!(connector_number(&json!("1.5")), Some(1.5));
        assert_eq!(connector_number(&json!("0012")), Some(12.0));
        for bad in [
            json!(-5),
            json!("-5"),
            json!("abc"),
            json!("1."),
            json!(".5"),
            json!("1e3"),
            json!(""),
            json!(null),
            json!(true),
            json!([1]),
        ] {
            assert_eq!(connector_number(&bad), None, "{bad}");
        }
        assert_eq!(connector_number(&json!("9".repeat(400))), None);
        assert_eq!(
            (js_number(120.0), js_number(1.5), fraction(0.0, Some(4.0))),
            ("120".into(), "1.5".into(), "0/4".into())
        );
    }

    #[test]
    fn presets_keep_their_keys_and_providers() {
        for preset in ConnectorPreset::ALL {
            assert_eq!(ConnectorPreset::from_key(preset.key()), Some(preset));
            assert_eq!(serde_json::to_value(preset).unwrap(), preset.key());
        }
        assert_eq!(ConnectorPreset::from_key("wuwa"), None);
        assert_eq!(ConnectorPreset::Endfield.provider(), ConnectorProvider::Skport);
        assert_eq!(serde_json::to_value(GuidanceKind::RateLimit).unwrap(), "rate-limit");
        assert_eq!(serde_json::to_value(GuidanceKind::NotesOff).unwrap(), "notes-off");
    }

    #[test]
    fn observations_keep_the_page_shape() {
        let mut out = ConnectorObservation::new(ConnectorPreset::Hsr, 1000);
        out.primary_energy("Trailblaze Power", Some(180.0), Some(240.0), None, Some(1500.0));
        out.energies.push(EnergyObservation {
            primary: false,
            resource_name: Some("Realm Currency".into()),
            value: 1.0,
            cap: None,
            reserve: None,
            recovery_seconds: None,
        });
        out.tasks.push(TaskObservation::count("hsr-echo-of-war", 2.0));
        let value = serde_json::to_value(&out).unwrap();
        assert_eq!(
            value,
            json!({
                "presetKey": "hsr",
                "observedAt": 1000,
                "provider": "hoyolab",
                "energies": [
                    { "primary": true, "resourceName": "Trailblaze Power", "value": 180.0, "cap": 240.0, "reserve": 1500.0 },
                    { "resourceName": "Realm Currency", "value": 1.0 },
                ],
                "tasks": [{ "presetTaskKey": "hsr-echo-of-war", "countDone": 2.0 }],
                "summary": ["Trailblaze Power 180/240"],
            })
        );
        assert_eq!(serde_json::from_value::<ConnectorObservation>(value).unwrap(), out);
        assert_eq!(
            map_reading(ConnectorPreset::Endfield, &Value::Null, 5).provider,
            ConnectorProvider::Skport
        );
    }
}
