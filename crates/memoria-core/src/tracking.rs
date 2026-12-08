//! Legacy-row inference: what a resource or task is when the row does not say (`tracking.ts`).

use crate::js::is_js_whitespace;
use crate::types::{Resource, ResourceKind, Task, TaskMode};

const COUNTER_NAMES: [&str; 1] = ["condensed resin"];
const WEEKLY_NAMES: [&str; 1] = ["city stamina"];
const RESERVE_LABELS: [(&str, &str); 3] = [
    ("trailblaze power", "Reserve TB Power"),
    ("battery charge", "Backup Battery"),
    ("waveplates", "Waveplate Crystals"),
];

/// A resource's kind; legacy rows without one are inferred from the name and regen.
pub fn effective_resource_kind(kind: Option<ResourceKind>, name: &str, regen_minutes: f64) -> ResourceKind {
    if let Some(kind) = kind {
        return kind;
    }
    let regen = if regen_minutes > 0.0 {
        ResourceKind::Regen
    } else {
        ResourceKind::Counter
    };
    if name.is_empty() {
        return regen;
    }
    let lower = name.to_lowercase();
    if WEEKLY_NAMES.iter().any(|known| lower.contains(known)) {
        return ResourceKind::Weekly;
    }
    if regen_minutes <= 0.0 || COUNTER_NAMES.iter().any(|known| lower.contains(known)) {
        return ResourceKind::Counter;
    }
    ResourceKind::Regen
}

pub fn resource_kind(res: &Resource) -> ResourceKind {
    effective_resource_kind(res.kind, &res.name, res.regen_minutes)
}

/// Minutes per reserve point once the bar is capped: half speed by default.
pub fn effective_reserve_regen_minutes(res: &Resource) -> f64 {
    res.reserve_regen_minutes.unwrap_or(res.regen_minutes * 2.0)
}

/// The reserve's label: the row's own, else the known one for the bar's name.
pub fn effective_reserve_label(name: &str, reserve_cap: f64, reserve_label: Option<&str>) -> Option<String> {
    if let Some(label) = reserve_label.filter(|label| !label.is_empty()) {
        return Some(label.to_owned());
    }
    if reserve_cap <= 0.0 {
        return None;
    }
    let lower = name.to_lowercase();
    RESERVE_LABELS
        .iter()
        .find(|(key, _)| *key == lower)
        .map(|(_, label)| (*label).to_owned())
}

/// `name.match(/[×x]\s*(\d+)/i)`, else 3 for the legacy names that say "three runs" in words.
fn count_target_from_name(name: &str) -> Option<f64> {
    let chars: Vec<char> = name.chars().collect();
    for (index, c) in chars.iter().enumerate() {
        if !matches!(c, '×' | 'x' | 'X') {
            continue;
        }
        let rest = chars[index + 1..].iter().skip_while(|c| is_js_whitespace(**c));
        let digits: String = rest.take_while(|c| c.is_ascii_digit()).collect();
        if !digits.is_empty() {
            return digits.parse::<f64>().ok();
        }
    }
    let lower = name.to_lowercase();
    ["weekly boss", "echo of war", "anomaly pilgrimage"]
        .iter()
        .any(|known| lower.contains(known))
        .then_some(3.0)
}

pub fn effective_task_mode(task: &Task) -> TaskMode {
    if let Some(mode) = task.mode {
        return mode;
    }
    let lower = task.name.to_lowercase();
    if lower.contains("expedition") || lower.contains("assignment") {
        TaskMode::Timer
    } else if count_target_from_name(&task.name).is_some() {
        TaskMode::Count
    } else {
        TaskMode::Check
    }
}

pub fn effective_timer_duration_minutes(task: &Task) -> f64 {
    task.timer_duration_minutes.unwrap_or(20.0 * 60.0)
}

pub fn effective_count_target(task: &Task) -> f64 {
    task.count_target
        .or_else(|| count_target_from_name(&task.name))
        .unwrap_or(1.0)
}
