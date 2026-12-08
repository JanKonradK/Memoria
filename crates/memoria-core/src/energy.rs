//! Energy bars: live projection, reserves, banks and readings (`energy.ts`, `bank.ts`, energy actions).
//!
//! All arithmetic is JS number arithmetic on `f64`, floored and rounded where
//! `shared/src` floors and rounds, so a bar shows the same point, cap time and
//! reserve on every platform.

use std::collections::HashMap;

use crate::js::{js_max, js_min, js_round};
use crate::periods::{ResetRules, last_weekly_reset, next_weekly_reset};
use crate::tracking::{effective_reserve_regen_minutes, resource_kind};
use crate::types::{AppState, Game, Resource, ResourceKind, Snapshot};

const MINUTE: f64 = 60_000.0;
const HOUR: f64 = 3_600_000.0;
/// At most ten years of weekly carries; a reserve fills well before that.
const MAX_WEEKS: u32 = 520;

/// Where a bar stands at `now`.
#[derive(Debug, Clone, PartialEq)]
pub struct EnergyProjection {
    /// Whole points now, clamped to cap (unless the reading was over cap).
    pub value: f64,
    /// The fractional value, for a smooth bar.
    pub precise: f64,
    pub is_full: bool,
    /// When the bar caps; None when full, not regenerating, or unknown.
    pub full_at: Option<f64>,
    /// Time to cap: 0 when full, None when not applicable.
    pub ms_to_full: Option<f64>,
    /// Points regenerated past cap since the reading (wasted).
    pub overflow: f64,
    pub has_snapshot: bool,
    /// A weekly refill's next reset (None also where JS leaves it undefined).
    pub weekly_reset_at: Option<f64>,
    /// The projected reserve; None when the bar has none.
    pub reserve: Option<f64>,
    /// When the reserve fills; None when full, not filling, or unknown.
    pub reserve_full_at: Option<f64>,
}

/// A level that does not move on its own: unread, a weekly refill, or a counter.
fn steady(value: f64, cap: f64, has_snapshot: bool) -> EnergyProjection {
    EnergyProjection {
        value,
        precise: value,
        // Gated on a reading so an unread zero-cap resource is not "full".
        is_full: has_snapshot && value >= cap,
        full_at: None,
        ms_to_full: None,
        overflow: 0.0,
        has_snapshot,
        weekly_reset_at: None,
        reserve: None,
        reserve_full_at: None,
    }
}

/// A weekly refill read before the latest reset is back at cap from that reset.
fn effective_reading(game: Option<&ResetRules>, res: &Resource, snap: &Snapshot, now: f64) -> (f64, f64) {
    if let (ResourceKind::Weekly, Some(game)) = (resource_kind(res), game) {
        let period_start = last_weekly_reset(game, now);
        if snap.taken_at < period_start {
            return (res.cap, period_start);
        }
    }
    (snap.value, snap.taken_at)
}

/// A weekly refill with overflow storage (NTE's City Stamina Reserve, since 1.5):
/// what is left at each reset is kept, and every unplayed week keeps a full bar.
fn weekly_reserve(res: &Resource, snap: &Snapshot, now: f64, game: Option<&ResetRules>) -> Option<f64> {
    if res.reserve_cap <= 0.0 {
        return None;
    }
    let mut reserve = js_min(res.reserve_cap, snap.reserve.unwrap_or(0.0));
    if let Some(game) = game {
        let mut carried = snap.value;
        let mut reset = next_weekly_reset(game, snap.taken_at).unwrap_or(f64::NAN);
        let mut weeks = 0;
        while reset <= now && weeks < MAX_WEEKS {
            reserve = js_min(res.reserve_cap, reserve + js_max(0.0, carried));
            if reserve >= res.reserve_cap {
                break;
            }
            carried = res.cap;
            reset = next_weekly_reset(game, reset + 1.0).unwrap_or(f64::NAN);
            weeks += 1;
        }
    }
    Some(reserve)
}

/// `projectEnergy`: a bar's level at `now` from its latest reading.
pub fn project_energy(
    res: &Resource,
    snap: Option<&Snapshot>,
    now: f64,
    game: Option<&ResetRules>,
) -> EnergyProjection {
    let kind = resource_kind(res);

    // The reserve fills only while the bar sits at cap, at half the main speed by default.
    let reserve_since = |cap_since: f64| -> (Option<f64>, Option<f64>) {
        if res.reserve_cap <= 0.0 {
            return (None, None);
        }
        let base = snap.and_then(|s| s.reserve).unwrap_or(0.0);
        let per_point = effective_reserve_regen_minutes(res) * MINUTE;
        let gained = if per_point > 0.0 {
            (js_max(0.0, now - cap_since) / per_point).floor()
        } else {
            0.0
        };
        let reserve = js_min(res.reserve_cap, base + gained);
        let full_at =
            (reserve < res.reserve_cap && per_point > 0.0).then_some(cap_since + (res.reserve_cap - base) * per_point);
        (Some(reserve), full_at)
    };

    let Some(snap) = snap else {
        let mut unread = steady(0.0, res.cap, false);
        if kind == ResourceKind::Weekly {
            unread.weekly_reset_at = game.and_then(|game| next_weekly_reset(game, now).ok());
        }
        return unread;
    };

    let (value, taken_at) = effective_reading(game, res, snap, now);

    if kind == ResourceKind::Weekly {
        let mut weekly = steady(value, res.cap, true);
        weekly.weekly_reset_at = game.and_then(|game| next_weekly_reset(game, now).ok());
        weekly.reserve = weekly_reserve(res, snap, now, game);
        return weekly;
    }
    if kind == ResourceKind::Counter || res.regen_minutes <= 0.0 {
        return steady(value, res.cap, true);
    }

    let period = res.regen_minutes * MINUTE;
    if value >= res.cap {
        let (reserve, reserve_full_at) = reserve_since(taken_at);
        return EnergyProjection {
            value,
            precise: value,
            is_full: true,
            full_at: None,
            ms_to_full: Some(0.0),
            overflow: (js_max(0.0, now - taken_at) / period).floor(),
            has_snapshot: true,
            weekly_reset_at: None,
            reserve,
            reserve_full_at,
        };
    }
    let elapsed = js_max(0.0, now - taken_at);
    let gained = elapsed / period;
    let raw = value + gained.floor();
    let current = js_min(res.cap, raw);
    let full_at = taken_at + (res.cap - value) * period;
    let (reserve, reserve_full_at) = reserve_since(full_at);
    EnergyProjection {
        value: current,
        precise: js_min(res.cap, value + gained),
        is_full: current >= res.cap,
        full_at: Some(full_at),
        ms_to_full: Some(js_max(0.0, full_at - now)),
        overflow: js_max(0.0, raw - res.cap),
        has_snapshot: true,
        weekly_reset_at: None,
        reserve,
        reserve_full_at,
    }
}

/// The reading a screen may project from: a starting guess on a regenerating bar is not one.
pub fn measured_snapshot<'a>(res: &Resource, snap: Option<&'a Snapshot>) -> Option<&'a Snapshot> {
    snap.filter(|s| !(s.is_estimate() && resource_kind(res) == ResourceKind::Regen))
}

/// The latest live reading per resource id; a real reading beats any estimate.
pub fn latest_snapshots(snapshots: &[Snapshot]) -> HashMap<&str, &Snapshot> {
    let readings = snapshots.iter().map(|s| Reading {
        resource_id: &s.resource_id,
        id: &s.id,
        taken_at: s.taken_at,
        estimate: s.is_estimate(),
        deleted: s.deleted,
    });
    latest_readings(readings)
        .into_iter()
        .map(|(resource, index)| (resource, &snapshots[index]))
        .collect()
}

/// What [`latest_readings`] compares of one snapshot row, typed or raw JSON.
pub(crate) struct Reading<'a> {
    pub resource_id: &'a str,
    pub id: &'a str,
    pub taken_at: f64,
    pub estimate: bool,
    pub deleted: bool,
}

/// The index of each resource's latest live reading: real beats estimate, then
/// newest, then the greater id (code units).
pub(crate) fn latest_readings<'a>(readings: impl IntoIterator<Item = Reading<'a>>) -> HashMap<&'a str, usize> {
    let mut best: HashMap<&str, (usize, Reading)> = HashMap::new();
    for (index, s) in readings.into_iter().enumerate().filter(|(_, s)| !s.deleted) {
        let replace = match best.get(s.resource_id) {
            None => true,
            Some((_, cur)) => {
                (cur.estimate && !s.estimate)
                    || (s.estimate == cur.estimate
                        && (s.taken_at > cur.taken_at
                            || (s.taken_at == cur.taken_at && crate::js::code_unit_cmp(s.id, cur.id).is_gt())))
            }
        };
        if replace {
            best.insert(s.resource_id, (index, s));
        }
    }
    best.into_iter()
        .map(|(resource, (index, _))| (resource, index))
        .collect()
}

/// Would sleeping `sleep_hours` from now waste regen in this game?
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SleepCheck {
    pub caps: bool,
    /// The earliest cap among regenerating bars.
    pub full_at: Option<f64>,
}

pub fn sleep_check(state: &AppState, game: &Game, sleep_hours: f64, now: f64) -> SleepCheck {
    let snaps = latest_snapshots(&state.snapshots);
    let horizon = now + sleep_hours * HOUR;
    let mut full_at: Option<f64> = None;
    for res in &state.resources {
        if res.game_id != game.id
            || res.deleted
            || resource_kind(res) != ResourceKind::Regen
            || res.regen_minutes.is_nan()
            || res.regen_minutes <= 0.0
        {
            continue;
        }
        let projection = project_energy(res, snaps.get(res.id.as_str()).copied(), now, None);
        if !projection.has_snapshot {
            continue;
        }
        let at = if projection.is_full {
            Some(now)
        } else {
            projection.full_at
        };
        if let Some(at) = at.filter(|at| *at <= horizon) {
            if full_at.is_none_or(|earliest| at < earliest) {
                full_at = Some(at);
            }
        }
    }
    SleepCheck {
        caps: full_at.is_some(),
        full_at,
    }
}

/// What banks a bar's overflow: its own reserve, or a counter crafted from it.
#[derive(Debug, Clone, PartialEq)]
pub struct EnergyBank {
    pub kind: BankKind,
    /// The bar itself for a reserve, the counter otherwise.
    pub resource_id: String,
    pub label: String,
    /// None until the player has read it.
    pub value: Option<f64>,
    pub cap: f64,
    pub full: bool,
    /// A reserve's fill moment while the bar sits at cap.
    pub full_at: Option<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BankKind {
    Reserve,
    Counter,
}

/// The last word of a name, letters and digits only: "Original Resin" → "resin".
///
/// JS keeps `p{L}p{N}`; `char::is_alphanumeric` also keeps combining vowel
/// signs (Other_Alphabetic), which no game's resource name relies on.
fn last_word(name: &str) -> String {
    let lower = crate::js::js_trim(name).to_lowercase();
    let word = lower.split(crate::js::is_js_whitespace).next_back().unwrap_or("");
    word.chars().filter(|c| c.is_alphanumeric()).collect()
}

/// The counter that banks a bar without a reserve: a counter of the same game
/// named for the same stuff ("Condensed Resin" for "Original Resin").
pub fn bank_counter_of<'a>(main: &Resource, siblings: &[&'a Resource]) -> Option<&'a Resource> {
    if main.reserve_cap > 0.0 || resource_kind(main) != ResourceKind::Regen {
        return None;
    }
    let word = last_word(&main.name);
    if crate::js::utf16_len(&word) < 3 {
        return None;
    }
    let mut counters: Vec<&Resource> = siblings
        .iter()
        .copied()
        .filter(|item| {
            item.id != main.id
                && item.game_id == main.game_id
                && !item.deleted
                && item.cap > 0.0
                && resource_kind(item) == ResourceKind::Counter
                && last_word(&item.name) == word
        })
        .collect();
    counters.sort_by(|a, b| crate::js::num_cmp(a.sort, b.sort));
    counters.first().copied()
}

/// The bank of one bar, from its projection (a reserve) or its counter's latest reading.
pub fn energy_bank(
    main: &Resource,
    projection: &EnergyProjection,
    siblings: &[&Resource],
    snaps: &HashMap<&str, &Snapshot>,
    now: f64,
    game: Option<&ResetRules>,
) -> Option<EnergyBank> {
    if main.reserve_cap > 0.0 {
        let raw = projection
            .reserve
            .or_else(|| snaps.get(main.id.as_str()).and_then(|s| s.reserve));
        let value = projection
            .has_snapshot
            .then(|| js_max(0.0, js_min(main.reserve_cap, raw.unwrap_or(0.0))));
        let label = main
            .reserve_label
            .as_deref()
            .map(crate::js::js_trim)
            .filter(|l| !l.is_empty())
            .unwrap_or("Reserve");
        return Some(EnergyBank {
            kind: BankKind::Reserve,
            resource_id: main.id.clone(),
            label: label.to_owned(),
            value,
            cap: main.reserve_cap,
            full: value.is_some_and(|v| v >= main.reserve_cap),
            full_at: value.filter(|v| *v < main.reserve_cap).and(projection.reserve_full_at),
        });
    }
    let counter = bank_counter_of(main, siblings)?;
    let counted = project_energy(
        counter,
        measured_snapshot(counter, snaps.get(counter.id.as_str()).copied()),
        now,
        game,
    );
    let value = counted.has_snapshot.then_some(counted.value);
    Some(EnergyBank {
        kind: BankKind::Counter,
        resource_id: counter.id.clone(),
        label: counter.name.clone(),
        value,
        cap: counter.cap,
        full: value.is_some_and(|v| v >= counter.cap),
        full_at: None,
    })
}

/// A new reading for one bar, from `energy.set` or `energy.spend`.
#[derive(Debug, Clone, PartialEq)]
pub struct EnergyWrite {
    pub value: f64,
    pub reserve: Option<f64>,
    /// When the reading dates from, if not `now`: a screenshot's moment, or the
    /// point in progress a spend keeps. Pass it to [`reading_taken_at`].
    pub taken_at: Option<f64>,
    /// The `energy.set` that undoes this write.
    pub undo_value: f64,
    pub undo_reserve: Option<f64>,
}

fn clamp_reserve(res: &Resource, raw: Option<f64>) -> Option<f64> {
    raw.filter(|_| res.reserve_cap > 0.0)
        .map(|raw| js_min(res.reserve_cap, js_max(0.0, js_round(raw))))
}

/// `energy.set`: the player read the bar at `value` (and maybe its reserve).
///
/// `observed_at` is the moment a screenshot or account reading was seen; None
/// for a manual entry, which dates from `now`.
pub fn set_energy(
    res: &Resource,
    snap: Option<&Snapshot>,
    game: Option<&ResetRules>,
    now: f64,
    value: f64,
    reserve: Option<f64>,
    observed_at: Option<f64>,
) -> EnergyWrite {
    let projection = project_energy(res, snap, now, game);
    let known_reserve = projection.reserve.or_else(|| snap.and_then(|s| s.reserve));
    // A reading of the bar alone says nothing about the reserve: it carries over as projected.
    let raw_reserve = reserve.or(if res.reserve_cap > 0.0 { known_reserve } else { None });
    EnergyWrite {
        value: js_min(res.cap, js_max(0.0, js_round(value))),
        reserve: clamp_reserve(res, raw_reserve),
        taken_at: observed_at.map(|at| js_min(now, at)),
        undo_value: projection.value.floor(),
        undo_reserve: known_reserve,
    }
}

/// `energy.spend`: `amount` points used from the projected level.
pub fn spend_energy(
    res: &Resource,
    snap: Option<&Snapshot>,
    game: Option<&ResetRules>,
    now: f64,
    amount: f64,
) -> EnergyWrite {
    let projection = project_energy(res, snap, now, game);
    // Keep the projected reserve: it grew while the bar was capped.
    let reserve = clamp_reserve(res, projection.reserve.or_else(|| snap.and_then(|s| s.reserve)));
    // Keep the point in progress: a spend must not restart the partial regen tick.
    let mut taken_at = None;
    if resource_kind(res) == ResourceKind::Regen
        && res.regen_minutes > 0.0
        && snap.is_some()
        && projection.value < res.cap
    {
        let fraction = projection.precise - projection.precise.floor();
        if fraction > 1e-6 && fraction < 1.0 - 1e-6 {
            taken_at = Some(now - js_round(fraction * res.regen_minutes * MINUTE));
        }
    }
    EnergyWrite {
        value: js_max(0.0, js_min(res.cap, projection.value - js_round(amount))),
        reserve,
        taken_at,
        undo_value: projection.value,
        undo_reserve: reserve,
    }
}

/// `recordSnapshot`'s timestamp: a new reading always sorts after the bar's
/// latest real one, even within the same millisecond.
pub fn reading_taken_at(snapshots: &[Snapshot], resource_id: &str, at: f64, taken_at: Option<f64>) -> f64 {
    let previous = snapshots
        .iter()
        .filter(|s| s.resource_id == resource_id && !s.is_estimate())
        .map(|s| s.taken_at)
        .reduce(f64::max)
        .unwrap_or(0.0);
    js_max(taken_at.unwrap_or(at), previous + 1.0)
}
