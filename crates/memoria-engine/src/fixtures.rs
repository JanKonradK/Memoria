//! Test rows shaped like `shared/test/helpers.ts`.

use serde_json::{Value, json};

/// `{ ...base, ...over }`.
pub fn with(mut base: Value, over: Value) -> Value {
    if let (Some(row), Value::Object(over)) = (base.as_object_mut(), over) {
        row.extend(over);
    }
    base
}

pub fn game(over: Value) -> Value {
    with(
        json!({
            "id": "g1", "name": "Testland", "short": "TL", "color": "#38bdf8", "icon": "⚔️",
            "platform": "both", "tz": "Etc/GMT-1", "dailyResetHour": 4, "weeklyResetDay": 1,
            "monthlyResetDay": 1, "paused": false, "sort": 0, "updatedAt": 1,
        }),
        over,
    )
}

pub fn resource(over: Value) -> Value {
    with(
        json!({
            "id": "r1", "gameId": "g1", "name": "Resin", "cap": 200, "regenMinutes": 8,
            "reserveCap": 0, "sort": 0, "updatedAt": 1,
        }),
        over,
    )
}

pub fn snapshot(over: Value) -> Value {
    with(
        json!({ "id": "s1", "resourceId": "r1", "value": 0, "takenAt": 0 }),
        over,
    )
}

pub fn task(over: Value) -> Value {
    with(
        json!({
            "id": "t1", "gameId": "g1", "name": "Dailies", "cadence": "daily", "intervalDays": 1,
            "anchorAt": 0, "sort": 0, "updatedAt": 1,
        }),
        over,
    )
}

pub fn event(over: Value) -> Value {
    with(
        json!({
            "id": "e1", "gameId": "g1", "name": "Banner", "type": "banner", "start": 0, "end": 0,
            "dailyTouch": false, "notify": true, "notes": "", "updatedAt": 1,
        }),
        over,
    )
}

/// `makeState(over)`: an empty v14 document.
pub fn state(over: Value) -> Value {
    with(
        json!({
            "schemaVersion": 14,
            "games": [], "resources": [], "snapshots": [], "tasks": [], "completions": [], "events": [],
            "chips": [], "alertRules": [], "reminders": [], "questMarks": [], "customQuests": [], "notes": [],
            "achievementLedgers": [],
            "settings": {
                "hlc": { "wall": 0, "counter": 0, "device": "Unknown device" },
                "deviceId": "Unknown device", "quietStart": null, "quietEnd": null, "localTz": "UTC",
                "sleepHours": 8, "fieldUpdatedAt": {}, "updatedAt": 0,
            },
        }),
        over,
    )
}

/// The row of a collection with this id.
pub fn row<'a>(state: &'a Value, collection: &str, id: &str) -> &'a Value {
    state[collection]
        .as_array()
        .and_then(|rows| rows.iter().find(|row| row["id"] == id))
        .unwrap_or_else(|| panic!("no {collection} row {id}"))
}

/// Epoch ms of an ISO instant (`utc()` in helpers.ts).
pub fn utc(iso: &str) -> f64 {
    let iso = if iso.contains('Z') || iso.contains('+') {
        iso.to_owned()
    } else {
        format!("{iso}Z")
    };
    iso.parse::<jiff::Timestamp>()
        .expect("valid ISO instant")
        .as_millisecond() as f64
}
