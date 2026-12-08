//! Memoria's remaining domain engine in Rust: a faithful port of the `shared/src`
//! modules that sit on top of `memoria-core`.
//!
//! | module | ports |
//! |---|---|
//! | [`presets`] | `presets.ts`: the built-in game presets and their lookups |
//! | [`migrations`] | `migrations.ts`: schema v1 → v14 steps and content normalizers |
//! | [`marks`] | node refs and event marks (`actions.ts`), `quests.ts` mark ids, `event-parts.ts`, ledger codes |
//! | [`actions`] | `actions.ts`: the shared action registry and `applyAction` |
//! | [`apply`] | `connectors/apply.ts`: `applyConnectorObservation` |
//! | [`tree`] | `tree.ts`: the to-do tree, visible rows, ticks, Today leaves and bulk catch-up |
//! | [`notifications`] | `event-reward.ts` (the notification plan itself is not ported yet) |
//! | [`pity`] | `pity.ts`: pity rules, tracks and odds |
//!
//! Documents are `serde_json::Value`s in the stored v14 shape. Writers mutate
//! them in place and touch only the rows they change, so fields this crate does
//! not model survive. Numbers are `f64` epoch milliseconds, as in JS, and whole
//! numbers are written back without a fraction, as `JSON.stringify` writes them.

pub mod actions;
pub mod apply;
#[cfg(test)]
mod fixtures;
mod js;
pub mod marks;
pub mod migrations;
pub mod model;
pub mod notifications;
pub mod pity;
pub mod presets;
pub mod tree;
