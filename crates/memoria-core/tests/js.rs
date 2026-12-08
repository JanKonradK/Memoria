//! The pinned JS semantics, against values printed by V8.

use std::cmp::Ordering;

use memoria_core::js::{code_unit_cmp, collate, is_js_whitespace, js_number_string, js_round, js_trim, utf16_len};
use memoria_core::time::{countdown, fmt_dur, short_left};

#[test]
fn rounds_half_toward_positive_infinity() {
    for (x, rounded) in [
        (2.5, 3.0),
        (-2.5, -2.0),
        (0.5, 1.0),
        (-0.5, -0.0),
        (1.4999999999999998, 1.0),
        (0.49999999999999994, 0.0),
        (-1.5, -1.0),
        (4_503_599_627_370_497.0, 4_503_599_627_370_497.0),
    ] {
        assert_eq!(js_round(x), rounded, "Math.round({x})");
    }
    assert!(js_round(-0.4).is_sign_negative(), "Math.round(-0.4) is -0");
    assert!(js_round(0.4).is_sign_positive());
    assert!(js_round(f64::NAN).is_nan());
    assert_eq!(js_round(f64::INFINITY), f64::INFINITY);
}

#[test]
fn prints_numbers_as_number_to_string() {
    for (x, text) in [
        (0.0, "0"),
        (-0.0, "0"),
        (1.0, "1"),
        (-1.5, "-1.5"),
        (0.1, "0.1"),
        (0.1 + 0.2, "0.30000000000000004"),
        (1e21, "1e+21"),
        (1e20, "100000000000000000000"),
        (123_456_789_012_345_680_000.0, "123456789012345680000"),
        (1e-7, "1e-7"),
        (1.5e-7, "1.5e-7"),
        (0.000001, "0.000001"),
        (1712345678000.0, "1712345678000"),
        (9_007_199_254_740_993.0, "9007199254740992"),
        (5e-324, "5e-324"),
        (f64::MAX, "1.7976931348623157e+308"),
        (f64::NAN, "NaN"),
        (f64::NEG_INFINITY, "-Infinity"),
    ] {
        assert_eq!(js_number_string(x), text);
    }
}

#[test]
fn orders_strings_like_js() {
    assert_eq!(code_unit_cmp("a", "b"), Ordering::Less);
    assert_eq!(code_unit_cmp("B", "a"), Ordering::Less);
    assert_eq!(code_unit_cmp("😀", "\u{FFFD}"), Ordering::Less);
    assert_eq!(code_unit_cmp("ab", "a"), Ordering::Greater);
    // The pinned localeCompare stand-in reads case-insensitively first.
    assert_eq!(collate("apple", "Banana"), Ordering::Less);
    assert_eq!(collate("Event A", "event b"), Ordering::Less);
    assert_eq!(
        collate("a", "A"),
        Ordering::Greater,
        "a total order: ties fall back to code units"
    );
    assert_eq!(collate("same", "same"), Ordering::Equal);
}

#[test]
fn reads_whitespace_and_length_as_js_does() {
    assert!(is_js_whitespace('\u{FEFF}'));
    assert!(!is_js_whitespace('\u{85}'));
    assert_eq!(js_trim("\u{FEFF}  Resin \u{3000}"), "Resin");
    assert_eq!(utf16_len("😀a"), 3);
}

#[test]
fn formats_durations_like_the_app() {
    assert_eq!(fmt_dur(0.0), "now");
    assert_eq!(fmt_dur(59_999.0), "<1m");
    assert_eq!(fmt_dur(12.0 * 60_000.0), "12m");
    assert_eq!(fmt_dur(65.0 * 60_000.0), "1h 05m");
    assert_eq!(fmt_dur(60.0 * 60_000.0), "1h 00m");
    assert_eq!(fmt_dur((5.0 * 1440.0 + 11.0 * 60.0 + 59.0) * 60_000.0), "5d 11h");
    assert_eq!(fmt_dur(f64::NAN), "<1m");
    assert_eq!(countdown(-1.0), "Now");
    assert_eq!(countdown(396.0 * 60_000.0), "6h 36m");
    assert_eq!(short_left(2.5 * 86_400_000.0, false), "3d");
    assert_eq!(short_left(16.2 * 86_400_000.0, true), "~16d");
    assert_eq!(short_left(320.0 * 60_000.0, false), "5h 20m");
}
