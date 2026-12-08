//! Memoria's synced document, schema 14, wire- and backup-compatible with the
//! TypeScript app (shared/src/types.ts, shared/src/validation.ts).
//!
//! - [`AppState::parse`] is `safeParseAppState(JSON.parse(text))` for schema 14.
//! - [`AppState::to_js_json`] writes the exact bytes `JSON.stringify` writes.
//! - [`compare_hlc`], [`js_round`] and [`JsMap`] reproduce the JS semantics the
//!   merge rules depend on: UTF-16 string order, `Math.round`, property order.
//!
//! `tests/goldens` holds documents run through the TypeScript schema by
//! `scripts/export-core-goldens.mjs`; every one must round-trip byte for byte.

mod hlc;
mod js;
mod json;
mod map;
mod parse;
mod state;
mod validate;

pub use hlc::{Hlc, compare_hlc};
pub use js::{MAX_SAFE_INTEGER, compare_utf16, is_array_index, is_js_whitespace, js_number_string, js_round, js_trim};
pub use json::{to_js_json, to_js_json_value};
pub use map::JsMap;
pub use parse::{FUTURE_CLOCK_SKEW_TOLERANCE_MS, ModelError, ParseOptions};
pub use state::*;
pub use validate::limits;
