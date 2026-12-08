//! Clocks: `shared/test/hlc-history.test.ts` plus the JS string-order edge cases.

use std::cmp::Ordering;

use memoria_core::hlc::{
    Hlc, HlcError, MAX_CLOCK, SYNC_PROTOCOL_VERSION, UNKNOWN_DEVICE, assert_sync_protocol, compare_hlc, legacy_hlc,
    newest_entry_clock, receive_hlc, record_hlc, state_clocks, tick_hlc,
};
use serde_json::json;

fn clock(wall: u64, counter: u64, device: &str) -> Hlc {
    Hlc {
        wall,
        counter,
        device: device.into(),
    }
}

#[test]
fn ticks_after_receive_and_rollback_with_a_stable_device_tie_break() {
    let ahead = tick_hlc("a", 1_900_000_000_000.0, &[]).unwrap();
    let rollback = tick_hlc("a", 100.0, std::slice::from_ref(&ahead)).unwrap();
    let received = tick_hlc("b", 1.0, std::slice::from_ref(&rollback)).unwrap();
    assert_eq!(compare_hlc(&rollback, &ahead), Ordering::Greater);
    assert_eq!(compare_hlc(&received, &rollback), Ordering::Greater);
    assert_eq!(
        compare_hlc(
            &Hlc {
                device: "b".into(),
                ..ahead.clone()
            },
            &ahead
        ),
        Ordering::Greater
    );
    assert_eq!(rollback, clock(1_900_000_000_000, 1, "a"));
    assert_eq!(received, clock(1_900_000_000_000, 2, "b"));
}

#[test]
fn ticks_past_every_observed_clock_on_the_same_wall_only() {
    let observed = [clock(50, 7, "x"), clock(50, 2, "y"), clock(10, 99, "z")];
    assert_eq!(tick_hlc("me", 20.0, &observed).unwrap(), clock(50, 8, "me"));
    // A wall clock ahead of everything seen starts a fresh counter.
    assert_eq!(tick_hlc("me", 60.0, &observed).unwrap(), clock(60, 0, "me"));
    // Math.round, ties toward +∞, and never below zero.
    assert_eq!(tick_hlc("me", 59.5, &[]).unwrap().wall, 60);
    assert_eq!(tick_hlc("me", -5.0, &[]).unwrap().wall, 0);
}

#[test]
fn receive_merges_both_clocks_then_ticks() {
    let local = clock(100, 3, "pc");
    let remote = clock(100, 9, "phone");
    assert_eq!(receive_hlc(&local, &remote, "pc", 50.0).unwrap(), clock(100, 10, "pc"));
    assert_eq!(receive_hlc(&local, &remote, "pc", 200.0).unwrap(), clock(200, 0, "pc"));
}

#[test]
fn refuses_a_full_or_non_finite_clock() {
    assert_eq!(tick_hlc("a", f64::NAN, &[]), Err(HlcError::ClockFull));
    assert_eq!(tick_hlc("a", f64::INFINITY, &[]), Err(HlcError::ClockFull));
    let full = clock(5, MAX_CLOCK - 1, "a");
    assert_eq!(tick_hlc("a", 0.0, &[full]), Err(HlcError::ClockFull));
    assert_eq!(
        HlcError::ClockFull.to_string(),
        "The change clock is full. Export a backup."
    );
}

#[test]
fn orders_devices_by_utf16_code_units_like_js() {
    // U+FFFF is one code unit; 😀 is the surrogate pair D83D DE00, which JS sorts first.
    let emoji = clock(1, 0, "😀 phone");
    let private_use = clock(1, 0, "\u{FFFF}");
    assert_eq!(compare_hlc(&emoji, &private_use), Ordering::Less);
    assert!(
        "😀 phone" > "\u{FFFF}",
        "Rust's own str order disagrees, which is why compare_hlc does not use it"
    );
    assert_eq!(compare_hlc(&clock(1, 0, "Zed"), &clock(1, 0, "alpha")), Ordering::Less);
    assert_eq!(compare_hlc(&clock(1, 0, "🦊"), &clock(1, 0, "🦊")), Ordering::Equal);
    assert_eq!(compare_hlc(&clock(2, 0, "a"), &clock(1, 9, "z")), Ordering::Greater);
}

#[test]
fn makes_legacy_clocks_from_updated_at() {
    assert_eq!(legacy_hlc(42.4), clock(42, 0, UNKNOWN_DEVICE));
    assert_eq!(legacy_hlc(-2.5), clock(0, 0, UNKNOWN_DEVICE));
    assert_eq!(legacy_hlc(f64::NAN), clock(0, 0, UNKNOWN_DEVICE));
    assert_eq!(legacy_hlc(1e300).wall, MAX_CLOCK);
    assert_eq!(record_hlc(&json!({ "updatedAt": 42 })), legacy_hlc(42.0));
    assert_eq!(record_hlc(&json!({ "takenAt": 12 })), legacy_hlc(12.0));
    let own = json!({ "updatedAt": 1, "hlc": { "wall": 9, "counter": 2, "device": "🦊" } });
    assert_eq!(record_hlc(&own), clock(9, 2, "🦊"));
}

#[test]
fn parses_exactly_what_the_schema_accepts() {
    assert_eq!(
        Hlc::from_value(&json!({ "wall": 1.0, "counter": 0, "device": "a" })),
        Some(clock(1, 0, "a"))
    );
    for bad in [
        json!({ "wall": -1, "counter": 0, "device": "a" }),
        json!({ "wall": 1.5, "counter": 0, "device": "a" }),
        json!({ "wall": 1, "counter": 0, "device": "" }),
        json!({ "wall": 9_007_199_254_740_991_u64, "counter": 0, "device": "a" }),
        json!({ "wall": 1, "counter": 0, "device": "x".repeat(161) }),
        json!({ "wall": 1, "device": "a" }),
    ] {
        assert_eq!(Hlc::from_value(&bad), None, "{bad}");
    }
    // 80 astral characters are 160 UTF-16 units: the limit, not past it.
    assert!(Hlc::from_value(&json!({ "wall": 1, "counter": 0, "device": "😀".repeat(80) })).is_some());
    assert!(Hlc::from_value(&json!({ "wall": 1, "counter": 0, "device": "😀".repeat(81) })).is_none());
    let round_trip = clock(1_712_345_678_000, 3, "pc");
    assert_eq!(Hlc::from_value(&round_trip.to_value()), Some(round_trip.clone()));
    assert_eq!(
        serde_json::from_value::<Hlc>(serde_json::to_value(&round_trip).unwrap()).unwrap(),
        round_trip
    );
}

#[test]
fn collects_every_clock_of_a_document() {
    let state = json!({
        "settings": { "updatedAt": 5, "fieldHlc": { "localTz": { "wall": 6, "counter": 0, "device": "a" } } },
        "games": [{ "id": "g", "updatedAt": 7 }],
        "achievementLedgers": [{
            "id": "ach:g", "updatedAt": 1,
            "e": { "1": [1, 30, 0, "a"], "2": [0, 31, 4, "b"], "3": [2, 31, 1, "c"] }
        }]
    });
    let clocks = state_clocks(&state);
    assert!(clocks.contains(&legacy_hlc(5.0)));
    assert!(clocks.contains(&clock(6, 0, "a")));
    assert!(clocks.contains(&legacy_hlc(7.0)));
    assert!(clocks.contains(&clock(31, 4, "b")));
    let entries = state["achievementLedgers"][0]["e"].as_object().unwrap();
    assert_eq!(newest_entry_clock(entries), Some(clock(31, 4, "b")));
}

#[test]
fn checks_the_sync_protocol_before_migration() {
    assert_eq!(SYNC_PROTOCOL_VERSION, 14);
    assert!(assert_sync_protocol(&json!({ "schemaVersion": 14 })).is_ok());
    assert!(assert_sync_protocol(&serde_json::from_str("{\"schemaVersion\":14.0}").unwrap()).is_ok());
    for old in [
        json!({ "schemaVersion": 9 }),
        json!({ "schemaVersion": "14" }),
        json!(null),
        json!([14]),
    ] {
        let error = assert_sync_protocol(&old).unwrap_err();
        assert!(error.to_string().starts_with("Update Memoria on all devices"));
    }
}
