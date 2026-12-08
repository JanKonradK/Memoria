//! `JSON.stringify`, byte for byte.
//!
//! serde_json differs from it in three ways the sync and backup formats can
//! see: it prints `1.0` and `1e21` where JS prints `1` and `1e+21`, it keeps
//! map keys in insertion order where JS lists array-index keys first, and it
//! prints 64-bit integers exactly where JS has only doubles.

use serde::Serialize;
use serde_json::Value;

use crate::js::{array_index, js_number_string};

/// `JSON.stringify(value)` of any serializable value.
pub fn to_js_json<T: Serialize + ?Sized>(value: &T) -> serde_json::Result<String> {
    Ok(to_js_json_value(&serde_json::to_value(value)?))
}

/// `JSON.stringify(value)` of a JSON value.
pub fn to_js_json_value(value: &Value) -> String {
    let mut out = String::new();
    write_value(&mut out, value);
    out
}

fn write_value(out: &mut String, value: &Value) {
    match value {
        Value::Null => out.push_str("null"),
        Value::Bool(flag) => out.push_str(if *flag { "true" } else { "false" }),
        Value::Number(number) => write_number(out, number.as_f64().unwrap_or(f64::NAN)),
        Value::String(text) => write_string(out, text),
        Value::Array(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write_value(out, item);
            }
            out.push(']');
        }
        Value::Object(map) => {
            out.push('{');
            let mut first = true;
            let mut entry = |key: &str, item: &Value| {
                if !first {
                    out.push(',');
                }
                first = false;
                write_string(out, key);
                out.push(':');
                write_value(out, item);
            };
            if map.keys().any(|key| array_index(key).is_some()) {
                let mut indexed: Vec<_> = map.iter().filter_map(|(k, v)| Some((array_index(k)?, k, v))).collect();
                indexed.sort_unstable_by_key(|(index, ..)| *index);
                for (_, key, item) in indexed {
                    entry(key, item);
                }
                for (key, item) in map.iter().filter(|(key, _)| array_index(key).is_none()) {
                    entry(key, item);
                }
            } else {
                for (key, item) in map {
                    entry(key, item);
                }
            }
            out.push('}');
        }
    }
}

/// JSON has no NaN or Infinity; `JSON.stringify` writes them as `null`.
fn write_number(out: &mut String, x: f64) {
    if x.is_finite() {
        out.push_str(&js_number_string(x));
    } else {
        out.push_str("null");
    }
}

/// QuoteJSONString: only `"`, `\` and control characters are escaped.
fn write_string(out: &mut String, text: &str) {
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0C}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn prints_integral_doubles_without_a_fraction() {
        assert_eq!(to_js_json(&1.0_f64).unwrap(), "1");
        assert_eq!(to_js_json(&-0.0_f64).unwrap(), "0");
        assert_eq!(to_js_json(&[1.5_f64, 100.0, 1e21]).unwrap(), "[1.5,100,1e+21]");
        assert_eq!(to_js_json(&f64::NAN).unwrap(), "null");
        assert_eq!(to_js_json(&u64::MAX).unwrap(), "18446744073709552000");
    }

    #[test]
    fn lists_array_index_keys_first_like_javascript() {
        let value: Value = serde_json::from_str(r#"{"b":1,"10":2,"a":3,"2":4,"01":5,"4294967295":6}"#).unwrap();
        assert_eq!(
            to_js_json_value(&value),
            r#"{"2":4,"10":2,"b":1,"a":3,"01":5,"4294967295":6}"#
        );
    }

    #[test]
    fn escapes_only_what_json_stringify_escapes() {
        let text = "\"\\\u{8}\u{c}\n\r\t\u{0}\u{1f}\u{7f}\u{2028}/é😀";
        assert_eq!(
            to_js_json_value(&json!(text)),
            "\"\\\"\\\\\\b\\f\\n\\r\\t\\u0000\\u001f\u{7f}\u{2028}/é😀\""
        );
    }
}
