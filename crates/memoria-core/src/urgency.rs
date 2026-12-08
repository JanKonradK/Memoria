//! Each game's time-sensitive actions, and games ordered by the soonest one (`urgency.ts`).

use std::collections::HashMap;

use crate::checklist::{ChecklistItem, build_checklist_index, checklist_for};
use crate::energy::{latest_snapshots, measured_snapshot, project_energy};
use crate::js::num_cmp;
use crate::periods::ResetRules;
use crate::tracking::resource_kind;
use crate::types::{AppState, Cadence, Game, GameEvent, Resource, ResourceKind, Snapshot};

/// The indexes every reader of one render shares; built once by [`build_urgency_context`].
pub struct UrgencyContext<'a> {
    pub snaps: HashMap<&'a str, &'a Snapshot>,
    pub checklist_by_game: HashMap<&'a str, Vec<ChecklistItem>>,
    /// Every resource row, live or not; readers apply their own filters.
    pub resources_by_game: HashMap<&'a str, Vec<&'a Resource>>,
    pub events_by_game: HashMap<&'a str, Vec<&'a GameEvent>>,
}

pub fn build_urgency_context<'a>(state: &'a AppState, now: f64, requested: Option<&'a Game>) -> UrgencyContext<'a> {
    let index = build_checklist_index(state);
    let mut checklist_by_game = HashMap::new();
    for game in state.games.iter().filter(|g| !g.deleted).chain(requested) {
        checklist_by_game
            .entry(game.id.as_str())
            .or_insert_with(|| checklist_for(game, now, &index));
    }
    let mut resources_by_game: HashMap<&str, Vec<&Resource>> = HashMap::new();
    for resource in &state.resources {
        resources_by_game.entry(&resource.game_id).or_default().push(resource);
    }
    let mut events_by_game: HashMap<&str, Vec<&GameEvent>> = HashMap::new();
    for event in &state.events {
        events_by_game.entry(&event.game_id).or_default().push(event);
    }
    UrgencyContext {
        snaps: latest_snapshots(&state.snapshots),
        checklist_by_game,
        resources_by_game,
        events_by_game,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActionKind {
    EnergyFull,
    EnergySoon,
    Daily,
    Weekly,
    Monthly,
    Custom,
    Event,
}

impl From<Cadence> for ActionKind {
    fn from(cadence: Cadence) -> Self {
        match cadence {
            Cadence::Daily => ActionKind::Daily,
            Cadence::Weekly => ActionKind::Weekly,
            Cadence::Monthly => ActionKind::Monthly,
            Cadence::Custom => ActionKind::Custom,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct NextAction {
    pub kind: ActionKind,
    pub game_id: String,
    /// The deadline; `now` for a bar already capped.
    pub at: f64,
    pub label: String,
}

/// All of one game's time-sensitive actions, soonest first.
pub fn game_actions(game: &Game, now: f64, ctx: &UrgencyContext) -> Vec<NextAction> {
    let rules = ResetRules::from(game);
    let mut actions = Vec::new();
    let action = |kind, at, label: String| NextAction {
        kind,
        game_id: game.id.clone(),
        at,
        label,
    };
    for res in ctx.resources_by_game.get(game.id.as_str()).into_iter().flatten() {
        if res.deleted || resource_kind(res) != ResourceKind::Regen {
            continue;
        }
        let snap = measured_snapshot(res, ctx.snaps.get(res.id.as_str()).copied());
        let projection = project_energy(res, snap, now, Some(&rules));
        if !projection.has_snapshot {
            continue;
        }
        if projection.is_full {
            actions.push(action(ActionKind::EnergyFull, now, format!("{} full", res.name)));
        } else if let Some(full_at) = projection.full_at {
            actions.push(action(ActionKind::EnergySoon, full_at, format!("{} caps", res.name)));
        }
    }
    for item in ctx
        .checklist_by_game
        .get(game.id.as_str())
        .into_iter()
        .flatten()
        .filter(|item| !item.done)
    {
        actions.push(action(
            item.cadence.into(),
            item.reset_at,
            format!("{} resets", item.name),
        ));
    }
    for event in ctx.events_by_game.get(game.id.as_str()).into_iter().flatten() {
        if event.deleted || event.done || !event.notify {
            continue;
        }
        if event.end > now && event.start <= now {
            actions.push(action(ActionKind::Event, event.end, format!("{} ends", event.name)));
        }
    }
    actions.sort_by(|a, b| num_cmp(a.at, b.at));
    actions
}

#[derive(Debug, Clone, PartialEq)]
pub struct GameUrgency<'a> {
    pub game: &'a Game,
    pub next: Option<NextAction>,
    pub actions: Vec<NextAction>,
}

/// Live games by urgency: soonest deadline first, ties by the player's order, paused last.
pub fn urgency_order<'a>(state: &'a AppState, now: f64, ctx: &UrgencyContext) -> Vec<GameUrgency<'a>> {
    let mut entries: Vec<GameUrgency> = state
        .games
        .iter()
        .filter(|game| !game.deleted)
        .map(|game| {
            let actions = if game.paused {
                Vec::new()
            } else {
                game_actions(game, now, ctx)
            };
            GameUrgency {
                game,
                next: actions.first().cloned(),
                actions,
            }
        })
        .collect();
    entries.sort_by(|a, b| {
        a.game.paused.cmp(&b.game.paused).then_with(|| {
            let at = |entry: &GameUrgency| entry.next.as_ref().map_or(f64::INFINITY, |next| next.at);
            num_cmp(at(a), at(b)).then(num_cmp(a.game.sort, b.game.sort))
        })
    });
    entries
}
