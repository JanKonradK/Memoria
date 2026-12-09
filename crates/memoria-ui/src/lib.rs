//! Memoria's shared Dioxus 0.7 UI: the component library and the five-tab app
//! shell, renderer-agnostic so the desktop app (Windows, macOS, Linux) and the
//! mobile app (iOS, Android) render the same screens.
//!
//! A shell plugs in with two things:
//!
//! - a [`Snapshot`] signal it owns and refreshes from its backend, and
//! - an [`ActionsHandle`] over its [`MemoriaActions`] implementation, which
//!   receives every [`Intent`] (after the UI applied it optimistically) and
//!   every persisted [`UiState`] change.
//!
//! ```ignore
//! use dioxus::prelude::*;
//! use memoria_ui::{ActionsHandle, MemoriaApp};
//!
//! fn App() -> Element {
//!     let backend = use_hook(|| Backend::open());
//!     let data = use_signal(|| backend.snapshot());
//!     rsx! { MemoriaApp { snapshot: data, actions: ActionsHandle::new(backend.clone()) } }
//! }
//! ```
//!
//! Modules: [`state`] (UI state, reducer, bridge trait), [`model`] (the view
//! model), [`primitives`] (controls), [`shell`] (root and navigation),
//! [`views`] (the five places), [`styles`] (the layered stylesheet).

pub mod demo;
pub mod format;
pub mod model;
pub mod primitives;
pub mod shell;
pub mod state;
pub mod styles;
pub mod views;

pub use model::{Intent, Snapshot};
pub use shell::{DEMO_NOW, LookFaces, Memoria, MemoriaApp, use_memoria};
pub use state::{
    ActionsHandle, DemoDataset, Dispatch, LocalActions, LookId, MemoriaActions, PaletteId, Tab, Theme, ThemeMode,
    UiAction, UiState,
};
pub use styles::{MemoriaStyles, stylesheet};
