//! Today Steps for the slice: sample games, their bars and dailies, the store
//! mutations Today calls (set a reading, +20, full, tick a daily), and the
//! plan the list renders, grouped as shared/src/today-steps.ts groups it.

use jiff::tz::TimeZone;

use crate::energy::{self, Bar, DAY, HOUR, MINUTE, Reading};

/// A game, with the identity colours Today paints its rows in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Game {
    pub id: &'static str,
    pub name: &'static str,
    pub short: &'static str,
    pub monogram: &'static str,
    /// The row's wash and the tick, on a dark ground.
    pub ink: &'static str,
    /// The same on a light ground, where the raw colour cannot hold 3:1.
    pub ink_light: &'static str,
    /// The second colour: what banks the bar.
    pub support: &'static str,
    /// The server's fixed UTC offset and daily reset hour.
    pub offset_hours: i8,
    pub reset_hour: u8,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Resource {
    pub id: &'static str,
    pub game: &'static str,
    pub name: &'static str,
    pub bar: Bar,
    pub reserve_label: Option<&'static str>,
    pub reading: Reading,
}

/// A stock the player crafts from a bar of the same name (Condensed Resin).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Counter {
    pub id: &'static str,
    pub game: &'static str,
    pub name: &'static str,
    pub cap: u32,
    pub value: Option<u32>,
}

/// A daily, due at its game's next reset.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Task {
    pub id: &'static str,
    pub game: &'static str,
    pub name: &'static str,
    pub done: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Today {
    pub games: Vec<Game>,
    pub resources: Vec<Resource>,
    pub counters: Vec<Counter>,
    pub tasks: Vec<Task>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BankKind {
    Reserve,
    Counter,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bank {
    pub kind: BankKind,
    pub label: &'static str,
    pub value: Option<u32>,
    pub cap: u32,
    pub full: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StepKind {
    Energy {
        resource: &'static str,
        name: &'static str,
        value: u32,
        cap: u32,
        full: bool,
        bank: Option<Bank>,
    },
    Task {
        task: &'static str,
        name: &'static str,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Step {
    pub key: String,
    /// Index into `Today::games`.
    pub game: usize,
    pub kind: StepKind,
    pub at: i64,
    /// When it really has to be done: now for a capped bar.
    pub act_by: i64,
    pub done: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GroupKind {
    Hour,
    Reset,
    Later,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Group {
    pub key: String,
    pub kind: GroupKind,
    pub at: i64,
    pub steps: Vec<Step>,
    pub games: Vec<usize>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Plan {
    pub groups: Vec<Group>,
    pub done: Vec<Step>,
    /// Bars not due within the day.
    pub other: Vec<Step>,
}

/// A countdown's tone: rose within the hour, amber within a few, else quiet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Danger,
    Rose,
    Warn,
    Calm,
}

impl Tone {
    pub fn data(self) -> &'static str {
        match self {
            Self::Danger => "danger",
            Self::Rose => "rose",
            Self::Warn => "warn",
            Self::Calm => "calm",
        }
    }
}

impl Step {
    /// What the step is: the thing itself, never an instruction.
    pub fn what(&self) -> &'static str {
        match &self.kind {
            StepKind::Energy { name, .. } | StepKind::Task { name, .. } => name,
        }
    }

    /// The few words after the name, only where the row's figures do not say it.
    pub fn why(&self, group: GroupKind) -> String {
        match &self.kind {
            StepKind::Energy {
                value,
                cap,
                full: false,
                ..
            } => format!("{} to full", cap.saturating_sub(*value)),
            StepKind::Energy { bank: Some(bank), .. } if bank.kind == BankKind::Reserve && !bank.full => {
                format!("full → {}", bank.label)
            }
            StepKind::Energy { .. } => "full".into(),
            StepKind::Task { .. } if group == GroupKind::Reset => String::new(),
            StepKind::Task { .. } => "daily".into(),
        }
    }

    pub fn subtitle(&self, group: GroupKind) -> String {
        let why = self.why(group);
        if !why.is_empty() {
            return why;
        }
        match self.kind {
            StepKind::Energy { .. } => "Energy bar".into(),
            StepKind::Task { .. } => "daily".into(),
        }
    }

    /// No quiet hours in this slice, so no evening amber.
    pub fn tone(&self, now: i64) -> Tone {
        if matches!(self.kind, StepKind::Energy { full: true, .. }) {
            return Tone::Danger;
        }
        let left = if self.done { self.at } else { self.act_by } - now;
        if left <= HOUR {
            Tone::Rose
        } else if left < 8 * HOUR {
            Tone::Warn
        } else {
            Tone::Calm
        }
    }
}

/// "Genshin, ZZZ and HSR"
pub fn list_names(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [one] => one.clone(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

impl Group {
    /// The rule over the group: its title and the line beside it.
    pub fn title(&self, games: &[Game], zone: &TimeZone, now: i64) -> (String, String) {
        match self.kind {
            GroupKind::Hour => (
                "Within the hour".into(),
                format!("by {}", energy::hhmm(now + HOUR, zone)),
            ),
            GroupKind::Later => {
                let last = self.steps.last().map_or(now, |step| step.at);
                if energy::same_day(last, now, zone) {
                    ("Later today".into(), String::new())
                } else {
                    ("Later".into(), format!("by {}", energy::week_when(last, now, zone)))
                }
            }
            GroupKind::Reset => {
                let names: Vec<String> = self.games.iter().map(|&g| games[g].short.to_string()).collect();
                (
                    format!("Reset {}", energy::hhmm(self.at, zone)),
                    format!("{} dailies", list_names(&names)),
                )
            }
        }
    }

    /// Hour and Later name themselves in the screen reader only.
    pub fn quiet(&self) -> bool {
        self.kind != GroupKind::Reset
    }
}

fn last_word(name: &str) -> String {
    name.split_whitespace().last().unwrap_or("").to_lowercase()
}

impl Today {
    pub fn game_index(&self, id: &str) -> Option<usize> {
        self.games.iter().position(|game| game.id == id)
    }

    fn bank(&self, res: &Resource, projected_reserve: Option<u32>) -> Option<Bank> {
        if res.bar.reserve_cap > 0 {
            let value = projected_reserve.map(|v| v.min(res.bar.reserve_cap));
            return Some(Bank {
                kind: BankKind::Reserve,
                label: res.reserve_label.unwrap_or("Reserve"),
                value,
                cap: res.bar.reserve_cap,
                full: value.is_some_and(|v| v >= res.bar.reserve_cap),
            });
        }
        let word = last_word(res.name);
        let counter = self
            .counters
            .iter()
            .find(|c| c.game == res.game && word.len() >= 3 && last_word(c.name) == word)?;
        Some(Bank {
            kind: BankKind::Counter,
            label: counter.name,
            value: counter.value,
            cap: counter.cap,
            full: counter.value.is_some_and(|v| v >= counter.cap),
        })
    }

    pub fn plan(&self, now: i64) -> Plan {
        let mut steps: Vec<Step> = Vec::new();
        let mut other: Vec<Step> = Vec::new();
        for res in &self.resources {
            let Some(game) = self.game_index(res.game) else {
                continue;
            };
            let p = energy::project(&res.bar, &res.reading, now);
            let at = if p.is_full { now } else { p.full_at.unwrap_or(now) };
            let step = Step {
                key: format!("energy:{}", res.id),
                game,
                kind: StepKind::Energy {
                    resource: res.id,
                    name: res.name,
                    value: p.value,
                    cap: res.bar.cap,
                    full: p.is_full,
                    bank: self.bank(res, p.reserve),
                },
                at,
                act_by: at,
                done: false,
            };
            if at - now > DAY {
                other.push(step)
            } else {
                steps.push(step)
            }
        }
        for task in &self.tasks {
            let Some(game) = self.game_index(task.game) else {
                continue;
            };
            let g = &self.games[game];
            let at = energy::next_daily_reset(now, g.offset_hours, g.reset_hour);
            steps.push(Step {
                key: format!("task:{}", task.id),
                game,
                kind: StepKind::Task {
                    task: task.id,
                    name: task.name,
                },
                at,
                act_by: at,
                done: task.done,
            });
        }
        steps.sort_by(|a, b| (a.act_by, a.at, a.game, &a.key).cmp(&(b.act_by, b.at, b.game, &b.key)));

        let mut plan = Plan {
            other,
            ..Plan::default()
        };
        for step in steps {
            if step.done {
                plan.done.push(step);
                continue;
            }
            let (key, kind) = if step.act_by - now <= HOUR {
                ("hour".to_string(), GroupKind::Hour)
            } else if matches!(step.kind, StepKind::Task { .. }) {
                (format!("reset:{}", step.at), GroupKind::Reset)
            } else {
                ("later".to_string(), GroupKind::Later)
            };
            let group = match plan.groups.iter_mut().position(|g| g.key == key) {
                Some(i) => &mut plan.groups[i],
                None => {
                    let at = if kind == GroupKind::Hour { now + HOUR } else { step.at };
                    plan.groups.push(Group {
                        key,
                        kind,
                        at,
                        steps: Vec::new(),
                        games: Vec::new(),
                    });
                    plan.groups.last_mut().unwrap()
                }
            };
            if !group.games.contains(&step.game) {
                group.games.push(step.game);
            }
            group.steps.push(step);
        }
        // Soonest first: the hour, then by each group's first deadline.
        plan.groups.sort_by_key(|g| {
            (
                g.kind != GroupKind::Hour,
                g.steps[0].act_by,
                g.kind != GroupKind::Reset,
                g.at,
            )
        });
        plan
    }

    fn resource_mut(&mut self, id: &str) -> Option<&mut Resource> {
        self.resources.iter_mut().find(|res| res.id == id)
    }

    /// A fresh reading. Without a reserve figure the projected reserve carries over.
    pub fn set_energy(&mut self, id: &str, value: u32, now: i64) -> bool {
        let Some(res) = self.resource_mut(id) else { return false };
        let reserve = energy::project(&res.bar, &res.reading, now).reserve;
        res.reading = Reading {
            value: value.min(res.bar.cap),
            taken_at: now,
            reserve,
        };
        true
    }

    /// Moves the live value by `delta` (+20, −1…), held inside 0..=cap.
    pub fn step_energy(&mut self, id: &str, delta: i64, now: i64) -> bool {
        let Some(res) = self.resources.iter().find(|res| res.id == id) else {
            return false;
        };
        let live = i64::from(energy::project(&res.bar, &res.reading, now).value);
        let value = (live + delta).clamp(0, i64::from(res.bar.cap)) as u32;
        self.set_energy(id, value, now)
    }

    pub fn fill(&mut self, id: &str, now: i64) -> bool {
        let Some(cap) = self.resources.iter().find(|res| res.id == id).map(|res| res.bar.cap) else {
            return false;
        };
        self.set_energy(id, cap, now)
    }

    pub fn toggle_task(&mut self, id: &str) -> bool {
        let Some(task) = self.tasks.iter_mut().find(|task| task.id == id) else {
            return false;
        };
        task.done = !task.done;
        true
    }

    /// The slice's sample: six games' bars and dailies, read a few minutes ago.
    pub fn sample(now: i64) -> Self {
        let game = |id, name, short, monogram, ink, ink_light, support, offset_hours, reset_hour| Game {
            id,
            name,
            short,
            monogram,
            ink,
            ink_light,
            support,
            offset_hours,
            reset_hour,
        };
        let ago = |minutes: i64| now - minutes * MINUTE;
        let res = |id, game, name, bar, reserve_label, value, minutes, reserve| Resource {
            id,
            game,
            name,
            bar,
            reserve_label,
            reading: Reading {
                value,
                taken_at: ago(minutes),
                reserve,
            },
        };
        let task = |id, game, name, done| Task { id, game, name, done };
        Self {
            games: vec![
                game(
                    "hsr",
                    "Honkai: Star Rail",
                    "HSR",
                    "HSR",
                    "#ff8fc0",
                    "#b8326f",
                    "#5aa9ff",
                    1,
                    4,
                ),
                game(
                    "nikke",
                    "Goddess of Victory: NIKKE",
                    "NIKKE",
                    "NK",
                    "#e31b2d",
                    "#b3121f",
                    "#f2f2f4",
                    9,
                    5,
                ),
                game(
                    "wuwa",
                    "Wuthering Waves",
                    "WuWa",
                    "WW",
                    "#d3dae0",
                    "#27396f",
                    "#27396f",
                    1,
                    4,
                ),
                game(
                    "genshin",
                    "Genshin Impact",
                    "Genshin",
                    "GI",
                    "#f8efdb",
                    "#2f4078",
                    "#d8c9b4",
                    1,
                    4,
                ),
                game(
                    "nte",
                    "Neverness to Everness",
                    "NTE",
                    "NTE",
                    "#3b7cff",
                    "#1f5ad6",
                    "#ffde40",
                    1,
                    5,
                ),
                game(
                    "zzz",
                    "Zenless Zone Zero",
                    "ZZZ",
                    "ZZZ",
                    "#f07e0f",
                    "#a8530a",
                    "#f2f4f6",
                    1,
                    4,
                ),
            ],
            resources: vec![
                res(
                    "hsr-tp",
                    "hsr",
                    "Trailblaze Power",
                    Bar::regen(300, 6).with_reserve(2400, Some(18)),
                    Some("Reserved Trailblaze Power"),
                    262,
                    13,
                    Some(1200),
                ),
                res(
                    "nikke-outpost",
                    "nikke",
                    "Outpost Defense",
                    Bar::regen(24, 60),
                    None,
                    21,
                    20,
                    None,
                ),
                res(
                    "wuwa-waveplates",
                    "wuwa",
                    "Waveplates",
                    Bar::regen(240, 6).with_reserve(480, None),
                    Some("Waveplate Crystals"),
                    240,
                    40,
                    Some(312),
                ),
                res(
                    "genshin-resin",
                    "genshin",
                    "Original Resin",
                    Bar::regen(200, 8),
                    None,
                    192,
                    10,
                    None,
                ),
                res(
                    "nte-pixels",
                    "nte",
                    "Character Pixels",
                    Bar::regen(240, 6).with_reserve(2400, None),
                    Some("Photo Paper Supply"),
                    120,
                    5,
                    Some(600),
                ),
                res(
                    "zzz-battery",
                    "zzz",
                    "Battery Charge",
                    Bar::regen(240, 6).with_reserve(2400, Some(18)),
                    Some("Backup Battery Charge"),
                    228,
                    14,
                    Some(1800),
                ),
            ],
            counters: vec![Counter {
                id: "genshin-condensed",
                game: "genshin",
                name: "Condensed Resin",
                cap: 5,
                value: Some(3),
            }],
            tasks: vec![
                task("hsr-daily-training", "hsr", "Daily Training (500)", true),
                task("genshin-commissions", "genshin", "Daily Commissions ×4", false),
                task("zzz-engagement", "zzz", "Daily Engagement (400)", false),
                task("wuwa-daily-activity", "wuwa", "Daily Activity (100)", true),
                task("nikke-daily-missions", "nikke", "Daily Missions (100)", false),
                task("nte-daily-quests", "nte", "Daily quests (100)", false),
            ],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 06:46:40 at UTC+1: the 04:00 resets are a day away, NIKKE's 05:00 UTC+9 is 14h off.
    const NOW: i64 = 1_765_000_000_000;

    fn energy_of<'a>(plan: &'a Plan, key: &str) -> &'a Step {
        plan.groups
            .iter()
            .flat_map(|g| &g.steps)
            .chain(&plan.other)
            .find(|s| s.key == key)
            .unwrap()
    }

    #[test]
    fn the_sample_projects_live_values_and_banks() {
        let today = Today::sample(NOW);
        let plan = today.plan(NOW);
        let StepKind::Energy { value, full, bank, .. } = &energy_of(&plan, "energy:hsr-tp").kind else {
            panic!()
        };
        assert_eq!((*value, *full), (264, false));
        assert_eq!(bank.as_ref().unwrap().value, Some(1200));
        let waves = energy_of(&plan, "energy:wuwa-waveplates");
        let StepKind::Energy {
            full: true,
            bank: Some(bank),
            ..
        } = &waves.kind
        else {
            panic!()
        };
        // Capped 40 minutes ago at 12 minutes a crystal.
        assert_eq!(
            (bank.kind, bank.value, bank.full),
            (BankKind::Reserve, Some(315), false)
        );
        assert_eq!(waves.why(GroupKind::Hour), "full → Waveplate Crystals");
        assert_eq!(waves.tone(NOW), Tone::Danger);
        let resin = energy_of(&plan, "energy:genshin-resin");
        let StepKind::Energy {
            bank: Some(condensed), ..
        } = &resin.kind
        else {
            panic!()
        };
        assert_eq!(
            (condensed.kind, condensed.label, condensed.value),
            (BankKind::Counter, "Condensed Resin", Some(3))
        );
        assert_eq!(resin.why(GroupKind::Hour), "7 to full");
    }

    #[test]
    fn steps_group_by_the_hour_their_reset_and_later() {
        let today = Today::sample(NOW);
        let plan = today.plan(NOW);
        let kinds: Vec<GroupKind> = plan.groups.iter().map(|g| g.kind).collect();
        assert_eq!(kinds[0], GroupKind::Hour);
        let hour: Vec<&str> = plan.groups[0].steps.iter().map(|s| s.key.as_str()).collect();
        assert_eq!(
            hour,
            ["energy:wuwa-waveplates", "energy:genshin-resin", "energy:zzz-battery"]
        );
        // The shared 04:00 reset gathers three games' open dailies under one rule.
        let reset = plan
            .groups
            .iter()
            .find(|g| g.kind == GroupKind::Reset && g.steps.len() == 2)
            .unwrap();
        let names: Vec<&str> = reset.games.iter().map(|&g| today.games[g].short).collect();
        assert_eq!(names, ["Genshin", "ZZZ"]);
        let (title, sub) = reset.title(&today.games, &TimeZone::fixed(jiff::tz::Offset::constant(1)), NOW);
        assert_eq!(
            (title.as_str(), sub.as_str()),
            ("Reset 04:00", "Genshin and ZZZ dailies")
        );
        assert_eq!(plan.done.len(), 2);
        assert!(plan.other.is_empty());
        // Every group reads soonest first.
        let firsts: Vec<i64> = plan.groups.iter().skip(1).map(|g| g.steps[0].act_by).collect();
        assert!(firsts.windows(2).all(|w| w[0] <= w[1]), "{firsts:?}");
    }

    #[test]
    fn tones_follow_the_deadline() {
        let today = Today::sample(NOW);
        let plan = today.plan(NOW);
        let tone = |key: &str| energy_of(&plan, key).tone(NOW);
        assert_eq!(tone("energy:zzz-battery"), Tone::Rose);
        assert_eq!(tone("energy:hsr-tp"), Tone::Warn);
        assert_eq!(tone("energy:nte-pixels"), Tone::Calm);
    }

    #[test]
    fn readings_clamp_and_carry_the_projected_reserve() {
        let mut today = Today::sample(NOW);
        assert!(today.step_energy("hsr-tp", 20, NOW));
        let tp = &today.resources[0].reading;
        assert_eq!((tp.value, tp.taken_at, tp.reserve), (284, NOW, Some(1200)));
        assert!(today.step_energy("hsr-tp", 20, NOW));
        assert_eq!(today.resources[0].reading.value, 300, "+20 stops at the cap");
        assert!(today.step_energy("hsr-tp", -1000, NOW));
        assert_eq!(today.resources[0].reading.value, 0);
        assert!(today.set_energy("zzz-battery", 9999, NOW));
        assert_eq!(today.resources[5].reading.value, 240);
        // A capped bar's reserve keeps what it gained.
        assert!(today.fill("wuwa-waveplates", NOW));
        assert_eq!(today.resources[2].reading.reserve, Some(315));
        assert!(!today.set_energy("nope", 1, NOW));
        assert!(!today.fill("nope", NOW));
    }

    #[test]
    fn filling_a_bar_moves_it_into_the_hour_as_danger() {
        let mut today = Today::sample(NOW);
        today.fill("nte-pixels", NOW);
        let plan = today.plan(NOW);
        let step = plan.groups[0]
            .steps
            .iter()
            .find(|s| s.key == "energy:nte-pixels")
            .unwrap();
        assert_eq!(step.tone(NOW), Tone::Danger);
        assert_eq!(step.subtitle(GroupKind::Hour), "full → Photo Paper Supply");
    }

    #[test]
    fn ticking_a_daily_moves_it_to_done_and_back() {
        let mut today = Today::sample(NOW);
        let open = today.plan(NOW).done.len();
        assert!(today.toggle_task("genshin-commissions"));
        let plan = today.plan(NOW);
        assert_eq!(plan.done.len(), open + 1);
        assert!(plan.done.iter().any(|s| s.key == "task:genshin-commissions"));
        assert!(today.toggle_task("genshin-commissions"));
        assert_eq!(today.plan(NOW).done.len(), open);
        assert!(!today.toggle_task("nope"));
    }

    #[test]
    fn a_bar_more_than_a_day_out_is_another_bar() {
        let mut today = Today::sample(NOW);
        today.resources.push(Resource {
            id: "slow",
            game: "nte",
            name: "City Stamina",
            bar: Bar::regen(1000, 6),
            reserve_label: None,
            reading: Reading {
                value: 0,
                taken_at: NOW,
                reserve: None,
            },
        });
        let plan = today.plan(NOW);
        assert_eq!(plan.other.len(), 1);
        assert_eq!(plan.other[0].key, "energy:slow");
    }

    #[test]
    fn names_list_like_the_app() {
        let names = |list: &[&str]| list_names(&list.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        assert_eq!(names(&[]), "");
        assert_eq!(names(&["HSR"]), "HSR");
        assert_eq!(names(&["Genshin", "ZZZ", "HSR"]), "Genshin, ZZZ and HSR");
    }
}
