//! Today's steps: one ordered to-do list across every game for the next day (`today-steps.ts`).
//!
//! A step is something the player can do now that a clock will otherwise take
//! from them: a bar to spend before it caps, a daily (or a weekly due within the
//! day) before its reset, or an unfinished event before it ends. Further out,
//! the same facts are "This week": known, but nothing to do yet.
//!
//! The tone helpers at the end are the Today page's status badges
//! (`app/src/components/today/step-format.ts`).

use std::collections::{HashMap, HashSet};

use crate::checklist::ChecklistItem;
use crate::energy::{EnergyBank, energy_bank, measured_snapshot, project_energy};
use crate::js::{code_unit_cmp, collate, num_cmp};
use crate::periods::ResetRules;
use crate::quiet::{QuietWindow, act_by, morning_of, next_quiet_window, play_end};
use crate::tracking::resource_kind;
use crate::types::{AppState, Cadence, EventType, Game, GameEvent, ResourceKind, Settings};
use crate::urgency::{UrgencyContext, build_urgency_context};

const HOUR: f64 = 3_600_000.0;
/// Steps cover the next day; the day strip draws the same span.
pub const TODAY_STEPS_HOURS: f64 = 24.0;
const HORIZON: f64 = TODAY_STEPS_HOURS * HOUR;
const WEEK: f64 = 7.0 * 24.0 * HOUR;
/// Events of one game ending this close together are one step.
const EVENT_MERGE_MS: f64 = HOUR;
/// Strip markers this close together share one marker.
const MARK_MERGE_MS: f64 = 45.0 * 60_000.0;

#[derive(Debug, Clone, PartialEq)]
pub struct TodayStep {
    /// `energy:<resource>`, `task:<task>` or `event:<event>`.
    pub key: String,
    pub game_id: String,
    /// The deadline itself: the cap, the reset or the end. `now` for a full bar.
    pub at: f64,
    /// When it really has to be done: a deadline in quiet hours is due when they begin.
    pub act_by: f64,
    pub done: bool,
    pub kind: StepKind,
}

#[derive(Debug, Clone, PartialEq)]
pub enum StepKind {
    Energy(EnergyStep),
    Task(Box<ChecklistItem>),
    Event(EventStep),
}

#[derive(Debug, Clone, PartialEq)]
pub struct EnergyStep {
    pub resource_id: String,
    pub name: String,
    pub full: bool,
    pub value: f64,
    pub cap: f64,
    /// What banks the bar's overflow.
    pub bank: Option<EnergyBank>,
    /// Never read: the value is a placeholder.
    pub unmeasured: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct EventStep {
    pub event: GameEvent,
    /// Other unfinished events of the same game ending with this one.
    pub more: usize,
    pub also: Vec<GameEvent>,
}

impl TodayStep {
    fn rank(&self) -> u8 {
        match self.kind {
            StepKind::Energy(_) => 0,
            StepKind::Event(_) => 1,
            StepKind::Task(_) => 2,
        }
    }

    pub fn task(&self) -> Option<&ChecklistItem> {
        match &self.kind {
            StepKind::Task(item) => Some(item),
            _ => None,
        }
    }

    pub fn energy(&self) -> Option<&EnergyStep> {
        match &self.kind {
            StepKind::Energy(step) => Some(step),
            _ => None,
        }
    }

    pub fn event(&self) -> Option<&EventStep> {
        match &self.kind {
            StepKind::Event(step) => Some(step),
            _ => None,
        }
    }
}

/// - `Hour`: due within the hour, whatever it is.
/// - `Evening`: energy and events due before the next quiet hours begin.
/// - `Later`: energy and events due later (no quiet hours, or after them).
/// - `Reset`: tasks sharing one reset moment.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GroupKind {
    Hour,
    Evening,
    Later,
    Reset,
}

impl GroupKind {
    fn rank(self) -> u8 {
        match self {
            GroupKind::Hour => 0,
            GroupKind::Evening => 1,
            GroupKind::Later => 2,
            GroupKind::Reset => 3,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct TodayStepGroup {
    pub key: String,
    pub kind: GroupKind,
    /// The moment the group is named for: the hour's end, quiet hours' start, the reset.
    pub at: f64,
    pub steps: Vec<TodayStep>,
    /// The games in the group, in step order, once each.
    pub game_ids: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WeekKind {
    Weekly,
    Monthly,
    Cap,
    Event,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TodayWeekItem {
    pub key: String,
    pub kind: WeekKind,
    pub game_id: String,
    pub at: f64,
    /// Weeklies or monthlies left; 1 for anything else.
    pub left: u32,
    pub name: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MarkKind {
    Cap,
    Reset,
    Event,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TodayMark {
    pub at: f64,
    pub game_ids: Vec<String>,
    pub kinds: Vec<MarkKind>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TodayPlan {
    pub groups: Vec<TodayStepGroup>,
    /// Finished steps, in the order they would have been done.
    pub done: Vec<TodayStep>,
    pub week: Vec<TodayWeekItem>,
    pub marks: Vec<TodayMark>,
    /// Every other bar of an active game: unread, or not capping within the day. Never a step.
    pub other_bars: Vec<TodayStep>,
    /// The quiet hours the evening group runs up to, when they start within the day.
    pub quiet: Option<QuietWindow>,
    pub open: usize,
    pub total: usize,
    /// The end of the span the steps and the strip cover.
    pub until: f64,
}

fn hidden_on_card(game: &Game) -> HashSet<&str> {
    game.card_layout
        .iter()
        .flatten()
        .filter(|item| item.hidden)
        .map(|item| item.id.as_str())
        .collect()
}

fn compare_steps(sort_of: &HashMap<&str, f64>, a: &TodayStep, b: &TodayStep) -> std::cmp::Ordering {
    let game_sort = |step: &TodayStep| sort_of.get(step.game_id.as_str()).copied().unwrap_or(0.0);
    num_cmp(a.act_by, b.act_by)
        .then(num_cmp(a.at, b.at))
        .then(a.rank().cmp(&b.rank()))
        .then_with(|| match (a.task(), b.task()) {
            (Some(x), Some(y)) => y.core.cmp(&x.core),
            _ => std::cmp::Ordering::Equal,
        })
        .then_with(|| num_cmp(game_sort(a), game_sort(b)))
        .then_with(|| match (a.task(), b.task()) {
            (Some(x), Some(y)) => num_cmp(x.sort, y.sort),
            _ => std::cmp::Ordering::Equal,
        })
        .then_with(|| code_unit_cmp(&a.key, &b.key))
}

struct Parts {
    steps: Vec<TodayStep>,
    week: Vec<TodayWeekItem>,
}

fn energy_steps(
    settings: &Settings,
    game: &Game,
    now: f64,
    ctx: &UrgencyContext,
    hidden: &HashSet<&str>,
) -> (Parts, Vec<TodayStep>) {
    let rules = ResetRules::from(game);
    let (mut steps, mut week, mut other) = (Vec::new(), Vec::new(), Vec::new());
    let all = ctx.resources_by_game.get(game.id.as_str()).cloned().unwrap_or_default();
    let mut resources: Vec<_> = all
        .iter()
        .copied()
        .filter(|res| {
            !res.deleted
                && resource_kind(res) == ResourceKind::Regen
                && !hidden.contains(format!("resource:{}", res.id).as_str())
        })
        .collect();
    resources.sort_by(|a, b| num_cmp(a.sort, b.sort));
    for res in resources {
        let projection = project_energy(
            res,
            measured_snapshot(res, ctx.snaps.get(res.id.as_str()).copied()),
            now,
            Some(&rules),
        );
        let bank = || energy_bank(res, &projection, &all, &ctx.snaps, now, Some(&rules));
        let at = if !projection.has_snapshot {
            None
        } else if projection.is_full {
            Some(now)
        } else {
            projection.full_at
        };
        let step =
            |at: f64, act_by: f64, full: bool, value: f64, bank: Option<EnergyBank>, unmeasured: bool| TodayStep {
                key: format!("energy:{}", res.id),
                game_id: game.id.clone(),
                at,
                act_by,
                done: false,
                kind: StepKind::Energy(EnergyStep {
                    resource_id: res.id.clone(),
                    name: res.name.clone(),
                    full,
                    value,
                    cap: res.cap,
                    bank,
                    unmeasured,
                }),
            };
        if at.is_none_or(|at| at - now > HORIZON) {
            let later = at.unwrap_or(now + HORIZON + 1.0);
            let value = if projection.has_snapshot { projection.value } else { 0.0 };
            let banked = if projection.has_snapshot { bank() } else { None };
            other.push(step(later, later, false, value, banked, !projection.has_snapshot));
        }
        let Some(at) = at else { continue };
        if at - now <= HORIZON {
            let due = if projection.is_full {
                now
            } else {
                act_by(settings, at, now)
            };
            steps.push(step(at, due, projection.is_full, projection.value, bank(), false));
        } else if at - now <= WEEK {
            week.push(TodayWeekItem {
                key: format!("cap:{}", res.id),
                kind: WeekKind::Cap,
                game_id: game.id.clone(),
                at,
                left: 1,
                name: res.name.clone(),
            });
        }
    }
    (Parts { steps, week }, other)
}

fn task_steps(settings: &Settings, game: &Game, now: f64, ctx: &UrgencyContext, hidden: &HashSet<&str>) -> Parts {
    let mut steps = Vec::new();
    let mut later: Vec<TodayWeekItem> = Vec::new();
    for item in ctx.checklist_by_game.get(game.id.as_str()).into_iter().flatten() {
        if hidden.contains(format!("task:{}", item.task_id).as_str()) {
            continue;
        }
        let left = item.reset_at - now;
        if item.cadence == Cadence::Daily || left <= HORIZON {
            steps.push(TodayStep {
                key: format!("task:{}", item.task_id),
                game_id: game.id.clone(),
                at: item.reset_at,
                act_by: act_by(settings, item.reset_at, now),
                done: item.done,
                kind: StepKind::Task(Box::new(item.clone())),
            });
        } else if !item.done && left <= WEEK && matches!(item.cadence, Cadence::Weekly | Cadence::Monthly) {
            let key = format!(
                "{}:{}:{}",
                item.cadence.as_str(),
                game.id,
                crate::js::js_number_string(item.reset_at)
            );
            match later.iter_mut().find(|row| row.key == key) {
                Some(row) => row.left += 1,
                None => later.push(TodayWeekItem {
                    key,
                    kind: if item.cadence == Cadence::Weekly {
                        WeekKind::Weekly
                    } else {
                        WeekKind::Monthly
                    },
                    game_id: game.id.clone(),
                    at: item.reset_at,
                    left: 1,
                    name: item.name.clone(),
                }),
            }
        }
    }
    Parts { steps, week: later }
}

fn event_steps(settings: &Settings, game: &Game, now: f64, ctx: &UrgencyContext) -> Parts {
    let (mut steps, mut week, mut due) = (Vec::new(), Vec::new(), Vec::new());
    for event in ctx.events_by_game.get(game.id.as_str()).into_iter().flatten() {
        // Only events and custom ones are things a player finishes.
        if event.deleted || !event.notify || !matches!(event.kind, EventType::Event | EventType::Custom) {
            continue;
        }
        if event.start > now || event.end <= now {
            continue;
        }
        let left = event.end - now;
        if left <= HORIZON {
            if event.done {
                steps.push(event_step(settings, event, now, &[], true));
            } else {
                due.push(*event);
            }
        } else if !event.done && left <= WEEK {
            week.push(TodayWeekItem {
                key: format!("event:{}", event.id),
                kind: WeekKind::Event,
                game_id: game.id.clone(),
                at: event.end,
                left: 1,
                name: event.name.clone(),
            });
        }
    }
    // Pinned first among those ending together: the one the player meant to do leads.
    due.sort_by(|a, b| {
        num_cmp(a.end, b.end)
            .then(b.pinned.cmp(&a.pinned))
            .then_with(|| collate(&a.name, &b.name))
    });
    let mut index = 0;
    while index < due.len() {
        let lead = due[index];
        let mut next = index + 1;
        while next < due.len() && due[next].end - lead.end <= EVENT_MERGE_MS {
            next += 1;
        }
        steps.push(event_step(settings, lead, now, &due[index + 1..next], false));
        index = next;
    }
    Parts { steps, week }
}

fn event_step(settings: &Settings, event: &GameEvent, now: f64, also: &[&GameEvent], done: bool) -> TodayStep {
    // An end in the small hours has to be met the evening before, by midnight.
    let last = play_end(event.end, &settings.local_tz, morning_of(settings));
    let deadline = if last > now { last } else { event.end };
    TodayStep {
        key: format!("event:{}", event.id),
        game_id: event.game_id.clone(),
        at: event.end,
        act_by: crate::js::js_min(act_by(settings, event.end, now), deadline),
        done,
        kind: StepKind::Event(EventStep {
            event: event.clone(),
            more: also.len(),
            also: also.iter().map(|e| (*e).clone()).collect(),
        }),
    }
}

fn group_for(step: &TodayStep, now: f64, quiet: Option<QuietWindow>) -> (String, GroupKind) {
    if step.act_by - now <= HOUR {
        return ("hour".into(), GroupKind::Hour);
    }
    if step.task().is_some() {
        return (
            format!("reset:{}", crate::js::js_number_string(step.at)),
            GroupKind::Reset,
        );
    }
    match quiet {
        Some(window) if step.act_by <= window.start => ("evening".into(), GroupKind::Evening),
        _ => ("later".into(), GroupKind::Later),
    }
}

fn strip_marks(steps: &[&TodayStep], now: f64, until: f64) -> Vec<TodayMark> {
    let mut points: Vec<(f64, &str, MarkKind)> = Vec::new();
    let mut seen = HashSet::new();
    for step in steps {
        if step.at <= now || step.at > until {
            continue;
        }
        let kind = match step.kind {
            StepKind::Energy(_) => MarkKind::Cap,
            StepKind::Task(_) => MarkKind::Reset,
            StepKind::Event(_) => MarkKind::Event,
        };
        // One reset per game and moment, however many of its tasks share it.
        if seen.insert((kind as u8, step.game_id.as_str(), step.at.to_bits())) {
            points.push((step.at, &step.game_id, kind));
        }
    }
    points.sort_by(|a, b| num_cmp(a.0, b.0));
    let mut marks: Vec<TodayMark> = Vec::new();
    for (at, game_id, kind) in points {
        match marks.last_mut() {
            Some(last) if at - last.at <= MARK_MERGE_MS => {
                if !last.game_ids.iter().any(|id| id == game_id) {
                    last.game_ids.push(game_id.to_owned());
                }
                if !last.kinds.contains(&kind) {
                    last.kinds.push(kind);
                }
            }
            _ => marks.push(TodayMark {
                at,
                game_ids: vec![game_id.to_owned()],
                kinds: vec![kind],
            }),
        }
    }
    marks
}

/// Every game's steps for the next day, ordered by deadline and grouped. Paused games are left out.
pub fn today_steps(state: &AppState, now: f64) -> TodayPlan {
    today_steps_with(state, now, &build_urgency_context(state, now, None))
}

/// [`today_steps`] on a context the caller already built for this render.
pub fn today_steps_with(state: &AppState, now: f64, ctx: &UrgencyContext) -> TodayPlan {
    let settings = &state.settings;
    let until = now + HORIZON;
    let games: Vec<&Game> = state
        .games
        .iter()
        .filter(|game| !game.deleted && !game.paused)
        .collect();
    let sort_of: HashMap<&str, f64> = games.iter().map(|game| (game.id.as_str(), game.sort)).collect();
    let (mut all, mut week, mut other_bars) = (Vec::new(), Vec::new(), Vec::new());
    for game in &games {
        let hidden = hidden_on_card(game);
        let (energy, other) = energy_steps(settings, game, now, ctx, &hidden);
        other_bars.extend(other);
        for part in [
            energy,
            task_steps(settings, game, now, ctx, &hidden),
            event_steps(settings, game, now, ctx),
        ] {
            all.extend(part.steps);
            week.extend(part.week);
        }
    }
    all.sort_by(|a, b| compare_steps(&sort_of, a, b));

    let quiet = next_quiet_window(settings, now).filter(|window| window.start <= until);
    let mut groups: Vec<TodayStepGroup> = Vec::new();
    let mut done = Vec::new();
    for step in &all {
        if step.done {
            done.push(step.clone());
            continue;
        }
        let (key, kind) = group_for(step, now, quiet);
        let position = match groups.iter().position(|group| group.key == key) {
            Some(position) => position,
            None => {
                let at = match kind {
                    GroupKind::Hour => now + HOUR,
                    GroupKind::Evening => quiet.map_or(step.act_by, |window| window.start),
                    GroupKind::Reset => step.at,
                    GroupKind::Later => step.act_by,
                };
                groups.push(TodayStepGroup {
                    key,
                    kind,
                    at,
                    steps: Vec::new(),
                    game_ids: Vec::new(),
                });
                groups.len() - 1
            }
        };
        let group = &mut groups[position];
        group.steps.push(step.clone());
        if !group.game_ids.contains(&step.game_id) {
            group.game_ids.push(step.game_id.clone());
        }
    }
    // A group goes where its first step falls due, so the list reads soonest
    // first even where an evening opening at 19:59 runs past a reset at 20:00.
    let band = |kind: GroupKind| if kind == GroupKind::Hour { 0 } else { 1 };
    groups.sort_by(|a, b| {
        band(a.kind)
            .cmp(&band(b.kind))
            .then(num_cmp(a.steps[0].act_by, b.steps[0].act_by))
            .then(a.kind.rank().cmp(&b.kind.rank()))
            .then(num_cmp(a.at, b.at))
    });
    week.sort_by(|a, b| num_cmp(a.at, b.at).then_with(|| code_unit_cmp(&a.key, &b.key)));
    other_bars.sort_by(|a, b| {
        let sort = |step: &TodayStep| sort_of.get(step.game_id.as_str()).copied().unwrap_or(0.0);
        num_cmp(sort(a), sort(b))
    });
    let open_steps: Vec<&TodayStep> = all.iter().filter(|step| !step.done).collect();
    TodayPlan {
        marks: strip_marks(&open_steps, now, until),
        open: open_steps.len(),
        total: all.len(),
        groups,
        done,
        week,
        other_bars,
        quiet,
        until,
    }
}

/// A countdown's tone: rose within the hour, amber before quiet hours or within a few hours.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepTone {
    /// A bar already full: regen is being wasted now.
    Danger,
    Rose,
    Warn,
    Calm,
}

/// `stepTone` (step-format.ts): the badge colour of one step.
pub fn step_tone(step: &TodayStep, group: &TodayStepGroup, settings: &Settings, now: f64) -> StepTone {
    if step.energy().is_some_and(|energy| energy.full) {
        return StepTone::Danger;
    }
    let left = if step.done {
        step.at
    } else {
        act_by(settings, step.at, now)
    } - now;
    if left <= HOUR {
        StepTone::Rose
    } else if group.kind == GroupKind::Evening || left < 8.0 * HOUR {
        StepTone::Warn
    } else {
        StepTone::Calm
    }
}

/// `groupTone`: the hour is rose, the evening amber, the rest calm.
pub fn group_tone(group: &TodayStepGroup) -> StepTone {
    match group.kind {
        GroupKind::Hour => StepTone::Rose,
        GroupKind::Evening => StepTone::Warn,
        _ => StepTone::Calm,
    }
}

/// `cadenceNoun`: "daily" / "dailies", and "cycle" for a custom cadence.
pub fn cadence_noun(cadence: Cadence, count: usize) -> &'static str {
    let (one, many) = match cadence {
        Cadence::Daily => ("daily", "dailies"),
        Cadence::Weekly => ("weekly", "weeklies"),
        Cadence::Monthly => ("monthly", "monthlies"),
        Cadence::Custom => ("cycle", "cycles"),
    };
    if count == 1 { one } else { many }
}

/// `listNames`: "Genshin, ZZZ and HSR".
pub fn list_names(names: &[&str]) -> String {
    match names {
        [] => String::new(),
        [one] => (*one).to_owned(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}
