//! Parity with the TypeScript schema, from fixtures written by
//! `node scripts/export-core-goldens.mjs`. Runs offline: the goldens are committed.

use std::cmp::Ordering;
use std::fs;
use std::path::{Path, PathBuf};

use memoria_model::{AppState, Hlc, ParseOptions, compare_hlc, js_number_string, js_round};
use serde::Deserialize;

fn goldens() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join("goldens")
}

fn read(name: &str) -> String {
    fs::read_to_string(goldens().join(name)).unwrap_or_else(|e| panic!("{name}: {e}"))
}

#[derive(Deserialize)]
struct Manifest {
    #[serde(rename = "schemaVersion")]
    schema_version: i64,
    now: i64,
    cases: Vec<Case>,
}

#[derive(Deserialize)]
struct Case {
    name: String,
    expect: String,
    source: String,
}

fn manifest() -> Manifest {
    serde_json::from_str(&read("manifest.golden")).unwrap()
}

#[test]
fn every_golden_document_round_trips_to_the_exact_typescript_bytes() {
    let manifest = manifest();
    assert_eq!(manifest.schema_version, memoria_model::CURRENT_SCHEMA_VERSION);
    let options = ParseOptions::at(manifest.now);
    let ok: Vec<_> = manifest.cases.iter().filter(|case| case.expect == "ok").collect();
    assert!(ok.len() >= 10, "expected the full fixture set");
    for case in ok {
        let input = read(&format!("{}.input.golden", case.name));
        let expected = read(&format!("{}.output.golden", case.name));
        let state = AppState::parse(&input, &options)
            .unwrap_or_else(|e| panic!("{} ({}) should parse: {e}", case.name, case.source));
        let actual = state.to_js_json();
        assert!(
            actual == expected,
            "{} ({}): output differs\n  rust: {actual}\n  js:   {expected}",
            case.name,
            case.source
        );
        // The canonical output is a fixed point.
        let again = AppState::parse(&expected, &options).unwrap();
        assert_eq!(again, state, "{}: reparse", case.name);
        assert_eq!(again.to_js_json(), expected, "{}: idempotent", case.name);
    }
}

#[test]
fn every_document_the_typescript_schema_rejects_is_rejected() {
    let manifest = manifest();
    let options = ParseOptions::at(manifest.now);
    let rejects: Vec<_> = manifest.cases.iter().filter(|case| case.expect == "reject").collect();
    assert!(rejects.len() >= 20, "expected the full fixture set");
    for case in rejects {
        let input = read(&format!("{}.input.golden", case.name));
        if let Ok(state) = AppState::parse(&input, &options) {
            panic!(
                "{} ({}) should be rejected, parsed as {}",
                case.name,
                case.source,
                state.to_js_json()
            );
        }
    }
}

#[test]
fn the_golden_set_has_no_stray_files() {
    let manifest = manifest();
    let mut expected: Vec<String> = vec!["manifest.golden".into(), "semantics.golden".into()];
    for case in &manifest.cases {
        expected.push(format!("{}.input.golden", case.name));
        if case.expect == "ok" {
            expected.push(format!("{}.output.golden", case.name));
        }
    }
    expected.sort();
    let mut actual: Vec<String> = fs::read_dir(goldens())
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    actual.sort();
    assert_eq!(actual, expected);
}

#[derive(Deserialize)]
struct Semantics {
    numbers: Vec<(String, String)>,
    round: Vec<(String, String)>,
    hlc: Vec<(Hlc, Hlc, i32)>,
}

fn semantics() -> Semantics {
    serde_json::from_str(&read("semantics.golden")).unwrap()
}

/// A JS number literal as `JSON.parse` reads it ("-0" included).
fn number(literal: &str) -> f64 {
    serde_json::from_str(literal).unwrap_or_else(|e| panic!("{literal}: {e}"))
}

/// `Object.is(x, -0) ? "-0" : JSON.stringify(x)`.
fn show(x: f64) -> String {
    if x == 0.0 && x.is_sign_negative() {
        "-0".into()
    } else {
        js_number_string(x)
    }
}

#[test]
fn numbers_print_exactly_as_json_stringify() {
    let cases = semantics().numbers;
    assert!(cases.len() > 1000);
    for (literal, expected) in cases {
        let x = if literal == "-0" { -0.0 } else { number(&literal) };
        assert_eq!(
            memoria_model::to_js_json(&x).unwrap(),
            expected,
            "JSON.stringify({literal})"
        );
    }
}

#[test]
fn rounding_matches_math_round() {
    let cases = semantics().round;
    assert!(cases.len() > 400);
    for (literal, expected) in cases {
        let x = if literal == "-0" { -0.0 } else { number(&literal) };
        assert_eq!(show(js_round(x)), expected, "Math.round({literal})");
    }
}

#[test]
fn hlc_order_matches_compare_hlc_including_utf16_device_order() {
    let cases = semantics().hlc;
    let mut utf8_disagrees = 0;
    for (a, b, sign) in &cases {
        let expected = sign.cmp(&0);
        assert_eq!(compare_hlc(a, b), expected, "compareHlc({a:?}, {b:?})");
        if a.wall == b.wall && a.counter == b.counter && a.device.cmp(&b.device) != expected {
            utf8_disagrees += 1;
        }
    }
    // The fixture must include pairs where byte order would have been wrong.
    assert!(utf8_disagrees > 0);
    assert_eq!(compare_hlc(&Hlc::new(1, 0, "😀"), &Hlc::new(1, 0, "｡")), Ordering::Less);
}
