//! HoYoLAB real-time notes, read into a [`ConnectorObservation`].
//!
//! The answers report several things the other way round from Memoria: weekly boss discounts and Echo
//! of War claims are given as what is LEFT, so each is turned into runs done before it reaches a count
//! task. Check-in and endgame records ride along under `_checkin` and `_endgame` (see
//! [`crate::hoyolab::read_notes`]).

use serde_json::Value;

use crate::observation::{
    ConnectorObservation, ConnectorPreset, EnergyObservation, EventObservation, Guidance, GuidanceKind,
    TaskObservation, after_seconds, connector_number, fraction, js_number, non_negative, records,
};

const DAY_MS: f64 = 86_400_000.0;

/// The longest remaining time across a dispatch list, from the first of `fields` each entry has.
/// None when it is not a list.
fn max_remaining(list: &Value, fields: &[&str]) -> Option<f64> {
    let list = list.as_array()?;
    let longest = list
        .iter()
        .filter(|entry| entry.is_object())
        .filter_map(|entry| fields.iter().find_map(|field| connector_number(&entry[*field])))
        .fold(0.0, f64::max);
    Some(longest)
}

/// Star-rated cycles: done at `full` stars, partial once any are earned.
fn star_event(
    out: &mut ConnectorObservation,
    name: &str,
    stars: Option<f64>,
    full: f64,
    detail: impl FnOnce(f64) -> String,
) {
    if let Some(stars) = stars.filter(|stars| *stars > 0.0) {
        out.push_event(EventObservation::new(name, stars >= full, detail(stars)));
    }
}

/// Whether a cycle window (in epoch seconds) covers the reading. A record that ended within the last
/// day still counts, so a late refresh after the reset still credits the cycle that just closed.
/// Missing windows are trusted.
pub fn window_matches(start_sec: &Value, end_sec: &Value, observed_at: u64) -> bool {
    match (connector_number(start_sec), connector_number(end_sec)) {
        (Some(start), Some(end)) if start > 0.0 && end > 0.0 => {
            let at = observed_at as f64;
            start * 1000.0 <= at && end * 1000.0 >= at - DAY_MS
        }
        _ => true,
    }
}

fn schedule_matches(row: &Value, observed_at: u64) -> bool {
    window_matches(
        &row["schedule"]["start_time"],
        &row["schedule"]["end_time"],
        observed_at,
    )
}

fn map_genshin_endgame(out: &mut ConnectorObservation, endgame: &Value) {
    let at = out.observed_at;
    let abyss = &endgame["spiralAbyss"];
    if abyss["is_unlock"] == true && window_matches(&abyss["start_time"], &abyss["end_time"], at) {
        star_event(
            out,
            "Spiral Abyss",
            connector_number(&abyss["total_star"]),
            36.0,
            |stars| format!("Spiral Abyss {}/36★", js_number(stars)),
        );
    }

    let theater =
        records(&endgame["roleCombat"]["data"]).find(|row| row["has_data"] == true && schedule_matches(row, at));
    if let Some(act) = theater
        .and_then(|row| connector_number(&row["stat"]["max_round_id"]))
        .filter(|act| *act > 0.0)
    {
        out.push_event(EventObservation::new(
            "Imaginarium Theater",
            act >= 10.0,
            format!("Imaginarium Theater Act {}", js_number(act)),
        ));
    }

    fn modes(row: &Value) -> impl Iterator<Item = &Value> {
        [&row["single"], &row["mp"]]
            .into_iter()
            .filter(|mode| mode["has_data"] == true)
    }
    let stygian =
        records(&endgame["hardChallenge"]["data"]).find(|row| schedule_matches(row, at) && modes(row).next().is_some());
    let difficulty = stygian.map_or(0.0, |row| {
        modes(row)
            .map(|mode| connector_number(&mode["best"]["difficulty"]).unwrap_or(0.0))
            .fold(0.0, f64::max)
    });
    if difficulty > 0.0 {
        out.push_event(EventObservation::new(
            "Stygian Onslaught",
            difficulty >= 3.0,
            "Stygian Onslaught".into(),
        ));
    }
}

/// Days from 1970-01-01 to a proleptic Gregorian date (`month` 1–12).
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let year_of_era = year - era * 400;
    let day_of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

/// An HSR record date, `{ year, month, day, hour, minute }` in server time, as epoch ms read as UTC,
/// the way `Date.UTC` reads it: a month past 12 rolls into the next year, years 0–99 are 19xx, and a
/// date out of range is NaN.
fn hsr_date(raw: &Value) -> Option<f64> {
    let field = |name: &str| connector_number(&raw[name]);
    let (year, month, day) = (field("year")?, field("month")?, field("day")?);
    if year == 0.0 || month == 0.0 || day == 0.0 {
        return None;
    }
    let year = year.trunc();
    let year = if year <= 99.0 { year + 1900.0 } else { year };
    let month = (month - 1.0).trunc();
    let year = year + (month / 12.0).floor();
    if year > 400_000.0 {
        return Some(f64::NAN);
    }
    let days = days_from_civil(year as i64, month.rem_euclid(12.0) as i64 + 1, 1) as f64 + day.trunc() - 1.0;
    let ms = days * DAY_MS
        + field("hour").unwrap_or(0.0).trunc() * 3_600_000.0
        + field("minute").unwrap_or(0.0).trunc() * 60_000.0;
    Some(if ms.abs() <= 8.64e15 { ms } else { f64::NAN })
}

/// Whether an HSR endgame record belongs to the cycle being read. Its dates are server time with no
/// zone, so each window is widened by a day on both sides: only a record from an older cycle is turned
/// away. A record with no readable dates is trusted.
fn hsr_schedule_matches(row: &Value, observed_at: u64) -> bool {
    let at = observed_at as f64;
    let windows: Vec<(f64, f64)> = std::iter::once(row)
        .chain(records(&row["groups"]))
        .filter_map(|item| Some((hsr_date(&item["begin_time"])?, hsr_date(&item["end_time"])?)))
        .collect();
    windows.is_empty()
        || windows
            .iter()
            .any(|(begin, end)| begin - DAY_MS <= at && at <= end + DAY_MS)
}

fn map_hsr_endgame(out: &mut ConnectorObservation, endgame: &Value) {
    for (key, name, default_full) in [
        ("moc", "Memory of Chaos", 36.0),
        ("pf", "Pure Fiction", 12.0),
        ("as", "Apocalyptic Shadow", 12.0),
    ] {
        let row = &endgame[key];
        if row["has_data"] != true || !hsr_schedule_matches(row, out.observed_at) {
            continue;
        }
        // Older records leave the total out; each floor still carries its own stars.
        let floors: Vec<f64> = records(&row["all_floor_detail"])
            .map(|floor| connector_number(&floor["star_num"]).unwrap_or(0.0))
            .collect();
        let stars = connector_number(&row["star_num"]).or_else(|| (!floors.is_empty()).then(|| floors.iter().sum()));
        let full = connector_number(&row["max_star"])
            .filter(|full| *full != 0.0)
            .unwrap_or(default_full);
        star_event(out, name, stars, full, |stars| {
            format!("{name} {}/{}★", js_number(stars), js_number(full))
        });
    }
}

const SHIYU_FLOORS: usize = 7;

fn is_s_rank(rating: &Value) -> bool {
    rating == "S" || rating == "S+"
}

/// A Shiyu floor counts once it has a rating, stars or a recorded clear time.
fn floor_cleared(floor: &Value) -> bool {
    floor["rating"].as_str().is_some_and(|rating| !rating.trim().is_empty())
        || connector_number(&floor["star"]).unwrap_or(0.0) > 0.0
        || floor["floor_challenge_time"].is_object()
}

/// Shiyu Defense in either record shape: v1 lists seven floors, v2 gives a brief and its own floors.
fn shiyu_progress(shiyu: &Value) -> Option<(bool, String)> {
    let v1_floors: Vec<&Value> = records(&shiyu["hadal_info_v1"]["all_floor_detail"])
        .filter(|floor| floor_cleared(floor))
        .collect();
    if !v1_floors.is_empty() {
        let s_ranked = v1_floors
            .iter()
            .filter(|floor| is_s_rank(&floor["rating"]) || connector_number(&floor["star"]).unwrap_or(0.0) >= 3.0)
            .count();
        return Some((
            s_ranked >= SHIYU_FLOORS,
            format!("Shiyu Defense {s_ranked}/{SHIYU_FLOORS} S"),
        ));
    }
    let v2 = &shiyu["hadal_info_v2"];
    if !v2.is_object() {
        return None;
    }
    let brief = &v2["brief"];
    let floors: Vec<&Value> = records(&v2["floor_detail"])
        .filter(|floor| floor_cleared(floor))
        .collect();
    let rating = brief["rating"].as_str().map_or("", str::trim);
    let cleared = !rating.is_empty()
        || connector_number(&brief["star"]).unwrap_or(0.0) > 0.0
        || connector_number(&brief["pass_layer_num"]).unwrap_or(0.0) > 0.0
        || !floors.is_empty();
    if !cleared {
        return None;
    }
    let done =
        matches!(rating, "S" | "S+") || (!floors.is_empty() && floors.iter().all(|floor| is_s_rank(&floor["rating"])));
    let detail = if rating.is_empty() {
        "Shiyu Defense".to_string()
    } else {
        format!("Shiyu Defense {rating}")
    };
    Some((done, detail))
}

fn map_zzz_endgame(out: &mut ConnectorObservation, endgame: &Value) {
    let shiyu = &endgame["shiyu"];
    if shiyu.is_object()
        && let Some((done, detail)) = shiyu_progress(shiyu)
    {
        out.push_event(EventObservation::new("Shiyu Defense", done, detail));
    }

    let assault = &endgame["deadlyAssault"];
    if assault["has_data"] == true {
        star_event(
            out,
            "Deadly Assault",
            connector_number(&assault["total_star"]),
            6.0,
            |stars| format!("Deadly Assault {}★", js_number(stars)),
        );
    }
}

/// A dispatch row: out until the longest one is back, ready once all are.
fn dispatch_task(key: &str, max_remain: f64, observed_at: u64) -> TaskObservation {
    TaskObservation::timer(key, after_seconds(observed_at, max_remain), max_remain > 0.0)
}

/// Today's HoYoLAB check-in, read alongside the notes: only a claimed one is reported.
fn map_checkin(out: &mut ConnectorObservation, data: &Value, key: &str) {
    if data["_checkin"]["is_sign"] == true {
        out.tasks.push(TaskObservation::check(key, true));
        out.summary.push("HoYoLAB check-in (done)".into());
    }
}

/// `" (done)"` when done.
fn done_mark(done: bool) -> &'static str {
    if done { " (done)" } else { "" }
}

/// `data[name]`, or `fallback[name]` when it is null or missing: JavaScript's `a ?? b`, where a
/// missing `b` stays missing.
fn either<'a>(data: &'a Value, fallback: &'a Value, name: &str) -> Option<&'a Value> {
    data.get(name)
        .filter(|value| !value.is_null())
        .or_else(|| fallback.get(name))
}

pub fn map_genshin_daily_note(raw: &Value, observed_at: u64) -> ConnectorObservation {
    let mut out = ConnectorObservation::new(ConnectorPreset::Genshin, observed_at);
    let data = raw;
    if !data.is_object() {
        return out;
    }
    let number = |name: &str| connector_number(&data[name]);

    out.primary_energy(
        "Original Resin",
        number("current_resin"),
        number("max_resin"),
        number("resin_recovery_time"),
        None,
    );

    if let (Some(coin), Some(cap)) = (number("current_home_coin"), number("max_home_coin"))
        && cap > 0.0
    {
        out.energies.push(EnergyObservation {
            primary: false,
            resource_name: Some("Realm Currency".into()),
            value: coin,
            cap: Some(cap),
            reserve: None,
            recovery_seconds: number("home_coin_recovery_time"),
        });
        out.summary
            .push(format!("Realm Currency {}", fraction(coin, Some(cap))));
    }

    // Newer answers nest commissions under daily_task, where Encounter Point claims count too.
    let daily = &data["daily_task"];
    let finished = number("finished_task_num").or_else(|| connector_number(&daily["finished_num"]));
    let total = number("total_task_num").or_else(|| connector_number(&daily["total_num"]));
    let extra = either(data, daily, "is_extra_task_reward_received");
    // Encounter Point rewards claimed; None when the answer has no list of them.
    let attendance = daily["attendance_rewards"].is_array().then(|| {
        records(&daily["attendance_rewards"])
            .filter(|row| row["status"] == "AttendanceRewardStatusTakenAward")
            .count()
    });
    let claimed = attendance.unwrap_or(0);
    if finished.is_some() || extra.is_some() || attendance.is_some() {
        let done = extra == Some(&Value::Bool(true))
            || total.is_some_and(|total| total > 0.0 && finished.unwrap_or(0.0) >= total)
            || claimed >= 4;
        out.tasks.push(TaskObservation::check("genshin-commissions", done));
        let encounter = if claimed > 0 {
            format!(", Encounter Points {claimed}/4")
        } else {
            String::new()
        };
        out.summary.push(format!(
            "Commissions {}{encounter}{}",
            fraction(finished.unwrap_or(0.0), total),
            done_mark(done)
        ));
    }

    if let (Some(limit), Some(remain)) = (number("resin_discount_num_limit"), number("remain_resin_discount_num")) {
        let count_done = non_negative(limit - remain);
        out.tasks
            .push(TaskObservation::count("genshin-weekly-bosses", count_done));
        out.summary
            .push(format!("Weekly bosses {}", fraction(count_done, Some(limit))));
    }

    if let Some(expeditions) = max_remaining(&data["expeditions"], &["remained_time"]) {
        out.tasks
            .push(dispatch_task("genshin-expeditions", expeditions, observed_at));
        out.summary.push(
            if expeditions > 0.0 {
                "Expeditions out"
            } else {
                "Expeditions ready"
            }
            .into(),
        );
    }

    let transformer = &data["transformer"];
    let recovery = &transformer["recovery_time"];
    if transformer["obtained"] == true && recovery.is_object() {
        let part = |name: &str| connector_number(&recovery[name]).unwrap_or(0.0);
        let secs = part("Day") * 86_400.0 + part("Hour") * 3_600.0 + part("Minute") * 60.0 + part("Second");
        let reached = recovery["reached"] == true;
        let ends_at = if reached {
            observed_at
        } else {
            after_seconds(observed_at, secs)
        };
        out.tasks.push(TaskObservation::timer(
            "genshin-parametric",
            ends_at,
            !reached && secs > 0.0,
        ));
        out.summary.push(
            if reached {
                "Parametric Transformer ready"
            } else {
                "Parametric Transformer cooling down"
            }
            .into(),
        );
    }

    map_checkin(&mut out, data, "genshin-hoyolab");
    if data["_endgame"].is_object() {
        map_genshin_endgame(&mut out, &data["_endgame"]);
    }
    out
}

pub fn map_hsr_daily_note(raw: &Value, observed_at: u64) -> ConnectorObservation {
    let mut out = ConnectorObservation::new(ConnectorPreset::Hsr, observed_at);
    let data = raw;
    if !data.is_object() {
        return out;
    }
    let number = |name: &str| connector_number(&data[name]);

    out.primary_energy(
        "Trailblaze Power",
        number("current_stamina"),
        number("max_stamina"),
        number("stamina_recover_time"),
        number("current_reserve_stamina"),
    );

    // A points track, summarised; None when the answer leaves it out.
    let mut track = |current: &str, max: &str, label: &str| {
        let (current, max) = (number(current)?, number(max)?);
        let done = max > 0.0 && current >= max;
        out.summary
            .push(format!("{label} {}{}", fraction(current, Some(max)), done_mark(done)));
        Some(done)
    };
    let training = track("current_train_score", "max_train_score", "Daily Training");
    // One weekly row covers both point tracks: Divergent Universe and Currency Wars.
    let universe = track("current_rogue_score", "max_rogue_score", "Weekly points");
    let currency_wars = track("grid_fight_weekly_cur", "grid_fight_weekly_max", "Currency Wars");
    if let Some(done) = training {
        out.tasks.push(TaskObservation::check("hsr-daily-training", done));
    }
    if universe.is_some() || currency_wars.is_some() {
        out.tasks.push(TaskObservation::check(
            "hsr-universe",
            universe == Some(true) || currency_wars == Some(true),
        ));
    }

    if let (Some(left), Some(limit)) = (number("weekly_cocoon_cnt"), number("weekly_cocoon_limit")) {
        let count_done = non_negative(limit - left);
        out.tasks.push(TaskObservation::count("hsr-echo-of-war", count_done));
        out.summary
            .push(format!("Echo of War {}", fraction(count_done, Some(limit))));
    }

    if let Some(assignments) = max_remaining(&data["expeditions"], &["remaining_time", "remained_time"]) {
        out.tasks
            .push(dispatch_task("hsr-assignments", assignments, observed_at));
        out.summary.push(
            if assignments > 0.0 {
                "Assignments out"
            } else {
                "Assignments ready"
            }
            .into(),
        );
    }

    map_checkin(&mut out, data, "hsr-hoyolab");
    if data["_endgame"].is_object() {
        map_hsr_endgame(&mut out, &data["_endgame"]);
    }
    out
}

pub fn map_zzz_daily_note(raw: &Value, observed_at: u64) -> ConnectorObservation {
    let mut out = ConnectorObservation::new(ConnectorPreset::Zzz, observed_at);
    let data = raw;
    if !data.is_object() {
        return out;
    }

    let energy = &data["energy"];
    let progress = &energy["progress"];
    let backup = ["current_backup", "backup_current"]
        .into_iter()
        .map(|name| &energy[name])
        .chain([&data["current_backup"]])
        .find(|value| !value.is_null());
    out.primary_energy(
        "Battery Charge",
        connector_number(&progress["current"]),
        connector_number(&progress["max"]),
        connector_number(&energy["restore"]),
        backup.and_then(connector_number),
    );

    let vitality = &data["vitality"];
    if let (Some(current), Some(max)) = (
        connector_number(&vitality["current"]),
        connector_number(&vitality["max"]),
    ) {
        let done = max > 0.0 && current >= max;
        out.tasks.push(TaskObservation::check("zzz-engagement", done));
        out.summary.push(format!(
            "Engagement {}{}",
            fraction(current, Some(max)),
            done_mark(done)
        ));
    }

    let weekly = &data["weekly_task"];
    if let Some(ridu) = connector_number(&weekly["cur_point"]) {
        let max = connector_number(&weekly["max_point"]).filter(|max| *max > 0.0);
        // All four Polychrome tiers are paid by 800 points; the rest of the track is Denny.
        let done = ridu >= max.map_or(800.0, |max| max.min(800.0));
        out.tasks.push(TaskObservation::check("zzz-ridu", done));
        out.summary
            .push(format!("Ridu Weekly {}{}", fraction(ridu, max), done_mark(done)));
    }

    let bounty = Some(&data["bounty_commission"])
        .filter(|bounty| bounty.is_object())
        .unwrap_or(&data["hollow_zero"]["bounty_commission"]);
    if let (Some(num), Some(total)) = (connector_number(&bounty["num"]), connector_number(&bounty["total"]))
        && total > 0.0
    {
        let done = num >= total;
        out.tasks.push(TaskObservation::check("zzz-hollow-zero", done));
        out.summary.push(format!(
            "Bounty commissions {}{}",
            fraction(num, Some(total)),
            done_mark(done)
        ));
    }

    map_checkin(&mut out, data, "zzz-hoyolab");
    if data["_endgame"].is_object() {
        map_zzz_endgame(&mut out, &data["_endgame"]);
    }
    out
}

/// The HoYoLAB `server` query value for an account: from its UID when the prefix is recognised (the
/// UID is what the API actually checks), else from the Memoria server id (`na`, `eu`, `asia`, `tw`).
/// None for China, Endfield, or anything unknown.
pub fn hoyolab_server_for(preset: ConnectorPreset, server_id: Option<&str>, uid: Option<&str>) -> Option<&'static str> {
    // Servers by region, in the order na, eu, asia, tw; UID prefixes longest first so "18" wins.
    let (servers, prefixes): ([&str; 4], &[(&str, &str)]) = match preset {
        ConnectorPreset::Genshin => (
            ["os_usa", "os_euro", "os_asia", "os_cht"],
            &[("18", "asia"), ("6", "na"), ("7", "eu"), ("8", "asia"), ("9", "tw")],
        ),
        ConnectorPreset::Hsr => (
            [
                "prod_official_usa",
                "prod_official_eur",
                "prod_official_asia",
                "prod_official_cht",
            ],
            &[("18", "asia"), ("6", "na"), ("7", "eu"), ("8", "asia"), ("9", "tw")],
        ),
        ConnectorPreset::Zzz => (
            ["prod_gf_us", "prod_gf_eu", "prod_gf_jp", "prod_gf_sg"],
            &[("10", "na"), ("15", "eu"), ("13", "asia"), ("17", "tw")],
        ),
        ConnectorPreset::Endfield => return None,
    };
    let server = |region: &str| {
        ["na", "eu", "asia", "tw"]
            .iter()
            .position(|known| *known == region)
            .map(|index| servers[index])
    };
    let digits = uid
        .map(str::trim)
        .filter(|uid| !uid.is_empty() && uid.bytes().all(|b| b.is_ascii_digit()));
    if let Some(region) = digits.and_then(|uid| prefixes.iter().find(|(prefix, _)| uid.starts_with(prefix))) {
        return server(region.1);
    }
    server_id.and_then(server)
}

/// What a HoYoLAB `retcode` means for the player, in words they can act on.
pub fn hoyolab_error_guidance(retcode: i64) -> Guidance {
    use GuidanceKind as K;
    match retcode {
        0 => Guidance::new(K::Ok, "Read your live numbers."),
        10102 => Guidance::new(
            K::NotesOff,
            "Real-Time Notes are turned off for this account. Turn them on in the HoYoLAB app (Battle Chronicle, Real-Time Notes) and try again.",
        ),
        1034 => Guidance::new(
            K::Captcha,
            "HoYoLAB wants a quick verification. Open Battle Chronicle in the HoYoLAB app or site once, solve the check, then try again.",
        ),
        -10001 => Guidance::new(
            K::Auth,
            "HoYoLAB refused this request. Check that Battle Chronicle is public with its data toggles on in HoYoLAB, or sign in again.",
        ),
        -100 | 10001 => Guidance::new(
            K::Auth,
            "HoYoLAB no longer accepts this sign-in. Sign in again to keep reading your numbers.",
        ),
        10103 => Guidance::new(
            K::Auth,
            "This HoYoLAB sign-in has no game account linked to it. Link the game in the HoYoLAB app, or sign in with the account that has it.",
        ),
        10104 => Guidance::new(
            K::Error,
            "This UID is not on the HoYoLAB account you signed in with. Check the UID, or sign in with the account that owns it.",
        ),
        10101 => Guidance::new(
            K::RateLimit,
            "HoYoLAB is limiting how often this account can be read (it allows only so many reads a day). Wait a while before trying again.",
        ),
        -110 => Guidance::new(
            K::RateLimit,
            "HoYoLAB says the account was read too often just now. Wait a few minutes before trying again.",
        ),
        -502 => Guidance::new(
            K::Error,
            "HoYoLAB could not answer this request (code -502). Try again in a few minutes; if it keeps happening, sign in again.",
        ),
        _ => Guidance::new(
            K::Error,
            format!("HoYoLAB returned an error (code {retcode}). Try again later."),
        ),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::observation::EventProgress::{Done, Partial};
    use crate::observation::{EventProgress, map_reading};

    /// 2026-11-21T12:00:00Z.
    const AT: u64 = 1_795_262_400_000;
    const DAY: u64 = 86_400_000;

    fn energy(
        name: &str,
        value: f64,
        cap: Option<f64>,
        reserve: Option<f64>,
        recovery: Option<f64>,
    ) -> EnergyObservation {
        EnergyObservation {
            primary: true,
            resource_name: Some(name.into()),
            value,
            cap,
            reserve,
            recovery_seconds: recovery,
        }
    }

    fn event(name: &str, progress: EventProgress, detail: &str) -> EventObservation {
        EventObservation {
            event_name: name.into(),
            progress,
            detail: Some(detail.into()),
        }
    }

    fn task<'a>(out: &'a ConnectorObservation, key: &str) -> &'a TaskObservation {
        out.tasks.iter().find(|task| task.preset_task_key == key).unwrap()
    }

    fn genshin_note() -> Value {
        json!({
            "current_resin": 120,
            "max_resin": 200,
            "resin_recovery_time": "38400",
            "current_home_coin": 1800,
            "max_home_coin": "2400",
            "home_coin_recovery_time": "7200",
            "finished_task_num": 4,
            "total_task_num": 4,
            "is_extra_task_reward_received": false,
            "resin_discount_num_limit": 3,
            "remain_resin_discount_num": 1,
            "expeditions": [{ "remained_time": "3600" }, { "remained_time": "14280" }, { "remained_time": "x" }],
            "transformer": { "obtained": true, "recovery_time": { "Day": 2, "Hour": 3, "Minute": 0, "Second": 0, "reached": false } },
        })
    }

    #[test]
    fn genshin_maps_resin_realm_currency_and_tasks_reading_numeric_strings() {
        let obs = map_genshin_daily_note(&genshin_note(), AT);
        assert_eq!(obs.provider, crate::observation::ConnectorProvider::Hoyolab);
        assert_eq!(
            obs.energies,
            [
                energy("Original Resin", 120.0, Some(200.0), None, Some(38400.0)),
                EnergyObservation {
                    primary: false,
                    ..energy("Realm Currency", 1800.0, Some(2400.0), None, Some(7200.0))
                },
            ]
        );
        assert_eq!(
            task(&obs, "genshin-commissions"),
            &TaskObservation::check("genshin-commissions", true)
        );
        // The API reports discounts LEFT: 3 − 1 = 2 bosses done.
        assert_eq!(task(&obs, "genshin-weekly-bosses").count_done, Some(2.0));
        assert_eq!(
            task(&obs, "genshin-expeditions"),
            &TaskObservation::timer("genshin-expeditions", AT + 14_280_000, true)
        );
        assert_eq!(
            task(&obs, "genshin-parametric"),
            &TaskObservation::timer("genshin-parametric", AT + (2 * 86_400 + 3 * 3_600) * 1000, true)
        );
        assert_eq!(
            obs.summary,
            [
                "Original Resin 120/200",
                "Realm Currency 1800/2400",
                "Commissions 4/4 (done)",
                "Weekly bosses 2/3",
                "Expeditions out",
                "Parametric Transformer cooling down",
            ]
        );
        assert_eq!(map_reading(ConnectorPreset::Genshin, &genshin_note(), AT), obs);
    }

    #[test]
    fn genshin_treats_all_back_expeditions_and_a_ready_transformer_as_ready_not_done() {
        let obs = map_genshin_daily_note(
            &json!({
                "expeditions": [{ "remained_time": "0" }],
                "transformer": { "obtained": true, "recovery_time": { "Day": 0, "Hour": 0, "Minute": 0, "Second": 0, "reached": true } },
            }),
            AT,
        );
        assert_eq!(
            obs.tasks,
            [
                TaskObservation::timer("genshin-expeditions", AT, false),
                TaskObservation::timer("genshin-parametric", AT, false)
            ]
        );
    }

    #[test]
    fn genshin_ignores_negative_nan_and_missing_fields() {
        let obs = map_genshin_daily_note(
            &json!({ "current_resin": -5, "max_resin": "abc", "transformer": { "obtained": false } }),
            AT,
        );
        assert!(obs.energies.is_empty() && obs.tasks.is_empty());
        assert!(map_genshin_daily_note(&Value::Null, AT).energies.is_empty());
        assert!(map_genshin_daily_note(&json!([1, 2]), AT).summary.is_empty());
    }

    #[test]
    fn genshin_commissions_are_done_by_the_extra_reward_even_when_the_count_disagrees() {
        let obs = map_genshin_daily_note(
            &json!({ "finished_task_num": 2, "total_task_num": 4, "is_extra_task_reward_received": true }),
            AT,
        );
        assert_eq!(obs.tasks[0], TaskObservation::check("genshin-commissions", true));
    }

    #[test]
    fn genshin_reads_nested_daily_task_counts() {
        let obs = map_genshin_daily_note(&json!({ "daily_task": { "finished_num": 4, "total_num": 4 } }), AT);
        assert_eq!(obs.tasks, [TaskObservation::check("genshin-commissions", true)]);
        assert_eq!(obs.summary, ["Commissions 4/4 (done)"]);
        let partly = map_genshin_daily_note(&json!({ "daily_task": { "finished_num": 1, "total_num": 4 } }), AT);
        assert_eq!(partly.tasks[0].done, Some(false));
        let extra = map_genshin_daily_note(
            &json!({ "daily_task": { "finished_num": 1, "total_num": 4, "is_extra_task_reward_received": true } }),
            AT,
        );
        assert_eq!(extra.tasks[0].done, Some(true));
        // `a ?? b` keeps b's null, which still counts as reported.
        let null_extra =
            map_genshin_daily_note(&json!({ "daily_task": { "is_extra_task_reward_received": null } }), AT);
        assert_eq!(null_extra.summary, ["Commissions 0"]);
        assert!(
            map_genshin_daily_note(&json!({ "is_extra_task_reward_received": null }), AT)
                .tasks
                .is_empty()
        );
    }

    #[test]
    fn genshin_commissions_are_done_once_four_encounter_point_rewards_are_claimed() {
        let taken = json!({ "status": "AttendanceRewardStatusTakenAward" });
        let waiting = json!({ "status": "AttendanceRewardStatusUnfinished" });
        let done = map_genshin_daily_note(
            &json!({ "daily_task": { "finished_num": 0, "total_num": 4, "attendance_rewards": [taken, taken, taken, taken] } }),
            AT,
        );
        assert_eq!(done.tasks[0], TaskObservation::check("genshin-commissions", true));
        assert_eq!(done.summary, ["Commissions 0/4, Encounter Points 4/4 (done)"]);
        let partly = map_genshin_daily_note(
            &json!({ "daily_task": { "attendance_rewards": [taken, taken, waiting, null] } }),
            AT,
        );
        assert_eq!(partly.tasks[0].done, Some(false));
        assert_eq!(partly.summary, ["Commissions 0, Encounter Points 2/4"]);
    }

    #[test]
    fn hsr_maps_stamina_with_reserve_and_the_remaining_claims_echo_of_war_count() {
        let obs = map_hsr_daily_note(
            &json!({
                "current_stamina": 180,
                "max_stamina": 240,
                "stamina_recover_time": 21600,
                "current_reserve_stamina": 1500,
                "current_train_score": 500,
                "max_train_score": 500,
                "current_rogue_score": 4000,
                "max_rogue_score": 14000,
                "weekly_cocoon_cnt": 1,
                "weekly_cocoon_limit": 3,
                "expeditions": [{ "remaining_time": 600 }, { "remained_time": 1200 }],
            }),
            AT,
        );
        assert_eq!(
            obs.energies[0],
            energy("Trailblaze Power", 180.0, Some(240.0), Some(1500.0), Some(21600.0))
        );
        assert_eq!(
            obs.tasks,
            [
                TaskObservation::check("hsr-daily-training", true),
                TaskObservation::check("hsr-universe", false),
                TaskObservation::count("hsr-echo-of-war", 2.0),
                TaskObservation::timer("hsr-assignments", AT + 1_200_000, true),
            ]
        );
        assert_eq!(
            obs.summary,
            [
                "Trailblaze Power 180/240",
                "Daily Training 500/500 (done)",
                "Weekly points 4000/14000",
                "Echo of War 2/3",
                "Assignments out",
            ]
        );
    }

    #[test]
    fn hsr_ticks_the_weekly_row_from_currency_wars_points_as_well_as_divergent_universe() {
        let both = map_hsr_daily_note(
            &json!({
                "current_rogue_score": 2000,
                "max_rogue_score": 14000,
                "grid_fight_weekly_cur": "8000",
                "grid_fight_weekly_max": "8000",
            }),
            AT,
        );
        assert_eq!(both.tasks, [TaskObservation::check("hsr-universe", true)]);
        assert_eq!(
            both.summary,
            ["Weekly points 2000/14000", "Currency Wars 8000/8000 (done)"]
        );
        let wars = map_hsr_daily_note(
            &json!({ "grid_fight_weekly_cur": 100, "grid_fight_weekly_max": 8000 }),
            AT,
        );
        assert_eq!(wars.tasks, [TaskObservation::check("hsr-universe", false)]);
        assert!(
            map_hsr_daily_note(
                &json!({ "grid_fight_weekly_cur": -5, "grid_fight_weekly_max": 8000 }),
                AT
            )
            .tasks
            .is_empty()
        );
    }

    #[test]
    fn zzz_maps_battery_and_finishes_ridu_at_800_points() {
        let obs = map_reading(
            ConnectorPreset::Zzz,
            &json!({
                "energy": { "progress": { "current": 100, "max": 240 }, "restore": 50400 },
                "vitality": { "current": 400, "max": 400 },
                "weekly_task": { "cur_point": 900, "max_point": 2100 },
                "bounty_commission": { "num": 2, "total": 4 },
            }),
            AT,
        );
        assert_eq!(
            obs.energies[0],
            energy("Battery Charge", 100.0, Some(240.0), None, Some(50400.0))
        );
        assert_eq!(
            obs.tasks,
            [
                TaskObservation::check("zzz-engagement", true),
                TaskObservation::check("zzz-ridu", true),
                TaskObservation::check("zzz-hollow-zero", false),
            ]
        );
        assert_eq!(
            obs.summary,
            [
                "Battery Charge 100/240",
                "Engagement 400/400 (done)",
                "Ridu Weekly 900/2100 (done)",
                "Bounty commissions 2/4",
            ]
        );
    }

    #[test]
    fn zzz_skips_bounty_commissions_with_no_total() {
        let obs = map_zzz_daily_note(
            &json!({ "bounty_commission": { "num": 0, "total": 0 }, "weekly_task": { "cur_point": 500 } }),
            AT,
        );
        assert_eq!(obs.tasks, [TaskObservation::check("zzz-ridu", false)]);
        assert_eq!(obs.summary, ["Ridu Weekly 500"]);
    }

    #[test]
    fn zzz_reads_bounty_commissions_from_hollow_zero_and_the_battery_reserve() {
        let obs = map_zzz_daily_note(
            &json!({
                "energy": { "progress": { "current": 100, "max": 240 }, "restore": 600, "current_backup": 30 },
                "hollow_zero": { "bounty_commission": { "num": 4, "total": 4 } },
            }),
            AT,
        );
        assert_eq!(
            obs.energies[0],
            energy("Battery Charge", 100.0, Some(240.0), Some(30.0), Some(600.0))
        );
        assert_eq!(obs.tasks, [TaskObservation::check("zzz-hollow-zero", true)]);
        let fallback = map_zzz_daily_note(
            &json!({ "energy": { "progress": { "current": 5, "max": 240 } }, "current_backup": "12" }),
            AT,
        );
        assert_eq!(fallback.energies[0].reserve, Some(12.0));
    }

    #[test]
    fn no_events_without_endgame_data() {
        assert_eq!(
            map_genshin_daily_note(&json!({ "current_resin": 1, "max_resin": 200 }), AT).events,
            None
        );
    }

    #[test]
    fn windows_cover_the_reading_and_one_day_after_the_end() {
        let sec = AT / 1000;
        assert!(window_matches(&json!(sec - 100), &json!(sec + 100), AT));
        assert!(window_matches(&json!(sec - 200_000), &json!(sec - 3_600), AT));
        assert!(!window_matches(&json!(sec - 200_000), &json!(sec - 90_000), AT));
        assert!(!window_matches(&json!(sec + 10), &json!(sec + 100), AT));
        // Missing or zero windows are trusted.
        assert!(window_matches(&Value::Null, &Value::Null, AT));
        assert!(window_matches(&json!("0"), &json!("0"), AT));
    }

    fn cycle_window() -> (String, String) {
        ((AT / 1000 - 86_400).to_string(), (AT / 1000 + 86_400).to_string())
    }

    #[test]
    fn genshin_maps_abyss_theater_and_stygian() {
        let (start, end) = cycle_window();
        let schedule = json!({ "start_time": start, "end_time": end });
        let obs = map_genshin_daily_note(
            &json!({
                "_endgame": {
                    "spiralAbyss": { "is_unlock": true, "start_time": start, "end_time": end, "total_star": 36 },
                    "roleCombat": { "data": [
                        { "has_data": true, "schedule": { "start_time": "1", "end_time": "2" }, "stat": { "max_round_id": 10 } },
                        { "has_data": true, "schedule": schedule, "stat": { "max_round_id": 7 } },
                    ] },
                    "hardChallenge": { "data": [{
                        "schedule": schedule,
                        "single": { "has_data": true, "best": { "difficulty": 2 } },
                        "mp": { "has_data": true, "best": { "difficulty": 4 } },
                    }] },
                },
            }),
            AT,
        );
        assert_eq!(
            obs.events.unwrap(),
            [
                event("Spiral Abyss", Done, "Spiral Abyss 36/36★"),
                event("Imaginarium Theater", Partial, "Imaginarium Theater Act 7"),
                event("Stygian Onslaught", Done, "Stygian Onslaught"),
            ]
        );
        assert_eq!(
            obs.summary,
            ["Spiral Abyss 36/36★", "Imaginarium Theater Act 7", "Stygian Onslaught"]
        );
    }

    #[test]
    fn genshin_skips_locked_stale_or_empty_records() {
        let (start, end) = cycle_window();
        let schedule = json!({ "start_time": start, "end_time": end });
        let obs = map_genshin_daily_note(
            &json!({
                "_endgame": {
                    "spiralAbyss": { "is_unlock": true, "start_time": "100", "end_time": "200", "total_star": 36 },
                    "roleCombat": { "data": [{ "has_data": false, "schedule": schedule, "stat": { "max_round_id": 8 } }] },
                    "hardChallenge": { "data": [{ "schedule": schedule, "single": { "has_data": false, "best": { "difficulty": 5 } } }] },
                },
            }),
            AT,
        );
        assert_eq!(obs.events, None);
        let locked = json!({ "_endgame": { "spiralAbyss": { "is_unlock": false, "total_star": 12 } } });
        assert_eq!(map_genshin_daily_note(&locked, AT).events, None);
        let open = json!({ "_endgame": { "spiralAbyss": { "is_unlock": true, "total_star": 12 } } });
        assert_eq!(
            map_genshin_daily_note(&open, AT).events.unwrap(),
            [event("Spiral Abyss", Partial, "Spiral Abyss 12/36★")]
        );
    }

    #[test]
    fn hsr_maps_moc_pure_fiction_and_apocalyptic_shadow() {
        let obs = map_hsr_daily_note(
            &json!({
                "_endgame": {
                    "moc": { "has_data": true, "star_num": 30 },
                    "pf": { "has_data": true, "star_num": 12 },
                    "as": { "has_data": false, "star_num": 12 },
                },
            }),
            AT,
        );
        assert_eq!(
            obs.events.unwrap(),
            [
                event("Memory of Chaos", Partial, "Memory of Chaos 30/36★"),
                event("Pure Fiction", Done, "Pure Fiction 12/12★"),
            ]
        );
        let shadow = map_hsr_daily_note(
            &json!({ "_endgame": { "as": { "has_data": true, "star_num": 12 } } }),
            AT,
        );
        assert_eq!(shadow.events.unwrap()[0].progress, Done);
    }

    #[test]
    fn hsr_sums_floor_stars_when_the_total_is_missing_and_honours_max_star() {
        let floors = vec![json!({ "star_num": "3" }); 12];
        let summed = map_hsr_daily_note(
            &json!({ "_endgame": { "moc": { "has_data": true, "all_floor_detail": floors } } }),
            AT,
        );
        assert_eq!(
            summed.events.unwrap(),
            [event("Memory of Chaos", Done, "Memory of Chaos 36/36★")]
        );
        let capped = map_hsr_daily_note(
            &json!({ "_endgame": { "pf": { "has_data": true, "star_num": 12, "max_star": 16 } } }),
            AT,
        );
        assert_eq!(
            capped.events.unwrap(),
            [event("Pure Fiction", Partial, "Pure Fiction 12/16★")]
        );
        let zero_max = map_hsr_daily_note(
            &json!({ "_endgame": { "pf": { "has_data": true, "star_num": 12, "max_star": 0 } } }),
            AT,
        );
        assert_eq!(zero_max.events.unwrap()[0].progress, Done);
    }

    #[test]
    fn hsr_turns_away_a_record_from_an_older_cycle_by_its_group_dates() {
        let date = |year: u32, month: u32, day: u32| json!({ "year": year, "month": month, "day": day, "hour": 4, "minute": 0 });
        let record = |begin: Value, end: Value| json!({ "_endgame": { "moc": { "has_data": true, "star_num": 36, "groups": [{ "begin_time": begin, "end_time": end }] } } });
        // AT ± 10 days, then AT − 60 to AT − 20 days.
        let current = record(date(2026, 11, 11), date(2026, 12, 1));
        assert_eq!(
            map_hsr_daily_note(&current, AT).events.map(|events| events.len()),
            Some(1)
        );
        let older = record(date(2026, 9, 22), date(2026, 11, 1));
        assert_eq!(map_hsr_daily_note(&older, AT).events, None);
        let unreadable =
            json!({ "_endgame": { "moc": { "has_data": true, "star_num": 36, "groups": [{ "begin_time": {} }] } } });
        assert_eq!(
            map_hsr_daily_note(&unreadable, AT).events.map(|events| events.len()),
            Some(1)
        );
    }

    #[test]
    fn hsr_dates_read_like_date_utc() {
        let ms = |date: Value| hsr_date(&date);
        assert_eq!(
            ms(json!({ "year": 2026, "month": 11, "day": 21, "hour": 12 })),
            Some(AT as f64)
        );
        assert_eq!(
            ms(json!({ "year": "2026", "month": "11", "day": "21", "hour": 12.9 })),
            Some(AT as f64)
        );
        assert_eq!(
            ms(json!({ "year": 2026, "month": 13, "day": 1 })),
            Some(1_798_761_600_000.0)
        );
        assert_eq!(
            ms(json!({ "year": 2026, "month": 11, "day": 31 })),
            Some((AT - 12 * 3_600_000 + 10 * DAY) as f64)
        );
        assert_eq!(ms(json!({ "year": 70, "month": 1, "day": 1 })), Some(0.0));
        assert_eq!(ms(json!({ "year": 2026, "month": 0, "day": 1 })), None);
        assert_eq!(ms(json!({ "month": 1, "day": 1 })), None);
        assert!(ms(json!({ "year": 1e9, "month": 1, "day": 1 })).unwrap().is_nan());
    }

    #[test]
    fn zzz_maps_shiyu_v1_floors_and_deadly_assault() {
        let all_s = vec![json!({ "rating": "S", "floor_challenge_time": { "year": 2026 } }); 7];
        let done = map_zzz_daily_note(
            &json!({
                "_endgame": {
                    "shiyu": { "hadal_info_v1": { "all_floor_detail": all_s } },
                    "deadlyAssault": { "has_data": true, "total_star": 6 },
                },
            }),
            AT,
        );
        assert_eq!(
            done.events.unwrap(),
            [
                event("Shiyu Defense", Done, "Shiyu Defense 7/7 S"),
                event("Deadly Assault", Done, "Deadly Assault 6★")
            ]
        );
        let partly = map_zzz_daily_note(
            &json!({
                "_endgame": {
                    "shiyu": { "hadal_info_v1": { "all_floor_detail": [{ "rating": "A" }, { "star": 3 }, {}] } },
                    "deadlyAssault": { "has_data": true, "total_star": 4 },
                },
            }),
            AT,
        );
        assert_eq!(
            partly.events.unwrap(),
            [
                event("Shiyu Defense", Partial, "Shiyu Defense 1/7 S"),
                event("Deadly Assault", Partial, "Deadly Assault 4★"),
            ]
        );
    }

    #[test]
    fn zzz_maps_shiyu_v2_from_its_brief_or_floors() {
        let from_brief = |brief: Value| {
            map_zzz_daily_note(
                &json!({ "_endgame": { "shiyu": { "hadal_info_v2": { "brief": brief } } } }),
                AT,
            )
            .events
        };
        assert_eq!(
            from_brief(json!({ "rating": "S" })).unwrap(),
            [event("Shiyu Defense", Done, "Shiyu Defense S")]
        );
        assert_eq!(
            from_brief(json!({ "rating": "A", "pass_layer_num": 1 })).unwrap()[0].progress,
            Partial
        );
        assert_eq!(
            from_brief(json!({ "pass_layer_num": 1 })).unwrap(),
            [event("Shiyu Defense", Partial, "Shiyu Defense")]
        );
        assert_eq!(
            from_brief(json!({ "rating": " S+ " })).unwrap(),
            [event("Shiyu Defense", Done, "Shiyu Defense S+")]
        );
        assert_eq!(from_brief(json!({})), None);
        let floors = map_zzz_daily_note(
            &json!({ "_endgame": { "shiyu": { "hadal_info_v2": { "floor_detail": [{ "rating": "S" }, { "rating": "S+" }] } } } }),
            AT,
        );
        assert_eq!(floors.events.unwrap()[0].progress, Done);
    }

    #[test]
    fn checkins_are_read_across_games_and_unsigned_ones_skipped() {
        let signed = json!({ "_checkin": { "is_sign": true } });
        let genshin = map_genshin_daily_note(&signed, AT);
        assert_eq!(genshin.tasks, [TaskObservation::check("genshin-hoyolab", true)]);
        assert_eq!(genshin.summary, ["HoYoLAB check-in (done)"]);
        let unsigned = map_genshin_daily_note(&json!({ "_checkin": { "is_sign": false } }), AT);
        assert!(unsigned.tasks.is_empty() && unsigned.summary.is_empty());
        assert_eq!(
            map_hsr_daily_note(&signed, AT).tasks,
            [TaskObservation::check("hsr-hoyolab", true)]
        );
        assert_eq!(
            map_zzz_daily_note(&signed, AT).tasks,
            [TaskObservation::check("zzz-hoyolab", true)]
        );
    }

    #[test]
    fn servers_come_from_memoria_ids() {
        assert_eq!(
            hoyolab_server_for(ConnectorPreset::Genshin, Some("eu"), None),
            Some("os_euro")
        );
        assert_eq!(
            hoyolab_server_for(ConnectorPreset::Hsr, Some("tw"), None),
            Some("prod_official_cht")
        );
        assert_eq!(
            hoyolab_server_for(ConnectorPreset::Zzz, Some("asia"), None),
            Some("prod_gf_jp")
        );
        assert_eq!(hoyolab_server_for(ConnectorPreset::Genshin, Some("cn"), None), None);
        assert_eq!(
            hoyolab_server_for(ConnectorPreset::Endfield, Some("eu"), Some("600000001")),
            None
        );
    }

    #[test]
    fn servers_prefer_the_uid_prefix() {
        let server = |preset, id, uid| hoyolab_server_for(preset, id, Some(uid));
        assert_eq!(
            server(ConnectorPreset::Genshin, Some("eu"), "612345678"),
            Some("os_usa")
        );
        assert_eq!(server(ConnectorPreset::Genshin, None, "1812345678"), Some("os_asia"));
        assert_eq!(
            server(ConnectorPreset::Hsr, None, "700000001"),
            Some("prod_official_eur")
        );
        assert_eq!(
            server(ConnectorPreset::Hsr, None, "900000001"),
            Some("prod_official_cht")
        );
        assert_eq!(server(ConnectorPreset::Zzz, None, "1500012345"), Some("prod_gf_eu"));
        assert_eq!(server(ConnectorPreset::Zzz, None, "1700012345"), Some("prod_gf_sg"));
        assert_eq!(server(ConnectorPreset::Zzz, Some("na"), "999"), Some("prod_gf_us"));
        assert_eq!(
            server(ConnectorPreset::Genshin, Some("eu"), " 612345678 "),
            Some("os_usa")
        );
        assert_eq!(server(ConnectorPreset::Genshin, Some("eu"), "6x"), Some("os_euro"));
    }

    #[test]
    fn retcodes_are_explained() {
        let kind = |code| hoyolab_error_guidance(code).kind;
        assert_eq!(kind(0), GuidanceKind::Ok);
        assert_eq!(kind(10102), GuidanceKind::NotesOff);
        assert_eq!(kind(1034), GuidanceKind::Captcha);
        for code in [-100, 10001, 10103, -10001] {
            assert_eq!(kind(code), GuidanceKind::Auth, "{code}");
        }
        assert_eq!(kind(10101), GuidanceKind::RateLimit);
        assert_eq!(kind(-110), GuidanceKind::RateLimit);
        assert!(hoyolab_error_guidance(10104).message.contains("UID"));
        let gateway = hoyolab_error_guidance(-502);
        assert!(gateway.kind == GuidanceKind::Error && gateway.message.contains("-502"));
        assert_eq!(
            hoyolab_error_guidance(42).message,
            "HoYoLAB returned an error (code 42). Try again later."
        );
        let other = hoyolab_error_guidance(-1);
        assert!(other.kind == GuidanceKind::Error && other.message.contains("-1"));
        let refused = hoyolab_error_guidance(-10001).message;
        assert!(refused.contains("Battle Chronicle") && refused.contains("sign in again"));
        assert_eq!(
            serde_json::to_value(hoyolab_error_guidance(1034)).unwrap()["kind"],
            "captcha"
        );
    }
}
