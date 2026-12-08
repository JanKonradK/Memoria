//! Backlog: story, quests and achievements as a compact tree per game,
//! with a search, a kind filter and a progress filter.

use dioxus::prelude::*;

use crate::format::countdown;
use crate::model::{BacklogItem, GameView, Intent, Snapshot};
use crate::primitives::{
    GameAvatar, PageBar, Popover, ProgressBar, SegmentedControl, TickFace, aria_bool, choice_options,
};
use crate::shell::use_memoria;
use crate::state::{BacklogFilter, BacklogProgress, Choice, UiAction, UiState};

/// A top-level row and the parts under it that pass the filters.
#[derive(Clone, Debug, PartialEq)]
pub struct BacklogNode {
    pub item: BacklogItem,
    pub children: Vec<BacklogItem>,
    /// Whether the row itself passes the filters; when only its parts do, it opens on them.
    pub matched: bool,
}

/// One game's rows.
#[derive(Clone, Debug, PartialEq)]
pub struct BacklogGroup {
    pub game: GameView,
    pub nodes: Vec<BacklogNode>,
    /// `(done, total)` across every row of the game, filters aside.
    pub progress: (usize, usize),
}

fn matches(item: &BacklogItem, query: &str) -> bool {
    query.is_empty() || item.title.to_lowercase().contains(query)
}

/// The Backlog as shown: grouped by game in roster order, filtered by scope,
/// kind, progress and search. A parent stays when any of its parts match.
pub fn backlog_groups(data: &Snapshot, ui: &UiState) -> Vec<BacklogGroup> {
    let query = ui.backlog.query.trim().to_lowercase();
    let state = &ui.backlog;
    let admits = |item: &BacklogItem| state.filter.admits(item.kind) && state.progress.admits(item.done);
    data.games
        .iter()
        .filter(|game| ui.scope.as_ref().is_none_or(|scope| *scope == game.id))
        .filter_map(|game| {
            let items: Vec<&BacklogItem> = data.backlog.iter().filter(|item| item.game_id == game.id).collect();
            let progress = (items.iter().filter(|item| item.done).count(), items.len());
            let nodes: Vec<BacklogNode> = items
                .iter()
                .filter(|item| item.parent.is_none())
                .filter_map(|parent| {
                    let children: Vec<BacklogItem> = items
                        .iter()
                        .filter(|child| child.parent.as_deref() == Some(parent.id.as_str()))
                        .filter(|child| admits(child) && (matches(child, &query) || matches(parent, &query)))
                        .map(|child| (*child).clone())
                        .collect();
                    let own = admits(parent) && matches(parent, &query);
                    (own || !children.is_empty()).then(|| BacklogNode {
                        item: (*parent).clone(),
                        children,
                        matched: own,
                    })
                })
                .collect();
            (!nodes.is_empty()).then(|| BacklogGroup {
                game: game.clone(),
                nodes,
                progress,
            })
        })
        .collect()
}

#[component]
pub fn BacklogView() -> Element {
    let memoria = use_memoria();
    let ui = memoria.ui.read().clone();
    let data = memoria.data.read().clone();
    let groups = backlog_groups(&data, &ui);
    let open = data.backlog.iter().filter(|item| !item.done).count();
    let progress = ui.backlog.progress;
    rsx! {
        section { class: "page backlog-page", aria_labelledby: "backlog-title",
            PageBar { title: "Backlog", meta: (open > 0).then(|| format!("{open} open")) }
            div { class: "backlog-tools", role: "search",
                input {
                    class: "backlog-search",
                    r#type: "search",
                    placeholder: "Search",
                    aria_label: "Search backlog",
                    value: ui.backlog.query.clone(),
                    oninput: move |event| memoria.ui(UiAction::SetBacklogQuery(event.value())),
                }
                SegmentedControl {
                    label: "Kind",
                    value: ui.backlog.filter.id(),
                    options: choice_options::<BacklogFilter>(),
                    on_change: move |id: String| {
                        if let Some(filter) = BacklogFilter::from_id(&id) {
                            memoria.ui(UiAction::SetBacklogFilter(filter));
                        }
                    },
                }
                Popover {
                    open: ui.backlog.progress_open,
                    label: "Progress",
                    class: "backlog-progress",
                    on_toggle: move |_| memoria.ui(UiAction::ToggleBacklogProgressOpen),
                    trigger: rsx! {
                        span { class: "sr-only", "Progress: " }
                        span { "{progress.label()}" }
                        crate::primitives::Chevron { open: ui.backlog.progress_open }
                    },
                    div { class: "popover-options",
                        for choice in BacklogProgress::ALL.iter().copied() {
                            button {
                                key: "{choice.id()}",
                                r#type: "button",
                                class: "popover-option",
                                aria_pressed: aria_bool(choice == progress),
                                onclick: move |_| memoria.ui(UiAction::SetBacklogProgress(choice)),
                                "{choice.label()}"
                            }
                        }
                    }
                }
            }
            if groups.is_empty() {
                p { class: "backlog-empty aside",
                    if ui.backlog.query.trim().is_empty() { "Nothing here." } else { "No matches." }
                }
            }
            for group in groups {
                BacklogGroupView { key: "{group.game.id}", group }
            }
        }
    }
}

#[component]
fn BacklogGroupView(group: BacklogGroup) -> Element {
    let heading = format!("backlog-{}", group.game.id);
    let (done, total) = group.progress;
    rsx! {
        section { class: "backlog-group", aria_labelledby: heading.clone(), style: "--group-ink: {group.game.color}",
            div { class: "backlog-group-head",
                GameAvatar { game: group.game.clone(), size: 24 }
                h2 { id: heading, "{group.game.name}" }
                span { class: "numeral", "{done}/{total}" }
            }
            ul { class: "backlog-tree", role: "tree", aria_label: "{group.game.name}",
                for node in group.nodes {
                    BacklogNodeView { key: "{node.item.id}", node, color: group.game.color.clone() }
                }
            }
        }
    }
}

#[component]
fn BacklogNodeView(node: BacklogNode, color: String) -> Element {
    let memoria = use_memoria();
    let expanded_set = memoria.ui.read().backlog.expanded.clone();
    let has_children = !node.children.is_empty();
    // A search, or a filter that matched only its parts, opens the parent.
    let searching = !memoria.ui.read().backlog.query.trim().is_empty();
    let expanded = has_children && (searching || !node.matched || expanded_set.contains(&node.item.id));
    let id = node.item.id.clone();
    rsx! {
        li {
            class: "backlog-node",
            role: "treeitem",
            aria_level: "1",
            aria_expanded: has_children.then(|| aria_bool(expanded)),
            BacklogLine { item: node.item.clone(), color: color.clone(), depth: 0,
                if has_children {
                    button {
                        r#type: "button",
                        class: "backlog-disclosure",
                        aria_label: if expanded { "Hide parts" } else { "Show parts" },
                        onclick: move |_| memoria.ui(UiAction::ToggleBacklogExpanded(id.clone())),
                        crate::primitives::Chevron { open: expanded }
                    }
                }
            }
            if expanded {
                ul { role: "group",
                    for child in node.children {
                        li { key: "{child.id}", class: "backlog-node", role: "treeitem", aria_level: "2",
                            BacklogLine { item: child.clone(), color: color.clone(), depth: 1 }
                        }
                    }
                }
            }
        }
    }
}

/// One compact row: disclosure, completion toggle, title, progress, deadline.
#[component]
fn BacklogLine(item: BacklogItem, color: String, depth: u8, children: Element) -> Element {
    let memoria = use_memoria();
    let now = memoria.data.read().now;
    let id = item.id.clone();
    let label = if item.done {
        format!("{} done", item.title)
    } else {
        format!("Mark {} done", item.title)
    };
    rsx! {
        div {
            class: "backlog-line",
            "data-kind": item.kind.as_str(),
            "data-done": item.done.then_some("true"),
            style: "--indent: {depth}",
            span { class: "backlog-disclosure-slot", {children} }
            button {
                r#type: "button",
                class: "backlog-check",
                aria_label: label,
                aria_pressed: aria_bool(item.done),
                onclick: move |_| memoria.dispatch(Intent::ToggleBacklogItem { item_id: id.clone() }),
                TickFace { checked: item.done, color: color.clone() }
            }
            span { class: "backlog-title", "{item.title}" }
            if let Some((done, total)) = item.progress {
                span { class: "backlog-progress-figure numeral", "{done}/{total}" }
                ProgressBar {
                    value: if total == 0 { 0.0 } else { f64::from(done) / f64::from(total) },
                    label: "{item.title} progress",
                    color: color.clone(),
                    class: "backlog-meter",
                }
            }
            if let Some(ends) = item.ends.filter(|ends| *ends > now) {
                span { class: "pill backlog-ends numeral", "{countdown(ends - now)}" }
            }
        }
    }
}
