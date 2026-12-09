//! Settings: a menu of sections beside the open one — Appearance, Sync,
//! Reminders, Backup and Connectors.

use dioxus::prelude::*;

use crate::format::{ago, hhmm, parse_hhmm};
use crate::model::{ConnectorStatus, ConnectorView, DeviceView, Intent, LanStatus, QuietHours, Snapshot};
use crate::primitives::{
    Badge, Button, ButtonKind, PageBar, SegOption, SegmentedControl, Size, Switch, aria_bool, choice_options,
};
use crate::shell::use_memoria;
use crate::state::{Choice, Detail, LookId, NavLayout, PaletteId, SettingsSection, Theme, ThemeMode, UiAction};

/// Reminder lead times offered.
pub const LEAD_MINUTES: [u16; 4] = [5, 15, 30, 60];

#[component]
pub fn SettingsView() -> Element {
    let memoria = use_memoria();
    let section = memoria.ui.read().settings_section;
    let heading = format!("settings-{}", section.id());
    rsx! {
        section { class: "page settings-page", aria_labelledby: "settings-title",
            PageBar { title: "Settings" }
            div { class: "settings-layout",
                nav { class: "settings-menu", aria_label: "Settings sections",
                    for item in SettingsSection::ALL.iter().copied() {
                        button {
                            key: "{item.id()}",
                            r#type: "button",
                            class: "settings-menu-item",
                            "data-section": item.id(),
                            aria_current: (item == section).then_some("page"),
                            onclick: move |_| memoria.ui(UiAction::SetSettingsSection(item)),
                            "{item.label()}"
                        }
                    }
                }
                // Keyed on the section: a newly chosen one is a new pane, so it arrives (paneArrive).
                for section in std::iter::once(section) {
                    section {
                        key: "{section.id()}",
                        class: "settings-pane",
                        "data-section": section.id(),
                        aria_labelledby: heading.clone(),
                        h2 { id: heading.clone(), class: "settings-pane-title", "{section.label()}" }
                        match section {
                            SettingsSection::Appearance => rsx! { AppearancePane {} },
                            SettingsSection::Sync => rsx! { SyncPane {} },
                            SettingsSection::Reminders => rsx! { RemindersPane {} },
                            SettingsSection::Backup => rsx! { BackupPane {} },
                            SettingsSection::Connectors => rsx! { ConnectorsPane {} },
                        }
                    }
                }
            }
        }
    }
}

/// The coin a look card previews: the player's first two games' colours, or
/// none (the card's own default) on an empty roster.
pub fn look_card_logos(data: &Snapshot) -> Option<String> {
    let mut games = data.games.iter();
    let first = games.next()?;
    let second = games.next().map_or(first.accent.as_str(), |game| game.color.as_str());
    Some(format!("--logo-a: {}; --logo-b: {second}", first.color))
}

/// Every look as a card wearing that look, then theme, palette, detail and navigation.
#[component]
pub fn AppearancePane() -> Element {
    let memoria = use_memoria();
    let ui = memoria.ui.read().clone();
    let preview_theme = ui.theme.resolve(Theme::Dark);
    let logos = look_card_logos(&memoria.data.read());
    rsx! {
        div { class: "settings-block",
            h3 { "Look" }
            div { class: "look-grid", role: "group", aria_label: "Look",
                for look in LookId::ALL.iter().copied() {
                    button {
                        key: "{look.id()}",
                        r#type: "button",
                        class: "look-card",
                        "data-look": look.id(),
                        style: logos.clone(),
                        aria_pressed: aria_bool(look == ui.look),
                        onclick: move |_| memoria.ui(UiAction::SetLook(look)),
                        span { class: "look-preview", aria_hidden: "true",
                            span { class: "look-preview-coin" }
                            span { class: "look-preview-lines",
                                i {}
                                i {}
                            }
                            span { class: "look-preview-capsule" }
                            span { class: "look-preview-meter",
                                i {}
                            }
                        }
                        span { class: "look-name", "{look.label()}" }
                        span { class: "look-blurb say", "{look.blurb()}" }
                    }
                }
            }
        }
        div { class: "settings-block",
            h3 { "Theme" }
            SegmentedControl {
                label: "Theme",
                value: ui.theme.id(),
                options: choice_options::<ThemeMode>(),
                on_change: move |id: String| {
                    if let Some(theme) = ThemeMode::from_id(&id) {
                        memoria.ui(UiAction::SetTheme(theme));
                    }
                },
            }
        }
        div { class: "settings-block",
            h3 { "Palette" }
            div { class: "palette-grid", role: "group", aria_label: "Palette",
                for palette in PaletteId::ALL.iter().copied() {
                    PaletteSwatch {
                        key: "{palette.id()}",
                        palette,
                        theme: preview_theme,
                        selected: palette == ui.palette,
                    }
                }
            }
        }
        div { class: "settings-block",
            h3 { "Detail" }
            SegmentedControl {
                label: "Detail",
                value: ui.detail.id(),
                options: choice_options::<Detail>(),
                on_change: move |id: String| {
                    if let Some(detail) = Detail::from_id(&id) {
                        memoria.ui(UiAction::SetDetail(detail));
                    }
                },
            }
        }
        div { class: "settings-block",
            h3 { "Navigation" }
            SegmentedControl {
                label: "Navigation",
                value: ui.nav.id(),
                options: choice_options::<NavLayout>(),
                on_change: move |id: String| {
                    if let Some(nav) = NavLayout::from_id(&id) {
                        memoria.ui(UiAction::SetNav(nav));
                    }
                },
            }
        }
    }
}

#[component]
fn PaletteSwatch(palette: PaletteId, theme: Theme, selected: bool) -> Element {
    let memoria = use_memoria();
    let colors = palette.variant(theme);
    rsx! {
        button {
            r#type: "button",
            class: "palette-swatch",
            "data-palette": palette.id(),
            aria_pressed: aria_bool(selected),
            style: "--swatch-ground: #{colors.ground}; --swatch-raised: #{colors.raised}; --swatch-fg: #{colors.fg}; --swatch-accent: #{colors.accent}",
            onclick: move |_| memoria.ui(UiAction::SetPalette(palette)),
            span { class: "palette-chip", aria_hidden: "true",
                i {}
                i {}
                i {}
            }
            span { class: "palette-name", "{palette.label()}" }
        }
    }
}

fn lan_label(data: &Snapshot) -> String {
    let online = data.sync.devices.iter().filter(|device| device.online).count();
    match data.sync.lan {
        LanStatus::Connected => format!("On LAN · {online} online"),
        LanStatus::Searching => "Looking for devices".into(),
        LanStatus::Off => "This device only".into(),
    }
}

/// This device, the pairing code, paired devices and the relay.
#[component]
pub fn SyncPane() -> Element {
    let memoria = use_memoria();
    let data = memoria.data.read().clone();
    let sync = data.sync.clone();
    let now = data.now;
    rsx! {
        div { class: "settings-block sync-status", "data-lan": sync.lan.as_str(),
            div { class: "settings-row",
                span { class: "settings-row-label", "{sync.device_name}" }
                Badge { kind: "lan-{sync.lan.as_str()}", "{lan_label(&data)}" }
            }
            if let Some(synced) = sync.last_synced {
                p { class: "aside", "Synced {ago(now - synced)}" }
            }
        }
        div { class: "settings-block pairing",
            h3 { "Pair a device" }
            if let Some(code) = sync.pairing_code.clone() {
                div { class: "pairing-card",
                    match sync.pairing_qr_svg.clone() {
                        Some(svg) => rsx! {
                            div { class: "pairing-qr", role: "img", aria_label: "Pairing QR code", dangerous_inner_html: svg }
                        },
                        None => rsx! {
                            div { class: "pairing-qr", "data-qr-hook": code.clone(), aria_hidden: "true" }
                        },
                    }
                    output { class: "pairing-code numeral", aria_label: "Pairing code", "{code}" }
                }
            }
            Button {
                kind: ButtonKind::Primary,
                onclick: move |_| memoria.dispatch(Intent::StartPairing),
                if sync.pairing_code.is_some() { "New code" } else { "Pair" }
            }
        }
        div { class: "settings-block",
            h3 { "Devices" }
            if sync.devices.is_empty() {
                p { class: "aside", "None yet." }
            }
            ul { class: "device-list",
                for device in sync.devices.clone() {
                    DeviceRow { key: "{device.id}", device, now }
                }
            }
        }
        div { class: "settings-block",
            Switch {
                label: "Relay",
                hint: "Away from home Wi-Fi",
                checked: sync.relay_enabled,
                on_change: move |enabled| memoria.dispatch(Intent::SetRelay { enabled }),
            }
        }
    }
}

#[component]
fn DeviceRow(device: DeviceView, now: i64) -> Element {
    let memoria = use_memoria();
    let id = device.id.clone();
    rsx! {
        li { class: "device-row", "data-online": device.online.then_some("true"),
            span { class: "device-dot", aria_hidden: "true" }
            span { class: "device-text",
                span { class: "device-name", "{device.name}" }
                span { class: "device-meta",
                    "{device.platform}"
                    if device.online {
                        " · online"
                    } else if let Some(seen) = device.last_seen {
                        " · {ago(now - seen)}"
                    }
                }
            }
            Button {
                kind: ButtonKind::Quiet,
                size: Size::Sm,
                label: "Forget {device.name}",
                onclick: move |_| memoria.dispatch(Intent::ForgetDevice { device_id: id.clone() }),
                "Forget"
            }
        }
    }
}

/// Reminders on or off, how early, and quiet hours.
#[component]
pub fn RemindersPane() -> Element {
    let memoria = use_memoria();
    let reminders = memoria.data.read().reminders.clone();
    let quiet = reminders.quiet;
    let quiet_enabled = reminders.quiet_enabled;
    let set_quiet = move |enabled: bool, quiet: QuietHours| memoria.dispatch(Intent::SetQuietHours { enabled, quiet });
    let leads: Vec<SegOption> = LEAD_MINUTES
        .iter()
        .map(|minutes| SegOption::new(minutes.to_string(), format!("{minutes}m")))
        .collect();
    rsx! {
        div { class: "settings-block",
            Switch {
                label: "Reminders",
                checked: reminders.enabled,
                on_change: move |enabled| memoria.dispatch(Intent::SetReminders { enabled }),
            }
        }
        div { class: "settings-block",
            h3 { "Before" }
            SegmentedControl {
                label: "Reminder lead time",
                value: reminders.lead_minutes.to_string(),
                options: leads,
                on_change: move |id: String| {
                    if let Ok(minutes) = id.parse::<u16>() {
                        memoria.dispatch(Intent::SetReminderLead { minutes });
                    }
                },
            }
        }
        div { class: "settings-block quiet-hours",
            Switch {
                label: "Quiet hours",
                checked: quiet_enabled,
                on_change: move |enabled| set_quiet(enabled, quiet),
            }
            div { class: "quiet-range", "data-off": (!quiet_enabled).then_some("true"),
                label { class: "field",
                    span { "From" }
                    input {
                        r#type: "time",
                        value: hhmm(quiet.start),
                        disabled: !quiet_enabled,
                        onchange: move |event| {
                            if let Some(start) = parse_hhmm(&event.value()) {
                                set_quiet(quiet_enabled, QuietHours { start, ..quiet });
                            }
                        },
                    }
                }
                label { class: "field",
                    span { "To" }
                    input {
                        r#type: "time",
                        value: hhmm(quiet.end),
                        disabled: !quiet_enabled,
                        onchange: move |event| {
                            if let Some(end) = parse_hhmm(&event.value()) {
                                set_quiet(quiet_enabled, QuietHours { end, ..quiet });
                            }
                        },
                    }
                }
            }
        }
    }
}

/// Export and import, with when the last backup was made.
#[component]
pub fn BackupPane() -> Element {
    let memoria = use_memoria();
    let data = memoria.data.read().clone();
    let backup = data.backup.clone();
    rsx! {
        div { class: "settings-block",
            div { class: "settings-row",
                span { class: "settings-row-label", "Last backup" }
                span { class: "numeral",
                    match backup.last_export {
                        Some(at) => ago(data.now - at),
                        None => "Never".to_string(),
                    }
                }
            }
            if backup.auto {
                p { class: "aside", "Automatic backups on" }
            }
            div { class: "settings-actions",
                Button { kind: ButtonKind::Primary, onclick: move |_| memoria.dispatch(Intent::ExportBackup), "Export" }
                Button { onclick: move |_| memoria.dispatch(Intent::ImportBackup), "Import" }
            }
        }
    }
}

/// Account readers and capture tools, each with its status.
#[component]
pub fn ConnectorsPane() -> Element {
    let memoria = use_memoria();
    let connectors = memoria.data.read().connectors.clone();
    rsx! {
        ul { class: "settings-block connector-list",
            for connector in connectors {
                ConnectorRow { key: "{connector.id.as_str()}", connector }
            }
        }
    }
}

#[component]
fn ConnectorRow(connector: ConnectorView) -> Element {
    let memoria = use_memoria();
    let id = connector.id;
    let connected = connector.status == ConnectorStatus::Connected;
    let unavailable = connector.status == ConnectorStatus::Unavailable;
    rsx! {
        li {
            class: "connector-row",
            "data-connector": id.as_str(),
            "data-status": connector.status.as_str(),
            span { class: "connector-text",
                span { class: "connector-name", "{id.label()}" }
                if let Some(detail) = connector.detail.clone() {
                    span { class: "connector-detail", "{detail}" }
                }
            }
            Badge { kind: "connector-{connector.status.as_str()}", "{connector.status.label()}" }
            Button {
                kind: if connected { ButtonKind::Quiet } else { ButtonKind::Ghost },
                size: Size::Sm,
                disabled: unavailable,
                label: if connected { format!("Disconnect {}", id.label()) } else { format!("Connect {}", id.label()) },
                onclick: move |_| memoria.dispatch(Intent::SetConnector { id, connect: !connected }),
                if connected { "Disconnect" } else { "Connect" }
            }
        }
    }
}
