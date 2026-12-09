use dioxus::prelude::*;
use memoria_ui::DEMO_NOW;
use memoria_ui::format::{HOUR, MINUTE};
use memoria_ui::model::GameView;
use memoria_ui::primitives::*;

/// Renders in a VirtualDom, so props that need the runtime (event handlers) can be built.
fn render(app: fn() -> Element) -> String {
    let mut dom = VirtualDom::new(app);
    dom.rebuild_in_place();
    dioxus_ssr::render(&dom)
}

fn game() -> GameView {
    GameView {
        id: "hsr".into(),
        name: "Honkai: Star Rail".into(),
        short: "HSR".into(),
        color: "#8c7cf0".into(),
        accent: "#f2c46d".into(),
        ..GameView::default()
    }
}

#[test]
fn button_kinds_sizes_and_pressed_state() {
    let html = render(|| {
        rsx! {
            Button { kind: ButtonKind::Primary, size: Size::Sm, label: "Save backup", pressed: true, "Save" }
            Button { disabled: true, "Off" }
        }
    });
    assert!(html.contains(r#"<button type="button" class="btn" data-kind="primary" data-size="sm" aria-label="Save backup" aria-pressed="true">Save</button>"#));
    assert!(html.contains(r#"data-kind="ghost" data-size="md" disabled=true>Off</button>"#));
}

#[test]
fn pill_toggles_and_tints() {
    let html = render(|| {
        rsx! {
            Pill { selected: false, tint: "#4fa4d8", "Genshin" }
            Pill { haspopup: "dialog", expanded: true, label: "Options", "…" }
        }
    });
    assert!(html.contains(
        r#"<button type="button" class="pill" style="--pill-tint: #4fa4d8" aria-pressed="false">Genshin</button>"#
    ));
    assert!(html.contains(r#"aria-label="Options" aria-haspopup="dialog" aria-expanded="true""#));
}

#[test]
fn badge_carries_its_kind() {
    let html = render(|| {
        rsx! {
            Badge { kind: "banner", "Banner" }
        }
    });
    assert_eq!(html, r#"<span class="badge" data-kind="banner">Banner</span>"#);
}

#[test]
fn sheet_renders_only_when_open() {
    let closed = render(|| {
        rsx! {
            Sheet { open: false, title: "Edit game", on_close: |_| {}, "Body" }
        }
    });
    assert!(closed.is_empty());
    let open = render(|| {
        rsx! {
            Sheet { open: true, title: "Edit game", on_close: |_| {},
                footer: rsx! { "Footer" },
                "Body"
            }
        }
    });
    assert!(open.contains(r#"<div id="sheet-edit-game" class="sheet" role="dialog" aria-modal="true" aria-labelledby="sheet-edit-game-title" tabindex="-1">"#));
    assert!(open.contains(r#"<h2 id="sheet-edit-game-title" class="sheet-title">Edit game</h2>"#));
    assert!(open.contains(r#"<div class="sheet-body">Body</div>"#));
    assert!(open.contains(r#"<footer class="sheet-foot">Footer</footer>"#));
    assert!(open.contains(r#"aria-label="Close""#));
}

#[test]
fn sheet_title_can_be_visually_hidden() {
    let html = render(|| {
        rsx! {
            Sheet { open: true, title: "Peek", hide_title: true, on_close: |_| {}, "x" }
        }
    });
    assert!(html.contains(r#"<h2 id="sheet-peek-title" class="sr-only">Peek</h2>"#));
}

#[test]
fn popover_panel_is_a_labelled_dialog() {
    let html = render(|| {
        rsx! {
            Popover { open: true, label: "Sort by", on_toggle: |_| {}, trigger: rsx! { "Sort" }, "Panel" }
        }
    });
    assert!(html.contains(r#"<div class="popover" data-open="true">"#));
    assert!(
        html.contains(r#"aria-haspopup="dialog" aria-expanded="true" aria-controls="popover-sort-by">Sort</button>"#)
    );
    assert!(
        html.contains(
            r#"<div id="popover-sort-by" class="popover-panel" role="dialog" aria-label="Sort by">Panel</div>"#
        )
    );
    let closed = render(|| {
        rsx! {
            Popover { open: false, label: "Sort by", on_toggle: |_| {}, trigger: rsx! { "Sort" }, "Panel" }
        }
    });
    assert!(closed.contains(r#"aria-expanded="false""#));
    assert!(!closed.contains("popover-panel"));
}

#[test]
fn switch_is_a_switch_role() {
    let html = render(|| {
        rsx! {
            Switch { checked: true, label: "Relay", hint: "Away from home Wi-Fi", on_change: |_| {} }
        }
    });
    assert!(html.contains(r#"<button type="button" class="switch" role="switch" aria-checked="true">"#));
    assert!(html.contains(r#"<span class="switch-hint">Away from home Wi-Fi</span>"#));
}

#[test]
fn segmented_control_is_a_radio_group() {
    let html = render(|| {
        rsx! {
            SegmentedControl {
                label: "View",
                value: "games",
                options: vec![SegOption::new("steps", "Steps"), SegOption::new("games", "Games")],
                fill: true,
                on_change: |_| {},
            }
        }
    });
    assert!(html.contains(r#"<div class="segmented" role="radiogroup" aria-label="View" data-layout="fill">"#));
    assert!(html.contains(r#"role="radio" data-value="steps" aria-checked="false" tabindex="-1">Steps</button>"#));
    assert!(html.contains(r#"role="radio" data-value="games" aria-checked="true" tabindex="0">Games</button>"#));
    assert!(!html.contains("aria-selected"), "a radio is checked, not selected");
    // The sliding plate waits for a measurement, which a page without layout never gives.
    assert!(!html.contains("ui-pill-thumb"));
}

#[test]
fn segmented_control_keys_wrap_round() {
    assert_eq!(segmented_step(&Key::ArrowRight, 0, 3), Some(1));
    assert_eq!(segmented_step(&Key::ArrowDown, 2, 3), Some(0), "wraps forward");
    assert_eq!(segmented_step(&Key::ArrowLeft, 0, 3), Some(2), "wraps back");
    assert_eq!(segmented_step(&Key::ArrowUp, 1, 3), Some(0));
    assert_eq!(segmented_step(&Key::Home, 2, 3), Some(0));
    assert_eq!(segmented_step(&Key::End, 0, 3), Some(2));
    assert_eq!(segmented_step(&Key::Enter, 0, 3), None);
    assert_eq!(segmented_step(&Key::ArrowRight, 0, 0), None);
}

#[test]
fn progress_bar_and_ring_report_their_value() {
    let html = render(|| {
        rsx! {
            ProgressBar { value: 0.42, label: "Resin", color: "#4fa4d8" }
            ProgressBar { value: 1.4, label: "Dailies", variant: ProgressVariant::Ring, size: 40, "3/3" }
        }
    });
    assert!(html.contains(r#"<span class="progress" role="progressbar" aria-label="Resin" aria-valuemin="0" aria-valuemax="100" aria-valuenow="42" style="--meter-ink: #4fa4d8;--level: 0.42">"#));
    assert!(html.contains(r#"class="progress-ring" role="progressbar" aria-label="Dailies" aria-valuemin="0" aria-valuemax="100" aria-valuenow="100""#));
    assert!(html.contains(r#"stroke-dashoffset="0.00""#));
    assert!(html.contains(r#"<span class="progress-ring-face">3/3</span>"#));
}

#[test]
fn countdown_capsule_splits_time_left_and_clock() {
    let html = render(|| {
        rsx! {
            CountdownCapsule { at: DEMO_NOW + 3 * HOUR + 12 * MINUTE, now: DEMO_NOW, utc_offset_minutes: 0 }
            CountdownCapsule { at: DEMO_NOW + 30 * MINUTE, now: DEMO_NOW, utc_offset_minutes: 0, done: true }
            CountdownCapsule { at: None, now: DEMO_NOW, utc_offset_minutes: 0 }
        }
    });
    assert!(html.contains(r#"<span class="capsule" data-tone="calm"><b class="capsule-left numeral">3h 12m</b><span class="capsule-clock numeral">13:12</span></span>"#));
    assert!(html.contains(r#"<span class="capsule" data-tone="idle"><b class="capsule-left numeral">Done</b>"#));
    assert!(html.contains(r#"<span class="capsule" data-tone="idle"><b class="capsule-left numeral">—</b></span>"#));
}

#[test]
fn game_avatar_is_decorative_unless_asked() {
    let html = render(|| {
        rsx! {
            GameAvatar { game: game(), size: 40 }
            GameAvatar { game: game(), decorative: false }
        }
    });
    assert!(html.contains(r#"<span class="game-avatar" data-game="hsr" aria-hidden="true" style="--logo-a: #8c7cf0; --logo-b: #f2c46d; --logo-on-a: #0a0a0b; --avatar-size: 40px; --avatar-font: 16px"><span class="game-avatar-initials">HS</span></span>"#));
    assert!(html.contains(r#"role="img" aria-label="Honkai: Star Rail""#));
}

#[test]
fn page_bar_names_its_heading_for_the_page() {
    let html = render(|| {
        rsx! {
            PageBar { title: "Backlog", meta: "4 open", "x" }
        }
    });
    assert!(html.contains(
        r#"<h1 id="backlog-title" tabindex="-1">Backlog</h1><span class="page-title-meta numeral">4 open</span>"#
    ));
}
