//! The JavaScript semantics the port depends on, pinned in one place.
//!
//! `shared/src` runs on JS numbers and JS strings. Where Rust's defaults differ
//! (rounding ties, string order, whitespace, number printing) the domain code
//! calls these instead, so every module reproduces the same results.
//!
//! # String order
//!
//! - [`code_unit_cmp`] is JS `<` on strings: UTF-16 code units. It is what
//!   `compareHlc`, `byCodeUnit` and `Array#sort()` use, and it differs from
//!   Rust's `str` order for astral characters against U+E000–U+FFFF.
//! - [`collate`] replaces `String#localeCompare`, whose ICU collation depends on
//!   the engine and its locale. It orders by lowercase text, then by code units,
//!   so it is total and the same on every platform. It agrees with ICU's root
//!   collation on letters, digits and spaces; it differs on punctuation (ICU
//!   sorts `_-:|` before digits) and on accents.

use std::cmp::Ordering;

/// `Math.round`: the nearest integer, ties toward +∞ (`-2.5` → `-2`, `2.5` → `3`).
///
/// `f64::round` rounds ties away from zero, which differs on every negative half.
pub fn js_round(x: f64) -> f64 {
    if !x.is_finite() {
        return x;
    }
    let floor = x.floor();
    let rounded = if x - floor >= 0.5 { floor + 1.0 } else { floor };
    // Math.round keeps the sign of zero: Math.round(-0.4) is -0.
    if rounded == 0.0 { 0.0_f64.copysign(x) } else { rounded }
}

/// `Number.isSafeInteger`.
pub fn is_safe_integer(x: f64) -> bool {
    x.is_finite() && x.trunc() == x && x.abs() <= MAX_SAFE_INTEGER
}

/// `Number.MAX_SAFE_INTEGER`.
pub const MAX_SAFE_INTEGER: f64 = 9_007_199_254_740_991.0;

/// JS `a < b` on strings: lexicographic over UTF-16 code units.
pub fn code_unit_cmp(a: &str, b: &str) -> Ordering {
    a.encode_utf16().cmp(b.encode_utf16())
}

/// The deterministic stand-in for `a.localeCompare(b)` on display text. See the module docs.
pub fn collate(a: &str, b: &str) -> Ordering {
    a.chars()
        .flat_map(char::to_lowercase)
        .cmp(b.chars().flat_map(char::to_lowercase))
        .then_with(|| code_unit_cmp(a, b))
}

/// JS `string.length`: UTF-16 code units, which is what zod's `.max(n)` counts.
pub fn utf16_len(s: &str) -> usize {
    s.encode_utf16().count()
}

/// JS whitespace (`\s`, `String#trim`): WhiteSpace plus LineTerminator.
///
/// Unlike `char::is_whitespace` it includes U+FEFF and excludes U+0085.
pub fn is_js_whitespace(c: char) -> bool {
    matches!(
        c,
        '\t' | '\n' | '\u{0B}' | '\u{0C}' | '\r' | ' ' | '\u{A0}' | '\u{1680}' | '\u{2000}'
            ..='\u{200A}' | '\u{2028}' | '\u{2029}' | '\u{202F}' | '\u{205F}' | '\u{3000}' | '\u{FEFF}'
    )
}

/// `String#trim`.
pub fn js_trim(s: &str) -> &str {
    s.trim_matches(is_js_whitespace)
}

/// `Number#toString()` (ECMA-262 Number::toString, radix 10).
///
/// Rust prints the same shortest round-trip digits but lays them out
/// differently (`1e21` vs JS `1e+21`, `1e16` vs JS `10000000000000000`).
pub fn js_number_string(x: f64) -> String {
    if x.is_nan() {
        return "NaN".into();
    }
    if x == 0.0 {
        return "0".into();
    }
    if x.is_infinite() {
        return if x > 0.0 { "Infinity" } else { "-Infinity" }.into();
    }
    // `{:e}` gives the shortest round-trip digits: "1.2345e6", "5e-7".
    let scientific = format!("{:e}", x.abs());
    let (mantissa, exponent) = scientific.split_once('e').expect("LowerExp always prints an exponent");
    let exponent: i32 = exponent.parse().expect("LowerExp prints an integer exponent");
    let digits: String = mantissa.chars().filter(|c| *c != '.').collect();
    let k = digits.len() as i32;
    let n = exponent + 1;
    let mut out = String::with_capacity(digits.len() + 8);
    if x < 0.0 {
        out.push('-');
    }
    if k <= n && n <= 21 {
        out.push_str(&digits);
        out.extend(std::iter::repeat_n('0', (n - k) as usize));
    } else if 0 < n && n <= 21 {
        out.push_str(&digits[..n as usize]);
        out.push('.');
        out.push_str(&digits[n as usize..]);
    } else if -6 < n && n <= 0 {
        out.push_str("0.");
        out.extend(std::iter::repeat_n('0', (-n) as usize));
        out.push_str(&digits);
    } else {
        out.push_str(&digits[..1]);
        if k > 1 {
            out.push('.');
            out.push_str(&digits[1..]);
        }
        out.push('e');
        out.push(if n > 0 { '+' } else { '-' });
        out.push_str(&(n - 1).abs().to_string());
    }
    out
}

/// `JSON.stringify` of a JSON primitive; containers are the caller's to walk.
///
/// Numbers print as JS prints them and non-finite numbers as `null`. String
/// escaping is serde_json's, which matches JSON.stringify for valid Unicode.
pub fn json_primitive(value: &serde_json::Value) -> String {
    use serde_json::Value;
    match value {
        Value::Number(number) => match number.as_f64() {
            Some(x) if x.is_finite() => js_number_string(x),
            _ => "null".into(),
        },
        Value::String(text) => serde_json::to_string(text).expect("a string always serializes"),
        Value::Null => "null".into(),
        Value::Bool(flag) => flag.to_string(),
        Value::Array(_) | Value::Object(_) => serde_json::to_string(value).expect("JSON values serialize"),
    }
}

/// `Math.max(a, b)` on numbers: NaN wins, as in JS.
pub(crate) fn js_max(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() { f64::NAN } else { a.max(b) }
}

/// `Math.min(a, b)` on numbers: NaN wins, as in JS.
pub(crate) fn js_min(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() { f64::NAN } else { a.min(b) }
}

/// A comparator step `a - b` as JS sorts read it: NaN and zero both mean "tie".
pub(crate) fn num_cmp(a: f64, b: f64) -> Ordering {
    a.partial_cmp(&b).unwrap_or(Ordering::Equal)
}
