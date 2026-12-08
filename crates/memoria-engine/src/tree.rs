//! The to-do tree of one game (`tree.ts`): four lanes of nodes built from the
//! quest catalog, the event rows, the feed's tree links and the player's marks.
//!
//! Pure; nothing here writes state. A tick goes through [`plan_node_tick`],
//! which returns the shared action to apply. Nodes live in an arena
//! ([`GameTree::nodes`]) and point at their children by [`NodeId`];
//! [`GameTree::by_ref`] is the authority on which nodes are in the tree (a
//! hidden Miliastra lane leaves its rows in the arena, unreachable).

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

use indexmap::IndexMap;
use memoria_catalogs::feed::{PublicFeedEvent, QuestLink};
use memoria_catalogs::links::LinkIndex;
use memoria_catalogs::quests::{CatalogQuest, QuestKind};
use memoria_core::hlc::{UNKNOWN_DEVICE, compare_hlc};
use memoria_core::js::{collate, js_trim};
use memoria_core::types::EventType;
use regex::Regex;
use unicode_normalization::UnicodeNormalization;

use crate::actions::{AppAction, BULK_CONFIRM_THRESHOLD, MarkChange};
use crate::marks::{
    EventProgress, event_mark, event_progress, event_ref, mark_target, quest_mark_id, quest_mark_index,
};
use crate::model::{CustomNodeKind, CustomQuest, EventRow, Note, QuestMark, QuestState, TreeState};

/// An index into [`GameTree::nodes`].
pub type NodeId = usize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TreeLaneId {
    Story,
    Events,
    Endgame,
    Miliastra,
}

/// `TREE_LANES`, in display order.
pub const TREE_LANES: [TreeLaneId; 4] = [
    TreeLaneId::Story,
    TreeLaneId::Events,
    TreeLaneId::Endgame,
    TreeLaneId::Miliastra,
];

impl TreeLaneId {
    pub fn as_str(self) -> &'static str {
        match self {
            TreeLaneId::Story => "story",
            TreeLaneId::Events => "events",
            TreeLaneId::Endgame => "endgame",
            TreeLaneId::Miliastra => "miliastra",
        }
    }

    /// `LANE_TITLES`.
    pub fn title(self) -> &'static str {
        match self {
            TreeLaneId::Story => "Story",
            TreeLaneId::Events => "This patch",
            TreeLaneId::Endgame => "Endgame",
            TreeLaneId::Miliastra => "Miliastra",
        }
    }

    fn index(self) -> usize {
        self as usize
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TreeNodeKind {
    Lane,
    Series,
    Quest,
    Part,
    Event,
    Custom,
    Group,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TreeStatus {
    Todo,
    Partial,
    Done,
    Skipped,
}

impl TreeStatus {
    /// Done or skipped.
    pub fn finished(self) -> bool {
        matches!(self, TreeStatus::Done | TreeStatus::Skipped)
    }
}

/// Checkable leaves under (or at) a node, and how many of them read done or skipped.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Counts {
    pub done: u32,
    pub total: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TreeLink {
    pub node_ref: String,
    pub title: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RelatedKind {
    Event,
    Quest,
}

/// A read-time alias: a feed event and the catalog quest or part it links to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TreeRelated {
    pub node_ref: String,
    pub title: String,
    pub kind: RelatedKind,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TreeNode {
    pub node_ref: String,
    pub kind: TreeNodeKind,
    pub title: String,
    pub lane: TreeLaneId,
    pub parent_ref: Option<String>,
    /// 0 for a lane.
    pub depth: u32,
    pub children: Vec<NodeId>,
    /// The node's own mark (an event's own progress), before covering and rollup.
    pub own: Option<QuestState>,
    /// What the row shows: a covering ancestor first, then its own mark, then its children.
    pub status: TreeStatus,
    /// The ancestor whose done or skipped mark covers this node.
    pub covered_by: Option<String>,
    /// Done because the quest (or part) this ref names is done; computed on read, never stored.
    pub derived_from: Option<String>,
    /// Has a checkbox. Lanes do not.
    pub checkable: bool,
    pub counts: Counts,
    pub notes: Vec<Note>,
    pub quest_id: Option<String>,
    pub part_id: Option<String>,
    pub event_id: Option<String>,
    pub source_key: Option<String>,
    pub family: Option<String>,
    pub series: Option<String>,
    /// A catalog quest's version.
    pub version: Option<String>,
    pub start: Option<f64>,
    pub end: Option<f64>,
    pub flagship: bool,
    /// A catalog quest's prerequisites in the catalog.
    pub requires: Option<Vec<String>>,
    /// Prerequisites still unfinished; None once the quest itself is finished or covered.
    pub locked_by: Option<Vec<TreeLink>>,
    pub related: Option<Vec<TreeRelated>>,
    /// When the node's own mark was last written, and by which device.
    pub marked_at: Option<f64>,
    pub marked_device: Option<String>,
}

impl TreeNode {
    fn new(node_ref: String, kind: TreeNodeKind, title: String, lane: TreeLaneId) -> TreeNode {
        TreeNode {
            node_ref,
            kind,
            title,
            lane,
            parent_ref: None,
            depth: 0,
            children: Vec::new(),
            own: None,
            status: TreeStatus::Todo,
            covered_by: None,
            derived_from: None,
            checkable: kind != TreeNodeKind::Lane,
            counts: Counts::default(),
            notes: Vec::new(),
            quest_id: None,
            part_id: None,
            event_id: None,
            source_key: None,
            family: None,
            series: None,
            version: None,
            start: None,
            end: None,
            flagship: false,
            requires: None,
            locked_by: None,
            related: None,
            marked_at: None,
            marked_device: None,
        }
    }

    /// `derived === 'quest'`.
    pub fn derived(&self) -> bool {
        self.derived_from.is_some()
    }
}

/// A passive bonus (double drops): shown in "Active now", never a row or a checkbox.
#[derive(Debug, Clone, PartialEq)]
pub struct TreePassiveItem {
    pub node_ref: String,
    pub event_id: String,
    pub source_key: Option<String>,
    pub title: String,
    pub start: f64,
    pub end: f64,
}

/// The feed's tree links for one event (feed v2).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TreeFeedMeta {
    pub source_key: String,
    pub parent: Option<String>,
    pub family: Option<String>,
    pub flagship: bool,
    pub passive: bool,
    pub quest: Option<QuestLink>,
}

impl From<&PublicFeedEvent> for TreeFeedMeta {
    fn from(event: &PublicFeedEvent) -> TreeFeedMeta {
        TreeFeedMeta {
            source_key: event.source_key.clone(),
            parent: event.parent.clone(),
            family: event.family.clone(),
            flagship: event.flagship == Some(true),
            passive: event.passive == Some(true),
            quest: event.quest.clone(),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct TreeFeed {
    pub events: Vec<TreeFeedMeta>,
    /// Old source key → its current one.
    pub renamed: HashMap<String, String>,
}

pub struct GameTreeInput<'a> {
    /// The game row (account).
    pub game_id: &'a str,
    /// Its preset (`genshin`, `hsr`, `zzz`, `wuwa` …); only Genshin has a Miliastra lane.
    pub preset_key: Option<&'a str>,
    pub state: &'a TreeState,
    /// The game's quest catalog; empty for a game without one.
    pub catalog: &'a [CatalogQuest],
    pub feed: Option<&'a TreeFeed>,
    pub now: f64,
    pub show_miliastra: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TreeSummary {
    /// Per lane, in [`TREE_LANES`] order (a hidden lane counts nothing).
    pub lanes: [Counts; 4],
    pub active_now: usize,
    pub loose_ends: usize,
    pub unattached_notes: usize,
}

impl TreeSummary {
    pub fn lane(&self, lane: TreeLaneId) -> Counts {
        self.lanes[lane.index()]
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct GameTree {
    pub game_id: String,
    /// Every node built; reachable ones are under `lanes` or `loose_ends`.
    pub nodes: Vec<TreeNode>,
    pub lanes: Vec<NodeId>,
    pub active_now: Vec<TreePassiveItem>,
    /// Custom quests whose parent no longer exists, with their own children.
    pub loose_ends: Vec<NodeId>,
    /// The game's notes that are not attached to a node here.
    pub unattached_notes: Vec<Note>,
    pub by_ref: HashMap<String, NodeId>,
    /// The newest numeric version in the catalog ("7.3"), for "New this patch".
    pub latest_version: Option<String>,
    pub summary: TreeSummary,
}

impl GameTree {
    /// `nodesByRef.get(ref)`.
    pub fn get(&self, node_ref: &str) -> Option<&TreeNode> {
        self.by_ref.get(node_ref).map(|&id| &self.nodes[id])
    }

    /// `nodesByRef.has(ref)`.
    pub fn has(&self, node_ref: &str) -> bool {
        self.by_ref.contains_key(node_ref)
    }

    pub fn node(&self, id: NodeId) -> &TreeNode {
        &self.nodes[id]
    }

    pub fn children(&self, id: NodeId) -> impl Iterator<Item = &TreeNode> {
        self.nodes[id].children.iter().map(|&child| &self.nodes[child])
    }

    /// The lane's node, when it is shown.
    pub fn lane(&self, lane: TreeLaneId) -> Option<&TreeNode> {
        self.lanes
            .iter()
            .map(|&id| &self.nodes[id])
            .find(|node| node.lane == lane)
    }

    fn parent_of(&self, id: NodeId) -> Option<NodeId> {
        self.nodes[id]
            .parent_ref
            .as_deref()
            .and_then(|parent| self.by_ref.get(parent))
            .copied()
    }
}

static DIACRITIC: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\p{Diacritic}").expect("a valid pattern"));

/// `value.normalize('NFD').replace(/\p{Diacritic}/gu, '')`.
fn strip_diacritics(value: &str) -> String {
    let decomposed: String = value.nfd().collect();
    DIACRITIC.replace_all(&decomposed, "").into_owned()
}

/// Accent- and case-insensitive text for search.
fn fold(value: &str) -> String {
    strip_diacritics(value).to_lowercase()
}

/// `seriesRef`: `ser:<slug>` from a series name; the same name always gives the same ref.
pub fn series_ref(series: Option<&str>) -> String {
    let lower = strip_diacritics(series.unwrap_or("")).to_lowercase();
    let mut slug = String::new();
    let mut gap = false;
    for c in lower.chars() {
        if c.is_ascii_lowercase() || c.is_ascii_digit() {
            if gap && !slug.is_empty() {
                slug.push('-');
            }
            gap = false;
            slug.push(c);
        } else {
            gap = true;
        }
    }
    // ASCII only by now, so bytes are UTF-16 units.
    slug.truncate(116);
    if slug.is_empty() {
        "ser:other".to_owned()
    } else {
        format!("ser:{slug}")
    }
}

fn finished(state: Option<QuestState>) -> bool {
    QuestState::finished(state)
}

fn status_of(state: QuestState) -> TreeStatus {
    match state {
        QuestState::Done => TreeStatus::Done,
        QuestState::Partial => TreeStatus::Partial,
        QuestState::Skipped => TreeStatus::Skipped,
    }
}

/// Live marks of one game, by mark id, read by any node ref.
struct MarkReader<'a> {
    game_id: &'a str,
    index: HashMap<&'a str, QuestState>,
}

impl<'a> MarkReader<'a> {
    fn new(marks: &'a [QuestMark], game_id: &'a str) -> MarkReader<'a> {
        MarkReader {
            game_id,
            index: quest_mark_index(marks, game_id),
        }
    }

    fn of(&self, node_ref: &str) -> Option<QuestState> {
        let target = mark_target(node_ref)?;
        let id = quest_mark_id(self.game_id, &target.quest_id, target.part_id.as_deref());
        self.index.get(id.as_str()).copied()
    }

    /// `questFinishedBy`: its series or itself marked, or every part.
    fn quest_finished(&self, quest: &CatalogQuest) -> bool {
        finished(self.of(&series_ref(quest.series.as_deref())))
            || finished(self.of(&quest.id))
            || (!quest.parts.is_empty()
                && quest
                    .parts
                    .iter()
                    .all(|part| finished(self.of(&format!("{}|{}", quest.id, part.id)))))
    }
}

/// The event's progress, reading marks under both its own and its renamed source key.
fn event_own(marks: &[QuestMark], event: &EventRow, canonical: Option<&str>) -> Option<QuestState> {
    let original = event_mark(marks, &event.game_id, &event.id, event.source_key.as_deref());
    let renamed = canonical
        .filter(|key| Some(*key) != event.source_key.as_deref())
        .and_then(|key| event_mark(marks, &event.game_id, &event.id, Some(key)));
    let mark = match (original, renamed) {
        (Some(original), Some(renamed)) => Some(
            if compare_hlc(&renamed.clock(), &original.clock()) == Ordering::Greater {
                renamed
            } else {
                original
            },
        ),
        (original, renamed) => renamed.or(original),
    };
    // A mark is the authority once there is one; a cleared mark reads as not started.
    match mark {
        Some(mark) => (!mark.deleted).then_some(mark.state),
        None => match event_progress(event.done, event.parts_done) {
            EventProgress::Done => Some(QuestState::Done),
            EventProgress::Partial => Some(QuestState::Partial),
            EventProgress::None => None,
        },
    }
}

/// `/^\d+(?:\.\d+)*$/` (ASCII digits, as JS `\d`).
fn is_numeric_version(value: &str) -> bool {
    !value.is_empty()
        && value
            .split('.')
            .all(|piece| !piece.is_empty() && piece.bytes().all(|b| b.is_ascii_digit()))
}

/// `compareVersions`: orders "4.10" after "4.9"; anything not numeric sorts first.
pub fn compare_versions(a: Option<&str>, b: Option<&str>) -> Ordering {
    let parse = |value: Option<&str>| {
        let value = js_trim(value?);
        is_numeric_version(value).then(|| {
            value
                .split('.')
                .map(|piece| piece.parse::<f64>().unwrap_or(f64::NAN))
                .collect::<Vec<_>>()
        })
    };
    let (left, right) = match (parse(a), parse(b)) {
        (Some(left), Some(right)) => (left, right),
        (left, right) => return left.is_some().cmp(&right.is_some()),
    };
    for i in 0..left.len().max(right.len()) {
        let diff = left.get(i).copied().unwrap_or(0.0) - right.get(i).copied().unwrap_or(0.0);
        // `if (diff) return diff`: NaN (∞ − ∞) counts as equal.
        if diff > 0.0 {
            return Ordering::Greater;
        }
        if diff < 0.0 {
            return Ordering::Less;
        }
    }
    Ordering::Equal
}

/// `latestCatalogVersion`: the newest numeric version among the catalog's quests.
pub fn latest_catalog_version(catalog: &[CatalogQuest]) -> Option<String> {
    let mut latest: Option<&str> = None;
    for quest in catalog {
        if let Some(version) = quest.version.as_deref().filter(|version| !version.is_empty())
            && compare_versions(Some(version), latest) == Ordering::Greater
            && version.starts_with(|c: char| c.is_ascii_digit())
        {
            latest = Some(version);
        }
    }
    latest.map(str::to_owned)
}

/// The ref a feed's quest link names: the quest, or `quest|part`.
fn link_ref(link: &QuestLink) -> String {
    match &link.part {
        Some(part) => format!("{}|{}", link.id, part),
        None => link.id.clone(),
    }
}

fn non_empty(value: &Option<String>) -> Option<&str> {
    value.as_deref().filter(|value| !value.is_empty())
}

/// The arena while it is built.
#[derive(Default)]
struct Builder {
    nodes: Vec<TreeNode>,
    by_ref: HashMap<String, NodeId>,
}

impl Builder {
    /// Adds a node unless its ref is taken.
    fn register(&mut self, node: TreeNode) -> Option<NodeId> {
        if self.by_ref.contains_key(&node.node_ref) {
            return None;
        }
        let id = self.nodes.len();
        self.by_ref.insert(node.node_ref.clone(), id);
        self.nodes.push(node);
        Some(id)
    }

    fn attach(&mut self, parent: NodeId, child: NodeId) {
        let (parent_ref, lane) = (self.nodes[parent].node_ref.clone(), self.nodes[parent].lane);
        self.nodes[child].parent_ref = Some(parent_ref);
        self.nodes[child].lane = lane;
        self.nodes[parent].children.push(child);
    }

    fn series_node(&mut self, marks: &MarkReader, story: NodeId, name: Option<&str>) -> NodeId {
        let node_ref = series_ref(name);
        if let Some(&existing) = self.by_ref.get(&node_ref) {
            return existing;
        }
        let title = name.filter(|name| !name.is_empty()).unwrap_or("Other").to_owned();
        let mut created = TreeNode::new(node_ref.clone(), TreeNodeKind::Series, title, TreeLaneId::Story);
        created.series = name.map(str::to_owned);
        created.own = marks.of(&node_ref);
        let id = self.register(created).expect("a free series ref");
        self.attach(story, id);
        id
    }

    /// Covering, rollup and depth.
    fn settle(&mut self, id: NodeId, depth: u32, cover: Option<&(String, QuestState)>) {
        let own = self.nodes[id].own;
        self.nodes[id].depth = depth;
        let mut own_cover = None;
        if let Some((cover_ref, cover_state)) = cover {
            self.nodes[id].covered_by = Some(cover_ref.clone());
            self.nodes[id].status = if *cover_state == QuestState::Skipped {
                TreeStatus::Skipped
            } else {
                TreeStatus::Done
            };
        } else if let Some(state) = own.filter(|state| finished(Some(*state))) {
            self.nodes[id].status = status_of(state);
            own_cover = Some((self.nodes[id].node_ref.clone(), state));
        }
        let child_cover = cover.or(own_cover.as_ref());
        let children = self.nodes[id].children.clone();
        let (node_ref, lane) = (self.nodes[id].node_ref.clone(), self.nodes[id].lane);
        for &child in &children {
            self.nodes[child].parent_ref = Some(node_ref.clone());
            self.nodes[child].lane = lane;
            self.settle(child, depth + 1, child_cover);
        }
        let checkable = self.nodes[id].checkable;
        if !children.is_empty() {
            self.nodes[id].counts = children.iter().fold(Counts::default(), |sum, &child| Counts {
                done: sum.done + self.nodes[child].counts.done,
                total: sum.total + self.nodes[child].counts.total,
            });
        } else if checkable {
            self.nodes[id].counts = Counts { done: 0, total: 1 };
        }
        if cover.is_none() && !finished(own) {
            self.nodes[id].status = if children.is_empty() {
                if self.nodes[id].derived() {
                    TreeStatus::Done
                } else if own == Some(QuestState::Partial) {
                    TreeStatus::Partial
                } else {
                    TreeStatus::Todo
                }
            } else if children.iter().all(|&child| self.nodes[child].status.finished()) {
                TreeStatus::Done
            } else if own == Some(QuestState::Partial)
                || children
                    .iter()
                    .any(|&child| self.nodes[child].status != TreeStatus::Todo)
            {
                TreeStatus::Partial
            } else {
                TreeStatus::Todo
            };
        }
        if children.is_empty() && checkable && self.nodes[id].status.finished() {
            self.nodes[id].counts = Counts { done: 1, total: 1 };
        }
    }
}

/// `buildGameTree`.
pub fn build_game_tree(input: &GameTreeInput) -> GameTree {
    let GameTreeInput {
        game_id, state, now, ..
    } = *input;
    let marks = MarkReader::new(&state.quest_marks, game_id);
    let no_renames = HashMap::new();
    let renamed = input.feed.map_or(&no_renames, |feed| &feed.renamed);
    let canonical_key = |key: Option<&str>| -> Option<String> {
        let key = key.filter(|key| !key.is_empty())?;
        let canonical = renamed.get(key).map_or(key, String::as_str);
        (!canonical.is_empty()).then(|| canonical.to_owned())
    };
    let resolve_ref = |node_ref: &str| -> String {
        match node_ref.strip_prefix("ev:") {
            Some(key) if !node_ref.starts_with("ev:id:") => {
                format!("ev:{}", canonical_key(Some(key)).unwrap_or_default())
            }
            _ => node_ref.to_owned(),
        }
    };
    let mut meta: HashMap<String, &TreeFeedMeta> = HashMap::new();
    for item in input.feed.map_or(&[][..], |feed| feed.events.as_slice()) {
        if let Some(key) = canonical_key(Some(&item.source_key)) {
            meta.insert(key, item);
        }
    }
    let mut b = Builder::default();
    let lanes: Vec<NodeId> = TREE_LANES
        .iter()
        .map(|&lane| {
            let node = TreeNode::new(
                format!("lane:{}", lane.as_str()),
                TreeNodeKind::Lane,
                lane.title().into(),
                lane,
            );
            b.register(node).expect("lane refs are unique")
        })
        .collect();
    let lane = |id: TreeLaneId| lanes[id.index()];

    // ── Story: series → quest → part ──
    let catalog = input.catalog;
    let catalog_by_id: HashMap<&str, &CatalogQuest> = catalog.iter().map(|quest| (quest.id.as_str(), quest)).collect();
    for quest in catalog {
        let mut quest_node = TreeNode::new(
            quest.id.clone(),
            TreeNodeKind::Quest,
            quest.title.clone(),
            TreeLaneId::Story,
        );
        quest_node.quest_id = Some(quest.id.clone());
        quest_node.own = marks.of(&quest.id);
        quest_node.series = quest.series.clone();
        quest_node.version = quest.version.clone();
        let Some(quest_id) = b.register(quest_node) else {
            continue;
        };
        let series = b.series_node(&marks, lane(TreeLaneId::Story), quest.series.as_deref());
        b.attach(series, quest_id);
        for part in &quest.parts {
            let node_ref = format!("{}|{}", quest.id, part.id);
            let mut part_node = TreeNode::new(
                node_ref.clone(),
                TreeNodeKind::Part,
                part.title.clone(),
                TreeLaneId::Story,
            );
            part_node.quest_id = Some(quest.id.clone());
            part_node.part_id = Some(part.id.clone());
            part_node.own = marks.of(&node_ref);
            if let Some(part_id) = b.register(part_node) {
                b.attach(quest_id, part_id);
            }
        }
    }

    // ── Events ──
    struct Timed {
        start: f64,
        name: String,
        node: NodeId,
        parent: Option<String>,
    }
    let mut active_now = Vec::new();
    let mut timed: Vec<Timed> = Vec::new();
    let mut families: IndexMap<String, Vec<(f64, f64, TreeNode)>> = IndexMap::new();
    let mut miliastra: Vec<NodeId> = Vec::new();
    let mut miliastra_touched = false;
    let is_genshin = input.preset_key == Some("genshin");
    let quest_done = |link: &QuestLink| -> bool {
        let Some(quest) = catalog_by_id.get(link.id.as_str()) else {
            return false;
        };
        if finished(marks.of(&series_ref(quest.series.as_deref()))) || finished(marks.of(&quest.id)) {
            return true;
        }
        match &link.part {
            Some(part) => finished(marks.of(&format!("{}|{}", quest.id, part))),
            None => quest
                .parts
                .iter()
                .all(|part| finished(marks.of(&format!("{}|{}", quest.id, part.id)))),
        }
    };
    for event in &state.events {
        if event.deleted || event.game_id != game_id {
            continue;
        }
        if matches!(
            event.kind,
            EventType::Banner | EventType::Maintenance | EventType::Livestream
        ) {
            continue;
        }
        let key = canonical_key(event.source_key.as_deref());
        let info = key.as_deref().and_then(|key| meta.get(key)).copied();
        let node_ref = event_ref(&event.id, key.as_deref());
        let live = event.start <= now && now < event.end;
        if info.is_some_and(|info| info.passive) {
            if live {
                active_now.push(TreePassiveItem {
                    node_ref,
                    event_id: event.id.clone(),
                    source_key: key,
                    title: event.name.clone(),
                    start: event.start,
                    end: event.end,
                });
            }
            continue;
        }
        let own = event_own(&state.quest_marks, event, key.as_deref());
        let mut event_node = TreeNode::new(node_ref, TreeNodeKind::Event, event.name.clone(), TreeLaneId::Events);
        event_node.own = own;
        event_node.event_id = Some(event.id.clone());
        event_node.source_key = key.clone();
        event_node.family = info.and_then(|info| non_empty(&info.family)).map(str::to_owned);
        event_node.flagship = info.is_some_and(|info| info.flagship);
        event_node.start = Some(event.start);
        event_node.end = Some(event.end);
        // Read-time only: any own mark wins, and a cleared one (an Undo) falls back to the quest again.
        if own.is_none()
            && let Some(link) = info.and_then(|info| info.quest.as_ref())
            && quest_done(link)
        {
            event_node.derived_from = Some(link_ref(link));
        }
        if is_genshin && event.category.as_deref() == Some("miliastra") {
            if own.is_some() {
                miliastra_touched = true;
            }
            if event.end > now
                && let Some(id) = b.register(event_node)
            {
                miliastra.push(id);
            }
            continue;
        }
        if event.kind == EventType::Cycle {
            let family = info
                .and_then(|info| info.family.clone())
                .unwrap_or_else(|| format!("cycle:{}", &series_ref(Some(&event.name))[4..]));
            event_node.family = Some(family.clone());
            families
                .entry(family)
                .or_default()
                .push((event.start, event.end, event_node));
            continue;
        }
        if event.end <= now {
            continue;
        }
        if let Some(id) = b.register(event_node) {
            timed.push(Timed {
                start: event.start,
                name: event.name.clone(),
                node: id,
                parent: info
                    .and_then(|info| non_empty(&info.parent))
                    .and_then(|parent| canonical_key(Some(parent))),
            });
        }
    }
    timed.sort_by(|a, b_| {
        b.nodes[b_.node]
            .flagship
            .cmp(&b.nodes[a.node].flagship)
            .then_with(|| a.start.partial_cmp(&b_.start).unwrap_or(Ordering::Equal))
            .then_with(|| collate(&a.name, &b_.name))
    });
    let by_source: HashMap<String, NodeId> = timed
        .iter()
        .filter_map(|item| b.nodes[item.node].source_key.clone().map(|key| (key, item.node)))
        .collect();
    for item in &timed {
        let parent = item.parent.as_ref().and_then(|parent| by_source.get(parent)).copied();
        let parent = parent
            .filter(|&parent| parent != item.node)
            .unwrap_or(lane(TreeLaneId::Events));
        b.attach(parent, item.node);
    }
    // One leaf per recurring family: the cycle running now, else the next one.
    let mut endgame: Vec<NodeId> = Vec::new();
    for list in families.into_values() {
        let running = list.iter().position(|(start, end, _)| *start <= now && now < *end);
        let next = || {
            list.iter()
                .enumerate()
                .filter(|(_, (start, _, _))| *start > now)
                .min_by(|a, b_| a.1.0.partial_cmp(&b_.1.0).unwrap_or(Ordering::Equal))
                .map(|(index, _)| index)
        };
        let Some(current) = running.or_else(next) else {
            continue;
        };
        let node = list.into_iter().nth(current).expect("an index of the list").2;
        if let Some(id) = b.register(node) {
            endgame.push(id);
        }
    }
    endgame.sort_by(|&a, &b_| {
        let (a, b_) = (&b.nodes[a], &b.nodes[b_]);
        let (end_a, end_b) = (a.end.unwrap_or(0.0), b_.end.unwrap_or(0.0));
        end_a
            .partial_cmp(&end_b)
            .unwrap_or(Ordering::Equal)
            .then_with(|| collate(&a.title, &b_.title))
    });
    for id in endgame {
        b.attach(lane(TreeLaneId::Endgame), id);
    }
    let show_miliastra = is_genshin && (input.show_miliastra || miliastra_touched);
    for id in miliastra {
        if show_miliastra {
            b.attach(lane(TreeLaneId::Miliastra), id);
        } else {
            let node_ref = b.nodes[id].node_ref.clone();
            b.by_ref.remove(&node_ref);
        }
    }

    // ── Custom quests: under their parent, a series of the story lane, or Loose ends ──
    let mut custom_nodes: IndexMap<String, (&CustomQuest, NodeId)> = IndexMap::new();
    for quest in state
        .custom_quests
        .iter()
        .filter(|quest| !quest.deleted && quest.game_id == game_id)
    {
        let node_ref = format!("my:{}", quest.id);
        let group = quest.node_kind == Some(CustomNodeKind::Group);
        let kind = if group {
            TreeNodeKind::Group
        } else {
            TreeNodeKind::Custom
        };
        let mut custom_node = TreeNode::new(node_ref.clone(), kind, quest.title.clone(), TreeLaneId::Story);
        custom_node.quest_id = Some(node_ref.clone());
        custom_node.own = marks.of(&node_ref);
        custom_node.series = non_empty(&quest.series).map(str::to_owned);
        let Some(custom_id) = b.register(custom_node) else {
            continue;
        };
        if !group {
            for part in quest.parts.iter().flatten() {
                let part_ref = format!("{node_ref}|{}", part.id);
                let mut part_node = TreeNode::new(
                    part_ref.clone(),
                    TreeNodeKind::Part,
                    part.title.clone(),
                    TreeLaneId::Story,
                );
                part_node.quest_id = Some(node_ref.clone());
                part_node.part_id = Some(part.id.clone());
                part_node.own = marks.of(&part_ref);
                if let Some(part_id) = b.register(part_node) {
                    b.attach(custom_id, part_id);
                }
            }
        }
        custom_nodes.insert(node_ref, (quest, custom_id));
    }
    // Whether `from`'s chain of custom parents leads back to `target` (a cycle).
    let reaches = |from: &str, target: &str| -> bool {
        let mut seen = HashSet::new();
        let mut at = Some(from.to_owned());
        while let Some(current) = at {
            let Some((quest, _)) = custom_nodes.get(&current) else {
                break;
            };
            if seen.contains(&current) {
                break;
            }
            if current == target {
                return true;
            }
            at = non_empty(&quest.parent_ref).map(resolve_ref);
            seen.insert(current);
        }
        false
    };
    let mut loose_ends: Vec<NodeId> = Vec::new();
    for (node_ref, (quest, custom_id)) in &custom_nodes {
        match non_empty(&quest.parent_ref) {
            Some(parent_ref) => {
                let parent_ref = resolve_ref(parent_ref);
                match b.by_ref.get(&parent_ref).copied() {
                    Some(parent) if b.nodes[parent].kind != TreeNodeKind::Lane && !reaches(&parent_ref, node_ref) => {
                        b.attach(parent, *custom_id);
                    }
                    _ => loose_ends.push(*custom_id),
                }
            }
            None => {
                let series = quest.series.as_deref().unwrap_or("My quests");
                let series = b.series_node(&marks, lane(TreeLaneId::Story), Some(series));
                b.attach(series, *custom_id);
            }
        }
    }

    // ── Notes ──
    let mut unattached_notes: Vec<Note> = Vec::new();
    for note in &state.notes {
        if note.deleted || note.game_id.as_deref() != Some(game_id) {
            continue;
        }
        let target = non_empty(&note.attach_ref)
            .and_then(|attach| b.by_ref.get(&resolve_ref(attach)))
            .copied()
            .filter(|&target| b.nodes[target].kind != TreeNodeKind::Lane);
        match target {
            Some(target) => b.nodes[target].notes.push(note.clone()),
            None => unattached_notes.push(note.clone()),
        }
    }

    // ── Covering, rollup and depth ──
    let lane_list: Vec<NodeId> = TREE_LANES
        .iter()
        .filter(|&&id| id != TreeLaneId::Miliastra || show_miliastra)
        .map(|&id| lane(id))
        .collect();
    if !show_miliastra {
        b.by_ref.remove("lane:miliastra");
    }
    for &id in &lane_list {
        b.settle(id, 0, None);
    }
    for &loose in &loose_ends {
        b.nodes[loose].parent_ref = None;
        b.settle(loose, 1, None);
    }

    // ── Locks: a catalog quest whose prerequisites are unfinished ──
    for quest in catalog {
        let Some(id) = b.by_ref.get(&quest.id).copied() else {
            continue;
        };
        if b.nodes[id].kind != TreeNodeKind::Quest {
            continue;
        }
        let requires: Vec<String> = quest
            .requires
            .iter()
            .filter(|id| catalog_by_id.contains_key(id.as_str()) && **id != quest.id)
            .cloned()
            .collect();
        if requires.is_empty() {
            continue;
        }
        b.nodes[id].requires = Some(requires.clone());
        if b.nodes[id].status.finished() || b.nodes[id].covered_by.is_some() {
            continue;
        }
        let locked_by: Vec<TreeLink> = requires
            .iter()
            .filter_map(|required| b.by_ref.get(required))
            .map(|&required| &b.nodes[required])
            .filter(|required| !required.status.finished())
            .map(|required| TreeLink {
                node_ref: required.node_ref.clone(),
                title: required.title.clone(),
            })
            .collect();
        if !locked_by.is_empty() {
            b.nodes[id].locked_by = Some(locked_by);
        }
    }

    // ── Related: a feed event and the quest it links to, both ways ──
    for event in &state.events {
        if event.deleted || event.game_id != game_id {
            continue;
        }
        let key = canonical_key(event.source_key.as_deref());
        let Some(link) = key
            .as_deref()
            .and_then(|key| meta.get(key))
            .and_then(|info| info.quest.as_ref())
        else {
            continue;
        };
        let event_node = b.by_ref.get(&event_ref(&event.id, key.as_deref())).copied();
        let quest_node = b.by_ref.get(&link_ref(link)).copied();
        let (Some(event_node), Some(quest_node)) = (event_node, quest_node) else {
            continue;
        };
        if b.nodes[event_node].event_id.as_deref() != Some(event.id.as_str()) {
            continue;
        }
        let mut add = |from: NodeId, to: NodeId, kind: RelatedKind| {
            let (to_ref, to_title) = (b.nodes[to].node_ref.clone(), b.nodes[to].title.clone());
            let list = b.nodes[from].related.get_or_insert_with(Vec::new);
            if !list.iter().any(|item| item.node_ref == to_ref) {
                list.push(TreeRelated {
                    node_ref: to_ref,
                    title: to_title,
                    kind,
                });
            }
        };
        add(event_node, quest_node, RelatedKind::Quest);
        add(quest_node, event_node, RelatedKind::Event);
    }

    // ── Provenance: when and where each node's own mark was written ──
    let mut row_by_id: HashMap<&str, &QuestMark> = HashMap::new();
    for mark in &state.quest_marks {
        if mark.game_id == game_id && !mark.deleted {
            row_by_id.insert(mark.id.as_str(), mark);
        }
    }
    let event_by_id: HashMap<&str, &EventRow> = state.events.iter().map(|event| (event.id.as_str(), event)).collect();
    let ids: Vec<NodeId> = b.by_ref.values().copied().collect();
    for id in ids {
        let item = &b.nodes[id];
        if item.kind == TreeNodeKind::Lane {
            continue;
        }
        let row = match (&item.kind, &item.event_id) {
            (TreeNodeKind::Event, Some(event_id)) => event_by_id
                .get(event_id.as_str())
                .and_then(|event| {
                    let source_key = item.source_key.as_deref().or(event.source_key.as_deref());
                    event_mark(&state.quest_marks, &event.game_id, &event.id, source_key)
                })
                .filter(|mark| !mark.deleted),
            _ => mark_target(&item.node_ref).and_then(|target| {
                let mark_id = quest_mark_id(game_id, &target.quest_id, target.part_id.as_deref());
                row_by_id.get(mark_id.as_str()).copied()
            }),
        };
        let Some(row) = row else {
            continue;
        };
        let marked_at = row.hlc.as_ref().map_or(row.updated_at, |hlc| hlc.wall as f64);
        let device = row
            .hlc
            .as_ref()
            .map(|hlc| hlc.device.clone())
            .or_else(|| row.device_id.clone());
        let item = &mut b.nodes[id];
        item.marked_at = Some(marked_at);
        if let Some(device) = device.filter(|device| !device.is_empty() && device != UNKNOWN_DEVICE) {
            item.marked_device = Some(device);
        }
    }

    let summary = TreeSummary {
        lanes: TREE_LANES.map(|id| b.nodes[lane(id)].counts),
        active_now: active_now.len(),
        loose_ends: loose_ends.len(),
        unattached_notes: unattached_notes.len(),
    };
    GameTree {
        game_id: game_id.to_owned(),
        nodes: b.nodes,
        lanes: lane_list,
        active_now,
        loose_ends,
        unattached_notes,
        by_ref: b.by_ref,
        latest_version: latest_catalog_version(catalog),
        summary,
    }
}

// ── Visible rows ──────────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq)]
pub struct VisibleTreeRow {
    pub node_ref: String,
    pub title: String,
    pub kind: TreeNodeKind,
    pub lane: TreeLaneId,
    /// Depth in the tree (0 = lane).
    pub depth: u32,
    /// Indent level to draw, capped at `max_indent` below the current root.
    pub indent: u32,
    pub has_children: bool,
    pub expanded: bool,
    pub status: TreeStatus,
    pub checkable: bool,
    pub counts: Counts,
    pub covered_by: Option<String>,
    pub derived: bool,
    pub note_count: usize,
    /// The row's own title matched the search.
    pub matched: bool,
    pub requires: Option<Vec<String>>,
    pub locked_by: Option<Vec<TreeLink>>,
    pub related: Option<Vec<TreeRelated>>,
    pub marked_at: Option<f64>,
    pub marked_device: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TreeBreadcrumb {
    pub node_ref: String,
    pub title: String,
}

pub struct FlattenOptions<'a> {
    pub expanded: &'a HashSet<String>,
    /// Show this node's children as the roots (Notion-style zoom-in).
    pub zoom_ref: Option<&'a str>,
    pub hide_done: bool,
    pub search: Option<&'a str>,
    /// One lane only; None for all.
    pub lane: Option<TreeLaneId>,
    /// Indent levels drawn below the root; deeper rows keep the last level.
    pub max_indent: u32,
    /// "New this patch": events running now and quests of the catalog's latest version, with their branches.
    pub new_only: bool,
    /// The clock `new_only` reads; defaults to now.
    pub now: Option<f64>,
    /// Keep only branches where at least one node (or an ancestor of it) satisfies this predicate.
    pub only: Option<&'a dyn Fn(&TreeNode) -> bool>,
}

impl<'a> FlattenOptions<'a> {
    pub fn new(expanded: &'a HashSet<String>) -> FlattenOptions<'a> {
        FlattenOptions {
            expanded,
            zoom_ref: None,
            hide_done: false,
            search: None,
            lane: None,
            max_indent: 2,
            new_only: false,
            now: None,
            only: None,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct FlatTree {
    pub rows: Vec<VisibleTreeRow>,
    pub breadcrumbs: Vec<TreeBreadcrumb>,
}

/// Nodes a predicate keeps (with everything under them and the branches above),
/// and the ones kept only because they lead to a match.
struct Branch {
    keep: HashSet<NodeId>,
    leads_to: HashSet<NodeId>,
}

impl Branch {
    fn mark(tree: &GameTree, roots: &[NodeId], predicate: &dyn Fn(&TreeNode) -> bool) -> Branch {
        fn visit(
            tree: &GameTree,
            id: NodeId,
            inherited: bool,
            predicate: &dyn Fn(&TreeNode) -> bool,
            out: &mut Branch,
        ) -> bool {
            let own = inherited || predicate(&tree.nodes[id]);
            let mut hit = own;
            for &child in &tree.nodes[id].children {
                if visit(tree, child, own, predicate, out) {
                    hit = true;
                }
            }
            if hit {
                out.keep.insert(id);
                if !own {
                    out.leads_to.insert(id);
                }
            }
            hit
        }
        let mut out = Branch {
            keep: HashSet::new(),
            leads_to: HashSet::new(),
        };
        for &root in roots {
            visit(tree, root, false, predicate, &mut out);
        }
        out
    }
}

struct Flatten<'t> {
    tree: &'t GameTree,
    expanded: &'t HashSet<String>,
    hide_done: bool,
    needle: String,
    /// Nodes with a search match at or below them, so their branch opens.
    matched: HashSet<NodeId>,
    /// Nodes whose own title matched.
    own: HashSet<NodeId>,
    fresh: Option<Branch>,
    only: Option<Branch>,
    base_depth: i64,
    max_indent: u32,
    rows: Vec<VisibleTreeRow>,
}

impl Flatten<'_> {
    fn hidden(&self, id: NodeId) -> bool {
        self.hide_done && self.tree.nodes[id].status.finished()
    }

    fn scan(&mut self, id: NodeId) -> bool {
        let item = &self.tree.nodes[id];
        if self.hidden(id) && item.kind != TreeNodeKind::Lane {
            return false;
        }
        let mut hit = fold(&item.title).contains(&self.needle);
        if hit {
            self.own.insert(id);
        }
        for &child in &item.children {
            if self.scan(child) {
                hit = true;
            }
        }
        if hit {
            self.matched.insert(id);
        }
        hit
    }

    fn kept(&self, id: NodeId) -> bool {
        (self.needle.is_empty() || self.matched.contains(&id))
            && self.fresh.as_ref().is_none_or(|fresh| fresh.keep.contains(&id))
            && self.only.as_ref().is_none_or(|only| only.keep.contains(&id))
    }

    fn visit(&mut self, id: NodeId) {
        let tree = self.tree;
        let item = &tree.nodes[id];
        let is_lane = item.kind == TreeNodeKind::Lane;
        if (!is_lane && self.hidden(id)) || !self.kept(id) {
            return;
        }
        let leads_to = |branch: &Option<Branch>| branch.as_ref().is_some_and(|branch| branch.leads_to.contains(&id));
        let expanded = is_lane
            || if self.needle.is_empty() {
                self.expanded.contains(&item.node_ref)
            } else {
                item.children.iter().any(|child| self.matched.contains(child))
            }
            || leads_to(&self.fresh)
            || leads_to(&self.only);
        if is_lane
            && !item
                .children
                .iter()
                .any(|&child| !self.hidden(child) && self.kept(child))
        {
            return;
        }
        let indent = (i64::from(item.depth) - self.base_depth)
            .max(0)
            .min(i64::from(self.max_indent));
        self.rows.push(VisibleTreeRow {
            node_ref: item.node_ref.clone(),
            title: item.title.clone(),
            kind: item.kind,
            lane: item.lane,
            depth: item.depth,
            indent: indent as u32,
            has_children: !item.children.is_empty(),
            expanded: expanded && !item.children.is_empty(),
            status: item.status,
            checkable: item.checkable,
            counts: item.counts,
            covered_by: item.covered_by.clone(),
            derived: item.derived(),
            note_count: item.notes.len(),
            matched: !self.needle.is_empty() && self.own.contains(&id),
            requires: item.requires.clone(),
            locked_by: item.locked_by.clone(),
            related: item.related.clone(),
            marked_at: item.marked_at,
            marked_device: item.marked_device.clone().filter(|device| !device.is_empty()),
        });
        if expanded {
            for &child in &item.children {
                self.visit(child);
            }
        }
    }
}

/// Epoch milliseconds now (`Date.now()`).
fn now_ms() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0.0, |elapsed| elapsed.as_millis() as f64)
}

/// `flattenVisibleTree`: the rows to draw, in order. Lanes are section headers
/// and always open; any other node shows its children when its ref is in
/// `expanded`, or when a search match sits below it.
pub fn flatten_visible_tree(tree: &GameTree, options: &FlattenOptions) -> FlatTree {
    let zoom = options
        .zoom_ref
        .filter(|zoom| !zoom.is_empty())
        .and_then(|zoom| tree.by_ref.get(zoom))
        .copied();
    let mut breadcrumbs = Vec::new();
    let mut seen = HashSet::new();
    let mut at = zoom;
    // A cycle of custom parents is unreachable, but its parent refs still loop.
    while let Some(id) = at.filter(|id| seen.insert(*id)) {
        breadcrumbs.push(TreeBreadcrumb {
            node_ref: tree.nodes[id].node_ref.clone(),
            title: tree.nodes[id].title.clone(),
        });
        at = tree.parent_of(id);
    }
    breadcrumbs.reverse();
    let roots: Vec<NodeId> = match (zoom, options.lane) {
        (Some(zoom), _) => tree.nodes[zoom].children.clone(),
        (None, None) => tree.lanes.clone(),
        (None, Some(lane)) => tree
            .lanes
            .iter()
            .find(|&&id| tree.nodes[id].lane == lane)
            .map(|&id| tree.nodes[id].children.clone())
            .unwrap_or_default(),
    };
    let base_depth = match (zoom, options.lane) {
        (Some(zoom), _) => i64::from(tree.nodes[zoom].depth) + 1,
        (None, None) => 0,
        (None, Some(_)) => 1,
    };
    let at = options.now.unwrap_or_else(now_ms);
    let fresh = options.new_only.then(|| {
        Branch::mark(tree, &roots, &|item: &TreeNode| {
            let running = item.kind == TreeNodeKind::Event
                && matches!((item.start, item.end), (Some(start), Some(end)) if start <= at && at < end);
            let latest = item.kind == TreeNodeKind::Quest
                && tree.latest_version.is_some()
                && item.version == tree.latest_version;
            running || latest
        })
    });
    let only = options.only.map(|predicate| Branch::mark(tree, &roots, predicate));
    let mut flatten = Flatten {
        tree,
        expanded: options.expanded,
        hide_done: options.hide_done,
        needle: fold(js_trim(options.search.unwrap_or(""))),
        matched: HashSet::new(),
        own: HashSet::new(),
        fresh,
        only,
        base_depth,
        max_indent: options.max_indent,
        rows: Vec::new(),
    };
    if !flatten.needle.is_empty() {
        for &root in &roots {
            flatten.scan(root);
        }
    }
    for &root in &roots {
        flatten.visit(root);
    }
    FlatTree {
        rows: flatten.rows,
        breadcrumbs,
    }
}

// ── Ticks ─────────────────────────────────────────────────────────────────

/// The most siblings one untick under a covering mark may write.
pub const MAX_FAN_OUT: usize = 200;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct NodeTickPlan {
    pub action: Option<AppAction>,
    /// Siblings that get their own mark (N − 1); 0 for a plain tick.
    pub fan_out_count: usize,
    pub requires_confirm: bool,
    pub toast_text: Option<String>,
}

/// `planNodeTick`: the action that sets one node to `next_state`.
///
/// Ticking a parent writes one covering mark, and its children keep their own
/// marks for when it is unticked. Unticking (or changing) a node that a parent
/// covers clears the covering marks above it and gives each sibling along the
/// way the covered state as its own mark, as one `track.markMany`, so the rest
/// stays done. Past [`BULK_CONFIRM_THRESHOLD`] siblings the UI asks first; past
/// [`MAX_FAN_OUT`] the plan refuses.
pub fn plan_node_tick(
    tree: &GameTree,
    marks: &[QuestMark],
    game_id: &str,
    node_ref: &str,
    next_state: Option<QuestState>,
) -> NodeTickPlan {
    let Some(target_id) = tree.by_ref.get(node_ref).copied() else {
        return NodeTickPlan::default();
    };
    let target = &tree.nodes[target_id];
    if !target.checkable {
        return NodeTickPlan::default();
    }
    let live = MarkReader::new(marks, game_id);
    // Events read their progress from the tree (it includes legacy rows); other nodes from the latest marks.
    let own_of = |item: &TreeNode| {
        if item.kind == TreeNodeKind::Event {
            item.own
        } else {
            live.of(&item.node_ref)
        }
    };
    if let Some(root_id) = target
        .covered_by
        .as_deref()
        .and_then(|cover| tree.by_ref.get(cover))
        .copied()
    {
        let root = &tree.nodes[root_id];
        let cover = own_of(root);
        if let Some(cover) = cover.filter(|cover| finished(Some(*cover)) && Some(*cover) != next_state) {
            let mut path = Vec::new();
            let mut at = Some(target_id);
            while let Some(id) = at.filter(|&id| id != root_id && path.len() <= tree.nodes.len()) {
                path.push(id);
                at = tree.parent_of(id);
            }
            path.push(root_id);
            path.reverse();
            let mut changes = Vec::new();
            let mut siblings = 0;
            for pair in path.windows(2) {
                let (at, next) = (&tree.nodes[pair[0]], pair[1]);
                if finished(own_of(at)) {
                    changes.push(MarkChange {
                        node_ref: at.node_ref.clone(),
                        state: None,
                    });
                }
                for &child in &at.children {
                    let child_node = &tree.nodes[child];
                    if child == next || !child_node.checkable {
                        continue;
                    }
                    siblings += 1;
                    if own_of(child_node) != Some(cover) {
                        changes.push(MarkChange {
                            node_ref: child_node.node_ref.clone(),
                            state: Some(cover),
                        });
                    }
                }
            }
            if own_of(target) != next_state {
                changes.push(MarkChange {
                    node_ref: target.node_ref.clone(),
                    state: next_state,
                });
            }
            if siblings > MAX_FAN_OUT {
                return NodeTickPlan {
                    action: None,
                    fan_out_count: siblings,
                    requires_confirm: false,
                    toast_text: Some(format!(
                        "{} covers {siblings} items. Untick it, then tick the ones you finished.",
                        root.title
                    )),
                };
            }
            let kept = if cover == QuestState::Skipped {
                "skipped"
            } else {
                "done"
            };
            return NodeTickPlan {
                action: Some(AppAction::TrackMarkMany {
                    game_id: game_id.to_owned(),
                    marks: changes,
                }),
                fan_out_count: siblings,
                requires_confirm: siblings > BULK_CONFIRM_THRESHOLD,
                toast_text: Some(format!("{} reopened · {siblings} kept {kept}", root.title)),
            };
        }
    }
    if let Some(derived_from) = target.derived_from.as_deref()
        && target.own.is_none()
        && next_state.is_none()
    {
        let via = tree.get(derived_from).map_or(derived_from, |via| via.title.as_str());
        return NodeTickPlan {
            toast_text: Some(format!("Done via {via}")),
            ..NodeTickPlan::default()
        };
    }
    if own_of(target) == next_state {
        return NodeTickPlan::default();
    }
    NodeTickPlan {
        action: Some(AppAction::TrackMark {
            game_id: game_id.to_owned(),
            node_ref: target.node_ref.clone(),
            state: next_state,
        }),
        ..NodeTickPlan::default()
    }
}

// ── Today: next story leaves ──────────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StoryReason {
    Chain,
    Deadline,
    Pinned,
}

#[derive(Debug, Clone, PartialEq)]
pub struct StoryLeaf {
    /// `questId|partId`.
    pub node_ref: String,
    pub quest_id: String,
    pub part_id: String,
    pub title: String,
    pub quest_title: String,
    pub series: Option<String>,
    pub reason: StoryReason,
    /// The linked feed event's end, for a deadline leaf.
    pub deadline: Option<f64>,
    /// Tier A missable achievements linked to the quest, from the link index; None when none.
    pub missable_count: Option<u32>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ActiveFeedLink {
    pub source_key: String,
    pub quest: QuestLink,
    pub start: Option<f64>,
    pub end: f64,
}

#[derive(Default)]
pub struct StoryLeafOptions<'a> {
    pub now: Option<f64>,
    pub active_feed_events: &'a [ActiveFeedLink],
    pub pinned_refs: &'a [String],
    /// The game's link index, for each leaf's Tier A missable count.
    pub link_index: Option<&'a LinkIndex>,
}

/// `nextUnlockedStoryLeaves`: what Today pulls from the story lane. At most one
/// next unlocked part per `requires`-chained line of main quests (Archon,
/// Trailblaze, Phaethon, Rover), plus parts linked to a timed feed event running
/// now and parts the player pinned. Unchained pools (Agent Trust, Hollow Deep
/// Dive, Companion Stories, world-quest regions) never enter otherwise.
pub fn next_unlocked_story_leaves(
    catalog: &[CatalogQuest],
    marks: &[QuestMark],
    game_id: &str,
    options: &StoryLeafOptions,
) -> Vec<StoryLeaf> {
    let reader = MarkReader::new(marks, game_id);
    let by_id: HashMap<&str, &CatalogQuest> = catalog.iter().map(|quest| (quest.id.as_str(), quest)).collect();
    let covered = |quest: &CatalogQuest| {
        finished(reader.of(&series_ref(quest.series.as_deref()))) || finished(reader.of(&quest.id))
    };
    let part_done =
        |quest: &CatalogQuest, part_id: &str| covered(quest) || finished(reader.of(&format!("{}|{part_id}", quest.id)));
    let quest_done = |quest: &CatalogQuest| covered(quest) || quest.parts.iter().all(|part| part_done(quest, &part.id));
    let leaf = |quest: &CatalogQuest, part_id: Option<&str>, reason: StoryReason| -> Option<StoryLeaf> {
        let part = match part_id {
            Some(part_id) => quest.parts.iter().find(|part| part.id == part_id),
            None => quest.parts.iter().find(|part| !part_done(quest, &part.id)),
        }?;
        if part_done(quest, &part.id) {
            return None;
        }
        let missables = options
            .link_index
            .and_then(|index| index.q.get(&quest.id))
            .map_or(0, |counts| counts[1]);
        Some(StoryLeaf {
            node_ref: format!("{}|{}", quest.id, part.id),
            quest_id: quest.id.clone(),
            part_id: part.id.clone(),
            title: part.title.clone(),
            quest_title: quest.title.clone(),
            series: quest.series.clone(),
            reason,
            deadline: None,
            missable_count: (missables > 0).then_some(missables),
        })
    };

    // Lines: connected groups of main quests linked by `requires`. A main quest
    // linked to no other is not a line (HSR's one-off Trailblaze missions).
    let mains: Vec<&CatalogQuest> = catalog.iter().filter(|quest| quest.kind == QuestKind::Main).collect();
    let mut root: HashMap<&str, &str> = mains
        .iter()
        .map(|quest| (quest.id.as_str(), quest.id.as_str()))
        .collect();
    fn find<'q>(root: &HashMap<&'q str, &'q str>, id: &'q str) -> &'q str {
        let mut at = id;
        while root[at] != at {
            at = root[at];
        }
        at
    }
    for quest in &mains {
        for required in &quest.requires {
            if root.contains_key(required.as_str()) {
                let (from, to) = (find(&root, &quest.id), find(&root, required));
                root.insert(from, to);
            }
        }
    }
    let mut lines: IndexMap<&str, Vec<&CatalogQuest>> = IndexMap::new();
    for quest in &mains {
        lines.entry(find(&root, &quest.id)).or_default().push(quest);
    }
    let mut out: Vec<StoryLeaf> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    let mut push = |item: Option<StoryLeaf>, deadline: Option<f64>| {
        let Some(mut item) = item else {
            return;
        };
        if !seen.insert(item.node_ref.clone()) {
            return;
        }
        item.deadline = deadline;
        out.push(item);
    };
    for line in lines.values() {
        if line.len() < 2 {
            continue;
        }
        let Some(next) = line.iter().find(|quest| !quest_done(quest)) else {
            continue;
        };
        let unlocked = next
            .requires
            .iter()
            .all(|id| by_id.get(id.as_str()).is_none_or(|required| quest_done(required)));
        if unlocked {
            push(leaf(next, None, StoryReason::Chain), None);
        }
    }
    for link in options.active_feed_events {
        if let Some(now) = options.now
            && (link.start.unwrap_or(f64::NEG_INFINITY) > now || link.end <= now)
        {
            continue;
        }
        if let Some(quest) = by_id.get(link.quest.id.as_str()) {
            push(
                leaf(quest, link.quest.part.as_deref(), StoryReason::Deadline),
                Some(link.end),
            );
        }
    }
    for pinned in options.pinned_refs {
        let mut pieces = pinned.split('|');
        let quest_id = pieces.next().filter(|id| !id.is_empty());
        let part_id = pieces.next();
        if let Some(quest) = quest_id.and_then(|id| by_id.get(id)) {
            push(leaf(quest, part_id, StoryReason::Pinned), None);
        }
    }
    out
}

// ── Bulk catch-up ─────────────────────────────────────────────────────────

/// One quest-level done mark per quest, as one `track.markMany`; None when there is nothing to mark.
fn mark_quests_done<'q>(game_id: &str, ids: impl Iterator<Item = &'q str>) -> Option<AppAction> {
    let marks: Vec<MarkChange> = ids
        .map(|id| MarkChange {
            node_ref: id.to_owned(),
            state: Some(QuestState::Done),
        })
        .collect();
    (!marks.is_empty()).then(|| AppAction::TrackMarkMany {
        game_id: game_id.to_owned(),
        marks,
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatchUpQuest {
    pub id: String,
    pub title: String,
    pub version: Option<String>,
}

impl CatchUpQuest {
    fn of(quest: &CatalogQuest) -> CatchUpQuest {
        CatchUpQuest {
            id: quest.id.clone(),
            title: quest.title.clone(),
            version: quest.version.clone(),
        }
    }
}

/// Quests to mark done and the action that marks them.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CatchUpPlan {
    pub quests: Vec<CatchUpQuest>,
    pub action: Option<AppAction>,
}

impl CatchUpPlan {
    fn of(game_id: &str, quests: Vec<CatchUpQuest>) -> CatchUpPlan {
        let action = mark_quests_done(game_id, quests.iter().map(|quest| quest.id.as_str()));
        CatchUpPlan { quests, action }
    }
}

/// `planRequiresClosure`: everything a quest needs before it, followed through
/// `requires` to the start of its line (cycle-safe), that is not finished yet,
/// in catalog order. `include_self` adds the quest itself when it is unfinished.
pub fn plan_requires_closure(
    catalog: &[CatalogQuest],
    marks: &[QuestMark],
    game_id: &str,
    quest_id: &str,
    include_self: bool,
) -> CatchUpPlan {
    let by_id: HashMap<&str, &CatalogQuest> = catalog.iter().map(|quest| (quest.id.as_str(), quest)).collect();
    let Some(start) = by_id.get(quest_id) else {
        return CatchUpPlan::default();
    };
    let reader = MarkReader::new(marks, game_id);
    let mut seen: HashSet<&str> = HashSet::from([quest_id]);
    let mut stack: Vec<&str> = start.requires.iter().map(String::as_str).collect();
    while let Some(id) = stack.pop() {
        if !seen.insert(id) {
            continue;
        }
        if let Some(quest) = by_id.get(id) {
            stack.extend(quest.requires.iter().map(String::as_str));
        }
    }
    if !include_self {
        seen.remove(quest_id);
    }
    let missing = catalog
        .iter()
        .filter(|quest| seen.contains(quest.id.as_str()) && !reader.quest_finished(quest))
        .map(CatchUpQuest::of)
        .collect();
    CatchUpPlan::of(game_id, missing)
}

/// `planCatchUpBeforeVersion`: every unfinished quest of a numeric version
/// older than `version`, one quest-level mark each. Quests without a version
/// are never guessed at.
pub fn plan_catch_up_before_version(
    catalog: &[CatalogQuest],
    marks: &[QuestMark],
    game_id: &str,
    version: &str,
) -> CatchUpPlan {
    if !is_numeric_version(js_trim(version)) {
        return CatchUpPlan::default();
    }
    let reader = MarkReader::new(marks, game_id);
    let quests = catalog
        .iter()
        .filter(|quest| {
            quest.version.as_deref().is_some_and(|own| {
                is_numeric_version(js_trim(own)) && compare_versions(Some(own), Some(version)) == Ordering::Less
            }) && !reader.quest_finished(quest)
        })
        .map(CatchUpQuest::of)
        .collect();
    CatchUpPlan::of(game_id, quests)
}

/// `planCatchUpByGroup`: every unfinished quest of one series or region (both,
/// when both are given), one quest-level mark each. No filter matches nothing.
pub fn plan_catch_up_by_group(
    catalog: &[CatalogQuest],
    marks: &[QuestMark],
    game_id: &str,
    series: Option<&str>,
    region: Option<&str>,
) -> CatchUpPlan {
    let series = series.filter(|series| !series.is_empty());
    let region = region.filter(|region| !region.is_empty());
    if series.is_none() && region.is_none() {
        return CatchUpPlan::default();
    }
    let reader = MarkReader::new(marks, game_id);
    let quests = catalog
        .iter()
        .filter(|quest| {
            series.is_none_or(|series| quest.series.as_deref() == Some(series))
                && region.is_none_or(|region| quest.region.as_deref() == Some(region))
                && !reader.quest_finished(quest)
        })
        .map(CatchUpQuest::of)
        .collect();
    CatchUpPlan::of(game_id, quests)
}

/// `catalogVersions`: the catalog's numeric versions, oldest first, once each.
pub fn catalog_versions(catalog: &[CatalogQuest]) -> Vec<String> {
    let mut versions: Vec<String> = Vec::new();
    for quest in catalog {
        if let Some(version) = quest.version.as_deref().map(js_trim)
            && is_numeric_version(version)
            && !versions.iter().any(|seen| seen == version)
        {
            versions.push(version.to_owned());
        }
    }
    versions.sort_by(|a, b| compare_versions(Some(a), Some(b)));
    versions
}

/// `catalogRegions`: the catalog's regions, alphabetically, once each.
pub fn catalog_regions(catalog: &[CatalogQuest]) -> Vec<String> {
    let mut regions: Vec<String> = Vec::new();
    for quest in catalog {
        if let Some(region) = quest.region.as_deref()
            && !js_trim(region).is_empty()
            && !regions.iter().any(|seen| seen == region)
        {
            regions.push(region.to_owned());
        }
    }
    regions.sort_by(|a, b| collate(a, b));
    regions
}

/// `catalogSeries`: the catalog's series, in catalog order, once each.
pub fn catalog_series(catalog: &[CatalogQuest]) -> Vec<String> {
    let mut series: Vec<String> = Vec::new();
    for quest in catalog {
        if let Some(name) = quest.series.as_deref()
            && !js_trim(name).is_empty()
            && !series.iter().any(|seen| seen == name)
        {
            series.push(name.to_owned());
        }
    }
    series
}

/// `storyHasAnyMark`: whether the player has any live mark on the game's story
/// (a catalog series, quest or part).
pub fn story_has_any_mark(catalog: &[CatalogQuest], marks: &[QuestMark], game_id: &str) -> bool {
    let mut ids: HashSet<String> = HashSet::new();
    for quest in catalog {
        ids.insert(quest.id.clone());
        ids.insert(series_ref(quest.series.as_deref()));
    }
    marks
        .iter()
        .any(|mark| !mark.deleted && mark.game_id == game_id && ids.contains(&mark.quest_id))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::actions::{ActionContext, Via, apply_action};
    use crate::fixtures::{event as make_event, state as make_state, utc, with};
    use memoria_catalogs::quests::quest_catalog;
    use serde_json::{Value, json};
    use std::collections::BTreeMap;

    const GAMES: [&str; 4] = ["genshin", "hsr", "zzz", "wuwa"];
    const DAY: f64 = 86_400_000.0;

    fn now() -> f64 {
        utc("2026-12-06T12:00:00")
    }

    fn catalog(game: &str) -> Vec<CatalogQuest> {
        quest_catalog(game).expect("a bundled catalog").quests
    }

    fn mark(node_ref: &str, state: &str, over: Value) -> Value {
        let mut pieces = node_ref.splitn(2, '|');
        let quest_id = pieces.next().unwrap();
        let mut row = json!({
            "id": format!("g1|{node_ref}"), "gameId": "g1", "questId": quest_id, "state": state, "updatedAt": 1,
        });
        if let Some(part) = pieces.next() {
            row["partId"] = json!(part);
        }
        with(row, over)
    }

    fn event(over: Value) -> Value {
        make_event(with(
            json!({ "type": "event", "start": now() - DAY, "end": now() + 7.0 * DAY }),
            over,
        ))
    }

    fn custom(over: Value) -> Value {
        with(
            json!({ "id": "c1", "gameId": "g1", "title": "Custom", "kind": "side", "updatedAt": 1 }),
            over,
        )
    }

    fn note(over: Value) -> Value {
        with(
            json!({ "id": "n1", "gameId": "g1", "title": "Note", "body": "", "sort": 0, "updatedAt": 1 }),
            over,
        )
    }

    struct Build<'a> {
        preset: &'a str,
        catalog: Vec<CatalogQuest>,
        state: Value,
        feed: Option<TreeFeed>,
        show_miliastra: bool,
    }

    impl<'a> Build<'a> {
        fn new(state: Value) -> Build<'a> {
            Build {
                preset: "genshin",
                catalog: catalog("genshin"),
                state: make_state(state),
                feed: None,
                show_miliastra: false,
            }
        }

        fn game(mut self, preset: &'a str) -> Self {
            self.preset = preset;
            self.catalog = catalog(preset);
            self
        }

        fn catalog(mut self, catalog: Vec<CatalogQuest>) -> Self {
            self.catalog = catalog;
            self
        }

        fn feed(mut self, feed: TreeFeed) -> Self {
            self.feed = Some(feed);
            self
        }

        fn miliastra(mut self) -> Self {
            self.show_miliastra = true;
            self
        }

        fn tree(&self) -> GameTree {
            let state = TreeState::from_document(&self.state);
            build_game_tree(&GameTreeInput {
                game_id: "g1",
                preset_key: Some(self.preset),
                state: &state,
                catalog: &self.catalog,
                feed: self.feed.as_ref(),
                now: now(),
                show_miliastra: self.show_miliastra,
            })
        }

        fn marks(&self) -> Vec<QuestMark> {
            TreeState::from_document(&self.state).quest_marks
        }
    }

    fn tree(state: Value) -> GameTree {
        Build::new(state).tree()
    }

    fn get<'t>(tree: &'t GameTree, node_ref: &str) -> &'t TreeNode {
        tree.get(node_ref).unwrap_or_else(|| panic!("no node {node_ref}"))
    }

    fn child_refs(tree: &GameTree, node_ref: &str) -> Vec<String> {
        get(tree, node_ref)
            .children
            .iter()
            .map(|&id| tree.nodes[id].node_ref.clone())
            .collect()
    }

    fn lane_children(tree: &GameTree, lane: TreeLaneId) -> Vec<String> {
        child_refs(tree, &format!("lane:{}", lane.as_str()))
    }

    fn lanes(tree: &GameTree) -> Vec<TreeLaneId> {
        tree.lanes.iter().map(|&id| tree.nodes[id].lane).collect()
    }

    fn apply(state: &Value, action: &AppAction, at: f64) -> (Value, Option<AppAction>) {
        let mut next = state.clone();
        let mut make_id = || "x".to_owned();
        let mut ctx = ActionContext::new(Via::Ui, at, &mut make_id);
        let outcome = apply_action(&mut next, action, &mut ctx).expect("a valid action");
        (next, outcome.undo_action)
    }

    fn counts(done: u32, total: u32) -> Counts {
        Counts { done, total }
    }

    fn refs(rows: &[VisibleTreeRow]) -> Vec<&str> {
        rows.iter().map(|row| row.node_ref.as_str()).collect()
    }

    // ── story lane ──

    #[test]
    fn builds_series_quest_part_from_every_real_catalog() {
        for game in GAMES {
            let built = Build::new(json!({})).game(game).tree();
            let catalog = catalog(game);
            let story = built.lane(TreeLaneId::Story).unwrap();
            let series: HashSet<String> = catalog
                .iter()
                .map(|quest| series_ref(quest.series.as_deref()))
                .collect();
            assert_eq!(story.children.len(), series.len(), "{game}");
            let mut quests: Vec<&str> = story
                .children
                .iter()
                .flat_map(|&series| built.children(series).map(|quest| quest.node_ref.as_str()))
                .collect();
            quests.sort_unstable();
            let mut expected: Vec<&str> = catalog.iter().map(|quest| quest.id.as_str()).collect();
            expected.sort_unstable();
            assert_eq!(quests, expected, "{game}");
            let parts: usize = catalog.iter().map(|quest| quest.parts.len()).sum();
            assert_eq!(built.summary.lane(TreeLaneId::Story), counts(0, parts as u32), "{game}");
            let first = &catalog[0];
            let part = get(&built, &format!("{}|{}", first.id, first.parts[0].id));
            assert_eq!(
                (part.kind, part.depth, part.lane),
                (TreeNodeKind::Part, 3, TreeLaneId::Story)
            );
        }
    }

    #[test]
    fn keeps_zzz_permanent_pools_as_their_own_series() {
        let built = Build::new(json!({})).game("zzz").tree();
        assert_eq!(get(&built, "ser:agent-trust-hangouts").children.len(), 60);
    }

    #[test]
    fn rolls_marks_up_and_a_quest_mark_covers_its_parts() {
        let built = tree(json!({ "questMarks": [
            mark("archon-ch7-act5|1", "done", json!({})),
            mark("archon-ch7-act6", "done", json!({})),
        ] }));
        let act5 = get(&built, "archon-ch7-act5");
        assert_eq!((act5.status, act5.counts), (TreeStatus::Partial, counts(1, 3)));
        let part = get(&built, "archon-ch7-act6|3");
        assert_eq!(
            (part.status, part.covered_by.as_deref()),
            (TreeStatus::Done, Some("archon-ch7-act6"))
        );
        assert_eq!(get(&built, "ser:chapter-vii").status, TreeStatus::Partial);
    }

    #[test]
    fn slugs_series_names() {
        assert_eq!(series_ref(Some("Chapter VII")), "ser:chapter-vii");
        assert_eq!(
            series_ref(Some("  Agent Trust & Hangouts ")),
            "ser:agent-trust-hangouts"
        );
        assert_eq!(series_ref(Some("Fontaine — Éclat")), "ser:fontaine-eclat");
        assert_eq!(series_ref(Some("")), "ser:other");
        assert_eq!(series_ref(None), "ser:other");
        assert_eq!(series_ref(Some(&"a".repeat(200))).len(), 4 + 116);
    }

    // ── events, endgame and Miliastra lanes ──

    fn lane_feed() -> TreeFeed {
        let meta = |source_key: &str| TreeFeedMeta {
            source_key: source_key.into(),
            ..TreeFeedMeta::default()
        };
        TreeFeed {
            events: vec![
                TreeFeedMeta {
                    flagship: true,
                    ..meta("genshin:flag")
                },
                TreeFeedMeta {
                    parent: Some("genshin:flag".into()),
                    ..meta("genshin:sub")
                },
                TreeFeedMeta {
                    passive: true,
                    ..meta("genshin:ley")
                },
                TreeFeedMeta {
                    family: Some("genshin:spiral-abyss".into()),
                    ..meta("genshin:abyss-now")
                },
                TreeFeedMeta {
                    family: Some("genshin:spiral-abyss".into()),
                    ..meta("genshin:abyss-next")
                },
                TreeFeedMeta {
                    family: Some("genshin:imaginarium-theater".into()),
                    ..meta("genshin:theater-next")
                },
                TreeFeedMeta {
                    quest: Some(QuestLink {
                        id: "archon-ch7-act5".into(),
                        part: Some("1".into()),
                    }),
                    ..meta("genshin:21970")
                },
                TreeFeedMeta {
                    flagship: true,
                    ..meta("genshin:new-name")
                },
            ],
            renamed: HashMap::from([("genshin:old-name".into(), "genshin:new-name".into())]),
        }
    }

    fn lane_events() -> Value {
        let n = now();
        json!([
            event(json!({ "id": "sub", "name": "Sub event", "sourceKey": "genshin:sub", "start": n - 2.0 * DAY })),
            event(json!({ "id": "flag", "name": "Grand Defense", "sourceKey": "genshin:flag", "start": n })),
            event(json!({ "id": "ley", "name": "Ley Line Overflow", "sourceKey": "genshin:ley" })),
            event(json!({ "id": "banner", "name": "Banner", "type": "banner", "sourceKey": "genshin:banner" })),
            event(json!({ "id": "maint", "name": "Maintenance", "type": "maintenance" })),
            event(json!({ "id": "old", "name": "Ended", "end": n - DAY })),
            event(json!({ "id": "a1", "name": "Spiral Abyss", "type": "cycle", "sourceKey": "genshin:abyss-now" })),
            event(json!({
                "id": "a2", "name": "Spiral Abyss", "type": "cycle", "sourceKey": "genshin:abyss-next",
                "start": n + 9.0 * DAY, "end": n + 40.0 * DAY,
            })),
            event(json!({
                "id": "t1", "name": "Imaginarium Theater", "type": "cycle", "sourceKey": "genshin:theater-next",
                "start": n + DAY, "end": n + 30.0 * DAY,
            })),
            event(json!({ "id": "hour", "name": "Hour of Ruin reward", "sourceKey": "genshin:21970" })),
            event(json!({ "id": "mil", "name": "Miliastra trial", "category": "miliastra" })),
            event(json!({ "id": "renamed", "name": "Renamed", "sourceKey": "genshin:old-name", "start": n + DAY })),
        ])
    }

    fn lane_tree(marks: Value) -> GameTree {
        Build::new(json!({ "events": lane_events(), "questMarks": marks }))
            .feed(lane_feed())
            .tree()
    }

    #[test]
    fn puts_flagships_first_with_sub_events_and_passive_bonuses_in_active_now() {
        let built = lane_tree(json!([]));
        assert_eq!(
            lane_children(&built, TreeLaneId::Events),
            ["ev:genshin:flag", "ev:genshin:new-name", "ev:genshin:21970"]
        );
        assert_eq!(child_refs(&built, "ev:genshin:flag"), ["ev:genshin:sub"]);
        assert_eq!(built.active_now.len(), 1);
        let ley = &built.active_now[0];
        assert_eq!(
            (ley.node_ref.as_str(), ley.title.as_str(), ley.event_id.as_str()),
            ("ev:genshin:ley", "Ley Line Overflow", "ley")
        );
        assert!(!built.has("ev:genshin:ley"));
        assert!(!built.has("ev:genshin:banner"));
        assert!(!built.has("ev:id:old"));
    }

    #[test]
    fn applies_feed_renames_at_read_time_including_marks_under_the_new_key() {
        let built = lane_tree(json!([mark("ev:genshin:new-name", "partial", json!({}))]));
        let node = get(&built, "ev:genshin:new-name");
        assert!(node.flagship);
        assert_eq!(
            (node.own, node.status),
            (Some(QuestState::Partial), TreeStatus::Partial)
        );
    }

    #[test]
    fn keeps_one_endgame_leaf_per_family() {
        let built = lane_tree(json!([]));
        let leaves: Vec<(String, Option<String>)> = get(&built, "lane:endgame")
            .children
            .iter()
            .map(|&id| (built.nodes[id].node_ref.clone(), built.nodes[id].family.clone()))
            .collect();
        assert_eq!(
            leaves,
            [
                ("ev:genshin:abyss-now".into(), Some("genshin:spiral-abyss".into())),
                (
                    "ev:genshin:theater-next".into(),
                    Some("genshin:imaginarium-theater".into())
                ),
            ]
        );
    }

    #[test]
    fn derives_done_from_the_quest_an_event_rewards() {
        let done = mark("archon-ch7-act5|1", "done", json!({}));
        let built = lane_tree(json!([done]));
        let node = get(&built, "ev:genshin:21970");
        assert_eq!((node.status, node.own), (TreeStatus::Done, None));
        assert_eq!(node.derived_from.as_deref(), Some("archon-ch7-act5|1"));
        // The player's own mark wins over the derived state.
        let own = lane_tree(json!([done, mark("ev:genshin:21970", "partial", json!({}))]));
        let node = get(&own, "ev:genshin:21970");
        assert_eq!((node.status, node.derived()), (TreeStatus::Partial, false));
        // A cleared own mark (an Undo) reads the quest again.
        let cleared = lane_tree(json!([
            done,
            mark("ev:genshin:21970", "partial", json!({ "deleted": true }))
        ]));
        let node = get(&cleared, "ev:genshin:21970");
        assert_eq!((node.status, node.derived()), (TreeStatus::Done, true));
    }

    #[test]
    fn hides_miliastra_until_turned_on_or_touched_and_only_for_genshin() {
        let built = lane_tree(json!([]));
        assert_eq!(
            lanes(&built),
            [TreeLaneId::Story, TreeLaneId::Events, TreeLaneId::Endgame]
        );
        assert!(!built.has("ev:id:mil"));
        assert!(!built.has("lane:miliastra"));
        let shown = Build::new(json!({ "events": lane_events() }))
            .feed(lane_feed())
            .miliastra()
            .tree();
        assert_eq!(get(&shown, "ev:id:mil").lane, TreeLaneId::Miliastra);
        let touched = lane_tree(json!([mark("ev:id:mil", "done", json!({}))]));
        assert!(lanes(&touched).contains(&TreeLaneId::Miliastra));
        let hsr = Build::new(json!({ "events": lane_events() }))
            .game("hsr")
            .feed(lane_feed())
            .miliastra()
            .tree();
        assert!(!lanes(&hsr).contains(&TreeLaneId::Miliastra));
    }

    #[test]
    fn works_for_a_game_without_a_catalog() {
        let built = Build::new(json!({ "events": lane_events() }))
            .catalog(Vec::new())
            .tree();
        assert!(built.lane(TreeLaneId::Story).unwrap().children.is_empty());
        assert!(built.summary.lane(TreeLaneId::Events).total > 0);
    }

    // ── custom quests, loose ends and notes ──

    #[test]
    fn attaches_custom_quests_and_notes_and_keeps_the_rest_loose() {
        let built = tree(json!({
            "customQuests": [
                custom(json!({
                    "id": "chests", "title": "Open the chests", "parentRef": "archon-ch7-act5|2",
                    "parts": [{ "id": "a", "title": "East" }],
                })),
                custom(json!({ "id": "grp", "title": "Weekly chores", "nodeKind": "group" })),
                custom(json!({ "id": "inner", "title": "Inner", "parentRef": "my:grp" })),
                custom(json!({ "id": "orphan", "title": "Gone", "parentRef": "ev:genshin:archived", "parentTitle": "Old event" })),
                custom(json!({ "id": "other", "title": "Other account", "gameId": "g2" })),
            ],
            "notes": [
                note(json!({ "id": "n1", "attachRef": "archon-ch7-act5" })),
                note(json!({ "id": "n2", "attachRef": "ev:genshin:archived" })),
                note(json!({ "id": "n3" })),
                note(json!({ "id": "n4", "gameId": null })),
            ],
        }));
        assert_eq!(child_refs(&built, "archon-ch7-act5|2"), ["my:chests"]);
        let chests = get(&built, "my:chests");
        assert_eq!(
            (chests.depth, chests.parent_ref.as_deref()),
            (4, Some("archon-ch7-act5|2"))
        );
        let part = get(&built, "my:chests|a");
        assert_eq!((part.kind, part.depth), (TreeNodeKind::Part, 5));
        assert_eq!(child_refs(&built, "ser:my-quests"), ["my:grp"]);
        assert_eq!(child_refs(&built, "my:grp"), ["my:inner"]);
        let loose: Vec<&str> = built
            .loose_ends
            .iter()
            .map(|&id| built.nodes[id].node_ref.as_str())
            .collect();
        assert_eq!(loose, ["my:orphan"]);
        assert!(!built.has("my:other"));
        let notes: Vec<&str> = get(&built, "archon-ch7-act5")
            .notes
            .iter()
            .map(|note| note.id.as_str())
            .collect();
        assert_eq!(notes, ["n1"]);
        let unattached: Vec<&str> = built.unattached_notes.iter().map(|note| note.id.as_str()).collect();
        assert_eq!(unattached, ["n2", "n3"]);
        assert_eq!((built.summary.loose_ends, built.summary.unattached_notes), (1, 2));
    }

    #[test]
    fn sends_a_cycle_of_custom_parents_to_loose_ends() {
        let build = Build::new(json!({ "customQuests": [
            custom(json!({ "id": "a", "nodeKind": "group", "parentRef": "my:b" })),
            custom(json!({ "id": "b", "nodeKind": "group", "parentRef": "my:a" })),
        ] }))
        .catalog(Vec::new());
        let built = build.tree();
        let mut loose: Vec<&str> = built
            .loose_ends
            .iter()
            .map(|&id| built.nodes[id].node_ref.as_str())
            .collect();
        loose.sort_unstable();
        assert_eq!(loose, ["my:a", "my:b"]);
    }

    // ── flattenVisibleTree ──

    fn flat_tree() -> GameTree {
        tree(json!({ "questMarks": [mark("archon-ch7-act6", "done", json!({}))] }))
    }

    fn set(refs: &[&str]) -> HashSet<String> {
        refs.iter().map(|item| (*item).to_owned()).collect()
    }

    #[test]
    fn shows_lanes_as_open_headers_and_children_only_when_expanded() {
        let built = flat_tree();
        let expanded = set(&["ser:chapter-vii"]);
        let rows = flatten_visible_tree(&built, &FlattenOptions::new(&expanded)).rows;
        assert_eq!(
            (rows[0].node_ref.as_str(), rows[0].indent, rows[0].expanded),
            ("lane:story", 0, true)
        );
        let act5 = rows.iter().find(|row| row.node_ref == "archon-ch7-act5").unwrap();
        assert_eq!(
            (act5.depth, act5.indent, act5.expanded, act5.has_children),
            (2, 2, false, true)
        );
        assert!(!rows.iter().any(|row| row.node_ref == "archon-ch7-act5|1"));
    }

    #[test]
    fn caps_the_indent_and_zooms_in_with_breadcrumbs() {
        let built = flat_tree();
        let expanded = set(&["ser:chapter-vii", "archon-ch7-act5"]);
        let deep = flatten_visible_tree(&built, &FlattenOptions::new(&expanded));
        let part = deep
            .rows
            .iter()
            .find(|row| row.node_ref == "archon-ch7-act5|1")
            .unwrap();
        assert_eq!((part.depth, part.indent), (3, 2));
        assert_eq!(deep.rows.iter().map(|row| row.indent).max(), Some(2));
        let none = HashSet::new();
        let zoomed = flatten_visible_tree(
            &built,
            &FlattenOptions {
                zoom_ref: Some("archon-ch7-act5"),
                ..FlattenOptions::new(&none)
            },
        );
        let crumbs: Vec<(&str, &str)> = zoomed
            .breadcrumbs
            .iter()
            .map(|crumb| (crumb.node_ref.as_str(), crumb.title.as_str()))
            .collect();
        assert_eq!(
            crumbs,
            [
                ("lane:story", "Story"),
                ("ser:chapter-vii", "Chapter VII"),
                ("archon-ch7-act5", "Hour of Ruin")
            ]
        );
        let rows: Vec<(&str, u32)> = zoomed
            .rows
            .iter()
            .map(|row| (row.node_ref.as_str(), row.indent))
            .collect();
        assert_eq!(
            rows,
            [
                ("archon-ch7-act5|1", 0),
                ("archon-ch7-act5|2", 0),
                ("archon-ch7-act5|3", 0)
            ]
        );
    }

    #[test]
    fn filters_by_lane_hides_done_rows_and_opens_search_branches() {
        let built = flat_tree();
        let none = HashSet::new();
        let lane = flatten_visible_tree(
            &built,
            &FlattenOptions {
                lane: Some(TreeLaneId::Story),
                ..FlattenOptions::new(&none)
            },
        );
        assert_eq!((lane.rows[0].kind, lane.rows[0].indent), (TreeNodeKind::Series, 0));
        let expanded = set(&["ser:chapter-vii"]);
        let hidden = flatten_visible_tree(
            &built,
            &FlattenOptions {
                hide_done: true,
                ..FlattenOptions::new(&expanded)
            },
        );
        assert!(!hidden.rows.iter().any(|row| row.node_ref == "archon-ch7-act6"));
        assert!(hidden.rows.iter().any(|row| row.node_ref == "archon-ch7-act5"));
        let found = flatten_visible_tree(
            &built,
            &FlattenOptions {
                search: Some("melting snow"),
                ..FlattenOptions::new(&none)
            },
        );
        assert_eq!(
            refs(&found.rows),
            ["lane:story", "ser:chapter-vii", "archon-ch7-act5", "archon-ch7-act5|2"]
        );
        assert!(found.rows.last().unwrap().matched);
        // Accents and case never matter.
        let accented = flatten_visible_tree(
            &built,
            &FlattenOptions {
                search: Some("  MÉLTING snöw "),
                ..FlattenOptions::new(&none)
            },
        );
        assert_eq!(refs(&accented.rows), refs(&found.rows));
    }

    #[test]
    fn keeps_only_branches_a_predicate_names() {
        let built = flat_tree();
        let none = HashSet::new();
        let only = |node: &TreeNode| node.node_ref == "archon-ch7-act5|2";
        let rows = flatten_visible_tree(
            &built,
            &FlattenOptions {
                only: Some(&only),
                ..FlattenOptions::new(&none)
            },
        )
        .rows;
        assert_eq!(
            refs(&rows),
            ["lane:story", "ser:chapter-vii", "archon-ch7-act5", "archon-ch7-act5|2"]
        );
    }

    // ── planNodeTick ──

    #[test]
    fn ticks_a_parent_with_one_covering_mark_and_unticking_restores_the_children() {
        let build = Build::new(json!({ "questMarks": [mark("archon-ch7-act5|1", "done", json!({}))] }));
        let plan = plan_node_tick(
            &build.tree(),
            &build.marks(),
            "g1",
            "archon-ch7-act5",
            Some(QuestState::Done),
        );
        assert_eq!(
            plan,
            NodeTickPlan {
                action: Some(AppAction::TrackMark {
                    game_id: "g1".into(),
                    node_ref: "archon-ch7-act5".into(),
                    state: Some(QuestState::Done),
                }),
                ..NodeTickPlan::default()
            }
        );
        let (ticked, _) = apply(&build.state, plan.action.as_ref().unwrap(), 5.0);
        let ticked = Build { state: ticked, ..build };
        assert_eq!(get(&ticked.tree(), "archon-ch7-act5").counts, counts(3, 3));
        let untick = plan_node_tick(&ticked.tree(), &ticked.marks(), "g1", "archon-ch7-act5", None);
        let (reopened, _) = apply(&ticked.state, untick.action.as_ref().unwrap(), 6.0);
        let reopened = Build {
            state: reopened,
            ..ticked
        };
        let act5 = get(&reopened.tree(), "archon-ch7-act5").clone();
        assert_eq!((act5.status, act5.counts), (TreeStatus::Partial, counts(1, 3)));
    }

    #[test]
    fn fans_out_when_a_covered_child_is_unticked() {
        let build = Build::new(json!({ "questMarks": [
            mark("archon-ch7-act6", "done", json!({})),
            mark("archon-ch7-act6|2", "done", json!({})),
        ] }));
        let plan = plan_node_tick(&build.tree(), &build.marks(), "g1", "archon-ch7-act6|4", None);
        assert_eq!((plan.fan_out_count, plan.requires_confirm), (6, false));
        assert_eq!(
            plan.toast_text.as_deref(),
            Some("A Yesterday Sent From Beyond reopened · 6 kept done")
        );
        let change = |node_ref: &str, state: Option<QuestState>| MarkChange {
            node_ref: node_ref.into(),
            state,
        };
        let done = Some(QuestState::Done);
        assert_eq!(
            plan.action,
            Some(AppAction::TrackMarkMany {
                game_id: "g1".into(),
                marks: vec![
                    change("archon-ch7-act6", None),
                    change("archon-ch7-act6|1", done),
                    change("archon-ch7-act6|3", done),
                    change("archon-ch7-act6|5", done),
                    change("archon-ch7-act6|6", done),
                    change("archon-ch7-act6|7", done),
                ],
            })
        );
        let (after, undo) = apply(&build.state, plan.action.as_ref().unwrap(), 5.0);
        let rebuilt = Build {
            state: after.clone(),
            ..Build::new(json!({}))
        }
        .tree();
        let act6 = get(&rebuilt, "archon-ch7-act6");
        assert_eq!((act6.status, act6.counts), (TreeStatus::Partial, counts(6, 7)));
        assert_eq!(get(&rebuilt, "archon-ch7-act6|4").status, TreeStatus::Todo);
        // One undo puts the covering mark back.
        let (undone, _) = apply(&after, &undo.expect("an undo"), 6.0);
        let undone = Build {
            state: undone,
            ..Build::new(json!({}))
        }
        .tree();
        assert_eq!(get(&undone, "archon-ch7-act6|4").status, TreeStatus::Done);
    }

    #[test]
    fn asks_first_past_50_siblings_and_refuses_past_200() {
        let zzz =
            Build::new(json!({ "questMarks": [mark("ser:agent-trust-hangouts", "done", json!({}))] })).game("zzz");
        let plan = plan_node_tick(&zzz.tree(), &zzz.marks(), "g1", "trust-alexandrina-sebastiane", None);
        assert_eq!((plan.fan_out_count, plan.requires_confirm), (59, true));
        assert!(matches!(plan.action, Some(AppAction::TrackMarkMany { .. })));

        let mut customs = vec![custom(
            json!({ "id": "big", "title": "Big group", "nodeKind": "group" }),
        )];
        customs.extend((0..MAX_FAN_OUT + 2).map(|i| custom(json!({ "id": format!("t{i}"), "parentRef": "my:big" }))));
        let big = Build::new(json!({ "customQuests": customs, "questMarks": [mark("my:big", "done", json!({}))] }))
            .catalog(Vec::new());
        let refused = plan_node_tick(&big.tree(), &big.marks(), "g1", "my:t0", None);
        assert_eq!(
            (refused.action, refused.fan_out_count, refused.requires_confirm),
            (None, MAX_FAN_OUT + 1, false)
        );
        assert!(refused.toast_text.unwrap().starts_with("Big group covers 201 items"));
    }

    #[test]
    fn explains_a_derived_tick_and_ignores_unknown_nodes_and_no_ops() {
        let build = Build::new(json!({
            "events": [event(json!({ "id": "hour", "sourceKey": "genshin:21970", "name": "Hour of Ruin reward" }))],
            "questMarks": [mark("archon-ch7-act5|1", "done", json!({}))],
        }))
        .feed(TreeFeed {
            events: vec![TreeFeedMeta {
                source_key: "genshin:21970".into(),
                quest: Some(QuestLink {
                    id: "archon-ch7-act5".into(),
                    part: Some("1".into()),
                }),
                ..TreeFeedMeta::default()
            }],
            renamed: HashMap::new(),
        });
        let (built, marks) = (build.tree(), build.marks());
        assert_eq!(
            plan_node_tick(&built, &marks, "g1", "ev:genshin:21970", None),
            NodeTickPlan {
                toast_text: Some("Done via Hour of Ruin".into()),
                ..NodeTickPlan::default()
            }
        );
        let done = Some(QuestState::Done);
        assert_eq!(plan_node_tick(&built, &marks, "g1", "nope", done).action, None);
        assert_eq!(plan_node_tick(&built, &marks, "g1", "lane:story", done).action, None);
        assert_eq!(
            plan_node_tick(&built, &marks, "g1", "archon-ch7-act5|1", done).action,
            None
        );
    }

    // ── nextUnlockedStoryLeaves (Today) ──

    fn marks_of(rows: Value) -> Vec<QuestMark> {
        TreeState::from_document(&json!({ "questMarks": rows })).quest_marks
    }

    #[test]
    fn pulls_one_next_part_per_chained_main_line() {
        let pools = [
            "Agent Trust & Hangouts",
            "Hollow Deep Dive (no area listed)",
            "Companion Stories",
        ];
        for (game, lines) in [("genshin", 2), ("hsr", 1), ("zzz", 1), ("wuwa", 1)] {
            let catalog = catalog(game);
            let leaves = next_unlocked_story_leaves(&catalog, &[], "g1", &StoryLeafOptions::default());
            assert_eq!(leaves.len(), lines, "{game}");
            for leaf in leaves {
                let quest = catalog.iter().find(|quest| quest.id == leaf.quest_id).unwrap();
                assert_eq!(quest.kind, QuestKind::Main);
                assert!(quest.requires.is_empty());
                assert_eq!(leaf.reason, StoryReason::Chain);
                assert!(!pools.contains(&leaf.series.as_deref().unwrap_or("")));
            }
        }
    }

    #[test]
    fn moves_along_the_line_and_stops_at_a_locked_quest() {
        let catalog = catalog("genshin");
        let options = StoryLeafOptions::default();
        let first = next_unlocked_story_leaves(
            &catalog,
            &marks_of(json!([mark("archon-prologue-act1|1", "done", json!({}))])),
            "g1",
            &options,
        );
        assert_eq!(first[0].node_ref, "archon-prologue-act1|2");
        let second = next_unlocked_story_leaves(
            &catalog,
            &marks_of(json!([mark("archon-prologue-act1", "skipped", json!({}))])),
            "g1",
            &options,
        );
        assert_eq!(second[0].quest_id, "archon-prologue-act2");
        let all_done: Vec<Value> = catalog
            .iter()
            .filter(|quest| quest.kind == QuestKind::Main && quest.series.as_deref() != Some("Chapter VII"))
            .map(|quest| mark(&quest.id, "done", json!({})))
            .collect();
        let ch7 = next_unlocked_story_leaves(&catalog, &marks_of(json!(all_done)), "g1", &options);
        let refs: Vec<&str> = ch7.iter().map(|leaf| leaf.node_ref.as_str()).collect();
        assert_eq!(refs, ["archon-ch7-act1|1"]);
    }

    #[test]
    fn adds_running_deadline_parts_and_pinned_parts() {
        let n = now();
        let link = |source_key: &str, id: &str, part: Option<&str>, start: Option<f64>, end: f64| ActiveFeedLink {
            source_key: source_key.into(),
            quest: QuestLink {
                id: id.into(),
                part: part.map(Into::into),
            },
            start,
            end,
        };
        let feed = [
            link("zzz:x", "ch1-cats-lost-and-found", Some("2"), Some(n - DAY), n + DAY),
            link("zzz:ended", "prologue-intermission", None, None, n - 1.0),
        ];
        let pinned = ["trust-alexandrina-sebastiane".to_owned()];
        let leaves = next_unlocked_story_leaves(
            &catalog("zzz"),
            &[],
            "g1",
            &StoryLeafOptions {
                now: Some(n),
                active_feed_events: &feed,
                pinned_refs: &pinned,
                link_index: None,
            },
        );
        let got: Vec<(&str, StoryReason, Option<f64>)> = leaves
            .iter()
            .map(|leaf| (leaf.node_ref.as_str(), leaf.reason, leaf.deadline))
            .collect();
        assert_eq!(
            got,
            [
                ("ch0-business-strangeness-justness|1", StoryReason::Chain, None),
                ("ch1-cats-lost-and-found|2", StoryReason::Deadline, Some(n + DAY)),
                ("trust-alexandrina-sebastiane|1", StoryReason::Pinned, None),
            ]
        );
        let genshin_feed = [link("genshin:21970", "archon-ch7-act5", Some("1"), None, n + DAY)];
        let genshin = next_unlocked_story_leaves(
            &catalog("genshin"),
            &[],
            "g1",
            &StoryLeafOptions {
                now: Some(n),
                active_feed_events: &genshin_feed,
                ..StoryLeafOptions::default()
            },
        );
        assert!(genshin.iter().any(|leaf| leaf.node_ref == "archon-ch7-act5|1"));
    }

    #[test]
    fn honours_a_covering_series_mark() {
        let marks = marks_of(json!([mark(&series_ref(Some("Season 1")), "done", json!({}))]));
        let leaves = next_unlocked_story_leaves(&catalog("zzz"), &marks, "g1", &StoryLeafOptions::default());
        assert_eq!(leaves[0].series.as_deref(), Some("Season 2"));
    }

    // ── locks, related, new this patch and provenance ──

    #[test]
    fn locks_a_quest_behind_its_unfinished_prerequisite() {
        let locked = tree(json!({}));
        let act2 = get(&locked, "archon-prologue-act2");
        assert_eq!(act2.requires.as_deref(), Some(&["archon-prologue-act1".to_owned()][..]));
        assert_eq!(
            act2.locked_by,
            Some(vec![TreeLink {
                node_ref: "archon-prologue-act1".into(),
                title: get(&locked, "archon-prologue-act1").title.clone(),
            }])
        );
        let open = tree(json!({ "questMarks": [mark("archon-prologue-act1", "done", json!({}))] }));
        assert_eq!(get(&open, "archon-prologue-act2").locked_by, None);
        // A quest already finished (or covered) shows no lock.
        let done = tree(json!({ "questMarks": [mark("archon-prologue-act2", "done", json!({}))] }));
        assert_eq!(get(&done, "archon-prologue-act2").locked_by, None);
    }

    #[test]
    fn links_a_feed_event_and_its_quest_part_both_ways() {
        let built = Build::new(
            json!({ "events": [event(json!({ "id": "e1", "name": "Act V event", "sourceKey": "genshin:21970" }))] }),
        )
        .feed(TreeFeed {
            events: vec![TreeFeedMeta {
                source_key: "genshin:21970".into(),
                quest: Some(QuestLink {
                    id: "archon-ch7-act5".into(),
                    part: Some("1".into()),
                }),
                ..TreeFeedMeta::default()
            }],
            renamed: HashMap::new(),
        })
        .tree();
        let event_node = get(&built, "ev:genshin:21970");
        let part = get(&built, "archon-ch7-act5|1");
        assert_eq!(
            event_node.related,
            Some(vec![TreeRelated {
                node_ref: part.node_ref.clone(),
                title: part.title.clone(),
                kind: RelatedKind::Quest,
            }])
        );
        assert_eq!(
            part.related,
            Some(vec![TreeRelated {
                node_ref: event_node.node_ref.clone(),
                title: "Act V event".into(),
                kind: RelatedKind::Event,
            }])
        );
        let none = HashSet::new();
        let rows = flatten_visible_tree(
            &built,
            &FlattenOptions {
                lane: Some(TreeLaneId::Events),
                ..FlattenOptions::new(&none)
            },
        )
        .rows;
        let matches: Vec<&VisibleTreeRow> = rows.iter().filter(|row| row.node_ref == "ev:genshin:21970").collect();
        assert_eq!(matches.len(), 1);
        assert_eq!(matches[0].related.as_ref().map(Vec::len), Some(1));
    }

    #[test]
    fn filters_to_events_running_now_and_quests_of_the_latest_version() {
        let n = now();
        let built = tree(json!({ "events": [
            event(json!({ "id": "live", "name": "Live event" })),
            event(json!({ "id": "later", "name": "Later event", "start": n + DAY, "end": n + 9.0 * DAY })),
        ] }));
        assert_eq!(built.latest_version, latest_catalog_version(&catalog("genshin")));
        let none = HashSet::new();
        let rows = flatten_visible_tree(
            &built,
            &FlattenOptions {
                new_only: true,
                now: Some(n),
                ..FlattenOptions::new(&none)
            },
        )
        .rows;
        let titles: Vec<&str> = rows.iter().map(|row| row.title.as_str()).collect();
        assert!(titles.contains(&"Live event"));
        assert!(!titles.contains(&"Later event"));
        let quests: Vec<&VisibleTreeRow> = rows.iter().filter(|row| row.kind == TreeNodeKind::Quest).collect();
        assert!(!quests.is_empty());
        for row in quests {
            assert_eq!(get(&built, &row.node_ref).version, built.latest_version);
        }
        assert_eq!(compare_versions(Some("4.10"), Some("4.9")), Ordering::Greater);
    }

    #[test]
    fn carries_when_and_where_a_mark_was_written() {
        let at = now() - 60_000.0;
        let built = tree(json!({ "questMarks": [mark("archon-prologue-act1", "done", json!({
            "updatedAt": at, "hlc": { "wall": at, "counter": 0, "device": "pixel" },
        }))] }));
        let node = get(&built, "archon-prologue-act1");
        assert_eq!(
            (node.marked_at, node.marked_device.as_deref()),
            (Some(at), Some("pixel"))
        );
        let unknown = tree(json!({ "questMarks": [mark("archon-prologue-act1", "done", json!({
            "updatedAt": 7, "deviceId": UNKNOWN_DEVICE,
        }))] }));
        let node = get(&unknown, "archon-prologue-act1");
        assert_eq!((node.marked_at, node.marked_device.as_deref()), (Some(7.0), None));
    }

    // ── bulk catch-up ──

    fn q(id: &str, over: Value) -> CatalogQuest {
        let base = json!({
            "id": id, "kind": "main", "title": id.to_uppercase(), "characters": [], "requires": [],
            "parts": [
                { "id": "1", "title": format!("{id} 1"), "characters": [] },
                { "id": "2", "title": format!("{id} 2"), "characters": [] },
            ],
        });
        serde_json::from_value(with(base, over)).expect("a catalog quest")
    }

    fn tiny() -> Vec<CatalogQuest> {
        vec![
            q("a", json!({ "version": "1.0", "series": "Ch1", "region": "North" })),
            q(
                "b",
                json!({ "version": "1.1", "series": "Ch1", "region": "North", "requires": ["a"] }),
            ),
            q(
                "c",
                json!({ "version": "1.10", "series": "Ch2", "region": "South", "requires": ["b", "d"] }),
            ),
            q(
                "d",
                json!({ "version": "1.2", "series": "Ch2", "region": "South", "requires": ["c"] }),
            ),
            q(
                "e",
                json!({ "version": "2.0", "series": "Ch2", "requires": ["c", "ghost"] }),
            ),
            q(
                "w",
                json!({ "kind": "world", "version": null, "series": "Side", "region": "North" }),
            ),
            q("x", json!({ "kind": "world", "version": "beta", "series": "Side" })),
        ]
    }

    fn ids(plan: &CatchUpPlan) -> Vec<&str> {
        plan.quests.iter().map(|quest| quest.id.as_str()).collect()
    }

    fn mark_refs(plan: &CatchUpPlan) -> Vec<String> {
        match &plan.action {
            Some(AppAction::TrackMarkMany { marks, .. }) => {
                assert!(marks.iter().all(|mark| mark.state == Some(QuestState::Done)));
                marks.iter().map(|mark| mark.node_ref.clone()).collect()
            }
            _ => Vec::new(),
        }
    }

    #[test]
    fn follows_requires_transitively_and_cycle_safe_in_catalog_order() {
        let tiny = tiny();
        let marks = marks_of(json!([
            mark("b|1", "done", json!({})),
            mark("b|2", "skipped", json!({}))
        ]));
        let plan = plan_requires_closure(&tiny, &marks, "g1", "e", false);
        // e → c → b → a, and c ↔ d cycle; b is finished by its parts, `ghost` is not in the catalog.
        let quest = |id: &str, title: &str, version: &str| CatchUpQuest {
            id: id.into(),
            title: title.into(),
            version: Some(version.into()),
        };
        assert_eq!(
            plan.quests,
            [quest("a", "A", "1.0"), quest("c", "C", "1.10"), quest("d", "D", "1.2")]
        );
        assert_eq!(mark_refs(&plan), ["a", "c", "d"]);
        // The quest itself is never part of its own closure, even through a cycle.
        assert_eq!(
            ids(&plan_requires_closure(&tiny, &[], "g1", "c", false)),
            ["a", "b", "d"]
        );
        assert_eq!(
            ids(&plan_requires_closure(&tiny, &[], "g1", "c", true)),
            ["a", "b", "c", "d"]
        );
    }

    #[test]
    fn plans_nothing_without_unfinished_prerequisites() {
        let tiny = tiny();
        assert_eq!(
            plan_requires_closure(&tiny, &[], "g1", "a", false),
            CatchUpPlan::default()
        );
        assert_eq!(
            plan_requires_closure(&tiny, &[], "g1", "nope", false),
            CatchUpPlan::default()
        );
        // A series mark covers its quests; another game's marks do not.
        let covered = marks_of(json!([
            mark(&series_ref(Some("Ch1")), "done", json!({})),
            mark("d", "done", json!({ "gameId": "g2", "id": "g2|d" })),
        ]));
        assert_eq!(
            ids(&plan_requires_closure(&tiny, &covered, "g1", "e", false)),
            ["c", "d"]
        );
        // A deleted mark is not a finish.
        let deleted = marks_of(json!([mark("a", "done", json!({ "deleted": true }))]));
        assert_eq!(plan_requires_closure(&tiny, &deleted, "g1", "b", false).quests.len(), 1);
    }

    #[test]
    fn writes_one_quest_level_done_mark_per_missing_prerequisite() {
        let plan = plan_requires_closure(&tiny(), &[], "g1", "e", false);
        let (state, _) = apply(&make_state(json!({})), plan.action.as_ref().unwrap(), now());
        let rows = state["questMarks"].as_array().unwrap();
        let mut ids: Vec<&str> = rows.iter().map(|row| row["id"].as_str().unwrap()).collect();
        ids.sort_unstable();
        assert_eq!(ids, ["g1|a", "g1|b", "g1|c", "g1|d"]);
        assert!(
            rows.iter()
                .all(|row| row["state"] == "done" && row.get("partId").is_none())
        );
    }

    #[test]
    fn marks_everything_before_a_version_numerically() {
        let tiny = tiny();
        let marks = marks_of(json!([mark("a", "skipped", json!({}))]));
        let plan = plan_catch_up_before_version(&tiny, &marks, "g1", "1.10");
        // 1.1 and 1.2 sort before 1.10; `a` is finished; null and "beta" are never guessed.
        assert_eq!(ids(&plan), ["b", "d"]);
        assert_eq!(mark_refs(&plan), ["b", "d"]);
        assert_eq!(
            plan_catch_up_before_version(&tiny, &[], "g1", "1.0"),
            CatchUpPlan::default()
        );
        assert_eq!(
            plan_catch_up_before_version(&tiny, &[], "g1", "latest"),
            CatchUpPlan::default()
        );
    }

    #[test]
    fn marks_before_a_version_on_the_real_catalogs() {
        for game in GAMES {
            let catalog = catalog(game);
            let versions = catalog_versions(&catalog);
            let cut = &versions[versions.len() / 2];
            let plan = plan_catch_up_before_version(&catalog, &[], "g1", cut);
            let expected: Vec<&str> = catalog
                .iter()
                .filter(|quest| {
                    compare_versions(quest.version.as_deref(), Some(cut)) == Ordering::Less && quest.version.is_some()
                })
                .map(|quest| quest.id.as_str())
                .collect();
            assert_eq!(ids(&plan), expected, "{game}");
            assert_eq!(mark_refs(&plan).len(), expected.len(), "{game}");
        }
    }

    #[test]
    fn marks_a_whole_series_or_region() {
        let tiny = tiny();
        assert_eq!(
            ids(&plan_catch_up_by_group(&tiny, &[], "g1", Some("Ch2"), None)),
            ["c", "d", "e"]
        );
        let done_a = marks_of(json!([mark("a", "done", json!({}))]));
        assert_eq!(
            ids(&plan_catch_up_by_group(&tiny, &done_a, "g1", None, Some("North"))),
            ["b", "w"]
        );
        assert_eq!(
            plan_catch_up_by_group(&tiny, &[], "g1", Some("Ch2"), Some("South"))
                .quests
                .len(),
            2
        );
        assert_eq!(
            plan_catch_up_by_group(&tiny, &[], "g1", None, None),
            CatchUpPlan::default()
        );
        assert_eq!(
            plan_catch_up_by_group(&tiny, &[], "g1", None, Some("Nowhere")).action,
            None
        );
    }

    #[test]
    fn lists_versions_regions_and_series() {
        let tiny = tiny();
        assert_eq!(catalog_versions(&tiny), ["1.0", "1.1", "1.2", "1.10", "2.0"]);
        assert_eq!(catalog_regions(&tiny), ["North", "South"]);
        assert_eq!(catalog_series(&tiny), ["Ch1", "Ch2", "Side"]);
        let genshin = catalog("genshin");
        let versions = catalog_versions(&genshin);
        assert_eq!(versions[0], "1.0");
        assert_eq!(versions.last().cloned(), latest_catalog_version(&genshin));
        let regions = catalog_regions(&genshin);
        assert!(regions.iter().any(|region| region == "Mondstadt"));
        assert!(!regions.iter().any(String::is_empty));
    }

    #[test]
    fn knows_whether_any_story_mark_exists() {
        let tiny = tiny();
        let has = |rows: Value| story_has_any_mark(&tiny, &marks_of(rows), "g1");
        assert!(!has(json!([])));
        assert!(has(json!([mark("b|1", "partial", json!({}))])));
        assert!(has(json!([mark(&series_ref(Some("Ch2")), "done", json!({}))])));
        assert!(!has(json!([mark("a", "done", json!({ "deleted": true }))])));
        assert!(!has(json!([mark(
            "a",
            "done",
            json!({ "gameId": "g2", "id": "g2|a" })
        )])));
        // Event and custom marks are not the story.
        assert!(!has(json!([
            mark("ev:genshin:1", "done", json!({})),
            mark("my:c1", "done", json!({}))
        ])));
    }

    #[test]
    fn carries_the_link_index_missable_count_on_a_leaf() {
        let catalog = catalog("genshin");
        let first = next_unlocked_story_leaves(&catalog, &[], "g1", &StoryLeafOptions::default())[0].clone();
        assert_eq!(first.missable_count, None);
        let index = |missables: u32| LinkIndex {
            v: 1,
            r: String::new(),
            q: BTreeMap::from([(first.quest_id.clone(), [3, missables])]),
            f: BTreeMap::new(),
            e: BTreeMap::new(),
            tier_a_from: None,
        };
        let leaf_with = |index: &LinkIndex| {
            next_unlocked_story_leaves(
                &catalog,
                &[],
                "g1",
                &StoryLeafOptions {
                    link_index: Some(index),
                    ..StoryLeafOptions::default()
                },
            )
            .into_iter()
            .find(|leaf| leaf.node_ref == first.node_ref)
            .unwrap()
        };
        assert_eq!(leaf_with(&index(2)).missable_count, Some(2));
        assert_eq!(leaf_with(&index(0)).missable_count, None);
    }

    #[test]
    fn compares_versions_like_the_catalog_does() {
        assert_eq!(compare_versions(Some("4.10"), Some("4.9")), Ordering::Greater);
        assert_eq!(compare_versions(Some(" 1.0 "), Some("1")), Ordering::Equal);
        assert_eq!(compare_versions(Some("beta"), Some("1.0")), Ordering::Less);
        assert_eq!(compare_versions(None, None), Ordering::Equal);
        assert_eq!(compare_versions(Some("1.0"), None), Ordering::Greater);
        let parts = |id: &str, version: Option<&str>| CatalogQuest {
            version: version.map(Into::into),
            ..q(id, json!({}))
        };
        let catalog = [
            parts("a", Some("1.0-beta")),
            parts("b", Some("2.1")),
            parts("c", Some("10")),
        ];
        assert_eq!(latest_catalog_version(&catalog).as_deref(), Some("10"));
    }
}
