//! The app shell: the root element with the look, theme and palette on it,
//! the navigation (a rail on a landscape screen, a dock on a portrait one),
//! the open place, and the toast strip.

use dioxus::prelude::*;

use crate::format::Millis;
use crate::model::{Intent, Snapshot};
use crate::primitives::CloseGlyph;
use crate::state::{
    ActionsHandle, Choice, DemoDataset, Dispatch, LookId, NavLayout, SettingsSection, Tab, Theme, ToastTone, UiAction,
    UiState,
};
use crate::styles::MemoriaStyles;
use crate::views::{BacklogView, CalendarView, GamesView, SettingsView, TodayView};

/// The demo's fixed moment, Tue 8 Dec 2026 10:00 UTC, so previews and tests render the same.
pub const DEMO_NOW: Millis = 1_796_724_000_000;

/// The places in Alt+1…5 order, which never moves with the layout.
pub const ALT_PLACES: [Tab; 5] = [Tab::Today, Tab::Backlog, Tab::Calendar, Tab::Games, Tab::Settings];

/// The live state every view reads, and the two ways to change it.
#[derive(Clone, Copy, PartialEq)]
pub struct Memoria {
    pub ui: Signal<UiState>,
    pub data: Signal<Snapshot>,
    actions: Signal<ActionsHandle>,
}

impl Memoria {
    /// Builds the handle from signals a shell already owns.
    pub fn new(ui: Signal<UiState>, data: Signal<Snapshot>, actions: Signal<ActionsHandle>) -> Self {
        Self { ui, data, actions }
    }

    /// Changes how things are seen; persisted preferences go to [`crate::MemoriaActions::ui_changed`].
    pub fn ui(&self, action: UiAction) {
        let mut ui = self.ui;
        let persist = ui.write().apply(action);
        if persist {
            let state = ui.peek().persisted();
            self.actions.peek().ui_changed(&state);
        }
    }

    /// Changes what things are: applied at once, then handed to the backend,
    /// which may keep it, replace the snapshot, or refuse it (undone, with a toast).
    pub fn dispatch(&self, intent: Intent) {
        let mut data = self.data;
        let before = data.peek().clone();
        data.write().apply(&intent);
        let outcome = self.actions.peek().dispatch(&intent);
        match outcome {
            Dispatch::Applied | Dispatch::Pending => {}
            Dispatch::Replace(snapshot) => data.set(*snapshot),
            Dispatch::Rejected(reason) => {
                data.set(before);
                self.toast(ToastTone::Error, reason);
            }
        }
    }

    pub fn toast(&self, tone: ToastTone, text: impl Into<String>) {
        self.ui(UiAction::PushToast(tone, text.into()));
    }

    pub fn open_url(&self, url: &str) {
        self.actions.peek().open_url(url);
    }
}

/// The handle [`MemoriaApp`] provides to everything under it.
pub fn use_memoria() -> Memoria {
    use_context::<Memoria>()
}

/// The whole app. A shell hands it its data and its backend:
///
/// ```ignore
/// let data = use_signal(|| backend.snapshot());
/// rsx! { MemoriaApp { snapshot: data, actions: ActionsHandle::new(backend) } }
/// ```
///
/// Left without a snapshot it shows a demo dataset, which is what previews and tests use.
#[component]
pub fn MemoriaApp(
    /// Live data the shell owns and refreshes; the shell writes it when its backend changes.
    snapshot: Option<Signal<Snapshot>>,
    /// Live UI state the shell owns, when it wants to drive or observe it directly.
    ui: Option<Signal<UiState>>,
    /// The UI state to start from (restored preferences) when `ui` is left out.
    #[props(default)]
    initial_ui: UiState,
    #[props(default)] actions: ActionsHandle,
    /// Shown when `snapshot` is left out.
    #[props(default)]
    demo: DemoDataset,
    /// The demo's moment when `snapshot` is left out.
    #[props(default = DEMO_NOW)]
    demo_now: Millis,
    /// The device's own light or dark setting, for the System theme.
    #[props(default)]
    system_theme: Theme,
    /// A desktop shell's custom title bar and window controls.
    titlebar: Option<Element>,
    /// Off when the shell loads [`crate::styles::stylesheet`] itself.
    #[props(default = true)]
    include_styles: bool,
    /// A look's own `@font-face` rules, from a shell that bundles the faces.
    /// Emitted only for the look in use and, while Appearance is open, the
    /// looks previewed there, so the other faces are never fetched.
    look_faces: Option<LookFaces>,
) -> Element {
    let local_data = use_signal(|| demo.snapshot(demo_now));
    let local_ui = use_signal(|| initial_ui.clone());
    let actions_signal = use_signal(|| actions.clone());
    let memoria =
        use_context_provider(|| Memoria::new(ui.unwrap_or(local_ui), snapshot.unwrap_or(local_data), actions_signal));
    let state = memoria.ui.read().clone();
    let theme = state.theme.resolve(system_theme);

    // The screen's orientation, which an Auto navigation follows: a dock on a
    // portrait screen, a rail on a landscape one. Unknown until the page says.
    let mut portrait = use_signal(|| None::<bool>);
    use_hook(move || {
        spawn(async move {
            let mut watch = document::eval(ORIENTATION_WATCH);
            while let Ok(matches) = watch.recv::<bool>().await {
                portrait.set(Some(matches));
            }
        })
    });
    let nav_resolved = resolve_nav(state.nav, portrait());

    let faces = look_faces.map(|faces| {
        faces_in_use(&state)
            .into_iter()
            .map(|look| (faces.0)(look))
            .collect::<String>()
    });

    rsx! {
        div {
            class: "memoria-root",
            "data-look": state.look.id(),
            "data-theme": theme.as_str(),
            "data-theme-mode": state.theme.id(),
            "data-palette": state.palette.id(),
            "data-detail": state.detail.id(),
            "data-nav": state.nav.id(),
            "data-nav-resolved": nav_resolved,
            "data-tab": state.tab.id(),
            onkeydown: move |event: KeyboardEvent| {
                if !event.modifiers().alt() {
                    return;
                }
                if let Key::Character(digit) = event.key() {
                    let place = digit.parse::<usize>().ok().and_then(|n| ALT_PLACES.get(n.wrapping_sub(1)));
                    if let Some(place) = place {
                        event.prevent_default();
                        memoria.ui(UiAction::SetTab(*place));
                    }
                }
            },
            if include_styles {
                MemoriaStyles {}
            }
            if let Some(faces) = faces.filter(|faces| !faces.is_empty()) {
                style { id: "memoria-look-faces", dangerous_inner_html: faces }
            }
            if let Some(titlebar) = titlebar {
                div { class: "app-titlebar", {titlebar} }
            }
            div { class: "app-frame",
                NavBar {}
                // Keyed on the place: a new place is a new <main>, which fades
                // in and gets back the scroll it was left at.
                for tab in std::iter::once(state.tab) {
                    main {
                        key: "{tab.id()}",
                        id: "memoria-main",
                        class: "app-main",
                        "data-place": tab.id(),
                        onmounted: move |_| {
                            document::eval(&scroll_restore_script(tab));
                        },
                        match tab {
                            Tab::Today => rsx! { TodayView {} },
                            Tab::Calendar => rsx! { CalendarView {} },
                            Tab::Games => rsx! { GamesView {} },
                            Tab::Backlog => rsx! { BacklogView {} },
                            Tab::Settings => rsx! { SettingsView {} },
                        }
                    }
                }
            }
            ToastStrip {}
        }
    }
}

/// A shell's source of a look's `@font-face` rules (see [`MemoriaApp`]'s `look_faces`).
#[derive(Clone, Copy, Debug)]
pub struct LookFaces(pub fn(LookId) -> String);

impl PartialEq for LookFaces {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::fn_addr_eq(self.0, other.0)
    }
}

/// Reports `(orientation: portrait)` now and on every change.
const ORIENTATION_WATCH: &str = "const query = matchMedia('(orientation: portrait)'); dioxus.send(query.matches); \
    query.addEventListener('change', (event) => dioxus.send(event.matches)); await new Promise(() => {});";

/// The navigation's actual layout: a forced one as it is, Auto by orientation.
/// Rail until a portrait screen is known.
pub fn resolve_nav(nav: NavLayout, portrait: Option<bool>) -> &'static str {
    match nav {
        NavLayout::Rail => "rail",
        NavLayout::Dock => "dock",
        NavLayout::Auto if portrait == Some(true) => "dock",
        NavLayout::Auto => "rail",
    }
}

/// The looks whose faces are needed: the one in use, and every look while
/// Settings shows their preview cards.
pub fn faces_in_use(state: &UiState) -> Vec<LookId> {
    if state.tab == Tab::Settings && state.settings_section == SettingsSection::Appearance {
        LookId::ALL.to_vec()
    } else {
        vec![state.look]
    }
}

/// Keeps each place's scroll: a passive listener records the page's scroll
/// under the place on screen, and a newly opened place gets its own back (or
/// the top). Recording pauses until the restore lands, so the jump a shorter
/// page causes is never written down as the new place's position.
fn scroll_restore_script(tab: Tab) -> String {
    format!(
        "const tab = {tab:?}; const memo = (window.__memoriaScroll ||= {{ at: {{}}, tab: null }}); \
         const page = document.scrollingElement || document.documentElement; \
         if (!memo.listening) {{ memo.listening = true; \
           addEventListener('scroll', () => {{ if (memo.tab) memo.at[memo.tab] = page.scrollTop; }}, {{ passive: true }}); }} \
         memo.tab = null; const y = memo.at[tab] || 0; \
         requestAnimationFrame(() => {{ page.scrollTop = y; memo.tab = tab; }});",
        tab = tab.id()
    )
}

/// The five places. One element: CSS lays it out as a rail or a dock by orientation, or as `data-nav` says.
#[component]
pub fn NavBar() -> Element {
    let memoria = use_memoria();
    let tab = memoria.ui.read().tab;
    let data = memoria.data.read();
    let (done, total) = data.plan_progress();
    let open = total - done;
    drop(data);
    rsx! {
        nav { class: "app-nav", aria_label: "Primary",
            span { class: "nav-mark", aria_hidden: "true", "M" }
            ul { class: "nav-places",
                for place in Tab::ALL.iter().copied() {
                    li { key: "{place.id()}",
                        button {
                            r#type: "button",
                            class: "nav-item",
                            "data-tab": place.id(),
                            aria_current: (place == tab).then_some("page"),
                            aria_keyshortcuts: shortcut(place),
                            onclick: move |_| memoria.ui(UiAction::SetTab(place)),
                            NavIcon { tab: place }
                            span { class: "nav-label", "{place.label()}" }
                            if place == Tab::Today && open > 0 {
                                span { class: "nav-badge numeral", aria_label: "{open} open", "{open}" }
                            }
                        }
                    }
                }
            }
        }
    }
}

fn shortcut(tab: Tab) -> String {
    let index = ALT_PLACES.iter().position(|place| *place == tab).unwrap_or(0) + 1;
    format!("Alt+{index}")
}

/// Each place's glyph.
#[component]
pub fn NavIcon(tab: Tab) -> Element {
    let path = match tab {
        Tab::Calendar => "M4 7h16M7 3v4m10-4v4M5 5h14a1 1 0 0 1 1 1v13a1 1 0 0 1-1 1H5a1 1 0 0 1-1-1V6a1 1 0 0 1 1-1Z",
        Tab::Games => "M5 5h5v5H5zM14 5h5v5h-5zM5 14h5v5H5zM14 14h5v5h-5z",
        Tab::Today => {
            "M12 4v2m0 12v2M4 12h2m12 0h2M6.3 6.3l1.4 1.4m8.6 8.6 1.4 1.4m0-11.4-1.4 1.4m-8.6 8.6-1.4 1.4M12 8a4 4 0 1 1 0 8 4 4 0 0 1 0-8Z"
        }
        Tab::Backlog => "M9 6h11M9 12h11M9 18h11M4.5 6h.01M4.5 12h.01M4.5 18h.01",
        Tab::Settings => {
            "M12 9a3 3 0 1 1 0 6 3 3 0 0 1 0-6Zm7.4 3a7.4 7.4 0 0 0-.1-1.2l2-1.6-2-3.4-2.4 1a7.5 7.5 0 0 0-2-1.2L14.5 3h-4l-.4 2.6a7.5 7.5 0 0 0-2 1.2l-2.4-1-2 3.4 2 1.6a7.4 7.4 0 0 0 0 2.4l-2 1.6 2 3.4 2.4-1a7.5 7.5 0 0 0 2 1.2l.4 2.6h4l.4-2.6a7.5 7.5 0 0 0 2-1.2l2.4 1 2-3.4-2-1.6c.1-.4.1-.8.1-1.2Z"
        }
    };
    rsx! {
        svg {
            class: "icon nav-icon",
            view_box: "0 0 24 24",
            width: "22",
            height: "22",
            fill: "none",
            stroke: "currentColor",
            stroke_width: "1.6",
            stroke_linecap: "round",
            stroke_linejoin: "round",
            "aria-hidden": "true",
            path { d: path }
        }
    }
}

/// Quiet confirmations and errors, newest last. Two persistent live regions,
/// so a toast is announced as it arrives: confirmations politely, errors at
/// once. A dismissed toast fades for `--dur-1` before it goes.
#[component]
pub fn ToastStrip() -> Element {
    let memoria = use_memoria();
    let toasts = memoria.ui.read().toasts.clone();
    let mut leaving = use_signal(Vec::<u64>::new);
    let dismiss = move |id: u64| {
        if leaving.peek().contains(&id) {
            return;
        }
        leaving.write().push(id);
        spawn(async move {
            let _ = document::eval(crate::primitives::EXIT_WAIT).join::<bool>().await;
            leaving.write().retain(|gone| *gone != id);
            memoria.ui(UiAction::DismissToast(id));
        });
    };
    let (errors, notes): (Vec<_>, Vec<_>) = toasts.into_iter().partition(|toast| toast.tone == ToastTone::Error);
    rsx! {
        div { class: "toast-layer", role: "region", aria_label: "Notifications",
            div { class: "toast-strip", aria_live: "polite", aria_atomic: "false",
                for toast in notes {
                    ToastCard { key: "{toast.id}", leaving: leaving.read().contains(&toast.id), toast, on_dismiss: dismiss }
                }
            }
            div { class: "toast-strip", "data-urgent": "", aria_live: "assertive", aria_atomic: "false",
                for toast in errors {
                    ToastCard { key: "{toast.id}", leaving: leaving.read().contains(&toast.id), toast, on_dismiss: dismiss }
                }
            }
        }
    }
}

#[component]
fn ToastCard(toast: crate::state::Toast, leaving: bool, on_dismiss: EventHandler<u64>) -> Element {
    let id = toast.id;
    rsx! {
        div {
            class: "toast",
            "data-tone": toast.tone.as_str(),
            "data-leaving": leaving.then_some("true"),
            span { class: "toast-text", "{toast.text}" }
            button {
                r#type: "button",
                class: "toast-close",
                aria_label: "Dismiss",
                onclick: move |_| on_dismiss.call(id),
                CloseGlyph {}
            }
        }
    }
}
