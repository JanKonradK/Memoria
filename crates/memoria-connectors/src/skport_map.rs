//! A SKPORT (GRYPHLINE) Arknights: Endfield card, read into a [`ConnectorObservation`].
//!
//! Only fields that land on something Memoria tracks are read. The card also carries a battle pass
//! block (`bpSystem`), but no Endfield preset task counts it, so it is left alone rather than guessed at.

use serde_json::Value;

use crate::observation::{
    ConnectorObservation, ConnectorPreset, Guidance, GuidanceKind, TaskObservation, connector_number, fraction,
    non_negative,
};

/// Epoch seconds or milliseconds, whichever the answer used, as milliseconds.
fn epoch_ms(raw: f64) -> f64 {
    if raw > 1_000_000_000_000.0 { raw } else { raw * 1000.0 }
}

/// Reads the card from `{ detail }` or a bare detail.
pub fn map_skport_endfield_card(raw: &Value, observed_at: u64) -> ConnectorObservation {
    let mut out = ConnectorObservation::new(ConnectorPreset::Endfield, observed_at);
    let detail = Some(&raw["detail"]).filter(|detail| detail.is_object()).unwrap_or(raw);
    if !detail.is_object() {
        return out;
    }

    let dungeon = &detail["dungeon"];
    let max = connector_number(&dungeon["maxStamina"]).unwrap_or(0.0);
    let recovery = connector_number(&dungeon["maxTs"])
        .filter(|max_ts| *max_ts > 0.0)
        .map(|max_ts| non_negative((epoch_ms(max_ts) / 1000.0 - observed_at as f64 / 1000.0).round()));
    out.primary_energy(
        "Sanity",
        connector_number(&dungeon["curStamina"]),
        Some(max),
        recovery,
        None,
    );

    let daily = &detail["dailyMission"];
    if let (Some(current), Some(top)) = (
        connector_number(&daily["dailyActivation"]),
        connector_number(&daily["maxDailyActivation"]),
    ) && top > 0.0
    {
        let done = current >= top;
        out.tasks.push(TaskObservation::check("endfield-daily-activity", done));
        out.summary.push(format!(
            "Daily Activity {}{}",
            fraction(current, Some(top)),
            if done { " (done)" } else { "" }
        ));
    }
    out
}

/// What a SKPORT answer `code` means for the player, in words they can act on.
pub fn skport_error_guidance(code: i64) -> Guidance {
    match code {
        0 => Guidance::new(GuidanceKind::Ok, "Read your live numbers."),
        401 | 10001 | 10002 => Guidance::new(
            GuidanceKind::Auth,
            "SKPORT no longer accepts this sign-in. Sign in again to keep reading your numbers.",
        ),
        10000 => Guidance::new(
            GuidanceKind::Error,
            "SKPORT rejected the request signature. Try again or sign in again.",
        ),
        429 | 10101 => Guidance::new(
            GuidanceKind::RateLimit,
            "SKPORT is limiting how often this account can be read. Wait a while before trying again.",
        ),
        _ => Guidance::new(
            GuidanceKind::Error,
            format!("SKPORT returned an error (code {code}). Try again later."),
        ),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::observation::{ConnectorProvider, EnergyObservation};

    /// 2026-11-21T12:00:00Z.
    const AT: u64 = 1_795_262_400_000;
    const AT_SECS: u64 = AT / 1000;

    fn detail() -> Value {
        json!({
            "dungeon": { "curStamina": 200, "maxStamina": 360, "maxTs": AT_SECS + 69_020 },
            "dailyMission": { "dailyActivation": 60, "maxDailyActivation": 100 },
            "bpSystem": { "curLevel": 12, "maxLevel": 60 },
        })
    }

    fn sanity(value: f64, cap: Option<f64>, recovery: Option<f64>) -> EnergyObservation {
        EnergyObservation {
            primary: true,
            resource_name: Some("Sanity".into()),
            value,
            cap,
            reserve: None,
            recovery_seconds: recovery,
        }
    }

    #[test]
    fn reads_sanity_and_daily_activity_from_a_detail_payload() {
        let obs = map_skport_endfield_card(&json!({ "detail": detail() }), AT);
        assert_eq!(
            serde_json::to_value(&obs).unwrap(),
            json!({
                "presetKey": "endfield",
                "observedAt": AT,
                "provider": "skport",
                "energies": [{ "primary": true, "resourceName": "Sanity", "value": 200.0, "cap": 360.0, "recoverySeconds": 69_020.0 }],
                "tasks": [{ "presetTaskKey": "endfield-daily-activity", "done": false }],
                "summary": ["Sanity 200/360", "Daily Activity 60/100"],
            })
        );
    }

    #[test]
    fn reads_the_same_numbers_from_a_flat_payload_and_numeric_strings() {
        let flat = map_skport_endfield_card(&detail(), AT);
        assert_eq!(
            flat.energies,
            map_skport_endfield_card(&json!({ "detail": detail() }), AT).energies
        );
        let strings = map_skport_endfield_card(
            &json!({
                "dungeon": { "curStamina": "200", "maxStamina": "360", "maxTs": (AT_SECS + 69_020).to_string() },
                "dailyMission": { "dailyActivation": "100", "maxDailyActivation": "100" },
            }),
            AT,
        );
        assert_eq!(strings.energies, [sanity(200.0, Some(360.0), Some(69_020.0))]);
        assert_eq!(strings.tasks, [TaskObservation::check("endfield-daily-activity", true)]);
        assert!(strings.summary.contains(&"Daily Activity 100/100 (done)".to_string()));
    }

    #[test]
    fn accepts_max_ts_in_seconds_or_milliseconds_and_never_goes_negative() {
        let recovery = |max_ts: Value, current: u32| {
            let card = json!({ "dungeon": { "curStamina": current, "maxStamina": 360, "maxTs": max_ts } });
            map_skport_endfield_card(&card, AT).energies[0].recovery_seconds
        };
        assert_eq!(recovery(json!(AT_SECS + 600), 10), Some(600.0));
        assert_eq!(recovery(json!(AT + 600_000), 10), Some(600.0));
        assert_eq!(recovery(json!(AT_SECS - 50), 360), Some(0.0));
        assert_eq!(recovery(json!(0), 360), None);
        assert_eq!(recovery(json!(AT_SECS as f64 + 599.6), 10), Some(600.0));
    }

    #[test]
    fn leaves_out_a_missing_cap_and_a_daily_activity_without_a_maximum() {
        let obs = map_skport_endfield_card(
            &json!({ "dungeon": { "curStamina": 42 }, "dailyMission": { "dailyActivation": 40, "maxDailyActivation": 0 } }),
            AT,
        );
        assert_eq!(obs.energies, [sanity(42.0, None, None)]);
        assert_eq!(obs.summary, ["Sanity 42"]);
        assert!(obs.tasks.is_empty());
    }

    #[test]
    fn returns_an_empty_observation_for_empty_or_invalid_input() {
        for raw in [
            Value::Null,
            json!("nope"),
            json!(7),
            json!([]),
            json!({}),
            json!({ "detail": null }),
            json!({ "dungeon": { "curStamina": "lots" } }),
        ] {
            let obs = map_skport_endfield_card(&raw, AT);
            assert!(
                obs.energies.is_empty() && obs.tasks.is_empty() && obs.summary.is_empty(),
                "{raw}"
            );
            assert_eq!(obs.provider, ConnectorProvider::Skport);
        }
    }

    #[test]
    fn maps_known_codes_to_what_the_player_should_do() {
        assert_eq!(skport_error_guidance(0).kind, GuidanceKind::Ok);
        for code in [10001, 10002, 401] {
            assert_eq!(
                skport_error_guidance(code),
                Guidance::new(
                    GuidanceKind::Auth,
                    "SKPORT no longer accepts this sign-in. Sign in again to keep reading your numbers."
                )
            );
        }
        assert_eq!(
            skport_error_guidance(10000),
            Guidance::new(
                GuidanceKind::Error,
                "SKPORT rejected the request signature. Try again or sign in again."
            )
        );
        for code in [10101, 429] {
            assert_eq!(
                skport_error_guidance(code),
                Guidance::new(
                    GuidanceKind::RateLimit,
                    "SKPORT is limiting how often this account can be read. Wait a while before trying again."
                )
            );
        }
        assert_eq!(
            skport_error_guidance(-1),
            Guidance::new(
                GuidanceKind::Error,
                "SKPORT returned an error (code -1). Try again later."
            )
        );
    }
}
