//! Memoria's domain logic in Rust: a faithful port of `shared/src`.
//!
//! | module | ports |
//! |---|---|
//! | [`hlc`] | `hlc.ts`: clocks, ticks, protocol check |
//! | [`time`] | luxon's zoned arithmetic over jiff's tzdb; `fmtDur` and countdowns |
//! | [`periods`] | `periods.ts`: game-day keys and reset moments |
//! | [`quiet`] | `quiet.ts`, `play-day.ts` |
//! | [`tracking`] | `tracking.ts`: legacy-row inference |
//! | [`energy`] | `energy.ts`, `bank.ts`, the `energy.set` / `energy.spend` actions |
//! | [`checklist`] | `checklist.ts` |
//! | [`urgency`] | `urgency.ts` |
//! | [`today_steps`] | `today-steps.ts` and the Today page's badges |
//! | [`merge`] | `merge.ts`, ledger merge from `achievements.ts` |
//! | [`js`] | the JS semantics all of the above rely on |
//!
//! Numbers are `f64` and instants epoch milliseconds, as in JS, so rounding,
//! flooring and comparisons give the same answers on both sides.

pub mod checklist;
pub mod energy;
pub mod hlc;
pub mod js;
pub mod merge;
pub mod periods;
pub mod quiet;
pub mod time;
pub mod today_steps;
pub mod tracking;
pub mod types;
pub mod urgency;
