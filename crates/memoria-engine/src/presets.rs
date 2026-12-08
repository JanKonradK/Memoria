//! The built-in game presets (`presets.ts`). The data is `presets.json`,
//! generated from `PRESETS` so the two cannot drift; the lookups are ported.

use std::collections::HashSet;
use std::sync::OnceLock;

use memoria_core::types::{Cadence, ResourceKind, TaskMode};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PresetResource {
    pub name: String,
    pub cap: f64,
    pub regen_minutes: f64,
    pub reserve_cap: f64,
    /// Minutes per reserve point once the bar is capped; None for the 2 × regenMinutes default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reserve_regen_minutes: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<ResourceKind>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reserve_label: Option<String>,
    /// Ask the user for their own cap when adding (account-dependent caps).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt_cap: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PresetChip {
    pub label: String,
    pub delta: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PresetTask {
    /// Stable slug of the routine, unique within its preset and never edited.
    pub key: String,
    pub name: String,
    pub cadence: Cadence,
    /// A page the task is done on, outside the game.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub interval_days: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<TaskMode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timer_duration_minutes: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timer_step_minutes: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub count_target: Option<f64>,
    /// Pays the game's premium pull currency.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub core: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeline_linked: Option<bool>,
    /// A verified start of one game-wide cycle (UTC epoch ms).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anchor_at: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GamePreset {
    pub key: String,
    pub name: String,
    pub short: String,
    pub color: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color2: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color3: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title_font: Option<String>,
    pub icon: String,
    /// `pc`, `mobile` or `both`.
    pub platform: String,
    pub tz: String,
    pub daily_reset_hour: i64,
    /// ISO weekday, 1 = Monday.
    pub weekly_reset_day: i64,
    pub monthly_reset_day: i64,
    pub resources: Vec<PresetResource>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chips: Option<Vec<PresetChip>>,
    pub tasks: Vec<PresetTask>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
    /// Executable names (no .exe, case-insensitive) for play detection.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub process_names: Option<Vec<String>>,
}

/// `PRESETS`.
pub fn presets() -> &'static [GamePreset] {
    static PRESETS: OnceLock<Vec<GamePreset>> = OnceLock::new();
    PRESETS.get_or_init(|| serde_json::from_str(include_str!("presets.json")).expect("presets.json is valid"))
}

/// A server zone the picker offers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TzOption {
    pub label: &'static str,
    pub tz: &'static str,
}

/// `SERVER_TZ_OPTIONS`: every zone once, since the picker is keyed by zone.
pub const SERVER_TZ_OPTIONS: [TzOption; 12] = [
    TzOption {
        label: "HoYo/Kuro America (UTC-5)",
        tz: "Etc/GMT+5",
    },
    TzOption {
        label: "HoYo/Kuro Europe (UTC+1)",
        tz: "Etc/GMT-1",
    },
    TzOption {
        label: "HoYo/Kuro/Infold Asia (UTC+8)",
        tz: "Etc/GMT-8",
    },
    TzOption {
        label: "Infold Europe (UTC+2)",
        tz: "Etc/GMT-2",
    },
    TzOption {
        label: "Infold America (UTC-7)",
        tz: "Etc/GMT+7",
    },
    TzOption {
        label: "NIKKE, all regions, and CookieRun: Crumble (UTC+9)",
        tz: "Etc/GMT-9",
    },
    TzOption {
        label: "Umamusume Global (UTC+0)",
        tz: "Etc/GMT",
    },
    TzOption {
        label: "UTC",
        tz: "Etc/UTC",
    },
    TzOption {
        label: "US Pacific (DST)",
        tz: "America/Los_Angeles",
    },
    TzOption {
        label: "US Eastern (DST)",
        tz: "America/New_York",
    },
    TzOption {
        label: "Japan (UTC+9)",
        tz: "Asia/Tokyo",
    },
    TzOption {
        label: "Central Europe (DST)",
        tz: "Europe/Warsaw",
    },
];

/// Old badges a renamed legacy account (no `presetKey`) may still carry.
const LEGACY_PRESET_SHORTS: [(&str, &[&str]); 1] = [("genshin", &["gi"])];

/// `presetForGame`: by stored key, then badge, then a legacy badge, then name.
pub fn preset_for_game(name: &str, short: &str, preset_key: Option<&str>) -> Option<&'static GamePreset> {
    let short = short.trim().to_lowercase();
    let name = name.trim().to_lowercase();
    let all = presets();
    all.iter()
        .find(|preset| Some(preset.key.as_str()) == preset_key)
        .or_else(|| all.iter().find(|preset| preset.short.to_lowercase() == short))
        .or_else(|| {
            all.iter().find(|preset| {
                LEGACY_PRESET_SHORTS
                    .iter()
                    .any(|(key, shorts)| *key == preset.key && shorts.contains(&short.as_str()))
            })
        })
        .or_else(|| all.iter().find(|preset| preset.name.to_lowercase() == name))
}

/// A task the game already has, as `missingPresetTasks` reads it.
#[derive(Debug, Clone, Copy, Default)]
pub struct ExistingTask<'a> {
    pub name: &'a str,
    pub preset_task_key: Option<&'a str>,
}

/// `missingPresetTasks`: preset routines the game has not got, by key and then
/// by name. Deleted tasks count as present: the user removed them on purpose.
pub fn missing_preset_tasks(
    name: &str,
    short: &str,
    preset_key: Option<&str>,
    existing: &[ExistingTask],
) -> Vec<&'static PresetTask> {
    let Some(preset) = preset_for_game(name, short, preset_key) else {
        return Vec::new();
    };
    let have_keys: HashSet<&str> = existing
        .iter()
        .filter_map(|task| task.preset_task_key.filter(|key| !key.is_empty()))
        .collect();
    let have_names: HashSet<String> = existing.iter().map(|task| task.name.trim().to_lowercase()).collect();
    preset
        .tasks
        .iter()
        .filter(|task| !have_keys.contains(task.key.as_str()) && !have_names.contains(&task.name.trim().to_lowercase()))
        .collect()
}

/// `presetTaskAnchor`: the verified game-wide anchor, else `at`.
pub fn preset_task_anchor(anchor_at: Option<f64>, at: f64) -> f64 {
    anchor_at.filter(|anchor| anchor.is_finite()).unwrap_or(at)
}

/// `presetTaskLink`: the page a preset task is done on, by its key.
pub fn preset_task_link(preset_task_key: Option<&str>) -> Option<&'static str> {
    let key = preset_task_key.filter(|key| !key.is_empty())?;
    presets()
        .iter()
        .flat_map(|preset| &preset.tasks)
        .find(|task| task.key == key)
        .and_then(|task| task.link.as_deref())
}

#[cfg(test)]
mod tests {
    use super::*;
    use regex::Regex;

    fn preset(key: &str) -> &'static GamePreset {
        presets().iter().find(|preset| preset.key == key).unwrap()
    }

    #[test]
    fn lists_each_server_zone_once() {
        let zones: HashSet<_> = SERVER_TZ_OPTIONS.iter().map(|option| option.tz).collect();
        assert_eq!(zones.len(), SERVER_TZ_OPTIONS.len());
    }

    #[test]
    fn ships_editable_defaults_for_every_title() {
        assert!(presets().len() >= 5);
        for preset in presets() {
            assert!(!preset.key.is_empty() && !preset.name.is_empty() && !preset.short.is_empty());
            assert!(!preset.resources.is_empty());
            assert!(preset.tz.starts_with("Etc/GMT"), "{}", preset.tz);
            for resource in &preset.resources {
                assert!(resource.cap > 0.0 && resource.regen_minutes >= 0.0);
            }
        }
    }

    #[test]
    fn carries_a_real_routine_with_one_core_daily() {
        for preset in presets() {
            let weekly = preset
                .tasks
                .iter()
                .filter(|task| task.cadence == Cadence::Weekly)
                .count();
            assert!(preset.tasks.len() >= 4, "{} tasks", preset.short);
            assert!(weekly >= 1, "{} weeklies", preset.short);
            let names: HashSet<_> = preset.tasks.iter().map(|task| &task.name).collect();
            assert_eq!(names.len(), preset.tasks.len());
            let core_dailies = preset
                .tasks
                .iter()
                .filter(|task| task.core == Some(true) && task.cadence == Cadence::Daily)
                .count();
            assert_eq!(core_dailies, 1, "{} core dailies", preset.short);
        }
    }

    #[test]
    fn tracks_the_crystalfly_trap_as_a_personal_cooldown() {
        let task = preset("genshin")
            .tasks
            .iter()
            .find(|task| task.key == "genshin-crystalfly");
        let expected: PresetTask = serde_json::from_value(serde_json::json!({
            "key": "genshin-crystalfly",
            "name": "Crystalfly Trap",
            "cadence": "custom",
            "intervalDays": 7,
            "mode": "timer",
            "timerDurationMinutes": 10080,
            "timerStepMinutes": 720,
            "timelineLinked": false,
        }))
        .unwrap();
        assert_eq!(task, Some(&expected));
    }

    #[test]
    fn keys_are_stable_slugs_unique_across_presets() {
        let slug = Regex::new("^[a-z0-9]+(?:-[a-z0-9]+)*$").unwrap();
        let mut seen = HashSet::new();
        for task in presets().iter().flat_map(|preset| &preset.tasks) {
            assert!(slug.is_match(&task.key), "{}", task.key);
            assert!(seen.insert(task.key.as_str()), "duplicate key {}", task.key);
        }
    }

    #[test]
    fn never_names_one_activity_on_two_rows() {
        let distinctive = Regex::new("[A-Z][A-Za-z]{3,}").unwrap();
        let generic: HashSet<&str> = [
            "Daily",
            "Weekly",
            "Monthly",
            "Free",
            "Full",
            "Home",
            "Club",
            "Shop",
            "Team",
            "Stock",
            "Outpost",
            "Trial",
            "Trials",
            "Points",
            "Missions",
            "Mission",
            "Boss",
            "Bosses",
            "Challenge",
            "Challenges",
            "Commissions",
            "Agenda",
            "Activity",
            "Training",
            "Race",
            "Operation",
            "Exchange",
            "Selection",
            "Room",
            "Board",
            "Power",
            "Reserve",
            "Cores",
        ]
        .into();
        for preset in presets() {
            let mut owner = std::collections::HashMap::new();
            for task in &preset.tasks {
                let terms: HashSet<&str> = distinctive.find_iter(&task.name).map(|m| m.as_str()).collect();
                for term in terms.into_iter().filter(|term| !generic.contains(term)) {
                    assert!(
                        owner.insert(term, &task.name).is_none(),
                        "{}: {term} names two rows",
                        preset.short
                    );
                }
            }
        }
    }

    #[test]
    fn never_ships_a_task_playing_completes() {
        let banned = Regex::new("(?i)^spend |battle pass|nameless honor").unwrap();
        let owned = [
            "spiral abyss",
            "imaginarium theater",
            "stygian",
            "shiyu",
            "deadly assault",
            "beyond the rails",
        ];
        for task in presets().iter().flat_map(|preset| &preset.tasks) {
            assert!(!banned.is_match(&task.name), "{}", task.name);
            let lower = task.name.to_lowercase();
            assert!(!owned.iter().any(|window| lower.contains(window)), "{}", task.name);
        }
    }

    #[test]
    fn matches_by_key_then_badge_then_name() {
        assert_eq!(preset("genshin").short, "Genshin");
        let key = |name, short, preset_key| preset_for_game(name, short, preset_key).map(|p| p.key.as_str());
        assert_eq!(key("My renamed account", "GI-EU", Some("genshin")), Some("genshin"));
        assert_eq!(key("Whatever I renamed it", "gi", None), Some("genshin"));
        assert_eq!(key("Genshin Impact", "ZZ9", None), Some("genshin"));
        assert_eq!(key("Some Other Game", "SOG", None), None);
    }

    #[test]
    fn returns_only_what_the_game_has_not_got() {
        let genshin = preset("genshin");
        let existing: Vec<_> = genshin.tasks[..3]
            .iter()
            .map(|task| ExistingTask {
                name: &task.name,
                preset_task_key: None,
            })
            .collect();
        let missing = missing_preset_tasks("Genshin Impact", "GI", None, &existing);
        assert_eq!(missing.len(), genshin.tasks.len() - 3);
        assert!(!missing.iter().any(|task| task.name == genshin.tasks[0].name));

        let deleted = [ExistingTask {
            name: &genshin.tasks[0].name,
            preset_task_key: None,
        }];
        let missing = missing_preset_tasks("Genshin Impact", "GI", None, &deleted);
        assert!(!missing.iter().any(|task| task.name == genshin.tasks[0].name));

        let all: Vec<_> = genshin
            .tasks
            .iter()
            .map(|task| ExistingTask {
                name: &task.name,
                preset_task_key: None,
            })
            .collect();
        assert!(missing_preset_tasks("Genshin Impact", "GI", None, &all).is_empty());
    }

    #[test]
    fn does_not_offer_a_renamed_routine_again() {
        let renamed: Vec<_> = preset("genshin")
            .tasks
            .iter()
            .map(|task| (format!("{} (my own wording)", task.name), task.key.as_str()))
            .collect();
        let existing: Vec<_> = renamed
            .iter()
            .map(|(name, key)| ExistingTask {
                name,
                preset_task_key: Some(key),
            })
            .collect();
        assert!(missing_preset_tasks("Genshin Impact", "GI", None, &existing).is_empty());
    }

    #[test]
    fn anchors_only_the_verified_nte_fund() {
        let nte = preset("nte");
        let fund = nte.tasks.iter().find(|task| task.key == "nte-tycoon-fund").unwrap();
        let anchor = 1_794_196_800_000.0; // 2026-11-09T04:00:00Z
        assert_eq!(fund.anchor_at, Some(anchor));
        assert_eq!(nte.tz, "Etc/GMT-1");
        let later = 1_795_406_400_000.0; // 2026-11-23T04:00:00Z
        assert_eq!((later - anchor) % (fund.interval_days.unwrap() * 86_400_000.0), 0.0);
        assert_eq!(preset_task_anchor(fund.anchor_at, 123.0), anchor);
        assert_eq!(preset_task_anchor(None, 123.0), 123.0);
        let anchored: Vec<_> = presets()
            .iter()
            .flat_map(|preset| &preset.tasks)
            .filter(|task| task.anchor_at.is_some())
            .map(|task| task.key.as_str())
            .collect();
        assert_eq!(anchored, ["nte-tycoon-fund"]);
    }

    #[test]
    fn links_tasks_to_their_pages() {
        let linked = presets()
            .iter()
            .flat_map(|preset| &preset.tasks)
            .find(|task| task.link.is_some())
            .unwrap();
        assert_eq!(preset_task_link(Some(&linked.key)), linked.link.as_deref());
        assert_eq!(preset_task_link(None), None);
        assert_eq!(preset_task_link(Some("")), None);
    }
}
