//! A game's checklist for "now": each task with its period and completion (`checklist.ts`).

use std::collections::HashMap;

use crate::js::{collate, num_cmp};
use crate::periods::{ResetRules, task_next_reset, task_period_key};
use crate::tracking::{effective_count_target, effective_task_mode, effective_timer_duration_minutes};
use crate::types::{AppState, Cadence, Completion, Game, GameEvent, Task, TaskMode};

/// One task as the card shows it now.
#[derive(Debug, Clone, PartialEq)]
pub struct ChecklistItem {
    pub task_id: String,
    pub game_id: String,
    pub name: String,
    pub cadence: Cadence,
    pub period_key: String,
    /// When this period resets.
    pub reset_at: f64,
    pub done: bool,
    pub mode: TaskMode,
    pub count_done: f64,
    pub count_target: f64,
    pub timer_ends_at: Option<f64>,
    pub timer_running: bool,
    pub timer_ready: bool,
    pub timer_duration_minutes: f64,
    pub timer_step_minutes: Option<f64>,
    pub sort: f64,
    /// Pays the game's premium pull currency.
    pub core: bool,
    /// Where the task is done when that is outside the game.
    pub link: Option<&'static str>,
}

/// Check-in pages of preset tasks (`PRESETS[].tasks[].link` in `shared/src/presets.ts`, the source of truth).
const PRESET_TASK_LINKS: [(&str, &str); 3] = [
    (
        "genshin-hoyolab",
        "https://act.hoyolab.com/ys/event/signin-sea-v3/index.html?act_id=e202102251931481",
    ),
    (
        "hsr-hoyolab",
        "https://act.hoyolab.com/bbs/event/signin/hkrpg/index.html?act_id=e202303301540311",
    ),
    (
        "zzz-hoyolab",
        "https://act.hoyolab.com/bbs/event/signin/zzz/e202406031448091.html?act_id=e202406031448091",
    ),
];

pub fn preset_task_link(preset_task_key: Option<&str>) -> Option<&'static str> {
    let key = preset_task_key?;
    PRESET_TASK_LINKS
        .iter()
        .find(|(known, _)| *known == key)
        .map(|(_, link)| *link)
}

/// Generic words that would create false timeline matches ("cycle" appears everywhere).
const MATCH_STOPWORDS: [&str; 9] = [
    "the", "and", "per", "for", "with", "cycle", "event", "version", "weekly",
];

/// `name.toLowerCase().split(/[^a-z0-9]+/).filter(Boolean)`.
fn words(name: &str) -> Vec<String> {
    name.to_lowercase()
        .split(|c: char| !(c.is_ascii_lowercase() || c.is_ascii_digit()))
        .filter(|word| !word.is_empty())
        .map(str::to_owned)
        .collect()
}

fn match_tokens(name: &str) -> Vec<String> {
    words(name)
        .into_iter()
        .filter(|word| word.len() >= 3 && !MATCH_STOPWORDS.contains(&word.as_str()))
        .collect()
}

/// First letters of the alphabetic words: "Memory of Chaos 3.5" → "moc".
fn acronym_of(name: &str) -> String {
    words(name)
        .iter()
        .filter_map(|word| word.chars().next().filter(char::is_ascii_lowercase))
        .collect()
}

/// Does this timeline event belong to the task: its keyword, a shared long
/// token ("Hazard"), or a short task token read as the event's acronym ("MoC")?
fn event_matches_task(task: &Task, event: &GameEvent) -> bool {
    if let Some(keyword) = task
        .timeline_match
        .as_deref()
        .map(|k| crate::js::js_trim(k).to_lowercase())
    {
        if !keyword.is_empty() {
            return event.name.to_lowercase().contains(&keyword);
        }
    }
    let event_tokens = match_tokens(&event.name);
    if match_tokens(&task.name)
        .iter()
        .any(|token| event_tokens.contains(token))
    {
        return true;
    }
    let acronym = acronym_of(&event.name);
    if acronym.len() < 2 {
        return false;
    }
    words(&task.name)
        .iter()
        .any(|word| (2..=4).contains(&word.len()) && !MATCH_STOPWORDS.contains(&word.as_str()) && *word == acronym)
}

/// Shared lookups for building every game's checklist once.
pub struct ChecklistIndex<'a> {
    /// Live completions by id; the first of duplicate ids wins.
    pub completions: HashMap<&'a str, &'a Completion>,
    pub tasks_by_game: HashMap<&'a str, Vec<&'a Task>>,
    /// Live, unfinished events by game.
    pub events_by_game: HashMap<&'a str, Vec<&'a GameEvent>>,
}

pub fn build_checklist_index(state: &AppState) -> ChecklistIndex<'_> {
    let mut completions = HashMap::new();
    for completion in state.completions.iter().filter(|c| !c.deleted) {
        completions.entry(completion.id.as_str()).or_insert(completion);
    }
    let mut tasks_by_game: HashMap<&str, Vec<&Task>> = HashMap::new();
    for task in state.tasks.iter().filter(|t| !t.deleted) {
        tasks_by_game.entry(&task.game_id).or_default().push(task);
    }
    let mut events_by_game: HashMap<&str, Vec<&GameEvent>> = HashMap::new();
    for event in state.events.iter().filter(|e| !e.deleted && !e.done) {
        events_by_game.entry(&event.game_id).or_default().push(event);
    }
    ChecklistIndex {
        completions,
        tasks_by_game,
        events_by_game,
    }
}

pub fn completion_id(task_id: &str, period_key: &str) -> String {
    format!("{task_id}|{period_key}")
}

struct Progress {
    done: bool,
    count_done: f64,
    count_target: f64,
    timer_ends_at: Option<f64>,
}

fn completion_progress(index: &ChecklistIndex, task: &Task, period_key: &str, now: f64) -> Progress {
    let row = index.completions.get(completion_id(&task.id, period_key).as_str());
    let mode = effective_task_mode(task);
    let count_target = effective_count_target(task);
    let count_done = row.and_then(|r| r.count_done).unwrap_or(0.0);
    let timer_ends_at = task.timer_ends_at;
    let done = if mode == TaskMode::Timer && task.cadence == Cadence::Custom {
        // A personal cooldown follows its timer, even within one calendar period.
        timer_ends_at.is_some_and(|end| end > now)
    } else if mode == TaskMode::Count && row.and_then(|r| r.count_done).is_some() {
        // Targets can change after completion; only legacy rows lack a count.
        count_done >= count_target
    } else {
        // Checks, legacy counts and dispatches: the period's own row decides. A
        // dispatch that is back is work owed (`timer_ready`), not done.
        row.is_some_and(|r| r.done)
    };
    Progress {
        done,
        count_done,
        count_target,
        timer_ends_at,
    }
}

/// Every checklist item of a game now: core tasks first, then the player's order.
pub fn checklist_for(game: &Game, now: f64, index: &ChecklistIndex) -> Vec<ChecklistItem> {
    let rules = ResetRules::from(game);
    let no_events = Vec::new();
    let live_events = index.events_by_game.get(game.id.as_str()).unwrap_or(&no_events);
    let mut out = Vec::new();
    for task in index.tasks_by_game.get(game.id.as_str()).into_iter().flatten() {
        // Custom cycles follow the Timeline: the check lives inside the matching
        // window and hides between windows. Only windows that can still open
        // count; past or degenerate ones fall back to the internal interval.
        let mut matched = false;
        let mut active: Option<&GameEvent> = None;
        if task.cadence == Cadence::Custom && task.timeline_linked != Some(false) {
            for event in live_events {
                if !(event.end > now && event.end > event.start) || !event_matches_task(task, event) {
                    continue;
                }
                matched = true;
                // The soonest-ending open window wins; ties keep Timeline order.
                if event.start <= now && active.is_none_or(|current| event.end < current.end) {
                    active = Some(event);
                }
            }
        }
        let (period_key, reset_at) = if matched {
            let Some(window) = active else { continue };
            (format!("win:{}", window.id), window.end)
        } else {
            (task_period_key(&rules, task, now), task_next_reset(&rules, task, now))
        };
        let progress = completion_progress(index, task, &period_key, now);
        let timer_ends_at = progress.timer_ends_at;
        out.push(ChecklistItem {
            task_id: task.id.clone(),
            game_id: game.id.clone(),
            name: task.name.clone(),
            cadence: task.cadence,
            period_key,
            reset_at,
            done: progress.done,
            mode: effective_task_mode(task),
            count_done: progress.count_done,
            count_target: progress.count_target,
            timer_ends_at,
            timer_running: timer_ends_at.is_some_and(|end| end > now),
            timer_ready: timer_ends_at.is_some_and(|end| end <= now),
            timer_duration_minutes: effective_timer_duration_minutes(task),
            timer_step_minutes: task.timer_step_minutes,
            sort: task.sort,
            core: task.core,
            link: preset_task_link(task.preset_task_key.as_deref()),
        });
    }
    out.sort_by(|a, b| {
        b.core
            .cmp(&a.core)
            .then(num_cmp(a.sort, b.sort))
            .then_with(|| collate(&a.name, &b.name))
    });
    out
}

/// A daily "Tick all" can finish: plain checks, and dispatches that are back or idle.
pub fn is_tickable_daily(item: &ChecklistItem) -> bool {
    item.cadence == Cadence::Daily
        && !item.done
        && (item.mode == TaskMode::Check || (item.mode == TaskMode::Timer && !item.timer_running))
}
