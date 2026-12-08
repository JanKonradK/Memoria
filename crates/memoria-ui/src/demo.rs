//! Demo snapshots: a first run, a light roster, and every surface filled.
//! For previews, screenshots and the headless tests; never a source of truth.

use crate::format::{DAY, HOUR, MINUTE, Millis, day_start, local_day};
use crate::model::*;
use crate::state::DemoDataset;

const OFFSET: i32 = 60;

fn game(id: &str, name: &str, short: &str, color: &str, accent: &str, server: &str) -> GameView {
    GameView {
        id: id.into(),
        name: name.into(),
        short: short.into(),
        color: color.into(),
        accent: accent.into(),
        server: Some(server.into()),
        ..GameView::default()
    }
}

fn bar(id: &str, name: &str, value: Option<u32>, cap: u32, full_at: Option<Millis>) -> EnergyView {
    EnergyView {
        id: id.into(),
        name: name.into(),
        value,
        cap,
        full_at,
        banks: Vec::new(),
    }
}

fn bank(label: &str, value: Option<u32>, cap: u32) -> BankView {
    BankView {
        label: label.into(),
        value,
        cap,
    }
}

fn task(id: &str, game_id: &str, name: &str, cadence: Cadence, done: bool, resets_at: Millis) -> TaskView {
    TaskView {
        id: id.into(),
        game_id: game_id.into(),
        name: name.into(),
        cadence,
        done,
        resets_at: Some(resets_at),
    }
}

#[allow(clippy::too_many_arguments)]
fn step(
    key: &str,
    game_id: &str,
    kind: StepKind,
    what: &str,
    why: &str,
    at: Millis,
    priority: StepPriority,
    minutes: u16,
) -> StepView {
    StepView {
        key: key.into(),
        game_id: game_id.into(),
        kind,
        what: what.into(),
        why: why.into(),
        at,
        priority,
        minutes,
    }
}

fn energy(resource_id: &str, clear_at: u32) -> StepKind {
    StepKind::Energy {
        resource_id: resource_id.into(),
        clear_at,
    }
}

fn task_step(task_id: &str) -> StepKind {
    StepKind::Task {
        task_id: task_id.into(),
    }
}

fn event_step(event_id: &str) -> StepKind {
    StepKind::Event {
        event_id: event_id.into(),
    }
}

fn event(id: &str, game_id: &str, name: &str, kind: EventKind, start: Millis, end: Millis) -> EventView {
    EventView {
        id: id.into(),
        game_id: game_id.into(),
        name: name.into(),
        kind,
        start,
        end,
        ..EventView::default()
    }
}

fn item(id: &str, game_id: &str, kind: BacklogKind, title: &str, parent: Option<&str>) -> BacklogItem {
    BacklogItem {
        id: id.into(),
        game_id: game_id.into(),
        kind,
        title: title.into(),
        parent: parent.map(Into::into),
        ..BacklogItem::default()
    }
}

fn connectors(hoyolab: ConnectorStatus) -> Vec<ConnectorView> {
    vec![
        ConnectorView {
            id: ConnectorId::Hoyolab,
            status: hoyolab,
            detail: (hoyolab == ConnectorStatus::Connected).then(|| "Trailblazer · UID 8012…".into()),
            last_read: None,
        },
        ConnectorView {
            id: ConnectorId::Skport,
            status: ConnectorStatus::SignedOut,
            ..ConnectorView::default()
        },
        ConnectorView {
            id: ConnectorId::OcrSnip,
            status: ConnectorStatus::Off,
            ..ConnectorView::default()
        },
        ConnectorView {
            id: ConnectorId::BrowserConnect,
            status: ConnectorStatus::Off,
            ..ConnectorView::default()
        },
    ]
}

fn base(now: Millis) -> Snapshot {
    Snapshot {
        now,
        utc_offset_minutes: OFFSET,
        sync: SyncView {
            device_name: "This device".into(),
            ..SyncView::default()
        },
        reminders: ReminderView {
            enabled: true,
            lead_minutes: 15,
            quiet_enabled: true,
            quiet: QuietHours {
                start: 23 * 60,
                end: 8 * 60,
            },
        },
        connectors: connectors(ConnectorStatus::SignedOut),
        ..Snapshot::default()
    }
}

/// The demo snapshot for a dataset at `now`.
pub fn snapshot(dataset: DemoDataset, now: Millis) -> Snapshot {
    match dataset {
        DemoDataset::Empty => base(now),
        DemoDataset::Starter => starter(now),
        DemoDataset::Full => full(now),
    }
}

/// The next local 04:00 after `now`: the demo's daily reset.
fn next_reset(now: Millis) -> Millis {
    let today = day_start(local_day(now, OFFSET), OFFSET) + 4 * HOUR;
    if today > now { today } else { today + DAY }
}

fn starter(now: Millis) -> Snapshot {
    let reset = next_reset(now);
    let mut hsr = game("hsr", "Honkai: Star Rail", "HSR", "#8c7cf0", "#f2c46d", "Europe");
    hsr.next_reset = Some(reset);
    hsr.energy = vec![bar(
        "hsr-tp",
        "Trailblaze Power",
        Some(212),
        240,
        Some(now + 3 * HOUR + 30 * MINUTE),
    )];
    hsr.energy[0].banks = vec![bank("Reserve", Some(1240), 2400)];
    let tasks = vec![
        task("hsr-daily", "hsr", "Daily training", Cadence::Daily, false, reset),
        task("hsr-assign", "hsr", "Assignments", Cadence::Daily, true, reset),
    ];
    let plan = vec![StepGroup {
        key: "later".into(),
        title: "Later today".into(),
        sub: None,
        quiet: true,
        steps: vec![
            step(
                "hsr-tp",
                "hsr",
                energy("hsr-tp", 60),
                "Trailblaze Power",
                "caps",
                now + 3 * HOUR + 30 * MINUTE,
                StepPriority::Essential,
                10,
            ),
            step(
                "hsr-daily",
                "hsr",
                task_step("hsr-daily"),
                "Daily training",
                "resets",
                reset,
                StepPriority::Normal,
                5,
            ),
            step(
                "hsr-assign",
                "hsr",
                task_step("hsr-assign"),
                "Assignments",
                "resets",
                reset,
                StepPriority::Extra,
                2,
            ),
        ],
    }];
    Snapshot {
        games: vec![hsr],
        tasks,
        plan,
        ..base(now)
    }
}

fn full(now: Millis) -> Snapshot {
    let reset = next_reset(now);
    let weekly = reset + 5 * DAY;

    let mut hsr = game("hsr", "Honkai: Star Rail", "HSR", "#8c7cf0", "#f2c46d", "Europe");
    hsr.account = Some("Main".into());
    hsr.next_reset = Some(reset);
    hsr.energy = vec![bar(
        "hsr-tp",
        "Trailblaze Power",
        Some(231),
        240,
        Some(now + 50 * MINUTE),
    )];
    hsr.energy[0].banks = vec![bank("Reserve", Some(1240), 2400)];

    let mut gi = game("gi", "Genshin Impact", "Genshin", "#4fa4d8", "#e0c07a", "Europe");
    gi.next_reset = Some(reset);
    gi.energy = vec![bar(
        "gi-resin",
        "Original Resin",
        Some(148),
        200,
        Some(now + 6 * HOUR + 30 * MINUTE),
    )];
    gi.energy[0].banks = vec![bank("Condensed", Some(3), 5)];

    let mut zzz = game("zzz", "Zenless Zone Zero", "ZZZ", "#f2e14c", "#ff7a3d", "Europe");
    zzz.next_reset = Some(reset);
    zzz.energy = vec![bar("zzz-battery", "Battery Charge", None, 240, None)];

    let mut ef = game("ef", "Arknights: Endfield", "Endfield", "#3fd1b0", "#f0f0f0", "Global");
    ef.next_reset = Some(reset);
    ef.energy = vec![bar("ef-sanity", "Sanity", Some(240), 240, Some(now - 20 * MINUTE))];

    let tasks = vec![
        task("hsr-daily", "hsr", "Daily training", Cadence::Daily, false, reset),
        task("hsr-assign", "hsr", "Assignments", Cadence::Daily, true, reset),
        task("hsr-echo", "hsr", "Echo of War", Cadence::Weekly, false, weekly),
        task("gi-comm", "gi", "Daily commissions", Cadence::Daily, false, reset),
        task("gi-tea", "gi", "Serenitea Pot", Cadence::Daily, true, reset),
        task("gi-boss", "gi", "Weekly bosses", Cadence::Weekly, false, weekly),
        task("zzz-active", "zzz", "Daily activity", Cadence::Daily, false, reset),
        task("zzz-scratch", "zzz", "Scratch card", Cadence::Daily, false, reset),
        task("ef-daily", "ef", "Daily missions", Cadence::Daily, false, reset),
    ];

    let mut events = vec![
        event(
            "hsr-banner",
            "hsr",
            "Firefly rerun",
            EventKind::Banner,
            now - 12 * DAY,
            now + 2 * DAY + 4 * HOUR,
        ),
        event(
            "hsr-event",
            "hsr",
            "Planar Fissure",
            EventKind::Event,
            now - 2 * DAY,
            now + 9 * HOUR,
        ),
        event(
            "gi-event",
            "gi",
            "Lantern Rite",
            EventKind::Event,
            now - 5 * DAY,
            now + 9 * DAY,
        ),
        event(
            "gi-abyss",
            "gi",
            "Spiral Abyss",
            EventKind::Cycle,
            now - 10 * DAY,
            now + 5 * DAY + 6 * HOUR,
        ),
        event(
            "zzz-banner",
            "zzz",
            "Signal Search: Ellen",
            EventKind::Banner,
            now + 2 * DAY,
            now + 23 * DAY,
        ),
        event(
            "ef-patch",
            "ef",
            "Version 1.2",
            EventKind::Patch,
            now + 4 * DAY,
            now + 46 * DAY,
        ),
        event(
            "hsr-maint",
            "hsr",
            "Maintenance",
            EventKind::Maintenance,
            now + 6 * DAY,
            now + 6 * DAY + 5 * HOUR,
        ),
    ];
    events[1].reward = Some("800 Stellar Jade".into());

    let plan = vec![
        StepGroup {
            key: "hour".into(),
            title: "Within the hour".into(),
            sub: None,
            quiet: true,
            steps: vec![
                step(
                    "ef-sanity",
                    "ef",
                    energy("ef-sanity", 60),
                    "Sanity",
                    "full",
                    now - 20 * MINUTE,
                    StepPriority::Essential,
                    10,
                ),
                step(
                    "hsr-tp",
                    "hsr",
                    energy("hsr-tp", 60),
                    "Trailblaze Power",
                    "caps",
                    now + 50 * MINUTE,
                    StepPriority::Essential,
                    10,
                ),
            ],
        },
        StepGroup {
            key: "later".into(),
            title: "Later today".into(),
            sub: None,
            quiet: true,
            steps: vec![
                step(
                    "gi-resin",
                    "gi",
                    energy("gi-resin", 40),
                    "Original Resin",
                    "caps",
                    now + 6 * HOUR + 30 * MINUTE,
                    StepPriority::Essential,
                    12,
                ),
                step(
                    "hsr-event",
                    "hsr",
                    event_step("hsr-event"),
                    "Planar Fissure",
                    "ends",
                    now + 9 * HOUR,
                    StepPriority::Essential,
                    8,
                ),
                step(
                    "zzz-battery",
                    "zzz",
                    energy("zzz-battery", 60),
                    "Battery Charge",
                    "caps",
                    reset,
                    StepPriority::Normal,
                    10,
                ),
            ],
        },
        StepGroup {
            key: "reset".into(),
            title: "Reset 04:00".into(),
            sub: Some("HSR, Genshin, ZZZ, Endfield dailies".into()),
            quiet: false,
            steps: vec![
                step(
                    "hsr-daily",
                    "hsr",
                    task_step("hsr-daily"),
                    "Daily training",
                    "resets",
                    reset,
                    StepPriority::Normal,
                    5,
                ),
                step(
                    "gi-comm",
                    "gi",
                    task_step("gi-comm"),
                    "Daily commissions",
                    "resets",
                    reset,
                    StepPriority::Normal,
                    15,
                ),
                step(
                    "zzz-active",
                    "zzz",
                    task_step("zzz-active"),
                    "Daily activity",
                    "resets",
                    reset,
                    StepPriority::Normal,
                    5,
                ),
                step(
                    "zzz-scratch",
                    "zzz",
                    task_step("zzz-scratch"),
                    "Scratch card",
                    "resets",
                    reset,
                    StepPriority::Extra,
                    1,
                ),
                step(
                    "ef-daily",
                    "ef",
                    task_step("ef-daily"),
                    "Daily missions",
                    "resets",
                    reset,
                    StepPriority::Normal,
                    8,
                ),
                step(
                    "hsr-assign",
                    "hsr",
                    task_step("hsr-assign"),
                    "Assignments",
                    "resets",
                    reset,
                    StepPriority::Extra,
                    2,
                ),
                step(
                    "gi-tea",
                    "gi",
                    task_step("gi-tea"),
                    "Serenitea Pot",
                    "resets",
                    reset,
                    StepPriority::Extra,
                    2,
                ),
            ],
        },
    ];

    let mut backlog = vec![
        item("hsr-story-3", "hsr", BacklogKind::Story, "Penacony: Act III", None),
        item(
            "hsr-story-3-1",
            "hsr",
            BacklogKind::Story,
            "The Dream's End",
            Some("hsr-story-3"),
        ),
        item(
            "hsr-story-3-2",
            "hsr",
            BacklogKind::Story,
            "Sweet Dreams",
            Some("hsr-story-3"),
        ),
        item("hsr-quest-1", "hsr", BacklogKind::Quest, "Companion: Firefly", None),
        item("hsr-ach-1", "hsr", BacklogKind::Achievement, "Fissure Walker", None),
        item("gi-story-1", "gi", BacklogKind::Story, "Archon Quest: Chapter V", None),
        item(
            "gi-quest-1",
            "gi",
            BacklogKind::Quest,
            "World Quest: Lantern Rite",
            None,
        ),
        item("gi-ach-1", "gi", BacklogKind::Achievement, "Wonders of the World", None),
        item("zzz-story-1", "zzz", BacklogKind::Story, "Chapter 4: Hollow Zero", None),
    ];
    backlog[0].progress = Some((1, 2));
    backlog[1].done = true;
    backlog[3].ends = Some(now + 2 * DAY);
    backlog[4].progress = Some((3, 5));
    backlog[7].progress = Some((41, 60));

    let codes = vec![
        CodeView {
            code: "STARRAILGIFT".into(),
            game_id: "hsr".into(),
            reward: "50 Stellar Jade".into(),
            claimed: false,
            expires: Some(now + 3 * DAY),
        },
        CodeView {
            code: "GENSHINGIFT".into(),
            game_id: "gi".into(),
            reward: "60 Primogems".into(),
            claimed: true,
            expires: None,
        },
    ];

    let sync = SyncView {
        device_name: "Desk PC".into(),
        lan: LanStatus::Connected,
        pairing_code: Some("482 193".into()),
        pairing_qr_svg: None,
        devices: vec![
            DeviceView {
                id: "tab".into(),
                name: "Galaxy Tab".into(),
                platform: "Android".into(),
                online: true,
                last_seen: Some(now - 2 * MINUTE),
            },
            DeviceView {
                id: "phone".into(),
                name: "Phone".into(),
                platform: "iOS".into(),
                online: false,
                last_seen: Some(now - 5 * HOUR),
            },
        ],
        relay_enabled: false,
        last_synced: Some(now - 2 * MINUTE),
    };

    Snapshot {
        games: vec![hsr, gi, zzz, ef],
        plan,
        tasks,
        events,
        backlog,
        codes,
        sync,
        backup: BackupView {
            last_export: Some(now - 3 * DAY),
            auto: true,
        },
        connectors: connectors(ConnectorStatus::Connected),
        ..base(now)
    }
}
