//! The zod rules of shared/src/validation.ts that types alone cannot express.
//!
//! zod measures `.min()`/`.max()` string lengths in code points (an emoji is
//! 1), but a regex quantifier without the `u` flag counts UTF-16 units (an
//! emoji is 2); both are reproduced where the schema uses them.

use std::fmt::Display;

use crate::hlc::Hlc;
use crate::js::{MAX_SAFE_INTEGER, is_js_whitespace, js_trim};
use crate::parse::{FUTURE_CLOCK_SKEW_TOLERANCE_MS, ModelError, ParseOptions};
use crate::state::*;

/// Collection and field limits (`APP_STATE_COLLECTION_LIMITS` and friends).
pub mod limits {
    pub const GAMES: usize = 100;
    pub const RESOURCES: usize = 1_000;
    pub const SNAPSHOTS: usize = 20_000;
    pub const TASKS: usize = 2_000;
    pub const COMPLETIONS: usize = 50_000;
    pub const EVENTS: usize = 10_000;
    pub const CHIPS: usize = 1_000;
    pub const ALERT_RULES: usize = 2_000;
    pub const REMINDERS: usize = 5_000;
    pub const QUEST_MARKS: usize = 80_000;
    pub const CUSTOM_QUESTS: usize = 2_000;
    pub const NOTES: usize = 2_000;
    pub const ACHIEVEMENT_LEDGERS: usize = 200;
    pub const ACHIEVEMENT_ENTRIES: usize = 10_000;
    pub const GAME_IMAGE_LENGTH: usize = 200_000;
    /// The largest document devices sync with each other.
    pub const SYNC_BYTES: usize = 8_000_000;
    /// `Date.UTC(2100, 0, 1)`: the latest savings deadline.
    pub const LATEST_DEADLINE: i64 = 4_102_444_800_000;
}

impl AppState {
    /// Every schema rule, as `safeParseAppState` checks them. Parsing already does this.
    pub fn validate(&self, options: &ParseOptions) -> Result<(), ModelError> {
        state(self, options).map_err(|issue| ModelError::Invalid {
            path: issue.path.join("."),
            message: issue.message,
        })
    }
}

/// The first rule a value breaks, and the keys that lead to it.
struct Issue {
    path: Vec<String>,
    message: String,
}

type Check = Result<(), Issue>;

trait At {
    fn at(self, key: impl Display) -> Self;
}

impl At for Check {
    fn at(self, key: impl Display) -> Self {
        self.map_err(|mut issue| {
            issue.path.insert(0, key.to_string());
            issue
        })
    }
}

fn rule(ok: bool, message: impl Into<String>) -> Check {
    if ok {
        Ok(())
    } else {
        Err(Issue {
            path: Vec::new(),
            message: message.into(),
        })
    }
}

fn opt<T>(value: &Option<T>, check: impl FnOnce(&T) -> Check) -> Check {
    value.as_ref().map_or(Ok(()), check)
}

fn each<T>(items: &[T], max: usize, check: impl Fn(&T) -> Check) -> Check {
    rule(
        items.len() <= max,
        format!("Too big: expected array to have <={max} items"),
    )?;
    items.iter().enumerate().try_for_each(|(i, item)| check(item).at(i))
}

/// `z.string().min(min).max(max)`, counted in code points.
fn text(value: &str, min: usize, max: usize) -> Check {
    let length = value.chars().count();
    rule(
        length >= min,
        format!("Too small: expected string to have >={min} characters"),
    )?;
    rule(
        length <= max,
        format!("Too big: expected string to have <={max} characters"),
    )
}

/// The schema's `id`: 1–160 characters.
fn id(value: &str) -> Check {
    text(value, 1, 160)
}

/// `z.number().int().min(min).max(max)`; `.int()` also means a safe integer.
fn int(value: i64, min: i64, max: i64) -> Check {
    rule(
        value.abs() <= MAX_SAFE_INTEGER,
        "Invalid input: expected int, received number",
    )?;
    rule(value >= min, format!("Too small: expected number to be >={min}"))?;
    rule(value <= max, format!("Too big: expected number to be <={max}"))
}

fn timestamp(value: i64) -> Check {
    int(value, 0, MAX_SAFE_INTEGER)
}

fn finite(value: f64) -> Check {
    rule(value.is_finite(), "Invalid input: expected number, received number")
}

/// `z.number().min(min).max(max)`.
fn between(value: f64, min: f64, max: f64) -> Check {
    finite(value)?;
    rule(value >= min, format!("Too small: expected number to be >={min}"))?;
    rule(value <= max, format!("Too big: expected number to be <={max}"))
}

fn at_least(value: f64, min: f64) -> Check {
    between(value, min, f64::MAX)
}

fn positive(value: f64) -> Check {
    finite(value)?;
    rule(value > 0.0, "Too small: expected number to be >0")
}

fn zone(value: &str, min: usize, options: &ParseOptions) -> Check {
    text(value, min, 100)?;
    rule((options.is_valid_zone)(value), "Unknown timezone.")
}

fn hlc(clock: &Hlc) -> Check {
    int(clock.wall, 0, MAX_SAFE_INTEGER - 1).at("wall")?;
    int(clock.counter, 0, MAX_SAFE_INTEGER - 1).at("counter")?;
    id(&clock.device).at("device")
}

/// The `...syncable` keys.
fn synced(updated_at: i64, clock: &Option<Hlc>, device_id: &Option<String>) -> Check {
    timestamp(updated_at).at("updatedAt")?;
    opt(clock, hlc).at("hlc")?;
    opt(device_id, |v| id(v)).at("deviceId")
}

fn state(s: &AppState, o: &ParseOptions) -> Check {
    rule(s.schema_version == CURRENT_SCHEMA_VERSION, "Expected schema version 14").at("schemaVersion")?;
    each(&s.games, limits::GAMES, |v| game(v, o)).at("games")?;
    each(&s.resources, limits::RESOURCES, resource).at("resources")?;
    each(&s.snapshots, limits::SNAPSHOTS, snapshot).at("snapshots")?;
    each(&s.tasks, limits::TASKS, task).at("tasks")?;
    each(&s.completions, limits::COMPLETIONS, completion).at("completions")?;
    each(&s.events, limits::EVENTS, event).at("events")?;
    each(&s.chips, limits::CHIPS, chip).at("chips")?;
    each(&s.alert_rules, limits::ALERT_RULES, alert_rule).at("alertRules")?;
    each(&s.reminders, limits::REMINDERS, reminder).at("reminders")?;
    each(&s.quest_marks, limits::QUEST_MARKS, quest_mark).at("questMarks")?;
    each(&s.custom_quests, limits::CUSTOM_QUESTS, custom_quest).at("customQuests")?;
    each(&s.notes, limits::NOTES, note).at("notes")?;
    each(&s.achievement_ledgers, limits::ACHIEVEMENT_LEDGERS, ledger).at("achievementLedgers")?;
    settings(&s.settings, o).at("settings")
}

fn provenance(p: &ObservationProvenance) -> Check {
    opt(&p.provider, |v| text(v, 1, 80)).at("provider")?;
    timestamp(p.observed_at).at("observedAt")?;
    timestamp(p.imported_at).at("importedAt")?;
    opt(&p.batch_id, |v| id(v)).at("batchId")
}

fn game(g: &Game, o: &ParseOptions) -> Check {
    synced(g.updated_at, &g.hlc, &g.device_id)?;
    id(&g.id).at("id")?;
    text(&g.name, 0, 500).at("name")?;
    opt(&g.preset_key, |v| text(v, 0, 20)).at("presetKey")?;
    opt(&g.account_label, |v| text(v, 0, 500)).at("accountLabel")?;
    text(&g.short, 0, 20).at("short")?;
    text(&g.color, 0, 32).at("color")?;
    opt(&g.color2, |v| text(v, 0, 32)).at("color2")?;
    opt(&g.color3, |v| text(v, 0, 32)).at("color3")?;
    text(&g.icon, 0, 64).at("icon")?;
    opt(&g.image, |v| {
        text(v, 0, limits::GAME_IMAGE_LENGTH)?;
        rule(is_game_image(v), "A game image must be an embedded picture.")
    })
    .at("image")?;
    opt(&g.server, |v| text(v, 0, 20)).at("server")?;
    zone(&g.tz, 0, o).at("tz")?;
    int(g.daily_reset_hour, 0, 23).at("dailyResetHour")?;
    int(g.weekly_reset_day, 1, 7).at("weeklyResetDay")?;
    int(g.monthly_reset_day, 1, 28).at("monthlyResetDay")?;
    finite(g.sort).at("sort")?;
    opt(&g.notes, |v| text(v, 0, 20_000)).at("notes")?;
    opt(&g.process_names, |v| each(v, 20, |name| text(name, 0, 160))).at("processNames")?;
    opt(&g.title_font, |v| text(v, 0, 120)).at("titleFont")?;
    opt(&g.card_layout, |v| each(v, 2000, layout_item)).at("cardLayout")?;
    opt(&g.savings, savings).at("savings")?;
    opt(&g.pity, pity).at("pity")?;
    opt(&g.codes, |v| each(v, 200, code)).at("codes")
}

/// `GAME_IMAGE_PATTERN`: a raster data URL, never a web address.
fn is_game_image(value: &str) -> bool {
    let Some(rest) = value.strip_prefix("data:image/") else {
        return false;
    };
    let Some(data) = ["jpeg", "png", "webp", "gif"]
        .iter()
        .find_map(|kind| rest.strip_prefix(kind)?.strip_prefix(";base64,"))
    else {
        return false;
    };
    let body = data.trim_end_matches('=');
    !body.is_empty()
        && data.len() - body.len() <= 2
        && body
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'+' || b == b'/')
}

/// `^(resource:.+|task:.+|events|quick-spend)$`, where `.` is anything but a line terminator.
fn layout_item(item: &GameLayoutItem) -> Check {
    let id = &item.id;
    let reference = ["resource:", "task:"].iter().any(|prefix| {
        id.strip_prefix(prefix)
            .is_some_and(|rest| !rest.is_empty() && !rest.contains(['\n', '\r', '\u{2028}', '\u{2029}']))
    });
    text(id, 0, 180).at("id")?;
    rule(reference || id == "events" || id == "quick-spend", "Unknown card slot.").at("id")
}

fn code(c: &GameCode) -> Check {
    id(&c.id).at("id")?;
    text(js_trim(&c.code), 1, 80).at("code")?;
    opt(&c.rewards, |v| text(v, 0, 200)).at("rewards")?;
    opt(&c.expires_at, |v| timestamp(*v)).at("expiresAt")?;
    opt(&c.redeem_url, |v| {
        text(v, 0, 500)?;
        rule(v.starts_with("https://"), "Redeem links must use https://.")
    })
    .at("redeemUrl")?;
    timestamp(c.added_at).at("addedAt")
}

fn savings(s: &GameSavings) -> Check {
    int(s.currency, 0, 100_000_000).at("currency")?;
    int(s.tickets, 0, 100_000_000).at("tickets")?;
    int(s.taken_at, 1, MAX_SAFE_INTEGER).at("takenAt")?;
    between(s.participation, 0.0, 1.0).at("participation")?;
    opt(&s.pull_cost, |v| int(*v, 1, 100_000)).at("pullCost")?;
    opt(&s.per_day, |v| between(*v, 0.0, 1_000_000.0)).at("perDay")?;
    each(&s.goals, 12, |goal| {
        text(&goal.id, 1, 64).at("id")?;
        text(&goal.label, 1, 200).at("label")?;
        int(goal.target_pulls, 1, 10_000).at("targetPulls")?;
        int(goal.deadline, 1, limits::LATEST_DEADLINE).at("deadline")?;
        opt(&goal.event_id, |v| text(v, 0, 64)).at("eventId")
    })
    .at("goals")?;
    opt(&s.monthly_pass_ends, |v| int(*v, 1, limits::LATEST_DEADLINE)).at("monthlyPassEnds")
}

/// Track ids are 1–16 lowercase letters, at most 8 of them.
fn pity(p: &GamePity) -> Check {
    for (key, track) in &p.tracks {
        let ok = (1..=16).contains(&key.len()) && key.bytes().all(|b| b.is_ascii_lowercase());
        rule(ok, "Invalid key in record").at(key).at("tracks")?;
        int(track.count, 0, 200).at("count").at(key).at("tracks")?;
        each(&track.log, 200, |five_star| {
            text(&five_star.id, 1, 64).at("id")?;
            int(five_star.at, 1, MAX_SAFE_INTEGER).at("at")?;
            int(five_star.pity, 1, 200).at("pity")?;
            opt(&five_star.name, |v| text(v, 0, 80)).at("name")
        })
        .at("log")
        .at(key)
        .at("tracks")?;
    }
    rule(p.tracks.len() <= 8, "Too many pity tracks.").at("tracks")
}

fn resource(r: &Resource) -> Check {
    synced(r.updated_at, &r.hlc, &r.device_id)?;
    id(&r.id).at("id")?;
    id(&r.game_id).at("gameId")?;
    text(&r.name, 0, 500).at("name")?;
    at_least(r.cap, 0.0).at("cap")?;
    at_least(r.regen_minutes, 0.0).at("regenMinutes")?;
    at_least(r.reserve_cap, 0.0).at("reserveCap")?;
    opt(&r.reserve_regen_minutes, |v| positive(*v)).at("reserveRegenMinutes")?;
    finite(r.sort).at("sort")?;
    opt(&r.reserve_label, |v| text(v, 0, 80)).at("reserveLabel")
}

fn snapshot(s: &Snapshot) -> Check {
    opt(&s.updated_at, |v| timestamp(*v)).at("updatedAt")?;
    opt(&s.hlc, hlc).at("hlc")?;
    opt(&s.device_id, |v| id(v)).at("deviceId")?;
    id(&s.id).at("id")?;
    id(&s.resource_id).at("resourceId")?;
    at_least(s.value, 0.0).at("value")?;
    timestamp(s.taken_at).at("takenAt")?;
    opt(&s.reserve, |v| at_least(*v, 0.0)).at("reserve")?;
    opt(&s.provenance, provenance).at("provenance")
}

fn task(t: &Task) -> Check {
    synced(t.updated_at, &t.hlc, &t.device_id)?;
    id(&t.id).at("id")?;
    id(&t.game_id).at("gameId")?;
    text(&t.name, 0, 500).at("name")?;
    positive(t.interval_days).at("intervalDays")?;
    timestamp(t.anchor_at).at("anchorAt")?;
    finite(t.sort).at("sort")?;
    opt(&t.timer_duration_minutes, |v| positive(*v)).at("timerDurationMinutes")?;
    opt(&t.timer_step_minutes, |v| positive(*v)).at("timerStepMinutes")?;
    opt(&t.timer_ends_at, |v| opt(v, |at| timestamp(*at))).at("timerEndsAt")?;
    opt(&t.count_target, |v| {
        positive(*v)?;
        rule(*v <= 365.0, "Too big: expected number to be <=365")
    })
    .at("countTarget")?;
    opt(&t.timeline_match, |v| text(v, 0, 120)).at("timelineMatch")?;
    opt(&t.preset_task_key, |v| text(v, 0, 80)).at("presetTaskKey")
}

fn completion(c: &Completion) -> Check {
    synced(c.updated_at, &c.hlc, &c.device_id)?;
    id(&c.id).at("id")?;
    id(&c.task_id).at("taskId")?;
    text(&c.period_key, 0, 80).at("periodKey")?;
    opt(&c.count_done, |v| at_least(*v, 0.0)).at("countDone")?;
    opt(&c.provenance, provenance).at("provenance")
}

fn event(e: &GameEvent) -> Check {
    synced(e.updated_at, &e.hlc, &e.device_id)?;
    id(&e.id).at("id")?;
    id(&e.game_id).at("gameId")?;
    text(&e.name, 0, 500).at("name")?;
    opt(&e.sort, |v| finite(*v)).at("sort")?;
    timestamp(e.start).at("start")?;
    timestamp(e.end).at("end")?;
    opt(&e.reward, |v| int(*v, 1, 1_000_000)).at("reward")?;
    opt(&e.parts, |v| int(*v, 1, 60)).at("parts")?;
    opt(&e.parts_done, |v| int(*v, 0, 60)).at("partsDone")?;
    text(&e.notes, 0, 20_000).at("notes")?;
    opt(&e.source_key, |v| text(v, 0, 300)).at("sourceKey")?;
    opt(&e.seed_hash, |v| text(v, 0, 64)).at("seedHash")
}

fn chip(c: &QuickChip) -> Check {
    synced(c.updated_at, &c.hlc, &c.device_id)?;
    id(&c.id).at("id")?;
    id(&c.game_id).at("gameId")?;
    text(&c.label, 0, 500).at("label")?;
    finite(c.delta).at("delta")?;
    finite(c.sort).at("sort")
}

fn alert_rule(a: &AlertRule) -> Check {
    synced(a.updated_at, &a.hlc, &a.device_id)?;
    id(&a.id).at("id")?;
    opt(&a.game_id, |v| id(v)).at("gameId")?;
    at_least(a.threshold_minutes, 0.0).at("thresholdMinutes")
}

fn reminder(r: &Reminder) -> Check {
    synced(r.updated_at, &r.hlc, &r.device_id)?;
    id(&r.id).at("id")?;
    opt(&r.game_id, |v| id(v)).at("gameId")?;
    text(&r.message, 0, 20_000).at("message")?;
    timestamp(r.at).at("at")?;
    opt(&r.repeat_days, |v| int(*v, 1, 365)).at("repeatDays")
}

fn quest_mark(q: &QuestMark) -> Check {
    synced(q.updated_at, &q.hlc, &q.device_id)?;
    text(&q.id, 1, 400).at("id")?;
    id(&q.game_id).at("gameId")?;
    id(&q.quest_id).at("questId")?;
    opt(&q.part_id, |v| id(v)).at("partId")
}

fn custom_quest(q: &CustomQuest) -> Check {
    synced(q.updated_at, &q.hlc, &q.device_id)?;
    id(&q.id).at("id")?;
    id(&q.game_id).at("gameId")?;
    text(&q.title, 1, 300).at("title")?;
    opt(&q.series, |v| text(v, 0, 200)).at("series")?;
    opt(&q.characters, |v| each(v, 40, |name| text(name, 1, 100))).at("characters")?;
    opt(&q.parts, |v| {
        each(v, 200, |part| {
            id(&part.id).at("id")?;
            text(&part.title, 1, 300).at("title")
        })
    })
    .at("parts")?;
    opt(&q.notes, |v| text(v, 0, 20_000)).at("notes")?;
    opt(&q.parent_ref, |v| text(v, 1, 400)).at("parentRef")?;
    opt(&q.parent_title, |v| text(v, 0, 300)).at("parentTitle")
}

fn note(n: &Note) -> Check {
    synced(n.updated_at, &n.hlc, &n.device_id)?;
    id(&n.id).at("id")?;
    opt(&n.game_id, |v| id(v)).at("gameId")?;
    text(&n.title, 0, 300).at("title")?;
    text(&n.body, 0, 20_000).at("body")?;
    finite(n.sort).at("sort")?;
    opt(&n.attach_ref, |v| text(v, 1, 400)).at("attachRef")
}

/// `ACHIEVEMENT_ID_PATTERN` (`^[^|\s]{1,120}$`): no `u` flag, so 120 UTF-16 units.
fn is_achievement_id(key: &str) -> bool {
    (1..=120).contains(&key.encode_utf16().count()) && !key.chars().any(|c| c == '|' || is_js_whitespace(c))
}

fn ledger(l: &AchievementLedger) -> Check {
    synced(l.updated_at, &l.hlc, &l.device_id)?;
    text(&l.id, 1, 200).at("id")?;
    id(&l.game_id).at("gameId")?;
    for (key, AchievementEntry(code, wall, counter, device)) in &l.e {
        rule(is_achievement_id(key), "Invalid key in record").at(key).at("e")?;
        let entry = || -> Check {
            rule(*code <= 3, "Invalid input").at(0)?;
            int(*wall, 0, MAX_SAFE_INTEGER - 1).at(1)?;
            int(*counter, 0, MAX_SAFE_INTEGER - 1).at(2)?;
            id(device).at(3)
        };
        entry().at(key).at("e")?;
    }
    rule(
        l.e.len() <= limits::ACHIEVEMENT_ENTRIES,
        "An achievement ledger holds at most 10000 entries.",
    )
    .at("e")?;
    rule(
        l.id == format!("ach:{}", l.game_id),
        "An achievement ledger id names its game.",
    )
}

fn settings(s: &Settings, o: &ParseOptions) -> Check {
    synced(s.updated_at, &s.hlc, &s.device_id)?;
    opt(&s.quiet_start, |v| int(*v, 0, 1439)).at("quietStart")?;
    opt(&s.quiet_end, |v| int(*v, 0, 1439)).at("quietEnd")?;
    zone(&s.local_tz, 1, o).at("localTz")?;
    between(s.sleep_hours, 1.0, 24.0).at("sleepHours")?;
    opt(&s.digest_at, |v| opt(v, |at| int(*at, 0, 1439))).at("digestAt")?;
    opt(&s.alarm_free_windows, |v| {
        each(v, 12, |window| {
            text(&window.id, 1, 40).at("id")?;
            text(&window.label, 0, 40).at("label")?;
            int(window.start, 0, 1439).at("start")?;
            int(window.end, 0, 1439).at("end")?;
            rule(!window.days.is_empty(), "Too small: expected array to have >=1 items").at("days")?;
            each(&window.days, 7, |day| int(*day, 1, 7)).at("days")
        })
    })
    .at("alarmFreeWindows")?;
    opt(&s.seed_imported_version, |v| {
        rule(is_day_stamp(v), "Expected YYYY-MM-DD.")
    })
    .at("seedImportedVersion")?;
    opt(&s.remote_feed_version, |v| feed_version(v, o.now_ms)).at("remoteFeedVersion")?;
    opt(&s.catch_up_seen, |seen| {
        seen.iter().try_for_each(|(key, read)| {
            text(key, 1, 40)?;
            each(read, 200, |digest| text(digest, 1, 80)).at(key)
        })
    })
    .at("catchUpSeen")?;
    opt(&s.field_hlc, |clocks| {
        clocks.iter().try_for_each(|(key, clock)| hlc(clock).at(key))
    })
    .at("fieldHlc")?;
    opt(&s.field_updated_at, |clocks| {
        clocks.iter().try_for_each(|(key, at)| timestamp(*at).at(key))
    })
    .at("fieldUpdatedAt")
}

fn feed_version(v: &RemoteFeedVersion, now_ms: i64) -> Check {
    let published = iso_datetime_ms(&v.generated_at);
    rule(published.is_some(), "Invalid ISO datetime").at("generatedAt")?;
    rule(
        published.is_some_and(|at| at <= now_ms.saturating_add(FUTURE_CLOCK_SKEW_TOLERANCE_MS)),
        "The calendar publication time is in the future.",
    )
    .at("generatedAt")?;
    rule(is_day_stamp(&v.seed_updated), "Expected YYYY-MM-DD.").at("seedUpdated")?;
    text(&v.revision, 1, 80).at("revision")?;
    timestamp(v.received_at).at("receivedAt")
}

/// `^\d{4}-\d{2}-\d{2}$`.
fn is_day_stamp(value: &str) -> bool {
    let b = value.as_bytes();
    b.len() == 10
        && b.iter().enumerate().all(|(i, c)| {
            if i == 4 || i == 7 {
                *c == b'-'
            } else {
                c.is_ascii_digit()
            }
        })
}

/// `z.iso.datetime({ offset: true })` then `Date.parse`: a real calendar date,
/// `THH:MM:SS`, optional fraction (V8 keeps its first three digits), then `Z`
/// or `±HH:MM`. Returns epoch ms, or `None` where zod refuses the string.
pub(crate) fn iso_datetime_ms(value: &str) -> Option<i64> {
    let b = value.as_bytes();
    let digits = |from: usize, to: usize| -> Option<i64> {
        let part = b.get(from..to)?;
        part.iter()
            .all(u8::is_ascii_digit)
            .then(|| part.iter().fold(0, |n, d| n * 10 + i64::from(d - b'0')))
    };
    let at = |i: usize, c: u8| b.get(i) == Some(&c);
    if !(at(4, b'-') && at(7, b'-') && at(10, b'T') && at(13, b':') && at(16, b':')) {
        return None;
    }
    let (year, month, day) = (digits(0, 4)?, digits(5, 7)?, digits(8, 10)?);
    let (hour, minute, second) = (digits(11, 13)?, digits(14, 16)?, digits(17, 19)?);
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let month_days = [31, if leap { 29 } else { 28 }, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
    if !(1..=12).contains(&month) || day < 1 || day > month_days[(month - 1) as usize] {
        return None;
    }
    if hour > 23 || minute > 59 || second > 59 {
        return None;
    }
    let mut rest = &b[19..];
    let mut millis = 0;
    if let Some(fraction) = rest.strip_prefix(b".") {
        let count = fraction.iter().take_while(|c| c.is_ascii_digit()).count();
        if count == 0 {
            return None;
        }
        millis = fraction[..count.min(3)]
            .iter()
            .fold(0, |n, d| n * 10 + i64::from(d - b'0'))
            * 10_i64.pow(3 - count.min(3) as u32);
        rest = &fraction[count..];
    }
    let offset_minutes = match rest {
        b"Z" => 0,
        [sign @ (b'+' | b'-'), h1, h2, b':', m1, m2] => {
            let part = |tens: u8, ones: u8| {
                (tens.is_ascii_digit() && ones.is_ascii_digit())
                    .then(|| i64::from(tens - b'0') * 10 + i64::from(ones - b'0'))
            };
            let (hours, minutes) = (part(*h1, *h2)?, part(*m1, *m2)?);
            if hours > 23 || minutes > 59 {
                return None;
            }
            let total = hours * 60 + minutes;
            if *sign == b'-' { -total } else { total }
        }
        _ => return None,
    };
    let days = days_from_civil(year, month, day);
    Some(((days * 24 + hour) * 60 + minute - offset_minutes) * 60_000 + second * 1000 + millis)
}

/// Days since 1970-01-01 in the proleptic Gregorian calendar.
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let year_of_era = year - era * 400;
    let day_of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_iso_datetimes_like_date_parse() {
        let cases = [
            ("2026-01-12T09:30:00.123456+02:00", Some(1_768_203_000_123)),
            ("2026-01-12T09:30:00.1Z", Some(1_768_210_200_100)),
            ("2026-01-12T09:30:00.1239Z", Some(1_768_210_200_123)),
            ("0000-01-01T00:00:00Z", Some(-62_167_219_200_000)),
            ("2026-01-12T09:30:00-23:59", Some(1_768_296_540_000)),
            ("2024-02-29T00:00:00Z", Some(1_709_164_800_000)),
            ("2100-01-01T00:00:00Z", Some(limits::LATEST_DEADLINE)),
            ("2023-02-29T00:00:00Z", None),
            ("1900-02-29T00:00:00Z", None),
            ("2026-01-12T09:30Z", None),
            ("2026-01-12T09:30:00", None),
            ("2026-01-12T24:00:00Z", None),
            ("2026-01-12T09:30:00.Z", None),
            ("2026-01-12T09:30:00+0200", None),
            ("2026-01-12 09:30:00Z", None),
        ];
        for (text, expected) in cases {
            assert_eq!(iso_datetime_ms(text), expected, "{text}");
        }
    }

    #[test]
    fn counts_achievement_ids_in_utf16_units() {
        assert!(is_achievement_id(&"😀".repeat(60)));
        assert!(!is_achievement_id(&"😀".repeat(61)));
        assert!(!is_achievement_id("a|b") && !is_achievement_id("a\u{FEFF}b") && !is_achievement_id(""));
        assert!(is_achievement_id("81001") && is_achievement_id("a\u{85}b"));
    }

    #[test]
    fn accepts_only_raster_data_urls() {
        assert!(is_game_image("data:image/png;base64,iVBORw0KGgo="));
        assert!(is_game_image("data:image/jpeg;base64,AAAA=="));
        for bad in [
            "https://example.com/a.png",
            "data:image/svg+xml;base64,AAAA",
            "data:image/png;base64,",
            "data:image/png;base64,AA===",
            "data:image/png;base64,AA AA",
        ] {
            assert!(!is_game_image(bad), "{bad}");
        }
    }
}
