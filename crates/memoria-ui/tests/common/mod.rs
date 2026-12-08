//! A headless harness: MemoriaApp in a VirtualDom, rendered to HTML with dioxus-ssr.
#![allow(dead_code)]

use dioxus::prelude::*;
use memoria_ui::shell::MemoriaAppProps;
use memoria_ui::{ActionsHandle, DemoDataset, Memoria, MemoriaApp, Theme, UiState};

pub struct Harness {
    dom: VirtualDom,
}

impl Harness {
    pub fn new(ui: UiState) -> Self {
        Self::with(ui, DemoDataset::Full, ActionsHandle::default(), Theme::Dark)
    }

    pub fn with(ui: UiState, demo: DemoDataset, actions: ActionsHandle, system_theme: Theme) -> Self {
        let props = MemoriaAppProps::builder()
            .initial_ui(ui)
            .demo(demo)
            .actions(actions)
            .system_theme(system_theme)
            .include_styles(false)
            .build();
        let mut dom = VirtualDom::new_with_props(MemoriaApp, props);
        dom.rebuild_in_place();
        Self { dom }
    }

    pub fn memoria(&self) -> Memoria {
        self.dom.in_scope(ScopeId::APP, consume_context::<Memoria>)
    }

    /// Runs a change through the live handle, then re-renders what it dirtied.
    pub fn act(&mut self, change: impl FnOnce(Memoria)) {
        let memoria = self.memoria();
        self.dom.in_scope(ScopeId::APP, || change(memoria));
        self.dom.process_events();
        self.dom.render_immediate_to_vec();
    }

    /// The live snapshot, as the screens see it now.
    pub fn data(&self) -> memoria_ui::Snapshot {
        self.memoria().data.peek().clone()
    }

    pub fn html(&self) -> String {
        dioxus_ssr::render(&self.dom)
    }
}

/// Renders the app once for a UI state.
pub fn render(ui: UiState) -> String {
    Harness::new(ui).html()
}

pub fn render_dataset(ui: UiState, demo: DemoDataset) -> String {
    Harness::with(ui, demo, ActionsHandle::default(), Theme::Dark).html()
}

pub fn count(html: &str, needle: &str) -> usize {
    html.matches(needle).count()
}

/// A UI state on a tab.
pub fn on(tab: memoria_ui::Tab) -> UiState {
    UiState {
        tab,
        ..UiState::default()
    }
}
