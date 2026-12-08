//! JavaScript semantics the shared TypeScript domain relies on, reproduced exactly.

use std::cmp::Ordering;

/// `Number.MAX_SAFE_INTEGER`: the largest integer zod's `.int()` accepts.
pub const MAX_SAFE_INTEGER: i64 = 9_007_199_254_740_991;

/// `Math.round`: the nearest integer, ties toward +∞ (`-0.5` → `-0`, `-1.5` → `-1`, `0.5` → `1`).
///
/// `f64::round` rounds ties away from zero, and `(x + 0.5).floor()` is off by
/// one for `0.49999999999999994`; this matches the spec for every input.
pub fn js_round(x: f64) -> f64 {
    if !x.is_finite() {
        return x;
    }
    let floor = x.floor();
    // Exact: x and floor(x) are within 1 of each other, or x is already integral.
    let rounded = if x - floor >= 0.5 { floor + 1.0 } else { floor };
    if rounded == 0.0 { 0.0_f64.copysign(x) } else { rounded }
}

/// JS string comparison (`a < b`): by UTF-16 code unit, not by code point.
///
/// The two orders differ whenever a supplementary character (an emoji, a
/// surrogate pair) meets a BMP character at or above U+E000.
pub fn compare_utf16(a: &str, b: &str) -> Ordering {
    a.encode_utf16().cmp(b.encode_utf16())
}

/// An array index (`"0"` … `"4294967294"`, no leading zeros): JS lists these keys
/// first in every object, in ascending numeric order, before all other keys.
pub fn is_array_index(key: &str) -> bool {
    array_index(key).is_some()
}

pub(crate) fn array_index(key: &str) -> Option<u32> {
    let bytes = key.as_bytes();
    if bytes.is_empty() || bytes.len() > 10 || !bytes.iter().all(u8::is_ascii_digit) {
        return None;
    }
    if bytes.len() > 1 && bytes[0] == b'0' {
        return None;
    }
    key.parse::<u32>().ok().filter(|&index| index != u32::MAX)
}

/// JS `\s` and the characters `String.prototype.trim` removes. Unlike
/// `char::is_whitespace`, it includes U+FEFF and excludes U+0085.
pub fn is_js_whitespace(c: char) -> bool {
    matches!(
        c,
        '\t' | '\n' | '\u{0B}' | '\u{0C}' | '\r' | ' ' | '\u{A0}' | '\u{1680}' | '\u{2000}'
            ..='\u{200A}' | '\u{2028}' | '\u{2029}' | '\u{202F}' | '\u{205F}' | '\u{3000}' | '\u{FEFF}'
    )
}

/// `String.prototype.trim`.
pub fn js_trim(value: &str) -> &str {
    value.trim_matches(is_js_whitespace)
}

/// `Number.prototype.toString()` for any f64: the shortest digits that read
/// back to the same number, laid out as ECMAScript prints them (`1e+21`,
/// `1e-7`, `0.000001`, `123456789012345680000`).
pub fn js_number_string(x: f64) -> String {
    if x.is_nan() {
        return "NaN".into();
    }
    if x.is_infinite() {
        return if x > 0.0 { "Infinity" } else { "-Infinity" }.into();
    }
    if x == 0.0 {
        return "0".into();
    }
    if x < 0.0 {
        return format!("-{}", js_number_string(-x));
    }
    let (digits, point) = shortest_digits(x);
    let k = digits.len() as i32;
    let n = point;
    if k <= n && n <= 21 {
        format!("{digits}{}", "0".repeat((n - k) as usize))
    } else if 0 < n && n <= 21 {
        format!("{}.{}", &digits[..n as usize], &digits[n as usize..])
    } else if -6 < n && n <= 0 {
        format!("0.{}{digits}", "0".repeat((-n) as usize))
    } else {
        let exponent = n - 1;
        let sign = if exponent < 0 { '-' } else { '+' };
        let mantissa = if k == 1 {
            digits
        } else {
            format!("{}.{}", &digits[..1], &digits[1..])
        };
        format!("{mantissa}e{sign}{}", exponent.abs())
    }
}

/// The shortest round-trip digits of a positive finite `x` and the position of
/// the decimal point: `x = 0.d₁d₂…dₖ × 10^point`.
fn shortest_digits(x: f64) -> (String, i32) {
    let mut buffer = ryu::Buffer::new();
    let printed = buffer.format_finite(x);
    let (mantissa, exponent) = match printed.split_once(['e', 'E']) {
        Some((mantissa, exponent)) => (mantissa, exponent.parse::<i32>().expect("ryu exponent")),
        None => (printed, 0),
    };
    let (whole, fraction) = mantissa.split_once('.').unwrap_or((mantissa, ""));
    let mut digits = format!("{whole}{fraction}");
    let mut point = whole.len() as i32 + exponent;
    let leading = digits.len() - digits.trim_start_matches('0').len();
    digits.drain(..leading);
    point -= leading as i32;
    digits.truncate(digits.trim_end_matches('0').len());
    (digits, point)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rounds_halves_toward_positive_infinity() {
        let cases = [
            (-2.5, -2.0),
            (-1.5, -1.0),
            (-0.5, -0.0),
            (0.5, 1.0),
            (1.5, 2.0),
            (2.5, 3.0),
            (0.49999999999999994, 0.0),
            (-0.49999999999999994, -0.0),
            (4_503_599_627_370_495.5, 4_503_599_627_370_496.0),
            (-4_503_599_627_370_495.5, -4_503_599_627_370_495.0),
        ];
        for (input, expected) in cases {
            let actual = js_round(input);
            assert_eq!(actual, expected, "Math.round({input})");
            assert_eq!(
                actual.is_sign_negative(),
                expected.is_sign_negative(),
                "sign of Math.round({input})"
            );
        }
        assert!(js_round(f64::NAN).is_nan());
        assert_eq!(js_round(f64::NEG_INFINITY), f64::NEG_INFINITY);
    }

    #[test]
    fn compares_strings_by_utf16_code_unit() {
        // U+1F600 is above U+FF61 as a code point, but its lead surrogate 0xD83D is below 0xFF61.
        assert_eq!("😀".cmp("｡"), Ordering::Greater);
        assert_eq!(compare_utf16("😀", "｡"), Ordering::Less);
        assert_eq!(compare_utf16("a", "ä"), Ordering::Less);
        assert_eq!(compare_utf16("phone", "phone"), Ordering::Equal);
    }

    #[test]
    fn prints_numbers_like_javascript() {
        let cases = [
            (1.0, "1"),
            (-0.0, "0"),
            (0.1, "0.1"),
            (-1.5, "-1.5"),
            (1e21, "1e+21"),
            (1e20, "100000000000000000000"),
            (123_456_789_012_345_680_000.0, "123456789012345680000"),
            (1e-6, "0.000001"),
            (1e-7, "1e-7"),
            (1.5e-7, "1.5e-7"),
            (5e-324, "5e-324"),
            (f64::MAX, "1.7976931348623157e+308"),
            (0.30000000000000004, "0.30000000000000004"),
            (9_007_199_254_740_993_f64, "9007199254740992"),
        ];
        for (input, expected) in cases {
            assert_eq!(js_number_string(input), expected);
        }
        assert_eq!(js_number_string(f64::NAN), "NaN");
        assert_eq!(js_number_string(f64::NEG_INFINITY), "-Infinity");
    }

    #[test]
    fn recognises_array_indices() {
        for key in ["0", "2", "10", "4294967294"] {
            assert!(is_array_index(key), "{key}");
        }
        for key in ["", "01", "-1", "1.5", "4294967295", "99999999999", "1e3", " 1"] {
            assert!(!is_array_index(key), "{key}");
        }
    }

    #[test]
    fn trims_javascript_whitespace_only() {
        assert_eq!(js_trim("\u{FEFF}\u{3000} CODE\u{A0}\n"), "CODE");
        assert_eq!(js_trim("\u{85}CODE"), "\u{85}CODE");
    }
}
