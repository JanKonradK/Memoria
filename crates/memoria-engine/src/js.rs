//! The JS value semantics the raw-document code needs on top of `memoria_core::js`.

use serde_json::{Map, Value};

pub(crate) type Row = Map<String, Value>;

/// A JS number as stored JSON: whole numbers without a fraction (`JSON.stringify`), non-finite as null.
pub(crate) fn number(x: f64) -> Value {
    if !x.is_finite() {
        return Value::Null;
    }
    if x.trunc() == x && x.abs() <= memoria_core::js::MAX_SAFE_INTEGER {
        return if x >= 0.0 {
            Value::from(x as u64)
        } else {
            Value::from(x as i64)
        };
    }
    Value::from(x)
}

/// JS truthiness of a property read (`undefined` reads as `None`).
pub(crate) fn truthy(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null) => false,
        Some(Value::Bool(flag)) => *flag,
        Some(Value::Number(n)) => n.as_f64().is_some_and(|x| x != 0.0 && !x.is_nan()),
        Some(Value::String(text)) => !text.is_empty(),
        Some(Value::Array(_) | Value::Object(_)) => true,
    }
}

/// `typeof row[key] === 'number'`.
pub(crate) fn num(row: &Row, key: &str) -> Option<f64> {
    row.get(key).and_then(Value::as_f64)
}

/// `typeof row[key] === 'string'`.
pub(crate) fn text<'a>(row: &'a Row, key: &str) -> Option<&'a str> {
    row.get(key).and_then(Value::as_str)
}

/// `row[key] == null` (absent or null).
pub(crate) fn is_nullish(row: &Row, key: &str) -> bool {
    row.get(key).is_none_or(Value::is_null)
}

/// `Math.max(a, b)`: NaN wins, as in JS.
pub(crate) fn max(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() { f64::NAN } else { a.max(b) }
}

/// `Math.min(a, b)`: NaN wins, as in JS.
pub(crate) fn min(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() { f64::NAN } else { a.min(b) }
}

/// `Math.min(max, Math.max(min, value))`.
pub(crate) fn clamp(value: f64, low: f64, high: f64) -> f64 {
    min(high, max(low, value))
}

/// `Number(string)`: trimmed decimal, hex/octal/binary literals, `Infinity`; anything else NaN.
pub(crate) fn string_to_number(raw: &str) -> f64 {
    let s = memoria_core::js::js_trim(raw);
    if s.is_empty() {
        return 0.0;
    }
    let radix = |prefix: [&str; 2], base: u32| {
        prefix
            .iter()
            .find_map(|p| s.strip_prefix(p))
            .map(|digits| u64::from_str_radix(digits, base).map_or(f64::NAN, |n| n as f64))
    };
    if let Some(n) = radix(["0x", "0X"], 16)
        .or_else(|| radix(["0o", "0O"], 8))
        .or_else(|| radix(["0b", "0B"], 2))
    {
        return n;
    }
    match s {
        "Infinity" | "+Infinity" => return f64::INFINITY,
        "-Infinity" => return f64::NEG_INFINITY,
        _ => {}
    }
    // Rust also reads "inf" and "nan", which JS does not.
    if s.chars().any(|c| c.is_ascii_alphabetic() && c != 'e' && c != 'E') {
        return f64::NAN;
    }
    s.parse().unwrap_or(f64::NAN)
}

/// `Number(value)` for a stored JSON value.
pub(crate) fn to_number(value: Option<&Value>) -> f64 {
    match value {
        None => f64::NAN,
        Some(Value::Null) => 0.0,
        Some(Value::Bool(flag)) => f64::from(u8::from(*flag)),
        Some(Value::Number(n)) => n.as_f64().unwrap_or(f64::NAN),
        Some(Value::String(text)) => string_to_number(text),
        Some(Value::Array(items)) => match items.as_slice() {
            [] => 0.0,
            [only] => to_number(Some(&Value::String(to_string(only)))),
            _ => f64::NAN,
        },
        Some(Value::Object(_)) => f64::NAN,
    }
}

/// `String(value)` for a stored JSON value.
pub(crate) fn to_string(value: &Value) -> String {
    match value {
        Value::Null => "null".into(),
        Value::Bool(flag) => flag.to_string(),
        Value::Number(n) => memoria_core::js::js_number_string(n.as_f64().unwrap_or(f64::NAN)),
        Value::String(text) => text.clone(),
        Value::Array(items) => items
            .iter()
            .map(|item| if item.is_null() { String::new() } else { to_string(item) })
            .collect::<Vec<_>>()
            .join(","),
        Value::Object(_) => "[object Object]".into(),
    }
}

/// `text.slice(0, max)` in UTF-16 code units, never splitting a surrogate pair.
pub(crate) fn slice_utf16(text: &str, max: usize) -> &str {
    let mut units = 0;
    for (index, c) in text.char_indices() {
        units += c.len_utf16();
        if units > max {
            return &text[..index];
        }
    }
    text
}

/// `n.toLocaleString('en-US')`: thousands grouped, at most three fraction digits.
pub(crate) fn en_us(n: f64) -> String {
    if !n.is_finite() {
        return memoria_core::js::js_number_string(n);
    }
    let fixed = format!("{:.3}", n.abs());
    let (whole, fraction) = fixed.split_once('.').unwrap_or((&fixed, ""));
    let fraction = fraction.trim_end_matches('0');
    let mut grouped = String::new();
    for (index, digit) in whole.chars().enumerate() {
        if index > 0 && (whole.len() - index) % 3 == 0 {
            grouped.push(',');
        }
        grouped.push(digit);
    }
    let sign = if n < 0.0 && (whole != "0" || !fraction.is_empty()) {
        "-"
    } else {
        ""
    };
    if fraction.is_empty() {
        format!("{sign}{grouped}")
    } else {
        format!("{sign}{grouped}.{fraction}")
    }
}

/// `items.findIndex(...)` by a string id field.
pub(crate) fn has_id(row: &Value, id: &str) -> bool {
    row.get("id").and_then(Value::as_str) == Some(id)
}

/// The rows of a collection, or none when it is missing or not an array.
pub(crate) fn rows<'a>(state: &'a Value, collection: &str) -> &'a [Value] {
    state
        .get(collection)
        .and_then(Value::as_array)
        .map_or(&[], Vec::as_slice)
}

/// The rows of a collection, created empty when it is missing.
pub(crate) fn rows_mut<'a>(state: &'a mut Value, collection: &str) -> Option<&'a mut Vec<Value>> {
    let record = state.as_object_mut()?;
    let slot = record.entry(collection).or_insert_with(|| Value::Array(Vec::new()));
    if !slot.is_array() {
        *slot = Value::Array(Vec::new());
    }
    slot.as_array_mut()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn numbers_print_as_json_stringify_does() {
        assert_eq!(number(6.0), json!(6));
        assert_eq!(number(-2.0), json!(-2));
        assert_eq!(number(0.5), json!(0.5));
        assert_eq!(number(f64::NAN), Value::Null);
        assert_eq!(serde_json::to_string(&number(1_000_000.0)).unwrap(), "1000000");
    }

    #[test]
    fn number_conversion_follows_js() {
        assert_eq!(string_to_number(" 42 "), 42.0);
        assert_eq!(string_to_number("0x10"), 16.0);
        assert_eq!(string_to_number(""), 0.0);
        assert!(string_to_number("inf").is_nan());
        assert!(string_to_number("12a").is_nan());
        assert_eq!(to_number(Some(&json!(null))), 0.0);
        assert!(to_number(None).is_nan());
        assert_eq!(to_string(&json!(5)), "5");
        assert_eq!(to_string(&json!("g1")), "g1");
    }

    #[test]
    fn locale_and_slices() {
        assert_eq!(en_us(1600.0), "1,600");
        assert_eq!(en_us(420.0), "420");
        assert_eq!(en_us(1_234_567.5), "1,234,567.5");
        assert_eq!(slice_utf16("abc", 2), "ab");
        assert_eq!(slice_utf16("a😀b", 2), "a");
        assert_eq!(slice_utf16("a😀b", 3), "a😀");
    }
}
