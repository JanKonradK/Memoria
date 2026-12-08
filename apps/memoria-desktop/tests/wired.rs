//! memoria-ui's five places over the desktop backend, headless: every place
//! renders the backend's snapshot, and an intent pressed in the UI goes
//! through the backend and comes back as its snapshot.

use std::rc::Rc;

use dioxus::prelude::*;
use memoria_desktop::backend::{Backend, empty_document, normalize};
use memoria_ui::format::Millis;
use memoria_ui::state::Choice;
use memoria_ui::{ActionsHandle, Intent, Memoria, MemoriaActions, MemoriaApp, Snapshot, Tab, UiState};
use serde_json::{Value, json};

/// Tue 8 Dec 2026 10:00 UTC.
const NOW: Millis = 1_796_724_000_000;
const MIN: Millis = 60_000;

fn document() -> Value {
    let mut doc = empty_document();
    doc["settings"]["localTz"] = json!("UTC");
    doc["games"] = json!([{
        "id": "g1", "name": "Honkai: Star Rail", "short": "HSR", "presetKey": "hsr",
        "color": "#7c6cf0", "icon": "H", "platform": "pc", "tz": "Etc/GMT-1",
        "dailyResetHour": 4, "weeklyResetDay": 1, "monthlyResetDay": 1,
        "paused": false, "sort": 0, "updatedAt": 1,
    }]);
    doc["resources"] = json!([{
        "id": "r1", "gameId": "g1", "name": "Trailblaze Power", "cap": 300, "regenMinutes": 6,
        "reserveCap": 2400, "reserveLabel": "Reserve", "sort": 0, "kind": "regen", "updatedAt": 1,
    }]);
    doc["snapshots"] = json!([{ "id": "s1", "resourceId": "r1", "value": 200, "reserve": 40, "takenAt": NOW - 30 * MIN, "updatedAt": 1 }]);
    doc["tasks"] = json!([{
        "id": "t1", "gameId": "g1", "name": "Daily training", "cadence": "daily",
        "intervalDays": 1, "anchorAt": 0, "sort": 0, "core": true, "updatedAt": 1,
    }]);
    normalize(doc, NOW).expect("a valid v14 document")
}

#[derive(Props, Clone)]
struct RootProps {
    backend: Rc<Backend>,
    ui: UiState,
}

impl PartialEq for RootProps {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.backend, &other.backend) && self.ui == other.ui
    }
}

/// Owns the signals, as the desktop's App does, and exposes the same
/// [`Memoria`] handle the views dispatch through.
#[allow(non_snake_case)]
fn Root(props: RootProps) -> Element {
    let data = use_signal(|| props.backend.snapshot(NOW));
    let ui = use_signal(|| props.ui.clone());
    let actions = use_hook(|| ActionsHandle::from_rc(props.backend.clone() as Rc<dyn MemoriaActions>));
    let bridge = use_signal(|| actions.clone());
    use_context_provider(|| Memoria::new(ui, data, bridge));
    rsx! {
        MemoriaApp {
            snapshot: data,
            ui,
            actions,
            include_styles: false,
            titlebar: rsx! { span { class: "probe-titlebar" } },
        }
    }
}

fn dom(backend: Rc<Backend>, tab: Tab) -> VirtualDom {
    let ui = UiState {
        tab,
        ..UiState::default()
    };
    let mut dom = VirtualDom::new_with_props(Root, RootProps { backend, ui });
    dom.rebuild_in_place();
    dom
}

#[test]
fn every_place_renders_the_backend_snapshot() {
    let backend = Rc::new(Backend::in_memory(document(), Some(NOW)));
    for tab in Tab::ALL.iter().copied() {
        let html = dioxus_ssr::render(&dom(backend.clone(), tab));
        assert!(html.contains(&format!("data-place=\"{}\"", tab.id())), "{}", tab.id());
        assert!(html.contains("probe-titlebar"), "the desktop title bar slot");
        if matches!(tab, Tab::Today | Tab::Games) {
            assert!(
                html.contains("HSR") || html.contains("Honkai: Star Rail"),
                "{}: the game",
                tab.id()
            );
        }
    }
    let today = dioxus_ssr::render(&dom(backend, Tab::Today));
    assert!(today.contains("Trailblaze Power"), "the energy step from memoria-core");
}

#[test]
fn an_intent_from_the_ui_round_trips_through_the_backend() {
    let backend = Rc::new(Backend::in_memory(document(), Some(NOW)));
    let mut dom = dom(backend.clone(), Tab::Today);
    let memoria = dom.in_scope(ScopeId::APP, consume_context::<Memoria>);
    let before: Snapshot = memoria.data.peek().clone();
    assert_eq!(before.energy("r1").unwrap().1.value, Some(205));

    dom.in_scope(ScopeId::APP, || {
        memoria.dispatch(Intent::AdjustEnergy {
            resource_id: "r1".into(),
            delta: -60,
        })
    });
    dom.process_events();
    assert_eq!(memoria.data.peek().energy("r1").unwrap().1.value, Some(145));
    let readings = backend.document()["snapshots"].as_array().unwrap().len();
    assert_eq!(readings, 2, "the spend is a new reading in the document");

    dom.in_scope(ScopeId::APP, || memoria.dispatch(Intent::StartPairing));
    dom.process_events();
    assert_eq!(memoria.data.peek().energy("r1").unwrap().1.value, Some(145));
    let toasts = memoria.ui.peek().toasts.clone();
    assert!(
        toasts
            .iter()
            .any(|toast| toast.text.contains("not in the Dioxus preview")),
        "{toasts:?}"
    );
}
