//! `safeParseAppState` for schema 14 documents.

use std::fmt;
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{Number, Value};

use crate::js::{MAX_SAFE_INTEGER, js_trim};
use crate::state::{AppState, CURRENT_SCHEMA_VERSION};

/// Five minutes of device clock skew (`FUTURE_CLOCK_SKEW_TOLERANCE_MS`).
pub const FUTURE_CLOCK_SKEW_TOLERANCE_MS: i64 = 5 * 60_000;

/// What a parse compares against: the current time, and the shell's time zone database.
#[derive(Clone, Copy, Debug)]
pub struct ParseOptions {
    /// `Date.now()`: feed times after it are refused, sync clocks after it reset to 0.
    pub now_ms: i64,
    /// `IANAZone.isValidZone`. The model carries no zone database; a shell plugs its own in.
    pub is_valid_zone: fn(&str) -> bool,
}

impl ParseOptions {
    /// Parse as of `now_ms`, accepting every zone name.
    pub fn at(now_ms: i64) -> Self {
        Self {
            now_ms,
            is_valid_zone: |_| true,
        }
    }

    /// Parse as of the system clock, accepting every zone name.
    pub fn now() -> Self {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_millis());
        Self::at(i64::try_from(now).unwrap_or(i64::MAX))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum ModelError {
    /// Not JSON, not an object, or a key with the wrong type, a missing key or an unknown enum value.
    Json(String),
    /// A `schemaVersion` other than 14. Older documents go through the migrations first.
    SchemaVersion(Value),
    /// A value outside its schema rule, at `path` (e.g. `games.0.short`).
    Invalid { path: String, message: String },
}

impl fmt::Display for ModelError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Json(message) => write!(f, "Invalid app state: {message}"),
            Self::SchemaVersion(found) => {
                write!(f, "Expected schema version {CURRENT_SCHEMA_VERSION}, found {found}")
            }
            Self::Invalid { path, message } => write!(f, "Invalid app state at {path}: {message}"),
        }
    }
}

impl std::error::Error for ModelError {}

impl AppState {
    /// `safeParseAppState(JSON.parse(json))`, limited to schema 14.
    pub fn parse(json: &str, options: &ParseOptions) -> Result<Self, ModelError> {
        let value = serde_json::from_str(json).map_err(|e| ModelError::Json(e.to_string()))?;
        Self::from_value(value, options)
    }

    /// `safeParseAppState(value)`, limited to schema 14: unknown keys dropped,
    /// defaults filled, codes trimmed, every rule checked, future sync clocks reset.
    pub fn from_value(mut value: Value, options: &ParseOptions) -> Result<Self, ModelError> {
        as_javascript_reads_it(&mut value);
        let Value::Object(document) = &value else {
            return Err(ModelError::Json("expected an object".into()));
        };
        match document.get("schemaVersion") {
            None => {}
            Some(found) if found.as_i64() == Some(CURRENT_SCHEMA_VERSION) => {}
            Some(found) => return Err(ModelError::SchemaVersion(found.clone())),
        }
        let mut state: Self = serde_json::from_value(value).map_err(|e| ModelError::Json(e.to_string()))?;
        state.trim_codes();
        state.validate(options)?;
        state.reset_future_clocks(options.now_ms);
        Ok(state)
    }

    /// `JSON.stringify(state)`: the exact bytes the TypeScript app writes.
    pub fn to_js_json(&self) -> String {
        crate::json::to_js_json(self).expect("AppState always serializes")
    }

    /// `z.string().trim()` on redemption codes.
    fn trim_codes(&mut self) {
        for code in self.games.iter_mut().flat_map(|game| game.codes.iter_mut().flatten()) {
            let trimmed = js_trim(&code.code);
            if trimmed.len() != code.code.len() {
                code.code = trimmed.to_string();
            }
        }
    }

    /// The `syncClock` transform: a clock past the skew tolerance is reset to 0,
    /// so a fast device cannot make its edits win every merge.
    fn reset_future_clocks(&mut self, now_ms: i64) {
        let limit = now_ms.saturating_add(FUTURE_CLOCK_SKEW_TOLERANCE_MS);
        let settings = &mut self.settings;
        if let Some(feed) = settings
            .remote_feed_version
            .as_mut()
            .filter(|feed| feed.received_at > limit)
        {
            feed.received_at = 0;
        }
        for clock in settings
            .field_updated_at
            .iter_mut()
            .flat_map(|clocks| clocks.values_mut())
        {
            if *clock > limit {
                *clock = 0;
            }
        }
    }
}

/// The value `JSON.parse` would have produced: every number a double (so an
/// integral `1.0` is the integer 1 and `2^53 + 1` is `2^53`), and no own
/// `__proto__` keys, which zod never copies.
fn as_javascript_reads_it(value: &mut Value) {
    match value {
        Value::Number(number) => *number = as_double(number),
        Value::Array(items) => items.iter_mut().for_each(as_javascript_reads_it),
        Value::Object(map) => {
            map.shift_remove("__proto__");
            map.values_mut().for_each(as_javascript_reads_it);
        }
        Value::Null | Value::Bool(_) | Value::String(_) => {}
    }
}

/// Safe integers as integers, everything else as the double JS holds.
fn as_double(number: &Number) -> Number {
    let x = number.as_f64().unwrap_or(f64::NAN);
    if x.fract() == 0.0 && x.abs() <= MAX_SAFE_INTEGER as f64 {
        Number::from(x as i64)
    } else if number.is_f64() {
        number.clone()
    } else {
        Number::from_f64(x).unwrap_or_else(|| number.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_764_547_200_000;

    fn minimal() -> Value {
        serde_json::json!({
            "games": [], "resources": [], "snapshots": [], "tasks": [], "completions": [],
            "events": [], "chips": [], "alertRules": [], "reminders": [],
            "settings": { "quietStart": null, "quietEnd": null, "localTz": "UTC", "sleepHours": 8, "updatedAt": 0 }
        })
    }

    #[test]
    fn strips_unknown_keys_at_every_level() {
        let mut doc = minimal();
        doc["legacy"] = "x".into();
        doc["settings"]["unknown"] = 1.into();
        doc["snapshots"] = serde_json::json!([{
            "id": "s1", "resourceId": "r1", "value": 1, "takenAt": 0, "extra": true,
            "provenance": { "kind": "manual", "observedAt": 0, "importedAt": 0, "note": 1 }
        }]);
        let state = AppState::from_value(doc, &ParseOptions::at(NOW)).unwrap();
        let json = state.to_js_json();
        assert!(!json.contains("legacy") && !json.contains("unknown") && !json.contains("extra"));
        assert!(!json.contains(r#""note":"#));
        assert!(json.starts_with(r#"{"schemaVersion":14,"games":[]"#));
        assert!(json.contains(r#""questMarks":[],"customQuests":[],"notes":[],"achievementLedgers":[]"#));
    }

    #[test]
    fn accepts_only_schema_version_14() {
        for (found, accepted) in [
            (Value::from(14), true),
            (Value::from(14.0), true),
            (Value::from(13), false),
        ] {
            let mut doc = minimal();
            doc["schemaVersion"] = found.clone();
            let result = AppState::from_value(doc, &ParseOptions::at(NOW));
            assert_eq!(result.is_ok(), accepted, "{found}");
            if !accepted {
                assert_eq!(result.unwrap_err(), ModelError::SchemaVersion(found));
            }
        }
        for found in [Value::from(15), Value::from("14"), Value::Null, Value::from(14.5)] {
            let mut doc = minimal();
            doc["schemaVersion"] = found.clone();
            assert_eq!(
                AppState::from_value(doc, &ParseOptions::at(NOW)),
                Err(ModelError::SchemaVersion(found))
            );
        }
        let state = AppState::from_value(minimal(), &ParseOptions::at(NOW)).unwrap();
        assert_eq!(state.schema_version, 14);
    }

    #[test]
    fn refuses_null_for_optional_keys_and_absence_for_nullable_ones() {
        let mut doc = minimal();
        doc["settings"]["alarmTone"] = Value::Null;
        assert!(matches!(
            AppState::from_value(doc, &ParseOptions::at(NOW)),
            Err(ModelError::Json(_))
        ));
        let mut doc = minimal();
        doc["settings"].as_object_mut().unwrap().shift_remove("quietEnd");
        assert!(matches!(
            AppState::from_value(doc, &ParseOptions::at(NOW)),
            Err(ModelError::Json(_))
        ));
        let mut doc = minimal();
        doc["settings"]["digestAt"] = Value::Null;
        let state = AppState::from_value(doc, &ParseOptions::at(NOW)).unwrap();
        assert_eq!(state.settings.digest_at, Some(None));
        assert!(state.to_js_json().contains(r#""digestAt":null"#));
    }

    #[test]
    fn resets_sync_clocks_from_the_future() {
        let mut doc = minimal();
        doc["settings"]["fieldUpdatedAt"] = serde_json::json!({ "quietStart": NOW, "localTz": NOW + 300_001 });
        let state = AppState::from_value(doc, &ParseOptions::at(NOW)).unwrap();
        let clocks = state.settings.field_updated_at.unwrap();
        assert_eq!(
            (clocks.get("quietStart"), clocks.get("localTz")),
            (Some(&NOW), Some(&0))
        );
    }

    #[test]
    fn checks_zones_with_the_shells_database() {
        let options = ParseOptions {
            now_ms: NOW,
            is_valid_zone: |zone| zone == "UTC",
        };
        assert!(AppState::from_value(minimal(), &options).is_ok());
        let mut doc = minimal();
        doc["settings"]["localTz"] = "Mars/Olympus".into();
        let error = AppState::from_value(doc, &options).unwrap_err();
        assert!(
            matches!(error, ModelError::Invalid { ref path, .. } if path == "settings.localTz"),
            "{error}"
        );
    }

    #[test]
    fn empty_state_matches_default_settings() {
        let json = AppState::empty("UTC").to_js_json();
        let reparsed = AppState::parse(&json, &ParseOptions::at(NOW)).unwrap();
        assert_eq!(reparsed, AppState::empty("UTC"));
        assert!(json.ends_with(
            r#""settings":{"updatedAt":0,"hlc":{"wall":0,"counter":0,"device":"Unknown device"},"deviceId":"Unknown device","quietStart":null,"quietEnd":null,"localTz":"UTC","sleepHours":8,"fieldUpdatedAt":{}}}"#
        ));
    }
}
