mod common;

use common::{Harness, count, on, render};
use dioxus::prelude::*;
use memoria_ui::shell::MemoriaAppProps;
use memoria_ui::state::{Choice, NavLayout, ToastTone};
use memoria_ui::{ActionsHandle, DemoDataset, LookId, MemoriaApp, PaletteId, Tab, Theme, ThemeMode, UiAction, UiState};

#[test]
fn root_carries_look_theme_palette_and_detail() {
    let html = render(UiState::default());
    assert!(html.contains(r#"class="memoria-root""#));
    assert!(html.contains(r#"data-look="classic""#));
    assert!(html.contains(r#"data-theme="dark""#));
    assert!(html.contains(r#"data-theme-mode="system""#));
    assert!(html.contains(r#"data-palette="memoria""#));
    assert!(html.contains(r#"data-detail="elaborate""#));
    assert!(html.contains(r#"data-nav="auto""#));
    assert!(html.contains(r#"data-tab="today""#));
}

#[test]
fn all_eight_looks_render_under_light_and_dark() {
    assert_eq!(LookId::ALL.len(), 8);
    for look in LookId::ALL.iter().copied() {
        for (mode, painted) in [(ThemeMode::Light, "light"), (ThemeMode::Dark, "dark")] {
            let html = render(UiState {
                look,
                theme: mode,
                ..UiState::default()
            });
            assert!(
                html.contains(&format!(r#"data-look="{}""#, look.id())),
                "look {}",
                look.id()
            );
            assert!(
                html.contains(&format!(r#"data-theme="{painted}""#)),
                "{} under {painted}",
                look.id()
            );
            assert!(html.contains(&format!(r#"data-theme-mode="{}""#, mode.id())));
        }
    }
}

#[test]
fn system_theme_follows_the_device() {
    let light = Harness::with(
        UiState::default(),
        DemoDataset::Full,
        ActionsHandle::default(),
        Theme::Light,
    )
    .html();
    assert!(light.contains(r#"data-theme="light""#));
    let forced = Harness::with(
        UiState {
            theme: ThemeMode::Dark,
            ..UiState::default()
        },
        DemoDataset::Full,
        ActionsHandle::default(),
        Theme::Light,
    )
    .html();
    assert!(forced.contains(r#"data-theme="dark""#));
}

#[test]
fn every_palette_reaches_the_root() {
    for palette in PaletteId::ALL.iter().copied() {
        let html = render(UiState {
            palette,
            ..UiState::default()
        });
        assert!(html.contains(&format!(r#"data-palette="{}""#, palette.id())));
    }
}

#[test]
fn navigation_lists_five_places_with_the_current_one_marked() {
    for tab in Tab::ALL.iter().copied() {
        let html = render(on(tab));
        assert!(html.contains(r#"<nav class="app-nav" aria-label="Primary""#));
        assert_eq!(count(&html, r#"class="nav-item""#), 5);
        // Settings also marks its open section.
        let expected = if tab == Tab::Settings { 2 } else { 1 };
        assert_eq!(count(&html, r#"aria-current="page""#), expected);
        let current = format!(r#"data-tab="{}" aria-current="page""#, tab.id());
        assert!(html.contains(&current), "{} is not current", tab.id());
        assert!(html.contains(&format!(r#"data-place="{}""#, tab.id())));
    }
}

#[test]
fn navigation_order_is_calendar_games_today_backlog_settings() {
    let html = render(UiState::default());
    let at = |tab: &str| html.find(&format!(r#"class="nav-item" data-tab="{tab}""#)).unwrap();
    let order = ["calendar", "games", "today", "backlog", "settings"];
    assert!(order.windows(2).all(|pair| at(pair[0]) < at(pair[1])));
    assert!(html.contains(r#"aria-keyshortcuts="Alt+1""#));
}

#[test]
fn today_badge_counts_open_steps() {
    let html = render(UiState::default());
    assert!(
        html.contains(r#"class="nav-badge numeral" aria-label="10 open""#),
        "{html}"
    );
}

#[test]
fn nav_layout_can_force_rail_or_dock() {
    for nav in NavLayout::ALL.iter().copied() {
        let html = render(UiState {
            nav,
            ..UiState::default()
        });
        assert!(html.contains(&format!(r#"data-nav="{}""#, nav.id())));
    }
}

#[test]
fn titlebar_slot_and_styles_are_optional() {
    let props = MemoriaAppProps::builder()
        .titlebar(rsx! {
            span { class: "custom-controls", "Window controls" }
        })
        .build();
    let mut dom = VirtualDom::new_with_props(MemoriaApp, props);
    dom.rebuild_in_place();
    let html = dioxus_ssr::render(&dom);
    assert!(html.contains(r#"<div class="app-titlebar"><span class="custom-controls">Window controls</span>"#));
    assert!(html.contains(r#"<style id="memoria-styles">"#));
    assert!(html.contains("@layer memoria.tokens"));

    let bare = render(UiState::default());
    assert!(!bare.contains("app-titlebar"));
    assert!(!bare.contains("memoria-styles"));
}

#[test]
fn toasts_render_as_status_or_alert() {
    let mut harness = Harness::new(UiState::default());
    harness.act(|memoria| {
        memoria.toast(ToastTone::Success, "Saved");
        memoria.toast(ToastTone::Error, "Sync failed");
    });
    let html = harness.html();
    assert!(html.contains(r#"<div class="toast-strip" role="region" aria-label="Notifications">"#));
    assert!(html.contains(r#"data-tone="success" role="status""#));
    assert!(html.contains(r#"data-tone="error" role="alert""#));
    assert_eq!(count(&html, r#"aria-label="Dismiss""#), 2);
}

#[test]
fn tab_switches_through_the_live_handle() {
    let mut harness = Harness::new(UiState::default());
    harness.act(|memoria| memoria.ui(UiAction::SetTab(Tab::Settings)));
    let html = harness.html();
    assert!(html.contains(r#"data-tab="settings""#));
    assert!(html.contains(r#"class="page settings-page""#));
    harness.act(|memoria| memoria.ui(UiAction::SetLook(LookId::Neon)));
    assert!(harness.html().contains(r#"data-look="neon""#));
}

#[test]
fn empty_dataset_renders_every_tab() {
    for tab in Tab::ALL.iter().copied() {
        let html = common::render_dataset(on(tab), DemoDataset::Empty);
        assert!(html.contains(&format!(r#"data-place="{}""#, tab.id())));
    }
    let today = common::render_dataset(UiState::default(), DemoDataset::Empty);
    assert!(today.contains("No games yet"));
}
