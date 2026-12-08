//! Test builders mirroring `shared/test/helpers.ts`.
#![allow(dead_code)]

use memoria_core::types::{
    AppState, Cadence, EventType, Game, GameEvent, Provenance, ProvenanceKind, Resource, Settings, Snapshot, Task,
};

pub const MIN: f64 = 60_000.0;
pub const HOUR: f64 = 3_600_000.0;
pub const DAY: f64 = 86_400_000.0;

/// Epoch ms of an ISO date-time read as UTC unless it carries an offset (`utc` in helpers.ts).
pub fn utc(iso: &str) -> f64 {
    let full = if iso.contains('Z') || iso.contains('+') {
        iso.to_owned()
    } else {
        format!("{iso}Z")
    };
    full.parse::<jiff::Timestamp>()
        .expect("a valid ISO instant")
        .as_millisecond() as f64
}

pub fn game() -> Game {
    Game {
        id: "g1".into(),
        name: "Testland".into(),
        short: "TL".into(),
        color: "#38bdf8".into(),
        icon: "⚔️".into(),
        preset_key: None,
        tz: "Etc/GMT-1".into(),
        daily_reset_hour: 4,
        weekly_reset_day: 1,
        monthly_reset_day: 1,
        paused: false,
        sort: 0.0,
        card_layout: None,
        deleted: false,
    }
}

pub fn game_with(id: &str, name: &str, tz: &str, daily_reset_hour: i64, sort: f64) -> Game {
    Game {
        id: id.into(),
        name: name.into(),
        tz: tz.into(),
        daily_reset_hour,
        sort,
        ..game()
    }
}

pub fn resource() -> Resource {
    Resource {
        id: "r1".into(),
        game_id: "g1".into(),
        name: "Resin".into(),
        cap: 200.0,
        regen_minutes: 8.0,
        reserve_cap: 0.0,
        reserve_regen_minutes: None,
        sort: 0.0,
        kind: None,
        reserve_label: None,
        deleted: false,
    }
}

pub fn snapshot(value: f64, taken_at: f64) -> Snapshot {
    Snapshot {
        id: "s1".into(),
        resource_id: "r1".into(),
        value,
        taken_at,
        reserve: None,
        provenance: None,
        deleted: false,
    }
}

pub fn estimate() -> Option<Provenance> {
    Some(Provenance {
        kind: ProvenanceKind::Estimate,
        provider: None,
        observed_at: 0.0,
        imported_at: 0.0,
    })
}

pub fn task() -> Task {
    Task {
        id: "t1".into(),
        game_id: "g1".into(),
        name: "Dailies".into(),
        cadence: Cadence::Daily,
        interval_days: 1.0,
        anchor_at: 0.0,
        sort: 0.0,
        mode: None,
        timer_duration_minutes: None,
        timer_step_minutes: None,
        timer_ends_at: None,
        count_target: None,
        timeline_linked: None,
        timeline_match: None,
        preset_task_key: None,
        core: false,
        deleted: false,
    }
}

pub fn task_with(id: &str, game_id: &str, name: &str, cadence: Cadence) -> Task {
    Task {
        id: id.into(),
        game_id: game_id.into(),
        name: name.into(),
        cadence,
        ..task()
    }
}

pub fn event() -> GameEvent {
    GameEvent {
        id: "e1".into(),
        game_id: "g1".into(),
        name: "Banner".into(),
        kind: EventType::Banner,
        start: 0.0,
        end: 0.0,
        daily_touch: false,
        notify: true,
        done: false,
        pinned: false,
        notes: String::new(),
        reward: None,
        source_key: None,
        deleted: false,
    }
}

pub fn state() -> AppState {
    AppState {
        settings: Settings::default(),
        ..AppState::default()
    }
}
