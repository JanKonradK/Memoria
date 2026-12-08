//! A port of `shared/test/connectors-ocr.test.ts`, fixtures and all.

use memoria_connectors::model::{Cadence, EventProgress, EventType, Game, GameEvent, Resource, Task, TaskMode};
use memoria_connectors::ocr_match::{
    OcrCapture, OcrConfidence, OcrEventCandidate, OcrField, OcrInferContext, OcrPass, OcrPassName, OcrReadingCandidate,
    OcrReadingRule, OcrSavingsField, OcrScreenshotContext, OcrScreenshotInput, OcrScreenshotMatches, OcrTaskAction,
    infer_screenshot_game, match_ocr_readings, match_screenshot_ocr, match_screenshot_ocr_passes,
};
use memoria_connectors::presets::PRESETS;
use serde_json::{Value, json};

use OcrConfidence::{High, Low, Medium};
use OcrField::{Reserve, Value as Bar};

const DAY: i64 = 86_400_000;
/// `Date.UTC(2026, 10, 24, 12)`.
const AT: i64 = 1_795_521_600_000;

// ---------------------------------------------------------------------------
// Helpers, with `shared/test/helpers.ts`'s defaults.
// ---------------------------------------------------------------------------

fn game(id: &str, name: &str, short: &str, preset: &str) -> Game {
    Game {
        id: id.into(),
        name: name.into(),
        short: short.into(),
        preset_key: Some(preset.into()),
        deleted: false,
    }
}

fn keyed(id: &str, preset: &str, short: &str) -> Game {
    game(id, "Testland", short, preset)
}

fn genshin() -> Game {
    game("gi", "Genshin Impact", "Genshin", "genshin")
}

fn hsr() -> Game {
    game("hsr", "Honkai: Star Rail", "HSR", "hsr")
}

fn zzz() -> Game {
    game("zzz", "Zenless Zone Zero", "ZZZ", "zzz")
}

fn wuwa() -> Game {
    game("ww", "Wuthering Waves", "WuWa", "wuwa")
}

fn resource(id: &str, game_id: &str, name: &str, cap: f64) -> Resource {
    Resource {
        id: id.into(),
        game_id: game_id.into(),
        name: name.into(),
        cap,
        ..Resource::default()
    }
}

fn reserved(mut res: Resource, reserve_cap: f64, label: Option<&str>) -> Resource {
    res.reserve_cap = reserve_cap;
    res.reserve_label = label.map(str::to_string);
    res
}

fn task(id: &str, game_id: &str, name: &str, key: &str) -> Task {
    Task {
        id: id.into(),
        game_id: game_id.into(),
        name: name.into(),
        preset_task_key: Some(key.into()),
        ..Task::default()
    }
}

fn counted(task: Task, target: u64) -> Task {
    Task {
        cadence: Cadence::Weekly,
        mode: Some(TaskMode::Count),
        count_target: Some(target),
        ..task
    }
}

fn checked(task: Task) -> Task {
    Task {
        mode: Some(TaskMode::Check),
        ..task
    }
}

fn event(id: &str, game_id: &str, name: &str, kind: EventType, start: i64, end: i64) -> GameEvent {
    GameEvent {
        id: id.into(),
        game_id: game_id.into(),
        name: name.into(),
        kind,
        start,
        end,
        deleted: false,
    }
}

fn open(id: &str, game_id: &str, name: &str) -> GameEvent {
    event(id, game_id, name, EventType::Cycle, AT - 5 * DAY, AT + 5 * DAY)
}

fn strings(lines: &[&str]) -> Vec<String> {
    lines.iter().map(|line| line.to_string()).collect()
}

fn ctx<'a>(game: Option<&'a Game>, resources: &'a [Resource], tasks: &'a [Task]) -> OcrScreenshotContext<'a> {
    OcrScreenshotContext {
        game,
        resources,
        tasks,
        ..OcrScreenshotContext::default()
    }
}

fn screen(lines: &[&str], context: &OcrScreenshotContext<'_>) -> OcrScreenshotMatches {
    match_screenshot_ocr(lines, context)
}

fn infer(lines: &[&str], games: &[Game], resources: &[Resource], tasks: &[Task]) -> Option<String> {
    let lines = strings(lines);
    infer_screenshot_game(
        &OcrScreenshotInput {
            lines: &lines,
            ..OcrScreenshotInput::default()
        },
        &OcrInferContext {
            games,
            resources,
            tasks,
            ..OcrInferContext::default()
        },
    )
}

/// Resource id, field, value and confidence of each reading.
fn readings(found: &[OcrReadingCandidate]) -> Vec<(&str, OcrField, u64, OcrConfidence)> {
    found
        .iter()
        .map(|r| (r.resource_id.as_str(), r.field, r.value, r.confidence))
        .collect()
}

fn fields(found: &[OcrReadingCandidate]) -> Vec<OcrField> {
    found.iter().map(|r| r.field).collect()
}

fn reading(
    id: &str,
    name: &str,
    field: OcrField,
    value: u64,
    cap: f64,
    confidence: OcrConfidence,
    line: &str,
) -> OcrReadingCandidate {
    OcrReadingCandidate {
        resource_id: id.into(),
        resource_name: name.into(),
        field,
        value,
        cap,
        confidence,
        line: line.into(),
        rule: None,
    }
}

// ---------------------------------------------------------------------------
// matchOcrReadings.
// ---------------------------------------------------------------------------

fn resin() -> Resource {
    resource("resin", "g1", "Original Resin", 200.0)
}

fn tb() -> Resource {
    reserved(
        resource("tb", "g1", "Trailblaze Power", 240.0),
        2400.0,
        Some("Reserve TB Power"),
    )
}

fn waveplates() -> Resource {
    reserved(
        resource("wp", "g1", "Waveplates", 240.0),
        480.0,
        Some("Waveplate Crystals"),
    )
}

#[test]
fn matches_fractions_only_against_known_caps() {
    let found = match_ocr_readings(&["Resin 120/200", "HP 3500/9000"], &[resin(), tb()]);
    assert_eq!(
        found,
        [reading(
            "resin",
            "Original Resin",
            Bar,
            120,
            200.0,
            High,
            "Resin 120/200"
        )]
    );
}

#[test]
fn fixes_digit_glitches_inside_fractions() {
    let found = match_ocr_readings(&["l2O / 2OO"], &[resin()]);
    assert_eq!((found[0].value, found[0].confidence), (120, High));
}

#[test]
fn accepts_overflow_as_medium_and_drops_implausible_values() {
    let found = match_ocr_readings(&["300/240"], &[tb()]);
    assert_eq!((found[0].value, found[0].confidence), (300, Medium));
    assert!(match_ocr_readings(&["900/240"], &[tb()]).is_empty());
}

#[test]
fn reads_label_anchored_reserve_numbers() {
    let found = match_ocr_readings(&["180/240", "Reserve TB Power: 1500"], &[tb()]);
    assert_eq!(
        readings(&found),
        [("tb", Bar, 180, High), ("tb", Reserve, 1500, Medium)]
    );
    let backup = match_ocr_readings(&["Backup 900"], &[tb()]);
    assert_eq!((backup[0].field, backup[0].confidence), (Reserve, Low));
    assert!(match_ocr_readings(&["Backup 9000"], &[tb()]).is_empty());
}

#[test]
fn keeps_the_most_confident_reading_per_resource_and_skips_deleted_ones() {
    let found = match_ocr_readings(&["400/200", "150/200"], &[resin()]);
    assert_eq!(readings(&found), [("resin", Bar, 150, High)]);
    let gone = Resource {
        deleted: true,
        ..resin()
    };
    assert!(match_ocr_readings(&["120/200"], &[gone]).is_empty());
}

#[test]
fn reads_wuwa_waveplate_crystals_as_a_reserve_fraction() {
    let found = match_ocr_readings(&["Waveplate Crystals 320/480", "180/240"], &[waveplates()]);
    assert_eq!(
        found,
        [
            reading(
                "wp",
                "Waveplates",
                Reserve,
                320,
                480.0,
                High,
                "Waveplate Crystals 320/480"
            ),
            reading("wp", "Waveplates", Bar, 180, 240.0, High, "180/240"),
        ]
    );
}

#[test]
fn trusts_an_unlabelled_reserve_fraction_only_when_no_main_bar_shares_the_cap() {
    let found = match_ocr_readings(&["320/480"], &[waveplates()]);
    assert_eq!(readings(&found), [("wp", Reserve, 320, Medium)]);
    assert_eq!(found[0].cap, 480.0);
    let bar480 = resource("other", "g1", "Other", 480.0);
    let found = match_ocr_readings(&["320/480"], &[waveplates(), bar480]);
    assert_eq!(
        found
            .iter()
            .map(|r| (r.resource_id.as_str(), r.field, r.value))
            .collect::<Vec<_>>(),
        [("other", Bar, 320)]
    );
    assert!(match_ocr_readings(&["600/480"], &[waveplates()]).is_empty());
}

#[test]
fn reads_nte_photo_paper_supply_and_hsr_reserved_trailblaze_power_fractions() {
    let pixels = reserved(
        resource("px", "g1", "Character Pixels", 240.0),
        2400.0,
        Some("Photo Paper Supply"),
    );
    let found = match_ocr_readings(&["Photo Paper Supply 1200/2400"], &[pixels]);
    assert_eq!(readings(&found), [("px", Reserve, 1200, High)]);
    assert_eq!(found[0].cap, 2400.0);
    let found = match_ocr_readings(&["Reserved Trailblaze Power 1500 / 2400"], &[tb()]);
    assert_eq!(readings(&found), [("tb", Reserve, 1500, High)]);
}

#[test]
fn matches_the_generic_essence_and_waveplate_crystal_labels_beside_a_number() {
    let plain = reserved(resource("plain", "g1", "Stamina", 160.0), 999.0, None);
    let first = |lines: &[&str], res: &Resource| {
        let found = match_ocr_readings(lines, std::slice::from_ref(res));
        (found[0].field, found[0].value, found[0].confidence)
    };
    assert_eq!(first(&["Essence 420"], &plain), (Reserve, 420, Low));
    assert_eq!(first(&["Waveplate Crystal: 75"], &plain), (Reserve, 75, Low));
    assert_eq!(first(&["Waveplate Crystals 75"], &waveplates()), (Reserve, 75, Medium));
}

// ---------------------------------------------------------------------------
// matchScreenshotOcr.
// ---------------------------------------------------------------------------

fn gi_resin() -> Resource {
    resource("gi-resin", "gi", "Original Resin", 200.0)
}

fn gi_commissions() -> Task {
    checked(task("gi-comm", "gi", "Daily Commissions ×4", "genshin-commissions"))
}

fn gi_bosses() -> Task {
    counted(task("gi-boss", "gi", "Weekly Bosses ×3", "genshin-weekly-bosses"), 3)
}

fn tasks_of(found: &OcrScreenshotMatches) -> Vec<(&str, OcrTaskAction, Option<u64>, OcrConfidence)> {
    found
        .tasks
        .iter()
        .map(|t| (t.task_id.as_str(), t.action, t.count_done, t.confidence))
        .collect()
}

fn savings_of(found: &OcrScreenshotMatches) -> Vec<(OcrSavingsField, &str, u64, OcrConfidence)> {
    found
        .savings
        .iter()
        .map(|s| (s.field, s.label.as_str(), s.value, s.confidence))
        .collect()
}

#[test]
fn reads_a_whole_genshin_screen_in_one_pass() {
    let gi = genshin();
    let condensed = resource("gi-cond", "gi", "Condensed Resin", 5.0);
    let resources = [gi_resin(), condensed];
    let tasks = [gi_commissions(), gi_bosses()];
    let found = screen(
        &[
            "Original Resin 145/200",
            "Condensed Resin 4/5",
            "Daily Commissions 4/4",
            "Weekly Boss Half-Cost Remaining 1/3",
            "Primogems 14,250",
            "Intertwined Fate 23",
        ],
        &ctx(Some(&gi), &resources, &tasks),
    );
    assert_eq!(
        readings(&found.readings),
        [("gi-resin", Bar, 145, High), ("gi-cond", Bar, 4, High)]
    );
    assert_eq!(
        tasks_of(&found),
        [
            ("gi-comm", OcrTaskAction::Done, None, High),
            ("gi-boss", OcrTaskAction::Count, Some(2), High)
        ]
    );
    assert_eq!(found.tasks[1].count_target, Some(3));
    assert_eq!(
        savings_of(&found),
        [
            (OcrSavingsField::Currency, "Primogems", 14250, High),
            (OcrSavingsField::Tickets, "Intertwined Fate", 23, High),
        ]
    );
}

fn hsr_power(label: &str) -> Resource {
    reserved(resource("tbp", "hsr", "Trailblaze Power", 300.0), 2400.0, Some(label))
}

fn hsr_echo() -> Task {
    counted(task("echo", "hsr", "Echo of War ×3", "hsr-echo-of-war"), 3)
}

#[test]
fn reads_hsr_power_reserve_jade_passes_and_echo_of_war() {
    let game = hsr();
    let resources = [hsr_power("Reserve TB Power")];
    let tasks = [hsr_echo()];
    let found = screen(
        &[
            "180/300",
            "Reserved Trailblaze Power 1200/2400",
            "Stellar Jade 8,960",
            "Star Rail Special Pass 15",
            "Echo of War Remaining 2/3",
        ],
        &ctx(Some(&game), &resources, &tasks),
    );
    assert_eq!(
        found.readings.iter().map(|r| (r.field, r.value)).collect::<Vec<_>>(),
        [(Bar, 180), (Reserve, 1200)]
    );
    assert_eq!(
        found
            .tasks
            .iter()
            .map(|t| (t.task_id.as_str(), t.count_done))
            .collect::<Vec<_>>(),
        [("echo", Some(1))]
    );
    assert_eq!(
        found
            .savings
            .iter()
            .map(|s| (s.field, s.label.as_str(), s.value))
            .collect::<Vec<_>>(),
        [
            (OcrSavingsField::Currency, "Stellar Jade", 8960),
            (OcrSavingsField::Tickets, "Star Rail Special Pass", 15)
        ]
    );
}

#[test]
fn reads_zzz_and_wuwa_screens() {
    let z = zzz();
    let battery = [reserved(
        resource("bat", "zzz", "Battery Charge", 240.0),
        2400.0,
        Some("Backup Battery Charge"),
    )];
    let found = screen(
        &[
            "190/240",
            "Backup Battery 600",
            "Polychrome 12000",
            "Encrypted Master Tape 10",
        ],
        &ctx(Some(&z), &battery, &[]),
    );
    assert_eq!(
        found.readings.iter().map(|r| (r.field, r.value)).collect::<Vec<_>>(),
        [(Bar, 190), (Reserve, 600)]
    );
    assert_eq!(found.savings.iter().map(|s| s.value).collect::<Vec<_>>(), [12000, 10]);

    let w = wuwa();
    let plates = [reserved(resource("wp", "ww", "Waveplates", 240.0), 480.0, None)];
    let found = screen(
        &["180/240", "Astrite 6400", "Radiant Tide 8"],
        &ctx(Some(&w), &plates, &[]),
    );
    assert_eq!(
        found
            .readings
            .iter()
            .map(|r| (r.resource_id.as_str(), r.value))
            .collect::<Vec<_>>(),
        [("wp", 180)]
    );
    assert_eq!(
        found
            .savings
            .iter()
            .map(|s| (s.label.as_str(), s.value))
            .collect::<Vec<_>>(),
        [("Astrite", 6400), ("Radiant Tide", 8)]
    );
}

fn sanity_and_stamina() -> [Resource; 2] {
    [
        resource("a", "g", "Sanity", 240.0),
        resource("b", "g", "Stamina", 240.0),
    ]
}

#[test]
fn prefers_the_bar_the_line_names_when_two_share_a_cap() {
    let both = sanity_and_stamina();
    let found = screen(&["Sanity 100/240"], &ctx(None, &both, &[]));
    assert_eq!(
        found
            .readings
            .iter()
            .map(|r| r.resource_id.as_str())
            .collect::<Vec<_>>(),
        ["a"]
    );
    assert_eq!(screen(&["100/240"], &ctx(None, &both, &[])).readings.len(), 2);
}

#[test]
fn never_invents_tasks_or_savings_from_unlabelled_numbers() {
    let gi = genshin();
    let tasks = [gi_commissions(), gi_bosses()];
    let found = screen(
        &["3/5", "2/3", "Primogems 120/200", "14250", "Primogems 900000000"],
        &ctx(Some(&gi), &[], &tasks),
    );
    assert!(found.tasks.is_empty());
    assert!(found.savings.is_empty());
    assert!(
        screen(&["Intertwined Fate 20000"], &ctx(Some(&gi), &[], &[]))
            .savings
            .is_empty()
    );
    let commissions = [gi_commissions()];
    assert!(
        screen(&["Daily Commissions 2/4"], &ctx(Some(&gi), &[], &commissions))
            .tasks
            .is_empty()
    );
    let bosses = [gi_bosses()];
    let found = screen(&["Weekly Bosses 2/3"], &ctx(Some(&gi), &[], &bosses));
    assert_eq!(found.tasks.iter().map(|t| t.count_done).collect::<Vec<_>>(), [Some(2)]);
}

#[test]
fn fixes_o_l_slips_only_inside_numbers_beside_a_label() {
    let gi = genshin();
    let found = screen(&["Primogems l4,25O", "Intertwined Fate lol"], &ctx(Some(&gi), &[], &[]));
    assert_eq!(
        found.savings.iter().map(|s| (s.field, s.value)).collect::<Vec<_>>(),
        [(OcrSavingsField::Currency, 14250)]
    );
}

// ---------------------------------------------------------------------------
// inferScreenshotGame.
// ---------------------------------------------------------------------------

fn shared_cap_world() -> ([Game; 3], [Resource; 3], [Task; 1]) {
    (
        [zzz(), wuwa(), game("nte", "Neverness to Everness", "NTE", "nte")],
        [
            reserved(resource("bat", "zzz", "Battery Charge", 240.0), 2400.0, None),
            reserved(resource("wp", "ww", "Waveplates", 240.0), 480.0, None),
            reserved(resource("px", "nte", "Character Pixels", 240.0), 2400.0, None),
        ],
        [task("act", "ww", "Daily Activity (100)", "wuwa-daily-activity")],
    )
}

#[test]
fn resolves_a_shared_240_cap_from_savings_tasks_and_labels() {
    let (games, resources, tasks) = shared_cap_world();
    assert_eq!(infer(&["190/240"], &games, &resources, &tasks), None);
    assert_eq!(
        infer(&["190/240", "Polychrome 12000"], &games, &resources, &tasks).as_deref(),
        Some("zzz")
    );
    assert_eq!(
        infer(&["180/240", "Daily Activity 100/100"], &games, &resources, &tasks).as_deref(),
        Some("ww")
    );
    assert_eq!(
        infer(&["Pixels 200/240"], &games, &resources, &tasks).as_deref(),
        Some("nte")
    );
    assert_eq!(infer(&["nothing here"], &games, &resources, &tasks), None);
}

#[test]
fn infer_skips_deleted_games() {
    let (mut games, resources, tasks) = shared_cap_world();
    games[0].deleted = true;
    assert_eq!(
        infer(&["190/240", "Polychrome 12000"], &games, &resources, &tasks),
        None
    );
}

// ---------------------------------------------------------------------------
// Fractions with thousands, glyphs and dates.
// ---------------------------------------------------------------------------

#[test]
fn reads_comma_and_space_grouped_fractions() {
    let reserve = reserved(
        resource("tb", "g1", "Trailblaze Power", 300.0),
        2400.0,
        Some("Reserved Trailblaze Power"),
    );
    for line in ["1,200/2,400", "1 200 / 2 400", "1200/2400"] {
        let found = match_ocr_readings(&[line], std::slice::from_ref(&reserve));
        assert_eq!(
            found.iter().map(|r| (r.field, r.value, r.cap)).collect::<Vec<_>>(),
            [(Reserve, 1200, 2400.0)],
            "{line}"
        );
    }
    let found = match_ocr_readings(&["Lv 80 145/200"], &[resin()]);
    assert_eq!(readings(&found), [("resin", Bar, 145, High)]);
}

#[test]
fn reads_past_a_stray_hud_glyph_before_a_tracked_cap() {
    for line in ["◆145/200", "★145/200", "Q145/200", "×145/200"] {
        let found = match_ocr_readings(&[line], &[resin()]);
        assert_eq!(
            found
                .iter()
                .map(|r| (r.resource_id.as_str(), r.value))
                .collect::<Vec<_>>(),
            [("resin", 145)],
            "{line}"
        );
    }
    assert_eq!(match_ocr_readings(&["o86/200"], &[resin()])[0].value, 86);
    assert_eq!(match_ocr_readings(&["Resin |145/200"], &[resin()])[0].value, 145);
    assert_eq!(match_ocr_readings(&["|45/200"], &[resin()])[0].value, 145);
}

#[test]
fn rejects_versions_words_dates_and_times() {
    let three = resource("three", "g1", "Attempts", 3.0);
    let hours = resource("hours", "g1", "Outpost", 24.0);
    assert!(match_ocr_readings(&["v2/3", "level2/3", "Lv2/3"], &[three]).is_empty());
    assert!(match_ocr_readings(&["2026/11/24", "11/24/2026", "Ends 11/24 04:00"], &[hours]).is_empty());
    assert!(match_ocr_readings(&["2026/11"], &[resource("m", "g1", "Resin", 11.0)]).is_empty());
}

// ---------------------------------------------------------------------------
// Split labels and regions.
// ---------------------------------------------------------------------------

struct Hsr {
    game: Game,
    resources: [Resource; 1],
    tasks: [Task; 3],
}

impl Hsr {
    fn new() -> Self {
        let universe = Task {
            cadence: Cadence::Weekly,
            ..task(
                "uni",
                "hsr",
                "Weekly points: Divergent Universe / Currency Wars",
                "hsr-universe",
            )
        };
        Self {
            game: hsr(),
            resources: [hsr_power("Reserved Trailblaze Power")],
            tasks: [
                task("train", "hsr", "Daily Training (500)", "hsr-daily-training"),
                universe,
                hsr_echo(),
            ],
        }
    }

    fn read(&self, lines: &[&str]) -> OcrScreenshotMatches {
        screen(lines, &ctx(Some(&self.game), &self.resources, &self.tasks))
    }
}

#[test]
fn pairs_a_task_label_with_the_value_on_the_next_line() {
    let hsr = Hsr::new();
    for value in ["500/500", "Active Score 500/500"] {
        let found = hsr.read(&["Daily Training", value]);
        assert_eq!(
            tasks_of(&found),
            [("train", OcrTaskAction::Done, None, High)],
            "{value}"
        );
    }
    for label in ["Divergent Universe", "Simulated Universe", "Currency Wars"] {
        for value in ["14,000 / 14,000", "14000/14000", "8,000/8,000"] {
            let found = hsr.read(&[label, value]);
            assert_eq!(
                found
                    .tasks
                    .iter()
                    .map(|t| (t.task_id.as_str(), t.action))
                    .collect::<Vec<_>>(),
                [("uni", OcrTaskAction::Done)],
                "{label} {value}"
            );
        }
    }
    let found = hsr.read(&["Echo of War", "Remaining: 1/3"]);
    assert_eq!(
        found
            .tasks
            .iter()
            .map(|t| (t.task_id.as_str(), t.count_done, t.line.as_str()))
            .collect::<Vec<_>>(),
        [("echo", Some(2), "Echo of War Remaining: 1/3")]
    );
    let found = hsr.read(&["Echo of War", "2/3"]);
    assert_eq!(tasks_of(&found), [("echo", OcrTaskAction::Count, Some(2), High)]);
}

#[test]
fn reads_a_value_above_its_label_one_step_less_sure() {
    let hsr = Hsr::new();
    assert_eq!(
        tasks_of(&hsr.read(&["2/3", "Echo of War"])),
        [("echo", OcrTaskAction::Count, Some(2), Medium)]
    );
    let found = hsr.read(&["14,250", "Stellar Jade"]);
    assert_eq!(
        found
            .savings
            .iter()
            .map(|s| (s.field, s.value, s.confidence))
            .collect::<Vec<_>>(),
        [(OcrSavingsField::Currency, 14250, Medium)]
    );
}

#[test]
fn never_pairs_across_a_region_break_a_labelled_line_or_a_bar_reading() {
    let hsr = Hsr::new();
    assert!(hsr.read(&["Daily Training", "", "500/500"]).tasks.is_empty());
    assert!(hsr.read(&["Echo of War", "   ", "2/3"]).tasks.is_empty());
    assert!(hsr.read(&["Stellar Jade", "", "14,250"]).savings.is_empty());
    // The next line belongs to a label of its own.
    let found = hsr.read(&["Daily Training", "Echo of War 2/3"]);
    assert_eq!(
        found.tasks.iter().map(|t| t.task_id.as_str()).collect::<Vec<_>>(),
        ["echo"]
    );
    // 180/300 is the Trailblaze Power bar, not Echo of War progress.
    let bar_line = hsr.read(&["Echo of War", "180/300"]);
    assert!(bar_line.tasks.is_empty());
    assert_eq!(
        bar_line
            .readings
            .iter()
            .map(|r| (r.resource_id.as_str(), r.value))
            .collect::<Vec<_>>(),
        [("tbp", 180)]
    );
    // A number already under its own label stays with it.
    let found = hsr.read(&["Stellar Jade", "14,250", "Star Rail Special Pass"]);
    assert_eq!(
        found.savings.iter().map(|s| (s.field, s.value)).collect::<Vec<_>>(),
        [(OcrSavingsField::Currency, 14250)]
    );
    // A label line with numbers of its own never borrows.
    assert!(hsr.read(&["Stellar Jade 120/200", "14250"]).savings.is_empty());
}

#[test]
fn reads_split_reserve_labels_and_savings() {
    let hsr = Hsr::new();
    let found = hsr.read(&["Reserved Trailblaze Power", "1,200/2,400"]);
    assert_eq!(
        found
            .readings
            .iter()
            .map(|r| (r.field, r.value, r.confidence, r.line.as_str()))
            .collect::<Vec<_>>(),
        [(Reserve, 1200, High, "Reserved Trailblaze Power 1,200/2,400")]
    );
    let found = hsr.read(&["Reserved Trailblaze Power", "1200"]);
    assert_eq!(
        found
            .readings
            .iter()
            .map(|r| (r.field, r.value, r.confidence))
            .collect::<Vec<_>>(),
        [(Reserve, 1200, Medium)]
    );
    let found = match_ocr_readings(&["Reserved Trailblaze Power 1200"], &[hsr_power("Reserve TB Power")]);
    assert_eq!(
        found
            .iter()
            .map(|r| (r.field, r.value, r.confidence))
            .collect::<Vec<_>>(),
        [(Reserve, 1200, Medium)]
    );
    let found = hsr.read(&["Stellar Jade", "14,250", "Star Rail Special Pass", "42"]);
    assert_eq!(
        found
            .savings
            .iter()
            .map(|s| (s.field, s.value, s.confidence))
            .collect::<Vec<_>>(),
        [
            (OcrSavingsField::Currency, 14250, High),
            (OcrSavingsField::Tickets, 42, High)
        ]
    );
}

#[test]
fn reads_split_savings_for_every_preset_currency() {
    let cases = [
        ("genshin", "Primogems", "28,410", 28410),
        ("genshin", "Intertwined Fate", "35", 35),
        ("wuwa", "Astrite", "19,200", 19200),
        ("zzz", "Polychrome", "12,800", 12800),
        ("endfield", "Oroberyl", "15,400", 15400),
    ];
    for (preset, label, value, expected) in cases {
        let game = keyed(preset, preset, preset);
        let found = screen(&[label, value], &ctx(Some(&game), &[], &[]));
        assert_eq!(
            found
                .savings
                .iter()
                .map(|s| (s.label.as_str(), s.value, s.confidence))
                .collect::<Vec<_>>(),
            [(label, expected, High)],
            "{preset} {label}"
        );
    }
}

#[test]
fn reads_genshin_and_zzz_task_splits() {
    let gi = keyed("gi", "genshin", "Genshin");
    let tasks = [
        checked(task("comm", "gi", "Daily Commissions ×4", "genshin-commissions")),
        counted(task("boss", "gi", "Weekly Bosses ×3", "genshin-weekly-bosses"), 3),
    ];
    let found = screen(
        &["Daily Commissions", "4/4", "Weekly Boss", "Remaining 1/3"],
        &ctx(Some(&gi), &[], &tasks),
    );
    assert_eq!(
        found
            .tasks
            .iter()
            .map(|t| (t.task_id.as_str(), t.action, t.count_done))
            .collect::<Vec<_>>(),
        [
            ("comm", OcrTaskAction::Done, None),
            ("boss", OcrTaskAction::Count, Some(2))
        ]
    );

    let z = keyed("zzz", "zzz", "ZZZ");
    let engagement = [task("eng", "zzz", "Daily Engagement (400)", "zzz-engagement")];
    let found = screen(&["Errands", "400/400"], &ctx(Some(&z), &[], &engagement));
    assert_eq!(
        found
            .tasks
            .iter()
            .map(|t| (t.task_id.as_str(), t.action))
            .collect::<Vec<_>>(),
        [("eng", OcrTaskAction::Done)]
    );
}

#[test]
fn names_the_bar_on_the_line_above_its_number_when_two_share_a_cap() {
    let both = sanity_and_stamina();
    let found = screen(&["Sanity", "100/240"], &ctx(None, &both, &[]));
    assert_eq!(
        found
            .readings
            .iter()
            .map(|r| (r.resource_id.as_str(), r.line.as_str()))
            .collect::<Vec<_>>(),
        [("a", "Sanity 100/240")]
    );
    assert_eq!(
        screen(&["Sanity", "", "100/240"], &ctx(None, &both, &[]))
            .readings
            .len(),
        2
    );
}

#[test]
fn keeps_the_most_confident_candidate_when_snipped_regions_overlap() {
    let hsr = Hsr::new();
    let found = hsr.read(&[
        "14,250",
        "Stellar Jade",
        "",
        "Stellar Jade 14,250",
        "",
        "180/300",
        "",
        "Trailblaze Power 180/300",
    ]);
    assert_eq!(
        found
            .savings
            .iter()
            .map(|s| (s.field, s.value, s.confidence, s.line.as_str()))
            .collect::<Vec<_>>(),
        [(OcrSavingsField::Currency, 14250, High, "Stellar Jade 14,250")]
    );
    assert_eq!(
        found
            .readings
            .iter()
            .map(|r| (r.resource_id.as_str(), r.field, r.value))
            .collect::<Vec<_>>(),
        [("tbp", Bar, 180)]
    );
}

// ---------------------------------------------------------------------------
// Endgame cycles.
// ---------------------------------------------------------------------------

fn cycle_events() -> Vec<GameEvent> {
    vec![
        event("abyss-old", "gi", "Spiral Abyss", EventType::Cycle, 0, AT - 900_000_000),
        open("abyss", "gi", "Spiral Abyss"),
        open("theater", "gi", "Imaginarium Theater"),
        open("moc", "hsr", "Memory of Chaos"),
        open("pf", "hsr", "Pure Fiction"),
        open("as", "hsr", "Apocalyptic Shadow"),
        open("shiyu", "zzz", "Shiyu Defense: Critical"),
        open("da", "zzz", "Deadly Assault"),
        open("toa", "ww", "Tower of Adversity"),
        GameEvent {
            deleted: true,
            ..open("gone", "ww", "Whimpering Wastes")
        },
        event("banner", "gi", "Spiral Abyss banner", EventType::Banner, 0, AT * 2),
    ]
}

fn read_events(lines: &[&str], game: &Game) -> Vec<OcrEventCandidate> {
    let events = cycle_events();
    screen(
        lines,
        &OcrScreenshotContext {
            game: Some(game),
            events: &events,
            observed_at: Some(AT),
            ..OcrScreenshotContext::default()
        },
    )
    .events
}

/// Event id, progress, parts and detail.
type EventView<'a> = (&'a str, EventProgress, Option<u64>, Option<u64>, &'a str);

fn events_of(found: &[OcrEventCandidate]) -> Vec<EventView<'_>> {
    found
        .iter()
        .map(|e| {
            (
                e.event_id.as_str(),
                e.progress,
                e.parts_done,
                e.parts_total,
                e.detail.as_str(),
            )
        })
        .collect()
}

fn confidences(found: &[OcrEventCandidate]) -> Vec<OcrConfidence> {
    found.iter().map(|e| e.confidence).collect()
}

use EventProgress::{Done, Partial};

#[test]
fn reads_genshin_stars_floors_and_acts() {
    let gi = genshin();
    assert_eq!(
        read_events(&["Spiral Abyss 36/36"], &gi),
        [OcrEventCandidate {
            event_id: "abyss".into(),
            event_name: "Spiral Abyss".into(),
            progress: Done,
            parts_done: Some(36),
            parts_total: Some(36),
            detail: "36/36 ★".into(),
            line: "Spiral Abyss 36/36".into(),
            confidence: High,
        }]
    );
    let found = read_events(&["Spiral Abyss", "Abyssal Stars 33/36"], &gi);
    assert_eq!(events_of(&found), [("abyss", Partial, Some(33), Some(36), "33/36 ★")]);
    let found = read_events(&["Spiral Abyss", "Floor 12"], &gi);
    assert_eq!(events_of(&found), [("abyss", Done, Some(12), Some(12), "Floor 12")]);
    assert_eq!(confidences(&found), [Medium]);
    let found = read_events(&["Imaginarium Theater", "Act 10"], &gi);
    assert_eq!(events_of(&found), [("theater", Done, Some(10), Some(10), "Act 10")]);
    assert_eq!(confidences(&found), [High]);
    let found = read_events(&["Imaginarium Theater 9/10"], &gi);
    assert_eq!(events_of(&found), [("theater", Partial, Some(9), Some(10), "9/10")]);
}

#[test]
fn reads_hsr_zzz_and_wuwa_endgame_screens() {
    let (h, z, w) = (hsr(), zzz(), wuwa());
    assert_eq!(
        events_of(&read_events(&["Forgotten Hall", "Stage 12"], &h)),
        [("moc", Done, Some(12), Some(12), "Stage 12")]
    );
    let found = read_events(&["Memory of Chaos 12/12"], &h);
    assert_eq!(events_of(&found), [("moc", Done, Some(12), Some(12), "12/12")]);
    assert_eq!(confidences(&found), [High]);
    let found = read_events(&["Pure Fiction", "60000"], &h);
    assert_eq!(events_of(&found), [("pf", Partial, None, None, "60,000 pts")]);
    assert_eq!(confidences(&found), [Medium]);
    assert_eq!(
        events_of(&read_events(&["Apocalyptic Shadow 12/12"], &h)),
        [("as", Done, Some(12), Some(12), "12/12 ★")]
    );
    assert_eq!(
        events_of(&read_events(&["Shiyu Defense", "7/7"], &z)),
        [("shiyu", Done, Some(7), Some(7), "7/7")]
    );
    assert_eq!(
        events_of(&read_events(&["Shiyu Defense Rank S"], &z)),
        [("shiyu", Done, None, None, "Rank S")]
    );
    assert_eq!(
        events_of(&read_events(&["Deadly Assault", "9★"], &z)),
        [("da", Done, Some(9), Some(9), "9 ★")]
    );
    assert_eq!(
        events_of(&read_events(&["Deadly Assault 6/9"], &z)),
        [("da", Partial, Some(6), Some(9), "6/9 ★")]
    );
    assert_eq!(
        events_of(&read_events(&["Tower of Adversity", "30/30"], &w)),
        [("toa", Done, Some(30), Some(30), "30/30 ★")]
    );
}

#[test]
fn matches_only_live_cycle_events_of_the_game_open_at_the_time() {
    let (gi, h, w) = (genshin(), hsr(), wuwa());
    assert!(read_events(&["Whimpering Wastes 3/3"], &w).is_empty());
    assert!(read_events(&["Spiral Abyss 36/36"], &h).is_empty());
    assert!(read_events(&["Spiral Abyss 0/36", "Spiral Abyss 120/200"], &gi).is_empty());
    assert!(
        screen(&["Spiral Abyss 36/36"], &ctx(Some(&gi), &[], &[]))
            .events
            .is_empty()
    );
    let events = cycle_events();
    let later = screen(
        &["Spiral Abyss 36/36"],
        &OcrScreenshotContext {
            game: Some(&gi),
            events: &events,
            observed_at: Some(AT + 30 * DAY),
            ..OcrScreenshotContext::default()
        },
    );
    assert!(later.events.is_empty());
}

#[test]
fn reads_any_other_cycle_by_its_own_timeline_name() {
    let nte = game("nte", "Neverness to Everness", "NTE", "nte");
    let rails = [open("rails", "nte", "Beyond the Rails: Sunset Circle")];
    let found = screen(
        &["Beyond the Rails", "8/8"],
        &OcrScreenshotContext {
            game: Some(&nte),
            events: &rails,
            observed_at: Some(AT),
            ..OcrScreenshotContext::default()
        },
    );
    assert_eq!(events_of(&found.events), [("rails", Done, Some(8), Some(8), "8/8")]);
    assert_eq!(confidences(&found.events), [Medium]);
}

#[test]
fn infers_the_game_from_endgame_names_and_split_labels() {
    let games = [genshin(), hsr(), zzz()];
    assert_eq!(
        infer(&["Spiral", "Abyss", "36/36"], &games, &[], &[]).as_deref(),
        Some("gi")
    );
    assert_eq!(infer(&["Memory of Chaos"], &games, &[], &[]).as_deref(), Some("hsr"));
    assert_eq!(
        infer(&["Polychrome", "12,800"], &games, &[], &[]).as_deref(),
        Some("zzz")
    );
    assert_eq!(infer(&["Crystal 900"], &games, &[], &[]), None);
}

// ---------------------------------------------------------------------------
// Real Windows OCR text, collisions across every preset, and the guessing rules.
// ---------------------------------------------------------------------------

/// One game per preset, with the preset's own bars (and any caps a case sets on its own game).
fn preset_world(caps: &serde_json::Map<String, Value>, only: &str) -> (Vec<Game>, Vec<Resource>, Vec<GameEvent>) {
    let games = PRESETS
        .iter()
        .map(|preset| game(preset.key, preset.name, preset.short, preset.key))
        .collect();
    let resources = PRESETS
        .iter()
        .flat_map(|preset| {
            preset.resources.iter().enumerate().map(move |(i, res)| Resource {
                id: format!("{}-{i}", preset.key),
                game_id: preset.key.into(),
                name: res.name.into(),
                cap: caps
                    .get(res.name)
                    .and_then(Value::as_f64)
                    .filter(|_| preset.key == only)
                    .unwrap_or(res.cap),
                reserve_cap: res.reserve_cap,
                reserve_label: res.reserve_label.map(str::to_string),
                deleted: false,
            })
        })
        .collect();
    (games, resources, vec![open("abyss", "genshin", "Spiral Abyss")])
}

fn world() -> (Vec<Game>, Vec<Resource>) {
    let (games, resources, _) = preset_world(&serde_json::Map::new(), "");
    (games, resources)
}

/// What a fixture case got wrong, if anything.
fn check_case(item: &Value) -> Vec<String> {
    let name = item["name"].as_str().unwrap();
    let preset = item["preset"].as_str().unwrap();
    let caps = item.get("caps").and_then(Value::as_object).cloned().unwrap_or_default();
    let (games, resources, events) = preset_world(&caps, preset);
    let game = games.iter().find(|game| game.id == preset).unwrap();
    let lines: Vec<String> = serde_json::from_value(item["lines"].clone()).unwrap();
    let passes: Vec<OcrPass> = item
        .get("passes")
        .map(|p| serde_json::from_value(p.clone()).unwrap())
        .unwrap_or_default();
    let captures = [Some(
        serde_json::from_value::<OcrCapture>(item["capture"].clone()).unwrap(),
    )];
    let input = OcrScreenshotInput {
        lines: &lines,
        passes: &passes,
        captures: &captures,
    };
    let own: Vec<Resource> = resources.iter().filter(|res| res.game_id == game.id).cloned().collect();
    let found = match_screenshot_ocr_passes(
        &input,
        &OcrScreenshotContext {
            game: Some(game),
            resources: &own,
            events: &events,
            observed_at: Some(AT),
            ..OcrScreenshotContext::default()
        },
    );
    let inferred = infer_screenshot_game(
        &input,
        &OcrInferContext {
            games: &games,
            resources: &resources,
            tasks: &[],
            events: &events,
            observed_at: Some(AT),
        },
    );

    let mut errors = Vec::new();
    let by_key = |a: &Value, b: &Value| {
        let key = |v: &Value| format!("{}|{}", v["resource"].as_str().unwrap(), v["field"].as_str().unwrap());
        key(a).cmp(&key(b))
    };
    let mut got: Vec<Value> = found
        .readings
        .iter()
        .map(|r| json!({ "resource": r.resource_name, "field": r.field, "value": r.value, "confidence": r.confidence }))
        .collect();
    got.sort_by(by_key);
    let mut want: Vec<Value> = item["readings"].as_array().unwrap().clone();
    want.sort_by(by_key);
    if got != want {
        errors.push(format!("{name}: readings {got:?} != {want:?}"));
    }
    if let Some(expected) = item.get("events").and_then(Value::as_array) {
        let got: Vec<Value> = found
            .events
            .iter()
            .map(|e| {
                json!({
                    "event": e.event_name,
                    "progress": e.progress,
                    "partsDone": e.parts_done,
                    "partsTotal": e.parts_total,
                    "detail": e.detail,
                    "confidence": e.confidence,
                })
            })
            .collect();
        let matches = got.len() == expected.len()
            && got
                .iter()
                .zip(expected)
                .all(|(g, e)| e.as_object().unwrap().iter().all(|(k, v)| &g[k] == v));
        if !matches {
            errors.push(format!("{name}: events {got:?} != {expected:?}"));
        }
    }
    if let Some(expected) = item.get("savings") {
        let got = serde_json::to_value(&found.savings).unwrap();
        if &got != expected {
            errors.push(format!("{name}: savings {got} != {expected}"));
        }
    }
    if let Some(expected) = item.get("infers") {
        let got = inferred.map_or(Value::Null, Value::from);
        if &got != expected {
            errors.push(format!("{name}: infers {got} != {expected}"));
        }
    }
    errors
}

fn fixture(name: &str) -> Vec<Value> {
    let path = format!("{}/tests/fixtures/ocr/{name}", env!("CARGO_MANIFEST_DIR"));
    let text = std::fs::read_to_string(path).unwrap();
    let parsed: Value = serde_json::from_str(&text).unwrap();
    parsed["cases"].as_array().unwrap().clone()
}

fn check_fixture(name: &str) {
    let cases = fixture(name);
    assert!(!cases.is_empty());
    let errors: Vec<String> = cases.iter().flat_map(check_case).collect();
    assert!(
        errors.is_empty(),
        "{} of {} cases failed:\n{}",
        errors.len(),
        cases.len(),
        errors.join("\n")
    );
}

#[test]
fn real_windows_ocr_fixtures() {
    check_fixture("windows-ocr-hud.json");
}

#[test]
fn collisions_across_every_preset() {
    let mut covered: Vec<String> = fixture("collisions.json")
        .iter()
        .map(|item| item["preset"].as_str().unwrap().to_string())
        .collect();
    covered.sort();
    covered.dedup();
    let mut keys: Vec<&str> = PRESETS.iter().map(|preset| preset.key).collect();
    keys.sort();
    assert_eq!(keys.len(), 10);
    assert_eq!(covered, keys);
    check_fixture("collisions.json");
}

// ---------------------------------------------------------------------------
// Glued glyph on a fraction total.
// ---------------------------------------------------------------------------

fn glued_read(lines: &[&str]) -> Vec<OcrReadingCandidate> {
    let gi = genshin();
    screen(lines, &ctx(Some(&gi), &[gi_resin()], &[])).readings
}

#[test]
fn reads_a_glued_0_o_or_q_as_the_hud_glyph_it_is_at_low_confidence() {
    for line in ["80/2000", "80/200O", "80/200Q", "Q80/2000"] {
        let found = glued_read(&[line]);
        assert_eq!(
            found
                .iter()
                .map(|r| (r.resource_id.as_str(), r.value, r.cap, r.confidence, r.rule))
                .collect::<Vec<_>>(),
            [("gi-resin", 80, 200.0, Low, Some(OcrReadingRule::GluedGlyph))],
            "{line}"
        );
    }
}

#[test]
fn reads_symbols_after_the_cap_as_a_plain_fraction() {
    for line in ["80/200®", "80/200@", "80/200⊕", "80/200+", "80/200©"] {
        let found = glued_read(&[line]);
        assert_eq!(
            (found[0].value, found[0].confidence, found[0].rule),
            (80, High, None),
            "{line}"
        );
    }
}

#[test]
fn glued_needs_a_value_within_the_cap_a_plain_total_and_a_game() {
    assert!(glued_read(&["250/2000"]).is_empty());
    assert!(glued_read(&["80/2,000"]).is_empty());
    assert!(glued_read(&["80/200Quest"]).is_empty());
    assert!(screen(&["80/2000"], &ctx(None, &[gi_resin()], &[])).readings.is_empty());
    assert!(match_ocr_readings(&["80/2000"], &[gi_resin()]).is_empty());
}

#[test]
fn never_reads_a_real_cap_of_the_game_or_its_preset_as_a_glued_one() {
    let gi = genshin();
    let resources = [gi_resin(), resource("gi-realm", "gi", "Realm Currency", 2000.0)];
    let found = screen(&["80/2000"], &ctx(Some(&gi), &resources, &[]));
    assert_eq!(readings(&found.readings), [("gi-realm", Bar, 80, High)]);
    // 2400 is a preset reserve for HSR, so 240 never hides in it.
    let h = keyed("hsr", "hsr", "HSR");
    let bar240 = [resource("b", "hsr", "Bar", 240.0)];
    assert!(screen(&["61/2400"], &ctx(Some(&h), &bar240, &[])).readings.is_empty());
}

#[test]
fn points_at_a_game_only_through_a_cap_one_preset_owns() {
    let (games, resources) = world();
    assert_eq!(infer(&["508/7000"], &games, &resources, &[]).as_deref(), Some("nte"));
    assert_eq!(infer(&["80/2000"], &games, &resources, &[]).as_deref(), Some("genshin"));
    // 240 is ZZZ's, WuWa's and NTE's: the guess is still made for WuWa, but says nothing about the game.
    let pair: Vec<Game> = games
        .iter()
        .filter(|game| game.id == "wuwa" || game.id == "uma")
        .cloned()
        .collect();
    let plates = [resources.iter().find(|res| res.game_id == "wuwa").unwrap().clone()];
    let found = screen(&["61/2400"], &ctx(Some(&pair[0]), &plates, &[]));
    assert_eq!(
        found.readings.iter().map(|r| (r.value, r.rule)).collect::<Vec<_>>(),
        [(61, Some(OcrReadingRule::GluedGlyph))]
    );
    assert_eq!(infer(&["61/2400"], &pair, &resources, &[]), None);
}

// ---------------------------------------------------------------------------
// Reserve beside the bar.
// ---------------------------------------------------------------------------

fn ww_plates() -> Resource {
    reserved(
        resource("wp", "ww", "Waveplates", 240.0),
        480.0,
        Some("Waveplate Crystals"),
    )
}

#[test]
fn reads_the_reserve_beside_a_glued_bar_too() {
    let w = wuwa();
    let found = screen(&["388   61/2400"], &ctx(Some(&w), &[ww_plates()], &[])).readings;
    assert_eq!(
        found
            .iter()
            .map(|r| (r.field, r.value, r.confidence, r.rule))
            .collect::<Vec<_>>(),
        [
            (Bar, 61, Low, Some(OcrReadingRule::GluedGlyph)),
            (Reserve, 388, Low, Some(OcrReadingRule::ReserveBesideBar)),
        ]
    );
}

#[test]
fn reserve_beside_is_wuwa_only_and_in_a_whole_window_only_in_its_top_band() {
    let plates = [ww_plates()];
    for preset in ["zzz", "nte", "hsr", "genshin"] {
        let game = keyed("ww", preset, preset);
        let found = screen(&["200   61/240"], &ctx(Some(&game), &plates, &[])).readings;
        assert_eq!(fields(&found), [Bar], "{preset}");
    }
    let w = wuwa();
    let read = |pass: Option<OcrPassName>| {
        let context = OcrScreenshotContext {
            capture: Some(OcrCapture::Window),
            pass,
            ..ctx(Some(&w), &plates, &[])
        };
        fields(&screen(&["388   61/240"], &context).readings)
    };
    assert_eq!(read(None), [Bar]);
    assert_eq!(read(Some(OcrPassName::Raw1x)), [Bar]);
    assert_eq!(read(Some(OcrPassName::TopBand2x)), [Bar, Reserve]);
}

// ---------------------------------------------------------------------------
// Endgame rooms on the HUD.
// ---------------------------------------------------------------------------

fn room_read(
    lines: &[&str],
    capture: Option<OcrCapture>,
    pass: Option<OcrPassName>,
    game: &Game,
) -> Vec<OcrEventCandidate> {
    let events = [open("abyss", "gi", "Spiral Abyss")];
    let resources = [gi_resin()];
    screen(
        lines,
        &OcrScreenshotContext {
            game: Some(game),
            resources: &resources,
            events: &events,
            observed_at: Some(AT),
            capture,
            pass,
            ..OcrScreenshotContext::default()
        },
    )
    .events
}

#[test]
fn reads_a_room_as_partial_never_done_with_or_without_the_mode_named() {
    let gi = genshin();
    let found = room_read(&["Spiral Abyss", "Floor 12 Chamber 3"], None, None, &gi);
    assert_eq!(
        events_of(&found),
        [("abyss", Partial, Some(11), Some(12), "Floor 12 Chamber 3")]
    );
    assert_eq!(confidences(&found), [Low]);
    let found = room_read(&["Floor 9 Chamber 1"], None, None, &gi);
    assert_eq!(
        events_of(&found),
        [("abyss", Partial, Some(0), Some(12), "Floor 9 Chamber 1")]
    );
    let found = room_read(&["Floor 10 - Chamber 2"], None, None, &gi);
    assert_eq!(found.iter().map(|e| e.parts_done).collect::<Vec<_>>(), [Some(4)]);
    // The floor alone, under the mode's own title, still reads as before.
    let found = room_read(&["Spiral Abyss", "Floor 12"], None, None, &gi);
    assert_eq!(events_of(&found), [("abyss", Done, Some(12), Some(12), "Floor 12")]);
    assert_eq!(confidences(&found), [Medium]);
}

#[test]
fn needs_a_real_floor_and_room_of_the_mode_in_its_own_game() {
    let gi = genshin();
    for line in [
        "Floor 8 Chamber 2",
        "Floor 13 Chamber 1",
        "Floor 12 Chamber 4",
        "Floor 12",
    ] {
        assert!(room_read(&[line], None, None, &gi).is_empty(), "{line}");
    }
    let h = keyed("gi", "hsr", "HSR");
    assert!(room_read(&["Floor 12 Chamber 3"], None, None, &h).is_empty());
    let events = [open("abyss", "gi", "Spiral Abyss")];
    let found = screen(
        &["Floor 12 Chamber 3"],
        &OcrScreenshotContext {
            events: &events,
            observed_at: Some(AT),
            ..OcrScreenshotContext::default()
        },
    );
    assert!(found.events.is_empty());
}

#[test]
fn in_a_whole_window_reads_a_bare_room_or_glued_cap_only_beside_a_clean_bar_or_in_the_top_band() {
    let gi = genshin();
    let window = Some(OcrCapture::Window);
    assert!(room_read(&["Floor 12 Chamber 3"], window, None, &gi).is_empty());
    assert!(room_read(&["80/2000 0 Floor 12 Chamber 3"], window, Some(OcrPassName::Raw1x), &gi).is_empty());
    let resources = [gi_resin()];
    let context = OcrScreenshotContext {
        capture: window,
        ..ctx(Some(&gi), &resources, &[])
    };
    assert!(screen(&["Adventure EXP 150/2000"], &context).readings.is_empty());
    let found = room_read(&["22/200 O Floor 12 Chamber 3"], window, None, &gi);
    assert_eq!(found.iter().map(|e| e.progress).collect::<Vec<_>>(), [Partial]);
    let found = room_read(
        &["80/2000 0 Floor 12 Chamber 3"],
        window,
        Some(OcrPassName::TopBand2x),
        &gi,
    );
    assert_eq!(found.iter().map(|e| e.progress).collect::<Vec<_>>(), [Partial]);
}

#[test]
fn keeps_acts_gated_on_the_mode_name() {
    assert!(
        room_read(
            &["Archon Quest Act I", "Act 1", "Act II", "Act 10"],
            None,
            None,
            &genshin()
        )
        .is_empty()
    );
}

#[test]
fn a_room_is_a_genshin_cue_per_line_in_hud_views_only() {
    let games = [genshin(), keyed("hsr", "hsr", "HSR")];
    assert_eq!(infer(&["Floor 12 Chamber 3"], &games, &[], &[]).as_deref(), Some("gi"));
    assert_eq!(infer(&["Floor 14 Chamber 3"], &games, &[], &[]), None);
    // Split lines or whole-window dialogue never infer Genshin from a bare room phrase.
    assert_eq!(infer(&["Floor 12", "Chamber 3"], &games, &[], &[]), None);
    let lines = strings(&["Floor 12 Chamber 3"]);
    let captures = [Some(OcrCapture::Window)];
    let inferred = infer_screenshot_game(
        &OcrScreenshotInput {
            lines: &lines,
            captures: &captures,
            ..OcrScreenshotInput::default()
        },
        &OcrInferContext {
            games: &games,
            ..OcrInferContext::default()
        },
    );
    assert_eq!(inferred, None);
}

// ---------------------------------------------------------------------------
// Several passes over one capture.
// ---------------------------------------------------------------------------

fn pass(name: OcrPassName, lines: &[&str], region: Option<i64>) -> OcrPass {
    OcrPass {
        name,
        lines: strings(lines),
        words: None,
        region,
    }
}

fn passes_read(lines: &[&str], passes: &[OcrPass], captures: &[Option<OcrCapture>]) -> OcrScreenshotMatches {
    let gi = genshin();
    let resources = [gi_resin()];
    let events = [open("abyss", "gi", "Spiral Abyss")];
    let lines = strings(lines);
    match_screenshot_ocr_passes(
        &OcrScreenshotInput {
            lines: &lines,
            passes,
            captures,
        },
        &OcrScreenshotContext {
            events: &events,
            observed_at: Some(AT),
            ..ctx(Some(&gi), &resources, &[])
        },
    )
}

use OcrPassName::{Bright2x, Raw1x, Raw2x, TopBand2x};

#[test]
fn lifts_a_glued_reading_when_another_pass_reads_it_plainly() {
    let found = passes_read(
        &["80/2000 0"],
        &[pass(Raw1x, &["80/2000 0"], None), pass(Raw2x, &["80/200 0"], None)],
        &[],
    );
    assert_eq!(
        found
            .readings
            .iter()
            .map(|r| (r.value, r.confidence, r.rule))
            .collect::<Vec<_>>(),
        [(80, High, None)]
    );
}

#[test]
fn never_lifts_a_guess_that_only_guesses_agree_on() {
    let found = passes_read(
        &["80/2000"],
        &[
            pass(Raw1x, &["80/2000"], None),
            pass(Raw2x, &["80/200O"], None),
            pass(Bright2x, &["80/2000"], None),
        ],
        &[],
    );
    assert_eq!(
        found
            .readings
            .iter()
            .map(|r| (r.value, r.confidence, r.rule))
            .collect::<Vec<_>>(),
        [(80, Low, Some(OcrReadingRule::GluedGlyph))]
    );
    let w = keyed("ww", "wuwa", "WuWa");
    let plates = [reserved(resource("wp", "ww", "Waveplates", 240.0), 480.0, None)];
    let beside = match_screenshot_ocr_passes(
        &OcrScreenshotInput {
            lines: &[],
            passes: &[
                pass(Raw2x, &["388   61/240"], None),
                pass(Bright2x, &["388   61/240"], None),
            ],
            captures: &[],
        },
        &ctx(Some(&w), &plates, &[]),
    );
    let reserve = beside.readings.iter().find(|r| r.field == Reserve).unwrap();
    assert_eq!((reserve.value, reserve.confidence), (388, Medium));
}

#[test]
fn leaves_a_rough_match_when_passes_disagree_but_not_across_regions() {
    let conflict = passes_read(
        &["145/200"],
        &[pass(Raw2x, &["145/200"], None), pass(Bright2x, &["146/200"], None)],
        &[],
    );
    assert_eq!(
        conflict
            .readings
            .iter()
            .map(|r| (r.value, r.confidence))
            .collect::<Vec<_>>(),
        [(145, Low)]
    );
    let regions = passes_read(
        &["145/200", "", "150/200"],
        &[pass(Raw2x, &["145/200"], Some(0)), pass(Raw2x, &["150/200"], Some(1))],
        &[],
    );
    assert_eq!(
        regions
            .readings
            .iter()
            .map(|r| (r.value, r.confidence))
            .collect::<Vec<_>>(),
        [(145, High)]
    );
}

#[test]
fn keeps_what_only_one_pass_read_and_reads_text_only_regions_from_their_lines() {
    let found = passes_read(
        &["Original Resin 145/200", "", "Intertwined Fate 12"],
        &[
            pass(Raw1x, &["Original Resin 145/200", "Primogems 2086"], None),
            pass(Raw2x, &["Original Resin 145/200"], None),
        ],
        &[],
    );
    assert_eq!(
        found
            .readings
            .iter()
            .map(|r| (r.value, r.confidence))
            .collect::<Vec<_>>(),
        [(145, High)]
    );
    assert_eq!(
        found.savings.iter().map(|s| (s.field, s.value)).collect::<Vec<_>>(),
        [(OcrSavingsField::Currency, 2086), (OcrSavingsField::Tickets, 12)]
    );
}

#[test]
fn reads_a_whole_window_in_full_and_its_top_band_each_under_its_own_rules() {
    let found = passes_read(
        &["80/2000 0 Floor 12 Chamber 3", "Paimon: Floor 11 Chamber 1 next!"],
        &[
            pass(
                Raw1x,
                &["80/2000 0 Floor 12 Chamber 3", "Paimon: Floor 11 Chamber 1 next!"],
                None,
            ),
            pass(TopBand2x, &["80/2000 0 Floor 12 Chamber 3"], None),
        ],
        &[Some(OcrCapture::Window)],
    );
    assert_eq!(
        found
            .events
            .iter()
            .map(|e| (e.detail.as_str(), e.confidence))
            .collect::<Vec<_>>(),
        [("Floor 12 Chamber 3", Low)]
    );
    assert_eq!(
        found
            .readings
            .iter()
            .map(|r| (r.value, r.confidence))
            .collect::<Vec<_>>(),
        [(80, Low)]
    );
}

#[test]
fn is_plain_matching_without_passes_or_captures() {
    let gi = genshin();
    let resources = [gi_resin()];
    let context = ctx(Some(&gi), &resources, &[]);
    let lines = strings(&["Original Resin 145/200", "", "Primogems 14,250"]);
    let input = OcrScreenshotInput {
        lines: &lines,
        ..OcrScreenshotInput::default()
    };
    assert_eq!(
        match_screenshot_ocr_passes(&input, &context),
        match_screenshot_ocr(&lines, &context)
    );
}

#[test]
fn candidates_serialise_with_the_typescript_names() {
    let found = glued_read(&["80/2000"]);
    let value = serde_json::to_value(&found[0]).unwrap();
    assert_eq!(
        value,
        json!({
            "resourceId": "gi-resin",
            "resourceName": "Original Resin",
            "field": "value",
            "value": 80,
            "cap": 200.0,
            "confidence": "low",
            "line": "80/2000",
            "rule": "glued-glyph",
        })
    );
    let pass: OcrPass = serde_json::from_value(json!({ "name": "topBand2x", "lines": ["a"], "region": 1 })).unwrap();
    assert_eq!((pass.name, pass.region), (TopBand2x, Some(1)));
}
